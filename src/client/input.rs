//! Keyboard and mouse, turned into one `Intent` per frame.
//!
//! Everything downstream works on the intent rather than on raw keys, so the
//! bindings live in one place and chat typing can swallow the keyboard
//! without every other system having to know.

use macroquad::prelude::*;

use super::settings::Settings;
use crate::game::Weapon;

/// Turn speed for the arrow keys, radians per second.
const KEY_TURN_SPEED: f32 = 2.6;
/// Radians per unit of normalised mouse movement at sensitivity 1.
const MOUSE_SCALE: f32 = 2.6;
/// Grabbing the cursor warps it back to the centre, and each warp reports as
/// one huge delta. Real movement between two frames is tiny next to it, so
/// anything this large is the warp, not the player's hand.
const MOUSE_WARP_JUMP: f32 = 0.12;
const MAX_CHAT: usize = 120;

#[derive(Debug, Clone, Default)]
pub struct Intent {
    /// -1..1 each.
    pub forward: f32,
    pub strafe: f32,
    /// Radians to turn and to look up this frame.
    pub turn: f32,
    pub look_up: f32,
    /// This frame's trigger press (semi-automatic weapons fire on this).
    pub fire_pressed: bool,
    /// The trigger is held (automatic weapons keep firing on this).
    pub fire_held: bool,
    pub reload: bool,
    pub select: Option<Weapon>,
    /// +1 next weapon, -1 previous (mouse wheel).
    pub cycle: i32,
    pub last_weapon: bool,
    pub show_scores: bool,
    /// A chat line the player just sent.
    pub chat: Option<String>,
    pub toggle_classic: bool,
    pub toggle_fps: bool,
    /// Escape: the main loop decides what it means (release the mouse, menu).
    pub escape: bool,
}

pub struct Input {
    mouse_grabbed: bool,
}

impl Default for Input {
    fn default() -> Self {
        Input::new()
    }
}

impl Input {
    pub fn new() -> Input {
        Input {
            mouse_grabbed: false,
        }
    }

    pub fn grab_mouse(&mut self, grab: bool) {
        self.mouse_grabbed = grab;
        set_cursor_grab(grab);
        show_mouse(!grab);
    }

    pub fn mouse_grabbed(&self) -> bool {
        self.mouse_grabbed
    }

    /// Read this frame. `chat_input` is the open chat line, edited in place.
    pub fn read(&mut self, settings: &Settings, chat_input: &mut Option<String>, dt: f32) -> Intent {
        let mut intent = Intent {
            show_scores: is_key_down(KeyCode::Tab),
            ..Default::default()
        };

        // While typing, the keyboard belongs to the chat line and nothing else.
        if let Some(line) = chat_input.as_mut() {
            while let Some(c) = get_char_pressed() {
                if !c.is_control() && line.chars().count() < MAX_CHAT {
                    line.push(c);
                }
            }
            if is_key_pressed(KeyCode::Backspace) {
                line.pop();
            }
            if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
                let text = line.trim().to_string();
                *chat_input = None;
                if !text.is_empty() {
                    intent.chat = Some(text);
                }
            } else if is_key_pressed(KeyCode::Escape) {
                *chat_input = None;
            }
            return intent;
        }

        if is_key_pressed(KeyCode::T) || is_key_pressed(KeyCode::Enter) {
            // Drain the key that opened the chat so it is not typed into it.
            while get_char_pressed().is_some() {}
            *chat_input = Some(String::new());
            return intent;
        }

        intent.escape = is_key_pressed(KeyCode::Escape);
        if !self.mouse_grabbed && is_mouse_button_pressed(MouseButton::Left) && !intent.escape {
            // The click that recaptures the mouse is not also a shot.
            self.grab_mouse(true);
            return intent;
        }

        if is_key_down(KeyCode::W) || is_key_down(KeyCode::Up) {
            intent.forward += 1.0;
        }
        if is_key_down(KeyCode::S) || is_key_down(KeyCode::Down) {
            intent.forward -= 1.0;
        }
        if is_key_down(KeyCode::D) {
            intent.strafe += 1.0;
        }
        if is_key_down(KeyCode::A) {
            intent.strafe -= 1.0;
        }
        if is_key_down(KeyCode::Right) {
            intent.turn += KEY_TURN_SPEED * dt;
        }
        if is_key_down(KeyCode::Left) {
            intent.turn -= KEY_TURN_SPEED * dt;
        }

        if self.mouse_grabbed {
            let delta = mouse_delta_position();
            if delta.length() < MOUSE_WARP_JUMP {
                let scale = MOUSE_SCALE * settings.sensitivity;
                // mouse_delta_position is last minus current: moving right is
                // negative x, and that should turn right (increase yaw).
                intent.turn -= delta.x * scale;
                let up = delta.y * scale;
                intent.look_up += if settings.invert_y { -up } else { up };
            }
            intent.fire_pressed =
                is_mouse_button_pressed(MouseButton::Left) || is_key_pressed(KeyCode::Space);
            intent.fire_held = is_mouse_button_down(MouseButton::Left) || is_key_down(KeyCode::Space);
        }

        intent.reload = is_key_pressed(KeyCode::R);
        intent.last_weapon = is_key_pressed(KeyCode::Q);
        for (key, weapon) in [
            (KeyCode::Key1, Weapon::Pistol),
            (KeyCode::Key2, Weapon::Smg),
            (KeyCode::Key3, Weapon::Shotgun),
            (KeyCode::Key4, Weapon::Railgun),
            (KeyCode::Key5, Weapon::Rocket),
        ] {
            if is_key_pressed(key) {
                intent.select = Some(weapon);
            }
        }
        let wheel = mouse_wheel().1;
        if wheel > 0.0 {
            intent.cycle = -1;
        } else if wheel < 0.0 {
            intent.cycle = 1;
        }
        intent.toggle_classic = is_key_pressed(KeyCode::F1);
        intent.toggle_fps = is_key_pressed(KeyCode::F3);
        intent
    }
}

/// The next owned weapon after `current` in `direction` (+1 or -1), wrapping.
pub fn cycle_weapon(current: Weapon, owned: u8, direction: i32) -> Option<Weapon> {
    let start = current.index() as i32;
    (1..=5)
        .map(|step| (start + step * direction.signum()).rem_euclid(5) as u8)
        .filter_map(Weapon::from_index)
        .find(|w| owned & w.bit() != 0 && *w != current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycling_skips_weapons_we_do_not_have_and_wraps() {
        let owned = Weapon::Pistol.bit() | Weapon::Shotgun.bit() | Weapon::Rocket.bit();
        assert_eq!(cycle_weapon(Weapon::Pistol, owned, 1), Some(Weapon::Shotgun));
        assert_eq!(cycle_weapon(Weapon::Shotgun, owned, 1), Some(Weapon::Rocket));
        assert_eq!(cycle_weapon(Weapon::Rocket, owned, 1), Some(Weapon::Pistol));
        assert_eq!(cycle_weapon(Weapon::Pistol, owned, -1), Some(Weapon::Rocket));
    }

    #[test]
    fn cycling_with_one_weapon_goes_nowhere() {
        assert_eq!(cycle_weapon(Weapon::Pistol, Weapon::Pistol.bit(), 1), None);
    }
}
