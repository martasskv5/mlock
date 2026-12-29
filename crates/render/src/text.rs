use glyphon::{
    Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Style, Weight, Wrap,
    cosmic_text::{
        Ellipsize, EllipsizeHeightLimit,
        skrifa::{FontRef, MetadataProvider, Tag},
    },
    fontdb::{Database, FaceInfo},
};
use mlock_core::{TextRun, axes::Axes};

use crate::variable;

/// Cache key for a shaped single-line text buffer.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TextKey {
    pub text: String,
    pub size_bits: u32,
    pub family: String,
    pub axes: Axes,
    pub weight: u16,
    pub max_width_bits: Option<u32>,
}

impl TextKey {
    pub(crate) fn new(run: &TextRun) -> Self {
        Self {
            text: run.text.clone(),
            size_bits: run.size.to_bits(),
            family: run.family.clone(),
            axes: run.axes.clone(),
            weight: run.weight,
            max_width_bits: run.max_width.map(f32::to_bits),
        }
    }
}

pub(crate) struct CachedText {
    pub buffer: Buffer,
    /// Width of the shaped line in pixels.
    pub width: f32,
    /// Frame counter of the last render call that used this entry.
    pub last_used: u64,
}

impl CachedText {
    pub(crate) fn shape(font_system: &mut FontSystem, run: &TextRun) -> Self {
        let line_height = run.size * 1.2;
        let mut buffer = Buffer::new(font_system, Metrics::new(run.size, line_height));
        buffer.set_wrap(Wrap::None);
        buffer.set_size(run.max_width, None);
        if run.max_width.is_some() {
            buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
        }

        let db = font_system.db();
        let family = find_family(db, &run.family)
            .unwrap_or_else(|| db.family_name(&Family::SansSerif))
            .to_owned();
        let family = variable::with_axes(font_system, &family, &run.axes);
        let weight = nearest_weight(font_system.db(), &family, run.weight);
        let attrs = Attrs::new()
            .family(Family::Name(&family))
            .weight(Weight(weight));
        buffer.set_text(&run.text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(font_system, false);

        let width = buffer
            .layout_runs()
            .next()
            .map(|run| run.line_w)
            .filter(|width| width.is_finite())
            .unwrap_or(0.0);

        Self {
            buffer,
            width,
            last_used: 0,
        }
    }
}

/// The first installed family of the comma-separated `names`, ignoring case, spaces, hyphens,
/// underscores and a final "Regular", which other programs take as the style.
pub(crate) fn find_family<'a>(db: &'a Database, names: &str) -> Option<&'a str> {
    names
        .split(',')
        .find_map(|name| find_single_family(db, name.trim()))
}

fn find_single_family<'a>(db: &'a Database, name: &str) -> Option<&'a str> {
    let name = match name {
        "sans-serif" => db.family_name(&Family::SansSerif),
        "serif" => db.family_name(&Family::Serif),
        "monospace" => db.family_name(&Family::Monospace),
        name => name,
    };
    let simplify = |name: &str| {
        name.chars()
            .filter(|c| !matches!(c, ' ' | '-' | '_'))
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let families = || {
        db.faces()
            .flat_map(|face| &face.families)
            .map(|(family, _)| family.as_str())
    };
    let find = |wanted: &str| families().find(|family| simplify(family) == wanted);
    let wanted = simplify(name);
    families()
        .find(|family| *family == name)
        .or_else(|| find(&wanted))
        .or_else(|| find(wanted.strip_suffix("regular")?))
}

/// cosmic-text passes over a family that lacks the exact weight, so ask for one that it has.
fn nearest_weight(db: &Database, family: &str, weight: u16) -> u16 {
    db.faces()
        .filter(|face| face.families.iter().any(|(name, _)| name == family))
        .map(|face| {
            let (min, max) = weight_range(db, face);
            (face.style != Style::Normal, weight.max(min).min(max))
        })
        .min_by_key(|&(is_slanted, available)| (is_slanted, available.abs_diff(weight)))
        .map_or(weight, |(_, available)| available)
}

fn weight_range(db: &Database, face: &FaceInfo) -> (u16, u16) {
    db.with_face_data(face.id, |data, index| {
        let font = FontRef::from_index(data, index).ok()?;
        let axis = font.axes().get_by_tag(Tag::new(b"wght"))?;
        Some((axis.min_value() as u16, axis.max_value() as u16))
    })
    .flatten()
    .unwrap_or((face.weight.0, face.weight.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphon::fontdb::{ID, Language, Source, Stretch};

    fn database(weights: &[(u16, Style)]) -> Database {
        let mut db = Database::new();
        for &(weight, style) in weights {
            db.push_face_info(FaceInfo {
                id: ID::dummy(),
                source: Source::Binary(std::sync::Arc::new(Vec::new())),
                index: 0,
                families: vec![("Some Soft".into(), Language::English_UnitedStates)],
                post_script_name: "SomeSoft".into(),
                style,
                weight: Weight(weight),
                stretch: Stretch::Normal,
                monospaced: false,
            });
        }
        db
    }

    #[test]
    fn finds_families_by_similar_names() {
        let db = database(&[(400, Style::Normal)]);
        for name in [
            "Some Soft",
            "somesoft",
            "some-soft",
            "Some Soft Regular",
            "Other, Some Soft",
        ] {
            assert_eq!(find_family(&db, name), Some("Some Soft"), "{name}");
        }
        assert_eq!(find_family(&db, "Some"), None);
    }

    #[test]
    fn uses_the_nearest_installed_weight() {
        let bold = database(&[(700, Style::Normal)]);
        assert_eq!(nearest_weight(&bold, "Some Soft", 200), 700);
        let mixed = database(&[
            (300, Style::Normal),
            (600, Style::Italic),
            (700, Style::Normal),
        ]);
        assert_eq!(nearest_weight(&mixed, "Some Soft", 600), 700);
        assert_eq!(nearest_weight(&mixed, "Some Soft", 400), 300);
    }
}
