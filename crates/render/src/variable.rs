//! Variable font axes besides the weight.
//!
//! cosmic-text sets only `wght`, but on every axis with that tag. So for other axes a copy of the font
//! is registered in which they are called `wght` too, and in which the `avar` table maps every weight
//! to the wanted value of that axis.

use std::sync::Arc;

use glyphon::{
    FontSystem,
    cosmic_text::skrifa::{FontRef, MetadataProvider, Tag, raw::TableProvider},
    fontdb::{Database, FaceInfo, Source},
};
use mlock_core::axes::Axes;

const WEIGHT: &[u8; 4] = b"wght";
/// Size and layout of the entries in the `fvar` table.
const AXIS_RECORD: usize = 20;
const AXIS_VALUES: std::ops::Range<usize> = 4..16;

/// Returns the name of a family like `family` with `axes` applied, which is `family` itself if it has
/// none of them.
pub(crate) fn with_axes(font_system: &mut FontSystem, family: &str, axes: &Axes) -> String {
    if axes.is_empty() {
        return family.to_owned();
    }
    // No real family has a line break in its name.
    let name = format!("{family}\n{axes:?}");
    let is_called = |face: &FaceInfo, name: &str| face.families.iter().any(|(n, _)| n == name);
    let db = font_system.db();
    if db.faces().any(|face| is_called(face, &name)) {
        return name;
    }
    let faces: Vec<_> = db
        .faces()
        .filter(|face| is_called(face, family))
        .filter_map(|face| {
            let data = db.with_face_data(face.id, |data, index| fix_axes(data, index, axes))??;
            let mut face = face.clone();
            let language = face.families.first()?.1;
            face.families = vec![(name.clone(), language)];
            face.source = Source::Binary(Arc::new(data));
            face.index = 0;
            Some(face)
        })
        .collect();
    if faces.is_empty() {
        return family.to_owned();
    }
    for face in faces {
        font_system.db_mut().push_face_info(face);
    }
    name
}

/// Whether a font of `family` has the axis `tag`.
pub(crate) fn has_axis(db: &Database, family: &str, tag: [u8; 4]) -> bool {
    db.faces()
        .filter(|face| face.families.iter().any(|(name, _)| name == family))
        .any(|face| {
            db.with_face_data(face.id, |data, index| {
                FontRef::from_index(data, index)
                    .is_ok_and(|font| font.axes().get_by_tag(Tag::new(&tag)).is_some())
            }) == Some(true)
        })
}

/// Returns a copy of the font that behaves as described above, or `None` if it has none of `axes`.
fn fix_axes(data: &[u8], index: u32, axes: &Axes) -> Option<Vec<u8>> {
    let font = FontRef::from_index(data, index).ok()?;
    let all = font.axes();
    let settings: Vec<_> = axes.iter().map(|(tag, v)| (Tag::new(&tag), v)).collect();
    // Includes the font's own `avar` mapping.
    let location = all.location(settings.iter().copied());
    let is_fixed = |tag: Tag| settings.iter().any(|(wanted, _)| *wanted == tag);
    if !all.iter().any(|axis| is_fixed(axis.tag())) {
        return None;
    }

    let old_avar = font.avar().ok();
    if old_avar
        .as_ref()
        .is_some_and(|avar| avar.version().major != 1)
    {
        log::warn!("the axes of this font depend on each other, which is not supported");
        return None;
    }

    let mut fvar = font.table_data(Tag::new(b"fvar"))?.as_bytes().to_vec();
    let first = usize::from(u16::from_be_bytes([*fvar.get(4)?, *fvar.get(5)?]));
    let record = |index: usize| first + index * AXIS_RECORD;
    let weight = all.iter().position(|axis| axis.tag() == Tag::new(WEIGHT));
    // The weight is clamped to the range of the first axis, so all need the same.
    let range: [u8; 12] = match weight {
        Some(index) => fvar
            .get(record(index)..)?
            .get(AXIS_VALUES)?
            .try_into()
            .ok()?,
        None => {
            let fixed = [0, 500, 1000].map(|value: i32| (value << 16).to_be_bytes());
            fixed.concat().try_into().ok()?
        }
    };

    let mut avar = Vec::new();
    for value in [1, 0, 0, all.len() as u16] {
        avar.extend(value.to_be_bytes());
    }
    for (index, axis) in all.iter().enumerate() {
        let mut maps = Vec::new();
        if is_fixed(axis.tag()) {
            let entry = fvar.get_mut(record(index)..record(index) + AXIS_RECORD)?;
            entry[..4].copy_from_slice(WEIGHT);
            entry[AXIS_VALUES].copy_from_slice(&range);
            let value = location.coords().get(index)?.to_bits();
            maps.extend([(-1 << 14, value), (1 << 14, value)]);
        } else if let Some(Ok(old)) = old_avar
            .as_ref()
            .and_then(|avar| avar.axis_segment_maps().iter().nth(index))
        {
            maps.extend(old.axis_value_maps().iter().map(|map| {
                (
                    map.from_coordinate().to_bits(),
                    map.to_coordinate().to_bits(),
                )
            }));
        }
        avar.extend((maps.len() as u16).to_be_bytes());
        for (from, to) in maps {
            avar.extend(from.to_be_bytes());
            avar.extend(to.to_be_bytes());
        }
    }
    Some(replace_tables(
        &font,
        &[(Tag::new(b"avar"), &avar), (Tag::new(b"fvar"), &fvar)],
    ))
}

/// Writes the font anew with other contents for some tables.
fn replace_tables(font: &FontRef, replaced: &[(Tag, &[u8])]) -> Vec<u8> {
    let kept = font
        .table_directory()
        .table_records()
        .iter()
        .filter_map(|record| {
            let tag = record.tag();
            let is_kept = replaced.iter().all(|(other, _)| *other != tag);
            is_kept.then(|| Some((tag, font.table_data(tag)?.as_bytes())))?
        });
    let mut tables: Vec<_> = kept.chain(replaced.iter().copied()).collect();
    tables.sort_by_key(|(tag, _)| *tag);

    let count = tables.len() as u16;
    let power = count.ilog2() as u16;
    let mut out = font.table_directory().sfnt_version().to_be_bytes().to_vec();
    for value in [count, 16 << power, power, (count - (1 << power)) * 16] {
        out.extend(value.to_be_bytes());
    }
    let mut offset = out.len() + tables.len() * 16;
    for (tag, data) in &tables {
        out.extend(tag.to_be_bytes());
        // Nothing here verifies checksums.
        for value in [0, offset as u32, data.len() as u32] {
            out.extend(value.to_be_bytes());
        }
        offset += data.len().next_multiple_of(4);
    }
    for (_, data) in &tables {
        out.extend(*data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs an installed font with a weight and another axis, and passes without one.
    #[test]
    fn fixed_axes_keep_their_value_at_every_weight() {
        let mut db = Database::new();
        db.load_system_fonts();
        let weight = Tag::new(WEIGHT);
        let checked = db.faces().find_map(|face| {
            db.with_face_data(face.id, |data, index| {
                let font = FontRef::from_index(data, index).ok()?;
                let other = font.axes().iter().find(|axis| axis.tag() != weight)?;
                font.axes().get_by_tag(weight)?;
                let value = f32::midpoint(other.default_value(), other.max_value());
                let axes = Axes::new([(other.tag().to_be_bytes(), value)]);
                let copy = fix_axes(data, index, &axes)?;
                let copy = FontRef::new(&copy).unwrap();
                for wanted in [100.0, 400.0, 650.0] {
                    let original = font
                        .axes()
                        .location([(weight, wanted), (other.tag(), value)]);
                    let fixed = copy.axes().location([(weight, wanted)]);
                    assert_eq!(fixed.coords(), original.coords());
                }
                let bytes = |font: &FontRef, tag| font.table_data(tag).unwrap().as_bytes().to_vec();
                let same = |tag| bytes(&font, tag) == bytes(&copy, tag);
                assert!(same(Tag::new(b"cmap")) && same(Tag::new(b"head")));
                let absent = Axes::new([(*b"zzzz", 1.0)]);
                assert!(fix_axes(data, index, &absent).is_none());
                Some(())
            })?
        });
        if checked.is_none() {
            eprintln!("skipped: no suitable font");
        }
    }
}
