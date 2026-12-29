//! Turns the UI state into a [`Scene`] for one output.

use std::{collections::BTreeMap, path::Path};

use crate::{
    GlassText, Icon, IconKind, Shadow,
    auth::MessageKind,
    clock,
    colors::ColorRef,
    config::Config,
    figlet::{Figlet, FigletError},
    menu::Menu,
    motion::{Enter, Motion},
    music::Music,
    scene::{BackdropInputs, Color, ImageShape, RectShape, Scene, TextAlign, TextLayout, TextRun},
    state::UiState,
    widgets::{Anchor, Label, LineAlign, TextStyle, TypingIndicator, Widgets},
};

/// Generous average width of a character, as a fraction of the font size.
const CHAR_WIDTH: f32 = 0.7;

/// The texts that change by themselves.
#[derive(Debug, Default, Clone)]
pub struct LiveTexts {
    pub time: String,
    pub date: String,
    /// By the name of the label.
    pub labels: BTreeMap<String, String>,
    pub music: Music,
    /// The loaded ones, by the name in the configuration.
    pub figlets: BTreeMap<String, Figlet>,
}

/// A text as it is drawn.
struct Content {
    text: String,
    /// Whether it consists of big letters made of small ones.
    is_figlet: bool,
}

impl Content {
    /// Height of the lines, as a multiple of the font size.
    fn height(&self, line_height: f32) -> f32 {
        let lines = self.text.lines().count().max(1) as f32;
        if self.is_figlet {
            lines * line_height
        } else {
            1.0 + (lines - 1.0) * line_height
        }
    }
}

impl LiveTexts {
    /// Loads the figlet fonts. Texts whose font fails keep their normal look.
    pub fn load_figlets(&mut self, widgets: &Widgets, home: Option<&Path>) -> Vec<String> {
        let mut problems = Vec::new();
        for font in widgets.figlets() {
            if self.figlets.contains_key(font) {
                continue;
            }
            match Figlet::load(font, home) {
                Ok(figlet) => drop(self.figlets.insert(font.to_owned(), figlet)),
                Err(FigletError::NotFound) => {
                    problems.push(format!("The figlet font \"{font}\" is not installed"));
                }
                Err(error) => problems.push(format!("The figlet font \"{font}\": {error}")),
            }
        }
        problems
    }

    fn content(&self, text: &str, style: &TextStyle) -> Content {
        let figlet = self.figlets.get(style.figlet);
        let art = figlet.and_then(|figlet| figlet.render(text));
        Content {
            is_figlet: art.is_some(),
            text: art.unwrap_or_else(|| text.to_owned()),
        }
    }

    /// `outputs` has the latest output of the labels' commands.
    pub fn now(widgets: &Widgets, outputs: &BTreeMap<String, String>) -> Self {
        let format = |format: &str| clock::format_now(format).unwrap_or_default();
        let label = |(name, label): (&String, &Label)| {
            let text = if label.command.is_empty() {
                format(&label.format)
            } else {
                outputs.get(name).cloned().unwrap_or_default()
            };
            (name.clone(), text)
        };
        Self {
            time: format(&widgets.clock.format),
            date: format(&widgets.date.format),
            labels: widgets.labels.iter().map(label).collect(),
            music: Music::default(),
            figlets: BTreeMap::new(),
        }
    }

    /// Takes all but the music and the fonts from [`Self::now`] and returns whether anything changed.
    pub fn refresh(&mut self, widgets: &Widgets, outputs: &BTreeMap<String, String>) -> bool {
        let now = Self::now(widgets, outputs);
        let texts = |live: &Self| (live.time.clone(), live.date.clone(), live.labels.clone());
        let has_changed = texts(&now) != texts(self);
        *self = Self {
            music: std::mem::take(&mut self.music),
            figlets: std::mem::take(&mut self.figlets),
            ..now
        };
        has_changed
    }
}

/// Physical pixels per authored one. Sizes are authored for a 1080 pixel high output, which also
/// covers HiDPI because the dimensions are physical.
pub(crate) fn unit(width: f32, height: f32) -> f32 {
    (height / 1080.0).min(width / 1000.0).max(0.3)
}

/// Where a widget ended up.
#[derive(Clone, Copy)]
pub(crate) struct Spot {
    /// Horizontal anchor, interpreted by `align`.
    pub x: f32,
    /// Vertical centre.
    pub y: f32,
    pub align: TextAlign,
    pub scale: f32,
}

pub(crate) struct Placer {
    pub width: f32,
    pub height: f32,
    pub unit: f32,
}

impl Placer {
    /// Places a widget that is `size` pixels high after its own scaling. `None` if the anchor is
    /// another widget.
    pub fn on_screen(
        &self,
        anchor: Anchor,
        offset: [f32; 2],
        scale: f32,
        size: f32,
    ) -> Option<Spot> {
        let (column, row) = anchor.on_screen()?;
        Some(Spot {
            x: self.width * column + offset[0] * self.unit,
            y: self.height * row + offset[1] * self.unit + (0.5 - row) * size,
            align: match column {
                0.0 => TextAlign::Left,
                1.0 => TextAlign::Right,
                _ => TextAlign::Center,
            },
            scale,
        })
    }

    fn at(&self, parent: Spot, offset: [f32; 2], scale: f32) -> Spot {
        let unit = self.unit * parent.scale;
        Spot {
            x: parent.x + offset[0] * unit,
            y: parent.y + offset[1] * unit,
            align: parent.align,
            scale,
        }
    }
}

/// Lays the UI out for a `width` x `height` pixel output. The gear shows on every output, the popover
/// only where `shows_popover` is set.
pub fn build_scene(
    state: &UiState,
    (menu, shows_popover): (&Menu, bool),
    config: &Config,
    live: &LiveTexts,
    backdrop: BackdropInputs,
    width: u32,
    height: u32,
) -> Scene {
    let (width, height) = (width as f32, height as f32);
    let (widgets, colors) = (&config.widgets, &config.colors);
    let input = &widgets.input;
    let unit = unit(width, height) * widgets.scale;
    let placer = Placer {
        width,
        height,
        unit,
    };
    let mut rects = Vec::new();
    let mut texts = Vec::new();
    let mut glass = Vec::new();
    let mut icons = Vec::new();

    let clock_style = widgets.clock.style();
    let clock_content = live.content(&live.time, &clock_style);
    // Validated to be on screen, as is the input field.
    let middle = Spot {
        x: width / 2.0,
        y: height / 2.0,
        align: TextAlign::Center,
        scale: 1.0,
    };
    let clock_spot = placer
        .on_screen(
            clock_style.anchor,
            clock_style.offset,
            clock_style.scale,
            clock_style.size
                * clock_content.height(clock_style.line_height)
                * clock_style.scale
                * unit,
        )
        .unwrap_or(middle);

    let field_unit = unit * input.scale;
    let (field_width, field_height) = (input.width * field_unit, input.height * field_unit);
    let mut field_spot = placer
        .on_screen(input.anchor, input.offset, input.scale, field_height)
        .unwrap_or(middle);
    field_spot.x += match field_spot.align {
        TextAlign::Left => field_width / 2.0,
        TextAlign::Center => 0.0,
        TextAlign::Right => -field_width / 2.0,
    };
    field_spot.align = TextAlign::Center;

    let place_sized = |anchor, offset, scale, height: f32| match anchor {
        Anchor::Clock => placer.at(clock_spot, offset, scale),
        Anchor::Input => placer.at(field_spot, offset, scale),
        screen => placer
            .on_screen(screen, offset, scale, height * scale * unit)
            .unwrap_or(middle),
    };
    let place = |style: &TextStyle, content: &Content| {
        let height = style.size * content.height(style.line_height);
        place_sized(style.anchor, style.offset, style.scale, height)
    };
    let motion = |enter: &Enter| {
        let animation = &config.animation;
        if animation.speed <= 0.0 {
            return Motion::REST;
        }
        let leaving = state.leaving().map_or(0.0, |seconds| {
            let duration = animation.leave().as_secs_f32().max(0.001);
            (seconds / duration).min(1.0)
        });
        let Motion {
            opacity,
            offset: [x, y],
            scale,
        } = enter.motion(state.age() * 1000.0 * animation.speed, leaving);
        Motion {
            opacity,
            offset: [x * unit, y * unit],
            scale,
        }
    };
    let mut text = |content: Content, style: &TextStyle, mut spot: Spot, color: Color| {
        let Content { text, is_figlet } = content;
        if style.visible && !text.is_empty() {
            let motion = style.enter.map_or(Motion::REST, motion);
            if !style.glass {
                spot.x += motion.offset[0];
                spot.y += motion.offset[1];
                spot.scale *= motion.scale;
            }
            let opacity = style.opacity * widgets.opacity * motion.opacity;
            let run = TextRun {
                text,
                x: spot.x,
                y: spot.y,
                size: style.size * spot.scale * unit,
                family: if is_figlet && style.font.is_empty() {
                    "monospace".to_owned()
                } else {
                    widgets.font(style.font).to_owned()
                },
                axes: widgets.axes(style.axes),
                weight: style.weight,
                max_width: None,
                color: if style.glass {
                    color
                } else {
                    color.fade(opacity)
                },
                align: spot.align,
                layout: TextLayout {
                    line_height: style.line_height,
                    letter_spacing: style.letter_spacing,
                    lines: style.text_align.resolve(spot.align),
                    is_grid: is_figlet,
                },
            };
            let shadow_unit = spot.scale * unit;
            let shadow = Shadow {
                color: style.shadow_color.resolve(colors),
                offset: style.shadow_offset.map(|offset| offset * shadow_unit),
                blur: style.shadow_blur * shadow_unit,
            };
            if style.glass {
                glass.push(GlassText {
                    text: run,
                    opacity,
                    offset: motion.offset,
                    zoom: motion.scale,
                    shadow,
                });
                return;
            }
            if shadow.color.a > 0.0 && opacity > 0.0 {
                let color = shadow.color.fade(opacity);
                texts.extend(shadow_runs(&run, Shadow { color, ..shadow }));
            }
            texts.push(run);
        }
    };

    let color = clock_style.color.resolve(colors);
    text(clock_content, &clock_style, clock_spot, color);
    let style = widgets.date.style();
    let color = style.color.resolve(colors);
    let content = live.content(&live.date, &style);
    let spot = place(&style, &content);
    text(content, &style, spot, color);
    for (name, label) in &widgets.labels {
        let style = label.style();
        let label = live.labels.get(name).map_or("", String::as_str);
        let content = live.content(label, &style);
        let spot = place(&style, &content);
        text(content, &style, spot, style.color.resolve(colors));
    }
    if let Some(name) = state.username() {
        let style = widgets.username.style();
        let color = style.color.resolve(colors);
        let content = live.content(name, &style);
        let spot = place(&style, &content);
        text(content, &style, spot, color);
    }

    let presence = if input.hide_when_empty {
        state.field_presence()
    } else {
        1.0
    };
    // What is typed must show at once.
    let field_motion = if state.input_len() > 0 {
        Motion::REST
    } else {
        motion(&input.enter)
    };
    let presence = presence * field_motion.opacity;
    let field_opacity = input.opacity * presence * widgets.opacity;
    let field_unit = field_unit * field_motion.scale;
    let field_height = input.height * field_unit;
    let field = Spot {
        x: field_spot.x + field_motion.offset[0] + state.shake() * 14.0 * field_unit,
        y: field_spot.y + field_motion.offset[1],
        scale: field_spot.scale * field_motion.scale,
        ..field_spot
    };
    // From a small pill with a lock to as wide as what it shows needs.
    let (expansion, text_presence, authored_width) = if input.idle_width > 0.0 {
        let length = state.shown_length();
        let dots = input.idle_width + (length - 1.0).max(0.0) * input.dot_spacing;
        let text = length * input.size * CHAR_WIDTH + input.height;
        let text_presence = state.text_presence();
        let width = dots + (text.max(input.idle_width) - dots) * text_presence;
        let width = width.min(input.width.max(input.idle_width));
        (state.field_presence(), text_presence, width)
    } else {
        (1.0, 1.0, input.width)
    };
    let field_width = authored_width * field_unit;
    if expansion < 1.0 {
        let color = input.placeholder_color.resolve(colors);
        icons.push(Icon {
            kind: IconKind::Lock,
            x: field.x,
            y: field.y,
            size: input.size * field_unit,
            rotation: 0.0,
            // Gone before the first dot has settled in its place.
            color: color.fade(field_opacity * (1.0 - 2.0 * expansion).max(0.0)),
        });
    }
    let is_error = matches!(state.message(), Some(m) if m.kind == MessageKind::Error);
    let border = if is_error {
        input.error_color.resolve(colors)
    } else {
        input
            .border_color
            .resolve(colors)
            .mix(input.active_color.resolve(colors), state.typing_energy())
    };
    let fill = input.fill.resolve(colors);
    let fill = if is_error {
        fill.under(input.error_fill.resolve(colors))
    } else {
        fill
    };
    rects.push(RectShape {
        x: field.x - field_width / 2.0,
        y: field.y - field_height / 2.0,
        width: field_width,
        height: field_height,
        radius: input.radius * field_unit,
        fill: fill.fade(field_opacity),
        border_width: input.border_width * field_unit,
        border: border.fade(field_opacity),
    });

    let field_style = |color| TextStyle {
        visible: true,
        anchor: input.anchor,
        offset: input.offset,
        scale: input.scale,
        opacity: input.opacity * presence,
        font: &input.font,
        axes: &input.axes,
        size: input.size,
        weight: input.weight,
        line_height: 1.2,
        letter_spacing: 0.0,
        text_align: LineAlign::Auto,
        figlet: "",
        color,
        shadow_color: ColorRef::TRANSPARENT,
        shadow_offset: [0.0; 2],
        shadow_blur: 0.0,
        glass: false,
        enter: None,
    };
    match state.visible_input() {
        Some(typed) if !typed.is_empty() => {
            // Keep the end in view, where the typing happens.
            let visible = (input.width / (input.size * CHAR_WIDTH)) as usize;
            let skip = typed.chars().count().saturating_sub(visible);
            let tail: String = typed.chars().skip(skip).collect();
            let style = field_style(input.text_color);
            text(
                live.content(&tail, &style),
                &style,
                field,
                input.text_color.resolve(colors),
            );
        }
        None if state.input_len() > 0 => {
            let room = input.width - input.height.max(2.0 * input.dot_size);
            let max = (room / input.dot_spacing).max(1.0) as usize;
            let count = state.input_len().min(max);
            let arrival = state.entrance();
            let spacing = input.dot_spacing * field_unit;
            let first = field.x - (count - 1) as f32 * spacing / 2.0;
            let color = input.dot_color.resolve(colors).fade(field_opacity);
            rects.extend((0..count).map(|i| {
                let is_new = i == count - 1;
                let (mut size, mut y, mut fill) = (input.dot_size * field_unit, field.y, color);
                match input.typing_indicator {
                    TypingIndicator::Pop if is_new => size *= arrival.max(0.0),
                    TypingIndicator::Drop if is_new => {
                        y -= (1.0 - arrival) * 16.0 * field_unit;
                        fill = fill.fade(arrival);
                    }
                    TypingIndicator::Pulse => size *= 1.0 + 0.4 * state.typing_energy(),
                    _ => {}
                }
                RectShape {
                    x: first + i as f32 * spacing - size / 2.0,
                    y: y - size / 2.0,
                    width: size,
                    height: size,
                    radius: size / 2.0,
                    fill,
                    border_width: 0.0,
                    border: Color::TRANSPARENT,
                }
            }));
        }
        _ => {
            let color = input.placeholder_color;
            let style = field_style(color);
            let color = color.resolve(colors).fade(text_presence);
            text(
                live.content(&state.placeholder(), &style),
                &style,
                field,
                color,
            );
        }
    }

    let style = widgets.message.style();
    let message = state.message().map_or("", |m| m.text.as_str());
    let content = live.content(message, &style);
    let mut spot = place(&style, &content);
    if state.message().is_some() {
        let color = if is_error {
            widgets.message.error_color
        } else {
            style.color
        };
        let height = content.height(style.line_height);
        text(content, &style, spot, color.resolve(colors));
        // Away from the edge the widget is anchored to.
        let is_at_bottom = matches!(style.anchor.on_screen(), Some((_, 1.0)));
        let line = style.size * style.scale * (height + 0.65) * unit;
        spot.y += if is_at_bottom { -line } else { line };
    }
    if state.caps_lock() {
        let color = widgets.message.caps_lock_color.resolve(colors);
        let content = live.content("Caps Lock is on", &style);
        text(content, &style, spot, color);
    }

    if let Some((mut highlight, mut gear)) = menu.draw_gear(config, (width, height)) {
        let motion = motion(&widgets.settings.enter);
        let [x, y] = motion.offset;
        highlight.x += x;
        highlight.y += y;
        highlight.fill = highlight.fill.fade(motion.opacity);
        gear.x += x;
        gear.y += y;
        gear.size *= motion.scale;
        gear.color = gear.color.fade(motion.opacity);
        rects.push(highlight);
        icons.push(gear);
    }
    let mut images: Vec<_> = widgets
        .images
        .iter()
        .filter(|(_, image)| image.visible)
        .map(|(name, image)| {
            let spot = place_sized(image.anchor, image.offset, image.scale, image.height);
            let motion = motion(&image.enter);
            let full = image.scale * unit;
            let middle = spot.align.left(spot.x, image.width * full) + image.width * full / 2.0;
            let unit = full * motion.scale;
            let (width, height) = (image.width * unit, image.height * unit);
            ImageShape {
                name: image_key(name),
                x: middle + motion.offset[0] - width / 2.0,
                y: spot.y + motion.offset[1] - height / 2.0,
                width,
                height,
                radius: image.radius * unit,
                border_width: image.border_width * unit,
                border: image.border_color.resolve(colors),
                opacity: image.opacity * widgets.opacity * motion.opacity,
            }
        })
        .collect();
    let shapes = widgets
        .shapes
        .values()
        .filter(|shape| shape.visible)
        .map(|shape| {
            let spot = place_sized(shape.anchor, shape.offset, shape.scale, shape.height);
            let motion = motion(&shape.enter);
            let full = shape.scale * unit;
            let middle = spot.align.left(spot.x, shape.width * full) + shape.width * full / 2.0;
            let unit = full * motion.scale;
            let (width, height) = (shape.width * unit, shape.height * unit);
            let opacity = shape.opacity * widgets.opacity * motion.opacity;
            RectShape {
                x: middle + motion.offset[0] - width / 2.0,
                y: spot.y + motion.offset[1] - height / 2.0,
                width,
                height,
                radius: shape.radius * unit,
                fill: shape.fill.resolve(colors).fade(opacity),
                border_width: shape.border_width * unit,
                border: shape.border_color.resolve(colors).fade(opacity),
            }
        })
        .collect();
    let motion = motion(&widgets.music.enter);
    if let Some(card) = live.music.draw(widgets, colors, (width, height), motion) {
        rects.extend(card.rects);
        images.extend(card.images);
        icons.extend(card.icons);
        texts.extend(card.texts);
    }
    let overlay = shows_popover
        .then(|| menu.draw_popover(config, (width, height)))
        .flatten();

    Scene {
        background: colors.background,
        backdrop,
        shapes,
        glass,
        rects,
        images,
        icons,
        texts,
        overlay,
    }
}

/// The name of an image widget among the images of a scene.
pub fn image_key(widget: &str) -> String {
    format!("images.{widget}")
}

/// A soft shadow made of many faint copies of the text, spread like a Gaussian blur.
fn shadow_runs(run: &TextRun, shadow: Shadow) -> impl Iterator<Item = TextRun> {
    const COPIES: usize = 32;
    /// Of the golden angle, which spreads the copies evenly.
    const TURN: f32 = 2.399_963;
    let Shadow {
        color,
        offset: [x, y],
        blur,
    } = shadow;
    let count = if blur > 0.0 { COPIES } else { 1 };
    // Where all copies overlap, they add up to the opacity of `color`.
    let color = Color {
        a: 1.0 - (1.0 - color.a).powf(1.0 / count as f32),
        ..color
    };
    (0..count).map(move |i| {
        let rank = (i as f32 + 0.5) / count as f32;
        let distance = blur / 2.0 * (-2.0 * (1.0 - rank).ln()).sqrt();
        let (sin, cos) = (i as f32 * TURN).sin_cos();
        TextRun {
            x: run.x + x + cos * distance,
            y: run.y + y + sin * distance,
            color,
            ..run.clone()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::PromptKind;
    use crate::{AuthStep, Key, SessionCapabilities};

    fn clock() -> LiveTexts {
        LiveTexts {
            time: "12:34".into(),
            labels: [("extra".into(), "more".into())].into(),
            ..LiveTexts::default()
        }
    }

    fn state_with_input(kind: PromptKind, input: &str) -> UiState {
        let (mut state, _) = UiState::new(SessionCapabilities::LOCK, Some("ann".into()));
        state.apply(AuthStep::Prompt {
            kind,
            message: "Password: ".into(),
        });
        for c in input.chars() {
            state.on_key(Key::Text(c));
        }
        state
    }

    fn scene(state: &UiState, width: u32, height: u32) -> Scene {
        scene_with(state, "", width, height)
    }

    fn scene_with(state: &UiState, config: &str, width: u32, height: u32) -> Scene {
        let mut config = Config::parse(config, None).unwrap();
        if !config.widgets.labels.contains_key("animated") {
            config.animation.speed = 0.0;
        }
        build_scene(
            state,
            (&Menu::new(Vec::new()), true),
            &config,
            &clock(),
            BackdropInputs::default(),
            width,
            height,
        )
    }

    #[test]
    fn secrets_never_reach_the_scene() {
        let scene = scene(&state_with_input(PromptKind::Secret, "hunter2"), 1920, 1080);
        assert!(!format!("{scene:?}").contains("hunter2"));
        assert_eq!(scene.rects.len(), 1 + 7);
    }

    #[test]
    fn dots_stay_inside_the_field() {
        let state = state_with_input(PromptKind::Secret, &"x".repeat(200));
        for (width, height) in [(1920, 1080), (1080, 1920), (3840, 2160), (640, 360), (1, 1)] {
            let scene = scene(&state, width, height);
            let field = scene.rects[0];
            for dot in &scene.rects[1..] {
                assert!(dot.x >= field.x && dot.x + dot.width <= field.x + field.width);
            }
        }
    }

    #[test]
    fn places_what_is_not_part_of_the_field_on_the_whole_screen() {
        let state = state_with_input(PromptKind::Secret, "");
        let mut live = clock();
        live.music.set_track(Some(crate::music::Track {
            title: "Song".into(),
            ..Default::default()
        }));
        (0..100).for_each(|_| live.music.step(0.05));
        let menu = Menu::new(vec![crate::menu::Section {
            title: "Background".into(),
            items: vec![crate::menu::Item {
                label: "Black".into(),
                choice: crate::menu::Choice::Background(0),
            }],
            selected: Some(0),
        }]);
        for idle_width in [0, 52] {
            let config = format!(
                "animation.speed = 0\n[widgets]\nmusic.visible = true\ninput.idle_width = {idle_width}"
            );
            let config = Config::parse(&config, None).unwrap();
            let backdrop = BackdropInputs::default();
            let scene = build_scene(&state, (&menu, true), &config, &live, backdrop, 1920, 1080);
            let icon = |kind| scene.icons.iter().find(|i| i.kind == kind).unwrap();
            assert!(icon(IconKind::Gear).x > 1800.0);
            assert!((960.0..1200.0).contains(&icon(IconKind::Play).x));
        }
    }

    #[test]
    fn figlet_texts_are_big_and_fall_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.flf");
        let letters: String = (' '..='~').map(|_| "█@\n█@\n█@@\n").collect();
        std::fs::write(&path, format!("flf2a$ 3 3 9 0 0\n{letters}")).unwrap();
        let path = path.display();
        let text = format!(
            "animation.speed = 0\n[widgets.clock]\nanchor = \"top\"\noffset = [0, 0]\nsize = 10\n\
             line_height = 2\nfiglet = \"{path}\"\n[widgets.date]\nfiglet = \"no such font\""
        );
        let config = Config::parse(&text, None).unwrap();
        let mut live = LiveTexts {
            time: "12".into(),
            date: "today".into(),
            ..LiveTexts::default()
        };
        assert_eq!(live.load_figlets(&config.widgets, None).len(), 1);
        let state = state_with_input(PromptKind::Secret, "");
        let menu = Menu::new(Vec::new());
        let inputs = BackdropInputs::default();
        let scene = build_scene(&state, (&menu, true), &config, &live, inputs, 1920, 1080);
        let clock = find(&scene, "██\n██\n██");
        assert!(clock.layout.is_grid && clock.family == "monospace");
        // Three rows of 20 pixels, from the top edge.
        assert_eq!((clock.x, clock.y), (960.0, 30.0));
        let date = find(&scene, "today");
        assert!(!date.layout.is_grid && date.family == "sans-serif");
        live.refresh(&config.widgets, &BTreeMap::new());
        assert_eq!(live.figlets.len(), 1);
    }

    #[test]
    fn shapes_follow_their_anchor() {
        let config = "[widgets.clock]\nanchor = \"top-left\"\noffset = [500, 400]\nscale = 2\n\
                      [widgets.shapes.a]\nanchor = \"bottom-right\"\noffset = [-10, -20]\nwidth = 100\n\
                      height = 50\n[widgets.shapes.b]\nanchor = \"clock\"\noffset = [10, 0]\n\
                      [widgets.shapes.c]\nvisible = false";
        let state = state_with_input(PromptKind::Secret, "");
        let shapes = scene_with(&state, config, 1920, 1080).shapes;
        assert_eq!(shapes.len(), 2);
        assert_eq!((shapes[0].x, shapes[0].y), (1810.0, 1010.0));
        assert_eq!(shapes[1].x, 520.0);
    }

    #[test]
    fn a_wrong_password_can_fill_the_field() {
        let mut state = state_with_input(PromptKind::Secret, "abc");
        let config = "[widgets.input]\nfill = \"#ffffff\"\nerror_fill = \"#ff000080\"";
        let fill = |state: &UiState| scene_with(state, config, 1920, 1080).rects[0].fill;
        assert_eq!(fill(&state), Color::rgb8(255, 255, 255));
        state.on_key(Key::Enter);
        state.apply(AuthStep::Denied {
            message: "No".into(),
        });
        let red = fill(&state);
        assert!(red.r > 0.99 && (red.g - 0.5).abs() < 0.01 && red.a == 1.0);
    }

    #[test]
    fn shows_the_prompt_label_without_its_colon() {
        let scene = scene(&state_with_input(PromptKind::Secret, ""), 1920, 1080);
        assert!(scene.texts.iter().any(|t| t.text == "Password"));
    }

    #[test]
    fn visible_answers_are_shown() {
        let scene = scene(&state_with_input(PromptKind::Visible, "123456"), 1920, 1080);
        assert!(scene.texts.iter().any(|t| t.text == "123456"));
    }

    fn find<'a>(scene: &'a Scene, text: &str) -> &'a TextRun {
        scene.texts.iter().find(|t| t.text == text).unwrap()
    }

    #[test]
    fn anchors_put_the_matching_point_there() {
        let state = state_with_input(PromptKind::Secret, "");
        for (anchor, x, y, align) in [
            ("top-left", 10.0, 70.0, TextAlign::Left),
            ("center", 970.0, 560.0, TextAlign::Center),
            ("bottom-right", 1930.0, 1050.0, TextAlign::Right),
        ] {
            let config =
                format!("[widgets.clock]\nanchor = \"{anchor}\"\noffset = [10, 20]\nsize = 100");
            let scene = scene_with(&state, &config, 1920, 1080);
            let clock = find(&scene, "12:34");
            assert_eq!((clock.x, clock.y, clock.align), (x, y, align), "{anchor}");
        }
        let config = "[widgets.input]\nanchor = \"bottom-right\"\noffset = [-10, -10]";
        let field = scene_with(&state, config, 1920, 1080).rects[0];
        assert_eq!(field.x + field.width, 1910.0);
        assert_eq!(field.y + field.height, 1070.0);
    }

    #[test]
    fn attached_widgets_move_and_scale_along() {
        let state = state_with_input(PromptKind::Secret, "");
        let distance = |config: &str| {
            let scene = scene_with(&state, config, 1920, 1080);
            let field = scene.rects[0];
            let name = find(&scene, "ann");
            assert_eq!(name.x, field.x + field.width / 2.0);
            field.y + field.height / 2.0 - name.y
        };
        assert_eq!(distance(""), 58.0);
        assert_eq!(
            distance("[widgets.input]\nanchor = \"top\"\nscale = 2"),
            116.0
        );
        assert_eq!(distance("[widgets]\nscale = 0.5"), 29.0);
    }

    #[test]
    fn applies_the_look_of_each_widget() {
        let state = state_with_input(PromptKind::Secret, "");
        let config = "[colors]\naccent = \"#ff0000\"\n[widgets]\nfont = \"A\"\nopacity = 0.5\n\
            [widgets.clock]\ncolor = \"accent\"\nopacity = 0.5\nscale = 2\nsize = 50\nweight = 200\n\
            [widgets.username]\nfont = \"B\"\n[widgets.input]\nopacity = 0";
        let scene = scene_with(&state, config, 1920, 1080);
        let clock = find(&scene, "12:34");
        assert_eq!(clock.color, Color::rgb8(255, 0, 0).fade(0.25));
        assert_eq!((clock.size, clock.weight), (100.0, 200));
        assert_eq!(clock.family, "A");
        assert_eq!(find(&scene, "ann").family, "B");
        assert_eq!(scene.rects[0].fill.a, 0.0);
        let hidden = scene_with(&state, "[widgets.clock]\nvisible = false", 1920, 1080);
        assert!(hidden.texts.iter().all(|t| t.text != "12:34"));
    }

    #[test]
    fn an_empty_field_can_be_hidden() {
        let hidden = "[widgets.input]\nhide_when_empty = true";
        let mut state = state_with_input(PromptKind::Secret, "");
        let scene = scene_with(&state, hidden, 1920, 1080);
        assert_eq!((scene.rects[0].fill.a, scene.rects[0].border.a), (0.0, 0.0));
        assert_eq!(find(&scene, "Password").color.a, 0.0);
        assert_eq!(find(&scene, "ann").color.a, 1.0);
        assert!(scene_with(&state, "", 1920, 1080).rects[0].fill.a > 0.0);
        state.on_key(Key::Text('a'));
        (0..200).for_each(|_| state.step(0.01));
        let shown = scene_with(&state, hidden, 1920, 1080);
        assert_eq!(shown.rects, scene_with(&state, "", 1920, 1080).rects);
    }

    #[test]
    fn labels_show_times_and_command_outputs() {
        let config = "[widgets.labels.a]\nformat = \"100%%\"\n[widgets.labels.b]\n\
            command = [\"x\"]\n[widgets.labels.c]\ncommand = [\"y\"]";
        let widgets = Config::parse(config, None).unwrap().widgets;
        let live = LiveTexts::now(&widgets, &[("b".into(), "out".into())].into());
        assert_eq!(live.labels["a"], "100%");
        assert_eq!(live.labels["b"], "out");
        assert_eq!(live.labels["c"], "");
        let config = "[widgets.labels.extra]\nanchor = \"clock\"\noffset = [0, 50]";
        let state = state_with_input(PromptKind::Secret, "");
        let scene = scene_with(&state, config, 1920, 1080);
        assert_eq!(find(&scene, "more").y, find(&scene, "12:34").y + 50.0);
    }

    #[test]
    fn shadows_lie_below_their_text() {
        let state = state_with_input(PromptKind::Secret, "");
        let config = |blur: u32| {
            format!(
                "[widgets.clock]\nshadow_color = \"#000000/50\"\nshadow_offset = [4, 6]\n\
                 shadow_blur = {blur}"
            )
        };
        let runs = |blur| {
            let mut texts = scene_with(&state, &config(blur), 1920, 1080).texts;
            texts.retain(|t| t.text == "12:34");
            texts
        };
        let sharp = runs(0);
        assert_eq!(sharp.len(), 2);
        assert_eq!(
            (sharp[0].x, sharp[0].y),
            (sharp[1].x + 4.0, sharp[1].y + 6.0)
        );
        assert!((sharp[0].color.a - 0.5).abs() < 1e-3);
        let (text, copies) = runs(10)
            .split_last()
            .map(|(a, b)| (a.clone(), b.to_vec()))
            .unwrap();
        assert_eq!(text.color.a, 1.0);
        let through: f32 = copies.iter().map(|run| 1.0 - run.color.a).product();
        assert!((through - 0.5).abs() < 1e-3);
        for run in copies {
            assert!((run.x - text.x - 4.0).hypot(run.y - text.y - 6.0) < 20.0);
        }
    }

    #[test]
    fn widgets_enter_in_turn_and_leave_together() {
        let config = "[animation]\nleave = 200\n[widgets.clock.enter]\n\
            effect = \"slide-down\"\ndistance = 300\n[widgets.username.enter]\ndelay = 1000\n\
            [widgets.labels.animated]\nvisible = false";
        let mut state = state_with_input(PromptKind::Secret, "");
        let look = |state: &UiState| {
            let scene = scene_with(state, config, 1920, 1080);
            let (clock, name) = (find(&scene, "12:34"), find(&scene, "ann"));
            (clock.y, clock.color.a, name.color.a, scene.rects[0].fill.a)
        };
        assert_eq!(look(&state), (367.0 - 300.0, 0.0, 0.0, 0.0));
        (0..70).for_each(|_| state.step(0.01));
        assert_eq!(look(&state), (367.0, 1.0, 0.0, 1.0));
        (0..100).for_each(|_| state.step(0.01));
        assert_eq!(look(&state), (367.0, 1.0, 1.0, 1.0));
        state.leave();
        (0..30).for_each(|_| state.step(0.01));
        assert_eq!(look(&state), (67.0, 0.0, 0.0, 0.0));
        state.fail("The session did not start");
        assert_eq!(look(&state).1, 1.0);
    }

    #[test]
    fn typing_does_not_wait_for_the_entrance() {
        let config = "[widgets.input.enter]\ndelay = 9000\n[widgets.labels.animated]";
        let state = state_with_input(PromptKind::Secret, "abc");
        let scene = scene_with(&state, config, 1920, 1080);
        assert_eq!(scene.rects[0].fill.a, 1.0);
    }

    #[test]
    fn glass_rests_in_place_while_it_is_animated() {
        let config = "[widgets.clock]\nglass = true\ncolor = \"#ffffff/50\"\nshadow_color = \"text\"\n\
            shadow_offset = [2, 4]\nshadow_blur = 20\n\
            enter = { effect = \"slide-down\", distance = 300, scale = 0.1 }\n\
            [widgets.labels.animated]\nvisible = false";
        let mut state = state_with_input(PromptKind::Secret, "");
        let start = scene_with(&state, config, 1920, 1080);
        assert!(start.texts.iter().all(|t| t.text != "12:34"));
        let clock = &start.glass[0];
        assert_eq!((clock.text.y, clock.text.size), (367.0, 128.0));
        assert_eq!((clock.offset, clock.opacity), ([0.0, -300.0], 0.0));
        assert!((clock.zoom - 0.1).abs() < 1e-5);
        assert_eq!((clock.shadow.offset, clock.shadow.blur), ([2.0, 4.0], 20.0));
        assert_eq!(clock.shadow.color.a, 1.0);
        assert!((clock.text.color.a - 0.5).abs() < 1e-5);
        (0..100).for_each(|_| state.step(0.01));
        let rest = scene_with(&state, config, 1920, 1080);
        assert_eq!(rest.glass[0].text, clock.text);
        assert_eq!((rest.glass[0].opacity, rest.glass[0].zoom), (1.0, 1.0));
    }

    #[test]
    fn an_idle_field_is_a_small_pill_with_a_lock() {
        let config = "[widgets.input]\nidle_width = 50\nwidth = 300";
        let mut state = state_with_input(PromptKind::Secret, "");
        let idle = scene_with(&state, config, 1920, 1080);
        assert_eq!((idle.rects[0].width, idle.rects[0].x), (50.0, 935.0));
        assert!(idle.icons.iter().any(|i| i.kind == IconKind::Lock));
        assert_eq!(find(&idle, "Password").color.a, 0.0);
        state.on_key(Key::Text('a'));
        (0..200).for_each(|_| state.step(0.01));
        let open = scene_with(&state, config, 1920, 1080);
        assert_eq!(open.rects[0].width, 50.0);
        assert!(open.icons.iter().all(|i| i.kind != IconKind::Lock));
    }

    #[test]
    fn a_pill_grows_with_what_it_shows() {
        let config = "[widgets.input]\nidle_width = 50\nwidth = 300\ndot_spacing = 20";
        let mut state = state_with_input(PromptKind::Secret, "");
        let width = |state: &UiState| scene_with(state, config, 1920, 1080).rects[0].width;
        let settle = |state: &mut UiState| (0..200).for_each(|_| state.step(0.01));
        for expected in [50.0, 70.0, 90.0] {
            state.on_key(Key::Text('a'));
            settle(&mut state);
            assert_eq!(width(&state), expected);
        }
        state.on_key(Key::Text('a'));
        state.step(0.02);
        assert!((90.1..109.9).contains(&width(&state)), "it glides");
        (0..50).for_each(|_| drop(state.on_key(Key::Text('a'))));
        settle(&mut state);
        assert_eq!(width(&state), 300.0);
        state.on_key(Key::Enter);
        settle(&mut state);
        assert!((100.0..300.0).contains(&width(&state)), "it fits the text");
    }
}
