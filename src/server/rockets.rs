//! Rockets: real projectiles that fly, hit something, and explode.

use macroquad::math::{vec2, vec3, Vec3};

use crate::game::trace::{clear_line, ray_player, wall_distance};
use crate::game::weapons::{aim_dir, splash_damage};
use crate::game::{Weapon, PLAYER_HEIGHT};
use crate::protocol::{Event, RocketSnap};

use super::world::World;
use super::{ROCKET_NUDGE, ROCKET_OWNER_GRACE};

/// The blast is pulled back this far from the surface it struck, so the
/// point used for splash line-of-sight is in the open cell, not the wall.
const SURFACE_BACKOFF: f32 = 0.02;

pub(crate) struct Rocket {
    pub id: u32,
    pub owner: u32,
    pub pos: Vec3,
    pub dir: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub travelled: f32,
    pub launched: f64,
}

impl Rocket {
    pub fn snap(&self) -> RocketSnap {
        RocketSnap {
            id: self.id,
            x: self.pos.x,
            y: self.pos.y,
            z: self.pos.z,
            yaw: self.yaw,
            pitch: self.pitch,
            owner: self.owner,
        }
    }
}

/// Where a rocket went off, and whom it struck directly, if anyone.
struct Impact {
    at: Vec3,
    direct: Option<u32>,
}

impl World {
    pub(super) fn launch_rocket(&mut self, owner: u32, eye: Vec3, yaw: f32, pitch: f32, now: f64) {
        let mut rocket = Rocket {
            id: self.next_rocket,
            owner,
            pos: eye,
            dir: aim_dir(yaw, pitch),
            yaw,
            pitch,
            travelled: 0.0,
            launched: now,
        };
        self.next_rocket += 1;
        // The nudge out of the shooter is a real step: point blank at a wall
        // or an enemy, the rocket goes off right there.
        match self.fly(&mut rocket, ROCKET_NUDGE, now) {
            Some(impact) => self.explode(owner, impact, now),
            None => self.rockets.push(rocket),
        }
    }

    pub(super) fn update_rockets(&mut self, now: f64, dt: f64) {
        let step = Weapon::Rocket.spec().projectile_speed * dt as f32;
        let mut flying = Vec::new();
        for mut rocket in std::mem::take(&mut self.rockets) {
            match self.fly(&mut rocket, step, now) {
                Some(impact) => self.explode(rocket.owner, impact, now),
                None => flying.push(rocket),
            }
        }
        self.rockets.append(&mut flying);
    }

    /// Move a rocket `length` along its path, stopping at the first wall,
    /// floor, ceiling or body, or where its range runs out.
    fn fly(&self, rocket: &mut Rocket, length: f32, now: f64) -> Option<Impact> {
        let range = Weapon::Rocket.spec().range;
        let length = length.min(range - rocket.travelled).max(0.0);
        let wall = wall_distance(&self.map.maze, rocket.pos, rocket.dir, length);

        let owner_immune = now - rocket.launched < ROCKET_OWNER_GRACE;
        let body = self
            .players
            .values()
            .filter(|p| p.alive && !(owner_immune && p.id == rocket.owner))
            .filter_map(|p| ray_player(rocket.pos, rocket.dir, p.x, p.y).map(|(t, _)| (p.id, t)))
            .filter(|&(_, t)| t <= wall)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((id, t)) = body {
            return Some(Impact {
                at: rocket.pos + rocket.dir * t,
                direct: Some(id),
            });
        }
        if wall < length {
            return Some(Impact {
                at: rocket.pos + rocket.dir * (wall - SURFACE_BACKOFF).max(0.0),
                direct: None,
            });
        }
        rocket.pos += rocket.dir * length;
        rocket.travelled += length;
        // Out of range: it goes off in the air.
        (rocket.travelled >= range - 1e-4).then_some(Impact {
            at: rocket.pos,
            direct: None,
        })
    }

    /// Direct damage to whoever was struck, then splash to everyone else in
    /// the radius who has open air between them and the blast.
    fn explode(&mut self, owner: u32, impact: Impact, now: f64) {
        let spec = Weapon::Rocket.spec();
        let at = impact.at;
        self.events.push(
            Event::Explosion {
                x: at.x,
                y: at.y,
                z: at.z,
            },
            now,
        );

        let blast = vec2(at.x, at.z);
        let splashed: Vec<(u32, i32)> = self
            .players
            .values()
            .filter(|p| p.alive && Some(p.id) != impact.direct)
            .filter_map(|p| {
                let centre = vec3(p.x, PLAYER_HEIGHT * 0.5, p.y);
                let damage = splash_damage(spec, at.distance(centre));
                if damage <= 0 || !clear_line(&self.map.maze, blast, vec2(p.x, p.y)) {
                    return None;
                }
                let damage = if p.id == owner {
                    (damage as f32 * spec.self_damage).round() as i32
                } else {
                    damage
                };
                Some((p.id, damage))
            })
            .collect();

        if let Some(victim) = impact.direct {
            self.hurt(owner, victim, spec.damage, Weapon::Rocket, false, now);
        }
        for (victim, damage) in splashed {
            self.hurt(owner, victim, damage, Weapon::Rocket, false, now);
        }
    }
}
