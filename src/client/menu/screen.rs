//! The settings screen: General, Controls and Gamepad tabs in one panel,
//! scrolling where a tab is taller than the window.

use macroquad::prelude::*;

use super::controls::ControlsPage;
use super::nav::{self, Nav};
use super::ui::{centre, hints, pad_toast, panel, text, text_right, Ui, DIM, FAINT, FILL};
use super::{general, pad_page};
use crate::client::input::gamepad::{self, PadInput};
use crate::client::settings::Settings;

pub const TABS: [&str; 3] = ["General", "Controls", "Gamepad"];
pub const TAB_GENERAL: usize = 0;
pub const TAB_CONTROLS: usize = 1;
pub const TAB_GAMEPAD: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Nothing,
    /// A setting changed and has been saved.
    Changed,
    /// Back out of the settings (Escape, B, the Back button).
    Back,
    /// Start: leave the menus altogether.
    Close,
}

pub struct SettingsScreen {
    tab: usize,
    ui: Ui,
    scroll: [f32; 3],
    controls: ControlsPage,
}

impl Default for SettingsScreen {
    fn default() -> Self {
        SettingsScreen::new()
    }
}

impl SettingsScreen {
    pub fn new() -> SettingsScreen {
        SettingsScreen {
            tab: TAB_GENERAL,
            ui: Ui::new(),
            scroll: [0.0; 3],
            controls: ControlsPage::default(),
        }
    }

    pub fn tab(&self) -> usize {
        self.tab
    }

    /// Open on a given tab (the preview jumps straight to one).
    pub fn show_tab(&mut self, tab: usize) {
        if tab < TABS.len() && tab != self.tab {
            self.tab = tab;
            self.ui.set_focus(0);
        }
    }

    /// One frame, reading the menu input itself.
    pub fn frame(&mut self, settings: &mut Settings) -> Outcome {
        let nav = nav::read();
        self.frame_with(settings, &nav)
    }

    /// One frame with input already read (the pause menu reads it once).
    pub fn frame_with(&mut self, settings: &mut Settings, nav: &Nav) -> Outcome {
        let style = settings.gamepad.button_style.resolve(gamepad::active_name().as_deref());
        // While a binding is being captured every input belongs to it, the
        // frame it lands included (Enter bound to chat must not also open
        // the next capture).
        let was_capturing = self.controls.capturing();
        let mut changed = false;
        if self.tab == TAB_CONTROLS {
            changed |= self.controls.run_capture(settings, nav, style);
        }
        let ui_nav = if was_capturing { nav.quiet() } else { nav.clone() };
        if !was_capturing {
            if nav.start {
                return Outcome::Close;
            }
            if nav.back {
                return Outcome::Back;
            }
        }

        let w = (screen_width() * 0.82).clamp(640.0, 1060.0);
        let h = (screen_height() - 24.0).clamp(420.0, 720.0);
        let (x, y) = centre(w, h);
        panel(x, y, w, h);
        text("SETTINGS", x + 24.0, y + 40.0, 30.0, FILL);
        text_right("saved as you change them", x + w - 24.0, y + 40.0, 17.0, DIM);

        self.ui.begin(&ui_nav);
        let mut tab = self.tab;
        if self.ui.tabs(x + 24.0, y + 54.0, &TABS, &mut tab) {
            self.show_tab(tab);
        }
        let hint_x = x + 24.0 + 3.0 * 150.0;
        let tab_hint = match nav.device {
            crate::client::input::Device::Gamepad => format!(
                "{} / {} switch tabs",
                PadInput::LeftBumper.label(style),
                PadInput::RightBumper.label(style)
            ),
            crate::client::input::Device::KeyboardMouse => "Q / E switch tabs".to_string(),
        };
        text(&tab_hint, hint_x.min(x + w - 200.0), y + 76.0, 16.0, FAINT);

        // The Controls tab pins its column titles above the table.
        let top = if self.tab == TAB_CONTROLS { y + 124.0 } else { y + 104.0 };
        let footer_y = y + h - 82.0;
        // The Controls tab keeps a strip above its buttons for the notice of
        // what a rebind moved, so it never covers the row being edited.
        let bottom = if self.tab == TAB_CONTROLS { footer_y - 42.0 } else { footer_y - 10.0 };
        if !was_capturing && nav.wheel != 0.0 {
            self.scroll[self.tab] -= nav.wheel.signum() * 48.0;
        }
        let scroll = self.scroll[self.tab];
        self.ui.set_clip(Some((top, bottom)));

        let back;
        let content_h;
        match self.tab {
            TAB_GENERAL => {
                changed |= general::page(&mut self.ui, settings, x + 20.0, top - scroll, w - 40.0);
                content_h = general::ROWS as f32 * general::ROW_H;
                self.ui.set_clip(None);
                back = self.ui.button(Rect::new(x + w / 2.0 - 110.0, footer_y, 220.0, 40.0), 1000, 0, "Back");
            }
            TAB_CONTROLS => {
                let out = self
                    .controls
                    .page(&mut self.ui, settings, (x + 20.0, top - scroll, w - 40.0), (top - 6.0, footer_y), style);
                changed |= out.changed;
                back = out.back;
                content_h = out.content_h;
            }
            _ => {
                let left_w = w * 0.56;
                let out = pad_page::page(&mut self.ui, &mut settings.gamepad, (x + 20.0, top - scroll, left_w), footer_y);
                changed |= out.changed;
                back = out.back;
                content_h = out.content_h;
                let pad = nav.pad.connected.then_some(&nav.pad.now);
                let vx = x + 40.0 + left_w;
                pad_page::draw_visualiser(vx, top, x + w - 20.0 - vx, pad, &settings.gamepad, style);
            }
        }
        self.ui.end();

        // Keep the focused row in view when the keys or the pad move focus,
        // with a row of context around it so the player sees what is next.
        let view = bottom - top;
        let margin = (view * 0.12).min(40.0);
        if self.ui.moved_by_keys() {
            if let Some(r) = self.ui.focused_rect().filter(|r| r.y < footer_y - 1.0) {
                if r.y < top + margin {
                    self.scroll[self.tab] -= top + margin - r.y;
                } else if r.y + r.h > bottom - margin {
                    self.scroll[self.tab] += r.y + r.h - (bottom - margin);
                }
            }
        }
        let max = (content_h - view).max(0.0);
        self.scroll[self.tab] = self.scroll[self.tab].clamp(0.0, max);
        if max > 0.0 {
            // A thin scrollbar on the right edge of the content.
            let track_x = x + w - 12.0;
            draw_rectangle(track_x, top, 4.0, view, Color::new(1.0, 1.0, 1.0, 0.06));
            let thumb_h = (view * view / content_h).max(24.0);
            let thumb_y = top + (view - thumb_h) * (self.scroll[self.tab] / max);
            draw_rectangle(track_x, thumb_y, 4.0, thumb_h, Color::new(0.30, 0.85, 0.55, 0.6));
        }

        let mut items = vec![
            (PadInput::South.label(style), "Enter", "select"),
            (PadInput::East.label(style), "Esc", "back"),
        ];
        if self.tab == TAB_CONTROLS {
            items.push((PadInput::West.label(style), "Del", "clear"));
        } else {
            items.push(("D-pad", "Left/Right", "adjust"));
        }
        hints(y + h - 16.0, nav.device, &items);
        pad_toast();
        if self.tab == TAB_CONTROLS {
            self.controls.draw_capture(style);
        }

        if changed {
            settings.gamepad.sanitize();
            settings.save();
        }
        if back {
            Outcome::Back
        } else if changed {
            Outcome::Changed
        } else {
            Outcome::Nothing
        }
    }
}
