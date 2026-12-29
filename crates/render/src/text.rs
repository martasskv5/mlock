use glyphon::{
    Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Style, Weight, Wrap,
    cosmic_text::{
        Align, Ellipsize, EllipsizeHeightLimit,
        skrifa::{FontRef, MetadataProvider, Tag},
    },
    fontdb::{Database, FaceInfo},
};
use mlock_core::{
    TextRun,
    axes::Axes,
    scene::{TextAlign, TextLayout},
};

use crate::{blocks::Blocks, variable};

/// Cache key for a shaped text buffer.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TextKey {
    pub text: String,
    pub size_bits: u32,
    pub family: String,
    pub axes: Axes,
    pub weight: u16,
    pub max_width_bits: Option<u32>,
    pub line_height_bits: u32,
    pub letter_spacing_bits: u32,
    pub lines: TextAlign,
    pub is_grid: bool,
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
            line_height_bits: run.layout.line_height.to_bits(),
            letter_spacing_bits: run.layout.letter_spacing.to_bits(),
            lines: run.layout.lines,
            is_grid: run.layout.is_grid,
        }
    }
}

pub(crate) struct CachedText {
    pub buffer: Buffer,
    /// Width of the longest line in pixels.
    pub width: f32,
    /// Of all lines.
    pub height: f32,
    /// The characters that are not in `buffer`.
    pub blocks: Option<Blocks>,
    /// Frame counter of the last render call that used this entry.
    pub last_used: u64,
}

impl CachedText {
    pub(crate) fn shape(font_system: &mut FontSystem, run: &TextRun) -> Self {
        let TextLayout {
            line_height,
            letter_spacing,
            lines,
            is_grid,
        } = run.layout;
        let line_height = run.size * line_height;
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
        let attrs = if letter_spacing == 0.0 {
            attrs
        } else {
            attrs.letter_spacing(letter_spacing)
        };
        let mut shape = |text: &str, align| {
            buffer.set_text(text, &attrs, Shaping::Advanced, align);
            buffer.shape_until_scroll(font_system, false);
            longest_line(&buffer)
        };
        let count = run.text.lines().count().max(1);
        let mut blocks = None;
        let width = if is_grid {
            let cell = shape("M", None);
            let (rest, found) = Blocks::split(&run.text, [cell, line_height]);
            shape(&rest, None);
            blocks = Some(found);
            let columns = run.text.lines().map(|line| line.chars().count()).max();
            columns.unwrap_or(0) as f32 * cell
        } else {
            let width = shape(&run.text, None);
            if count > 1 && lines != TextAlign::Left {
                // Lines are aligned within the width of the buffer.
                buffer.set_size(Some(width), None);
                let align = if lines == TextAlign::Center {
                    Align::Center
                } else {
                    Align::Right
                };
                buffer.set_text(&run.text, &attrs, Shaping::Advanced, Some(align));
                buffer.shape_until_scroll(font_system, false);
            }
            width
        };

        Self {
            buffer,
            width,
            height: count as f32 * line_height,
            blocks,
            last_used: 0,
        }
    }
}

fn longest_line(buffer: &Buffer) -> f32 {
    buffer
        .layout_runs()
        .map(|run| run.line_w)
        .filter(|width| width.is_finite())
        .fold(0.0, f32::max)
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
