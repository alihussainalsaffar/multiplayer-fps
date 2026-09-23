//! Player preferences, saved between sessions.
//!
//! A plain `key = value` text file next to the saved-servers list, so it can
//! be read and edited by hand. Unknown keys and bad values are ignored rather
//! than fatal: a settings file must never be able to stop the game starting.
//!
//! Controls live in the same file: `bind.<action> = Key, Key` for keyboard
//! and mouse, `pad.<action> = Button` for the gamepad, `gamepad.*` for the
//! stick and vibration preferences, `crouch_mode` for the keyboard and
//! `quick_chat.1..4` for the preset messages.

use std::path::PathBuf;

use super::input::{Bindings, CrouchMode, GamepadSettings};
use super::practice::MatchSetup;

/// How many humanoid skins exist on top of the classic eyeball (skin 0).
pub const CHARACTER_SKINS: u8 = 18;

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub name: String,
    /// 0 is the classic Maze Wars eyeball; 1..=CHARACTER_SKINS pick a character.
    pub skin: u8,
    /// Mouse look multiplier; 1.0 is the default feel.
    pub sensitivity: f32,
    pub invert_y: bool,
    /// Vertical field of view in degrees.
    pub fov: f32,
    /// Frame cap. 0 means uncapped. The cap keeps the frame rate steady and
    /// the machine cool; the subject only needs it to stay above 50.
    pub fps_cap: u32,
    /// Sync to the monitor instead of the software cap.
    pub vsync: bool,
    pub master_volume: f32,
    pub sfx_volume: f32,
    pub music_volume: f32,
    pub show_fps: bool,
    /// The ping, loss and frame-time graph (F3 cycles FPS, graph, off).
    pub show_net_graph: bool,
    /// Crosshair colour as 0xRRGGBB.
    pub crosshair_color: u32,
    /// Draw the 1974-style wireframe world instead of the textured one.
    pub classic_render: bool,
    /// Keyboard, mouse and gamepad bindings.
    pub bindings: Bindings,
    /// Sticks, aim assist, vibration and the pad's crouch mode.
    pub gamepad: GamepadSettings,
    /// Hold or toggle for the crouch and prone keys.
    pub crouch_mode: CrouchMode,
    /// The four quick-chat presets (D-pad by default).
    pub quick_chat: [String; 4],
    /// Fill the screen rather than a window (F11 toggles).
    pub fullscreen: bool,
    /// Aim down sights on a press (toggle) rather than while held.
    pub aim_toggle: bool,
    /// Look speed while aimed, relative to the zoom-matched speed (1.0 feels
    /// the same on screen at any zoom).
    pub ads_sensitivity: f32,
    /// The last match set up from the menu, offered again next time.
    pub last_match: MatchSetup,
}

/// The quick-chat presets out of the box.
pub const DEFAULT_QUICK_CHAT: [&str; 4] = ["Nice shot!", "Good game", "Help!", "On my way"];

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            name: String::new(),
            skin: 1,
            sensitivity: 1.0,
            invert_y: false,
            fov: 60.0,
            fps_cap: 120,
            vsync: false,
            master_volume: 0.8,
            sfx_volume: 1.0,
            music_volume: 0.45,
            show_fps: true,
            show_net_graph: false,
            crosshair_color: 0x00ff_ffff,
            classic_render: false,
            bindings: Bindings::default(),
            gamepad: GamepadSettings::default(),
            crouch_mode: CrouchMode::Hold,
            quick_chat: DEFAULT_QUICK_CHAT.map(String::from),
            fullscreen: false,
            aim_toggle: false,
            ads_sensitivity: 1.0,
            last_match: MatchSetup::default(),
        }
    }
}

/// The frame caps offered in the menu, in order.
pub const FPS_CAPS: [u32; 6] = [60, 120, 144, 165, 240, 0];

impl Settings {
    pub fn path() -> PathBuf {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        home.join(".maze-wars").join("settings.txt")
    }

    /// Never fails: a missing or damaged file gives the defaults.
    pub fn load() -> Settings {
        std::fs::read_to_string(Settings::path())
            .map(|text| Settings::parse(&text))
            .unwrap_or_default()
    }

    /// Best effort: failing to save preferences is not worth interrupting a game.
    pub fn save(&self) {
        let path = Settings::path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, self.to_text());
    }

    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            let float = |v: &str, low: f32, high: f32| v.parse::<f32>().ok().filter(|f| f.is_finite()).map(|f| f.clamp(low, high));
            let boolean = |v: &str| match v {
                "true" | "1" | "yes" => Some(true),
                "false" | "0" | "no" => Some(false),
                _ => None,
            };
            let key = key.trim();
            if s.bindings.parse_line(key, value) || s.gamepad.parse_line(key, value) || s.last_match.parse_line(key, value) {
                continue;
            }
            match key {
                "name" => s.name = value.chars().filter(|c| !c.is_control()).take(16).collect(),
                "skin" => s.skin = value.parse().ok().filter(|&k| k <= CHARACTER_SKINS).unwrap_or(s.skin),
                "sensitivity" => s.sensitivity = float(value, 0.1, 5.0).unwrap_or(s.sensitivity),
                "invert_y" => s.invert_y = boolean(value).unwrap_or(s.invert_y),
                "fov" => s.fov = float(value, 50.0, 110.0).unwrap_or(s.fov),
                "fps_cap" => s.fps_cap = value.parse().ok().filter(|c| FPS_CAPS.contains(c)).unwrap_or(s.fps_cap),
                "vsync" => s.vsync = boolean(value).unwrap_or(s.vsync),
                "master_volume" => s.master_volume = float(value, 0.0, 1.0).unwrap_or(s.master_volume),
                "sfx_volume" => s.sfx_volume = float(value, 0.0, 1.0).unwrap_or(s.sfx_volume),
                "music_volume" => s.music_volume = float(value, 0.0, 1.0).unwrap_or(s.music_volume),
                "show_fps" => s.show_fps = boolean(value).unwrap_or(s.show_fps),
                "show_net_graph" => s.show_net_graph = boolean(value).unwrap_or(s.show_net_graph),
                "crosshair_color" => {
                    s.crosshair_color = u32::from_str_radix(value.trim_start_matches('#'), 16)
                        .ok()
                        .filter(|&c| c <= 0x00ff_ffff)
                        .unwrap_or(s.crosshair_color)
                }
                "classic_render" => s.classic_render = boolean(value).unwrap_or(s.classic_render),
                "fullscreen" => s.fullscreen = boolean(value).unwrap_or(s.fullscreen),
                "aim_toggle" => s.aim_toggle = boolean(value).unwrap_or(s.aim_toggle),
                "ads_sensitivity" => s.ads_sensitivity = float(value, 0.2, 2.0).unwrap_or(s.ads_sensitivity),
                "crouch_mode" => s.crouch_mode = CrouchMode::from_code(value).unwrap_or(s.crouch_mode),
                "quick_chat.1" | "quick_chat.2" | "quick_chat.3" | "quick_chat.4" => {
                    let i = (key.as_bytes()[key.len() - 1] - b'1') as usize;
                    let text: String = value.chars().filter(|c| !c.is_control()).take(60).collect();
                    if !text.trim().is_empty() {
                        s.quick_chat[i] = text;
                    }
                }
                _ => {}
            }
        }
        s.gamepad.sanitize();
        s
    }

    pub fn to_text(&self) -> String {
        let mut text = format!(
            "# maze wars settings - edit freely, bad values fall back to defaults\n\
             name = {}\nskin = {}\nsensitivity = {}\ninvert_y = {}\nfov = {}\n\
             fps_cap = {}\nvsync = {}\nmaster_volume = {}\nsfx_volume = {}\n\
             music_volume = {}\nshow_fps = {}\nshow_net_graph = {}\ncrosshair_color = #{:06x}\nclassic_render = {}\nfullscreen = {}\n",
            self.name,
            self.skin,
            self.sensitivity,
            self.invert_y,
            self.fov,
            self.fps_cap,
            self.vsync,
            self.master_volume,
            self.sfx_volume,
            self.music_volume,
            self.show_fps,
            self.show_net_graph,
            self.crosshair_color,
            self.classic_render,
            self.fullscreen
        );
        text.push_str(&format!("
# controls
crouch_mode = {}
aim_toggle = {}
ads_sensitivity = {}
", self.crouch_mode.code(), self.aim_toggle, self.ads_sensitivity));
        for (i, line) in self.quick_chat.iter().enumerate() {
            text.push_str(&format!("quick_chat.{} = {}
", i + 1, line));
        }
        self.gamepad.write_text(&mut text);
        self.bindings.write_text(&mut text);
        self.last_match.write_text(&mut text);
        text
    }

    /// Effective volume for sound effects, master included.
    pub fn sfx(&self) -> f32 {
        self.master_volume * self.sfx_volume
    }

    pub fn music(&self) -> f32 {
        self.master_volume * self.music_volume
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_through_text() {
        let s = Settings {
            name: "alice".into(),
            skin: 7,
            sensitivity: 1.75,
            invert_y: true,
            fps_cap: 144,
            crosshair_color: 0x00ff_8800,
            classic_render: true,
            ..Default::default()
        };
        assert_eq!(Settings::parse(&s.to_text()), s);
    }

    #[test]
    fn controls_round_trip_through_the_same_file() {
        use crate::client::input::{Action, AimAssist, Bound, KeyInput, PadInput, Slot};
        use macroquad::prelude::KeyCode;

        let mut s = Settings {
            crouch_mode: CrouchMode::Toggle,
            ..Default::default()
        };
        s.quick_chat[2] = "Rockets on me".into();
        s.gamepad.aim_assist = AimAssist::High;
        s.gamepad.southpaw = true;
        s.bindings.rebind(Action::Jump, Slot::Primary, Some(Bound::Key(KeyInput::Key(KeyCode::F))));
        s.bindings.rebind(Action::Jump, Slot::Pad, Some(Bound::Pad(PadInput::LeftBumper)));
        let text = s.to_text();
        assert!(text.contains("bind.jump = F, none"), "{text}");
        assert!(text.contains("pad.jump = LB"), "{text}");
        assert_eq!(Settings::parse(&text), s);
    }

    #[test]
    fn a_file_from_before_controls_existed_gets_default_controls() {
        let s = Settings::parse("name = bob
sensitivity = 2
");
        assert_eq!(s.bindings, Bindings::default());
        assert_eq!(s.gamepad, GamepadSettings::default());
        assert_eq!(s.quick_chat, DEFAULT_QUICK_CHAT.map(String::from));
        let junk = Settings::parse("bind.jump = ???, ???
pad.fire = 42
gamepad.curve = x
quick_chat.9 = hi
crouch_mode = lean
");
        assert_eq!(junk, Settings::default());
    }

    #[test]
    fn bad_values_fall_back_and_unknown_keys_are_ignored() {
        let s = Settings::parse(
            "fov = banana\nsensitivity = 99\nfps_cap = 77\nskin = 200\nwho = cares\n= nothing\nvsync = maybe\n",
        );
        let d = Settings::default();
        assert_eq!(s.fov, d.fov);
        assert_eq!(s.sensitivity, 5.0, "clamped, not rejected");
        assert_eq!(s.fps_cap, d.fps_cap);
        assert_eq!(s.skin, d.skin);
        assert_eq!(s.vsync, d.vsync);
    }

    #[test]
    fn the_default_cap_keeps_the_frame_rate_well_above_the_required_50() {
        let d = Settings::default();
        assert!(d.fps_cap >= 60 && !d.vsync);
    }
}
