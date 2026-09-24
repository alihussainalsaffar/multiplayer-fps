//! Spawning effects: what each kind of hit, blast and emitter throws into
//! the pools. Split from `effects.rs` so the event plumbing stays readable.

use std::f32::consts::TAU;

use macroquad::math::{vec3, Vec3};

use super::{
    explosion_shake, fit_on_face, nearest_surface, Decal, DecalKind, Effects, Explosion, Light,
    Particle, ParticleKind, Tracer,
};
use crate::client::state::ClientState;
use crate::game::weapons::aim_dir;
use crate::game::{PickupKind, Weapon};
use crate::protocol::ProjectileKind;

impl Effects {
    pub(super) fn tracer(&mut self, weapon: Weapon, start: Vec3, end: Vec3, mine: bool) {
        let (speed, length, width, color, trail, linger) = match weapon {
            // A crisp, thin, hot line that hangs for a blink.
            Weapon::Pistol => (120.0, 1.6, 0.012, [1.0, 0.92, 0.7, 1.0], 0.35, 0.12),
            // Short fast streaks, one per round.
            Weapon::Smg => (150.0, 0.8, 0.009, [1.0, 0.75, 0.35, 1.0], 0.0, 0.0),
            // A spray of short pellets.
            _ => (95.0, 0.45, 0.008, [1.0, 0.62, 0.25, 0.9], 0.0, 0.0),
        };
        // One's own tracers are thinner up close so they do not blot out
        // what they are flying at.
        let width = if mine { width * 0.8 } else { width };
        self.tracers.push(Tracer {
            start,
            end,
            age: 0.0,
            weapon,
            speed,
            length,
            width,
            color,
            trail,
            linger,
        });
    }

    pub(super) fn wall_hit(
        &mut self,
        at: Vec3,
        normal: Vec3,
        dir: Vec3,
        weapon: Weapon,
        sparks: bool,
    ) {
        let heavy = weapon == Weapon::Railgun;
        let out = at + normal * 0.01;
        // Sized per weapon and jittered, so a sprayed wall does not look
        // stamped. The shotgun's are the smallest: they land as a cluster.
        let (kind, size, stretch) = match weapon {
            Weapon::Railgun => (DecalKind::Burn, 0.03, 3.2),
            Weapon::Shotgun => (DecalKind::Hole, 0.012, 1.0),
            Weapon::Smg => (DecalKind::Hole, 0.016, 1.0),
            _ => (DecalKind::Hole, 0.019, 1.0),
        };
        let size = size * self.dice.range(0.8, 1.2);
        // The burn lies along the beam as it struck the surface; holes spin
        // at random.
        let angle = if kind == DecalKind::Burn {
            angle_in_plane(normal, dir)
        } else {
            self.dice.range(0.0, TAU)
        };
        let (pos, reach) = fit_on_face(at, normal, size * stretch);
        self.decals.push(Decal {
            pos,
            normal,
            size: reach / stretch,
            stretch,
            angle,
            age: 0.0,
            kind,
        });
        if !sparks {
            return;
        }
        // Sparks glance off: mostly along the reflected ray, spread round the
        // normal so they fan out of the wall.
        let reflected = dir - normal * 2.0 * dir.dot(normal);
        let bias = (reflected * 0.6 + normal * 0.8).normalize_or(normal);
        let count = if heavy { 18 } else { 7 };
        for _ in 0..count {
            let vel =
                self.dice.cone(bias, 0.8) * self.dice.range(1.2, if heavy { 5.0 } else { 3.2 });
            self.particles.push(Particle {
                pos: out,
                vel,
                age: 0.0,
                life: self.dice.range(0.12, 0.35),
                size: (0.012, 0.006),
                color: ([1.0, 0.85, 0.5, 1.0], [1.0, 0.35, 0.05, 0.0]),
                gravity: 6.0,
                drag: 1.5,
                kind: ParticleKind::Spark,
                angle: 0.0,
                spin: 0.0,
            });
        }
        // A quick hot flash at the point of impact...
        self.particles.push(Particle {
            pos: out,
            vel: Vec3::ZERO,
            age: 0.0,
            life: 0.07,
            size: (if heavy { 0.3 } else { 0.1 }, 0.02),
            color: ([1.0, 0.9, 0.7, 1.0], [1.0, 0.5, 0.2, 0.0]),
            gravity: 0.0,
            drag: 0.0,
            kind: ParticleKind::Glow,
            angle: 0.0,
            spin: 0.0,
        });
        // ...and dust knocked off the surface, drifting out and settling.
        for _ in 0..if heavy { 4 } else { 2 } {
            let vel = self.dice.cone(normal, 0.6) * self.dice.range(0.2, 0.6);
            self.particles.push(Particle {
                pos: out,
                vel,
                age: 0.0,
                life: self.dice.range(0.5, 1.0),
                size: (0.03, 0.14),
                color: ([0.55, 0.52, 0.48, 0.45], [0.45, 0.43, 0.4, 0.0]),
                gravity: 0.15,
                drag: 3.0,
                kind: ParticleKind::Smoke,
                angle: self.dice.range(0.0, TAU),
                spin: self.dice.range(-2.0, 2.0),
            });
        }
        if heavy {
            self.lights.push(Light {
                pos: out + normal * 0.2,
                color: vec3(1.0, 0.6, 2.2),
                radius: 2.5,
                age: 0.0,
                life: 0.3,
            });
        }
    }

    /// A shot landing on a body: an energy puff, red-shifted, no gore.
    pub(super) fn player_hit(&mut self, at: Vec3, dir: Vec3, scale: f32) {
        let count = (8.0 * scale) as usize;
        for _ in 0..count {
            let vel = (self.dice.sphere() * 0.8 - dir * 0.6) * self.dice.range(0.6, 1.8);
            self.particles.push(Particle {
                pos: at,
                vel,
                age: 0.0,
                life: self.dice.range(0.2, 0.45),
                size: (0.035 * scale, 0.005),
                color: ([1.0, 0.25, 0.2, 1.0], [0.6, 0.05, 0.1, 0.0]),
                gravity: 2.0,
                drag: 3.0,
                kind: ParticleKind::Glow,
                angle: 0.0,
                spin: 0.0,
            });
        }
        self.particles.push(Particle {
            pos: at,
            vel: Vec3::ZERO,
            age: 0.0,
            life: 0.12,
            size: (0.12 * scale, 0.2 * scale),
            color: ([1.0, 0.45, 0.35, 0.9], [1.0, 0.1, 0.1, 0.0]),
            gravity: 0.0,
            drag: 0.0,
            kind: ParticleKind::Glow,
            angle: 0.0,
            spin: 0.0,
        });
    }

    pub(super) fn fire_particle(&mut self, pos: Vec3, vel: Vec3, size: f32, life: f32) {
        let spin = self.dice.range(-3.0, 3.0);
        let angle = self.dice.range(0.0, TAU);
        self.particles.push(Particle {
            pos,
            vel,
            age: 0.0,
            life,
            size: (size, size * 2.2),
            color: ([1.0, 0.8, 0.45, 1.0], [0.9, 0.2, 0.02, 0.0]),
            gravity: -0.6,
            drag: 2.0,
            kind: ParticleKind::Glow,
            angle,
            spin,
        });
    }

    // ------------------------------------------------------------- blasts

    pub(super) fn explosion(&mut self, pos: Vec3, state: &ClientState) {
        self.explosions.push(Explosion { pos, age: 0.0 });
        self.lights.push(Light {
            pos: pos + Vec3::Y * 0.1,
            color: vec3(3.5, 1.9, 0.7),
            radius: 5.5,
            age: 0.0,
            life: 0.55,
        });
        let distance = (state.me.eye() - pos).length();
        self.add_trauma(explosion_shake(distance));

        // Fire: a ball of glowing blobs flung out and rising.
        for _ in 0..26 {
            let vel = self.dice.sphere() * self.dice.range(0.6, 2.4) + Vec3::Y * 0.3;
            let life = self.dice.range(0.25, 0.55);
            let size = self.dice.range(0.12, 0.26);
            self.fire_particle(pos, vel, size, life);
        }
        // Sparks and hot debris thrown hard, falling back and bouncing.
        for _ in 0..22 {
            let vel = self.dice.sphere() * self.dice.range(2.5, 7.0) + Vec3::Y * 1.5;
            self.particles.push(Particle {
                pos,
                vel,
                age: 0.0,
                life: self.dice.range(0.4, 1.1),
                size: (0.02, 0.008),
                color: ([1.0, 0.85, 0.5, 1.0], [1.0, 0.3, 0.05, 0.0]),
                gravity: 7.0,
                drag: 0.8,
                kind: ParticleKind::Spark,
                angle: 0.0,
                spin: 0.0,
            });
        }
        // Embers that linger on the floor.
        for _ in 0..8 {
            let vel = self.dice.sphere() * self.dice.range(1.0, 3.0) + Vec3::Y * 2.0;
            self.particles.push(Particle {
                pos,
                vel,
                age: 0.0,
                life: self.dice.range(1.2, 2.2),
                size: (0.025, 0.01),
                color: ([1.0, 0.6, 0.2, 1.0], [0.8, 0.15, 0.0, 0.0]),
                gravity: 5.0,
                drag: 1.0,
                kind: ParticleKind::Glow,
                angle: 0.0,
                spin: 0.0,
            });
        }
        // Thick smoke rolling up and out after the flash.
        for _ in 0..12 {
            let vel = self.dice.sphere() * self.dice.range(0.3, 1.1) + Vec3::Y * 0.35;
            self.particles.push(Particle {
                pos: pos + self.dice.sphere() * 0.2,
                vel,
                age: 0.0,
                life: self.dice.range(1.4, 2.4),
                size: (0.2, self.dice.range(0.6, 0.95)),
                color: ([0.3, 0.28, 0.26, 0.5], [0.2, 0.2, 0.2, 0.0]),
                gravity: -0.25,
                drag: 1.6,
                kind: ParticleKind::Smoke,
                angle: self.dice.range(0.0, TAU),
                spin: self.dice.range(-0.8, 0.8),
            });
        }
        // Scorch the nearest surface; an air burst marks the floor below.
        let (at, normal) = nearest_surface(&state.map.maze, pos, 0.8)
            .unwrap_or((vec3(pos.x, 0.0, pos.z), Vec3::Y));
        let (at, size) = fit_on_face(at, normal, self.dice.range(0.34, 0.44));
        self.decals.push(Decal {
            pos: at,
            normal,
            size,
            stretch: 1.0,
            angle: self.dice.range(0.0, TAU),
            age: 0.0,
            kind: DecalKind::Scorch,
        });
    }

    pub(super) fn kill_burst(&mut self, at: Vec3) {
        for _ in 0..18 {
            let vel = self.dice.sphere() * self.dice.range(0.3, 1.2)
                + Vec3::Y * self.dice.range(0.4, 1.4);
            self.particles.push(Particle {
                pos: at + self.dice.sphere() * 0.15,
                vel,
                age: 0.0,
                life: self.dice.range(0.5, 1.1),
                size: (0.04, 0.005),
                color: ([1.0, 0.55, 0.3, 1.0], [0.8, 0.1, 0.3, 0.0]),
                gravity: -0.4,
                drag: 1.8,
                kind: ParticleKind::Glow,
                angle: 0.0,
                spin: 0.0,
            });
        }
    }

    pub(super) fn spawn_burst(&mut self, at: Vec3) {
        // A ring of light that rises off the floor where they appear.
        for i in 0..28 {
            let a = i as f32 / 28.0 * TAU;
            let r = 0.28;
            let pos = at + vec3(a.cos() * r, self.dice.range(0.0, 0.1), a.sin() * r);
            self.particles.push(Particle {
                pos,
                vel: vec3(0.0, self.dice.range(0.8, 1.6), 0.0),
                age: 0.0,
                life: self.dice.range(0.5, 0.8),
                size: (0.04, 0.01),
                color: ([0.6, 0.9, 1.0, 1.0], [0.2, 0.4, 1.0, 0.0]),
                gravity: 0.0,
                drag: 0.5,
                kind: ParticleKind::Glow,
                angle: 0.0,
                spin: 0.0,
            });
        }
        self.lights.push(Light {
            pos: at + Vec3::Y * 0.5,
            color: vec3(0.8, 1.4, 2.4),
            radius: 2.8,
            age: 0.0,
            life: 0.5,
        });
    }

    pub(super) fn pickup_burst(&mut self, at: Vec3, kind: PickupKind) {
        let c = pickup_color(kind);
        for _ in 0..16 {
            let vel = self.dice.sphere() * self.dice.range(0.3, 1.0) + Vec3::Y * 0.8;
            self.particles.push(Particle {
                pos: at,
                vel,
                age: 0.0,
                life: self.dice.range(0.35, 0.7),
                size: (0.03, 0.005),
                color: ([c[0], c[1], c[2], 1.0], [c[0], c[1], c[2], 0.0]),
                gravity: 0.5,
                drag: 2.0,
                kind: ParticleKind::Glow,
                angle: 0.0,
                spin: 0.0,
            });
        }
        self.lights.push(Light {
            pos: at,
            color: vec3(c[0], c[1], c[2]) * 1.5,
            radius: 1.8,
            age: 0.0,
            life: 0.35,
        });
    }

    // ------------------------------------------------------------- emitters

    /// Fire and smoke along each rocket's path since last frame.
    pub(super) fn rocket_trails(&mut self, state: &ClientState) {
        for entry in self.trails.iter_mut() {
            entry.2 = false;
        }
        for rocket in &state.rockets {
            let last = self
                .trails
                .iter()
                .find(|(id, _, _)| *id == rocket.id)
                .map(|&(_, at, _)| at);
            let from = last.unwrap_or(rocket.pos);
            let path = rocket.pos - from;
            if rocket.kind == ProjectileKind::Grenade {
                // A grenade has no motor: only the odd spark off its fuse.
                if path.length() > 0.02 && self.dice.next() < 0.35 {
                    let vel = self.dice.sphere() * 0.4 + Vec3::Y * 0.3;
                    self.particles.push(Particle {
                        pos: rocket.pos,
                        vel,
                        age: 0.0,
                        life: self.dice.range(0.12, 0.25),
                        size: (0.012, 0.003),
                        color: ([1.0, 0.7, 0.3, 1.0], [1.0, 0.3, 0.05, 0.0]),
                        gravity: 2.0,
                        drag: 1.0,
                        kind: ParticleKind::Glow,
                        angle: 0.0,
                        spin: 0.0,
                    });
                }
                match self.trails.iter_mut().find(|(id, _, _)| *id == rocket.id) {
                    Some(entry) => *entry = (rocket.id, rocket.pos, true),
                    None => self.trails.push((rocket.id, rocket.pos, true)),
                }
                continue;
            }
            // One puff every 6 cm of flight, capped per frame for hitches.
            let steps = ((path.length() / 0.06).ceil() as usize).clamp(1, 8);
            let back = -rocket.dir.normalize_or(Vec3::X);
            for step in 0..steps {
                let at = from + path * ((step + 1) as f32 / steps as f32) + back * 0.12;
                let vel = back * self.dice.range(0.3, 0.9) + self.dice.sphere() * 0.25;
                let size = self.dice.range(0.04, 0.07);
                let life = self.dice.range(0.1, 0.22);
                self.fire_particle(at, vel, size, life);
                if step % 2 == 0 {
                    let vel = self.dice.sphere() * 0.15 + Vec3::Y * 0.05;
                    self.particles.push(Particle {
                        pos: at,
                        vel,
                        age: 0.0,
                        life: self.dice.range(0.7, 1.2),
                        size: (0.05, 0.28),
                        color: ([0.62, 0.6, 0.58, 0.42], [0.4, 0.4, 0.4, 0.0]),
                        gravity: -0.1,
                        drag: 1.5,
                        kind: ParticleKind::Smoke,
                        angle: self.dice.range(0.0, TAU),
                        spin: self.dice.range(-1.0, 1.0),
                    });
                }
            }
            match self.trails.iter_mut().find(|(id, _, _)| *id == rocket.id) {
                Some(entry) => *entry = (rocket.id, rocket.pos, true),
                None => self.trails.push((rocket.id, rocket.pos, true)),
            }
        }
        self.trails.retain(|entry| entry.2);
    }

    /// Flames on braziers and sparkles on pickups near the camera. Rate-based
    /// on a shared clock, so the cost does not depend on the frame rate.
    pub(super) fn ambient_emitters(&mut self, dt: f32, state: &ClientState) {
        const RATE: f32 = 1.0 / 30.0;
        self.ambient += dt;
        let mut ticks = 0;
        while self.ambient >= RATE && ticks < 4 {
            self.ambient -= RATE;
            ticks += 1;
        }
        if ticks == 0 {
            return;
        }
        self.ambient = self.ambient.min(RATE);
        // Leave room for gunfire: decoration never takes the last slots.
        if self.particles.free() < 120 {
            return;
        }
        let eye = state.me.eye();
        for _ in 0..ticks {
            for prop in &state.map.props {
                if prop.kind != "brazier" {
                    continue;
                }
                let at = vec3(prop.x, 0.17, prop.y);
                if (at - eye).length_squared() > 12.0 * 12.0 {
                    continue;
                }
                let jitter = vec3(
                    self.dice.range(-0.08, 0.08),
                    0.0,
                    self.dice.range(-0.08, 0.08),
                );
                let vel = vec3(
                    self.dice.range(-0.1, 0.1),
                    self.dice.range(0.5, 0.9),
                    self.dice.range(-0.1, 0.1),
                );
                let size = self.dice.range(0.07, 0.12);
                let life = self.dice.range(0.35, 0.6);
                self.fire_particle(at + jitter, vel, size, life);
            }
            self.slide_dust(state);
            for (spot, &up) in state.map.pickups.iter().zip(&state.pickups) {
                if !up || self.dice.next() > 0.25 {
                    continue;
                }
                let (x, y) = spot.position();
                let at = vec3(x, 0.05, y);
                if (at - eye).length_squared() > 9.0 * 9.0 {
                    continue;
                }
                let c = pickup_color(spot.kind);
                let a = self.dice.range(0.0, TAU);
                let r = self.dice.range(0.1, 0.25);
                self.particles.push(Particle {
                    pos: at + vec3(a.cos() * r, 0.0, a.sin() * r),
                    vel: vec3(0.0, self.dice.range(0.25, 0.5), 0.0),
                    age: 0.0,
                    life: self.dice.range(0.8, 1.3),
                    size: (0.018, 0.004),
                    color: ([c[0], c[1], c[2], 0.9], [c[0], c[1], c[2], 0.0]),
                    gravity: 0.0,
                    drag: 0.2,
                    kind: ParticleKind::Glow,
                    angle: 0.0,
                    spin: 0.0,
                });
            }
        }
    }
}

/// Dust thrown up by a sliding player, per emitter tick: this player's
/// (while the slide is strong enough to raise any) and everyone else's in
/// reach.
const DUST_REACH: f32 = 14.0;

impl Effects {
    fn slide_dust(&mut self, state: &ClientState) {
        let me = &state.me;
        if me.alive && me.slide > 0.08 {
            // One's own feet are out in front and low, under the view: throw
            // the dust ahead and out to the sides so it rises into the
            // bottom of the screen, carried along with the slide a while.
            let forward = aim_dir(me.yaw, 0.0);
            let side = vec3(-forward.z, 0.0, forward.x);
            let strength = me.slide.min(1.0);
            for k in 0..2 {
                let out = if k == 0 { -1.0 } else { 1.0 };
                let at = vec3(me.x, 0.02, me.y)
                    + forward * self.dice.range(0.55, 0.8)
                    + side * out * self.dice.range(0.05, 0.2);
                let vel = forward * self.dice.range(1.5, 3.5) * strength
                    + side * out * self.dice.range(0.2, 0.7)
                    + Vec3::Y * self.dice.range(0.15, 0.45);
                self.dust(at, vel, 0.05, 0.22, 0.30 * strength);
            }
        }
        let eye = me.eye();
        for r in &state.remotes {
            let slide = r.anim.slide;
            if slide < 0.25 || !r.snap.alive() {
                continue;
            }
            let feet = vec3(r.x, 0.02, r.y);
            if (feet - eye).length_squared() > DUST_REACH * DUST_REACH {
                continue;
            }
            let forward = aim_dir(r.yaw, 0.0);
            let side = vec3(-forward.z, 0.0, forward.x);
            // Off the leading heel and the hip it rides on.
            let at = feet + forward * self.dice.range(-0.05, 0.3) + side * self.dice.range(-0.1, 0.1);
            let vel = forward * self.dice.range(0.3, 1.2)
                + side * self.dice.range(-0.5, 0.5)
                + Vec3::Y * self.dice.range(0.2, 0.5);
            self.dust(at, vel, 0.06, 0.26, 0.38 * slide);
        }
    }

    /// One puff of floor dust.
    fn dust(&mut self, at: Vec3, vel: Vec3, size: f32, grow: f32, alpha: f32) {
        let shade = self.dice.range(0.9, 1.1);
        let (r, g, b) = (0.62 * shade, 0.57 * shade, 0.5 * shade);
        self.particles.push(Particle {
            pos: at,
            vel,
            age: 0.0,
            life: self.dice.range(0.45, 0.8),
            size: (size, grow),
            color: ([r, g, b, alpha], [r, g, b, 0.0]),
            gravity: 0.25,
            drag: 3.0,
            kind: ParticleKind::Smoke,
            angle: self.dice.range(0.0, TAU),
            spin: self.dice.range(-1.5, 1.5),
        });
    }
}

/// The angle, within a surface, of a ray's direction projected onto it -
/// measured in the same in-plane basis `render::batch::flat` lays quads in.
pub fn angle_in_plane(normal: Vec3, dir: Vec3) -> f32 {
    let helper = if normal.y.abs() > 0.9 {
        Vec3::X
    } else {
        Vec3::Y
    };
    let t = normal.cross(helper).normalize();
    let b = normal.cross(t);
    dir.dot(b).atan2(dir.dot(t))
}

/// A tiny xorshift for effect jitter. Its own field (not methods on
/// `Effects`) so a roll can happen while a pool is borrowed for a push.
pub(super) struct Dice(pub(super) u64);

impl Dice {
    pub(super) fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 40) as f32 / (1u64 << 24) as f32
    }

    pub(super) fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.next()
    }

    /// A random unit vector.
    pub(super) fn sphere(&mut self) -> Vec3 {
        let z = self.range(-1.0, 1.0);
        let a = self.range(0.0, TAU);
        let r = (1.0 - z * z).max(0.0).sqrt();
        vec3(r * a.cos(), z, r * a.sin())
    }

    /// A random direction within `spread` (0 = exact, 1 = hemisphere) of `axis`.
    pub(super) fn cone(&mut self, axis: Vec3, spread: f32) -> Vec3 {
        (axis + self.sphere() * spread).normalize_or(axis)
    }
}

/// The colour code of each pickup kind, shared by its glow and its sparkles.
pub fn pickup_color(kind: PickupKind) -> [f32; 3] {
    match kind {
        PickupKind::Health => [0.3, 1.0, 0.4],
        PickupKind::MegaHealth => [0.3, 0.75, 1.0],
        PickupKind::Armor => [1.0, 0.85, 0.25],
        PickupKind::Ammo => [0.85, 0.88, 0.92],
        PickupKind::Weapon(_) => [1.0, 0.55, 0.15],
    }
}
