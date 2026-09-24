//! The game server's brain, with no socket and no clock.
//!
//! [`World`] holds the whole match: players (humans and bots alike), rockets,
//! pickups, the score and the event log. The binary feeds it decoded client
//! messages with [`World::handle`] and advances it with [`World::tick`], and
//! sends whatever [`Outgoing`] messages come back. Time is always an argument
//! (seconds as `f64`), never read inside, so every rule here can be unit
//! tested by driving a world with made-up addresses and made-up times.
//!
//! The rules themselves - weapon stats, tracing, movement limits, armour -
//! live in `crate::game` and are only *called* from here, because the client
//! runs the same functions for its effects and two copies would drift.

mod bots;
mod combat;
mod events;
mod grenades;
mod history;
mod match_flow;
mod pickups;
mod player;
mod rockets;
mod snapshot;
mod spawns;
mod world;

#[cfg(test)]
mod tests;

use std::net::SocketAddr;

use crate::game::GameMode;
use crate::protocol::ServerMessage;

pub use crate::bot::BotSkill;
pub use player::WeaponSlot;
pub use world::World;

/// Something the world wants sent. The binary resolves `Broadcast` to every
/// connected human (bots have no address) and encodes each message once.
#[derive(Debug, Clone)]
pub enum Outgoing {
    To(SocketAddr, ServerMessage),
    Broadcast(ServerMessage),
}

/// How a server runs its matches.
#[derive(Debug, Clone)]
pub struct Config {
    pub mode: GameMode,
    /// Frags to win (rounds to win in Last Man Standing; team score in TDM).
    pub frag_limit: i32,
    /// Seconds a live match lasts at most.
    pub time_limit: f32,
    pub bot_skill: BotSkill,
    /// Seeds shot patterns, spawn tie-breaks and bot brains.
    pub seed: u64,
    /// Seconds of warmup before a match goes live (free play, kills don't
    /// count, quick protected respawns). Never less than the countdown.
    pub warmup: f32,
}

impl Config {
    pub fn new(mode: GameMode) -> Config {
        Config {
            mode,
            frag_limit: default_frag_limit(mode),
            time_limit: 600.0,
            bot_skill: BotSkill::Normal,
            seed: 0x5EED_CAFE,
            warmup: crate::game::DEFAULT_WARMUP,
        }
    }
}

impl Default for Config {
    fn default() -> Config {
        Config::new(GameMode::Deathmatch)
    }
}

/// Last Man Standing counts rounds won, which come far slower than frags.
pub fn default_frag_limit(mode: GameMode) -> i32 {
    match mode {
        GameMode::LastManStanding => 5,
        _ => 25,
    }
}

/// The simulation step the binary runs `tick` at.
pub const TICK_RATE: f64 = 60.0;
/// Snapshots go out at half the tick rate: clients interpolate between them,
/// and halving the rate halves the upstream bandwidth.
pub const SNAPSHOT_INTERVAL: f64 = 1.0 / 30.0;
/// A client silent this long is gone (crashed, unplugged, closed the lid).
pub const CLIENT_TIMEOUT: f64 = 5.0;

/// Seconds to raise a weapon after switching to it. Server-only: instant
/// switching would let a player chain the first shot of every weapon.
pub(crate) const SWITCH_TIME: f64 = 0.25;
/// Tiles from a pickup's centre within which a player takes it.
pub(crate) const PICKUP_RADIUS: f32 = 0.6;
/// Events ride in every snapshot this long, so a burst of lost datagrams
/// still delivers them.
pub(crate) const EVENT_WINDOW: f64 = 0.5;
/// At most this many events per snapshot, newest kept, to bound its size.
pub(crate) const EVENT_CAP: usize = 32;
pub(crate) const CHAT_INTERVAL: f64 = 0.5;
pub(crate) const CHAT_MAX_CHARS: usize = 120;
/// Names longer than this are cut: every snapshot carries every name.
pub(crate) const NAME_MAX_CHARS: usize = 16;
pub(crate) const MAX_PITCH: f32 = 1.2;
/// Warmup countdown once enough players are in.
pub(crate) const COUNTDOWN: f64 = 5.0;
/// How long the results scoreboard stays up between matches.
pub(crate) const END_SCREEN: f64 = 8.0;
/// Pause between Last Man Standing rounds.
pub(crate) const ROUND_PAUSE: f64 = 3.0;
/// Network jitter bunches trigger pulls together; a shot this early is still
/// accepted, and the schedule keeps the long-run rate at the weapon's own.
pub(crate) const FIRE_JITTER: f64 = 0.03;
/// A rocket starts this far ahead of the eye so it is not born inside the
/// shooter's own hitbox.
pub(crate) const ROCKET_NUDGE: f32 = 0.3;
/// Seconds after a stance change during which a move may still be as fast
/// as the old stance allowed.
pub(crate) const STANCE_GRACE: f64 = 0.3;
/// A rocket ignores its owner's body this long after launch.
pub(crate) const ROCKET_OWNER_GRACE: f64 = 0.2;
/// Longest step the simulation takes at once; a stalled process must not
/// fling rockets through walls when it catches up.
pub(crate) const MAX_DT: f64 = 0.1;
