//! HUD and audio preview: the overlay over a stand-in world, driven by
//! scripted situations instead of a server.
//!
//!   cargo run --example hud_preview [-- --tdm] [--scene N] [--size WxH]
//!   cargo run --example hud_preview -- --shots examples/screenshots
//!
//! Keys: 1 play, 2 low health + reload, 3 dead, 4 scoreboard, 5 match over,
//! 6 warmup, 7 chat, 8 medals + team chat + net graph, 9 legendary medal,
//! jump and prone, 0 aiming down the sights (the crosshair fades), - the rail
//! gun's scope (breath held, then winded), Y a long warmup (the banner, then
//! the last ten seconds counted down), U spawn protection draining, I the
//! gaits in the stance slot (sprint, slide, walk, crouched walk). W next
//! weapon, S stall, P spawn protection, F stats, N net graph, A play the next
//! sound, M music on/off, hold H for this list.
//!
//! `--shots DIR` walks every situation on a fixed clock, saves a PNG of each
//! and exits, so screenshots are reproducible. `--tag -720p` appends to each
//! file name and `--only medal,netgraph` keeps the shots whose name contains
//! any of the words.

// See src/lib.rs: `as_chunks` would need Rust 1.88.
#![allow(clippy::chunks_exact_to_as_chunks)]

use std::time::Instant;

use macroquad::prelude::*;
use mfps::client::audio::{Audio, SoundSource, ALL_SFX};
use mfps::client::hud::{Hud, MatchSummary};
use mfps::client::settings::Settings;
use mfps::client::state::{ClientState, FxEvent, RemotePlayer, RocketView};
use mfps::client::stats::{Medal, Tally};
use mfps::game::rng::Rng;
use mfps::game::weapons::ALL_WEAPONS;
use mfps::game::{GameMode, Gait, Map, MatchPhase, PickupKind, Stance, Team, Weapon, SPAWN_PROTECTION};
use mfps::protocol::{PlayerSnap, Shot, FLAG_ALIVE, FLAG_BOT};
use mfps::rig::AnimState;

const TITLE: &str = "HUD Preview";
/// How long the long warmup scene's warmup runs.
const WARMUP_SCENE: f32 = 16.0;

fn arg_value(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn has_flag(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}

fn conf() -> Conf {
    let (w, h) = arg_value("--size")
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
        .unwrap_or((1024, 768));
    Conf {
        window_title: TITLE.to_string(),
        window_width: w,
        window_height: h,
        window_resizable: true,
        platform: macroquad::miniquad::conf::Platform {
            swap_interval: Some(0),
            ..Default::default()
        },
        ..Default::default()
    }
}

const NAMES: [(&str, bool); 8] = [
    ("you", false),
    ("Viper", false),
    ("Nova", false),
    ("Kestrel", true),
    ("Rook", false),
    ("Moth", true),
    ("Echo", false),
    ("Sable", true),
];

struct Sim {
    state: ClientState,
    scene: u8,
    t: f32,
    tick: i32,
    rng: Rng,
    feed_step: usize,
    weapon: Weapon,
    protected_toggle: bool,
    stalled: bool,
    /// Medals earned this frame, for `Hud::medal`.
    medals: Vec<Medal>,
    /// The scene wants the net graph up.
    net_graph: bool,
}

fn player(id: u32, tdm: bool) -> PlayerSnap {
    let (name, bot) = NAMES[(id - 1) as usize];
    let frags = [14, 9, 17, 6, 11, 3, 9, -1][(id - 1) as usize];
    PlayerSnap {
        id,
        name: name.to_string(),
        x: 0.0,
        y: 0.0,
        yaw: 0.0,
        pitch: 0.0,
        health: 100,
        armor: 0,
        frags,
        deaths: [7, 8, 5, 10, 6, 12, 9, 13][(id - 1) as usize],
        weapon: Weapon::Smg,
        mag: 30,
        reserve: 90,
        owned: 0b11,
        skin: id as u8,
        team: if !tdm {
            Team::None
        } else if id % 2 == 1 {
            Team::Blue
        } else {
            Team::Red
        },
        flags: FLAG_ALIVE | if bot { FLAG_BOT } else { 0 },
        ping: if bot { 0 } else { [0, 24, 61, 0, 118, 0, 37, 0][(id - 1) as usize] },
        stance: mfps::game::Stance::Stand,
        lift: 0.0,
        grenades: 2,
    }
}

impl Sim {
    fn new(tdm: bool, scene: u8) -> Sim {
        let mode = if tdm { GameMode::TeamDeathmatch } else { GameMode::Deathmatch };
        let map = Map::generated(2);
        let mut state = ClientState::new(1, mode, map);
        state.scoreboard = (1..=8).map(|id| player(id, tdm)).collect();
        let spawns = state.map.spawns.clone();
        state.remotes = (2..=8u32)
            .map(|id| {
                let (x, y) = spawns[id as usize % spawns.len()];
                RemotePlayer {
                    snap: state.scoreboard[(id - 1) as usize].clone(),
                    x,
                    y,
                    yaw: 0.0,
                    pitch: 0.0,
                    anim: AnimState::default(),
                }
            })
            .collect();
        let (x, y) = spawns[0];
        state.me.x = x;
        state.me.y = y;
        state.me.alive = true;
        // A couple of pickups already taken, so the map shows both states.
        for i in [1, 4] {
            if let Some(p) = state.pickups.get_mut(i) {
                *p = false;
            }
        }
        state.ping_ms = 24;
        state.fps = 144.0;
        let mut sim = Sim {
            state,
            scene: 0,
            t: 0.0,
            tick: -1,
            rng: Rng::new(7),
            feed_step: 0,
            weapon: Weapon::Smg,
            protected_toggle: false,
            stalled: false,
            medals: Vec::new(),
            net_graph: false,
        };
        sim.enter(scene);
        sim
    }

    fn my_snap(&mut self) -> &mut PlayerSnap {
        self.state.my_snap.get_or_insert_with(|| player(1, false))
    }

    fn enter(&mut self, scene: u8) {
        self.scene = scene;
        self.t = 0.0;
        self.tick = -1;
        let s = &mut self.state;
        s.phase = MatchPhase::Live;
        s.time_left = 272.0;
        s.team_score = (41, 37);
        s.chat_input = None;
        s.me.alive = true;
        s.me.reload = None;
        s.me.protected = false;
        s.me.respawn_in = 0.0;
        s.me.stance = Stance::Stand;
        s.me.lift = 0.0;
        s.me.grenades = 2;
        s.me.aim = 0.0;
        s.me.aiming = false;
        s.me.breath = 1.0;
        s.me.holding_breath = false;
        s.me.winded = 0.0;
        s.me.since_fire = 10.0;
        s.me.gait = Gait::Run;
        s.me.sprint = 0.0;
        s.me.slide = 0.0;
        s.packet_loss = 0.0;
        self.net_graph = false;
        let mut me = s.scoreboard[0].clone();
        me.health = 100;
        me.armor = 50;
        me.weapon = Weapon::Smg;
        me.mag = 22;
        me.reserve = 120;
        me.owned = 0b1_0111;
        me.flags = FLAG_ALIVE;
        s.me.weapon = Weapon::Smg;
        self.weapon = Weapon::Smg;
        s.my_snap = Some(me);
        match scene {
            2 => {
                let snap = self.my_snap();
                snap.health = 18;
                snap.armor = 0;
                snap.weapon = Weapon::Shotgun;
                snap.mag = 0;
                snap.reserve = 12;
                snap.owned = 0b111;
                self.state.me.weapon = Weapon::Shotgun;
                self.weapon = Weapon::Shotgun;
            }
            3 => {
                self.state.me.alive = false;
                let snap = self.my_snap();
                snap.health = 0;
                snap.flags = 0;
            }
            5 => {
                self.state.phase = MatchPhase::Ended;
                self.state.time_left = 15.0;
            }
            6 => {
                self.state.phase = MatchPhase::Warmup;
                self.state.time_left = 8.0;
            }
            12 => {
                self.state.phase = MatchPhase::Warmup;
                self.state.time_left = WARMUP_SCENE;
            }
            8 => {
                self.state.me.stance = Stance::Crouch;
                self.state.packet_loss = 3.4;
                self.net_graph = true;
            }
            11 => {
                let snap = self.my_snap();
                snap.weapon = Weapon::Railgun;
                snap.mag = 4;
                snap.reserve = 10;
                self.state.me.weapon = Weapon::Railgun;
                self.weapon = Weapon::Railgun;
            }
            9 => {
                self.state.me.grenades = 0;
                self.net_graph = true;
                let snap = self.my_snap();
                snap.weapon = Weapon::Railgun;
                snap.mag = 3;
                snap.reserve = 7;
                self.state.me.weapon = Weapon::Railgun;
                self.weapon = Weapon::Railgun;
            }
            _ => {}
        }
    }

    /// What `Stats` would hold at the end of the preview's match.
    fn summary(&self) -> MatchSummary {
        let mut t = Tally {
            kills: 14,
            deaths: 7,
            headshots: 4,
            best_streak: 6,
            ..Default::default()
        };
        for (w, fired, landed, kills) in [
            (Weapon::Pistol, 12, 5, 1),
            (Weapon::Smg, 240, 61, 7),
            (Weapon::Shotgun, 18, 9, 3),
            (Weapon::Railgun, 9, 5, 3),
        ] {
            let i = w.index() as usize;
            t.fired[i] = fired;
            t.landed[i] = landed;
            t.weapon_kills[i] = kills;
        }
        MatchSummary::from_tally(&t)
    }

    fn remote_pos(&self, id: u32) -> Vec2 {
        self.state.position_of(id).unwrap_or(vec2(self.state.me.x + 3.0, self.state.me.y))
    }

    fn kill(&mut self, killer: u32, victim: u32, weapon: Weapon, headshot: bool, fx: &mut Vec<FxEvent>) {
        fx.push(FxEvent::Kill {
            killer,
            victim,
            weapon,
            headshot,
            grenade: false,
            melee: false,
        });
    }

    /// Crosses a scripted moment this frame?
    fn at(&self, when: f32, dt: f32) -> bool {
        self.t >= when && self.t - dt < when
    }

    /// Advance the script one frame and return what happened.
    fn step(&mut self, dt: f32) -> Vec<FxEvent> {
        let mut fx = Vec::new();
        let first = self.tick < 0;
        self.t += dt;
        let t = self.t;
        let tick = t.floor() as i32;
        let new_second = tick != self.tick;
        self.tick = tick;
        let s = &mut self.state;
        s.time += dt;
        s.fps = 142.0 + (s.time * 1.3).sin() * 6.0;
        s.me.since_fire += dt;
        s.me.recoil = (s.me.recoil - dt * 5.0).max(0.0);
        s.stalled = self.stalled;

        // Everyone else wanders in small loops so the radar is alive.
        let time = s.time;
        for (i, r) in s.remotes.iter_mut().enumerate() {
            let a = time * 0.6 + i as f32 * 1.7;
            let (bx, by) = s.map.spawns[(i + 2) % s.map.spawns.len()];
            r.x = bx + a.cos() * 0.3;
            r.y = by + a.sin() * 0.3;
        }
        s.rockets = vec![RocketView {
            kind: mfps::protocol::ProjectileKind::Rocket,
            id: 1,
            pos: vec3(s.me.x + 2.0 + (time * 2.0).sin() * 1.5, 0.6, s.me.y + 1.0),
            dir: vec3(1.0, 0.0, 0.0),
            owner: 3,
        }];

        match self.scene {
            1 | 4 => {
                s.me.yaw = 0.3 + (t * 0.25).sin() * 0.8;
                s.me.protected = self.protected_toggle || (self.scene == 1 && t < 1.5);
                if first && self.scene == 1 {
                    fx.push(FxEvent::Announce { text: "Nova joined the game".into() });
                    fx.push(FxEvent::Spawn {
                        player: 1,
                        x: s.me.x,
                        y: s.me.y,
                    });
                }
                if self.scene == 1 {
                    // Firing in bursts.
                    if (t * 11.0).floor() != ((t - dt) * 11.0).floor() && t.fract() < 0.35 {
                        s.me.since_fire = 0.0;
                        s.me.recoil = 1.0;
                        let origin = (s.me.x, 0.64, s.me.y);
                        fx.push(FxEvent::Shot {
                            shot: Shot {
                                shooter: 1,
                                weapon: s.me.weapon,
                                seed: 1,
                                origin,
                                yaw: s.me.yaw,
                                pitch: 0.0,
                                aimed: false,
                                mounted: false,
                            },
                            mine: true,
                        });
                        if let Some(snap) = &mut s.my_snap {
                            snap.mag = if snap.mag <= 1 { 30 } else { snap.mag - 1 };
                        }
                    }
                }
                if new_second && self.scene == 1 {
                    self.script_second(tick, &mut fx);
                }
                if first && self.scene == 4 {
                    for k in 0..3 {
                        self.script_second(k, &mut fx);
                    }
                }
            }
            2 => {
                let cycle = t % 3.5;
                let a = self.rng.range(-3.1, 3.1);
                let s = &mut self.state;
                if cycle < 1.9 {
                    s.me.reload = Some(cycle / 1.9);
                    if cycle < dt {
                        fx.push(FxEvent::Reload { weapon: Weapon::Shotgun });
                    }
                } else {
                    s.me.reload = None;
                    if (cycle - 2.6).abs() < dt * 0.5 {
                        fx.push(FxEvent::DryFire);
                    }
                }
                s.me.yaw = 0.0;
                if new_second && tick % 2 == 0 {
                    let from = vec2(s.me.x + a.cos() * 5.0, s.me.y + a.sin() * 5.0);
                    fx.push(FxEvent::Hurt { from: Some(from), damage: 12 });
                }
            }
            3 => {
                if first {
                    let from = self.remote_pos(4);
                    fx.push(FxEvent::Hurt { from: Some(from), damage: 80 });
                    self.kill(1, 7, Weapon::Smg, false, &mut fx);
                    self.kill(4, 1, Weapon::Railgun, true, &mut fx);
                    if let Some(k) = self.state.scoreboard.iter_mut().find(|p| p.id == 4) {
                        k.health = 64;
                        k.armor = 25;
                    }
                }
                self.state.me.respawn_in = (2.5 - t % 3.2).max(0.0);
            }
            5 => {
                if first {
                    fx.push(FxEvent::PhaseChanged { phase: MatchPhase::Ended });
                    let text = if self.state.mode.has_teams() { "Red team wins 41 to 37" } else { "Nova wins with 17 frags" };
                    fx.push(FxEvent::Announce { text: text.into() });
                }
                if first {
                    // Earned over the match; they only count now it is over.
                    let mut medals = vec![Medal::KillingSpree, Medal::DoubleKill, Medal::DoubleKill, Medal::FirstBlood];
                    medals.extend([Medal::Headshot; 3]);
                    if self.state.mode.has_teams() {
                        medals.extend([Medal::Shutdown, Medal::Humiliation, Medal::TripleKill]);
                    }
                    self.medals = medals;
                }
                self.state.time_left = (15.0 - t).max(0.0);
            }
            8 => {
                // Ping wanders, with one spike, so the net graph has a shape.
                let spike = if (1.8..2.1).contains(&t) { 120.0 } else { 0.0 };
                self.state.ping_ms = (44.0 + (t * 1.7).sin() * 9.0 + (t * 5.3).sin() * 4.0 + spike) as u32;
                self.state.me.yaw = 0.2;
                if self.at(2.0, dt) {
                    for (player, text) in [
                        (2, "gg, rail was filthy"),
                        (5, "(team) rail is up in 10, north room"),
                        (3, "(team) push mid with me"),
                    ] {
                        fx.push(FxEvent::Chat { player, text: text.into() });
                    }
                    self.kill(6, 3, Weapon::Shotgun, false, &mut fx);
                }
                if self.at(3.0, dt) {
                    self.medals = vec![Medal::TripleKill, Medal::DoubleKill, Medal::FirstBlood, Medal::Humiliation, Medal::Headshot];
                }
                if self.at(3.6, dt) {
                    fx.push(FxEvent::Kill {
                        killer: 1,
                        victim: 4,
                        weapon: Weapon::Smg,
                        headshot: false,
                        grenade: true,
                        melee: false,
                    });
                    fx.push(FxEvent::Kill {
                        killer: 7,
                        victim: 2,
                        weapon: Weapon::Railgun,
                        headshot: true,
                        grenade: false,
                        melee: false,
                    });
                }
                if self.at(4.2, dt) {
                    self.state.me.grenades = 1;
                    self.state.me.since_throw = 0.0;
                }
            }
            9 => {
                self.state.ping_ms = (31.0 + (t * 2.1).sin() * 5.0) as u32;
                if self.at(0.3, dt) {
                    self.medals = vec![Medal::Godlike, Medal::Unstoppable];
                }
                // A jump, then down to prone.
                let jump = (t - 0.4) / 1.0;
                self.state.me.lift = if (0.0..1.0).contains(&jump) { 2.4 * jump * (1.0 - jump) } else { 0.0 };
                if t > 1.8 {
                    self.state.me.stance = Stance::Prone;
                }
                self.stalled = t > 2.6;
                self.state.stalled = self.stalled;
            }
            10 => {
                // The sights coming up slowly (a second and a bit, so the
                // fade can be caught halfway), with hits landing: the
                // crosshair goes, the hit markers stay.
                let s = &mut self.state;
                s.me.aim = ((t - 0.3) / 1.2).clamp(0.0, 1.0);
                s.me.aiming = t > 0.3;
                s.me.yaw = 0.2;
                if new_second && tick >= 1 {
                    fx.push(FxEvent::HitConfirmed {
                        victim: 3,
                        damage: 14 + tick * 3,
                        headshot: tick % 2 == 0,
                    });
                    s.me.since_fire = 0.0;
                    s.me.recoil = 1.0;
                }
            }
            11 => {
                // Scoped: in over half a second, breath held from 1.2 s
                // until it runs out at 2.8, then winded and coming back. A
                // shot at 1.9 has the charge arc filling again. The view
                // drifts a little, so the lens trails the reticle.
                let shoot = self.at(1.9, dt);
                let s = &mut self.state;
                s.me.aim = ((t - 0.2) / 0.6).clamp(0.0, 1.0);
                s.me.aiming = t > 0.2;
                s.me.yaw = 0.2 + (t * 0.9).sin() * 0.08;
                s.me.pitch = (t * 1.3).sin() * 0.03;
                s.me.holding_breath = (1.2..2.8).contains(&t);
                s.me.breath = if t < 1.2 {
                    1.0
                } else if t < 2.8 {
                    1.0 - (t - 1.2) / 1.6
                } else {
                    ((t - 3.3) / 3.0).clamp(0.0, 1.0)
                };
                s.me.winded = if t >= 2.8 { (4.3 - t).max(0.0) } else { 0.0 };
                if shoot {
                    s.me.since_fire = 0.0;
                    s.me.recoil = 1.0;
                    fx.push(FxEvent::HitConfirmed {
                        victim: 4,
                        damage: 100,
                        headshot: true,
                    });
                }
            }
            6 => {
                let cycle = t % 11.0;
                let s = &mut self.state;
                if cycle < 8.0 {
                    if s.phase != MatchPhase::Warmup || first {
                        s.phase = MatchPhase::Warmup;
                        fx.push(FxEvent::PhaseChanged { phase: MatchPhase::Warmup });
                        fx.push(FxEvent::Announce { text: "The match starts in 8 seconds".into() });
                    }
                    s.time_left = 8.0 - cycle;
                } else {
                    if s.phase != MatchPhase::Live {
                        s.phase = MatchPhase::Live;
                        fx.push(FxEvent::PhaseChanged { phase: MatchPhase::Live });
                        fx.push(FxEvent::Announce { text: "Deathmatch: fight! First to 25 frags".into() });
                    }
                    s.time_left = 300.0 - (cycle - 8.0);
                }
            }
            12 => {
                let s = &mut self.state;
                if first {
                    fx.push(FxEvent::PhaseChanged { phase: MatchPhase::Warmup });
                }
                s.me.yaw = 0.2;
                s.time_left = (WARMUP_SCENE - t).max(0.0);
                if s.time_left <= 0.0 && s.phase == MatchPhase::Warmup {
                    s.phase = MatchPhase::Live;
                    s.time_left = 300.0;
                    fx.push(FxEvent::PhaseChanged { phase: MatchPhase::Live });
                }
            }
            13 => {
                // Just spawned: protected for the full time, then not.
                let s = &mut self.state;
                if first {
                    fx.push(FxEvent::Spawn {
                        player: 1,
                        x: s.me.x,
                        y: s.me.y,
                    });
                }
                s.me.yaw = 0.2 + t * 0.1;
                s.me.protected = t < SPAWN_PROTECTION;
            }
            14 => {
                // A second each: sprinting, sliding, walking, walking
                // crouched, then round again.
                let s = &mut self.state;
                let k = t % 4.0;
                s.me.yaw = 0.2;
                s.me.speed = 1.0;
                s.me.walk_phase = t * 12.0;
                let (gait, stance) = match k as u32 {
                    0 => (Gait::Sprint, Stance::Stand),
                    1 => (Gait::Slide, Stance::Crouch),
                    2 => (Gait::Walk, Stance::Stand),
                    _ => (Gait::Walk, Stance::Crouch),
                };
                s.me.gait = gait;
                s.me.stance = stance;
                s.me.sprint = if gait == Gait::Sprint { (k * 6.0).min(1.0) } else { 0.0 };
                s.me.slide = if gait == Gait::Slide { (1.0 - (k - 1.0) / 0.75).max(0.0) } else { 0.0 };
            }
            7 => {
                if first {
                    let lines: [(u32, &str); 5] = [
                        (2, "anyone seen the rocket launcher?"),
                        (5, "north corridor, by the mega"),
                        (1, "on my way"),
                        (7, "rail spawned"),
                        (3, "nice shot"),
                    ];
                    for (player, text) in lines {
                        fx.push(FxEvent::Chat { player, text: text.into() });
                    }
                }
                let full = "gg, that rail was filthy";
                let n = ((t * 12.0) as usize).min(full.len());
                self.state.chat_input = Some(full[..n].to_string());
            }
            _ => {}
        }
        fx
    }

    /// One second of scene 1: a hit, a feed line, a hurt, now and then chat.
    fn script_second(&mut self, tick: i32, fx: &mut Vec<FxEvent>) {
        let victim = 2 + (tick as u32 % 7);
        fx.push(FxEvent::HitConfirmed {
            victim,
            damage: 10 + (tick % 3) * 7,
            headshot: tick % 3 == 2,
        });
        let script: [(u32, u32, Weapon, bool); 7] = [
            (1, 3, Weapon::Smg, false),
            (2, 5, Weapon::Shotgun, false),
            (6, 4, Weapon::Railgun, true),
            (7, 7, Weapon::Rocket, false),
            (1, 8, Weapon::Railgun, true),
            (0, 6, Weapon::Pistol, false),
            (3, 1, Weapon::Rocket, false),
        ];
        let (k, v, w, h) = script[self.feed_step % script.len()];
        self.feed_step += 1;
        self.kill(k, v, w, h, fx);

        let a = self.rng.range(-std::f32::consts::PI, std::f32::consts::PI);
        let me = vec2(self.state.me.x, self.state.me.y);
        fx.push(FxEvent::Hurt {
            from: Some(me + vec2(a.cos(), a.sin()) * 6.0),
            damage: 8 + (tick % 4) * 6,
        });
        let from = self.remote_pos(victim);
        fx.push(FxEvent::Footstep {
            pos: vec3(from.x, 0.0, from.y),
            mine: false,
        });
        if tick % 3 == 1 {
            fx.push(FxEvent::Chat {
                player: 2 + (tick as u32 % 5),
                text: ["nice", "where is everyone", "rockets up", "gg"][tick as usize % 4].into(),
            });
        }
        if tick % 4 == 2 {
            let kinds = [PickupKind::Armor, PickupKind::Health, PickupKind::Weapon(Weapon::Railgun), PickupKind::Ammo];
            fx.push(FxEvent::Pickup {
                player: 1,
                spot: 0,
                kind: kinds[(tick / 4) as usize % kinds.len()],
            });
        }
    }

    fn next_weapon(&mut self, fx: &mut Vec<FxEvent>) {
        let i = ALL_WEAPONS.iter().position(|&w| w == self.weapon).unwrap_or(0);
        self.weapon = ALL_WEAPONS[(i + 1) % ALL_WEAPONS.len()];
        self.state.me.weapon = self.weapon;
        let weapon = self.weapon;
        let snap = self.my_snap();
        snap.weapon = weapon;
        snap.owned |= weapon.bit();
        snap.mag = weapon.spec().magazine;
        snap.reserve = weapon.spec().reserve_pickup;
        fx.push(FxEvent::Switch { weapon });
    }
}

/// The stand-in world: a ceiling and floor gradient and two wall slabs, with
/// both bright and dark areas so HUD contrast can be judged.
fn draw_world(sky: &Texture2D, floor: &Texture2D) {
    let (w, h) = (screen_width(), screen_height());
    let params = |dh: f32| DrawTextureParams {
        dest_size: Some(vec2(w, dh)),
        ..Default::default()
    };
    draw_texture_ex(sky, 0.0, 0.0, WHITE, params(h * 0.5));
    draw_texture_ex(floor, 0.0, h * 0.5, WHITE, params(h * 0.5));
    let wall = Color::new(0.42, 0.40, 0.37, 1.0);
    let wall_dark = Color::new(0.26, 0.25, 0.24, 1.0);
    draw_triangle(vec2(0.0, 0.0), vec2(w * 0.3, h * 0.3), vec2(0.0, h), wall);
    draw_triangle(vec2(w * 0.3, h * 0.3), vec2(w * 0.3, h * 0.7), vec2(0.0, h), wall);
    draw_triangle(vec2(w, 0.0), vec2(w * 0.72, h * 0.34), vec2(w, h), wall_dark);
    draw_triangle(vec2(w * 0.72, h * 0.34), vec2(w * 0.72, h * 0.66), vec2(w, h), wall_dark);
    draw_rectangle(w * 0.3, h * 0.3, w * 0.42, h * 0.4, Color::new(0.33, 0.33, 0.35, 1.0));
}

fn gradient(top: [u8; 3], bottom: [u8; 3]) -> Texture2D {
    let bytes = [top[0], top[1], top[2], 255, bottom[0], bottom[1], bottom[2], 255];
    let t = Texture2D::from_rgba8(1, 2, &bytes);
    t.set_filter(FilterMode::Linear);
    t
}

fn save_png(path: &str) {
    let mut image = get_screen_data();
    // The default framebuffer has no meaningful alpha; make it opaque.
    for px in image.bytes.chunks_exact_mut(4) {
        px[3] = 255;
    }
    image.export_png(path);
    println!("saved {path}");
}

#[macroquad::main(conf)]
async fn main() {
    let mut tdm = has_flag("--tdm");
    let shots_dir = arg_value("--shots");
    let start_scene: u8 = arg_value("--scene").and_then(|s| s.parse().ok()).unwrap_or(1);

    let loading = Instant::now();
    let mut hud = Hud::load().await;
    let fonts = hud.fonts_loaded();
    let mut audio = Audio::load().await;
    println!("loaded in {:.2}s; fonts: hud={} ui={}", loading.elapsed().as_secs_f32(), fonts.0, fonts.1);
    let report = audio.report();
    for source in [SoundSource::File, SoundSource::Fallback, SoundSource::Missing] {
        let names: Vec<&str> = report.iter().filter(|(_, s)| *s == source).map(|(x, _)| x.file()).collect();
        println!("sounds {:?} ({}): {}", source, names.len(), names.join(" "));
    }
    println!("music battle.ogg: {}", if audio.has_music() { "loaded" } else { "missing" });

    let mut settings = Settings::default();
    let sky = gradient([22, 26, 34], [58, 62, 70]);
    let floor = gradient([46, 43, 40], [18, 18, 18]);
    let mut sim = Sim::new(tdm, start_scene);
    let mut sound_cursor = 0usize;
    let mut music_on = true;

    // Fixed-clock capture plan: (file, scene, tdm, stalled, seconds into the scene).
    let plan: Vec<(&str, u8, bool, bool, f32)> = vec![
        ("hud-play-dm", 1, false, false, 4.06),
        ("hud-play-tdm", 1, true, false, 5.06),
        ("hud-spawn-protection", 1, false, false, 0.6),
        ("hud-low-health-reload", 2, false, false, 1.0),
        ("hud-reload-prompt", 2, false, false, 2.3),
        ("hud-dead", 3, false, false, 1.2),
        ("hud-scoreboard-dm", 4, false, false, 0.6),
        ("hud-scoreboard-tdm", 4, true, false, 0.6),
        ("hud-match-over", 5, false, false, 1.0),
        ("hud-match-over-tdm", 5, true, false, 1.0),
        ("hud-warmup-countdown", 6, false, false, 5.6),
        ("hud-warmup-banner", 12, false, false, 1.0),
        ("hud-warmup-running", 12, false, false, 4.5),
        ("hud-warmup-last-ten", 12, false, false, 9.3),
        ("hud-protection-fresh", 13, false, false, 0.3),
        ("hud-protection-draining", 13, false, false, 2.1),
        ("hud-gait-sprint", 14, false, false, 0.6),
        ("hud-gait-slide", 14, false, false, 1.3),
        ("hud-gait-walk", 14, false, false, 2.5),
        ("hud-gait-walk-crouched", 14, false, false, 3.5),
        ("hud-fight-banner", 6, false, false, 8.3),
        ("hud-chat", 7, false, false, 1.7),
        ("hud-stalled", 1, false, true, 2.5),
        ("hud-medal-pop", 8, true, false, 3.1),
        ("hud-medals-netgraph", 8, true, false, 4.45),
        ("hud-medal-godlike", 9, false, false, 0.95),
        ("hud-prone-netgraph-stalled", 9, false, false, 3.4),
        ("hud-ads-crosshair-fading", 10, false, false, 0.75),
        ("hud-ads-aimed-hits", 10, false, false, 2.05),
        ("hud-scope-coming-in", 11, false, false, 0.73),
        ("hud-scope-breath-held", 11, false, false, 2.3),
        ("hud-scope-winded", 11, false, false, 3.2),
    ];
    let tag = arg_value("--tag").unwrap_or_default();
    let only: Vec<String> = arg_value("--only")
        .map(|s| s.split(',').map(str::to_string).collect())
        .unwrap_or_default();
    let plan: Vec<_> = plan
        .into_iter()
        .filter(|p| only.is_empty() || only.iter().any(|w| p.0.contains(w.as_str())))
        .collect();
    let mut net_toggle = false;
    let mut plan_index = 0;
    if let Some(dir) = &shots_dir {
        let _ = std::fs::create_dir_all(dir);
        let (_, scene, t, stalled, _) = plan[0];
        sim = Sim::new(t, scene);
        sim.stalled = stalled;
    }
    let mut draw_times: Vec<f32> = Vec::new();

    loop {
        let fixed = shots_dir.is_some();
        let dt = if fixed { 1.0 / 60.0 } else { get_frame_time().min(0.05) };
        let mut extra = Vec::new();

        if !fixed {
            for (key, scene) in [
                (KeyCode::Key1, 1),
                (KeyCode::Key2, 2),
                (KeyCode::Key3, 3),
                (KeyCode::Key4, 4),
                (KeyCode::Key5, 5),
                (KeyCode::Key6, 6),
                (KeyCode::Key7, 7),
                (KeyCode::Key8, 8),
                (KeyCode::Key9, 9),
                (KeyCode::Key0, 10),
                (KeyCode::Minus, 11),
                (KeyCode::Y, 12),
                (KeyCode::U, 13),
                (KeyCode::I, 14),
            ] {
                if is_key_pressed(key) {
                    sim = Sim::new(tdm, scene);
                    hud = Hud::load().await;
                }
            }
            if is_key_pressed(KeyCode::T) {
                tdm = !tdm;
                sim = Sim::new(tdm, sim.scene);
                hud = Hud::load().await;
            }
            if is_key_pressed(KeyCode::W) {
                sim.next_weapon(&mut extra);
            }
            if is_key_pressed(KeyCode::S) {
                sim.stalled = !sim.stalled;
            }
            if is_key_pressed(KeyCode::P) {
                sim.protected_toggle = !sim.protected_toggle;
            }
            if is_key_pressed(KeyCode::F) {
                settings.show_fps = !settings.show_fps;
            }
            if is_key_pressed(KeyCode::N) {
                net_toggle = !net_toggle;
            }
            if is_key_pressed(KeyCode::M) {
                music_on = !music_on;
                settings.music_volume = if music_on { Settings::default().music_volume } else { 0.0 };
            }
            if is_key_pressed(KeyCode::A) {
                let sfx = ALL_SFX[sound_cursor % ALL_SFX.len()];
                sound_cursor += 1;
                let played = audio.play(sfx, 1.0, &settings, true);
                println!("sound {:<14} {:?} played={played}", sfx.file(), report[sfx.index()].1);
            }
            if is_key_pressed(KeyCode::Escape) {
                break;
            }
        }

        let mut events = sim.step(dt);
        events.extend(extra);
        for event in &events {
            hud.handle(event, &sim.state);
            audio.handle(event, &sim.state, &settings);
        }
        // What session.rs does with `Stats`: medals as they are earned, the
        // summary while the results are up.
        for medal in std::mem::take(&mut sim.medals) {
            hud.medal(medal);
        }
        if sim.state.phase == MatchPhase::Ended {
            hud.set_stats(sim.summary());
        }
        hud.show_net_graph = sim.net_graph != net_toggle;
        hud.update(dt);
        audio.update(dt, &sim.state, &settings);

        clear_background(BLACK);
        set_default_camera();
        draw_world(&sky, &floor);
        let show_scores = sim.scene == 4 || (!fixed && is_key_down(KeyCode::Tab));
        let started = Instant::now();
        hud.draw(&sim.state, &settings, show_scores);
        draw_times.push(started.elapsed().as_secs_f32() * 1000.0);

        if !fixed && is_key_down(KeyCode::H) {
            let help = "1 play  2 low+reload  3 dead  4 scores  5 over  6 warmup  7 chat  8 medals  9 godlike  0 ads  - scope  Y warmup  U protect  I gaits | T tdm  W weapon  S stall  P protect  F stats  N net  A sound  M music";
            draw_rectangle(0.0, screen_height() - 30.0, screen_width(), 30.0, Color::new(0.0, 0.0, 0.0, 0.8));
            draw_text(help, 10.0, screen_height() - 10.0, 18.0, WHITE);
        }

        if let Some(dir) = &shots_dir {
            let (name, _, _, _, at) = plan[plan_index];
            if sim.t >= at {
                save_png(&format!("{dir}/{name}{tag}.png"));
                plan_index += 1;
                if plan_index == plan.len() {
                    break;
                }
                let (_, scene, t, stalled, _) = plan[plan_index];
                sim = Sim::new(t, scene);
                sim.stalled = stalled;
                // A fresh HUD per situation, so one shot's feed and chat do
                // not leak into the next.
                hud = Hud::load().await;
            }
        }
        next_frame().await;
    }

    if !draw_times.is_empty() {
        draw_times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let median = draw_times[draw_times.len() / 2];
        let p99 = draw_times[(draw_times.len() * 99 / 100).min(draw_times.len() - 1)];
        println!("hud.draw cpu: median {median:.3} ms, p99 {p99:.3} ms over {} frames", draw_times.len());
    }
}
