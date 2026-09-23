//! Windowed or fullscreen, switchable at any time.
//!
//! The choice is a setting (Settings > General > Display) and F11 flips it
//! from anywhere: the menus, the login screen and in game. It is saved, and
//! the next start opens the same way.

use macroquad::prelude::*;

use super::settings::Settings;

/// The key that flips between windowed and fullscreen.
pub const TOGGLE_KEY: KeyCode = KeyCode::F11;

/// Make the window match the setting.
pub fn apply(settings: &Settings) {
    set_fullscreen(settings.fullscreen);
    if !settings.fullscreen {
        // Coming back from fullscreen, the window keeps the screen's size on
        // some systems: give it a sensible one again.
        request_new_screen_size(1280.0, 720.0);
    }
}

/// Flip on F11. Call once per frame from every screen; true when it flipped.
pub fn handle_toggle_key(settings: &mut Settings) -> bool {
    if !is_key_pressed(TOGGLE_KEY) {
        return false;
    }
    settings.fullscreen = !settings.fullscreen;
    apply(settings);
    settings.save();
    true
}

/// The labels the settings row cycles through, in `index_of` order.
pub const MODES: [&str; 2] = ["Windowed", "Fullscreen"];

pub fn index_of(settings: &Settings) -> usize {
    usize::from(settings.fullscreen)
}
