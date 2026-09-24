//! Menus: the main menu (play vs bots, multiplayer, settings), the match
//! setup screen with its map preview, the settings screen (General, Controls
//! and Gamepad tabs), and the pause menu over a running game.
//!
//! Immediate-mode: each frame the menu is drawn and its widgets answer "was I
//! clicked / changed?" in the same call, so a setting changed anywhere else
//! simply shows up next frame. Everything works with the mouse, the keyboard
//! and a gamepad alike: arrows / D-pad / left stick move a clearly drawn
//! focus, Enter / A activates, Escape / B goes back, left and right adjust,
//! Q / E and the bumpers switch tabs.

pub mod controls;
pub mod focus;
pub mod general;
pub mod nav;
pub mod pad_page;
pub mod screen;
pub mod setup;
pub mod ui;

use macroquad::prelude::*;

use super::input::gamepad::{self, PadInput, PadStyle};
use super::input::Device;
use super::settings::Settings;
pub use screen::{Outcome as SettingsOutcome, SettingsScreen, TAB_CONTROLS, TAB_GAMEPAD, TAB_GENERAL};
pub use setup::{SetupOutcome, SetupScreen};
use ui::{dim_screen, hints, pad_toast, panel, text_centered, Ui, DIM, FILL};

/// Crosshair colours offered in the settings, as 0xRRGGBB.
pub const CROSSHAIR_COLORS: [(u32, &str); 6] = [
    (0x00ff_ffff, "white"),
    (0x0033_ff66, "green"),
    (0x0000_e5ff, "cyan"),
    (0x00ff_e04d, "yellow"),
    (0x00ff_4d9a, "pink"),
    (0x00ff_3b3b, "red"),
];

/// What the player chose in a menu this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    Resume,
    /// Leave the match for the main menu.
    MainMenu,
    /// Leave the match and close the game.
    QuitGame,
    /// Something in `Settings` changed and has been saved.
    SettingsChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Main,
    Settings,
}

/// The menu over a running game (Escape or Start). The game keeps running
/// underneath - it is multiplayer, nothing can pause the others.
pub struct PauseMenu {
    open: bool,
    page: Page,
    ui: Ui,
    screen: SettingsScreen,
    /// The input that opened the menu this frame (Escape, Start) must not
    /// also be read by it as "back".
    just_opened: bool,
}

impl Default for PauseMenu {
    fn default() -> Self {
        PauseMenu::new()
    }
}

impl PauseMenu {
    pub fn new() -> PauseMenu {
        PauseMenu {
            open: false,
            page: Page::Main,
            ui: Ui::new(),
            screen: SettingsScreen::new(),
            just_opened: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
        self.just_opened = true;
        self.page = Page::Main;
        self.ui.set_focus(0);
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// Open straight on the settings (the preview uses it).
    pub fn open_settings(&mut self, tab: usize) {
        self.open = true;
        self.just_opened = true;
        self.page = Page::Settings;
        self.screen.show_tab(tab);
    }

    /// Draw the menu and handle its input. Back backs out one level; Start
    /// closes it from anywhere.
    pub fn frame(&mut self, settings: &mut Settings) -> Option<MenuAction> {
        if !self.open {
            return None;
        }
        dim_screen();
        let mut nav = nav::read();
        if std::mem::take(&mut self.just_opened) {
            nav = nav.quiet();
        }

        match self.page {
            Page::Main => {
                if nav.back || nav.start {
                    self.close();
                    return Some(MenuAction::Resume);
                }
                self.ui.begin(&nav);
                let choice = button_column(&mut self.ui, "PAUSED", &["Resume", "Settings", "Main menu", "Quit game"]);
                self.ui.end();
                let style = settings.gamepad.button_style.resolve(gamepad::active_name().as_deref());
                hints(
                    screen_height() - 22.0,
                    nav.device,
                    &[
                        (PadInput::South.label(style), "Enter", "select"),
                        (PadInput::East.label(style), "Esc", "resume"),
                    ],
                );
                pad_line(screen_height() - 50.0);
                pad_toast();
                match choice {
                    Some(0) => {
                        self.close();
                        Some(MenuAction::Resume)
                    }
                    Some(1) => {
                        self.page = Page::Settings;
                        None
                    }
                    Some(2) => Some(MenuAction::MainMenu),
                    Some(3) => Some(MenuAction::QuitGame),
                    _ => None,
                }
            }
            Page::Settings => match self.screen.frame_with(settings, &nav) {
                SettingsOutcome::Back => {
                    self.page = Page::Main;
                    self.ui.set_focus(1);
                    None
                }
                SettingsOutcome::Close => {
                    self.close();
                    Some(MenuAction::Resume)
                }
                SettingsOutcome::Changed => Some(MenuAction::SettingsChanged),
                SettingsOutcome::Nothing => None,
            },
        }
    }
}

// ------------------------------------------------------------- main menu

/// What the player picked on the main menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainChoice {
    PlayBots,
    Multiplayer,
    Settings,
    Quit,
}

const MAIN_ITEMS: [&str; 4] = ["Play vs bots", "Multiplayer", "Settings", "Quit"];

/// The title screen of the graphical launcher.
#[derive(Default)]
pub struct MainMenu {
    ui: Ui,
}

impl MainMenu {
    pub fn new() -> MainMenu {
        MainMenu::default()
    }

    /// One frame of the title screen.
    pub fn frame(&mut self, time: f32) -> Option<MainChoice> {
        clear_background(Color::new(0.03, 0.035, 0.05, 1.0));
        draw_backdrop(time);
        let nav = nav::read();

        let title = "MAZE WARS";
        let size = (screen_height() * 0.12).clamp(48.0, 110.0);
        let pulse = 0.85 + 0.15 * (time * 2.0).sin();
        text_centered(
            title,
            screen_width() / 2.0,
            screen_height() * 0.24,
            size,
            Color::new(0.30 * pulse, 0.95 * pulse, 0.55 * pulse, 1.0),
        );
        text_centered(
            "a 1974 classic, rebuilt",
            screen_width() / 2.0,
            screen_height() * 0.24 + 34.0,
            22.0,
            DIM,
        );

        self.ui.begin(&nav);
        let w = 340.0;
        let x = (screen_width() - w) / 2.0;
        let top = screen_height() * 0.42;
        let mut choice = None;
        for (i, label) in MAIN_ITEMS.iter().enumerate() {
            if self.ui.button(Rect::new(x, top + i as f32 * 60.0, w, 48.0), i as i32, 0, label) {
                choice = Some(i);
            }
        }
        self.ui.end();
        // B on the title screen points at Quit rather than quitting at once.
        if nav.back && nav.device == Device::Gamepad {
            self.ui.set_focus(MAIN_ITEMS.len() - 1);
        }

        let hint = match nav.device {
            Device::Gamepad => {
                let style = gamepad::active_name().map_or(PadStyle::Xbox, |n| gamepad::style_for_name(&n));
                format!("D-pad or stick to choose   {} to select", PadInput::South.label(style))
            }
            Device::KeyboardMouse => "Arrows or mouse to choose   ·   F11 fullscreen   ·   Alt+F4 quits".to_string(),
        };
        text_centered(&hint, screen_width() / 2.0, screen_height() - 24.0, 16.0, DIM);
        pad_line(screen_height() - 50.0);
        pad_toast();

        // Escape does nothing here on purpose: the title screen is where the
        // game rests, and leaving it takes a deliberate Quit (or Alt+F4).
        match choice {
            Some(0) => Some(MainChoice::PlayBots),
            Some(1) => Some(MainChoice::Multiplayer),
            Some(2) => Some(MainChoice::Settings),
            Some(3) => Some(MainChoice::Quit),
            _ => None,
        }
    }
}

/// What the player picked on the multiplayer menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MultiplayerChoice {
    /// Find a game on the network, or type an address.
    Join,
    /// Run a server here for others to join.
    Host,
    Back,
}

const MULTIPLAYER_ITEMS: [&str; 3] = ["Join a game", "Host a game", "Back"];

/// Join or host, between the main menu and the next screen.
#[derive(Default)]
pub struct MultiplayerMenu {
    ui: Ui,
}

impl MultiplayerMenu {
    pub fn new() -> MultiplayerMenu {
        MultiplayerMenu::default()
    }

    pub fn frame(&mut self, time: f32) -> Option<MultiplayerChoice> {
        clear_background(Color::new(0.03, 0.035, 0.05, 1.0));
        draw_backdrop(time);
        let nav = nav::read();
        if nav.back {
            return Some(MultiplayerChoice::Back);
        }
        self.ui.begin(&nav);
        let clicked = button_column(&mut self.ui, "MULTIPLAYER", &MULTIPLAYER_ITEMS);
        self.ui.end();
        text_centered(
            "Join: games on your network are listed automatically   ·   Host: others join you",
            screen_width() / 2.0,
            screen_height() - 24.0,
            16.0,
            DIM,
        );
        pad_toast();
        match clicked {
            Some(0) => Some(MultiplayerChoice::Join),
            Some(1) => Some(MultiplayerChoice::Host),
            Some(2) => Some(MultiplayerChoice::Back),
            _ => None,
        }
    }
}

/// The settings screen on its own (from the main menu). Returns true when
/// the player backs out.
pub fn settings_screen_frame(settings: &mut Settings, screen: &mut SettingsScreen) -> bool {
    clear_background(Color::new(0.03, 0.035, 0.05, 1.0));
    matches!(screen.frame(settings), SettingsOutcome::Back | SettingsOutcome::Close)
}

/// "Gamepad: <name>" when one is connected, so a player can see it was found.
fn pad_line(y: f32) {
    if let Some(name) = gamepad::active_name() {
        text_centered(&format!("Gamepad: {name}"), screen_width() / 2.0, y, 17.0, FILL);
    }
}

/// A slowly drifting maze silhouette behind the title.
fn draw_backdrop(time: f32) {
    let cell = 36.0;
    let offset = (time * 6.0) % cell;
    let cols = (screen_width() / cell) as i32 + 2;
    let rows = (screen_height() / cell) as i32 + 2;
    for y in 0..rows {
        for x in 0..cols {
            // A cheap deterministic pattern standing in for a maze.
            if (x * 7 + y * 13 + (x * y) % 5) % 5 < 2 {
                draw_rectangle(
                    x as f32 * cell - offset,
                    y as f32 * cell - offset,
                    cell - 5.0,
                    cell - 5.0,
                    Color::new(0.06, 0.08, 0.10, 1.0),
                );
            }
        }
    }
}

/// A titled panel of stacked buttons; the index activated, if any.
fn button_column(ui: &mut Ui, title: &str, labels: &[&str]) -> Option<usize> {
    let w = 320.0;
    let h = 90.0 + labels.len() as f32 * 56.0 + 10.0;
    let x = (screen_width() - w) / 2.0;
    let y = (screen_height() - h) / 2.0;
    panel(x, y, w, h);
    text_centered(title, x + w / 2.0, y + 50.0, 34.0, FILL);
    let mut clicked = None;
    for (i, label) in labels.iter().enumerate() {
        if ui.button(Rect::new(x + 30.0, y + 80.0 + i as f32 * 56.0, w - 60.0, 44.0), i as i32, 0, label) {
            clicked = Some(i);
        }
    }
    clicked
}

pub fn skin_name(skin: u8) -> String {
    if skin == 0 {
        "Classic eyeball".to_string()
    } else {
        format!("Character {}", (b'A' + skin - 1) as char)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::settings::CHARACTER_SKINS;

    #[test]
    fn skins_are_named_from_the_classic_eyeball_through_the_letters() {
        assert_eq!(skin_name(0), "Classic eyeball");
        assert_eq!(skin_name(1), "Character A");
        assert_eq!(skin_name(CHARACTER_SKINS), "Character R");
    }

    #[test]
    fn the_default_crosshair_colour_is_one_the_menu_offers() {
        let default = Settings::default().crosshair_color;
        assert!(CROSSHAIR_COLORS.iter().any(|(c, _)| *c == default));
    }
}
