//! Appearance and placement of everything on screen.
//!
//! Lengths are pixels on a 1080 pixel high output and scale with the real one.

use std::{collections::BTreeMap, path::PathBuf};

use serde::Deserialize;

use crate::{axes::Axes, clock, colors::ColorRef, motion::Enter, scene::TextAlign};

/// Where a widget is placed. Its own matching point is put there: `top-left` aligns the top left
/// corner of the widget with that of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
    /// The middle of the clock; moves and scales along with it.
    Clock,
    /// The middle of the input field; moves and scales along with it.
    Input,
}

impl Anchor {
    /// Fractions of the screen, or `None` for another widget.
    pub fn on_screen(self) -> Option<(f32, f32)> {
        Some(match self {
            Self::TopLeft => (0.0, 0.0),
            Self::Top => (0.5, 0.0),
            Self::TopRight => (1.0, 0.0),
            Self::Left => (0.0, 0.5),
            Self::Center => (0.5, 0.5),
            Self::Right => (1.0, 0.5),
            Self::BottomLeft => (0.0, 1.0),
            Self::Bottom => (0.5, 1.0),
            Self::BottomRight => (1.0, 1.0),
            Self::Clock | Self::Input => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

/// How the dots react to a keystroke.
/// Which side the lines of a text share.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineAlign {
    /// The side that the text is anchored by.
    #[default]
    Auto,
    Left,
    Center,
    Right,
}

impl LineAlign {
    pub fn resolve(self, anchored: TextAlign) -> TextAlign {
        match self {
            Self::Auto => anchored,
            Self::Left => TextAlign::Left,
            Self::Center => TextAlign::Center,
            Self::Right => TextAlign::Right,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TypingIndicator {
    None,
    /// The new dot grows with a small bounce.
    #[default]
    Pop,
    /// The new dot drops into place.
    Drop,
    /// All dots swell.
    Pulse,
}

fn color(text: &str) -> ColorRef {
    ColorRef::parse(text).expect("the default colours are valid")
}

macro_rules! config {
    ($(#[$meta:meta])* $name:ident {
        $($(#[$field_meta:meta])* $field:ident: $type:ty = $default:expr,)*
    }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct $name {
            $($(#[$field_meta])* pub $field: $type,)*
        }

        impl Default for $name {
            fn default() -> Self {
                Self { $($field: $default,)* }
            }
        }
    };
}

/// What all text widgets have in common.
#[derive(Debug, Clone, Copy)]
pub struct TextStyle<'a> {
    pub visible: bool,
    pub anchor: Anchor,
    pub offset: [f32; 2],
    pub scale: f32,
    pub opacity: f32,
    pub font: &'a str,
    pub axes: &'a Axes,
    pub size: f32,
    pub weight: u16,
    pub line_height: f32,
    pub letter_spacing: f32,
    pub text_align: LineAlign,
    pub figlet: &'a str,
    pub color: ColorRef,
    pub shadow_color: ColorRef,
    pub shadow_offset: [f32; 2],
    pub shadow_blur: f32,
    pub glass: bool,
    /// `None` if the caller animates it.
    pub enter: Option<&'a Enter>,
}

macro_rules! text_widget {
    ($(#[$meta:meta])* $name:ident {
        anchor = $anchor:expr, offset = $offset:expr, size = $size:expr, weight = $weight:expr,
        color = $color:expr,
        $($(#[$field_meta:meta])* $field:ident: $type:ty = $default:expr,)*
    }) => {
        config! {
            $(#[$meta])*
            $name {
                visible: bool = true,
                /// Outputs that show it; empty for `widgets.monitors`.
                monitors: Vec<String> = Vec::new(),
                anchor: Anchor = $anchor,
                /// Right and down from the anchor.
                offset: [f32; 2] = $offset,
                scale: f32 = 1.0,
                opacity: f32 = 1.0,
                /// Empty for `widgets.font`.
                font: String = String::new(),
                /// Of a variable font, on top of `widgets.axes`.
                axes: Axes = Axes::default(),
                size: f32 = $size,
                weight: u16 = $weight,
                /// Between two lines, as a multiple of `size`.
                line_height: f32 = 1.2,
                /// Added between two characters, as a multiple of `size`.
                letter_spacing: f32 = 0.0,
                text_align: LineAlign = LineAlign::default(),
                /// Name or path of a figlet font that makes big letters of small ones; empty for none.
                figlet: String = String::new(),
                color: ColorRef = color($color),
                /// Transparent for none.
                shadow_color: ColorRef = ColorRef::TRANSPARENT,
                /// Right and down from the text.
                shadow_offset: [f32; 2] = [0.0, 0.0],
                /// How far the shadow spreads.
                shadow_blur: f32 = 0.0,
                /// Fills the text with the blurred background, tinted by `color`. Has no shadow.
                glass: bool = false,
                enter: Enter = Enter::default(),
                $($(#[$field_meta])* $field: $type = $default,)*
            }
        }

        impl $name {
            pub fn style(&self) -> TextStyle<'_> {
                TextStyle {
                    visible: self.visible,
                    anchor: self.anchor,
                    offset: self.offset,
                    scale: self.scale,
                    opacity: self.opacity,
                    font: &self.font,
                    axes: &self.axes,
                    size: self.size,
                    weight: self.weight,
                    line_height: self.line_height,
                    letter_spacing: self.letter_spacing,
                    text_align: self.text_align,
                    figlet: &self.figlet,
                    color: self.color,
                    shadow_color: self.shadow_color,
                    shadow_offset: self.shadow_offset,
                    shadow_blur: self.shadow_blur,
                    glass: self.glass,
                    enter: Some(&self.enter),
                }
            }
        }
    };
}

text_widget! {
    Clock {
        anchor = Anchor::Center, offset = [0.0, -173.0], size = 128.0, weight = 600,
        color = "text",
        /// strftime format.
        format: String = "%H:%M".into(),
    }
}

text_widget! {
    Date {
        anchor = Anchor::Clock, offset = [0.0, 96.0], size = 26.0, weight = 400,
        color = "muted",
        /// strftime format.
        format: String = "%A, %-d %B".into(),
    }
}

text_widget! {
    Username {
        anchor = Anchor::Input, offset = [0.0, -58.0], size = 22.0, weight = 500,
        color = "text",
    }
}

text_widget! {
    /// Errors, notices and the Caps Lock warning.
    Message {
        anchor = Anchor::Input, offset = [0.0, 60.0], size = 18.0, weight = 400,
        color = "text",
        error_color: ColorRef = color("error"),
        caps_lock_color: ColorRef = color("muted"),
    }
}

text_widget! {
    /// An additional text: either a time or the output of a command.
    Label {
        anchor = Anchor::Center, offset = [0.0, 0.0], size = 20.0, weight = 400,
        color = "text",
        /// strftime format.
        format: String = String::new(),
        /// Program and arguments, without a shell.
        command: Vec<String> = Vec::new(),
        /// Keeps the lines and spaces of the output.
        multiline: bool = false,
        /// Seconds between two runs of the command; 0 runs it once.
        interval: u32 = 0,
    }
}

config! {
    /// The password field.
    Input {
        /// Shows the field only from the first typed character on.
        hide_when_empty: bool = false,
        monitors: Vec<String> = Vec::new(),
        anchor: Anchor = Anchor::Center,
        /// Right and down from the anchor.
        offset: [f32; 2] = [0.0, 130.0],
        scale: f32 = 1.0,
        opacity: f32 = 1.0,
        width: f32 = 340.0,
        /// While waiting for a password, with a lock instead of the placeholder; 0 for `width`.
        idle_width: f32 = 0.0,
        height: f32 = 56.0,
        /// Half the height makes a pill.
        radius: f32 = 28.0,
        fill: ColorRef = color("field"),
        border_width: f32 = 2.0,
        border_color: ColorRef = color("muted/35"),
        /// While typing.
        active_color: ColorRef = color("accent"),
        /// After a wrong password.
        error_color: ColorRef = color("error"),
        /// Covers `fill` after a wrong password; transparent for no change.
        error_fill: ColorRef = ColorRef::TRANSPARENT,
        /// Empty for `widgets.font`.
        font: String = String::new(),
        axes: Axes = Axes::default(),
        size: f32 = 20.0,
        weight: u16 = 400,
        /// Visible answers, such as the username.
        text_color: ColorRef = color("text"),
        placeholder_color: ColorRef = color("muted"),
        dot_color: ColorRef = color("text"),
        dot_size: f32 = 10.0,
        /// Between the centres of two dots.
        dot_spacing: f32 = 20.0,
        typing_indicator: TypingIndicator = TypingIndicator::default(),
        enter: Enter = Enter::default(),
    }
}

config! {
    /// A picture: either a file or what a command names.
    Image {
        visible: bool = true,
        monitors: Vec<String> = Vec::new(),
        anchor: Anchor = Anchor::Center,
        /// Right and down from the anchor.
        offset: [f32; 2] = [0.0, 0.0],
        scale: f32 = 1.0,
        opacity: f32 = 1.0,
        path: PathBuf = PathBuf::new(),
        /// Program and arguments, without a shell; prints a path.
        command: Vec<String> = Vec::new(),
        /// Seconds between two runs of the command; 0 runs it once.
        interval: u32 = 0,
        /// The image is cropped to this shape.
        width: f32 = 100.0,
        height: f32 = 100.0,
        /// Half the size makes a circle.
        radius: f32 = 0.0,
        border_width: f32 = 0.0,
        border_color: ColorRef = color("muted/35"),
        enter: Enter = Enter::default(),
    }
}

config! {
    /// A rectangle behind the other widgets.
    Shape {
        visible: bool = true,
        monitors: Vec<String> = Vec::new(),
        anchor: Anchor = Anchor::Center,
        /// Right and down from the anchor.
        offset: [f32; 2] = [0.0, 0.0],
        scale: f32 = 1.0,
        opacity: f32 = 1.0,
        width: f32 = 400.0,
        height: f32 = 200.0,
        /// Half the size makes a circle.
        radius: f32 = 0.0,
        fill: ColorRef = color("field"),
        border_width: f32 = 0.0,
        border_color: ColorRef = color("muted/35"),
        enter: Enter = Enter::default(),
    }
}

config! {
    /// What is playing, with buttons to control it.
    Music {
        visible: bool = false,
        monitors: Vec<String> = Vec::new(),
        anchor: Anchor = Anchor::Bottom,
        /// Right and down from the anchor.
        offset: [f32; 2] = [0.0, -40.0],
        scale: f32 = 1.0,
        opacity: f32 = 1.0,
        width: f32 = 500.0,
        radius: f32 = 10.0,
        fill: ColorRef = color("field/60"),
        border_width: f32 = 0.0,
        border_color: ColorRef = color("muted/35"),
        /// The parts that can be left out.
        cover: bool = true,
        progress: bool = true,
        controls: bool = true,
        cover_radius: f32 = 5.0,
        /// Empty for `widgets.font`.
        font: String = String::new(),
        axes: Axes = Axes::default(),
        /// Of the title and the buttons.
        color: ColorRef = color("text"),
        muted_color: ColorRef = color("muted"),
        progress_color: ColorRef = color("text"),
        /// Names as listed by `playerctl -l`, the preferred first; empty for any.
        players: Vec<String> = Vec::new(),
        enter: Enter = Enter::default(),
    }
}

config! {
    /// The gear and its popover.
    Settings {
        /// Hides only the gear; `Ctrl+,` still works.
        visible: bool = true,
        monitors: Vec<String> = Vec::new(),
        anchor: Corner = Corner::default(),
        /// Distance from both screen edges.
        margin: f32 = 32.0,
        /// Scales the popover too.
        scale: f32 = 1.0,
        /// Of the gear alone.
        opacity: f32 = 1.0,
        size: f32 = 26.0,
        color: ColorRef = color("muted"),
        /// While the popover is open or the pointer is on the gear.
        active_color: ColorRef = color("text"),
        /// Of the popover; empty for `widgets.font`.
        font: String = String::new(),
        axes: Axes = Axes::default(),
        /// Corner radius of the popover.
        radius: f32 = 18.0,
        /// Of the gear.
        enter: Enter = Enter::default(),
    }
}

config! {
    Widgets {
        /// Family of every widget without its own.
        font: String = "sans-serif".into(),
        /// Settings of a variable font besides the weight, by the tag of the axis.
        axes: Axes = Axes::default(),
        /// Names of the outputs that show the widgets, like `DP-1`; empty for all.
        monitors: Vec<String> = Vec::new(),
        /// Applies on top of each widget's own, and to the offsets.
        scale: f32 = 1.0,
        /// Applies on top of each widget's own.
        opacity: f32 = 1.0,
        clock: Clock = Clock::default(),
        date: Date = Date::default(),
        username: Username = Username::default(),
        input: Input = Input::default(),
        message: Message = Message::default(),
        settings: Settings = Settings::default(),
        /// Additional texts by a name of their own.
        labels: BTreeMap<String, Label> = BTreeMap::new(),
        /// Pictures by a name of their own.
        images: BTreeMap<String, Image> = BTreeMap::new(),
        /// Rectangles by a name of their own.
        shapes: BTreeMap<String, Shape> = BTreeMap::new(),
        music: Music = Music::default(),
    }
}

impl Widgets {
    pub fn font<'a>(&'a self, own: &'a str) -> &'a str {
        if own.is_empty() { &self.font } else { own }
    }

    pub fn axes(&self, own: &Axes) -> Axes {
        own.over(&self.axes)
    }

    /// The widgets as the output `name` shows them, with those that belong to others hidden. What is
    /// only for outputs that are not `connected` shows everywhere, so that unplugging a monitor
    /// cannot hide the password field.
    pub fn on_monitor(&self, name: Option<&str>, connected: &[String]) -> Self {
        let mut widgets = self.clone();
        let Some(name) = name else { return widgets };
        let shows = |own: &[String]| {
            let wanted = if own.is_empty() { &self.monitors } else { own };
            !wanted.iter().any(|w| connected.contains(w)) || wanted.iter().any(|w| w == name)
        };
        let show = |visible: &mut bool, own: &[String]| *visible &= shows(own);
        show(&mut widgets.clock.visible, &self.clock.monitors);
        show(&mut widgets.date.visible, &self.date.monitors);
        show(&mut widgets.username.visible, &self.username.monitors);
        show(&mut widgets.message.visible, &self.message.monitors);
        show(&mut widgets.settings.visible, &self.settings.monitors);
        show(&mut widgets.music.visible, &self.music.monitors);
        for label in widgets.labels.values_mut() {
            label.visible &= shows(&label.monitors);
        }
        for image in widgets.images.values_mut() {
            image.visible &= shows(&image.monitors);
        }
        for shape in widgets.shapes.values_mut() {
            shape.visible &= shows(&shape.monitors);
        }
        // It has no `visible`, because it has to be somewhere.
        if !shows(&self.input.monitors) {
            widgets.input.opacity = 0.0;
        }
        widgets
    }

    /// Every configured family with the axes set next to it; a font used by several widgets repeats.
    pub fn fonts(&self) -> Vec<(&str, &Axes)> {
        let widgets = [
            (&self.font, &self.axes),
            (&self.clock.font, &self.clock.axes),
            (&self.date.font, &self.date.axes),
            (&self.username.font, &self.username.axes),
            (&self.message.font, &self.message.axes),
            (&self.input.font, &self.input.axes),
            (&self.settings.font, &self.settings.axes),
            (&self.music.font, &self.music.axes),
        ];
        let labels = self.labels.values().map(|label| (&label.font, &label.axes));
        widgets
            .into_iter()
            .chain(labels)
            .map(|(font, axes)| (self.font(font), axes))
            .collect()
    }

    /// The figlet fonts in use, which may repeat.
    pub(crate) fn figlets(&self) -> impl Iterator<Item = &str> {
        [
            &self.clock.figlet,
            &self.date.figlet,
            &self.username.figlet,
            &self.message.figlet,
        ]
        .into_iter()
        .chain(self.labels.values().map(|label| &label.figlet))
        .map(String::as_str)
        .filter(|font| !font.is_empty())
    }

    pub(crate) fn figlets_mut(&mut self) -> impl Iterator<Item = &mut String> {
        [
            &mut self.clock.figlet,
            &mut self.date.figlet,
            &mut self.username.figlet,
            &mut self.message.figlet,
        ]
        .into_iter()
        .chain(self.labels.values_mut().map(|label| &mut label.figlet))
    }

    fn enters(&self) -> impl Iterator<Item = (String, &Enter)> {
        let widgets = [
            ("clock", &self.clock.enter),
            ("date", &self.date.enter),
            ("username", &self.username.enter),
            ("message", &self.message.enter),
            ("input", &self.input.enter),
            ("settings", &self.settings.enter),
            ("music", &self.music.enter),
        ];
        let labels = self
            .labels
            .iter()
            .map(|(name, label)| (format!("labels.{name}"), &label.enter));
        let images = self
            .images
            .iter()
            .map(|(name, image)| (format!("images.{name}"), &image.enter));
        let shapes = self
            .shapes
            .iter()
            .map(|(name, shape)| (format!("shapes.{name}"), &shape.enter));
        widgets
            .into_iter()
            .map(|(name, enter)| (name.to_owned(), enter))
            .chain(labels)
            .chain(images)
            .chain(shapes)
    }

    /// Milliseconds until every widget is at rest, at normal speed.
    pub fn entrance_end(&self) -> u32 {
        self.enters()
            .map(|(_, enter)| enter.end())
            .max()
            .unwrap_or(0)
    }

    /// Returns what is wrong.
    pub(crate) fn validate(&self) -> Result<(), String> {
        let labels = || {
            self.labels
                .iter()
                .map(|(name, label)| (format!("labels.{name}"), label))
        };
        let formats = [
            ("clock".to_owned(), &self.clock.format),
            ("date".to_owned(), &self.date.format),
        ];
        for (name, format) in formats
            .into_iter()
            .chain(labels().map(|(name, label)| (name, &label.format)))
        {
            if !clock::is_valid_format(format) {
                return Err(format!(
                    "widgets.{name}.format: `{format}` is not a valid time format"
                ));
            }
        }
        for (name, label) in labels() {
            if !label.format.is_empty() && !label.command.is_empty() {
                return Err(format!(
                    "widgets.{name} can have a `format` or a `command`, not both"
                ));
            }
        }
        for (name, image) in &self.images {
            if image.path.as_os_str().is_empty() == image.command.is_empty() {
                return Err(format!(
                    "widgets.images.{name} needs either a `path` or a `command`"
                ));
            }
            // The greeter and the lockscreen run in different directories.
            if image.command.is_empty() && !image.path.is_absolute() {
                return Err(format!(
                    "widgets.images.{name}.path must be an absolute path"
                ));
            }
        }
        for font in self.figlets() {
            if font.contains('/') && !font.starts_with('/') {
                return Err(format!(
                    "widgets: the figlet font `{font}` must be a name or an absolute path"
                ));
            }
        }
        for (name, anchor) in [
            ("clock", self.clock.anchor),
            ("input", self.input.anchor),
            ("music", self.music.anchor),
        ] {
            if anchor.on_screen().is_none() {
                return Err(format!(
                    "widgets.{name}.anchor must be a place on the screen, not a widget"
                ));
            }
        }
        let (input, settings, music) = (&self.input, &self.settings, &self.music);
        let texts = [
            ("clock".to_owned(), self.clock.style()),
            ("date".to_owned(), self.date.style()),
            ("username".to_owned(), self.username.style()),
            ("message".to_owned(), self.message.style()),
        ];
        let mut limits = vec![
            ("scale".to_owned(), self.scale, 0.1, 10.0),
            ("opacity".to_owned(), self.opacity, 0.0, 1.0),
        ];
        for (name, text) in texts
            .into_iter()
            .chain(labels().map(|(name, label)| (name, label.style())))
        {
            let shadow_offset = format!("{name}.shadow_offset");
            limits.extend([
                (format!("{name}.offset"), text.offset[0], -1e4, 1e4),
                (format!("{name}.offset"), text.offset[1], -1e4, 1e4),
                (format!("{name}.scale"), text.scale, 0.1, 10.0),
                (format!("{name}.opacity"), text.opacity, 0.0, 1.0),
                (format!("{name}.size"), text.size, 1.0, 600.0),
                (format!("{name}.weight"), text.weight.into(), 100.0, 900.0),
                (format!("{name}.line_height"), text.line_height, 0.1, 10.0),
                (
                    format!("{name}.letter_spacing"),
                    text.letter_spacing,
                    -0.5,
                    5.0,
                ),
                (format!("{name}.shadow_blur"), text.shadow_blur, 0.0, 200.0),
                (shadow_offset.clone(), text.shadow_offset[0], -1e3, 1e3),
                (shadow_offset, text.shadow_offset[1], -1e3, 1e3),
            ]);
        }
        limits.extend(
            [
                ("input.offset", input.offset[0], -1e4, 1e4),
                ("input.offset", input.offset[1], -1e4, 1e4),
                ("input.scale", input.scale, 0.1, 10.0),
                ("input.opacity", input.opacity, 0.0, 1.0),
                ("input.width", input.width, 100.0, 2000.0),
                ("input.idle_width", input.idle_width, 0.0, 2000.0),
                ("input.height", input.height, 24.0, 400.0),
                ("input.radius", input.radius, 0.0, 200.0),
                ("input.border_width", input.border_width, 0.0, 50.0),
                ("input.size", input.size, 1.0, 200.0),
                ("input.weight", input.weight.into(), 100.0, 900.0),
                ("input.dot_size", input.dot_size, 1.0, 100.0),
                ("input.dot_spacing", input.dot_spacing, 1.0, 200.0),
                ("music.offset", music.offset[0], -1e4, 1e4),
                ("music.offset", music.offset[1], -1e4, 1e4),
                ("music.scale", music.scale, 0.1, 10.0),
                ("music.opacity", music.opacity, 0.0, 1.0),
                ("music.width", music.width, 360.0, 2000.0),
                ("music.radius", music.radius, 0.0, 200.0),
                ("music.border_width", music.border_width, 0.0, 50.0),
                ("music.cover_radius", music.cover_radius, 0.0, 200.0),
                ("settings.margin", settings.margin, 0.0, 400.0),
                ("settings.scale", settings.scale, 0.1, 10.0),
                ("settings.opacity", settings.opacity, 0.0, 1.0),
                ("settings.size", settings.size, 12.0, 100.0),
                ("settings.radius", settings.radius, 0.0, 100.0),
            ]
            .map(|(name, value, min, max)| (name.to_owned(), value, min, max)),
        );
        for (name, image) in &self.images {
            limits.extend(
                [
                    ("offset", image.offset[0], -1e4, 1e4),
                    ("offset", image.offset[1], -1e4, 1e4),
                    ("scale", image.scale, 0.1, 10.0),
                    ("opacity", image.opacity, 0.0, 1.0),
                    ("width", image.width, 1.0, 2000.0),
                    ("height", image.height, 1.0, 2000.0),
                    ("radius", image.radius, 0.0, 1000.0),
                    ("border_width", image.border_width, 0.0, 50.0),
                ]
                .map(|(key, value, min, max)| (format!("images.{name}.{key}"), value, min, max)),
            );
        }
        for (name, shape) in &self.shapes {
            limits.extend(
                [
                    ("offset", shape.offset[0], -1e4, 1e4),
                    ("offset", shape.offset[1], -1e4, 1e4),
                    ("scale", shape.scale, 0.1, 10.0),
                    ("opacity", shape.opacity, 0.0, 1.0),
                    ("width", shape.width, 1.0, 1e4),
                    ("height", shape.height, 1.0, 1e4),
                    ("radius", shape.radius, 0.0, 5000.0),
                    ("border_width", shape.border_width, 0.0, 50.0),
                ]
                .map(|(key, value, min, max)| (format!("shapes.{name}.{key}"), value, min, max)),
            );
        }
        for (name, enter) in self.enters() {
            limits.extend([
                (format!("{name}.enter.delay"), enter.delay as f32, 0.0, 6e4),
                (
                    format!("{name}.enter.duration"),
                    enter.duration as f32,
                    0.0,
                    6e4,
                ),
                (format!("{name}.enter.distance"), enter.distance, 0.0, 1e4),
                (
                    format!("{name}.enter.scale"),
                    enter.scale.unwrap_or(1.0),
                    0.0,
                    10.0,
                ),
            ]);
        }
        for (name, value, min, max) in limits {
            if !(min..=max).contains(&value) {
                return Err(format!("widgets.{name} must be between {min} and {max}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::Config;

    #[test]
    fn widgets_show_only_on_their_monitors() {
        let text = "[widgets]\nmonitors = [\"DP-1\"]\n[widgets.date]\nmonitors = [\"DP-2\"]\n\
                    [widgets.labels.a]\nformat = \"%H\"\nmonitors = [\"DP-1\", \"DP-2\"]";
        let widgets = Config::parse(text, None).unwrap().widgets;
        let shown = |name, connected: &[&str]| {
            let connected: Vec<_> = connected.iter().map(ToString::to_string).collect();
            let w = widgets.on_monitor(name, &connected);
            let input = w.input.opacity > 0.0;
            (
                w.clock.visible,
                input,
                w.date.visible,
                w.labels["a"].visible,
            )
        };
        let both = ["DP-1", "DP-2"];
        assert_eq!(shown(Some("DP-1"), &both), (true, true, false, true));
        assert_eq!(shown(Some("DP-2"), &both), (false, false, true, true));
        // Its own monitor is gone.
        assert_eq!(shown(Some("DP-2"), &["DP-2"]), (true, true, true, true));
        assert_eq!(
            shown(Some("HDMI-A-1"), &["HDMI-A-1"]),
            (true, true, true, true)
        );
        assert_eq!(shown(None, &both), (true, true, true, true));
    }
}
