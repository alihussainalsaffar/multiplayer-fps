//! Everything transient the world shows: tracers, rail beams, impacts,
//! explosions, particles, muzzle flashes, light pops and camera shake.
//!
//! This module only simulates. It turns `FxEvent`s into short-lived records
//! and ages them; the renderer reads the records and draws them. Every list
//! is allocated once at a fixed cap (see [`pool`]), so a busy firefight costs
//! the same memory as a quiet corridor and never allocates mid-game.

mod pool;
mod records;
mod shots;
mod spawn;

use std::f32::consts::TAU;

use macroquad::math::{vec3, Vec3};

use crate::client::render::muzzle_point;
use crate::client::state::{ClientState, FxEvent};
use crate::game::trace::Target;
use crate::game::weapons::pellet_directions;
use crate::game::Weapon;

pub use pool::{Aging, Capped, Ring};
pub use records::*;
pub use shots::{
    explosion_shake, fit_on_face, nearest_surface, remote_aimed_muzzle, remote_muzzle, surface_normal,
    trace_pellet,
    PelletEnd,
};
use spawn::Dice;
pub use spawn::{angle_in_plane, pickup_color};

/// Live particle cap. The spec budget is 600; the renderer draws each as one
/// quad, so this is at most 2400 vertices.
pub const MAX_PARTICLES: usize = 600;
const MAX_TRACERS: usize = 96;
const MAX_BEAMS: usize = 8;
const MAX_EXPLOSIONS: usize = 8;
const MAX_LIGHTS: usize = 16;
const MAX_FLASHES: usize = 24;
const MAX_TRAILS: usize = 16;

pub struct Effects {
    pub particles: Capped<Particle>,
    pub tracers: Capped<Tracer>,
    pub beams: Capped<Beam>,
    pub explosions: Capped<Explosion>,
    pub lights: Capped<Light>,
    /// Oldest first; all share one lifetime, so they expire from the front.
    pub decals: Ring<Decal>,
    pub flashes: Capped<MuzzleFlash>,
    /// Last drawn position of each rocket, so its trail is laid evenly along
    /// the path whatever the frame rate.
    trails: Capped<(u32, Vec3, bool)>,
    /// 0..1, spikes on explosions and hits, decays linearly.
    trauma: f32,
    dice: Dice,
    /// Time accumulator for ambient emitters (braziers, pickup sparkles).
    ambient: f32,
    /// Shot targets, reused between shots.
    scratch: Vec<Target>,
}

impl Default for Effects {
    fn default() -> Effects {
        Effects::new()
    }
}

/// Trauma lost per second: a full-strength shake settles in under a second.
const TRAUMA_DECAY: f32 = 1.3;

impl Effects {
    pub fn new() -> Effects {
        Effects {
            particles: Capped::new(MAX_PARTICLES),
            tracers: Capped::new(MAX_TRACERS),
            beams: Capped::new(MAX_BEAMS),
            explosions: Capped::new(MAX_EXPLOSIONS),
            lights: Capped::new(MAX_LIGHTS),
            decals: Ring::new(MAX_DECALS),
            flashes: Capped::new(MAX_FLASHES),
            trails: Capped::new(MAX_TRAILS),
            trauma: 0.0,
            dice: Dice(0x2545_F491_4F6C_DD1D),
            ambient: 0.0,
            scratch: Vec::with_capacity(32),
        }
    }

    /// Current camera shake amplitude, 0..1. Squared trauma, so small knocks
    /// stay subtle and only big hits really throw the view.
    pub fn shake(&self) -> f32 {
        (self.trauma * self.trauma).clamp(0.0, 1.0)
    }

    /// Live particles, for diagnostics.
    pub fn particle_count(&self) -> usize {
        self.particles.len()
    }

    pub fn handle(&mut self, event: &FxEvent, state: &ClientState) {
        match event {
            FxEvent::Shot { shot, mine } => self.shot(shot, *mine, state),
            FxEvent::Explosion { pos } => self.explosion(*pos, state),
            FxEvent::Hurt { damage, .. } => {
                self.add_trauma(0.28 + (*damage as f32 / 160.0).min(0.35));
            }
            FxEvent::Kill { victim, .. } => {
                if let Some(at) = state.position_of(*victim) {
                    if *victim != state.my_id {
                        self.kill_burst(vec3(at.x, 0.45, at.y));
                    }
                }
            }
            FxEvent::Spawn { player, x, y } => {
                if *player != state.my_id {
                    self.spawn_burst(vec3(*x, 0.0, *y));
                }
            }
            FxEvent::Pickup { spot, kind, .. } => {
                if let Some(p) = state.map.pickups.get(*spot as usize) {
                    let (x, y) = p.position();
                    self.pickup_burst(vec3(x, 0.35, y), *kind);
                }
            }
            _ => {}
        }
    }

    pub fn update(&mut self, dt: f32, state: &ClientState) {
        let dt = dt.clamp(0.0, 0.1);
        self.particles.advance(dt);
        self.tracers.advance(dt);
        self.beams.advance(dt);
        self.explosions.advance(dt);
        self.lights.advance(dt);
        for decal in self.decals.iter_mut() {
            decal.age += dt;
        }
        self.decals.expire(|d| d.age >= DECAL_LIFE);
        self.flashes.advance(dt);
        self.trauma = (self.trauma - TRAUMA_DECAY * dt).max(0.0);
        self.rocket_trails(state);
        self.ambient_emitters(dt, state);
    }

    fn add_trauma(&mut self, amount: f32) {
        self.trauma = (self.trauma + amount).min(1.0);
    }

    // ------------------------------------------------------------- shots

    fn shot(&mut self, shot: &crate::protocol::Shot, mine: bool, state: &ClientState) {
        let weapon = shot.weapon;
        let spec = weapon.spec();
        let origin = vec3(shot.origin.0, shot.origin.1, shot.origin.2);
        let start = if mine {
            muzzle_point(&state.me)
        } else {
            if shot.aimed {
                remote_aimed_muzzle(origin, shot.yaw, shot.pitch)
            } else {
                remote_muzzle(origin, shot.yaw, shot.pitch)
            }
        };

        if !mine {
            self.flashes.push(MuzzleFlash {
                shooter: shot.shooter,
                weapon,
                age: 0.0,
            });
        }
        let (flash_color, flash_radius) = match weapon {
            Weapon::Railgun => (vec3(0.9, 0.55, 1.9), 3.0),
            Weapon::Shotgun => (vec3(2.6, 1.6, 0.7), 3.4),
            Weapon::Rocket => (vec3(2.4, 1.2, 0.4), 3.0),
            _ => (vec3(2.2, 1.5, 0.7), 2.6),
        };
        self.lights.push(Light {
            pos: start,
            color: flash_color,
            radius: flash_radius,
            age: 0.0,
            life: 0.09,
        });
        if mine {
            self.add_trauma(match weapon {
                Weapon::Shotgun => 0.22,
                Weapon::Railgun => 0.2,
                Weapon::Rocket => 0.18,
                _ => 0.0,
            });
        }

        // A puff of gun smoke at the muzzle. The viewmodel's own is kept
        // small: it sits right in front of the camera.
        let puffs = match weapon {
            Weapon::Shotgun | Weapon::Rocket => 3,
            Weapon::Railgun => 2,
            _ => 1,
        };
        let aim = crate::game::weapons::aim_dir(shot.yaw, shot.pitch);
        // One's own puff starts a little way out, or it would sit between the
        // camera and the gun and grey it out.
        let (lead, size, alpha) = if mine {
            (0.35, 0.04, 0.1)
        } else {
            (0.03, 0.08, 0.22)
        };
        for _ in 0..puffs {
            let vel = aim * self.dice.range(0.3, 0.9) + self.dice.sphere() * 0.12 + Vec3::Y * 0.1;
            self.particles.push(Particle {
                pos: start + aim * lead,
                vel,
                age: 0.0,
                life: self.dice.range(0.5, 0.9),
                size: (size, size * 5.0),
                color: ([0.75, 0.75, 0.78, alpha], [0.5, 0.5, 0.52, 0.0]),
                gravity: -0.15,
                drag: 2.5,
                kind: ParticleKind::Smoke,
                angle: self.dice.range(0.0, TAU),
                spin: self.dice.range(-1.0, 1.0),
            });
        }
        if weapon == Weapon::Rocket {
            // The projectile is the effect; the backblast is enough here.
            for _ in 0..6 {
                let vel = -aim * self.dice.range(0.5, 1.5) + self.dice.sphere() * 0.4;
                self.fire_particle(start, vel, 0.05, 0.18);
            }
            return;
        }

        let mut targets = std::mem::take(&mut self.scratch);
        fill_targets(&mut targets, state, shot.shooter);
        let pellets = pellet_directions(weapon, shot.yaw, shot.pitch, shot.seed, shot.aimed);
        let count = pellets.len();
        for (index, dir) in pellets.into_iter().enumerate() {
            let end = trace_pellet(
                &state.map.maze,
                origin,
                dir,
                spec.range,
                targets.iter().copied(),
                spec.pierce,
            );
            if weapon == Weapon::Railgun {
                self.beams.push(Beam {
                    start,
                    end: end.end,
                    age: 0.0,
                    life: 0.55,
                    phase: self.dice.range(0.0, TAU),
                });
                if let Some((_, at)) = end.victim {
                    self.player_hit(at, dir, 2.0);
                }
            } else {
                self.tracer(weapon, start, end.end, mine);
                if let Some((id, at)) = end.victim {
                    if id != state.my_id {
                        self.player_hit(at, dir, 1.0);
                    }
                }
            }
            // Only the world is marked: a pellet that stopped on a body has
            // no surface.
            if let Some(normal) = end.surface {
                // A full shotgun blast would drown the pool in sparks: every
                // pellet marks the wall, but only some throw a full burst.
                let sparks = count <= 2 || index % 2 == 0;
                self.wall_hit(end.end, normal, dir, weapon, sparks);
            }
        }
        self.scratch = targets;
    }
}

/// Everyone a shot could visually stop on: all remotes and this player,
/// minus the shooter. Fills a reused buffer.
fn fill_targets(targets: &mut Vec<Target>, state: &ClientState, shooter: u32) {
    targets.clear();
    targets.extend(
        state
            .remotes
            .iter()
            .filter(|r| r.snap.id != shooter && r.snap.alive())
            .map(|r| Target {
                id: r.snap.id,
                x: r.x,
                y: r.y,
                lift: r.snap.lift,
                stance: r.snap.stance,
                yaw: r.yaw,
            }),
    );
    let me = &state.me;
    if shooter != state.my_id && me.alive {
        targets.push(Target {
            id: state.my_id,
            x: me.x,
            y: me.y,
            lift: me.lift,
            stance: me.stance,
            yaw: me.yaw,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::state::ClientState;
    use crate::game::{GameMode, Map};
    use crate::protocol::Shot;

    fn state() -> ClientState {
        let mut state = ClientState::new(1, GameMode::Deathmatch, Map::generated(1));
        state.me.alive = true;
        state
    }

    #[test]
    fn a_long_firefight_stays_inside_the_particle_cap() {
        let state = state();
        let mut fx = Effects::new();
        let capacity = fx.particles.capacity();
        for i in 0..400u64 {
            let shot = Shot {
                shooter: 2,
                weapon: [Weapon::Shotgun, Weapon::Railgun, Weapon::Smg][i as usize % 3],
                seed: i + 1,
                origin: (1.5, 0.64, 1.5),
                yaw: i as f32 * 0.37,
                pitch: -0.1,
                aimed: false,
                mounted: false,
            };
            fx.handle(&FxEvent::Shot { shot, mine: false }, &state);
            if i % 10 == 0 {
                fx.handle(
                    &FxEvent::Explosion {
                        pos: vec3(1.5, 0.3, 1.5),
                    },
                    &state,
                );
            }
            fx.update(1.0 / 144.0, &state);
            assert!(fx.particles.len() <= MAX_PARTICLES);
        }
        assert_eq!(fx.particles.capacity(), capacity, "the pool reallocated");
        // And it all drains away once the shooting stops.
        for _ in 0..600 {
            fx.update(1.0 / 60.0, &state);
        }
        assert_eq!(fx.tracers.len(), 0);
        assert_eq!(fx.beams.len(), 0);
        assert_eq!(fx.explosions.len(), 0);
    }

    #[test]
    fn a_near_explosion_shakes_harder_than_a_far_one() {
        let mut state = state();
        state.me.x = 1.5;
        state.me.y = 1.5;
        let near = {
            let mut fx = Effects::new();
            fx.handle(
                &FxEvent::Explosion {
                    pos: vec3(2.0, 0.3, 1.5),
                },
                &state,
            );
            fx.shake()
        };
        let far = {
            let mut fx = Effects::new();
            fx.handle(
                &FxEvent::Explosion {
                    pos: vec3(8.0, 0.3, 1.5),
                },
                &state,
            );
            fx.shake()
        };
        assert!(near > far && near > 0.3, "near {near} far {far}");
        let mut fx = Effects::new();
        fx.handle(
            &FxEvent::Explosion {
                pos: vec3(40.0, 0.3, 40.0),
            },
            &state,
        );
        assert_eq!(fx.shake(), 0.0);
        // Shake settles by itself.
        let mut fx = Effects::new();
        fx.handle(
            &FxEvent::Hurt {
                from: None,
                damage: 30,
            },
            &state,
        );
        assert!(fx.shake() > 0.0);
        for _ in 0..120 {
            fx.update(1.0 / 60.0, &state);
        }
        assert_eq!(fx.shake(), 0.0);
    }

    #[test]
    fn a_slide_kicks_up_dust_and_a_run_does_not() {
        use crate::client::state::RemotePlayer;
        use crate::protocol::{PlayerSnap, FLAG_ALIVE};
        use crate::rig::AnimState;
        let dust = |state: &ClientState| {
            let mut fx = Effects::new();
            for _ in 0..30 {
                fx.update(1.0 / 60.0, state);
            }
            fx.particles
                .iter()
                .filter(|p| p.kind == ParticleKind::Smoke && p.pos.y < 0.5)
                .count()
        };
        let mut state = state();
        state.map.props.clear();
        state.pickups.iter_mut().for_each(|p| *p = false);
        state.me.speed = 1.0;
        assert_eq!(dust(&state), 0, "running raises no dust");
        state.me.slide = 0.9;
        assert!(dust(&state) >= 10, "one's own slide raises dust");
        state.me.slide = 0.0;
        // Someone else sliding nearby.
        let snap = PlayerSnap {
            id: 2,
            name: "slider".into(),
            x: state.me.x + 2.0,
            y: state.me.y,
            yaw: 0.0,
            pitch: 0.0,
            health: 100,
            armor: 0,
            frags: 0,
            deaths: 0,
            weapon: Weapon::Smg,
            mag: 10,
            reserve: 10,
            owned: 1,
            skin: 1,
            team: crate::game::Team::None,
            flags: FLAG_ALIVE,
            ping: 0,
            stance: crate::game::Stance::Crouch,
            lift: 0.0,
            grenades: 0,
        };
        state.remotes.push(RemotePlayer {
            x: snap.x,
            y: snap.y,
            yaw: 0.0,
            pitch: 0.0,
            snap,
            anim: AnimState {
                slide: 1.0,
                crouch: 1.0,
                ..AnimState::default()
            },
        });
        let near = dust(&state);
        assert!(near >= 5, "a remote slide raises dust ({near})");
        // Their dust is at their feet.
        let mut fx = Effects::new();
        for _ in 0..10 {
            fx.update(1.0 / 60.0, &state);
        }
        for p in fx.particles.iter() {
            let d = vec3(p.pos.x - state.me.x - 2.0, 0.0, p.pos.z - state.me.y).length();
            assert!(d < 0.8, "dust {d} from the slider");
        }
    }

    #[test]
    fn tracers_race_ahead_and_land() {
        let tracer = Tracer {
            start: Vec3::ZERO,
            end: vec3(10.0, 0.0, 0.0),
            age: 0.02,
            weapon: Weapon::Pistol,
            speed: 100.0,
            length: 1.0,
            width: 0.01,
            color: [1.0; 4],
            trail: 0.0,
            linger: 0.0,
        };
        let (tail, head) = tracer.streak().unwrap();
        assert!((head.x - 2.0).abs() < 1e-4 && (tail.x - 1.0).abs() < 1e-4);
        let landed = Tracer { age: 0.2, ..tracer };
        assert!(landed.streak().is_none());
        let mut done = tracer;
        assert!(!done.advance(1.0), "a landed tracer expires");
    }

    #[test]
    fn a_railgun_shot_makes_a_beam_and_a_pistol_a_tracer() {
        let state = state();
        let mut fx = Effects::new();
        let shot = |weapon| Shot {
            shooter: 2,
            weapon,
            seed: 7,
            origin: (1.5, 0.64, 1.5),
            yaw: 0.0,
            pitch: 0.0,
            aimed: false,
            mounted: false,
        };
        fx.handle(
            &FxEvent::Shot {
                shot: shot(Weapon::Railgun),
                mine: false,
            },
            &state,
        );
        assert_eq!(fx.beams.len(), 1);
        assert_eq!(fx.tracers.len(), 0);
        fx.handle(
            &FxEvent::Shot {
                shot: shot(Weapon::Pistol),
                mine: false,
            },
            &state,
        );
        assert_eq!(fx.tracers.len(), 1);
        fx.handle(
            &FxEvent::Shot {
                shot: shot(Weapon::Shotgun),
                mine: false,
            },
            &state,
        );
        assert_eq!(
            fx.tracers.len(),
            1 + Weapon::Shotgun.spec().pellets as usize
        );
        fx.handle(
            &FxEvent::Shot {
                shot: shot(Weapon::Rocket),
                mine: false,
            },
            &state,
        );
        assert_eq!(
            fx.beams.len() + fx.tracers.len(),
            2 + Weapon::Shotgun.spec().pellets as usize
        );
        assert_eq!(fx.flashes.len(), 4, "one muzzle flash per remote shot");
    }
}
