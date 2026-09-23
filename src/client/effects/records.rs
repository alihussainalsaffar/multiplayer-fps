//! The effect records: plain data the simulation ages and the renderer
//! draws. Each knows how to advance itself and when it is finished.

use macroquad::math::Vec3;

use super::pool::Aging;
use crate::game::Weapon;

/// How a particle is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticleKind {
    /// Additive soft dot: fire, embers, energy.
    Glow,
    /// Additive streak stretched along the velocity: sparks.
    Spark,
    /// Alpha-blended soft puff: smoke and dust.
    Smoke,
}

#[derive(Debug, Clone, Copy)]
pub struct Particle {
    pub pos: Vec3,
    pub vel: Vec3,
    pub age: f32,
    pub life: f32,
    pub size: (f32, f32),
    /// Start and end colour, linear RGBA. Additive kinds scale RGB by A.
    pub color: ([f32; 4], [f32; 4]),
    /// Downward acceleration; negative rises (hot smoke).
    pub gravity: f32,
    /// Fraction of velocity lost per second, roughly.
    pub drag: f32,
    pub kind: ParticleKind,
    /// Billboard rotation, radians, and its rate.
    pub angle: f32,
    pub spin: f32,
}

impl Particle {
    /// 0 at birth, 1 at death.
    pub fn t(&self) -> f32 {
        (self.age / self.life).clamp(0.0, 1.0)
    }

    pub fn current_size(&self) -> f32 {
        let t = self.t();
        self.size.0 + (self.size.1 - self.size.0) * t
    }

    pub fn current_color(&self) -> [f32; 4] {
        let t = self.t();
        let (a, b) = self.color;
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
            a[3] + (b[3] - a[3]) * t,
        ]
    }
}

impl Aging for Particle {
    fn advance(&mut self, dt: f32) -> bool {
        self.age += dt;
        if self.age >= self.life {
            return false;
        }
        self.vel.y -= self.gravity * dt;
        self.vel *= 1.0 / (1.0 + self.drag * dt);
        self.pos += self.vel * dt;
        self.angle += self.spin * dt;
        // Sparks and embers skip off the floor instead of sinking through it.
        if self.pos.y < 0.005 && self.vel.y < 0.0 {
            self.pos.y = 0.005;
            self.vel.y = -self.vel.y * 0.35;
            self.vel.x *= 0.6;
            self.vel.z *= 0.6;
        }
        true
    }
}

/// A bullet streak racing from the muzzle to where the pellet ended.
#[derive(Debug, Clone, Copy)]
pub struct Tracer {
    pub start: Vec3,
    pub end: Vec3,
    pub age: f32,
    pub weapon: Weapon,
    /// Units per second the streak's head travels.
    pub speed: f32,
    /// Length of the bright streak.
    pub length: f32,
    pub width: f32,
    pub color: [f32; 4],
    /// Opacity of a faint full-length line left behind, fading over `linger`.
    pub trail: f32,
    pub linger: f32,
}

impl Tracer {
    fn total(&self) -> f32 {
        (self.end - self.start).length()
    }

    /// The streak's (tail, head) right now, or None once it has landed.
    pub fn streak(&self) -> Option<(Vec3, Vec3)> {
        let total = self.total();
        if total < 1e-4 {
            return None;
        }
        let dir = (self.end - self.start) / total;
        let head = (self.age * self.speed).min(total);
        let tail = (self.age * self.speed - self.length).max(0.0);
        (tail < total).then(|| (self.start + dir * tail, self.start + dir * head))
    }

    /// Opacity of the lingering full line.
    pub fn trail_alpha(&self) -> f32 {
        if self.linger <= 0.0 {
            return 0.0;
        }
        self.trail * (1.0 - self.age / self.linger).clamp(0.0, 1.0)
    }
}

impl Aging for Tracer {
    fn advance(&mut self, dt: f32) -> bool {
        self.age += dt;
        let travel = (self.total() + self.length) / self.speed.max(1e-3);
        self.age < travel.max(self.linger)
    }
}

/// The railgun's instant beam.
#[derive(Debug, Clone, Copy)]
pub struct Beam {
    pub start: Vec3,
    pub end: Vec3,
    pub age: f32,
    pub life: f32,
    /// Phase offset so two beams do not spiral in lockstep.
    pub phase: f32,
}

impl Aging for Beam {
    fn advance(&mut self, dt: f32) -> bool {
        self.age += dt;
        self.age < self.life
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Explosion {
    pub pos: Vec3,
    pub age: f32,
}

/// How long the fireball and shockwave last; smoke and debris outlive it.
pub const EXPLOSION_LIFE: f32 = 0.7;

impl Aging for Explosion {
    fn advance(&mut self, dt: f32) -> bool {
        self.age += dt;
        self.age < EXPLOSION_LIFE
    }
}

/// A brief point light: muzzle flashes, impacts, explosions, spawns.
#[derive(Debug, Clone, Copy)]
pub struct Light {
    pub pos: Vec3,
    /// Linear RGB at full strength; may exceed 1.
    pub color: Vec3,
    pub radius: f32,
    pub age: f32,
    pub life: f32,
}

impl Light {
    /// Current strength, 1 at the flash easing quickly to 0.
    pub fn strength(&self) -> f32 {
        let t = 1.0 - (self.age / self.life).clamp(0.0, 1.0);
        t * t
    }
}

impl Aging for Light {
    fn advance(&mut self, dt: f32) -> bool {
        self.age += dt;
        self.age < self.life
    }
}

/// What a mark on a surface looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecalKind {
    /// Pistol, SMG and shotgun: a dark hole with a lighter chipped rim.
    Hole,
    /// Railgun: a long burn that glows cyan, then cools to a dark scorch.
    Burn,
    /// Explosion: a large dark blast mark.
    Scorch,
}

/// A mark left on a surface.
#[derive(Debug, Clone, Copy)]
pub struct Decal {
    pub pos: Vec3,
    /// Outward normal of the surface it lies on.
    pub normal: Vec3,
    /// Half-width across, world units.
    pub size: f32,
    /// Length over width; 1 for round marks, more for the rail burn.
    pub stretch: f32,
    /// Rotation within the surface (see `render::batch::flat`).
    pub angle: f32,
    pub age: f32,
    pub kind: DecalKind,
}

/// How long a mark stays, and how long it takes to fade at the end.
pub const DECAL_LIFE: f32 = 30.0;
pub const DECAL_FADE: f32 = 5.0;
/// How long a rail burn glows before it has cooled to a plain scorch.
pub const BURN_COOL: f32 = 1.5;
/// Oldest marks are recycled past this many.
pub const MAX_DECALS: usize = 400;

impl Decal {
    /// Opacity from age: full, then fading out over the last seconds.
    pub fn opacity(&self) -> f32 {
        ((DECAL_LIFE - self.age) / DECAL_FADE).clamp(0.0, 1.0)
    }
}

/// Another player's muzzle flash, drawn at their gun by the renderer (only
/// it knows where their hand is this frame).
#[derive(Debug, Clone, Copy)]
pub struct MuzzleFlash {
    pub shooter: u32,
    pub weapon: Weapon,
    pub age: f32,
}

/// How long a muzzle flash stays up: about three frames at 60 fps.
pub const FLASH_TIME: f32 = 0.05;

impl Aging for MuzzleFlash {
    fn advance(&mut self, dt: f32) -> bool {
        self.age += dt;
        self.age < FLASH_TIME
    }
}
