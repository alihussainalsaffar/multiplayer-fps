//! Keyboard and mouse inputs: what can be bound, what each is called in the
//! settings file and on screen, and reading them from macroquad.

use super::side_buttons::{self, Side};
use macroquad::prelude::{
    get_keys_pressed, is_key_down, is_key_pressed, is_mouse_button_down, is_mouse_button_pressed, KeyCode, MouseButton,
};

/// A mouse button. Left, right and middle come from macroquad; the side
/// buttons (Mouse 4 "back", Mouse 5 "forward") from `side_buttons`, which
/// reads them on Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mouse {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

impl Mouse {
    fn button(self) -> Option<MouseButton> {
        match self {
            Mouse::Left => Some(MouseButton::Left),
            Mouse::Right => Some(MouseButton::Right),
            Mouse::Middle => Some(MouseButton::Middle),
            Mouse::Back | Mouse::Forward => None,
        }
    }

    fn side(self) -> Option<Side> {
        match self {
            Mouse::Back => Some(Side::Back),
            Mouse::Forward => Some(Side::Forward),
            _ => None,
        }
    }

    fn down(self) -> bool {
        match (self.button(), self.side()) {
            (Some(button), _) => is_mouse_button_down(button),
            (_, Some(side)) => side_buttons::down(side),
            _ => false,
        }
    }

    fn pressed(self) -> bool {
        match (self.button(), self.side()) {
            (Some(button), _) => is_mouse_button_pressed(button),
            (_, Some(side)) => side_buttons::pressed(side),
            _ => false,
        }
    }

    pub const ALL: [Mouse; 5] = [Mouse::Left, Mouse::Right, Mouse::Middle, Mouse::Back, Mouse::Forward];
}

/// One keyboard-and-mouse input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyInput {
    Key(KeyCode),
    Mouse(Mouse),
    WheelUp,
    WheelDown,
}

/// Every key that may be bound. Escape and Backspace are missing on purpose:
/// they cancel and clear while rebinding, and Escape always opens the menu.
const BINDABLE_KEYS: &[KeyCode] = {
    use KeyCode::*;
    &[
        Space, Apostrophe, Comma, Minus, Period, Slash, Key0, Key1, Key2, Key3, Key4, Key5, Key6, Key7, Key8, Key9,
        Semicolon, Equal, A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z, LeftBracket,
        Backslash, RightBracket, GraveAccent, Enter, Tab, Insert, Delete, Right, Left, Down, Up, PageUp, PageDown,
        Home, End, CapsLock, ScrollLock, NumLock, PrintScreen, Pause, F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11,
        F12, Kp0, Kp1, Kp2, Kp3, Kp4, Kp5, Kp6, Kp7, Kp8, Kp9, KpDecimal, KpDivide, KpMultiply, KpSubtract, KpAdd,
        KpEnter, KpEqual, LeftShift, LeftControl, LeftAlt, RightShift, RightControl, RightAlt, Menu,
    ]
};

pub fn is_bindable(key: KeyCode) -> bool {
    BINDABLE_KEYS.contains(&key)
}

impl KeyInput {
    /// The name written to the settings file.
    pub fn config_name(self) -> String {
        match self {
            KeyInput::Key(key) => format!("{key:?}"),
            KeyInput::Mouse(Mouse::Left) => "MouseLeft".into(),
            KeyInput::Mouse(Mouse::Right) => "MouseRight".into(),
            KeyInput::Mouse(Mouse::Middle) => "MouseMiddle".into(),
            KeyInput::Mouse(Mouse::Back) => "Mouse4".into(),
            KeyInput::Mouse(Mouse::Forward) => "Mouse5".into(),
            KeyInput::WheelUp => "WheelUp".into(),
            KeyInput::WheelDown => "WheelDown".into(),
        }
    }

    /// Reads a settings-file name, forgiving about case and common aliases.
    pub fn parse(text: &str) -> Option<KeyInput> {
        let lower = text.trim().to_ascii_lowercase().replace([' ', '_', '-'], "");
        let mouse = match lower.as_str() {
            "mouseleft" | "lmb" | "mouse1" | "leftmouse" => Some(KeyInput::Mouse(Mouse::Left)),
            "mouseright" | "rmb" | "mouse2" | "rightmouse" => Some(KeyInput::Mouse(Mouse::Right)),
            "mousemiddle" | "mmb" | "mouse3" | "middlemouse" => Some(KeyInput::Mouse(Mouse::Middle)),
            "mouse4" | "mouseback" | "xbutton1" => Some(KeyInput::Mouse(Mouse::Back)),
            "mouse5" | "mouseforward" | "xbutton2" => Some(KeyInput::Mouse(Mouse::Forward)),
            "wheelup" | "mwheelup" | "mousewheelup" => Some(KeyInput::WheelUp),
            "wheeldown" | "mwheeldown" | "mousewheeldown" => Some(KeyInput::WheelDown),
            "ctrl" | "control" | "lctrl" => Some(KeyInput::Key(KeyCode::LeftControl)),
            "shift" | "lshift" => Some(KeyInput::Key(KeyCode::LeftShift)),
            "alt" | "lalt" => Some(KeyInput::Key(KeyCode::LeftAlt)),
            "return" => Some(KeyInput::Key(KeyCode::Enter)),
            _ => None,
        };
        if mouse.is_some() {
            return mouse;
        }
        // A bare digit means the number row.
        if lower.len() == 1 && lower.as_bytes()[0].is_ascii_digit() {
            let digit = format!("key{lower}");
            return BINDABLE_KEYS
                .iter()
                .find(|k| format!("{k:?}").to_ascii_lowercase() == digit)
                .map(|k| KeyInput::Key(*k));
        }
        BINDABLE_KEYS
            .iter()
            .find(|k| format!("{k:?}").to_ascii_lowercase() == lower)
            .map(|k| KeyInput::Key(*k))
    }

    /// Short name for the screen: "Space", "LMB", "Left Ctrl", "1".
    pub fn label(self) -> String {
        use KeyCode::*;
        let key = match self {
            KeyInput::Mouse(Mouse::Left) => return "LMB".into(),
            KeyInput::Mouse(Mouse::Right) => return "RMB".into(),
            KeyInput::Mouse(Mouse::Middle) => return "MMB".into(),
            KeyInput::Mouse(Mouse::Back) => return "Mouse 4".into(),
            KeyInput::Mouse(Mouse::Forward) => return "Mouse 5".into(),
            KeyInput::WheelUp => return "Wheel Up".into(),
            KeyInput::WheelDown => return "Wheel Down".into(),
            KeyInput::Key(key) => key,
        };
        let fixed = match key {
            Key0 => "0",
            Key1 => "1",
            Key2 => "2",
            Key3 => "3",
            Key4 => "4",
            Key5 => "5",
            Key6 => "6",
            Key7 => "7",
            Key8 => "8",
            Key9 => "9",
            Apostrophe => "'",
            Comma => ",",
            Minus => "-",
            Period => ".",
            Slash => "/",
            Semicolon => ";",
            Equal => "=",
            LeftBracket => "[",
            Backslash => "\\",
            RightBracket => "]",
            GraveAccent => "`",
            LeftShift => "Left Shift",
            RightShift => "Right Shift",
            LeftControl => "Left Ctrl",
            RightControl => "Right Ctrl",
            LeftAlt => "Left Alt",
            RightAlt => "Right Alt",
            PageUp => "Page Up",
            PageDown => "Page Down",
            CapsLock => "Caps Lock",
            ScrollLock => "Scroll Lock",
            NumLock => "Num Lock",
            PrintScreen => "Print Screen",
            Delete => "Del",
            Insert => "Ins",
            KpDecimal => "Num .",
            KpDivide => "Num /",
            KpMultiply => "Num *",
            KpSubtract => "Num -",
            KpAdd => "Num +",
            KpEnter => "Num Enter",
            KpEqual => "Num =",
            Escape => "Esc",
            _ => "",
        };
        if !fixed.is_empty() {
            return fixed.into();
        }
        let name = format!("{key:?}");
        match name.strip_prefix("Kp") {
            Some(digit) => format!("Num {digit}"),
            None => name,
        }
    }

    /// Held right now. `wheel` is this frame's vertical wheel movement: a
    /// wheel "button" is down only on the frame it turns.
    pub fn down(self, wheel: f32) -> bool {
        match self {
            KeyInput::Key(key) => is_key_down(key),
            KeyInput::Mouse(button) => button.down(),
            KeyInput::WheelUp => wheel > 0.0,
            KeyInput::WheelDown => wheel < 0.0,
        }
    }

    /// Went down this frame.
    pub fn pressed(self, wheel: f32) -> bool {
        match self {
            KeyInput::Key(key) => is_key_pressed(key),
            KeyInput::Mouse(button) => button.pressed(),
            KeyInput::WheelUp => wheel > 0.0,
            KeyInput::WheelDown => wheel < 0.0,
        }
    }

    pub fn is_mouse(self) -> bool {
        !matches!(self, KeyInput::Key(_))
    }
}

/// The first bindable key or mouse input that went down this frame, for
/// the rebinding screen. Escape and Backspace are the caller's to handle.
pub fn captured(wheel: f32) -> Option<KeyInput> {
    let mut keys: Vec<KeyCode> = get_keys_pressed().into_iter().filter(|k| is_bindable(*k)).collect();
    // The set is unordered; sort so two keys on one frame pick the same one.
    keys.sort_by_key(|k| *k as u32);
    if let Some(key) = keys.first() {
        return Some(KeyInput::Key(*key));
    }
    if let Some(button) = Mouse::ALL.into_iter().find(|b| b.pressed()) {
        return Some(KeyInput::Mouse(button));
    }
    if wheel > 0.0 {
        Some(KeyInput::WheelUp)
    } else if wheel < 0.0 {
        Some(KeyInput::WheelDown)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bindable_key_round_trips_through_its_name() {
        for key in BINDABLE_KEYS {
            let input = KeyInput::Key(*key);
            assert_eq!(KeyInput::parse(&input.config_name()), Some(input), "{key:?}");
        }
        for input in [
            KeyInput::Mouse(Mouse::Left),
            KeyInput::Mouse(Mouse::Right),
            KeyInput::Mouse(Mouse::Middle),
            KeyInput::WheelUp,
            KeyInput::WheelDown,
        ] {
            assert_eq!(KeyInput::parse(&input.config_name()), Some(input));
        }
    }

    #[test]
    fn names_are_forgiving_and_labels_are_short() {
        assert_eq!(KeyInput::parse("space"), Some(KeyInput::Key(KeyCode::Space)));
        assert_eq!(KeyInput::parse("LMB"), Some(KeyInput::Mouse(Mouse::Left)));
        assert_eq!(KeyInput::parse("3"), Some(KeyInput::Key(KeyCode::Key3)));
        assert_eq!(KeyInput::parse("ctrl"), Some(KeyInput::Key(KeyCode::LeftControl)));
        assert_eq!(KeyInput::parse("Escape"), None, "reserved for the menu");
        // The side buttons, read from the system on Windows.
        assert_eq!(KeyInput::parse("Mouse4"), Some(KeyInput::Mouse(Mouse::Back)));
        assert_eq!(KeyInput::parse("xbutton2"), Some(KeyInput::Mouse(Mouse::Forward)));
        assert_eq!(KeyInput::Mouse(Mouse::Back).label(), "Mouse 4");
        assert_eq!(KeyInput::parse(&KeyInput::Mouse(Mouse::Forward).config_name()), Some(KeyInput::Mouse(Mouse::Forward)));
        assert_eq!(KeyInput::Key(KeyCode::Key1).label(), "1");
        assert_eq!(KeyInput::Key(KeyCode::LeftControl).label(), "Left Ctrl");
        assert_eq!(KeyInput::Key(KeyCode::Kp5).label(), "Num 5");
        assert_eq!(KeyInput::Mouse(Mouse::Left).label(), "LMB");
    }
}
