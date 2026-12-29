//! Turns the UI state into a [`Scene`] for one output.

use crate::{
    auth::{MessageKind, PromptKind},
    config::{Config, TypingIndicator},
    menu::Menu,
    scene::{BackdropInputs, Color, RectShape, Scene, TextAlign, TextRun},
    state::{Phase, UiState},
};

const DOT_SIZE: f32 = 10.0;
const DOT_SPACING: f32 = 20.0;
/// Generous average for the 20 pixel text in the field.
const CHAR_WIDTH: f32 = 14.0;

pub struct ClockText {
    pub time: String,
    pub date: String,
}

/// Physical pixels per authored one. Sizes are authored for a 1080 pixel high output, which also
/// covers HiDPI because the dimensions are physical.
pub(crate) fn unit(width: f32, height: f32) -> f32 {
    (height / 1080.0).min(width / 1000.0).max(0.3)
}

/// Lays the UI out for a `width` x `height` pixel output. The gear shows on every output, the popover
/// only where `shows_popover` is set.
pub fn build_scene(
    state: &UiState,
    (menu, shows_popover): (&Menu, bool),
    config: &Config,
    clock: &ClockText,
    backdrop: BackdropInputs,
    width: u32,
    height: u32,
) -> Scene {
    let (width, height) = (width as f32, height as f32);
    let unit = unit(width, height);
    let (theme, layout) = (&config.theme, &config.layout);
    let gap = layout.spacing * unit;
    let center = width / 2.0;
    let mut rects = Vec::new();
    let mut texts = Vec::new();

    let mut text = |text: String, x: f32, y: f32, size: f32, weight: u16, color: Color| {
        if !text.is_empty() {
            texts.push(TextRun {
                text,
                x,
                y,
                size: size * unit,
                family: theme.font_family.clone(),
                weight,
                color,
                align: TextAlign::Center,
            });
        }
    };

    let clock_y = height * layout.clock_position;
    text(
        clock.time.clone(),
        center,
        clock_y,
        layout.clock_size,
        600,
        theme.text,
    );
    text(
        clock.date.clone(),
        center,
        clock_y + layout.clock_size * 0.5 * unit + 32.0 * gap,
        layout.date_size,
        400,
        theme.muted,
    );

    let field_y = height * layout.input_position;
    let field_x = center + state.shake() * 14.0 * unit;
    let is_error = matches!(state.message(), Some(m) if m.kind == MessageKind::Error);
    if let Some(name) = state.username() {
        text(
            name.to_owned(),
            center,
            field_y - layout.input_height * 0.5 * unit - 30.0 * gap,
            22.0,
            500,
            theme.text,
        );
    }

    let border = if is_error {
        theme.error
    } else {
        theme
            .muted
            .fade(0.35)
            .mix(theme.accent, state.typing_energy())
    };
    let (field_width, field_height) = (layout.input_width, layout.input_height);
    rects.push(RectShape {
        x: field_x - field_width / 2.0 * unit,
        y: field_y - field_height / 2.0 * unit,
        width: field_width * unit,
        height: field_height * unit,
        radius: layout.input_radius * unit,
        fill: theme.field,
        border_width: 2.0 * unit,
        border,
    });

    match state.visible_input() {
        Some(input) if !input.is_empty() => {
            // Keep the end in view, where the typing happens.
            let visible = (field_width / CHAR_WIDTH) as usize;
            let skip = input.chars().count().saturating_sub(visible);
            let tail = input.chars().skip(skip).collect();
            text(tail, field_x, field_y, 20.0, 400, theme.text);
        }
        None if state.input_len() > 0 => {
            let max = ((field_width - field_height).max(DOT_SPACING) / DOT_SPACING) as usize;
            let count = state.input_len().min(max);
            let indicator = theme.typing_indicator;
            let arrival = state.entrance();
            let first = field_x - (count - 1) as f32 * DOT_SPACING / 2.0 * unit;
            rects.extend((0..count).map(|i| {
                let is_new = i == count - 1;
                let (mut size, mut y, mut fill) = (DOT_SIZE * unit, field_y, theme.text);
                match indicator {
                    TypingIndicator::Pop if is_new => size *= arrival.max(0.0),
                    TypingIndicator::Drop if is_new => {
                        y -= (1.0 - arrival) * 16.0 * unit;
                        fill = fill.fade(arrival);
                    }
                    TypingIndicator::Pulse => size += 4.0 * state.typing_energy() * unit,
                    _ => {}
                }
                RectShape {
                    x: first + i as f32 * DOT_SPACING * unit - size / 2.0,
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
        _ => text(placeholder(state), field_x, field_y, 20.0, 400, theme.muted),
    }

    let mut line_y = field_y + field_height * 0.5 * unit + 32.0 * gap;
    if let Some(message) = state.message() {
        let color = if is_error { theme.error } else { theme.text };
        text(message.text.clone(), center, line_y, 18.0, 400, color);
        line_y += 30.0 * gap.max(unit * 0.8);
    }
    if state.caps_lock() {
        text(
            "Caps Lock is on".into(),
            center,
            line_y,
            16.0,
            400,
            theme.muted,
        );
    }

    let mut icons = Vec::new();
    if let Some((highlight, gear)) = menu.draw_gear(&config.settings, theme, (width, height)) {
        rects.push(highlight);
        icons.push(gear);
    }
    let overlay = shows_popover
        .then(|| menu.draw_popover(&config.settings, theme, (width, height)))
        .flatten();

    Scene {
        background: theme.background,
        backdrop,
        rects,
        icons,
        texts,
        overlay,
    }
}

fn placeholder(state: &UiState) -> String {
    match state.phase() {
        Phase::Username => "Username".into(),
        Phase::Prompt { kind, label } => match label.trim_end_matches([':', ' ']) {
            "" if *kind == PromptKind::Secret => "Password".into(),
            label => label.to_owned(),
        },
        Phase::Connecting => "Password".into(),
        Phase::Verifying => "Verifying…".into(),
        Phase::Retry => "Press Enter to try again".into(),
        Phase::Finished => "Welcome".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AuthStep, Key, SessionCapabilities};

    fn clock() -> ClockText {
        ClockText {
            time: "12:34".into(),
            date: String::new(),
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
        build_scene(
            state,
            (&Menu::new(Vec::new()), true),
            &Config::default(),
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
    fn shows_the_prompt_label_without_its_colon() {
        let scene = scene(&state_with_input(PromptKind::Secret, ""), 1920, 1080);
        assert!(scene.texts.iter().any(|t| t.text == "Password"));
    }

    #[test]
    fn visible_answers_are_shown() {
        let scene = scene(&state_with_input(PromptKind::Visible, "123456"), 1920, 1080);
        assert!(scene.texts.iter().any(|t| t.text == "123456"));
    }
}
