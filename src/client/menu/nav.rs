//! Menu navigation input from keyboard, mouse and gamepad, merged.
//!
//! Directions repeat while held (after a pause, then quickly), for the arrow
//! keys, the D-pad and the left stick alike. One reader is shared by every
//! menu screen, and each screen reads it once per frame, so a press is seen
//! by exactly one screen.

use std::cell::RefCell;

use macroquad::math::{vec2, Vec2};
use macroquad::prelude::*;

use crate::client::input::gamepad::{self, PadEdges, PadFrame, PadInput};
use crate::client::input::Device;

/// Menu actions this frame.
#[derive(Debug, Clone, Default)]
pub struct Nav {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    /// Enter, Space, pad A.
    pub accept: bool,
    /// Escape, pad B.
    pub back: bool,
    /// Pad Start: closes the pause menu from anywhere.
    pub start: bool,
    /// Delete, Backspace, pad X: clears the focused binding.
    pub clear: bool,
    /// Q / Page Up / LB and E / Page Down / RB.
    pub prev_tab: bool,
    pub next_tab: bool,
    pub mouse: Vec2,
    pub mouse_moved: bool,
    pub click: bool,
    pub wheel: f32,
    /// The raw pad, for the rebinding capture and the stick visualiser.
    pub pad: PadFrame,
    /// Which device the player is using, for the hints at the bottom.
    pub device: Device,
    /// This read resynchronised after a pause: no presses are reported.
    pub resynced: bool,
}

impl Nav {
    /// Nothing pressed, for a screen that is busy capturing a binding.
    pub fn quiet(&self) -> Nav {
        Nav {
            mouse: self.mouse,
            pad: self.pad,
            device: self.device,
            resynced: self.resynced,
            ..Default::default()
        }
    }
}

const REPEAT_DELAY: f64 = 0.38;
const REPEAT_EVERY: f64 = 0.075;
/// The left stick navigates past this, along its dominant axis.
const STICK_NAV: f32 = 0.6;

#[derive(Default)]
struct Reader {
    edges: PadEdges,
    /// Per direction: when it next fires while held.
    next_fire: [Option<f64>; 4],
    last_mouse: Option<Vec2>,
    device: Device,
}

thread_local! {
    // Already const: clippy 1.94 misreads the `const {}` form as missing.
    #[allow(clippy::missing_const_for_thread_local)]
    static READER: RefCell<Option<Reader>> = const { RefCell::new(None) };
}

/// This frame's menu input. Call once per frame per visible screen.
pub fn read() -> Nav {
    // Mouse 4 and 5 for the rebinding screen.
    crate::client::input::side_buttons::poll();
    READER.with(|r| r.borrow_mut().get_or_insert_with(Reader::default).read())
}

impl Reader {
    fn read(&mut self) -> Nav {
        let now = gamepad::now();
        let (pad, resynced) = self.edges.update(gamepad::poll(), now);
        let (mx, my) = mouse_position();
        let mouse = vec2(mx, my);
        let mouse_moved = self.last_mouse.is_some_and(|m| (m - mouse).length() > 1.5);
        self.last_mouse = Some(mouse);

        let stick = pad.now.left;
        let horizontal = stick.x.abs() > stick.y.abs();
        let held = [
            is_key_down(KeyCode::Up) || pad.held(PadInput::DPadUp) || (!horizontal && stick.y > STICK_NAV),
            is_key_down(KeyCode::Down) || pad.held(PadInput::DPadDown) || (!horizontal && stick.y < -STICK_NAV),
            is_key_down(KeyCode::Left) || pad.held(PadInput::DPadLeft) || (horizontal && stick.x < -STICK_NAV),
            is_key_down(KeyCode::Right) || pad.held(PadInput::DPadRight) || (horizontal && stick.x > STICK_NAV),
        ];
        let mut fire = [false; 4];
        for (i, down) in held.into_iter().enumerate() {
            match (down, self.next_fire[i]) {
                (false, _) => self.next_fire[i] = None,
                (true, None) => {
                    // A direction already held when this reader resyncs was
                    // pressed for another screen: wait for the repeat.
                    fire[i] = !resynced;
                    self.next_fire[i] = Some(now + REPEAT_DELAY);
                }
                (true, Some(at)) if now >= at => {
                    fire[i] = true;
                    self.next_fire[i] = Some(now + REPEAT_EVERY);
                }
                (true, Some(_)) => {}
            }
        }

        let key = |k: KeyCode| is_key_pressed(k);
        let keyboard_used = !get_keys_pressed().is_empty() || is_mouse_button_pressed(MouseButton::Left) || mouse_moved;
        let pad_used = pad.any_pressed() || stick.length() > STICK_NAV;
        if pad_used && !keyboard_used {
            self.device = Device::Gamepad;
        } else if keyboard_used && !pad_used {
            self.device = Device::KeyboardMouse;
        }

        let mut nav = Nav {
            up: fire[0],
            down: fire[1],
            left: fire[2],
            right: fire[3],
            accept: key(KeyCode::Enter) || key(KeyCode::KpEnter) || key(KeyCode::Space) || pad.pressed(PadInput::South),
            back: key(KeyCode::Escape) || pad.pressed(PadInput::East),
            start: pad.pressed(PadInput::Start),
            clear: key(KeyCode::Delete) || key(KeyCode::Backspace) || pad.pressed(PadInput::West),
            prev_tab: key(KeyCode::Q) || key(KeyCode::PageUp) || pad.pressed(PadInput::LeftBumper),
            next_tab: key(KeyCode::E) || key(KeyCode::PageDown) || pad.pressed(PadInput::RightBumper),
            mouse,
            mouse_moved,
            click: is_mouse_button_pressed(MouseButton::Left),
            wheel: mouse_wheel().1,
            pad,
            device: self.device,
            resynced,
        };
        if resynced {
            // The screen just appeared: whatever was pressed this frame was
            // meant for the screen before it (the Escape that opened the
            // pause menu must not also close it).
            nav = nav.quiet();
        }
        nav
    }
}
