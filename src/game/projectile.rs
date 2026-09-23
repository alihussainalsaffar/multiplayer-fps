//! Thrown frag grenades: an arc under gravity, bounces off walls, floor and
//! ceiling, and a fuse.
//!
//! The server runs this to decide where a grenade explodes; clients run the
//! same function between snapshots so a grenade in flight moves smoothly
//! instead of hopping 30 times a second.

use macroquad::math::{vec3, Vec3};

use super::weapons::aim_dir;
use super::{GRAVITY, WALL_HEIGHT};
use crate::maze::Maze;

/// Seconds from the throw to the bang.
pub const GRENADE_FUSE: f32 = 2.4;
/// Speed out of the hand, tiles per second.
pub const GRENADE_SPEED: f32 = 7.0;
/// Extra upward angle on a throw, so aiming level still lobs it in an arc.
pub const THROW_LIFT: f32 = 0.22;
/// Collision radius: small, but it keeps the grenade visibly off the wall.
pub const GRENADE_RADIUS: f32 = 0.06;
/// Share of speed kept straight back off a surface...
const BOUNCE: f32 = 0.42;
/// ...and along it.
const FRICTION: f32 = 0.72;
/// Below this speed on the floor it stops bouncing and rolls to a halt.
const REST_SPEED: f32 = 0.35;
/// The longest distance moved in one collision sub-step: well under the
/// thinnest wall, so a fast grenade cannot pass through one between checks.
const MAX_SUBSTEP: f32 = 0.05;

pub const GRENADE_SPLASH_RADIUS: f32 = 2.3;
pub const GRENADE_SPLASH_DAMAGE: i32 = 95;
/// How much of their own grenade's blast the thrower takes.
pub const GRENADE_SELF_DAMAGE: f32 = 0.5;
pub const GRENADES_START: u8 = 2;
pub const GRENADES_MAX: u8 = 4;
/// Seconds between throws.
pub const THROW_INTERVAL: f32 = 0.9;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grenade {
    /// World position: x, height, maze y.
    pub pos: Vec3,
    pub vel: Vec3,
    /// Seconds left before it explodes.
    pub fuse: f32,
}

impl Grenade {
    /// Thrown from `eye` along the aim, lobbed a little upward, starting just
    /// in front of the thrower so it does not begin inside them.
    pub fn thrown(eye: Vec3, yaw: f32, pitch: f32) -> Grenade {
        let dir = aim_dir(yaw, (pitch + THROW_LIFT).min(1.4));
        Grenade {
            pos: eye + aim_dir(yaw, pitch) * 0.3,
            vel: dir * GRENADE_SPEED,
            fuse: GRENADE_FUSE,
        }
    }

    /// Advance by `dt`. Returns true if it struck a surface hard enough to
    /// be heard, for the bounce sound.
    pub fn step(&mut self, maze: &Maze, dt: f32) -> bool {
        self.fuse -= dt;
        let travel = self.vel.length() * dt;
        let steps = ((travel / MAX_SUBSTEP).ceil() as usize).clamp(1, 64);
        let h = dt / steps as f32;
        let mut clattered = false;
        for _ in 0..steps {
            clattered |= self.substep(maze, h);
        }
        clattered
    }

    pub fn exploded(&self) -> bool {
        self.fuse <= 0.0
    }

    fn substep(&mut self, maze: &Maze, h: f32) -> bool {
        self.vel.y -= GRAVITY * h;
        let mut clattered = false;

        // Each axis on its own, like player movement: a grenade hitting a wall
        // at an angle bounces off it and keeps sliding along it.
        for axis in 0..3 {
            let mut next = self.pos;
            next[axis] += self.vel[axis] * h;
            if blocked(maze, next) {
                let speed = self.vel[axis].abs();
                self.vel[axis] = -self.vel[axis] * BOUNCE;
                for other in (0..3).filter(|&a| a != axis) {
                    self.vel[other] *= FRICTION;
                }
                clattered |= speed > 1.0;
            } else {
                self.pos = next;
            }
        }

        // Settle on the floor rather than bouncing forever in ever tinier hops.
        let on_floor = self.pos.y <= GRENADE_RADIUS + 1e-3;
        if on_floor && self.vel.y.abs() < REST_SPEED {
            self.vel.y = 0.0;
            self.pos.y = GRENADE_RADIUS;
            let rolling = (1.0 - 3.0 * h).max(0.0);
            self.vel.x *= rolling;
            self.vel.z *= rolling;
        }
        clattered
    }
}

/// Would a grenade centred here overlap a wall, the floor or the ceiling?
pub fn blocked(maze: &Maze, at: Vec3) -> bool {
    if at.y < GRENADE_RADIUS || at.y > WALL_HEIGHT - GRENADE_RADIUS {
        return true;
    }
    [
        (-GRENADE_RADIUS, -GRENADE_RADIUS),
        (GRENADE_RADIUS, -GRENADE_RADIUS),
        (-GRENADE_RADIUS, GRENADE_RADIUS),
        (GRENADE_RADIUS, GRENADE_RADIUS),
    ]
    .iter()
    .any(|(ox, oz)| maze.is_wall((at.x + ox).floor() as i32, (at.z + oz).floor() as i32))
}

/// Splash damage from a grenade at `distance`, falling off linearly to
/// nothing at the edge of the blast.
pub fn grenade_splash(distance: f32) -> i32 {
    if distance >= GRENADE_SPLASH_RADIUS {
        return 0;
    }
    (GRENADE_SPLASH_DAMAGE as f32 * (1.0 - distance / GRENADE_SPLASH_RADIUS)).round() as i32
}

/// Where the world's centre of a grenade's blast is, for effects: lifted off
/// the floor a touch so the flash is not half buried in it.
pub fn blast_center(grenade: &Grenade) -> Vec3 {
    vec3(grenade.pos.x, grenade.pos.y.max(0.15), grenade.pos.z)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::EYE_HEIGHT;

    /// A 9x9 room with the inner 7x7 open.
    fn room() -> Maze {
        let mut maze = Maze::solid(9, 9);
        for y in 1..8 {
            for x in 1..8 {
                maze.set_wall(x, y, false);
            }
        }
        maze
    }

    fn run(maze: &Maze, grenade: &mut Grenade, seconds: f32) {
        let dt = 1.0 / 60.0;
        let mut t = 0.0;
        while t < seconds {
            grenade.step(maze, dt);
            assert!(
                !blocked(maze, grenade.pos),
                "ended a step inside something at {:?}",
                grenade.pos
            );
            t += dt;
        }
    }

    #[test]
    fn a_thrown_grenade_arcs_up_then_comes_to_rest_on_the_floor() {
        let maze = room();
        let mut g = Grenade::thrown(vec3(1.5, EYE_HEIGHT, 4.5), 0.0, 0.0);
        let start_y = g.pos.y;
        let mut highest = start_y;
        for _ in 0..30 {
            g.step(&maze, 1.0 / 60.0);
            highest = highest.max(g.pos.y);
        }
        assert!(highest > start_y, "a level throw should still lob upward");
        run(&maze, &mut g, 3.0);
        assert!(
            (g.pos.y - GRENADE_RADIUS).abs() < 1e-3,
            "resting at {}",
            g.pos.y
        );
        assert!(g.vel.length() < 0.05, "still moving at {}", g.vel.length());
    }

    #[test]
    fn it_bounces_back_off_a_wall() {
        let maze = room();
        // Thrown hard at the east wall from close range.
        let mut g = Grenade {
            pos: vec3(6.5, 0.5, 4.5),
            vel: vec3(8.0, 0.0, 0.0),
            fuse: 5.0,
        };
        let mut heard = false;
        for _ in 0..20 {
            heard |= g.step(&maze, 1.0 / 60.0);
        }
        assert!(
            g.vel.x < 0.0,
            "should be heading back west, vel {:?}",
            g.vel
        );
        assert!(g.pos.x < 8.0 - GRENADE_RADIUS);
        assert!(heard, "a hard hit on a wall makes a sound");
    }

    #[test]
    fn a_very_fast_grenade_never_passes_through_a_wall() {
        let maze = room();
        let mut g = Grenade {
            pos: vec3(4.5, 0.6, 4.5),
            vel: vec3(90.0, 5.0, 70.0),
            fuse: 5.0,
        };
        run(&maze, &mut g, 2.0);
        assert!(g.pos.x > 1.0 && g.pos.x < 8.0 && g.pos.z > 1.0 && g.pos.z < 8.0);
    }

    #[test]
    fn the_fuse_counts_down_to_an_explosion() {
        let maze = room();
        let mut g = Grenade::thrown(vec3(4.5, EYE_HEIGHT, 4.5), 1.0, 0.3);
        let mut t = 0.0;
        while !g.exploded() {
            g.step(&maze, 1.0 / 60.0);
            t += 1.0 / 60.0;
            assert!(t < GRENADE_FUSE + 0.1);
        }
        assert!((t - GRENADE_FUSE).abs() < 0.05);
    }

    #[test]
    fn simulation_is_deterministic() {
        let maze = room();
        let mut a = Grenade::thrown(vec3(2.5, EYE_HEIGHT, 2.5), 0.7, 0.1);
        let mut b = a;
        run(&maze, &mut a, 1.5);
        run(&maze, &mut b, 1.5);
        assert_eq!(a, b);
    }

    #[test]
    fn splash_falls_off_to_nothing() {
        assert_eq!(grenade_splash(0.0), GRENADE_SPLASH_DAMAGE);
        assert!(grenade_splash(1.0) > 0 && grenade_splash(1.0) < GRENADE_SPLASH_DAMAGE);
        assert_eq!(grenade_splash(GRENADE_SPLASH_RADIUS), 0);
    }
}
