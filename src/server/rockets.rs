//! Rockets: real projectiles that fly, hit something, and explode.

use macroquad::math::{vec2, vec3, Vec3};

use crate::game::trace::{clear_line, ray_player_posed, wall_distance, HEAD_RADIUS};
use crate::game::weapons::{aim_dir, splash_damage};
use crate::game::Weapon;
use crate::protocol::{Event, ProjectileKind, RocketSnap};

use super::combat::Cause;
use super::player::Player;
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
            kind: ProjectileKind::Rocket,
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

/// The middle of a player's body in their current pose: what a blast's
/// distance is measured to.
pub(super) fn body_middle(p: &Player) -> Vec3 {
    let height = p.lift + (p.stance.head_center() + HEAD_RADIUS) * 0.5;
    vec3(p.x, height, p.y)
}

impl World {
    pub(super) fn launch_rocket(&mut self, owner: u32, eye: Vec3, yaw: f32, pitch: f32, now: f64) {
        let mut rocket = Rocket {
            id: self.next_projectile_id(),
            owner,
            pos: eye,
            dir: aim_dir(yaw, pitch),
            yaw,
            pitch,
            travelled: 0.0,
            launched: now,
        };
        // The nudge out of the shooter is a real step: point blank at a wall
        // or an enemy, the rocket goes off right there.
        match self.fly(&mut rocket, ROCKET_NUDGE, now) {
            Some(impact) => self.explode(owner, impact, now),
            None => self.rockets.push(rocket),
        }
    }

    /// A fresh id for a rocket or a grenade: one sequence for both, so a
    /// client can key every projectile by id alone.
    pub(super) fn next_projectile_id(&mut self) -> u32 {
        let id = self.next_rocket;
        self.next_rocket += 1;
        id
    }

    /// Nothing in flight survives a match or round restart.
    pub(super) fn clear_projectiles(&mut self) {
        self.rockets.clear();
        self.grenades.clear();
    }

    pub(super) fn update_rockets(&mut self, now: f64, dt: f64) {
        let step = Weapon::Rocket.spec().projectile_speed * dt as f32;
        // Taken out so `fly` and `explode` can borrow the world; the buffer
        // goes back afterwards, so nothing is allocated per tick.
        let mut rockets = std::mem::take(&mut self.rockets);
        rockets.retain_mut(|rocket| match self.fly(rocket, step, now) {
            Some(impact) => {
                self.explode(rocket.owner, impact, now);
                false
            }
            None => true,
        });
        rockets.append(&mut self.rockets);
        self.rockets = rockets;
    }

    /// Move a rocket `length` along its path, stopping at the first wall,
    /// floor, ceiling or body (in its own stance and jump), or where its
    /// range runs out.
    fn fly(&self, rocket: &mut Rocket, length: f32, now: f64) -> Option<Impact> {
        let range = Weapon::Rocket.spec().range;
        let length = length.min(range - rocket.travelled).max(0.0);
        let wall = wall_distance(&self.map.maze, rocket.pos, rocket.dir, length);

        let owner_immune = now - rocket.launched < ROCKET_OWNER_GRACE;
        let body = self
            .players
            .values()
            .filter(|p| p.alive && !(owner_immune && p.id == rocket.owner))
            .filter_map(|p| {
                ray_player_posed(rocket.pos, rocket.dir, p.x, p.y, p.lift, p.stance)
                    .map(|(t, _)| (p.id, t))
            })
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
        let cause = Cause::weapon(Weapon::Rocket, false);
        self.push_explosion(at, now);
        if let Some(victim) = impact.direct {
            self.hurt(owner, victim, spec.damage, cause, now);
        }
        let falloff = |distance| splash_damage(spec, distance);
        self.splash(
            owner,
            at,
            impact.direct,
            cause,
            now,
            falloff,
            spec.self_damage,
        );
    }

    pub(super) fn push_explosion(&mut self, at: Vec3, now: f64) {
        self.events.push(
            Event::Explosion {
                x: at.x,
                y: at.y,
                z: at.z,
            },
            now,
        );
    }

    /// Blast damage from `at` to everyone in reach with open air between them
    /// and it, except `spared` (already hit directly). The owner takes
    /// `self_share` of theirs. Spawn protection and teams are `hurt`'s job.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn splash(
        &mut self,
        owner: u32,
        at: Vec3,
        spared: Option<u32>,
        cause: Cause,
        now: f64,
        falloff: impl Fn(f32) -> i32,
        self_share: f32,
    ) {
        let blast = vec2(at.x, at.z);
        // Fixed-size buffer: no allocation per explosion.
        let mut struck = [(0u32, 0i32); crate::protocol::MAX_PLAYERS];
        let mut count = 0;
        for p in self.players.values() {
            if !p.alive || Some(p.id) == spared || count == struck.len() {
                continue;
            }
            let damage = falloff(at.distance(body_middle(p)));
            if damage <= 0 || !clear_line(&self.map.maze, blast, vec2(p.x, p.y)) {
                continue;
            }
            let damage = if p.id == owner {
                (damage as f32 * self_share).round() as i32
            } else {
                damage
            };
            struck[count] = (p.id, damage);
            count += 1;
        }
        for &(victim, damage) in &struck[..count] {
            self.hurt(owner, victim, damage, cause, now);
        }
    }
}
