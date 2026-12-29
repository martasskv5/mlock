use glyphon::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Weight, Wrap};
use mlock_core::TextRun;

/// Cache key for a shaped single-line text buffer.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TextKey {
    pub text: String,
    pub size_bits: u32,
    pub family: String,
    pub weight: u16,
}

impl TextKey {
    pub(crate) fn new(run: &TextRun) -> Self {
        Self {
            text: run.text.clone(),
            size_bits: run.size.to_bits(),
            family: run.family.clone(),
            weight: run.weight,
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
        buffer.set_size(None, None);

        let family = match run.family.as_str() {
            "sans-serif" => Family::SansSerif,
            "serif" => Family::Serif,
            "monospace" => Family::Monospace,
            name => Family::Name(name),
        };
        let attrs = Attrs::new().family(family).weight(Weight(run.weight));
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
