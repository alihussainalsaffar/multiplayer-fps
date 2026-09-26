//! Unit tests for the socket-free world: fake addresses, explicit times.

mod aiming;
mod bot_team;
mod bots;
mod combat;
mod grenades;
mod joining;
mod lag;
mod melee;
mod match_flow;
mod misc;
mod movement;
mod pickups;
mod rockets;
mod spawning;

use std::net::SocketAddr;

use crate::game::{GameMode, Map, MatchPhase, PickupSpot, Theme, Weapon, EYE_HEIGHT};
use crate::maze::Maze;
use crate::protocol::{ClientMessage, Event, ServerMessage, Shot};

use super::{BotSkill, Config, Outgoing, World, COUNTDOWN};

pub const STEP: f64 = 1.0 / 60.0;

/// A 14x7 room with one wall block at (7, 3) to hide behind:
///
/// ```text
/// ##############
/// #............#
/// #............#
/// #......#.....#
/// #............#
/// #............#
/// ##############
/// ```
pub fn arena_with(pickups: Vec<PickupSpot>) -> Map {
    let rows = [
        "##############",
        "#............#",
        "#............#",
        "#......#.....#",
        "#............#",
        "#............#",
        "##############",
    ];
    Map {
        name: "arena".into(),
        maze: Maze::decode(&rows.join("|")).unwrap(),
        theme: Theme::Classic,
        spawns: vec![(1.5, 1.5), (12.5, 5.5), (12.5, 1.5), (1.5, 5.5)],
        pickups,
        props: Vec::new(),
    }
}

pub fn config(mode: GameMode) -> Config {
    Config {
        mode,
        frag_limit: 25,
        time_limit: 600.0,
        bot_skill: BotSkill::Normal,
        seed: 7,
        // Tests want the match live quickly: just the countdown.
        warmup: COUNTDOWN as f32,
    }
}

pub fn world(mode: GameMode) -> World {
    World::new(arena_with(Vec::new()), config(mode))
}

pub fn addr(n: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 40_000 + n))
}

pub fn address_of(w: &World, id: u32) -> SocketAddr {
    w.players[&id].address.expect("a human player")
}

/// JOIN from `addr(n)` and return the id the WELCOME carried.
pub fn join(w: &mut World, n: u16, name: &str, now: f64) -> u32 {
    let out = w.handle(
        addr(n),
        ClientMessage::Join {
            name: name.into(),
            skin: 1,
        },
        now,
    );
    welcome_id(&out).expect("no WELCOME")
}

pub fn welcome_id(out: &[Outgoing]) -> Option<u32> {
    out.iter().find_map(|o| match o {
        Outgoing::To(_, ServerMessage::Welcome { id, .. }) => Some(*id),
        _ => None,
    })
}

/// Tick at 60 Hz from `from` to `to`, playing connected clients that keep
/// talking (so nobody times out). Returns everything sent.
pub fn run(w: &mut World, from: f64, to: f64) -> Vec<Outgoing> {
    let mut out = Vec::new();
    let mut t = from;
    while t < to - 1e-9 {
        t = (t + STEP).min(to);
        for player in w.players.values_mut() {
            player.last_seen = t;
        }
        out.extend(w.tick(t));
    }
    out
}

/// `players` humans joined, past the countdown into a live match, with spawn
/// protection cleared. Returns the world, the ids and the time.
pub fn live_world(mode: GameMode, players: u16) -> (World, Vec<u32>, f64) {
    live_world_with(World::new(arena_with(Vec::new()), config(mode)), players)
}

pub fn live_world_with(mut w: World, players: u16) -> (World, Vec<u32>, f64) {
    let ids = (0..players)
        .map(|n| join(&mut w, n, &format!("p{n}"), 0.0))
        .collect();
    let now = COUNTDOWN + 0.1;
    run(&mut w, 0.0, now);
    assert_eq!(w.phase, MatchPhase::Live);
    unprotect(&mut w);
    (w, ids, now)
}

pub fn unprotect(w: &mut World) {
    for player in w.players.values_mut() {
        player.protected_until = f64::NEG_INFINITY;
    }
}

pub fn place(w: &mut World, id: u32, x: f32, y: f32) {
    let player = w.players.get_mut(&id).unwrap();
    (player.x, player.y) = (x, y);
}

/// Put `weapon` in the player's hands, loaded and ready to fire.
pub fn arm(w: &mut World, id: u32, weapon: Weapon) {
    let player = w.players.get_mut(&id).unwrap();
    let spec = weapon.spec();
    let slot = player.slot_mut(weapon);
    slot.owned = true;
    slot.mag = spec.magazine;
    slot.reserve = spec.reserve_pickup;
    player.weapon = weapon;
    player.raised_at = f64::NEG_INFINITY;
    player.reload_done = None;
}

/// The yaw and pitch from `id`'s eye to a point `height` above (x, y).
pub fn aim(w: &World, id: u32, (x, y): (f32, f32), height: f32) -> (f32, f32) {
    let p = &w.players[&id];
    let (dx, dy) = (x - p.x, y - p.y);
    (dy.atan2(dx), (height - EYE_HEIGHT).atan2(dx.hypot(dy)))
}

/// `shooter` fires at `victim`'s body (or head) from wherever both stand.
pub fn shoot_at(w: &mut World, shooter: u32, victim: u32, height: f32, now: f64) -> Vec<Outgoing> {
    let target = (w.players[&victim].x, w.players[&victim].y);
    let (yaw, pitch) = aim(w, shooter, target, height);
    let from = address_of(w, shooter);
    w.handle(
        from,
        ClientMessage::Fire {
            yaw,
            pitch,
            view_ms: 0,
        },
        now,
    )
}

pub const BODY: f32 = 0.3;
pub const HEAD: f32 = crate::game::trace::HEAD_CENTER;

pub fn shots(out: &[Outgoing]) -> Vec<Shot> {
    out.iter()
        .filter_map(|o| match o {
            Outgoing::Broadcast(ServerMessage::Shot(shot)) => Some(shot.clone()),
            _ => None,
        })
        .collect()
}

/// Every event still in the log's window at `now`.
pub fn events(w: &mut World, now: f64) -> Vec<Event> {
    w.snapshot(now)
        .events
        .into_iter()
        .map(|e| e.event)
        .collect()
}

/// Every event carried by the snapshots in `out`, each once.
pub fn events_in(out: &[Outgoing]) -> Vec<Event> {
    let mut seen = std::collections::BTreeMap::new();
    for o in out {
        if let Outgoing::Broadcast(ServerMessage::Snapshot(snap)) = o {
            for e in &snap.events {
                seen.insert(e.id, e.event.clone());
            }
        }
    }
    seen.into_values().collect()
}

pub fn announced(events: &[Event], needle: &str) -> bool {
    events
        .iter()
        .any(|e| matches!(e, Event::Announce { text } if text.contains(needle)))
}

pub fn health(w: &World, id: u32) -> i32 {
    w.players[&id].health
}
