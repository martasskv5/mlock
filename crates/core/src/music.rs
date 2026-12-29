//! The music player: what it plays, and the card that shows and controls it.

use crate::{
    Icon, IconKind,
    colors::Colors,
    config::Config,
    layout::{Placer, unit},
    motion::Motion,
    scene::{Color, ImageShape, RectShape, TextAlign, TextLayout, TextRun},
    spring::Spring,
    widgets::Widgets,
};

/// Name of the cover among the images of a scene. No widget can have it, because theirs are prefixed.
pub const COVER: &str = "music";

/// Measures of the card, in authored pixels.
const HEIGHT: f32 = 140.0;
const PADDING: f32 = 20.0;
/// Side of the cover.
pub const COVER_SIZE: f32 = 100.0;
const BUTTON_SPACING: f32 = 56.0;
const CONTROLS_Y: f32 = 110.0;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Track {
    pub is_playing: bool,
    /// Which player it is, like `spotify` or `firefox.instance_1_23`.
    pub player: String,
    pub title: String,
    pub artist: String,
    /// Seconds.
    pub position: u32,
    /// Seconds; 0 if unknown, as for a radio station.
    pub length: u32,
    /// Address of the cover; empty for none.
    pub cover: String,
}

impl Track {
    fn player_name(&self) -> String {
        let name = self.player.split('.').next().unwrap_or_default();
        let mut chars = name.chars();
        chars
            .next()
            .map(|first| first.to_uppercase().chain(chars).collect())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Previous,
    PlayPause,
    Next,
}

#[derive(Debug, Clone)]
pub struct Music {
    /// Kept while the card fades out.
    track: Option<Track>,
    presence: Spring,
    has_cover: bool,
    hover: Option<Button>,
}

impl Default for Music {
    fn default() -> Self {
        Self {
            track: None,
            presence: Spring::new(0.0, 200.0, 1.0),
            has_cover: false,
            hover: None,
        }
    }
}

impl Music {
    /// What is playing or paused, or `None` if no player has anything to play.
    pub fn track(&self) -> Option<&Track> {
        self.track.as_ref().filter(|_| self.presence.target > 0.0)
    }

    /// Returns whether anything changed.
    pub fn set_track(&mut self, track: Option<Track>) -> bool {
        if self.track() == track.as_ref() {
            return false;
        }
        self.presence.target = f32::from(track.is_some());
        if let Some(track) = track {
            // The cover of another song must not stay until the right one is there.
            if self
                .track
                .as_ref()
                .is_none_or(|old| old.cover != track.cover)
            {
                self.has_cover = false;
            }
            self.track = Some(track);
        }
        true
    }

    /// Whether the image named [`COVER`] belongs to the track.
    pub fn set_has_cover(&mut self, has_cover: bool) {
        self.has_cover = has_cover;
    }

    /// Returns whether it changed.
    pub fn set_hover(&mut self, button: Option<Button>) -> bool {
        std::mem::replace(&mut self.hover, button) != button
    }

    pub fn step(&mut self, dt: f32) {
        self.presence.step(dt);
    }

    pub fn is_animating(&self) -> bool {
        !self.presence.is_settled()
    }

    /// The button at a pixel of a `width` x `height` output.
    pub fn button_at(
        &self,
        config: &Config,
        (width, height): (u32, u32),
        (x, y): (f32, f32),
    ) -> Option<Button> {
        let widget = &config.widgets.music;
        if !widget.visible || !widget.controls {
            return None;
        }
        self.track()?;
        let card = Card::new(&config.widgets, (width as f32, height as f32), Motion::REST)?;
        let reach = BUTTON_SPACING / 2.0 * card.unit;
        card.buttons()
            .into_iter()
            .find(|(_, [bx, by])| (x - bx).abs() < reach && (y - by).abs() < reach)
            .map(|(button, _)| button)
    }

    /// `motion` is in pixels.
    pub(crate) fn draw(
        &self,
        widgets: &Widgets,
        colors: &Colors,
        size: (f32, f32),
        motion: Motion,
    ) -> Option<Drawing> {
        let widget = &widgets.music;
        let opacity = widget.opacity * widgets.opacity * motion.opacity * self.presence.value;
        let track = self.track.as_ref()?;
        if !widget.visible || opacity <= 0.0 {
            return None;
        }
        let card = Card::new(widgets, size, motion)?;
        let mut drawing = Drawing::default();
        let color = widget.color.resolve(colors).fade(opacity);
        let muted = widget.muted_color.resolve(colors).fade(opacity);
        let progress = widget.progress_color.resolve(colors).fade(opacity);
        let mut text = |text: String, [x, y]: [f32; 2], size, weight, color, align, room: f32| {
            if !text.is_empty() {
                drawing.texts.push(TextRun {
                    text,
                    x,
                    y,
                    size: size * card.unit,
                    max_width: Some(room * card.unit),
                    family: widgets.font(&widget.font).to_owned(),
                    axes: widgets.axes(&widget.axes),
                    weight,
                    color,
                    align,
                    layout: TextLayout::default(),
                });
            }
        };
        let (left, right) = (card.left, card.right);
        let (middle, room) = ((left + right) / 2.0, right - left);
        let center = TextAlign::Center;
        text(
            track.title.clone(),
            card.at(middle, 34.0),
            19.0,
            700,
            color,
            center,
            room,
        );
        text(
            track.artist.clone(),
            card.at(middle, 58.0),
            14.0,
            500,
            muted,
            center,
            room,
        );
        let shows_progress = widget.progress && track.length > 0;
        let position = track.position.min(track.length);
        let bar_y = 81.0;
        if shows_progress {
            let (now, end) = (clock(position), clock(track.length));
            text(
                now,
                card.at(left, bar_y),
                12.0,
                500,
                muted,
                TextAlign::Left,
                60.0,
            );
            text(
                end,
                card.at(right, bar_y),
                12.0,
                500,
                muted,
                TextAlign::Right,
                60.0,
            );
        }
        let y = if widget.controls { CONTROLS_Y } else { 108.0 };
        let (x, align, room) = if widget.controls {
            (
                right,
                TextAlign::Right,
                (room / 2.0 - BUTTON_SPACING * 1.5).max(1.0),
            )
        } else {
            (middle, center, room)
        };
        text(
            track.player_name(),
            card.at(x, y),
            12.0,
            500,
            muted,
            align,
            room,
        );

        drawing.rects.push(RectShape {
            x: card.x,
            y: card.y,
            width: widget.width * card.unit,
            height: HEIGHT * card.unit,
            radius: widget.radius * card.unit,
            fill: widget.fill.resolve(colors).fade(opacity),
            border_width: widget.border_width * card.unit,
            border: widget.border_color.resolve(colors).fade(opacity),
        });
        if widget.cover {
            let [x, y] = card.at(PADDING, PADDING);
            let side = COVER_SIZE * card.unit;
            let radius = widget.cover_radius * card.unit;
            if self.has_cover {
                drawing.images.push(ImageShape {
                    name: COVER.into(),
                    x,
                    y,
                    width: side,
                    height: side,
                    radius,
                    border_width: 0.0,
                    border: Color::TRANSPARENT,
                    opacity,
                });
            } else {
                drawing
                    .rects
                    .push(plain(x, y, side, side, radius, muted.fade(0.2)));
                let icon = card.icon(
                    IconKind::Note,
                    [x + side / 2.0, y + side / 2.0],
                    40.0,
                    muted,
                );
                drawing.icons.push(icon);
            }
        }
        if shows_progress {
            let [x, y] = card.at(left + 48.0, bar_y);
            let width = (right - left - 96.0).max(0.0) * card.unit;
            let played = width * position as f32 / track.length as f32;
            let (thin, knob) = (4.0 * card.unit, 10.0 * card.unit);
            let bar = |width, color| plain(x, y - thin / 2.0, width, thin, thin / 2.0, color);
            drawing.rects.extend([
                bar(width, progress.fade(0.25)),
                bar(played, progress),
                plain(
                    x + played - knob / 2.0,
                    y - knob / 2.0,
                    knob,
                    knob,
                    knob / 2.0,
                    progress,
                ),
            ]);
        }
        if widget.controls {
            for (button, center) in card.buttons() {
                let kind = match button {
                    Button::Previous => IconKind::Previous,
                    Button::PlayPause if track.is_playing => IconKind::Pause,
                    Button::PlayPause => IconKind::Play,
                    Button::Next => IconKind::Next,
                };
                let is_hovered = self.hover == Some(button);
                let color = color.fade(if is_hovered { 1.0 } else { 0.8 });
                let size = if is_hovered { 24.0 } else { 21.0 };
                drawing.icons.push(card.icon(kind, center, size, color));
            }
        }
        Some(drawing)
    }
}

/// What the card adds to a scene.
#[derive(Default)]
pub(crate) struct Drawing {
    pub rects: Vec<RectShape>,
    pub images: Vec<ImageShape>,
    pub icons: Vec<Icon>,
    pub texts: Vec<TextRun>,
}

/// Where the card is, in pixels.
struct Card {
    x: f32,
    y: f32,
    /// Pixels per authored one.
    unit: f32,
    /// Edges of the part beside the cover, in authored pixels.
    left: f32,
    right: f32,
}

impl Card {
    /// `None` only for an anchor that validation refuses.
    fn new(widgets: &Widgets, (width, height): (f32, f32), motion: Motion) -> Option<Self> {
        let widget = &widgets.music;
        let placer = Placer {
            width,
            height,
            unit: unit(width, height) * widgets.scale,
        };
        let unit = placer.unit * widget.scale;
        let spot = placer.on_screen(widget.anchor, widget.offset, widget.scale, HEIGHT * unit)?;
        let full = widget.width * unit;
        // Scales around its middle.
        let middle = spot.align.left(spot.x, full) + full / 2.0 + motion.offset[0];
        let unit = unit * motion.scale;
        Some(Self {
            x: middle - widget.width * unit / 2.0,
            y: spot.y + motion.offset[1] - HEIGHT * unit / 2.0,
            unit,
            left: PADDING
                + if widget.cover {
                    COVER_SIZE + PADDING
                } else {
                    0.0
                },
            right: widget.width - PADDING,
        })
    }

    /// The pixel at a point of the card.
    fn at(&self, x: f32, y: f32) -> [f32; 2] {
        [self.x + x * self.unit, self.y + y * self.unit]
    }

    fn buttons(&self) -> [(Button, [f32; 2]); 3] {
        let middle = (self.left + self.right) / 2.0;
        [
            (Button::Previous, middle - BUTTON_SPACING),
            (Button::PlayPause, middle),
            (Button::Next, middle + BUTTON_SPACING),
        ]
        .map(|(button, x)| (button, self.at(x, CONTROLS_Y)))
    }

    fn icon(&self, kind: IconKind, [x, y]: [f32; 2], size: f32, color: Color) -> Icon {
        Icon {
            kind,
            x,
            y,
            size: size * self.unit,
            rotation: 0.0,
            color,
        }
    }
}

fn plain(x: f32, y: f32, width: f32, height: f32, radius: f32, fill: Color) -> RectShape {
    RectShape {
        x,
        y,
        width,
        height,
        radius,
        fill,
        border_width: 0.0,
        border: Color::TRANSPARENT,
    }
}

fn clock(seconds: u32) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f32, f32) = (1920.0, 1080.0);

    fn song() -> Track {
        Track {
            is_playing: true,
            player: "firefox.instance_1".into(),
            title: "Song".into(),
            artist: "Band".into(),
            position: 65,
            length: 260,
            cover: "https://a/1".into(),
        }
    }

    fn playing(track: Track) -> Music {
        let mut music = Music::default();
        assert!(music.set_track(Some(track)));
        (0..100).for_each(|_| music.step(0.05));
        assert!(!music.is_animating());
        music
    }

    fn config(options: &str) -> Config {
        Config::parse(&format!("[widgets.music]\nvisible = true\n{options}"), None).unwrap()
    }

    fn draw(music: &Music, config: &Config) -> Option<Drawing> {
        music.draw(&config.widgets, &config.colors, SIZE, Motion::REST)
    }

    #[test]
    fn shows_the_song_only_while_there_is_one() {
        let config = config("");
        assert!(draw(&Music::default(), &config).is_none());
        let mut music = playing(song());
        let drawing = draw(&music, &config).unwrap();
        let texts: Vec<_> = drawing.texts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, ["Song", "Band", "1:05", "4:20", "Firefox"]);
        assert!(drawing.icons.iter().any(|i| i.kind == IconKind::Pause));
        assert!(draw(&music, &Config::default()).is_none());

        assert!(music.set_track(None) && music.is_animating());
        assert!(!music.set_track(None));
        assert!(draw(&music, &config).is_some(), "it fades out");
        (0..100).for_each(|_| music.step(0.05));
        assert!(draw(&music, &config).is_none() && music.track().is_none());
    }

    #[test]
    fn never_shows_the_cover_of_another_song() {
        let config = config("");
        let covers = |music: &Music| draw(music, &config).unwrap().images.len();
        let mut music = playing(song());
        assert_eq!(covers(&music), 0);
        music.set_has_cover(true);
        music.set_track(Some(Track {
            position: 66,
            ..song()
        }));
        assert_eq!(covers(&music), 1);
        music.set_track(Some(Track {
            cover: "https://a/2".into(),
            ..song()
        }));
        assert_eq!(covers(&music), 0);
    }

    #[test]
    fn a_stream_without_a_length_has_no_progress() {
        let track = Track {
            length: 0,
            ..song()
        };
        let drawing = draw(&playing(track), &config("")).unwrap();
        assert_eq!(drawing.texts.len(), 3);
        assert_eq!(clock(3 * 3600 + 5), "3:00:05");
    }

    #[test]
    fn finds_the_buttons_where_they_are_drawn() {
        let music = playing(song());
        for options in ["", "anchor = \"top-left\"\nscale = 2\ncover = false"] {
            let config = config(options);
            let drawing = draw(&music, &config).unwrap();
            let at = |x, y| music.button_at(&config, (1920, 1080), (x, y));
            for (kind, button) in [
                (IconKind::Previous, Button::Previous),
                (IconKind::Pause, Button::PlayPause),
                (IconKind::Next, Button::Next),
            ] {
                let icon = drawing.icons.iter().find(|i| i.kind == kind).unwrap();
                assert_eq!(at(icon.x, icon.y), Some(button));
                assert_eq!(at(icon.x, icon.y - icon.size * 3.0), None);
            }
        }
        let without = config("controls = false");
        assert_eq!(
            music.button_at(&without, (1920, 1080), (960.0, 1000.0)),
            None
        );
    }
}
