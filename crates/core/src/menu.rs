//! The settings popover: what it lists, where it goes and how it reacts.

use crate::{
    config::{Config, PowerAction},
    layout::unit,
    scene::{Color, Icon, IconKind, Overlay, RectShape, TextAlign, TextLayout, TextRun},
    spring::Spring,
    widgets::Corner,
};

const PANEL_WIDTH: f32 = 320.0;
const PADDING: f32 = 10.0;
const TITLE_HEIGHT: f32 = 34.0;
const ROW_HEIGHT: f32 = 38.0;
/// Between the gear and the panel.
const GAP: f32 = 14.0;
/// How much larger than the gear its clickable area is, on every side.
const GEAR_PADDING: f32 = 10.0;
/// Longer sections scroll.
const MAX_ROWS: usize = 6;
const MAX_LABEL_CHARS: usize = 30;

/// What an entry does when it is activated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    User(String),
    /// Index into the caller's list.
    Session(usize),
    /// Index into the caller's list.
    Background(usize),
    /// XKB group.
    KeyboardLayout(u32),
    Power(PowerAction),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    pub choice: Choice,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub items: Vec<Item>,
    /// The entry with the check mark.
    pub selected: Option<usize>,
}

/// Section and item index.
pub type Position = (usize, usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Gear,
    Item(Position),
    /// The panel between the entries.
    Panel,
    Outside,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl Area {
    fn contains(&self, x: f32, y: f32) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }

    fn shape(&self, radius: f32, fill: Color) -> RectShape {
        RectShape {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
            radius,
            fill,
            border_width: 0.0,
            border: Color::TRANSPARENT,
        }
    }
}

/// The part of a section that is on screen.
#[derive(Debug)]
struct VisibleSection {
    index: usize,
    title: Area,
    first: usize,
    rows: Vec<Area>,
}

/// Where everything is on one output once the popover is fully open.
#[derive(Debug)]
struct Geometry {
    unit: f32,
    gear: Area,
    panel: Area,
    sections: Vec<VisibleSection>,
}

#[derive(Debug)]
pub struct Menu {
    sections: Vec<Section>,
    /// First visible entry of each section.
    scroll: Vec<usize>,
    is_open: bool,
    /// `0.0` closed, `1.0` open; overshoots.
    progress: Spring,
    /// Moved with the keyboard, and what Enter activates.
    focus: Option<Position>,
    hover: Target,
    /// The power action that runs when it is activated once more.
    armed: Option<PowerAction>,
}

impl Menu {
    pub fn new(sections: Vec<Section>) -> Self {
        Self {
            scroll: vec![0; sections.len()],
            sections,
            is_open: false,
            progress: Spring::new(0.0, 420.0, 0.72),
            focus: None,
            hover: Target::Outside,
            armed: None,
        }
    }

    /// Without entries there is no gear either.
    pub fn is_empty(&self) -> bool {
        self.sections.iter().all(|s| s.items.is_empty())
    }

    pub fn is_open(&self) -> bool {
        self.is_open
    }

    /// Whether anything of the popover shows, which it still does while closing.
    pub fn is_visible(&self) -> bool {
        self.is_open || self.progress.value > 0.0
    }

    pub fn is_animating(&self) -> bool {
        !self.progress.is_settled()
    }

    pub fn step(&mut self, dt: f32) {
        self.progress.step(dt);
        // Closing ends at the first touch; a bounce would make the card flash up again.
        if !self.is_open && self.progress.value <= 0.0 {
            self.progress.value = 0.0;
            self.progress.velocity = 0.0;
        }
    }

    pub fn toggle(&mut self) {
        if self.is_open {
            self.close();
        } else if !self.is_empty() {
            self.is_open = true;
            self.progress.target = 1.0;
            self.scroll = self
                .sections
                .iter()
                .map(|s| s.selected.unwrap_or(0))
                .collect();
        }
    }

    pub fn close(&mut self) {
        self.is_open = false;
        self.progress.target = 0.0;
        self.clear_focus();
    }

    pub fn clear_focus(&mut self) {
        self.focus = None;
        self.armed = None;
    }

    /// Replaces the section at `index`; one that does not exist is ignored.
    pub fn set_section(&mut self, index: usize, section: Section) {
        if let Some(old) = self.sections.get_mut(index) {
            *old = section;
            if self.focus.is_some_and(|(s, _)| s == index) {
                self.clear_focus();
            }
            // Outdated until the pointer moves.
            self.hover = Target::Outside;
            if self.is_empty() {
                self.close();
            }
        }
    }

    /// Moves the check mark to `choice`, if it is listed.
    pub fn select(&mut self, choice: &Choice) {
        for section in &mut self.sections {
            if let Some(index) = section.items.iter().position(|i| i.choice == *choice) {
                section.selected = Some(index);
            }
        }
    }

    /// Removes the check mark from the users, for a name typed by hand.
    pub fn select_user(&mut self, name: Option<&str>) {
        for section in &mut self.sections {
            if matches!(section.items.first(), Some(i) if matches!(i.choice, Choice::User(_))) {
                section.selected = section
                    .items
                    .iter()
                    .position(|i| matches!(&i.choice, Choice::User(user) if Some(&**user) == name));
            }
        }
    }

    /// Moves the keyboard focus to the next or previous entry, wrapping around.
    pub fn move_focus(&mut self, forward: bool) {
        let all: Vec<Position> = self
            .sections
            .iter()
            .enumerate()
            .flat_map(|(s, section)| (0..section.items.len()).map(move |i| (s, i)))
            .collect();
        if all.is_empty() {
            return;
        }
        let current = self.focus.and_then(|f| all.iter().position(|p| *p == f));
        let next = match (current, forward) {
            (None, true) => 0,
            (None, false) => all.len() - 1,
            (Some(i), true) => (i + 1) % all.len(),
            (Some(i), false) => (i + all.len() - 1) % all.len(),
        };
        self.armed = None;
        self.focus = Some(all[next]);
    }

    /// Activates the entry with the keyboard focus.
    pub fn activate_focused(&mut self) -> Option<Choice> {
        self.activate(self.focus?)
    }

    pub fn has_focus(&self) -> bool {
        self.focus.is_some()
    }

    /// Returns what to do. Actions that end every session must be activated twice.
    pub fn activate(&mut self, (section, item): Position) -> Option<Choice> {
        let choice = self.sections.get(section)?.items.get(item)?.choice.clone();
        match choice {
            Choice::Power(action) if action.needs_confirmation() && self.armed != Some(action) => {
                self.armed = Some(action);
                None
            }
            choice => {
                self.armed = None;
                Some(choice)
            }
        }
    }

    /// Returns whether the picture changed.
    pub fn set_hover(&mut self, target: Target) -> bool {
        std::mem::replace(&mut self.hover, target) != target
    }

    /// What is at a physical pixel of a `width` x `height` output. `shows_popover` is whether the
    /// popover belongs to that output.
    pub fn target_at(
        &self,
        config: &Config,
        (width, height): (u32, u32),
        shows_popover: bool,
        (x, y): (f32, f32),
    ) -> Target {
        if self.is_empty() {
            return Target::Outside;
        }
        let geometry = self.geometry(config, width as f32, height as f32);
        if config.widgets.settings.visible && geometry.gear.contains(x, y) {
            return Target::Gear;
        }
        if !(self.is_open && shows_popover && geometry.panel.contains(x, y)) {
            return Target::Outside;
        }
        geometry
            .sections
            .iter()
            .find_map(|section| {
                let row = section.rows.iter().position(|r| r.contains(x, y))?;
                Some(Target::Item((section.index, section.first + row)))
            })
            .unwrap_or(Target::Panel)
    }

    /// Scrolls the section under the pointer by one entry.
    pub fn scroll(&mut self, config: &Config, (width, height): (u32, u32), y: f32, down: bool) {
        let geometry = self.geometry(config, width as f32, height as f32);
        // Sections are sorted from top to bottom.
        let Some(section) = geometry.sections.iter().rfind(|s| s.title.y <= y) else {
            return;
        };
        self.focus = None;
        self.scroll[section.index] = if down {
            section.first + 1
        } else {
            section.first.saturating_sub(1)
        };
    }

    fn geometry(&self, config: &Config, width: f32, height: f32) -> Geometry {
        let settings = &config.widgets.settings;
        // The margin belongs to the screen, everything else to the popover.
        let screen_unit = unit(width, height) * config.widgets.scale;
        let unit = screen_unit * settings.scale;
        let (is_left, is_top) = match settings.anchor {
            Corner::TopLeft => (true, true),
            Corner::TopRight => (false, true),
            Corner::BottomLeft => (true, false),
            Corner::BottomRight => (false, false),
        };
        let size = settings.size * unit;
        // A margin that leaves no room for the popover is reduced.
        let sections = self.sections.iter().filter(|s| !s.items.is_empty()).count() as f32;
        let smallest = 2.0 * PADDING + sections * (TITLE_HEIGHT + ROW_HEIGHT);
        let margin = (settings.margin * screen_unit)
            .min((width - PANEL_WIDTH * unit) / 2.0)
            .min((height - size - (GAP + GEAR_PADDING + smallest) * unit) / 2.0)
            .max(0.0);
        let padding = GEAR_PADDING * unit;
        let gear = Area {
            x: if is_left {
                margin
            } else {
                width - margin - size
            } - padding,
            y: if is_top {
                margin
            } else {
                height - margin - size
            } - padding,
            width: size + 2.0 * padding,
            height: size + 2.0 * padding,
        };

        // Shorten the longest sections until everything fits between the gear and the far edge.
        let available = height - 2.0 * margin - size - (GAP + GEAR_PADDING) * unit;
        let mut counts: Vec<usize> = self
            .sections
            .iter()
            .map(|s| s.items.len().min(MAX_ROWS))
            .collect();
        let panel_height = |counts: &[usize]| {
            let titles = counts.iter().filter(|c| **c > 0).count() as f32;
            let rows = counts.iter().sum::<usize>() as f32;
            (2.0 * PADDING + titles * TITLE_HEIGHT + rows * ROW_HEIGHT) * unit
        };
        while panel_height(&counts) > available {
            match counts.iter_mut().max() {
                Some(longest) if *longest > 1 => *longest -= 1,
                _ => break,
            }
        }

        let panel_width = (PANEL_WIDTH * unit).min(width - 2.0 * margin).max(0.0);
        let panel_height = panel_height(&counts);
        let panel = Area {
            x: if is_left {
                margin
            } else {
                width - margin - panel_width
            },
            y: if is_top {
                gear.y + gear.height + GAP * unit
            } else {
                gear.y - GAP * unit - panel_height
            },
            width: panel_width,
            height: panel_height,
        };

        let row = |y: f32, height: f32| Area {
            x: panel.x + PADDING * unit,
            y,
            width: (panel.width - 2.0 * PADDING * unit).max(0.0),
            height,
        };
        let mut y = panel.y + PADDING * unit;
        let mut sections = Vec::new();
        for (index, &count) in counts.iter().enumerate() {
            if count == 0 {
                continue;
            }
            let mut first = self.scroll[index].min(self.sections[index].items.len() - count);
            if let Some((section, item)) = self.focus
                && section == index
            {
                first = first.clamp((item + 1).saturating_sub(count), item);
            }
            let title = row(y, TITLE_HEIGHT * unit);
            y += title.height;
            let rows = (0..count)
                .map(|i| row(y + i as f32 * ROW_HEIGHT * unit, ROW_HEIGHT * unit))
                .collect();
            y += count as f32 * ROW_HEIGHT * unit;
            sections.push(VisibleSection {
                index,
                title,
                first,
                rows,
            });
        }
        Geometry {
            unit,
            gear,
            panel,
            sections,
        }
    }

    /// The gear and what is behind it.
    pub(crate) fn draw_gear(
        &self,
        config: &Config,
        (width, height): (f32, f32),
    ) -> Option<(RectShape, Icon)> {
        let settings = &config.widgets.settings;
        if self.is_empty() || !settings.visible {
            return None;
        }
        let Geometry { gear, unit, .. } = self.geometry(config, width, height);
        let opacity = settings.opacity * config.widgets.opacity;
        let is_lit = self.is_open || self.hover == Target::Gear;
        let color = if is_lit {
            settings.active_color
        } else {
            settings.color
        };
        let icon = Icon {
            kind: IconKind::Gear,
            x: gear.x + gear.width / 2.0,
            y: gear.y + gear.height / 2.0,
            size: settings.size * unit,
            rotation: self.progress.value * std::f32::consts::FRAC_PI_2,
            color: color.resolve(&config.colors).fade(opacity),
        };
        let highlight = config
            .colors
            .text
            .fade(if is_lit { 0.1 * opacity } else { 0.0 });
        Some((gear.shape(gear.height / 2.0, highlight), icon))
    }

    pub(crate) fn draw_popover(
        &self,
        config: &Config,
        (width, height): (f32, f32),
    ) -> Option<Overlay> {
        if !self.is_visible() || self.is_empty() {
            return None;
        }
        let (settings, colors) = (&config.widgets.settings, &config.colors);
        let geometry = self.geometry(config, width, height);
        let unit = geometry.unit;
        let opacity = self.progress.value.clamp(0.0, 1.0);
        // The contents are not scaled, so they wait until the card is almost large enough.
        let content_opacity = ((opacity - 0.35) / 0.65).max(0.0);
        // Slides and grows out of the corner next to the gear.
        let scale = 0.96 + 0.04 * self.progress.value;
        let slide = (1.0 - self.progress.value) * 28.0 * unit;
        let is_top = geometry.gear.y < geometry.panel.y;
        let is_left = matches!(settings.anchor, Corner::TopLeft | Corner::BottomLeft);
        let mut panel = geometry.panel;
        panel.width *= scale;
        panel.height *= scale;
        if !is_left {
            panel.x += geometry.panel.width - panel.width;
        }
        if !is_top {
            panel.y += geometry.panel.height - panel.height;
        }
        panel.y += if is_top { -slide } else { slide };
        // Text is moved but not scaled: every size in between would need its own glyphs.
        let dx = if is_left {
            0.0
        } else {
            panel.x - geometry.panel.x
        };
        let dy = panel.y - geometry.panel.y;

        let mut overlay = Overlay {
            panel: RectShape {
                border_width: unit.max(1.0),
                border: colors.text.fade(0.12),
                ..panel.shape(settings.radius * unit, colors.panel)
            },
            opacity,
            rects: Vec::new(),
            icons: Vec::new(),
            texts: Vec::new(),
        };
        let text = |text: String, x: f32, y: f32, size: f32, weight, color: Color, align| TextRun {
            text,
            x: x + dx,
            y: y + dy,
            size: size * unit,
            family: config.widgets.font(&settings.font).to_owned(),
            axes: config.widgets.axes(&settings.axes),
            weight,
            max_width: None,
            color: color.fade(content_opacity),
            align,
            layout: TextLayout::default(),
        };
        let inset = 12.0 * unit;
        for visible in &geometry.sections {
            let section = &self.sections[visible.index];
            let title = &visible.title;
            let title_y = title.y + title.height * 0.55;
            overlay.texts.push(text(
                section.title.clone(),
                title.x + inset,
                title_y,
                13.0,
                600,
                colors.muted,
                TextAlign::Left,
            ));
            let shown = visible.rows.len();
            if shown < section.items.len() {
                overlay.texts.push(text(
                    format!(
                        "{}–{} of {}",
                        visible.first + 1,
                        visible.first + shown,
                        section.items.len()
                    ),
                    title.x + title.width - inset,
                    title_y,
                    13.0,
                    400,
                    colors.muted,
                    TextAlign::Right,
                ));
            }
            for (offset, row) in visible.rows.iter().enumerate() {
                let index = visible.first + offset;
                let item = &section.items[index];
                let position = (visible.index, index);
                let is_focused = self.focus == Some(position);
                if is_focused || self.hover == Target::Item(position) {
                    let mut shape = row.shape(10.0 * unit, colors.text.fade(0.1 * content_opacity));
                    shape.x += dx;
                    shape.y += dy;
                    if is_focused {
                        shape.border_width = unit.max(1.0);
                        shape.border = colors.accent.fade(content_opacity);
                    }
                    overlay.rects.push(shape);
                }
                let is_armed =
                    matches!(item.choice, Choice::Power(action) if self.armed == Some(action));
                let (label, color) = if is_armed {
                    (format!("{}: press again", item.label), colors.error)
                } else {
                    (shorten(&item.label), colors.text)
                };
                let y = row.y + row.height / 2.0;
                overlay.texts.push(text(
                    label,
                    row.x + inset,
                    y,
                    16.0,
                    400,
                    color,
                    TextAlign::Left,
                ));
                if section.selected == Some(index) {
                    overlay.icons.push(Icon {
                        kind: IconKind::Check,
                        x: row.x + row.width - inset - 8.0 * unit + dx,
                        y: y + dy,
                        size: 16.0 * unit,
                        rotation: 0.0,
                        color: colors.accent.fade(content_opacity),
                    });
                }
            }
        }
        Some(overlay)
    }
}

fn shorten(label: &str) -> String {
    if label.chars().count() <= MAX_LABEL_CHARS {
        return label.into();
    }
    let mut short: String = label.chars().take(MAX_LABEL_CHARS - 1).collect();
    short.push('…');
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (1920, 1080);

    fn users(count: usize) -> Section {
        Section {
            title: "User".into(),
            items: (0..count)
                .map(|i| Item {
                    label: format!("User {i}"),
                    choice: Choice::User(format!("user{i}")),
                })
                .collect(),
            selected: None,
        }
    }

    fn power() -> Section {
        Section {
            title: "Power".into(),
            items: [PowerAction::Suspend, PowerAction::Reboot]
                .map(|action| Item {
                    label: action.label().into(),
                    choice: Choice::Power(action),
                })
                .into(),
            selected: None,
        }
    }

    fn open(sections: Vec<Section>) -> Menu {
        let mut menu = Menu::new(sections);
        menu.toggle();
        for _ in 0..300 {
            menu.step(0.01);
        }
        menu
    }

    fn settings(anchor: Corner) -> Config {
        let mut config = Config::default();
        config.widgets.settings.anchor = anchor;
        config
    }

    const CORNERS: [Corner; 4] = [
        Corner::TopLeft,
        Corner::TopRight,
        Corner::BottomLeft,
        Corner::BottomRight,
    ];

    #[test]
    fn popover_stays_on_screen_in_every_corner() {
        let menu = open(vec![users(40), users(40), power()]);
        for position in CORNERS {
            for (width, height) in [(1920.0, 1080.0), (1080.0, 1920.0), (640.0, 480.0)] {
                let g = menu.geometry(&settings(position), width, height);
                for area in [g.panel, g.gear] {
                    assert!(area.x >= 0.0 && area.x + area.width <= width, "{area:?}");
                    assert!(area.y >= 0.0 && area.y + area.height <= height, "{area:?}");
                }
                let apart =
                    g.panel.y >= g.gear.y + g.gear.height || g.panel.y + g.panel.height <= g.gear.y;
                assert!(apart, "{position:?}");
                let is_left = matches!(position, Corner::TopLeft | Corner::BottomLeft);
                assert_eq!(g.gear.x < width / 2.0, is_left);
            }
        }
    }

    #[test]
    fn an_excessive_margin_keeps_the_popover_on_screen() {
        let menu = open(vec![users(9), users(9), power()]);
        for position in CORNERS {
            let mut settings = settings(position);
            settings.widgets.settings.margin = 400.0;
            settings.widgets.settings.size = 100.0;
            for (width, height) in [(1920.0, 1080.0), (1080.0, 1920.0), (1280.0, 720.0)] {
                let panel = menu.geometry(&settings, width, height).panel;
                assert!(panel.width >= 200.0);
                assert!(
                    panel.x >= 0.0 && panel.x + panel.width <= width,
                    "{panel:?}"
                );
                assert!(
                    panel.y >= 0.0 && panel.y + panel.height <= height,
                    "{panel:?}"
                );
            }
            menu.geometry(&settings, 1.0, 1.0);
        }
    }

    #[test]
    fn finds_what_is_under_the_pointer() {
        let menu = open(vec![users(2), power()]);
        for position in CORNERS {
            let settings = settings(position);
            let g = menu.geometry(&settings, 1920.0, 1080.0);
            let at = |area: &Area, shows| {
                let point = (area.x + area.width / 2.0, area.y + area.height / 2.0);
                menu.target_at(&settings, SIZE, shows, point)
            };
            assert_eq!(at(&g.gear, false), Target::Gear);
            assert_eq!(at(&g.sections[1].rows[1], true), Target::Item((1, 1)));
            assert_eq!(at(&g.sections[1].title, true), Target::Panel);
            assert_eq!(at(&g.sections[1].rows[1], false), Target::Outside);
            let middle = menu.target_at(&settings, SIZE, true, (960.0, 540.0));
            assert_eq!(middle, Target::Outside);
        }
    }

    #[test]
    fn closed_or_empty_menus_catch_nothing() {
        let settings = Config::default();
        let open_menu = open(vec![users(2)]);
        let row = open_menu.geometry(&settings, 1920.0, 1080.0).sections[0].rows[0];
        let menu = Menu::new(vec![users(2)]);
        assert_eq!(
            menu.target_at(&settings, SIZE, true, (row.x + 5.0, row.y + 5.0)),
            Target::Outside
        );
        let mut empty = Menu::new(vec![users(0)]);
        empty.toggle();
        assert!(!empty.is_open());
        assert!(empty.draw_gear(&settings, (1920.0, 1080.0)).is_none());
    }

    #[test]
    fn focus_wraps_and_scrolls_into_view() {
        let mut menu = open(vec![users(20), power()]);
        let settings = Config::default();
        assert_eq!(menu.activate_focused(), None);
        for _ in 0..12 {
            menu.move_focus(true);
        }
        assert_eq!(menu.activate_focused(), Some(Choice::User("user11".into())));
        let g = menu.geometry(&settings, 1920.0, 1080.0);
        let section = &g.sections[0];
        assert!((section.first..section.first + section.rows.len()).contains(&11));
        for _ in 0..10 {
            menu.move_focus(true);
        }
        menu.move_focus(true);
        assert_eq!(menu.activate_focused(), Some(Choice::User("user0".into())));
        menu.move_focus(false);
        assert_eq!(menu.focus, Some((1, 1)));
    }

    #[test]
    fn scrolling_stops_at_both_ends() {
        let mut menu = open(vec![users(8)]);
        let settings = Config::default();
        let y = menu.geometry(&settings, 1920.0, 1080.0).sections[0].rows[0].y;
        for (down, expected) in [(true, 2), (false, 0)] {
            for _ in 0..5 {
                menu.scroll(&settings, SIZE, y, down);
            }
            let g = menu.geometry(&settings, 1920.0, 1080.0);
            assert_eq!(g.sections[0].first, expected);
        }
    }

    #[test]
    fn restarting_needs_a_second_press() {
        let mut menu = open(vec![power()]);
        let suspend = Some(Choice::Power(PowerAction::Suspend));
        let reboot = Some(Choice::Power(PowerAction::Reboot));
        assert_eq!(menu.activate((0, 0)), suspend);
        assert_eq!(menu.activate((0, 1)), None);
        assert_eq!(menu.activate((0, 1)), reboot);
        assert_eq!(menu.activate((0, 1)), None);
        menu.close();
        menu.toggle();
        assert_eq!(menu.activate((0, 1)), None);
    }

    #[test]
    fn opens_and_closes_with_a_spring() {
        let settings = Config::default();
        let size = (1920.0, 1080.0);
        let mut menu = Menu::new(vec![users(2)]);
        assert!(menu.draw_popover(&settings, size).is_none());
        menu.toggle();
        assert!(menu.is_animating());
        let mut highest = 0.0f32;
        for _ in 0..300 {
            menu.step(0.01);
            highest = highest.max(menu.progress.value);
        }
        assert!(highest > 1.0, "no bounce");
        assert!(!menu.is_animating());
        assert_eq!(menu.draw_popover(&settings, size).unwrap().opacity, 1.0);
        menu.close();
        let mut was_visible = true;
        for _ in 0..300 {
            menu.step(1.0 / 144.0);
            assert!(was_visible || !menu.is_visible(), "flashed up again");
            was_visible = menu.is_visible();
        }
        assert!(!menu.is_animating());
        assert!(!menu.is_visible());
        assert!(menu.draw_popover(&settings, size).is_none());
    }

    #[test]
    fn contents_never_leave_the_card() {
        for position in CORNERS {
            let settings = settings(position);
            let mut menu = Menu::new(vec![users(3), power()]);
            menu.toggle();
            for _ in 0..300 {
                menu.step(1.0 / 144.0);
                let Some(overlay) = menu.draw_popover(&settings, (1920.0, 1080.0)) else {
                    continue;
                };
                let panel = overlay.panel;
                for text in overlay.texts.iter().filter(|t| t.color.a > 0.0) {
                    let half = text.size / 2.0;
                    assert!(text.y - half >= panel.y, "{position:?}");
                    assert!(text.y + half <= panel.y + panel.height, "{position:?}");
                    assert!(text.x > panel.x && text.x < panel.x + panel.width);
                }
            }
        }
    }

    #[test]
    fn marks_the_selected_user_only_if_listed() {
        let mut menu = Menu::new(vec![users(2), power()]);
        menu.select(&Choice::User("user1".into()));
        assert_eq!(menu.sections[0].selected, Some(1));
        menu.select_user(Some("user0"));
        assert_eq!(menu.sections[0].selected, Some(0));
        menu.select_user(Some("stranger"));
        assert_eq!(menu.sections[0].selected, None);
        assert_eq!(menu.sections[1].selected, None);
    }
}
