//! The palette, and references to it.

use serde::{Deserialize, Deserializer, de::Error};

use crate::scene::Color;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Colors {
    pub background: Color,
    pub text: Color,
    pub muted: Color,
    pub field: Color,
    pub accent: Color,
    pub error: Color,
    /// Tint of the settings popover; its alpha is the strength of the tint.
    pub panel: Color,
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            background: Color::rgb8(0x11, 0x11, 0x1b),
            text: Color::rgb8(0xcd, 0xd6, 0xf4),
            muted: Color::rgb8(0x93, 0x99, 0xb2),
            field: Color::rgb8(0x1e, 0x1e, 0x2e),
            accent: Color::rgb8(0x89, 0xb4, 0xfa),
            error: Color::rgb8(0xf3, 0x8b, 0xa8),
            panel: Color {
                a: 0.6,
                ..Color::rgb8(0x1e, 0x1e, 0x2e)
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Base {
    Background,
    Text,
    Muted,
    Field,
    Accent,
    Error,
    Panel,
    Literal(Color),
}

/// `#rrggbb`, `#rrggbbaa` or the name of a palette entry, optionally followed by `/` and an opacity
/// in percent: `accent/50`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorRef {
    base: Base,
    opacity: f32,
}

impl ColorRef {
    pub const TRANSPARENT: Self = Self {
        base: Base::Literal(Color::TRANSPARENT),
        opacity: 1.0,
    };

    pub fn parse(text: &str) -> Option<Self> {
        let (base, opacity) = match text.split_once('/') {
            Some((base, percent)) => (base, f32::from(percent.parse::<u8>().ok()?) / 100.0),
            None => (text, 1.0),
        };
        if opacity > 1.0 {
            return None;
        }
        let base = match base {
            "background" => Base::Background,
            "text" => Base::Text,
            "muted" => Base::Muted,
            "field" => Base::Field,
            "accent" => Base::Accent,
            "error" => Base::Error,
            "panel" => Base::Panel,
            hex => Base::Literal(Color::from_hex(hex)?),
        };
        Some(Self { base, opacity })
    }

    pub fn resolve(&self, colors: &Colors) -> Color {
        let color = match self.base {
            Base::Background => colors.background,
            Base::Text => colors.text,
            Base::Muted => colors.muted,
            Base::Field => colors.field,
            Base::Accent => colors.accent,
            Base::Error => colors.error,
            Base::Panel => colors.panel,
            Base::Literal(color) => color,
        };
        color.fade(self.opacity)
    }
}

impl<'de> Deserialize<'de> for ColorRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| {
            D::Error::custom(format!(
                "`{text}` is neither a colour like `#rrggbb` nor a name of [colors] like `accent`, \
                 optionally with an opacity like `accent/50`"
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_names_and_literals() {
        let colors = Colors::default();
        let resolve = |text| ColorRef::parse(text).map(|c| c.resolve(&colors));
        assert_eq!(resolve("accent"), Some(colors.accent));
        assert_eq!(resolve("accent/50"), Some(colors.accent.fade(0.5)));
        assert_eq!(resolve("#ffffff"), Some(Color::rgb8(255, 255, 255)));
        assert_eq!(resolve("#ffffff/0").unwrap().a, 0.0);
        for bad in [
            "",
            "blue",
            "accent/",
            "accent/101",
            "accent/-1",
            "#fff",
            "/50",
        ] {
            assert_eq!(resolve(bad), None, "{bad}");
        }
    }
}
