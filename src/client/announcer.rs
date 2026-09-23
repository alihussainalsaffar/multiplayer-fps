//! The announcer: one voice line at a time over the action.
//!
//! Lines come from medals ("Double kill!"), the warmup countdown, the start
//! of play ("Fight!") and the result ("You win"). They never overlap: each
//! waits for the one before to finish, and a line that has waited too long
//! is dropped, because "First blood" ten seconds late is only confusing.
//! A line with no recording (see `assets/sounds/announcer/`) is skipped.

use std::collections::{HashMap, VecDeque};

use macroquad::audio::{play_sound, PlaySoundParams, Sound};
use macroquad::file::load_file;

use super::audio::decode;
use super::settings::Settings;
use super::state::ClientState;
use super::stats::Medal;
use crate::game::{GameMode, MatchPhase, Team};

/// Every line the game can say, by file name.
pub const LINES: [&str; 20] = [
    "prepare", "fight", "one", "two", "three", "match_over", "you_win", "you_lose", "final_round",
    "tied", "round", "first_blood", "double_kill", "triple_kill", "multi_kill", "killing_spree",
    "rampage", "godlike", "unstoppable", "humiliation",
];

/// A queued line older than this is dropped unsaid.
const STALE_AFTER: f32 = 2.5;
/// Lines waiting at most; older ones make room.
const MAX_QUEUED: usize = 2;
/// Silence between two lines.
const GAP: f32 = 0.15;
/// The announcer sits a little above the effects.
const GAIN: f32 = 1.1;

struct Line {
    sound: Sound,
    seconds: f32,
}

#[derive(Default)]
pub struct Announcer {
    lines: HashMap<&'static str, Line>,
    queue: VecDeque<(&'static str, f32)>,
    /// When the current line finishes.
    busy_until: f32,
    clock: f32,
    /// Countdown second last spoken, so each is said once.
    last_count: Option<u32>,
    last_phase: Option<MatchPhase>,
}

impl Announcer {
    pub async fn load() -> Announcer {
        let mut lines = HashMap::new();
        for name in LINES {
            let path = format!("assets/sounds/announcer/{name}.wav");
            let Ok(bytes) = load_file(&path).await else {
                continue;
            };
            let (Some(seconds), Some(sound)) = (wav_seconds(&bytes), decode(&bytes)) else {
                continue;
            };
            lines.insert(name, Line { sound, seconds });
        }
        Announcer {
            lines,
            ..Announcer::default()
        }
    }

    /// Queue a line by name; unknown or unrecorded names are ignored.
    pub fn say(&mut self, name: &'static str) {
        if !self.lines.contains_key(name) {
            return;
        }
        if self.queue.len() >= MAX_QUEUED {
            self.queue.pop_front();
        }
        self.queue.push_back((name, self.clock));
    }

    /// Announce the grandest of the medals just earned (the HUD shows them all).
    pub fn medals(&mut self, medals: &[Medal]) {
        let spoken = medals
            .iter()
            .filter(|m| self.lines.contains_key(m.voice()))
            .max_by_key(|m| m.rank());
        if let Some(medal) = spoken {
            self.say(medal.voice());
        }
    }

    /// Match flow: the countdown, "Fight!", and the result.
    pub fn follow_match(&mut self, state: &ClientState) {
        if state.phase == MatchPhase::Warmup && state.time_left > 0.0 {
            let second = state.time_left.ceil() as u32;
            if (1..=3).contains(&second) && self.last_count != Some(second) {
                self.last_count = Some(second);
                self.say(["one", "two", "three"][second as usize - 1]);
            }
        } else {
            self.last_count = None;
        }

        if self.last_phase != Some(state.phase) {
            let joined_mid_match = self.last_phase.is_none();
            match state.phase {
                MatchPhase::Warmup if joined_mid_match => self.say("prepare"),
                MatchPhase::Live if !joined_mid_match => self.say("fight"),
                MatchPhase::Ended if !joined_mid_match => self.say(match outcome(state) {
                    Outcome::Win => "you_win",
                    Outcome::Lose => "you_lose",
                    Outcome::Tie => "tied",
                }),
                _ => {}
            }
            self.last_phase = Some(state.phase);
        }
    }

    /// Start the next line once the current one has finished.
    pub fn update(&mut self, dt: f32, settings: &Settings) {
        self.clock += dt;
        if self.clock < self.busy_until {
            return;
        }
        while let Some((name, queued_at)) = self.queue.pop_front() {
            if self.clock - queued_at > STALE_AFTER {
                continue;
            }
            let Some(line) = self.lines.get(name) else {
                continue;
            };
            let volume = (settings.sfx() * GAIN).min(1.0);
            if volume > 0.005 {
                play_sound(&line.sound, PlaySoundParams { looped: false, volume });
            }
            self.busy_until = self.clock + line.seconds + GAP;
            break;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Win,
    Lose,
    Tie,
}

/// How the match that just ended went for this player: the team score in
/// team play, otherwise the frag table (sharing the top is a tie).
pub fn outcome(state: &ClientState) -> Outcome {
    let Some(me) = state.my_snap.as_ref() else {
        return Outcome::Lose;
    };
    if state.mode == GameMode::TeamDeathmatch {
        let (red, blue) = state.team_score;
        let (mine, theirs) = match me.team {
            Team::Red => (red, blue),
            Team::Blue => (blue, red),
            Team::None => return Outcome::Lose,
        };
        return match mine.cmp(&theirs) {
            std::cmp::Ordering::Greater => Outcome::Win,
            std::cmp::Ordering::Less => Outcome::Lose,
            std::cmp::Ordering::Equal => Outcome::Tie,
        };
    }
    let best_other = state
        .scoreboard
        .iter()
        .filter(|p| p.id != me.id)
        .map(|p| p.frags)
        .max();
    match best_other {
        Some(other) if other > me.frags => Outcome::Lose,
        Some(other) if other == me.frags => Outcome::Tie,
        _ => Outcome::Win,
    }
}

/// Length of a PCM WAV in seconds, from its header.
fn wav_seconds(bytes: &[u8]) -> Option<f32> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let u32_at = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let mut byte_rate = None;
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32_at(at + 4)? as usize;
        let body = at + 8;
        if id == b"fmt " {
            byte_rate = u32_at(body + 8);
        } else if id == b"data" {
            let rate = byte_rate.filter(|r| *r > 0)? as f32;
            return Some(size.min(bytes.len().saturating_sub(body)) as f32 / rate);
        }
        at = body + size + (size & 1);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Map, Weapon};
    use crate::protocol::{PlayerSnap, FLAG_ALIVE};

    fn wav(seconds: f32) -> Vec<u8> {
        let rate = 44_100u32;
        let data = (rate as f32 * seconds) as u32 * 2;
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data.to_le_bytes());
        out.resize(out.len() + data as usize, 0);
        out
    }

    #[test]
    fn wav_length_comes_from_the_header() {
        let seconds = wav_seconds(&wav(1.5)).unwrap();
        assert!((seconds - 1.5).abs() < 0.001, "{seconds}");
        assert_eq!(wav_seconds(b"not a wav at all"), None);
    }

    #[test]
    fn every_shipped_line_is_a_short_readable_wav() {
        for name in LINES {
            let path = format!("assets/sounds/announcer/{name}.wav");
            let bytes = std::fs::read(&path).unwrap_or_else(|_| panic!("{path} missing"));
            let seconds = wav_seconds(&bytes).unwrap();
            assert!((0.2..3.0).contains(&seconds), "{name}: {seconds} s");
        }
    }

    fn player(id: u32, frags: i32, team: Team) -> PlayerSnap {
        PlayerSnap {
            id,
            name: format!("p{id}"),
            x: 0.0,
            y: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            health: 100,
            armor: 0,
            frags,
            deaths: 0,
            weapon: Weapon::Smg,
            mag: 30,
            reserve: 60,
            owned: 0,
            skin: 1,
            team,
            flags: FLAG_ALIVE,
            ping: 0,
            stance: crate::game::Stance::Stand,
            lift: 0.0,
            grenades: 2,
        }
    }

    #[test]
    fn the_outcome_follows_frags_or_team_score() {
        let mut state = ClientState::new(1, GameMode::Deathmatch, Map::generated(1));
        state.scoreboard = vec![player(1, 10, Team::None), player(2, 7, Team::None)];
        state.my_snap = Some(state.scoreboard[0].clone());
        assert_eq!(outcome(&state), Outcome::Win);
        state.scoreboard[1].frags = 10;
        assert_eq!(outcome(&state), Outcome::Tie);
        state.scoreboard[1].frags = 11;
        assert_eq!(outcome(&state), Outcome::Lose);

        state.mode = GameMode::TeamDeathmatch;
        state.my_snap = Some(player(1, 0, Team::Blue));
        state.team_score = (20, 25);
        assert_eq!(outcome(&state), Outcome::Win);
        state.team_score = (25, 25);
        assert_eq!(outcome(&state), Outcome::Tie);
    }
}
