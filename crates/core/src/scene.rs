//! Resolution-dependent draw list. Everything is in physical pixels, origin top-left.

use crate::axes::Axes;
use serde::{Deserialize, Deserializer, de::Error};

/// Non-premultiplied sRGB colour, components in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };

    pub const fn rgb8(r: u8, g: u8, b: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: 1.0,
        }
    }

    /// Parses `#rrggbb` or `#rrggbbaa`.
    pub fn from_hex(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#')?;
        if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok();
        let mut color = Self::rgb8(byte(0)?, byte(2)?, byte(4)?);
        if digits.len() == 8 {
            color.a = f32::from(byte(6)?) / 255.0;
        }
        Some(color)
    }

    /// Scales the alpha channel.
    pub fn fade(self, factor: f32) -> Self {
        Self {
            a: (self.a * factor).clamp(0.0, 1.0),
            ..self
        }
    }

    /// What is seen where `top` lies over this.
    pub fn under(self, top: Self) -> Self {
        let a = top.a + self.a * (1.0 - top.a);
        let share = if a > 0.0 { top.a / a } else { 0.0 };
        Self {
            a,
            ..self.mix(top, share)
        }
    }

    pub fn mix(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        Self {
            r: lerp(self.r, other.r),
            g: lerp(self.g, other.g),
            b: lerp(self.b, other.b),
            a: lerp(self.a, other.a),
        }
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::from_hex(&text)
            .ok_or_else(|| D::Error::custom(format!("`{text}` is not #rrggbb or #rrggbbaa")))
    }
}

/// An anti-aliased rounded rectangle with an optional inner border.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectShape {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Clamped by the renderer to half the shorter side.
    pub radius: f32,
    pub fill: Color,
    /// Drawn inside the rectangle; `0.0` disables it.
    pub border_width: f32,
    pub border: Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextAlign {
    /// `x` is the left edge.
    Left,
    /// `x` is the horizontal centre.
    Center,
    /// `x` is the right edge.
    Right,
}

impl TextAlign {
    /// The left edge of a text `width` wide at `x`.
    pub fn left(self, x: f32, width: f32) -> f32 {
        match self {
            Self::Left => x,
            Self::Center => x - width / 2.0,
            Self::Right => x - width,
        }
    }
}

/// How the characters of a text are arranged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextLayout {
    /// Distance between two lines, as a multiple of the font size.
    pub line_height: f32,
    /// Added between two characters, as a multiple of the font size.
    pub letter_spacing: f32,
    /// Which side the lines share.
    pub lines: TextAlign,
    /// Puts every character in a cell of the same size, which block characters fill without gaps.
    pub is_grid: bool,
}

impl Default for TextLayout {
    fn default() -> Self {
        Self {
            line_height: 1.2,
            letter_spacing: 0.0,
            lines: TextAlign::Left,
            is_grid: false,
        }
    }
}

/// A text of one or more lines.
#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
    pub text: String,
    /// Horizontal anchor, interpreted by `align`.
    pub x: f32,
    /// Vertical centre of the lines.
    pub y: f32,
    /// Font size in pixels.
    pub size: f32,
    /// Family name, or a generic one (`sans-serif`, `serif`, `monospace`).
    pub family: String,
    /// Settings of a variable font besides the weight.
    pub axes: Axes,
    /// CSS weight, `100..=900`.
    pub weight: u16,
    /// Longer text ends in an ellipsis.
    pub max_width: Option<f32>,
    pub color: Color,
    /// Of the whole text.
    pub align: TextAlign,
    pub layout: TextLayout,
}

/// Text filled with the blurred backdrop.
#[derive(Debug, Clone, PartialEq)]
pub struct GlassText {
    /// At rest. Its colour tints the glass, with its alpha as the strength of the tint.
    pub text: TextRun,
    pub opacity: f32,
    /// Moves the text right and down.
    pub offset: [f32; 2],
    /// Scales the text and its shadow around the text's anchor.
    pub zoom: f32,
    pub shadow: Shadow,
}

/// Lies below a text, not under the parts that are glass.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    /// Transparent for none.
    pub color: Color,
    /// Right and down from the text.
    pub offset: [f32; 2],
    /// How far it spreads: twice the standard deviation.
    pub blur: f32,
}

/// An image with rounded corners and an optional inner border. Nothing is drawn while the renderer has
/// no image of that name.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageShape {
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub border_width: f32,
    /// Not yet faded by `opacity`.
    pub border: Color,
    pub opacity: f32,
}

/// Per-frame inputs of the wallpaper or background shader.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BackdropInputs {
    /// Seconds of animation so far; stands still while the animation is paused.
    pub time: f32,
    /// Decaying keystroke energy, `0.0..=1.0`.
    pub typing_energy: f32,
    /// How far to fade the backdrop towards `Scene::background`, `0.0..=1.0`.
    pub dim: f32,
    /// Which of several images to show.
    pub image: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Gear,
    Check,
    Lock,
    Previous,
    Play,
    Pause,
    Next,
    Note,
}

/// A single-colour icon drawn from a distance field.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Icon {
    pub kind: IconKind,
    /// Centre.
    pub x: f32,
    pub y: f32,
    /// Side of the square it fits in.
    pub size: f32,
    /// Clockwise, in radians.
    pub rotation: f32,
    pub color: Color,
}

/// A frosted card above everything else.
#[derive(Debug, Clone, PartialEq)]
pub struct Overlay {
    /// Its fill tints the blurred background. The fill's alpha is the strength of the tint, not
    /// the opacity of the card.
    pub panel: RectShape,
    /// Opacity of the panel, `0.0..=1.0`; the colours below are already faded.
    pub opacity: f32,
    pub rects: Vec<RectShape>,
    pub icons: Vec<Icon>,
    pub texts: Vec<TextRun>,
}

/// One frame, bottom to top: the background colour, the backdrop if the renderer has one, `shapes`, `glass`,
/// `rects`, `images`, `icons` and `texts`, each in order, and finally the overlay in the same order.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub background: Color,
    pub backdrop: BackdropInputs,
    /// Below everything else, but not seen through the glass.
    pub shapes: Vec<RectShape>,
    pub glass: Vec<GlassText>,
    pub rects: Vec<RectShape>,
    pub images: Vec<ImageShape>,
    pub icons: Vec<Icon>,
    pub texts: Vec<TextRun>,
    pub overlay: Option<Overlay>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_colors() {
        assert_eq!(Color::from_hex("#ff0000"), Some(Color::rgb8(255, 0, 0)));
        assert_eq!(Color::from_hex("#00000000"), Some(Color::TRANSPARENT));
        for bad in ["ff0000", "#fff", "#gg0000", "#+10000", "#é0000", ""] {
            assert_eq!(Color::from_hex(bad), None, "{bad}");
        }
    }
}
