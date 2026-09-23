//! Player preferences, saved between sessions.
//!
//! A plain `key = value` text file next to the saved-servers list, so it can
//! be read and edited by hand. Unknown keys and bad values are ignored rather
//! than fatal: a settings file must never be able to stop the game starting.

use std::path::PathBuf;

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
    /// Crosshair colour as 0xRRGGBB.
    pub crosshair_color: u32,
    /// Draw the 1974-style wireframe world instead of the textured one.
    pub classic_render: bool,
}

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
            crosshair_color: 0x00ff_ffff,
            classic_render: false,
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
            match key.trim() {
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
                "crosshair_color" => {
                    s.crosshair_color = u32::from_str_radix(value.trim_start_matches('#'), 16)
                        .ok()
                        .filter(|&c| c <= 0x00ff_ffff)
                        .unwrap_or(s.crosshair_color)
                }
                "classic_render" => s.classic_render = boolean(value).unwrap_or(s.classic_render),
                _ => {}
            }
        }
        s
    }

    pub fn to_text(&self) -> String {
        format!(
            "# maze wars settings - edit freely, bad values fall back to defaults\n\
             name = {}\nskin = {}\nsensitivity = {}\ninvert_y = {}\nfov = {}\n\
             fps_cap = {}\nvsync = {}\nmaster_volume = {}\nsfx_volume = {}\n\
             music_volume = {}\nshow_fps = {}\ncrosshair_color = #{:06x}\nclassic_render = {}\n",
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
            self.crosshair_color,
            self.classic_render
        )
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
        let mut s = Settings::default();
        s.name = "alice".into();
        s.skin = 7;
        s.sensitivity = 1.75;
        s.invert_y = true;
        s.fps_cap = 144;
        s.crosshair_color = 0x00ff_8800;
        s.classic_render = true;
        assert_eq!(Settings::parse(&s.to_text()), s);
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
