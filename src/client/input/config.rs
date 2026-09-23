//! Gamepad preferences and their `gamepad.*` lines in the settings file.

use super::gamepad::{style_for_name, PadStyle};
use super::stance::CrouchMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AimAssist {
    Off,
    #[default]
    Low,
    High,
}

impl AimAssist {
    pub const ALL: [AimAssist; 3] = [AimAssist::Off, AimAssist::Low, AimAssist::High];

    pub fn code(self) -> &'static str {
        match self {
            AimAssist::Off => "off",
            AimAssist::Low => "low",
            AimAssist::High => "high",
        }
    }

    pub fn from_code(code: &str) -> Option<AimAssist> {
        AimAssist::ALL.into_iter().find(|a| a.code() == code.trim().to_ascii_lowercase())
    }
}

/// Which names the prompts and the controls table use for pad buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonStyle {
    /// From the connected pad's name.
    #[default]
    Auto,
    Xbox,
    PlayStation,
}

impl ButtonStyle {
    pub const ALL: [ButtonStyle; 3] = [ButtonStyle::Auto, ButtonStyle::Xbox, ButtonStyle::PlayStation];

    pub fn code(self) -> &'static str {
        match self {
            ButtonStyle::Auto => "auto",
            ButtonStyle::Xbox => "xbox",
            ButtonStyle::PlayStation => "playstation",
        }
    }

    pub fn from_code(code: &str) -> Option<ButtonStyle> {
        ButtonStyle::ALL
            .into_iter()
            .find(|a| a.code() == code.trim().to_ascii_lowercase())
    }

    /// The concrete style, given the active pad's name.
    pub fn resolve(self, pad_name: Option<&str>) -> PadStyle {
        match self {
            ButtonStyle::Xbox => PadStyle::Xbox,
            ButtonStyle::PlayStation => PadStyle::PlayStation,
            ButtonStyle::Auto => pad_name.map_or(PadStyle::Xbox, style_for_name),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GamepadSettings {
    /// Look speed multipliers, horizontal and vertical.
    pub look_x: f32,
    pub look_y: f32,
    /// Radial deadzone: below `deadzone_inner` a stick reads zero, from
    /// `deadzone_outer` out it reads full.
    pub deadzone_inner: f32,
    pub deadzone_outer: f32,
    /// Look response exponent: 1 is linear, higher is finer near the centre.
    pub curve: f32,
    /// Extra turn speed with the look stick held at the edge (0.6 = +60%).
    pub turn_boost: f32,
    pub invert_y: bool,
    /// Swap the sticks: move on the right, look on the left.
    pub southpaw: bool,
    pub aim_assist: AimAssist,
    pub vibration: bool,
    pub vibration_strength: f32,
    pub crouch_mode: CrouchMode,
    pub button_style: ButtonStyle,
}

impl Default for GamepadSettings {
    fn default() -> Self {
        GamepadSettings {
            look_x: 1.0,
            look_y: 0.85,
            deadzone_inner: 0.12,
            deadzone_outer: 0.95,
            curve: 1.8,
            turn_boost: 0.6,
            invert_y: false,
            southpaw: false,
            aim_assist: AimAssist::Low,
            vibration: true,
            vibration_strength: 0.8,
            // Tap B to crouch, hold for prone: toggles are the pad norm.
            crouch_mode: CrouchMode::Toggle,
            button_style: ButtonStyle::Auto,
        }
    }
}

pub const LOOK_RANGE: (f32, f32) = (0.2, 4.0);
pub const INNER_RANGE: (f32, f32) = (0.0, 0.4);
pub const OUTER_RANGE: (f32, f32) = (0.6, 1.0);
pub const CURVE_RANGE: (f32, f32) = (1.0, 3.0);
pub const BOOST_RANGE: (f32, f32) = (0.0, 1.5);
/// The outer ring always stays this far outside the inner one.
pub const DEADZONE_GAP: f32 = 0.2;

impl GamepadSettings {
    /// One `gamepad.*` line. Returns false when the key is not one of ours.
    pub fn parse_line(&mut self, key: &str, value: &str) -> bool {
        let Some(name) = key.strip_prefix("gamepad.") else {
            return false;
        };
        let float = |(low, high): (f32, f32)| {
            value
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|f| f.is_finite())
                .map(|f| f.clamp(low, high))
        };
        let boolean = || match value.trim() {
            "true" | "1" | "yes" | "on" => Some(true),
            "false" | "0" | "no" | "off" => Some(false),
            _ => None,
        };
        match name {
            "look_sensitivity_x" => self.look_x = float(LOOK_RANGE).unwrap_or(self.look_x),
            "look_sensitivity_y" => self.look_y = float(LOOK_RANGE).unwrap_or(self.look_y),
            "deadzone_inner" => self.deadzone_inner = float(INNER_RANGE).unwrap_or(self.deadzone_inner),
            "deadzone_outer" => self.deadzone_outer = float(OUTER_RANGE).unwrap_or(self.deadzone_outer),
            "response_curve" => self.curve = float(CURVE_RANGE).unwrap_or(self.curve),
            "turn_boost" => self.turn_boost = float(BOOST_RANGE).unwrap_or(self.turn_boost),
            "invert_y" => self.invert_y = boolean().unwrap_or(self.invert_y),
            "southpaw" => self.southpaw = boolean().unwrap_or(self.southpaw),
            "aim_assist" => self.aim_assist = AimAssist::from_code(value).unwrap_or(self.aim_assist),
            "vibration" => self.vibration = boolean().unwrap_or(self.vibration),
            "vibration_strength" => {
                self.vibration_strength = float((0.0, 1.0)).unwrap_or(self.vibration_strength)
            }
            "crouch_mode" => self.crouch_mode = CrouchMode::from_code(value).unwrap_or(self.crouch_mode),
            "button_style" => self.button_style = ButtonStyle::from_code(value).unwrap_or(self.button_style),
            _ => {}
        }
        true
    }

    /// Keep the deadzone rings apart after any change: an outer ring inside
    /// the inner one would divide by nothing.
    pub fn sanitize(&mut self) {
        self.deadzone_inner = self.deadzone_inner.clamp(INNER_RANGE.0, INNER_RANGE.1);
        self.deadzone_outer = self
            .deadzone_outer
            .clamp(OUTER_RANGE.0, OUTER_RANGE.1)
            .max(self.deadzone_inner + DEADZONE_GAP);
    }

    pub fn write_text(&self, out: &mut String) {
        out.push_str(&format!(
            "gamepad.look_sensitivity_x = {}\ngamepad.look_sensitivity_y = {}\n\
             gamepad.deadzone_inner = {}\ngamepad.deadzone_outer = {}\n\
             gamepad.response_curve = {}\ngamepad.turn_boost = {}\n\
             gamepad.invert_y = {}\ngamepad.southpaw = {}\ngamepad.aim_assist = {}\n\
             gamepad.vibration = {}\ngamepad.vibration_strength = {}\n\
             gamepad.crouch_mode = {}\ngamepad.button_style = {}\n",
            self.look_x,
            self.look_y,
            self.deadzone_inner,
            self.deadzone_outer,
            self.curve,
            self.turn_boost,
            self.invert_y,
            self.southpaw,
            self.aim_assist.code(),
            self.vibration,
            self.vibration_strength,
            self.crouch_mode.code(),
            self.button_style.code(),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamepad_settings_round_trip_and_bad_values_fall_back() {
        let mut g = GamepadSettings {
            look_x: 2.5,
            southpaw: true,
            aim_assist: AimAssist::High,
            crouch_mode: CrouchMode::Hold,
            button_style: ButtonStyle::PlayStation,
            vibration_strength: 0.25,
            ..Default::default()
        };
        g.sanitize();
        let mut text = String::new();
        g.write_text(&mut text);
        let mut back = GamepadSettings::default();
        for line in text.lines() {
            let (k, v) = line.split_once('=').unwrap();
            assert!(back.parse_line(k.trim(), v.trim()));
        }
        assert_eq!(back, g);

        let mut bad = GamepadSettings::default();
        for (k, v) in [
            ("gamepad.aim_assist", "maximum"),
            ("gamepad.look_sensitivity_x", "fast"),
            ("gamepad.deadzone_inner", "NaN"),
            ("gamepad.crouch_mode", "sometimes"),
            ("gamepad.whatever", "1"),
        ] {
            bad.parse_line(k, v);
        }
        assert_eq!(bad, GamepadSettings::default());
        bad.parse_line("gamepad.deadzone_outer", "7");
        assert_eq!(bad.deadzone_outer, OUTER_RANGE.1, "clamped");
    }

    #[test]
    fn the_deadzone_rings_never_cross() {
        let mut g = GamepadSettings {
            deadzone_inner: 0.4,
            deadzone_outer: 0.6,
            ..Default::default()
        };
        g.sanitize();
        assert!(g.deadzone_outer >= g.deadzone_inner + DEADZONE_GAP - 1e-6);
    }
}
