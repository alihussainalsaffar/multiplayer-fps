//! The Controls tab: every action with its two keyboard/mouse cells and its
//! gamepad cell. Select a cell, press the new input. An input already used
//! elsewhere swaps into this cell's old input (or leaves an empty cell), and
//! a notice says what moved.

use macroquad::math::Rect;
use macroquad::prelude::*;

use super::nav::Nav;
use super::ui::{draw_key_cell, panel, row_frame, text, text_centered, Item, Ui, DIM, FAINT, FILL, TEXT, WARN};
use crate::client::input::actions::{Action, Group, StickRole, ALL_ACTIONS};
use crate::client::input::bindings::{Bindings, Bound, Displaced, Slot};
use crate::client::input::gamepad::{self, PadInput, PadStyle};
use crate::client::input::keyboard;
use crate::client::input::CrouchMode;
use crate::client::settings::Settings;

/// A capture gives up by itself after this long, so a pad-only player who
/// changed their mind is never stuck.
pub const CAPTURE_TIMEOUT: f64 = 6.0;
const NOTICE_TIME: f64 = 4.0;

pub const ROW_H: f32 = 34.0;
const HEADING_H: f32 = 30.0;

#[derive(Debug, Clone, Copy)]
struct Capture {
    action: Action,
    slot: Slot,
    started: f64,
}

#[derive(Default)]
pub struct ControlsPage {
    capture: Option<Capture>,
    notice: Option<(String, f64)>,
}

/// The column of each cell in the focus grid.
fn col(slot: Slot) -> i32 {
    match slot {
        Slot::Primary => 1,
        Slot::Secondary => 2,
        Slot::Pad => 3,
    }
}

/// What a cell shows. Fixed cells say what they are fixed to; the shared
/// crouch/prone input says which of tap and hold it is.
fn cell_label(bindings: &Bindings, action: Action, slot: Slot, style: PadStyle, southpaw: bool) -> Option<String> {
    if slot == Slot::Pad {
        if let Some(role) = action.stick() {
            let left = (role == StickRole::Move) != southpaw;
            return Some(if left { "Left stick" } else { "Right stick" }.to_string());
        }
    }
    let bound = bindings.get(action, slot)?;
    let name = bound.label(style);
    let shared = match bound {
        Bound::Key(k) => bindings.shared_stance_keys().contains(&k),
        Bound::Pad(p) => bindings.shared_stance_pad() == Some(p),
    };
    Some(match (shared, action) {
        (true, Action::Crouch) => format!("{name} (tap)"),
        (true, Action::Prone) => format!("{name} (hold)"),
        _ => name,
    })
}

/// The notice after a rebind: what the player pressed and what it displaced.
pub fn describe(action: Action, slot: Slot, input: Option<Bound>, moved: &[Displaced], style: PadStyle) -> String {
    let Some(input) = input else {
        return format!("{}: {} cleared", action.title(), slot.title());
    };
    let name = input.label(style);
    let mut parts = vec![format!("{} set to {name}", action.title())];
    for m in moved {
        parts.push(match m {
            Displaced::Swapped { action: other, took, .. } => {
                format!("{name} moved from {}, which now uses {}", other.title(), took.label(style))
            }
            Displaced::Cleared { action: other, .. } => format!("{name} removed from {}", other.title()),
            Displaced::SharedStance => format!("{name}: tap to crouch, hold to go prone"),
        });
    }
    parts.join(" - ")
}

pub struct Outcome {
    pub changed: bool,
    pub back: bool,
    pub content_h: f32,
}

impl ControlsPage {
    pub fn capturing(&self) -> bool {
        self.capture.is_some()
    }

    fn notify(&mut self, text: String) {
        self.notice = Some((text, gamepad::now()));
    }

    fn apply(&mut self, settings: &mut Settings, c: Capture, input: Option<Bound>, style: PadStyle) {
        let moved = settings.bindings.rebind(c.action, c.slot, input);
        self.notify(describe(c.action, c.slot, input, &moved, style));
    }

    /// Feed the capture, before the page is laid out. Returns true when a
    /// binding changed.
    pub fn run_capture(&mut self, settings: &mut Settings, nav: &Nav, style: PadStyle) -> bool {
        let Some(c) = self.capture else {
            return false;
        };
        let timed_out = gamepad::now() - c.started > CAPTURE_TIMEOUT;
        if is_key_pressed(KeyCode::Escape) || timed_out {
            self.capture = None;
            return false;
        }
        if is_key_pressed(KeyCode::Backspace) {
            self.capture = None;
            self.apply(settings, c, None, style);
            return true;
        }
        let got = match c.slot {
            Slot::Pad => nav.pad.captured().map(Bound::Pad),
            _ => {
                if nav.pad.pressed(PadInput::East) {
                    // B backs out of a keyboard capture for a pad user.
                    self.capture = None;
                    return false;
                }
                keyboard::captured(mouse_wheel().1).map(Bound::Key)
            }
        };
        let Some(input) = got else {
            return false;
        };
        self.capture = None;
        self.apply(settings, c, Some(input), style);
        true
    }

    /// Lay out the table from `top` (already scrolled), the column titles at
    /// the fixed `titles_y` and the fixed buttons at `footer_y`.
    pub fn page(
        &mut self,
        ui: &mut Ui,
        settings: &mut Settings,
        (x, top, w): (f32, f32, f32),
        (titles_y, footer_y): (f32, f32),
        style: PadStyle,
    ) -> Outcome {
        let mut changed = false;
        let mut y = top;
        let mut row = 0;

        // Hold or toggle for the keyboard's crouch and prone.
        let r = Rect::new(x, y, w, ROW_H - 4.0);
        let modes = vec!["Hold".to_string(), "Toggle".to_string()];
        let mut mode = (settings.crouch_mode == CrouchMode::Toggle) as usize;
        if ui.cycler_row(r, row, "Crouch / prone keys", &modes, &mut mode) {
            settings.crouch_mode = if mode == 1 { CrouchMode::Toggle } else { CrouchMode::Hold };
            changed = true;
        }
        row += 1;
        y += ROW_H;

        // Aim down sights: hold or toggle, and how fast looking is while aimed.
        let r = Rect::new(x, y, w, ROW_H - 4.0);
        let mut aim = settings.aim_toggle as usize;
        if ui.cycler_row(r, row, "Aim down sights", &modes, &mut aim) {
            settings.aim_toggle = aim == 1;
            changed = true;
        }
        row += 1;
        y += ROW_H;
        let r = Rect::new(x, y, w, ROW_H - 4.0);
        changed |= ui.slider_row(r, row, "Aiming sensitivity", &mut settings.ads_sensitivity, (0.2, 2.0), 0.05, true, |v| {
            format!("{:.0}%", v * 100.0)
        });
        row += 1;
        y += ROW_H + 4.0;

        let label_w = w * 0.34;
        let cell_w = (w - label_w - 24.0) / 3.0;
        let cell_x = |slot: Slot| x + label_w + (col(slot) - 1) as f32 * (cell_w + 8.0);
        // Column titles stay put above the scrolling table.
        for (slot, title) in [(Slot::Primary, "PRIMARY"), (Slot::Secondary, "SECONDARY"), (Slot::Pad, "GAMEPAD")] {
            text_centered(title, cell_x(slot) + cell_w / 2.0, titles_y, 16.0, DIM);
        }
        let conflicts: Vec<(Action, Slot)> = settings
            .bindings
            .conflicts()
            .into_iter()
            .flat_map(|(a, b)| [a, b])
            .collect();

        let mut group: Option<Group> = None;
        for action in ALL_ACTIONS {
            if group != Some(action.group()) {
                group = Some(action.group());
                let heading = Rect::new(x, y, w, HEADING_H);
                if ui.visible(&heading) {
                    text(action.group().title(), x + 10.0, y + HEADING_H - 8.0, 18.0, FILL);
                    draw_line(x + 10.0, y + HEADING_H - 2.0, x + w - 10.0, y + HEADING_H - 2.0, 1.0, FAINT);
                }
                y += HEADING_H;
            }
            let line = Rect::new(x, y, w, ROW_H - 4.0);
            let mut row_focused = false;
            let mut row_hovered = false;
            let mut cells: Vec<(Slot, Rect, Item)> = Vec::new();
            for slot in [Slot::Primary, Slot::Secondary, Slot::Pad] {
                let rect = Rect::new(cell_x(slot), y + 1.0, cell_w, ROW_H - 6.0);
                let editable = Bindings::editable(action, slot);
                let item = ui.item(rect, row, col(slot), editable, false);
                row_focused |= item.focused;
                row_hovered |= item.hovered;
                cells.push((slot, rect, item));
            }
            if ui.visible(&line) {
                let frame = Item {
                    focused: row_focused,
                    hovered: row_hovered,
                    ..Default::default()
                };
                row_frame(line, &frame, true);
                text(action.title(), x + 18.0, y + ROW_H / 2.0 + 5.0, 20.0, if row_focused { TEXT } else { DIM });
            }
            for (slot, rect, item) in cells {
                let editable = Bindings::editable(action, slot);
                let capturing = self.capture.is_some_and(|c| c.action == action && c.slot == slot);
                if item.visible {
                    let label = cell_label(&settings.bindings, action, slot, style, settings.gamepad.southpaw);
                    let warn = conflicts.contains(&(action, slot));
                    draw_key_cell(rect, label.as_deref(), &item, editable, warn, capturing);
                }
                if item.activated && self.capture.is_none() {
                    self.capture = Some(Capture {
                        action,
                        slot,
                        started: gamepad::now(),
                    });
                } else if item.focused && ui.nav().clear && settings.bindings.get(action, slot).is_some() {
                    let c = Capture {
                        action,
                        slot,
                        started: 0.0,
                    };
                    self.apply(settings, c, None, style);
                    changed = true;
                }
            }
            row += 1;
            y += ROW_H;
        }
        let content_h = y - top;

        // Fixed row under the scrolling table.
        ui.set_clip(None);
        let bw = ((w - 32.0) / 3.0).min(230.0);
        let bx = x + (w - (bw * 3.0 + 32.0)) / 2.0;
        let mut back = false;
        if ui.button(Rect::new(bx, footer_y, bw, 40.0), 1000, 0, "Reset keyboard") {
            settings.bindings.reset_keyboard();
            settings.crouch_mode = CrouchMode::Hold;
            settings.aim_toggle = false;
            settings.ads_sensitivity = 1.0;
            self.notify("Keyboard and mouse bindings reset to defaults".into());
            changed = true;
        }
        if ui.button(Rect::new(bx + bw + 16.0, footer_y, bw, 40.0), 1000, 1, "Reset gamepad") {
            settings.bindings.reset_pad();
            self.notify("Gamepad buttons reset to defaults".into());
            changed = true;
        }
        if ui.button(Rect::new(bx + 2.0 * (bw + 16.0), footer_y, bw, 40.0), 1000, 2, "Back") {
            back = true;
        }

        if let Some((notice, at)) = &self.notice {
            if gamepad::now() - at < NOTICE_TIME {
                // Over the bottom of the table, on its own backing so it
                // reads whatever row is under it.
                let m = measure_text(notice, None, 18, 1.0);
                let nw = (m.width + 32.0).min(w);
                let ny = footer_y - 36.0;
                draw_rectangle(x + (w - nw) / 2.0, ny, nw, 30.0, Color::new(0.10, 0.08, 0.04, 0.96));
                draw_rectangle_lines(x + (w - nw) / 2.0, ny, nw, 30.0, 1.0, WARN);
                text_centered(notice, x + w / 2.0, ny + 21.0, 18.0, WARN);
            }
        }
        Outcome {
            changed,
            back,
            content_h,
        }
    }

    /// The "press a key" box over everything.
    pub fn draw_capture(&self, style: PadStyle) {
        let Some(c) = self.capture else {
            return;
        };
        let (w, h) = (560.0, 170.0);
        let (x, y) = ((screen_width() - w) / 2.0, (screen_height() - h) / 2.0);
        draw_rectangle(0.0, 0.0, screen_width(), screen_height(), Color::new(0.0, 0.0, 0.0, 0.45));
        panel(x, y, w, h);
        let what = match c.slot {
            Slot::Pad => "Press a gamepad button, trigger or stick direction",
            _ => "Press a key or mouse button, or turn the wheel",
        };
        text_centered(what, x + w / 2.0, y + 44.0, 22.0, DIM);
        text_centered(
            &format!("{}  ({})", c.action.title(), c.slot.title()),
            x + w / 2.0,
            y + 84.0,
            30.0,
            FILL,
        );
        let left = (CAPTURE_TIMEOUT - (gamepad::now() - c.started)).max(0.0);
        let cancel = match c.slot {
            Slot::Pad => "Esc cancel   Backspace clear".to_string(),
            _ => format!("Esc or {} cancel   Backspace clear", PadInput::East.label(style)),
        };
        text_centered(&format!("{cancel}   ({left:.0}s)"), x + w / 2.0, y + 128.0, 18.0, DIM);
        // A shrinking bar shows the timeout.
        let fraction = (left / CAPTURE_TIMEOUT) as f32;
        draw_rectangle(x + 20.0, y + h - 18.0, (w - 40.0) * fraction, 4.0, FILL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::input::keyboard::KeyInput;

    #[test]
    fn notices_say_what_moved() {
        let mut b = Bindings::default();
        let space = Bound::Key(KeyInput::Key(KeyCode::Space));
        let moved = b.rebind(Action::Reload, Slot::Primary, Some(space));
        let text = describe(Action::Reload, Slot::Primary, Some(space), &moved, PadStyle::Xbox);
        assert_eq!(text, "Reload set to Space - Space moved from Jump, which now uses R");
        assert_eq!(
            describe(Action::Jump, Slot::Pad, None, &[], PadStyle::Xbox),
            "Jump: gamepad cleared"
        );
    }

    #[test]
    fn fixed_and_shared_cells_explain_themselves() {
        let b = Bindings::default();
        assert_eq!(cell_label(&b, Action::MoveForward, Slot::Pad, PadStyle::Xbox, false).as_deref(), Some("Left stick"));
        assert_eq!(cell_label(&b, Action::TurnLeft, Slot::Pad, PadStyle::Xbox, true).as_deref(), Some("Left stick"));
        assert_eq!(cell_label(&b, Action::Crouch, Slot::Pad, PadStyle::Xbox, false).as_deref(), Some("B (tap)"));
        assert_eq!(cell_label(&b, Action::Prone, Slot::Pad, PadStyle::PlayStation, false).as_deref(), Some("Circle (hold)"));
        assert_eq!(cell_label(&b, Action::Pause, Slot::Primary, PadStyle::Xbox, false).as_deref(), Some("Esc"));
        assert_eq!(cell_label(&b, Action::Jump, Slot::Secondary, PadStyle::Xbox, false), None);
    }
}
