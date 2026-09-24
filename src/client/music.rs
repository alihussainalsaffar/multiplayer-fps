//! Background music: one track per place, crossfaded.
//!
//! The title theme plays on the menus, the battle track in a match, and a
//! calmer one while the pause menu is open over a match. All three loop
//! seamlessly; switching fades one out as the next fades in, and a track
//! that fades out keeps its place, so the battle music picks up where it
//! was when the game is resumed.
//!
//! The jukebox is shared by every screen (menus, launcher, match), so it
//! lives in one place for the whole program rather than in any one screen.

use std::cell::RefCell;

use macroquad::audio::{play_sound, set_sound_volume, PlaySoundParams, Sound};
use macroquad::file::load_file;

use super::audio::decode;

/// Where the player is, musically.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Track {
    /// The main menu and every screen before a match.
    Title,
    /// In a match.
    Battle,
    /// The pause menu over a match.
    Pause,
}

const TRACKS: [(Track, &str); 3] = [
    (Track::Title, "assets/music/title.ogg"),
    (Track::Battle, "assets/music/battle.ogg"),
    (Track::Pause, "assets/music/pause.ogg"),
];

/// Seconds for a full crossfade.
const FADE: f32 = 0.8;

struct Voice {
    track: Track,
    sound: Option<Sound>,
    /// 0..1: how much of this track is in the mix now.
    mix: f32,
    started: bool,
    /// Volume last sent to the mixer, to avoid resending it every frame.
    sent: f32,
}

struct Jukebox {
    voices: Vec<Voice>,
    wanted: Option<Track>,
    /// Multiplies the wanted track, for quieter moments (the end screen).
    level: f32,
    /// The player's music volume, master included.
    volume: f32,
}

thread_local! {
    #[allow(clippy::missing_const_for_thread_local)]
    static JUKEBOX: RefCell<Option<Jukebox>> = const { RefCell::new(None) };
}

/// Load the tracks, once for the whole program. Missing or unreadable
/// files just mean silence for that place.
pub async fn load() {
    if JUKEBOX.with(|j| j.borrow().is_some()) {
        return;
    }
    let mut voices = Vec::new();
    for (track, path) in TRACKS {
        let sound = match load_file(path).await {
            Ok(bytes) => decode(&bytes),
            Err(_) => None,
        };
        voices.push(Voice {
            track,
            sound,
            mix: 0.0,
            started: false,
            sent: -1.0,
        });
    }
    JUKEBOX.with(|j| {
        *j.borrow_mut() = Some(Jukebox {
            voices,
            wanted: None,
            level: 1.0,
            volume: 0.35,
        })
    });
}

/// Which track should be playing (None: silence), and how loud relative to
/// normal. Call as often as you like; it only changes the target.
pub fn play(track: Option<Track>, level: f32) {
    JUKEBOX.with(|j| {
        if let Some(j) = j.borrow_mut().as_mut() {
            j.wanted = track;
            j.level = level.clamp(0.0, 1.0);
        }
    });
}

/// The player's music volume (master included), from the settings.
pub fn set_volume(volume: f32) {
    JUKEBOX.with(|j| {
        if let Some(j) = j.borrow_mut().as_mut() {
            j.volume = volume.clamp(0.0, 1.0);
        }
    });
}

/// Advance the crossfade. Call once per frame from whichever screen is up.
pub fn update(dt: f32) {
    JUKEBOX.with(|j| {
        let mut guard = j.borrow_mut();
        let Some(j) = guard.as_mut() else {
            return;
        };
        let step = (dt / FADE).clamp(0.0, 1.0);
        let (wanted, level, volume) = (j.wanted, j.level, j.volume);
        for voice in &mut j.voices {
            let target = if Some(voice.track) == wanted { level } else { 0.0 };
            voice.mix = if voice.mix < target {
                (voice.mix + step).min(target)
            } else {
                (voice.mix - step).max(target)
            };
            let Some(sound) = &voice.sound else {
                continue;
            };
            let out = voice.mix * volume;
            // A track starts the first time it is needed and then loops for
            // good, at zero volume while it is not wanted: that is what lets
            // it resume where it was.
            if !voice.started {
                if out <= 0.001 {
                    continue;
                }
                play_sound(sound, PlaySoundParams { looped: true, volume: out });
                voice.started = true;
                voice.sent = out;
            } else if (out - voice.sent).abs() > 0.003 {
                set_sound_volume(sound, out);
                voice.sent = out;
            }
        }
    });
}

/// The track mostly playing now, for tests and the audio report.
pub fn current() -> Option<Track> {
    JUKEBOX.with(|j| {
        j.borrow().as_ref().and_then(|j| {
            j.voices
                .iter()
                .filter(|v| v.mix > 0.5)
                .map(|v| v.track)
                .next()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_track_file_is_a_readable_loop() {
        for (_, path) in TRACKS {
            let bytes = std::fs::read(path).unwrap_or_else(|_| panic!("{path} missing"));
            assert!(super::super::audio::looks_decodable(&bytes), "{path} rejected");
        }
    }

    #[test]
    fn the_menus_the_match_and_the_pause_each_have_their_own_track() {
        let mut paths: Vec<&str> = TRACKS.iter().map(|(_, p)| *p).collect();
        paths.dedup();
        assert_eq!(paths.len(), 3);
    }
}
