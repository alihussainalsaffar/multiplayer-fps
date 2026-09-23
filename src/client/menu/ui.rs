//! Immediate-mode widgets with a focus model.
//!
//! Each frame the page lays its widgets out and each one answers "was I
//! activated / changed?" in the same call. For keyboard and gamepad use every
//! focusable widget also registers a slot (row, column); the directions of
//! the next frame navigate over this frame's slots. The mouse still works:
//! moving over a widget focuses it, clicking activates it.

use macroquad::math::Rect;
use macroquad::prelude::*;

use super::focus::{self, Dir, Move};
use super::nav::Nav;
use crate::client::input::Device;

pub const PANEL: Color = Color::new(0.06, 0.07, 0.10, 0.95);
pub const EDGE: Color = Color::new(0.30, 0.85, 0.55, 0.9);
pub const TEXT: Color = Color::new(0.92, 0.94, 0.97, 1.0);
pub const DIM: Color = Color::new(0.58, 0.62, 0.70, 1.0);
pub const FAINT: Color = Color::new(0.36, 0.40, 0.47, 1.0);
pub const HOVER: Color = Color::new(0.30, 0.85, 0.55, 0.10);
pub const FOCUS: Color = Color::new(0.30, 0.85, 0.55, 0.20);
pub const FILL: Color = Color::new(0.30, 0.85, 0.55, 1.0);
pub const WARN: Color = Color::new(1.0, 0.62, 0.22, 1.0);
pub const SHADE: Color = Color::new(0.0, 0.0, 0.0, 0.38);

/// What one widget saw this frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct Item {
    pub id: usize,
    pub focused: bool,
    pub hovered: bool,
    /// Accept while focused, or a click on it.
    pub activated: bool,
    pub clicked: bool,
    /// -1 / +1 from left and right while focused.
    pub adjust: i32,
    pub visible: bool,
}

#[derive(Default)]
pub struct Ui {
    focus: usize,
    want_col: Option<i32>,
    slots: Vec<focus::Slot>,
    rects: Vec<Rect>,
    prev: Vec<focus::Slot>,
    prev_rects: Vec<Rect>,
    nav: Nav,
    adjust: i32,
    dragging: Option<usize>,
    moved_by_keys: bool,
    clip: Option<(f32, f32)>,
}

impl Ui {
    pub fn new() -> Ui {
        Ui::default()
    }

    /// Start a frame: apply this frame's directions to last frame's layout.
    pub fn begin(&mut self, nav: &Nav) {
        self.nav = nav.clone();
        self.adjust = 0;
        self.moved_by_keys = false;
        self.clip = None;
        for (on, dir) in [(nav.up, Dir::Up), (nav.down, Dir::Down), (nav.left, Dir::Left), (nav.right, Dir::Right)] {
            if !on {
                continue;
            }
            match focus::navigate(&self.prev, self.focus, dir, self.want_col) {
                Move::Focus(i) => {
                    let vertical = matches!(dir, Dir::Up | Dir::Down);
                    self.want_col = if vertical {
                        self.want_col.or(self.prev.get(self.focus).map(|s| s.col))
                    } else {
                        None
                    };
                    self.focus = i;
                    self.moved_by_keys = true;
                }
                Move::Adjust(d) => self.adjust += d,
                Move::Stay => {}
            }
        }
        if !is_mouse_button_down(MouseButton::Left) {
            self.dragging = None;
        }
    }

    /// End a frame: this layout becomes the one the next frame navigates.
    pub fn end(&mut self) {
        self.prev = std::mem::take(&mut self.slots);
        self.prev_rects = std::mem::take(&mut self.rects);
        if !self.prev.is_empty() {
            self.focus = focus::settle(&self.prev, self.focus.min(self.prev.len() - 1));
        }
    }

    pub fn nav(&self) -> &Nav {
        &self.nav
    }

    pub fn focus(&self) -> usize {
        self.focus
    }

    pub fn set_focus(&mut self, id: usize) {
        self.focus = id;
        self.want_col = None;
    }

    /// Focus moved by keys or pad this frame: the page should scroll to it.
    pub fn moved_by_keys(&self) -> bool {
        self.moved_by_keys
    }

    /// Where the focused widget was drawn last frame.
    pub fn focused_rect(&self) -> Option<Rect> {
        self.prev_rects.get(self.focus).copied()
    }

    /// Widgets outside this vertical band are laid out (so focus can reach
    /// them) but neither drawn nor hoverable.
    pub fn set_clip(&mut self, clip: Option<(f32, f32)>) {
        self.clip = clip;
    }

    pub fn visible(&self, r: &Rect) -> bool {
        self.clip.is_none_or(|(top, bottom)| r.y >= top - 0.5 && r.y + r.h <= bottom + 0.5)
    }

    /// Register a focusable widget and read what happened to it.
    pub fn item(&mut self, rect: Rect, row: i32, col: i32, enabled: bool, adjustable: bool) -> Item {
        let id = self.slots.len();
        self.slots.push(focus::Slot {
            row,
            col,
            enabled,
            adjustable,
        });
        self.rects.push(rect);
        let visible = self.visible(&rect);
        let hovered = enabled && visible && rect.contains(self.nav.mouse);
        if hovered && (self.nav.mouse_moved || self.nav.click) {
            self.focus = id;
            self.want_col = None;
        }
        let focused = enabled && self.focus == id;
        let clicked = hovered && self.nav.click;
        Item {
            id,
            focused,
            hovered,
            activated: enabled && ((focused && self.nav.accept) || clicked),
            clicked,
            adjust: if focused { self.adjust } else { 0 },
            visible,
        }
    }

    // ------------------------------------------------------------ rows

    /// A settings row with a slider. Mouse drag, left/right, or nothing.
    #[allow(clippy::too_many_arguments)]
    pub fn slider_row(
        &mut self,
        rect: Rect,
        row: i32,
        label: &str,
        value: &mut f32,
        range: (f32, f32),
        step: f32,
        enabled: bool,
        show: impl Fn(f32) -> String,
    ) -> bool {
        let item = self.item(rect, row, 0, enabled, true);
        if !item.visible {
            return false;
        }
        row_frame(rect, &item, enabled);
        row_label(rect, label, enabled);
        let (low, high) = range;
        let x = rect.x + rect.w * 0.5;
        let bar_w = rect.w * 0.5 - 100.0;
        let bar_y = rect.y + rect.h / 2.0 - 3.0;
        let over_bar = enabled && Rect::new(x - 8.0, rect.y, bar_w + 16.0, rect.h).contains(self.nav.mouse);
        if over_bar && self.nav.click {
            self.dragging = Some(item.id);
        }
        let mut changed = false;
        if item.adjust != 0 {
            let snapped = ((*value - low) / step).round() * step + low;
            let new = (snapped + step * item.adjust as f32).clamp(low, high);
            changed |= (new - *value).abs() > f32::EPSILON;
            *value = new;
        }
        if self.dragging == Some(item.id) {
            let new = low + (high - low) * ((self.nav.mouse.x - x) / bar_w).clamp(0.0, 1.0);
            changed |= (new - *value).abs() > f32::EPSILON;
            *value = new;
        }
        let fraction = ((*value - low) / (high - low)).clamp(0.0, 1.0);
        let color = if enabled { FILL } else { FAINT };
        draw_rectangle(x, bar_y, bar_w, 6.0, SHADE);
        draw_rectangle(x, bar_y, bar_w * fraction, 6.0, color);
        let knob = if item.focused || over_bar { 9.0 } else { 7.0 };
        draw_circle(x + bar_w * fraction, bar_y + 3.0, knob, if enabled { TEXT } else { FAINT });
        text(&show(*value), x + bar_w + 18.0, rect.y + rect.h / 2.0 + 7.0, 20.0, if enabled { DIM } else { FAINT });
        changed
    }

    pub fn toggle_row(&mut self, rect: Rect, row: i32, label: &str, value: &mut bool) -> bool {
        let item = self.item(rect, row, 0, true, true);
        if !item.visible {
            return false;
        }
        row_frame(rect, &item, true);
        row_label(rect, label, true);
        let mut changed = false;
        // Left means off and right means on, like a physical switch.
        let wanted = match item.adjust {
            a if a < 0 => Some(false),
            a if a > 0 => Some(true),
            _ if item.activated => Some(!*value),
            _ => None,
        };
        if let Some(v) = wanted.filter(|v| *v != *value) {
            *value = v;
            changed = true;
        }
        let (w, h) = (52.0, 24.0);
        let x = rect.x + rect.w * 0.5;
        let top = rect.y + (rect.h - h) / 2.0;
        draw_rectangle(x, top, w, h, if *value { Color::new(0.30, 0.85, 0.55, 0.35) } else { SHADE });
        draw_rectangle_lines(x, top, w, h, 1.5, if item.focused { FILL } else { DIM });
        let knob_x = if *value { x + w - h + 3.0 } else { x + 3.0 };
        draw_rectangle(knob_x, top + 3.0, h - 6.0, h - 6.0, if *value { FILL } else { DIM });
        text(if *value { "on" } else { "off" }, x + w + 12.0, rect.y + rect.h / 2.0 + 7.0, 20.0, DIM);
        changed
    }

    /// `<  value  >`, stepping through `options` and wrapping.
    pub fn cycler_row(&mut self, rect: Rect, row: i32, label: &str, options: &[String], index: &mut usize) -> bool {
        let item = self.item(rect, row, 0, !options.is_empty(), true);
        if !item.visible || options.is_empty() {
            return false;
        }
        row_frame(rect, &item, true);
        row_label(rect, label, true);
        let x = rect.x + rect.w * 0.5;
        let w = rect.w * 0.5 - 24.0;
        let arrow = 28.0;
        let mut step = item.adjust;
        if item.clicked {
            // Clicking the left arrow steps back; anywhere else steps on.
            step = if self.nav.mouse.x < x + arrow { -1 } else { 1 };
        } else if item.activated {
            step = 1;
        }
        let n = options.len();
        if step != 0 {
            *index = (*index as i32 + step).rem_euclid(n as i32) as usize;
        }
        let cy = rect.y + rect.h / 2.0;
        let arrow_color = if item.focused || item.hovered { FILL } else { DIM };
        text("<", x + 8.0, cy + 7.0, 24.0, arrow_color);
        text(">", x + w - 18.0, cy + 7.0, 24.0, arrow_color);
        let label = options.get(*index).map(String::as_str).unwrap_or("?");
        text_centered(label, x + w / 2.0, cy + 7.0, 21.0, TEXT);
        // Position dots under the value, where there are enough options for
        // "where am I in the list" to matter.
        if (4..=8).contains(&n) {
            let dots_w = (n as f32 - 1.0) * 9.0;
            for i in 0..n {
                let c = if i == *index { FILL } else { FAINT };
                draw_circle(x + w / 2.0 - dots_w / 2.0 + i as f32 * 9.0, rect.y + rect.h - 4.0, 2.0, c);
            }
        }
        step != 0
    }

    /// A plain button at `row`/`col`.
    pub fn button(&mut self, rect: Rect, row: i32, col: i32, label: &str) -> bool {
        let item = self.item(rect, row, col, true, false);
        if item.visible {
            draw_button(rect, label, item.focused, item.hovered);
        }
        item.activated
    }

    /// Tabs across the top; clicking one switches. The bumpers switch too.
    pub fn tabs(&mut self, x: f32, y: f32, titles: &[&str], index: &mut usize) -> bool {
        let mut changed = false;
        let mut tx = x;
        for (i, title) in titles.iter().enumerate() {
            let size = 22.0;
            let w = measure_text(title, None, size as u16, 1.0).width + 34.0;
            let r = Rect::new(tx, y, w, 34.0);
            let over = r.contains(self.nav.mouse);
            if over && self.nav.click && *index != i {
                *index = i;
                changed = true;
            }
            let active = *index == i;
            draw_rectangle(r.x, r.y, r.w, r.h, if active { FOCUS } else if over { HOVER } else { SHADE });
            if active {
                draw_rectangle(r.x, r.y + r.h - 3.0, r.w, 3.0, FILL);
            }
            text_centered(title, r.x + r.w / 2.0, r.y + 24.0, size, if active { TEXT } else { DIM });
            tx += w + 6.0;
        }
        let n = titles.len();
        if self.nav.prev_tab {
            *index = (*index + n - 1) % n;
            changed = true;
        }
        if self.nav.next_tab {
            *index = (*index + 1) % n;
            changed = true;
        }
        changed
    }
}

// ------------------------------------------------------------- drawing

pub fn text(s: &str, x: f32, y: f32, size: f32, color: Color) {
    draw_text(s, x, y, size, color);
}

pub fn text_centered(s: &str, cx: f32, y: f32, size: f32, color: Color) {
    let m = measure_text(s, None, size as u16, 1.0);
    draw_text(s, cx - m.width / 2.0, y, size, color);
}

pub fn text_right(s: &str, right: f32, y: f32, size: f32, color: Color) {
    let m = measure_text(s, None, size as u16, 1.0);
    draw_text(s, right - m.width, y, size, color);
}

pub fn panel(x: f32, y: f32, w: f32, h: f32) {
    draw_rectangle(x, y, w, h, PANEL);
    draw_rectangle_lines(x, y, w, h, 2.0, EDGE);
}

/// The background of a settings row: highlighted with an accent bar when
/// focused, so keyboard and pad users always see where they are.
pub fn row_frame(rect: Rect, item: &Item, enabled: bool) {
    if item.focused {
        draw_rectangle(rect.x, rect.y, rect.w, rect.h, FOCUS);
        draw_rectangle(rect.x, rect.y, 4.0, rect.h, FILL);
        draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, 1.0, Color::new(0.30, 0.85, 0.55, 0.55));
    } else if item.hovered && enabled {
        draw_rectangle(rect.x, rect.y, rect.w, rect.h, HOVER);
    }
}

pub fn row_label(rect: Rect, label: &str, enabled: bool) {
    text(label, rect.x + 18.0, rect.y + rect.h / 2.0 + 7.0, 21.0, if enabled { TEXT } else { FAINT });
}

pub fn draw_button(rect: Rect, label: &str, focused: bool, hovered: bool) {
    let fill = if focused {
        FOCUS
    } else if hovered {
        HOVER
    } else {
        SHADE
    };
    draw_rectangle(rect.x, rect.y, rect.w, rect.h, fill);
    let edge = if focused { FILL } else { DIM };
    draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, if focused { 2.5 } else { 1.5 }, edge);
    if focused {
        // Corner ticks: readable focus even on a busy background.
        for (cx, cy, dx, dy) in [
            (rect.x, rect.y, 1.0, 1.0),
            (rect.x + rect.w, rect.y, -1.0, 1.0),
            (rect.x, rect.y + rect.h, 1.0, -1.0),
            (rect.x + rect.w, rect.y + rect.h, -1.0, -1.0),
        ] {
            draw_line(cx, cy, cx + 10.0 * dx, cy, 3.0, FILL);
            draw_line(cx, cy, cx, cy + 10.0 * dy, 3.0, FILL);
        }
    }
    let size = 23.0;
    let m = measure_text(label, None, size as u16, 1.0);
    draw_text(
        label,
        rect.x + (rect.w - m.width) / 2.0,
        rect.y + rect.h / 2.0 + m.offset_y / 2.0,
        size,
        TEXT,
    );
}

/// A key-cap cell of the controls table.
pub fn draw_key_cell(rect: Rect, label: Option<&str>, item: &Item, enabled: bool, warn: bool, capturing: bool) {
    let fill = if capturing {
        Color::new(0.30, 0.85, 0.55, 0.35)
    } else if item.focused {
        FOCUS
    } else if item.hovered {
        HOVER
    } else if enabled {
        SHADE
    } else {
        Color::new(0.0, 0.0, 0.0, 0.15)
    };
    draw_rectangle(rect.x, rect.y, rect.w, rect.h, fill);
    let edge = if warn {
        WARN
    } else if item.focused || capturing {
        FILL
    } else if enabled {
        Color::new(0.58, 0.62, 0.70, 0.5)
    } else {
        Color::new(0.36, 0.40, 0.47, 0.35)
    };
    draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, if item.focused { 2.5 } else { 1.0 }, edge);
    let (shown, color) = match (capturing, label) {
        (true, _) => ("press...", FILL),
        (false, Some(l)) => (l, if enabled { TEXT } else { FAINT }),
        (false, None) => ("-", FAINT),
    };
    text_centered(shown, rect.x + rect.w / 2.0, rect.y + rect.h / 2.0 + 7.0, 20.0, color);
}

/// The dimmed layer behind a menu over the game.
pub fn dim_screen() {
    draw_rectangle(0.0, 0.0, screen_width(), screen_height(), Color::new(0.0, 0.0, 0.0, 0.55));
}

/// Button hints for the device in use, centred at `y`: each item is
/// (pad button, key, what it does).
pub fn hints(y: f32, device: Device, items: &[(&str, &str, &str)]) {
    let parts: Vec<String> = items
        .iter()
        .map(|(pad, key, what)| match device {
            Device::Gamepad => format!("[{pad}] {what}"),
            Device::KeyboardMouse => format!("[{key}] {what}"),
        })
        .collect();
    text_centered(&parts.join("    "), screen_width() / 2.0, y, 18.0, DIM);
}

/// A connect/disconnect message, briefly, at the top of the screen.
pub fn pad_toast() {
    if let Some(notice) = crate::client::input::gamepad::recent_notice(4.0) {
        let size = 20.0;
        let m = measure_text(&notice, None, size as u16, 1.0);
        let w = m.width + 36.0;
        let x = (screen_width() - w) / 2.0;
        draw_rectangle(x, 12.0, w, 34.0, PANEL);
        draw_rectangle_lines(x, 12.0, w, 34.0, 1.5, EDGE);
        text(&notice, x + 18.0, 35.0, size, TEXT);
    }
}

pub fn centre(w: f32, h: f32) -> (f32, f32) {
    ((screen_width() - w) / 2.0, ((screen_height() - h) / 2.0).max(8.0))
}
