//! Sound effects. (Music is the jukebox's, in `music`.)
//!
//! macroquad mixes by plain summation with no limiter and no panning, so the
//! job here is mostly restraint: distance sets the volume, occlusion by walls
//! muffles it, and a voice limiter keeps a room full of SMGs from stacking the
//! same sample into distortion.
//!
//! Every file is optional. A missing or undecodable sound falls back to one
//! of the generated sounds in `Assets`, and a missing song means silence.
//! quad-snd panics on data it cannot parse, so bytes are checked before they
//! reach it, and the decode itself is fenced with `catch_unwind` as well.

use std::cell::RefCell;
use std::future::Future;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use macroquad::audio::{load_sound_from_bytes, play_sound, PlaySoundParams, Sound};
use macroquad::file::load_file;
use macroquad::math::Vec2;

use crate::assets::Assets;
use crate::client::settings::Settings;
use crate::client::state::{ClientState, FxEvent};
use crate::game::rng::Rng;
use crate::game::trace::clear_line;
use crate::game::{MatchPhase, PickupKind, Weapon};

// ------------------------------------------------------------ sound bank

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sfx {
    Pistol,
    Smg,
    Shotgun,
    Railgun,
    RocketFire,
    Explosion,
    Reload,
    Switch,
    Empty,
    Hitmarker,
    Headshot,
    Hurt,
    Death,
    Frag,
    PickupHealth,
    PickupArmor,
    PickupAmmo,
    PickupWeapon,
    Step1,
    Step2,
    Step3,
    Respawn,
    UiClick,
    UiHover,
    MatchStart,
    MatchEnd,
    Countdown,
    Chat,
    AimIn,
    AimOut,
    ScopeIn,
    BreathHold,
    BreathRelease,
    BreathGasp,
    MeleeSwing,
    MeleeHit,
    Mount,
    Unmount,
}

pub const ALL_SFX: [Sfx; 38] = [
    Sfx::Pistol,
    Sfx::Smg,
    Sfx::Shotgun,
    Sfx::Railgun,
    Sfx::RocketFire,
    Sfx::Explosion,
    Sfx::Reload,
    Sfx::Switch,
    Sfx::Empty,
    Sfx::Hitmarker,
    Sfx::Headshot,
    Sfx::Hurt,
    Sfx::Death,
    Sfx::Frag,
    Sfx::PickupHealth,
    Sfx::PickupArmor,
    Sfx::PickupAmmo,
    Sfx::PickupWeapon,
    Sfx::Step1,
    Sfx::Step2,
    Sfx::Step3,
    Sfx::Respawn,
    Sfx::UiClick,
    Sfx::UiHover,
    Sfx::MatchStart,
    Sfx::MatchEnd,
    Sfx::Countdown,
    Sfx::Chat,
    Sfx::AimIn,
    Sfx::AimOut,
    Sfx::ScopeIn,
    Sfx::BreathHold,
    Sfx::BreathRelease,
    Sfx::BreathGasp,
    Sfx::MeleeSwing,
    Sfx::MeleeHit,
    Sfx::Mount,
    Sfx::Unmount,
];

/// Which generated sound in `Assets` stands in for a missing file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Generated {
    Shoot,
    Hit,
    Death,
    Step,
}

impl Sfx {
    pub fn index(self) -> usize {
        ALL_SFX.iter().position(|&s| s == self).unwrap_or(0)
    }

    /// File name under `assets/sounds/`, without the extension.
    pub fn file(self) -> &'static str {
        match self {
            Sfx::Pistol => "pistol",
            Sfx::Smg => "smg",
            Sfx::Shotgun => "shotgun",
            Sfx::Railgun => "railgun",
            Sfx::RocketFire => "rocket_fire",
            Sfx::Explosion => "explosion",
            Sfx::Reload => "reload",
            Sfx::Switch => "switch",
            Sfx::Empty => "empty",
            Sfx::Hitmarker => "hitmarker",
            Sfx::Headshot => "headshot",
            Sfx::Hurt => "hurt",
            Sfx::Death => "death",
            Sfx::Frag => "frag",
            Sfx::PickupHealth => "pickup_health",
            Sfx::PickupArmor => "pickup_armor",
            Sfx::PickupAmmo => "pickup_ammo",
            Sfx::PickupWeapon => "pickup_weapon",
            Sfx::Step1 => "step1",
            Sfx::Step2 => "step2",
            Sfx::Step3 => "step3",
            Sfx::Respawn => "respawn",
            Sfx::UiClick => "ui_click",
            Sfx::UiHover => "ui_hover",
            Sfx::MatchStart => "match_start",
            Sfx::MatchEnd => "match_end",
            Sfx::Countdown => "countdown",
            Sfx::Chat => "chat",
            Sfx::AimIn => "ads/aim_in",
            Sfx::AimOut => "ads/aim_out",
            Sfx::ScopeIn => "ads/scope_in",
            Sfx::BreathHold => "ads/breath_hold",
            Sfx::BreathRelease => "ads/breath_release",
            Sfx::BreathGasp => "ads/breath_gasp",
            Sfx::MeleeSwing => "melee_swing",
            Sfx::MeleeHit => "melee_hit",
            Sfx::Mount => "mount",
            Sfx::Unmount => "unmount",
        }
    }

    /// The generated stand-in for a missing file, if a stand-in would make
    /// sense: a missing breath is better silent than a beep.
    fn fallback(self) -> Option<Generated> {
        Some(match self {
            Sfx::Pistol | Sfx::Smg | Sfx::Shotgun | Sfx::Railgun | Sfx::RocketFire | Sfx::Explosion => {
                Generated::Shoot
            }
            Sfx::Death | Sfx::Frag | Sfx::MatchEnd => Generated::Death,
            Sfx::Step1 | Sfx::Step2 | Sfx::Step3 | Sfx::Empty | Sfx::Switch | Sfx::Reload => Generated::Step,
            Sfx::AimIn
            | Sfx::AimOut
            | Sfx::ScopeIn
            | Sfx::BreathHold
            | Sfx::BreathRelease
            | Sfx::BreathGasp
            | Sfx::MeleeSwing
            | Sfx::Mount
            | Sfx::Unmount => return None,
            _ => Generated::Hit,
        })
    }

    /// Mix level relative to the loudest effects, so a fast-firing weapon or
    /// a constant footstep does not dominate the scene.
    fn gain(self) -> f32 {
        match self {
            Sfx::Smg => 0.55,
            Sfx::Pistol => 0.75,
            Sfx::Shotgun | Sfx::Railgun | Sfx::RocketFire | Sfx::Explosion => 0.9,
            Sfx::Step1 | Sfx::Step2 | Sfx::Step3 => 0.5,
            Sfx::Hitmarker => 0.6,
            Sfx::Headshot | Sfx::Frag => 0.8,
            Sfx::UiHover => 0.35,
            Sfx::UiClick | Sfx::Chat | Sfx::Empty => 0.5,
            // Heard every time the sights come up: quiet, like the real thing.
            Sfx::AimIn | Sfx::AimOut => 0.35,
            Sfx::ScopeIn => 0.4,
            Sfx::BreathHold | Sfx::BreathRelease | Sfx::BreathGasp => 0.55,
            Sfx::MeleeSwing => 0.6,
            Sfx::MeleeHit => 0.9,
            Sfx::Mount | Sfx::Unmount => 0.5,
            _ => 0.7,
        }
    }

    pub fn for_weapon(weapon: Weapon) -> Sfx {
        match weapon {
            Weapon::Pistol => Sfx::Pistol,
            Weapon::Smg => Sfx::Smg,
            Weapon::Shotgun => Sfx::Shotgun,
            Weapon::Railgun => Sfx::Railgun,
            Weapon::Rocket => Sfx::RocketFire,
        }
    }

    pub fn for_pickup(kind: PickupKind) -> Sfx {
        match kind {
            PickupKind::Health | PickupKind::MegaHealth => Sfx::PickupHealth,
            PickupKind::Armor => Sfx::PickupArmor,
            PickupKind::Ammo => Sfx::PickupAmmo,
            PickupKind::Weapon(_) => Sfx::PickupWeapon,
        }
    }
}

/// Where a sound came from, for the loading report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundSource {
    File,
    Fallback,
    Missing,
}

#[derive(Clone)]
struct Bank {
    sounds: Vec<Option<Sound>>,
    sources: Vec<SoundSource>,
}

// Decoding (the music especially) takes a moment; a session that starts
// again after a disconnect reuses the bank instead of decoding it twice.
// macroquad runs on one thread, so a thread-local is the whole cache.
thread_local! {
    // The initialiser is already `const`; clippy 1.94 still flags it from
    // inside the macro expansion.
    #[allow(clippy::missing_const_for_thread_local)]
    static BANK: RefCell<Option<Bank>> = const { RefCell::new(None) };
}

// ------------------------------------------------------------ safe decode

/// A quick structural check of a WAV or Ogg Vorbis file: enough to turn away
/// the missing, truncated or foreign files that would make quad-snd panic.
pub fn looks_decodable(bytes: &[u8]) -> bool {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        return wav_ok(bytes);
    }
    if bytes.len() >= 64 && &bytes[0..4] == b"OggS" {
        // The first page carries the Vorbis identification header:
        // 0x01 "vorbis", version (u32), channels (u8), rate (u32).
        let head = &bytes[..bytes.len().min(256)];
        if let Some(at) = head.windows(7).position(|w| w == b"\x01vorbis") {
            let channels = head.get(at + 11).copied().unwrap_or(0);
            let rate = head
                .get(at + 12..at + 16)
                .map(|r| u32::from_le_bytes([r[0], r[1], r[2], r[3]]))
                .unwrap_or(0);
            return (channels == 1 || channels == 2) && rate > 0;
        }
    }
    false
}

fn wav_ok(bytes: &[u8]) -> bool {
    let u16_at = |i: usize| bytes.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |i: usize| bytes.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let mut at = 12;
    let mut format_ok = false;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let Some(size) = u32_at(at + 4).map(|s| s as usize) else { return false };
        let body = at + 8;
        if id == b"fmt " {
            let (Some(tag), Some(channels), Some(rate), Some(bits)) =
                (u16_at(body), u16_at(body + 2), u32_at(body + 4), u16_at(body + 14))
            else {
                return false;
            };
            format_ok = matches!(tag, 1 | 3 | 0xFFFE)
                && (channels == 1 || channels == 2)
                && rate > 0
                && matches!(bits, 8 | 16 | 24 | 32);
        } else if id == b"data" {
            // The whole sample block must be present: a short read panics.
            return format_ok && size > 0 && body + size <= bytes.len();
        }
        at = body + size + (size & 1);
    }
    false
}

/// Decode without ever panicking. On desktop macroquad's loader finishes in
/// its first poll (only wasm waits a frame), so it is polled once, inside
/// `catch_unwind`, rather than awaited.
pub(crate) fn decode(bytes: &[u8]) -> Option<Sound> {
    if !looks_decodable(bytes) {
        return None;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let mut future = pin!(load_sound_from_bytes(bytes));
        let mut cx = Context::from_waker(Waker::noop());
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(result) => result.ok(),
            Poll::Pending => None,
        }
    }))
    .ok()
    .flatten()
}

async fn load_sound_file(path: &str) -> Option<Sound> {
    let bytes = load_file(path).await.ok()?;
    decode(&bytes)
}

// --------------------------------------------------------- mixing rules

/// Full volume up to this many tiles away.
pub const HEAR_FULL: f32 = 2.0;
/// Silent beyond this.
pub const HEAR_MAX: f32 = 25.0;
/// Anything this close stays audible, whatever else scales it down.
pub const NEAR: f32 = 8.0;
pub const NEAR_FLOOR: f32 = 0.3;
/// Volume through walls: muffled, not muted, so a fight around the corner
/// still gives itself away.
pub const OCCLUDED: f32 = 0.55;

/// Linear falloff with distance in tiles.
pub fn attenuation(distance: f32) -> f32 {
    if !distance.is_finite() {
        return 0.0;
    }
    let d = distance.max(0.0);
    let v = 1.0 - ((d - HEAR_FULL) / (HEAR_MAX - HEAR_FULL)).clamp(0.0, 1.0);
    if d <= NEAR {
        v.max(NEAR_FLOOR)
    } else {
        v
    }
}

/// Seconds within which repeats of one sample count against each other.
/// Copies closer than this land on top of each other and sum into clipping;
/// further apart they read as separate shots, so this stays below the
/// fastest weapon's fire interval.
pub const SAME_WINDOW: f32 = 0.05;
/// Starts of one sound allowed inside the window.
pub const SAME_MAX: usize = 3;
/// Starts of anything allowed in one frame.
pub const FRAME_MAX: usize = 10;

/// Caps how often any one sample starts and how many start per frame. A
/// priority start (the player's own gun, their own hits) skips the per-sound
/// cap, and a small reserve on the frame cap is kept for it.
#[derive(Debug, Clone)]
pub struct VoiceLimiter {
    starts: Vec<[f32; SAME_MAX]>,
    this_frame: usize,
}

impl VoiceLimiter {
    pub fn new(sounds: usize) -> VoiceLimiter {
        VoiceLimiter {
            starts: vec![[f32::NEG_INFINITY; SAME_MAX]; sounds],
            this_frame: 0,
        }
    }

    pub fn allow(&mut self, sound: usize, now: f32, priority: bool) -> bool {
        let frame_cap = if priority { FRAME_MAX + 2 } else { FRAME_MAX };
        if self.this_frame >= frame_cap {
            return false;
        }
        let Some(recent) = self.starts.get_mut(sound) else { return false };
        let busy = recent.iter().filter(|&&t| now - t < SAME_WINDOW).count();
        if busy >= SAME_MAX && !priority {
            return false;
        }
        // Overwrite the oldest start.
        if let Some(oldest) = recent
            .iter_mut()
            .min_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
        {
            *oldest = now;
        }
        self.this_frame += 1;
        true
    }

    pub fn next_frame(&mut self) {
        self.this_frame = 0;
    }
}

/// Duplicate remote footsteps (two snapshots describing one stride) arrive
/// a frame or two apart at nearly the same spot; this drops the second.
const STEP_DEDUP_TIME: f32 = 0.15;
const STEP_DEDUP_DIST: f32 = 0.35;

// ------------------------------------------------------------------ audio

pub struct Audio {
    bank: Bank,
    limiter: VoiceLimiter,
    rng: Rng,
    last_step: usize,
    recent_steps: Vec<(Vec2, f32)>,
    /// Seconds since load; the limiter's clock.
    clock: f32,
    /// Last whole second announced by the countdown beep.
    last_count: i32,
    /// The local player's aim and breath last frame, to hear the changes.
    was_aiming: bool,
    was_scoped: bool,
    was_holding_breath: bool,
    was_winded: bool,
    was_mounted: bool,
}

impl Audio {
    /// Load every sound, falling back to the generated ones in `Assets` for anything missing.
    pub async fn load() -> Audio {
        let cached = BANK.with(|b| b.borrow().clone());
        let bank = match cached {
            Some(bank) => bank,
            None => {
                let bank = load_bank().await;
                BANK.with(|b| *b.borrow_mut() = Some(bank.clone()));
                bank
            }
        };
        Audio {
            bank,
            limiter: VoiceLimiter::new(ALL_SFX.len()),
            rng: Rng::new(0x5EED_A0D1),
            last_step: 0,
            recent_steps: Vec::with_capacity(16),
            clock: 0.0,
            last_count: -1,
            was_aiming: false,
            was_scoped: false,
            was_holding_breath: false,
            was_winded: false,
            was_mounted: false,
        }
    }

    /// Where each effect came from: its own file, a generated stand-in, or nothing.
    pub fn report(&self) -> Vec<(Sfx, SoundSource)> {
        ALL_SFX.iter().map(|&s| (s, self.bank.sources[s.index()])).collect()
    }

    /// Is the match music on disk? (The jukebox in `music` plays it.)
    pub fn has_music(&self) -> bool {
        std::path::Path::new("assets/music/battle.ogg").exists()
    }

    /// Play an effect at a volume (0..1, before the settings are applied).
    /// Public for menus (clicks, hovers) and tools; returns whether it started.
    pub fn play(&mut self, sfx: Sfx, volume: f32, settings: &Settings, priority: bool) -> bool {
        let volume = volume * sfx.gain() * settings.sfx();
        if volume <= 0.005 {
            return false;
        }
        let Some(sound) = &self.bank.sounds[sfx.index()] else { return false };
        if !self.limiter.allow(sfx.index(), self.clock, priority) {
            return false;
        }
        play_sound(
            sound,
            PlaySoundParams {
                looped: false,
                volume: volume.min(1.0),
            },
        );
        true
    }

    /// Volume for a sound made at `pos` (maze x/y), heard by this player.
    fn heard(&self, state: &ClientState, pos: Vec2) -> f32 {
        let me = Vec2::new(state.me.x, state.me.y);
        let v = attenuation(me.distance(pos));
        if v > 0.0 && !clear_line(&state.map.maze, me, pos) {
            v * OCCLUDED
        } else {
            v
        }
    }

    pub fn handle(&mut self, event: &FxEvent, state: &ClientState, settings: &Settings) {
        let me = state.my_id;
        match event {
            FxEvent::Shot { shot, mine } => {
                let sfx = Sfx::for_weapon(shot.weapon);
                if *mine || shot.shooter == me {
                    self.play(sfx, 1.0, settings, true);
                } else {
                    let v = self.heard(state, Vec2::new(shot.origin.0, shot.origin.2)) * 0.9;
                    self.play(sfx, v, settings, false);
                }
            }
            FxEvent::HitConfirmed { headshot, .. } => {
                // Right after our own strike, a hit is the strike landing.
                if state.me.melee > 0.3 {
                    self.play(Sfx::MeleeHit, 1.0, settings, true);
                } else {
                    let sfx = if *headshot { Sfx::Headshot } else { Sfx::Hitmarker };
                    self.play(sfx, 1.0, settings, true);
                }
            }
            FxEvent::Melee { player } => {
                if *player == me {
                    self.play(Sfx::MeleeSwing, 1.0, settings, true);
                } else if let Some(at) = state.position_of(*player) {
                    let v = self.heard(state, at);
                    if v > 0.01 {
                        self.play(Sfx::MeleeSwing, v, settings, false);
                    }
                }
            }
            FxEvent::Hurt { .. } => {
                self.play(Sfx::Hurt, 1.0, settings, true);
            }
            FxEvent::Kill { killer, victim, .. } => {
                if *victim == me {
                    self.play(Sfx::Death, 1.0, settings, true);
                } else if *killer == me {
                    self.play(Sfx::Frag, 1.0, settings, true);
                } else if let Some(pos) = state.position_of(*victim) {
                    let v = self.heard(state, pos) * 0.6;
                    self.play(Sfx::Death, v, settings, false);
                }
            }
            FxEvent::Pickup { player, spot, kind } => {
                let sfx = Sfx::for_pickup(*kind);
                if *player == me {
                    self.play(sfx, 1.0, settings, true);
                } else if let Some(at) = state.map.pickups.get(*spot as usize) {
                    let (x, y) = at.position();
                    let v = self.heard(state, Vec2::new(x, y)) * 0.5;
                    self.play(sfx, v, settings, false);
                }
            }
            FxEvent::Spawn { player, .. } if *player == me => {
                self.play(Sfx::Respawn, 1.0, settings, true);
            }
            FxEvent::Explosion { pos } => {
                let v = self.heard(state, Vec2::new(pos.x, pos.z));
                // Explosions are the loudest thing in the game; near ones get
                // priority so they are never the start that gets dropped.
                self.play(Sfx::Explosion, v, settings, v > 0.6);
            }
            FxEvent::Chat { .. } => {
                self.play(Sfx::Chat, 1.0, settings, false);
            }
            FxEvent::Announce { text } => {
                let lower = text.to_lowercase();
                if lower.contains("starts in") {
                    self.play(Sfx::Countdown, 1.0, settings, false);
                } else if lower.contains("fight") && state.phase == MatchPhase::Live {
                    // Round starts in Last Man Standing; the limiter swallows
                    // the repeat when it coincides with the phase change.
                    self.play(Sfx::MatchStart, 1.0, settings, false);
                } else {
                    self.play(Sfx::UiClick, 0.6, settings, false);
                }
            }
            FxEvent::Reload { .. } => {
                self.play(Sfx::Reload, 1.0, settings, true);
            }
            FxEvent::Switch { .. } => {
                self.play(Sfx::Switch, 1.0, settings, true);
            }
            FxEvent::DryFire => {
                self.play(Sfx::Empty, 1.0, settings, true);
            }
            FxEvent::Footstep { pos, mine } => {
                let at = Vec2::new(pos.x, pos.z);
                let v = if *mine {
                    0.45
                } else {
                    if self.duplicate_step(at) {
                        return;
                    }
                    self.heard(state, at) * 0.8
                };
                let sfx = self.next_step();
                if self.play(sfx, v, settings, *mine) && !*mine {
                    self.recent_steps.push((at, self.clock));
                }
            }
            FxEvent::PhaseChanged { phase } => match phase {
                MatchPhase::Live => {
                    self.play(Sfx::MatchStart, 1.0, settings, true);
                }
                MatchPhase::Ended => {
                    self.play(Sfx::MatchEnd, 1.0, settings, true);
                }
                MatchPhase::Warmup => {}
            },
            _ => {}
        }
    }

    fn duplicate_step(&self, at: Vec2) -> bool {
        self.recent_steps
            .iter()
            .any(|(p, t)| self.clock - t < STEP_DEDUP_TIME && p.distance(at) < STEP_DEDUP_DIST)
    }

    /// A random step variant, never the same one twice running.
    fn next_step(&mut self) -> Sfx {
        const STEPS: [Sfx; 3] = [Sfx::Step1, Sfx::Step2, Sfx::Step3];
        let pick = (self.last_step + 1 + self.rng.below(2)) % 3;
        self.last_step = pick;
        STEPS[pick]
    }

    /// Per frame: music (start/loop/volume), footstep cadence cleanup, volume changes.
    pub fn update(&mut self, dt: f32, state: &ClientState, settings: &Settings) {
        let dt = dt.clamp(0.0, 0.25);
        self.clock += dt;
        self.limiter.next_frame();
        let clock = self.clock;
        self.recent_steps.retain(|(_, t)| clock - *t < STEP_DEDUP_TIME);

        // Countdown beeps in the last seconds before the match goes live.
        let count = if state.phase == MatchPhase::Warmup && state.time_left > 0.0 && state.time_left <= 5.0 {
            state.time_left.ceil() as i32
        } else {
            -1
        };
        if count != self.last_count {
            if count > 0 && count <= 3 {
                self.play(Sfx::Countdown, 1.0, settings, true);
            }
            self.last_count = count;
        }

        self.aim_sounds(state, settings);
    }
}

impl Audio {
    /// The gear rustle of the sights coming up and going down, the scope's
    /// click as it settles, and the breath held, let go or run out.
    fn aim_sounds(&mut self, state: &ClientState, settings: &Settings) {
        let me = &state.me;
        if me.aiming != self.was_aiming {
            self.play(if me.aiming { Sfx::AimIn } else { Sfx::AimOut }, 1.0, settings, false);
            self.was_aiming = me.aiming;
        }
        let scoped = me.weapon.spec().scoped && me.aim > 0.85;
        if scoped && !self.was_scoped {
            self.play(Sfx::ScopeIn, 1.0, settings, false);
        }
        self.was_scoped = scoped;
        let winded = me.winded > 0.0;
        if winded && !self.was_winded {
            self.play(Sfx::BreathGasp, 1.0, settings, true);
        } else if me.holding_breath && !self.was_holding_breath {
            self.play(Sfx::BreathHold, 1.0, settings, true);
        } else if !me.holding_breath && self.was_holding_breath && !winded {
            self.play(Sfx::BreathRelease, 1.0, settings, true);
        }
        self.was_holding_breath = me.holding_breath;
        self.was_winded = winded;
        // Bracing on a wall edge: a clack of metal on the wall, and a softer
        // one coming off it.
        let mounted = me.mounted.is_some();
        if mounted != self.was_mounted {
            self.play(if mounted { Sfx::Mount } else { Sfx::Unmount }, 1.0, settings, false);
            self.was_mounted = mounted;
        }
    }
}

async fn load_bank() -> Bank {
    let mut sounds = Vec::with_capacity(ALL_SFX.len());
    let mut sources = Vec::with_capacity(ALL_SFX.len());
    for sfx in ALL_SFX {
        let sound = load_sound_file(&format!("assets/sounds/{}.wav", sfx.file())).await;
        sources.push(if sound.is_some() { SoundSource::File } else { SoundSource::Missing });
        sounds.push(sound);
    }

    // The generated set is only built when something is actually missing:
    // `Assets::load` also bakes textures, which is wasted work otherwise.
    if sounds.iter().any(Option::is_none) {
        let assets = Assets::load().await;
        for (i, sfx) in ALL_SFX.iter().enumerate() {
            if sounds[i].is_some() {
                continue;
            }
            let stand_in = match sfx.fallback() {
                Some(Generated::Shoot) => &assets.shoot,
                Some(Generated::Hit) => &assets.hit,
                Some(Generated::Death) => &assets.death,
                Some(Generated::Step) => &assets.step,
                None => continue,
            };
            if let Some(sound) = stand_in.clone() {
                sounds[i] = Some(sound);
                sources[i] = SoundSource::Fallback;
            }
        }
    }

    Bank { sounds, sources }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attenuation_is_linear_and_never_silent_up_close() {
        assert_eq!(attenuation(0.0), 1.0);
        assert_eq!(attenuation(HEAR_FULL), 1.0);
        assert_eq!(attenuation(HEAR_MAX), 0.0);
        assert_eq!(attenuation(100.0), 0.0);
        assert_eq!(attenuation(f32::NAN), 0.0);
        // Linear in between.
        let mid = (HEAR_FULL + HEAR_MAX) * 0.5;
        assert!((attenuation(mid) - 0.5).abs() < 1e-5);
        // Monotonic.
        let mut last = 2.0;
        for i in 0..300 {
            let v = attenuation(i as f32 * 0.1);
            assert!(v <= last + 1e-6);
            last = v;
        }
        // Within 8 tiles, even through a wall, it stays audible.
        for i in 0..=80 {
            let d = i as f32 * 0.1;
            assert!(attenuation(d) * OCCLUDED >= NEAR_FLOOR * OCCLUDED - 1e-6 && attenuation(d) > 0.0);
        }
    }

    #[test]
    fn limiter_caps_one_sound_within_its_window() {
        let mut l = VoiceLimiter::new(4);
        let now = 10.0;
        for _ in 0..SAME_MAX {
            assert!(l.allow(1, now, false));
        }
        assert!(!l.allow(1, now + 0.01, false), "a fourth copy is dropped");
        assert!(l.allow(2, now + 0.01, false), "other sounds are unaffected");
        assert!(l.allow(1, now + 0.01, true), "the player's own sound always plays");
        l.next_frame();
        // After the window the sound frees up again.
        assert!(l.allow(1, now + SAME_WINDOW + 0.02, false));
        assert!(!l.allow(9, now, true), "unknown sounds are refused, not a panic");
    }

    #[test]
    fn limiter_caps_starts_per_frame() {
        let mut l = VoiceLimiter::new(ALL_SFX.len());
        let mut started = 0;
        for i in 0..ALL_SFX.len() {
            if l.allow(i, 1.0, false) {
                started += 1;
            }
        }
        assert_eq!(started, FRAME_MAX);
        // Priority sounds have a small reserve.
        assert!(l.allow(0, 1.0, true));
        assert!(l.allow(1, 1.0, true));
        assert!(!l.allow(2, 1.0, true));
        l.next_frame();
        assert!(l.allow(ALL_SFX.len() - 1, 1.1, false));
    }

    #[test]
    fn smg_fire_from_many_players_is_thinned_not_stacked() {
        // Four SMGs firing every 0.085 s, each shot 1 ms apart, for one second.
        let mut l = VoiceLimiter::new(1);
        let mut played = 0;
        let mut t = 0.0;
        while t < 1.0 {
            for k in 0..4 {
                if l.allow(0, t + k as f32 * 0.001, false) {
                    played += 1;
                }
            }
            l.next_frame();
            t += 0.085;
        }
        let fired = 4 * 12;
        assert!(played < fired, "{played} of {fired}");
        assert!(played >= fired / 2, "still sounds like a firefight: {played}");
    }

    fn wav(channels: u16, bits: u16, samples: usize, truncate: usize) -> Vec<u8> {
        let data = samples * channels as usize * (bits as usize / 8);
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&((36 + data) as u32).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&channels.to_le_bytes());
        b.extend_from_slice(&44_100u32.to_le_bytes());
        b.extend_from_slice(&(44_100 * channels as u32 * bits as u32 / 8).to_le_bytes());
        b.extend_from_slice(&(channels * bits / 8).to_le_bytes());
        b.extend_from_slice(&bits.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(data as u32).to_le_bytes());
        b.extend(std::iter::repeat_n(0u8, data - truncate));
        b
    }

    #[test]
    fn broken_files_are_turned_away_before_the_decoder() {
        assert!(looks_decodable(&wav(1, 16, 100, 0)));
        assert!(looks_decodable(&wav(2, 16, 100, 0)));
        assert!(!looks_decodable(&wav(1, 16, 100, 10)), "truncated sample data");
        assert!(!looks_decodable(&wav(6, 16, 100, 0)), "5.1 is not supported by the mixer");
        assert!(!looks_decodable(&wav(1, 12, 100, 0)), "odd bit depth");
        assert!(!looks_decodable(&[]));
        assert!(!looks_decodable(b"RIFF\0\0\0\0WAVE"));
        assert!(!looks_decodable(b"<html>404 not found</html>"));
        assert!(!looks_decodable(&[0x4f, 0x67, 0x67, 0x53]), "Ogg magic alone");
    }

    #[test]
    fn the_real_asset_files_pass_the_check() {
        // Runs against whatever is on disk: every present file must be
        // accepted, or it would silently fall back in the game.
        for sfx in ALL_SFX {
            let path = format!("assets/sounds/{}.wav", sfx.file());
            if let Ok(bytes) = std::fs::read(&path) {
                assert!(looks_decodable(&bytes), "{path} rejected");
            }
        }
        for path in ["assets/music/battle.ogg", "assets/music/title.ogg", "assets/music/pause.ogg"] {
            if let Ok(bytes) = std::fs::read(path) {
                assert!(looks_decodable(&bytes), "{path} rejected");
            }
        }
    }

    #[test]
    fn every_weapon_and_pickup_has_a_sound_and_names_are_unique() {
        for w in crate::game::weapons::ALL_WEAPONS {
            let _ = Sfx::for_weapon(w);
        }
        let mut names: Vec<&str> = ALL_SFX.iter().map(|s| s.file()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ALL_SFX.len());
        for (i, s) in ALL_SFX.iter().enumerate() {
            assert_eq!(s.index(), i);
        }
        assert_eq!(Sfx::for_pickup(PickupKind::MegaHealth), Sfx::PickupHealth);
    }
}
