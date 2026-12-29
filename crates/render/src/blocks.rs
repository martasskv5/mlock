//! Block characters, drawn as rectangles that share their edges. The glyphs of a font would leave gaps or
//! overlap, depending on the font and the line height.

use glyphon::{
    Color, ContentType, CustomGlyph, RasterizeCustomGlyphRequest, RasterizedCustomGlyph,
};

/// Edges of a rectangle within its cell, in eighths: left, top, right and bottom.
type Part = [u8; 4];

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Blocks {
    cell: [f32; 2],
    /// Column, row, part and opacity.
    parts: Vec<(u32, u32, Part, f32)>,
}

impl Blocks {
    /// Takes the block characters out of `text` and leaves spaces.
    pub(crate) fn split(text: &str, cell: [f32; 2]) -> (String, Self) {
        let mut found = Vec::new();
        let rows = text.lines().zip(0..).map(|(line, row)| {
            let line = line.chars().zip(0..).map(|(c, column)| {
                let Some((parts, opacity)) = parts(c) else {
                    return c;
                };
                found.extend(parts.into_iter().map(|part| (column, row, part, opacity)));
                ' '
            });
            line.collect::<String>()
        });
        let rest = rows.collect::<Vec<_>>().join("\n");
        (rest, Self { cell, parts: found })
    }

    /// The rectangles for a text at `origin`, relative to it, with their edges on whole pixels.
    pub(crate) fn glyphs(&self, origin: [f32; 2], color: Color) -> Vec<CustomGlyph> {
        let edge = |axis: usize, index: u32, eighths: u8| {
            let cells = index as f32 + f32::from(eighths) / 8.0;
            (origin[axis] + cells * self.cell[axis]).round()
        };
        let glyph = |&(column, row, [x0, y0, x1, y1], opacity): &(u32, u32, Part, f32)| {
            let (left, right) = (edge(0, column, x0), edge(0, column, x1));
            let (top, bottom) = (edge(1, row, y0), edge(1, row, y1));
            let alpha = f32::from(color.a()) * opacity;
            CustomGlyph {
                id: 0,
                left: left - origin[0],
                top: top - origin[1],
                width: right - left,
                height: bottom - top,
                color: Some(Color::rgba(color.r(), color.g(), color.b(), alpha as u8)),
                snap_to_physical_pixel: true,
                metadata: 0,
            }
        };
        self.parts.iter().map(glyph).collect()
    }
}

/// Every custom glyph is a filled rectangle.
#[expect(clippy::unnecessary_wraps, reason = "glyphon wants an option")]
pub(crate) fn rasterize(request: RasterizeCustomGlyphRequest) -> Option<RasterizedCustomGlyph> {
    Some(RasterizedCustomGlyph {
        data: vec![255; usize::from(request.width) * usize::from(request.height)],
        content_type: ContentType::Mask,
    })
}

/// What the characters U+2580 to U+259F look like, with their opacity.
fn parts(c: char) -> Option<(Vec<Part>, f32)> {
    let code = u32::from(c).checked_sub(0x2580).filter(|code| *code < 32)? as u8;
    let whole = [0, 0, 8, 8];
    let quadrants = [[0, 0, 4, 4], [4, 0, 8, 4], [0, 4, 4, 8], [4, 4, 8, 8]];
    // One bit for each of the quadrants above.
    let some = |bits: u8| {
        let is_set = |i: &usize| bits >> i & 1 == 1;
        (0..4).filter(is_set).map(|i| quadrants[i]).collect()
    };
    let parts = match code {
        0 => vec![[0, 0, 8, 4]],
        1..=8 => vec![[0, 8 - code, 8, 8]],
        9..=15 => vec![[0, 0, 16 - code, 8]],
        16 => vec![[4, 0, 8, 8]],
        17..=19 => return Some((vec![whole], f32::from(code - 16) / 4.0)),
        20 => vec![[0, 0, 8, 1]],
        21 => vec![[7, 0, 8, 8]],
        22 => some(0b0100),
        23 => some(0b1000),
        24 => some(0b0001),
        25 => some(0b1101),
        26 => some(0b1001),
        27 => some(0b0111),
        28 => some(0b1011),
        29 => some(0b0010),
        30 => some(0b0110),
        _ => some(0b1110),
    };
    Some((parts, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_the_other_characters() {
        let (rest, blocks) = Blocks::split("a█ b\n▀/▚", [10.0, 20.0]);
        assert_eq!(rest, "a  b\n / ");
        let cells: Vec<_> = blocks.parts.iter().map(|p| (p.0, p.1)).collect();
        assert_eq!(cells, [(1, 0), (0, 1), (2, 1), (2, 1)]);
    }

    #[test]
    fn neighbours_share_their_edges() {
        let text = "███\n███\n▄▀▌";
        let (_, blocks) = Blocks::split(text, [8.37, 19.61]);
        for origin in [[0.0, 0.0], [100.4, 33.7], [7.5, 0.49]] {
            let glyphs = blocks.glyphs(origin, Color::rgb(1, 2, 3));
            for pair in glyphs[..3].windows(2) {
                let right = pair[0].left + pair[0].width;
                assert!((right - pair[1].left).abs() < 0.01);
            }
            for column in 0..3 {
                let (upper, lower) = (glyphs[column], glyphs[column + 3]);
                assert!((upper.top + upper.height - lower.top).abs() < 0.01);
                assert_eq!(upper.width.fract(), 0.0);
            }
        }
    }
}
