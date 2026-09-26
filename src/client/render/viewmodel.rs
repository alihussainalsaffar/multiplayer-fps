//! The first-person weapon: where it sits and how it moves.
//!
//! Pure maths on `LocalPlayer`, so the effects code can ask where the muzzle
//! is (tracers start there) and the tests can check the gun never reaches
//! further than [`REACH`] from the eye. The camera is never closer than the
//! player radius (0.22) to a wall, so a viewmodel inside that sphere can
//! never poke through one, however the player stands.
//!
//! View space here is the camera's: +X right, +Y up, -Z forward, the same
//! axes the weapon models use, so a model drops straight in.

use std::f32::consts::PI;

use macroquad::prelude::*;

use super::optics::{self, Mount, Optic};
use crate::client::state::LocalPlayer;
use crate::game::mount::MountSide;
use crate::game::weapons::aim_dir;
use crate::game::{Stance, Weapon, EYE_HEIGHT};

/// Nothing of the viewmodel may be further than this from the eye.
pub const REACH: f32 = 0.2;
/// Seconds the gun spends ducked out of the way of a grenade throw.
pub const THROW_FLICK: f32 = 0.45;

/// How one weapon sits in view, from its model's raw OBJ coordinates.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    /// Raw model bounds (from `assets/models/MANIFEST.md`).
    pub min: Vec3,
    pub max: Vec3,
    /// Raw-model point the shots leave from.
    pub muzzle: Vec3,
    /// Raw units to view units.
    pub scale: f32,
    /// Where the model's origin sits in view space at rest.
    pub rest: Vec3,
    /// Recoil strength: how hard this gun kicks.
    pub kick: f32,
    /// The sight on the top rail (see `optics::mount`). Its axis is the
    /// sight line: aimed, it runs through the eye.
    pub optic: Mount,
    /// Aimed, how far in front of the eye the optic's eyepiece sits (view
    /// units): the eye relief. Far enough that the gun reads from behind
    /// and the window frames the target without filling the screen.
    pub relief: f32,
}

impl Layout {
    /// The sight point, raw model units: the rear of the optic's axis.
    pub fn sight(&self) -> Vec3 {
        self.optic.eyepiece()
    }

    /// A scoped gun: brought up to the eye, then the scope overlay has it.
    pub fn scoped(&self) -> bool {
        self.optic.optic == Optic::Scope
    }

    /// Bounds of the gun and its optic together, raw model units.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let (lo, hi) = self.optic.bounds();
        (self.min.min(lo), self.max.max(hi))
    }
}

pub fn layout(weapon: Weapon) -> Layout {
    // Each gun is scaled to look its own size in the hand - the rail gun
    // long, the pistol compact - and set right-of-centre and low, then
    // checked against REACH by the tests below. Each carries its optic on
    // the highest flat of its top rail, read off the model's top profile:
    // pistol slide z -0.1..0.06 at 0.167, SMG receiver z -0.1..0.1 at
    // 0.165, shotgun ridge z -0.1..0.1 at 0.181, rocket rear block z
    // 0.1..0.22 at 0.137; the rail gun has its own scope, axis at 0.1825.
    match weapon {
        Weapon::Pistol => Layout {
            min: vec3(-0.077, -0.167, -0.23),
            max: vec3(0.077, 0.167, 0.23),
            muzzle: vec3(0.0, 0.07, -0.23),
            scale: 0.14,
            rest: vec3(0.056, -0.056, -0.1),
            kick: 1.0,
            optic: optics::mount(Weapon::Pistol),
            relief: 0.06,
        },
        Weapon::Smg => Layout {
            min: vec3(-0.085, -0.165, -0.32),
            max: vec3(0.085, 0.165, 0.32),
            muzzle: vec3(0.0, 0.06, -0.32),
            scale: 0.135,
            rest: vec3(0.056, -0.056, -0.1),
            kick: 0.45,
            optic: optics::mount(Weapon::Smg),
            relief: 0.062,
        },
        Weapon::Shotgun => Layout {
            min: vec3(-0.122, -0.153, -0.195),
            max: vec3(0.122, 0.181, 0.285),
            muzzle: vec3(0.0, 0.07, -0.195),
            scale: 0.145,
            rest: vec3(0.058, -0.058, -0.108),
            kick: 1.6,
            optic: optics::mount(Weapon::Shotgun),
            relief: 0.062,
        },
        Weapon::Railgun => Layout {
            min: vec3(-0.085, -0.223, -0.655),
            max: vec3(0.085, 0.223, 0.655),
            muzzle: vec3(0.0, 0.03, -0.655),
            scale: 0.095,
            rest: vec3(0.054, -0.054, -0.1),
            kick: 1.4,
            optic: optics::mount(Weapon::Railgun),
            relief: 0.09,
        },
        Weapon::Rocket => Layout {
            min: vec3(-0.083, -0.137, -0.324),
            max: vec3(0.083, 0.137, 0.324),
            muzzle: vec3(0.0, 0.02, -0.324),
            scale: 0.145,
            rest: vec3(0.058, -0.056, -0.105),
            kick: 1.3,
            optic: optics::mount(Weapon::Rocket),
            relief: 0.06,
        },
    }
}

/// What share of the walk bob, sway, idle breathing and jump lag is left
/// with the sights fully up.
pub const AIMED_CALM: f32 = 0.15;
/// A scoped gun comes up to the eye from this aim ...
pub const SCOPE_RAISE: f32 = 0.6;
/// ... and past this the viewmodel is hidden: the scope overlay has it.
pub const SCOPE_HIDE: f32 = 0.85;
/// How far a scoped gun is drawn back toward the eye as it comes up.
const SCOPE_PULL: f32 = 0.014;

/// How much bigger the bob gets at a full sprint (on top of 1).
pub const SPRINT_BOB: f32 = 1.6;

/// The sprint and slide poses' weights, 0..1 each, eased. `me.sprint` is
/// already an eased blend; `me.slide` is the slide's progress (1 as it
/// starts, falling to 0), which jumps to 1 at the start, so the slide
/// pose is an envelope over it: in within the first tenth of the slide,
/// out over its last third, zero at both ends.
pub fn gait_blends(me: &LocalPlayer) -> (f32, f32) {
    let slide = me.slide.clamp(0.0, 1.0);
    let envelope = smooth((1.0 - slide) / 0.12) * smooth(slide / 0.35);
    (smooth(me.sprint), envelope)
}

/// How far the sights are up, eased: 0 at the hip, 1 fully aimed. A
/// scoped gun gets there by [`SCOPE_HIDE`], when the scope takes over.
pub fn aim_blend(me: &LocalPlayer) -> f32 {
    if layout(me.weapon).scoped() {
        smooth(me.aim / SCOPE_HIDE)
    } else {
        smooth(me.aim)
    }
}

/// A scoped gun past [`SCOPE_HIDE`]: the viewmodel is not drawn and the
/// scope overlay takes over.
pub fn hidden(me: &LocalPlayer) -> bool {
    layout(me.weapon).scoped() && me.aim > SCOPE_HIDE
}

/// The zoom lens undone for the viewmodel: the world is drawn with a field
/// of view narrowed by `me.zoom()`, which would magnify the gun just as
/// much. Squeezing view-space x and y by the zoom puts every point of the
/// gun back where it was on screen, so the gun keeps its hip-fire size
/// while the world magnifies behind it. It only ever pulls the gun toward
/// the view axis, so it can never take it further from the eye.
pub fn lens(me: &LocalPlayer) -> Mat4 {
    let k = 1.0 / me.zoom().max(1.0);
    Mat4::from_scale(vec3(k, k, 1.0))
}

/// What the renderer remembers about how the gun has been moving, fed back
/// into the pose. All zero (the default) is a gun at rest.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sway {
    /// How far the gun lags behind the view, radians: from how fast the
    /// view is turning.
    pub yaw: f32,
    pub pitch: f32,
    /// The sights overshooting as they arrive (and dipping as they leave),
    /// in aim-blend units: a spring's position minus the aim it follows.
    pub settle: f32,
    /// How fast the sights are coming up (+) or going down (-), aim-blend
    /// per second: the gun cants over while it moves.
    pub tilt: f32,
}

/// The largest settle and tilt the pose takes.
pub const SETTLE_LIMIT: f32 = 0.3;
pub const TILT_LIMIT: f32 = 8.0;

/// Largest lag either way, radians.
pub const SWAY_LIMIT: f32 = 0.06;

/// The camera's frame: +X right, +Y up, -Z forward, origin at `eye`.
pub fn camera_frame(eye: Vec3, yaw: f32, pitch: f32) -> Mat4 {
    let forward = aim_dir(yaw, pitch);
    let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = right.cross(forward);
    Mat4::from_cols(
        right.extend(0.0),
        up.extend(0.0),
        (-forward).extend(0.0),
        eye.extend(1.0),
    )
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Where the model origin sits in view space with the sights fully up: the
/// optic's axis on the eye line, its eyepiece `relief` ahead of the eye,
/// the gun square to the view. A scoped gun then comes up to the eye
/// (`scope` 0..1): drawn back along the axis toward it.
fn aimed_rest(l: &Layout, scope: f32) -> Vec3 {
    let mut at = vec3(0.0, 0.0, -l.relief) - l.sight() * l.scale;
    if l.scoped() {
        at.z += SCOPE_PULL * scope;
    }
    at
}

/// Model space to view space for the held weapon this frame, as drawn: the
/// held pose seen through the zoom lens (see [`lens`]).
pub fn view_pose(me: &LocalPlayer, sway: Sway, time: f32) -> Mat4 {
    lens(me) * held_pose(me, sway, time)
}

/// Model space to view space for the held weapon, before the zoom lens is
/// undone: the pose the gun really has (the renderer lights it by this).
pub fn held_pose(me: &LocalPlayer, sway: Sway, time: f32) -> Mat4 {
    let l = layout(me.weapon);
    // How far a reload or a weapon raise has the gun lowered, 0..1.
    let reload = me.reload.map(|p| {
        let p = p.clamp(0.0, 1.0);
        let down = smooth((p / 0.25).min(1.0)) * smooth(((1.0 - p) / 0.2).min(1.0));
        let seat = (-((p - 0.62) / 0.05).powi(2)).exp();
        (down, seat)
    });
    let raise = me.raise.map(|p| (1.0 - p.clamp(0.0, 1.0)).powi(2));
    let lowered = reload.map_or(0.0, |r| r.0).max(raise.unwrap_or(0.0));
    // A melee strike: out and back over its short time, the sights dropped
    // while it plays.
    let strike = melee_arc(me.melee);
    // Aiming down the sights: 0 at the hip, 1 with the sights up, eased.
    // The sights are dropped for a reload or a raise anyway; while one
    // lowers the gun it heads for the hip, so the two never fight.
    let a = aim_blend(me) * (1.0 - lowered) * (1.0 - strike);
    let hip = 1.0 - a;
    let scope = smooth((me.aim - SCOPE_RAISE) / (SCOPE_HIDE - SCOPE_RAISE)) * (1.0 - lowered);
    // Everything that wobbles the gun calms down with the sights up, and
    // almost stops braced on a mount.
    let mount = me.mount.clamp(0.0, 1.0) * a;
    let calm = (1.0 + (AIMED_CALM - 1.0) * a) * (1.0 - 0.8 * mount);
    let mut offset = l.rest.lerp(aimed_rest(&l, scope), a);
    let mut pitch = 0.0;
    let mut roll = 0.0;
    // Turned in a touch, so the barrel converges on the crosshair and the
    // gun shows a little of its flank instead of just its back. Aimed it
    // is square to the view: the barrel runs along the look.
    let mut yaw = 0.05 * hip;

    // Sprinting and sliding, eased (see `gait_blends`). Sights up wins:
    // the two never really meet, but a blend on the way out must not fight
    // the sights coming up.
    let (sprint, slide) = gait_blends(me);
    let (sprint, slide) = (sprint * hip, slide * hip);

    // Walk bob: side to side once a stride, dipping twice. It grows faster
    // than the speed, so a quiet walk barely sways; a sprint swings it
    // harder, with a figure-of-eight twist. A slide has no stride.
    let speed = me.speed.clamp(0.0, 1.0);
    let bob = speed * speed.sqrt() * calm * (1.0 + SPRINT_BOB * sprint) * (1.0 - slide);
    let phase = me.walk_phase;
    offset.x += phase.sin() * 0.0045 * bob;
    offset.y -= phase.sin().powi(2) * 0.004 * bob;
    roll += phase.sin() * 0.03 * bob;
    yaw += (phase * 2.0).sin() * 0.03 * sprint * speed;

    // The sprint carry: the gun drops, comes in toward the middle and turns
    // its muzzle across the body, canted over.
    offset += vec3(-0.002, -0.022, -0.006) * sprint;
    yaw += 0.42 * sprint;
    pitch -= 0.22 * sprint;
    roll += 0.38 * sprint;
    // The slide: lower, canted the other way as the body leans back onto
    // one hip, the muzzle up a touch.
    offset += vec3(-0.004, -0.014, 0.002) * slide;
    roll -= 0.3 * slide;
    pitch += 0.06 * slide;
    // Breathing, so a still gun is not dead.
    offset.y += (time * 1.7).sin() * 0.0008 * calm;

    // Sway: the gun trails the turn, swinging against it a touch.
    let sway_yaw = sway.yaw.clamp(-SWAY_LIMIT, SWAY_LIMIT) * calm;
    let sway_pitch = sway.pitch.clamp(-SWAY_LIMIT, SWAY_LIMIT) * calm;
    yaw += sway_yaw;
    pitch += sway_pitch;
    offset.x += sway_yaw * 0.06;
    offset.y += sway_pitch * 0.06;

    // Settling as the sights arrive: a little overshoot up and over, then
    // back. And a quick cant while they come up or go down.
    let settle = sway.settle.clamp(-SETTLE_LIMIT, SETTLE_LIMIT);
    offset.y += settle * 0.012;
    pitch += settle * 0.06;
    roll += sway.tilt.clamp(-TILT_LIMIT, TILT_LIMIT) * 0.011;

    // Recoil: shoved back into the hand and the muzzle flips up. The kick
    // eases out so the snap is instant and the recovery smooth. Aimed, the
    // gun is braced: a smaller kick, straight back and up, no twist.
    let r = me.recoil.clamp(0.0, 1.0);
    let r = r * r * (2.0 - r);
    offset.z += r * (0.012 + (0.008 - 0.012) * a) * l.kick.min(1.2);
    offset.y += r * 0.0015 * a * l.kick.min(1.2);
    pitch += r * (0.16 + (0.05 - 0.16) * a) * l.kick;
    roll -= r * 0.04 * l.kick * hip;

    // Stance: from standing (0) through a crouch to prone (1), read off the
    // eased eye height so the gun glides with the camera. Lying down it
    // sits lower and cants over, resting on its side - at the hip; aimed,
    // the sights come up square to the eye whatever the stance.
    let down =
        ((EYE_HEIGHT - me.eye_height) / (EYE_HEIGHT - Stance::Prone.eye_height())).clamp(0.0, 1.0);
    offset.y -= down * 0.012 * hip;
    offset.x -= down * 0.006 * hip;
    roll += down * down * 0.22 * hip;

    // A jump: the gun lags the body, dipping on the way up and floating up
    // as it falls.
    let lag = (me.vertical_speed * 0.004).clamp(-0.012, 0.012) * calm;
    offset.y -= lag;
    pitch -= lag * 3.0;

    // Throwing a grenade: the gun ducks down and out of the way of the
    // throwing arm, then comes back up.
    if me.since_throw < THROW_FLICK {
        let k = (me.since_throw / THROW_FLICK).clamp(0.0, 1.0);
        let d = (k * std::f32::consts::PI).sin() * (1.0 - k * 0.3);
        offset.y -= d * 0.035;
        offset.x += d * 0.01;
        offset.z += d * 0.01;
        pitch -= d * 0.55;
        roll -= d * 0.4;
    }

    // Braced on a wall edge: canted a few degrees toward the edge it rests
    // on, and seated a hair lower. The sights stay on the aim point.
    let side = match me.mounted {
        Some(MountSide::Left) => -1.0,
        Some(MountSide::Right) => 1.0,
        None => 0.0,
    };
    roll += side * MOUNT_CANT * mount;
    offset.y -= 0.0015 * mount;

    // The melee strike: a butt-stroke. The stock swings round and the gun
    // is driven forward and across, canted over, then comes back.
    offset += vec3(-0.018, 0.006, -0.03) * strike;
    yaw += 0.7 * strike;
    pitch += 0.12 * strike;
    roll -= 0.55 * strike;

    // Lowering moves also draw the gun back a little, so it drops out of
    // frame the way a gun held close would.

    // Reload: drop and roll the gun inward, a jolt as the magazine seats,
    // then bring it back.
    if let Some((down, seat)) = reload {
        offset.y -= down * 0.026 + seat * 0.005;
        offset.z += down * 0.012 + seat * 0.003;
        offset.x -= down * 0.01;
        pitch -= down * 0.32 - seat * 0.08;
        roll += down * 0.5;
    }

    // Raise: swings up from below the frame after a switch.
    if let Some(e) = raise {
        offset.y -= e * 0.04;
        offset.z += e * 0.015;
        pitch -= e * 0.75;
    }

    // Rotations pivot at the grip - back and low in the model - so a kick
    // lifts the muzzle rather than spinning the gun about its middle.
    let grip = vec3(0.0, l.min.y * 0.6, l.max.z * 0.4) * l.scale;
    let pose = Mat4::from_translation(offset + grip)
        * Mat4::from_rotation_y(yaw)
        * Mat4::from_rotation_x(pitch)
        * Mat4::from_rotation_z(roll)
        * Mat4::from_translation(-grip)
        * Mat4::from_scale(Vec3::splat(l.scale));

    // The guarantee: if any corner would reach past the limit, shrink the
    // whole gun toward the eye. Scaling about the centre of projection
    // leaves the picture exactly as it was - only the depth changes - so
    // the gun looks the same and still cannot touch a wall.
    let (lo, hi) = l.bounds();
    let reach = corners(lo, hi)
        .iter()
        .map(|&c| pose.transform_point3(c).length())
        .fold(0.0, f32::max);
    if reach > FIT {
        Mat4::from_scale(Vec3::splat(FIT / reach)) * pose
    } else {
        pose
    }
}

/// The mounted cant toward the bracing edge, radians.
pub const MOUNT_CANT: f32 = 0.06;

/// How far out a melee strike has the gun, 0..1, from the strike's progress
/// (`LocalPlayer::melee`: 1 as it starts, falling to 0): a fast drive out
/// and a slower return.
pub fn melee_arc(melee: f32) -> f32 {
    let p = (1.0 - melee.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    if melee <= 0.0 {
        return 0.0;
    }
    // Out in the first 35 %, back over the rest.
    if p < 0.35 {
        smooth(p / 0.35)
    } else {
        smooth(1.0 - (p - 0.35) / 0.65)
    }
}

/// What the gun is shrunk to when a pose would take it past [`REACH`].
const FIT: f32 = REACH * 0.96;

/// Model space to world space, as drawn (through the zoom lens).
pub fn world_pose(me: &LocalPlayer, eye: Vec3, sway: Sway, time: f32) -> Mat4 {
    camera_frame(eye, me.yaw, me.pitch) * view_pose(me, sway, time)
}

/// Where this player's shots visibly leave from, in world space: the muzzle
/// as drawn, so a tracer starts at the gun on screen at the hip, aimed, and
/// anywhere in between.
pub fn muzzle_point(me: &LocalPlayer) -> Vec3 {
    world_pose(me, me.eye(), Sway::default(), 0.0).transform_point3(layout(me.weapon).muzzle)
}

/// The eight corners of a box.
pub fn corners(min: Vec3, max: Vec3) -> [Vec3; 8] {
    std::array::from_fn(|i| {
        vec3(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        )
    })
}

/// A random-looking but smooth wobble in -1..1, for shake.
pub fn wobble(t: f32, seed: f32) -> f32 {
    ((t * 1.0 + seed).sin() * 0.5
        + (t * 2.3 + seed * 1.7).sin() * 0.3
        + (t * 4.1 + seed * 2.9).sin() * 0.2)
        .clamp(-1.0, 1.0)
}

/// Angle difference wrapped into -PI..PI.
pub fn angle_delta(to: f32, from: f32) -> f32 {
    let mut d = (to - from) % (2.0 * PI);
    if d > PI {
        d -= 2.0 * PI;
    } else if d < -PI {
        d += 2.0 * PI;
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::weapons::ALL_WEAPONS;
    use std::f32::consts::FRAC_PI_2;

    /// Aim values worth checking for a weapon: hip, halfway, fully up, and
    /// for a scoped gun the stretch where it comes up to the eye.
    fn aims(weapon: Weapon) -> &'static [f32] {
        if layout(weapon).scoped() {
            &[0.0, 0.5, 0.7, 0.8, SCOPE_HIDE, 0.9, 1.0]
        } else {
            &[0.0, 0.5, 1.0]
        }
    }

    fn poses() -> Vec<LocalPlayer> {
        let mut out = Vec::new();
        for weapon in ALL_WEAPONS {
            for &aim in aims(weapon) {
                for recoil in [0.0, 0.5, 1.0] {
                    for reload in [None, Some(0.1), Some(0.5), Some(0.62), Some(0.9)] {
                        for raise in [None, Some(0.0), Some(0.5)] {
                            for phase in [0.0, FRAC_PI_2, PI, 3.0 * FRAC_PI_2] {
                                for (stance, throw, vertical) in [
                                    (Stance::Stand, 10.0, 0.0),
                                    (Stance::Crouch, 0.2, 3.0),
                                    (Stance::Prone, 0.1, -6.0),
                                    (Stance::Stand, 0.3, 4.0),
                                ] {
                                    let mut me = LocalPlayer::new(3.5, 3.5);
                                    me.weapon = weapon;
                                    me.aim = aim;
                                    me.recoil = recoil;
                                    me.reload = reload;
                                    me.raise = raise;
                                    me.walk_phase = phase;
                                    me.speed = 1.0;
                                    me.yaw = 0.7;
                                    me.pitch = -0.4;
                                    me.stance = stance;
                                    me.eye_height = stance.eye_height();
                                    me.since_throw = throw;
                                    me.vertical_speed = vertical;
                                    out.push(me);
                                }
                            }
                        }
                    }
                }
            }
        }
        // Sprinting and sliding, over the stride, with what can happen on
        // the way in and out of them.
        for weapon in ALL_WEAPONS {
            for &aim in aims(weapon) {
                for (sprint, slide) in GAITS {
                    for phase in [0.0, FRAC_PI_2, PI, 3.0 * FRAC_PI_2] {
                        for stance in [Stance::Stand, Stance::Crouch] {
                            for (recoil, reload, raise) in [
                                (0.0, None, None),
                                (1.0, None, None),
                                (0.0, Some(0.5), None),
                                (0.0, None, Some(0.0)),
                            ] {
                                for (throw, vertical) in [(10.0, 0.0), (0.2, 4.0), (0.3, -6.0)] {
                                    let mut me = LocalPlayer::new(3.5, 3.5);
                                    me.weapon = weapon;
                                    me.aim = aim;
                                    me.sprint = sprint;
                                    me.slide = slide;
                                    me.recoil = recoil;
                                    me.reload = reload;
                                    me.raise = raise;
                                    me.walk_phase = phase;
                                    me.speed = 1.0;
                                    me.yaw = 0.7;
                                    me.pitch = -0.4;
                                    me.stance = stance;
                                    me.eye_height = stance.eye_height();
                                    me.since_throw = throw;
                                    me.vertical_speed = vertical;
                                    out.push(me);
                                }
                            }
                        }
                    }
                }
            }
        }
        // Braced on a mount (either side), and every moment of a melee
        // strike, from the hip and aimed.
        for weapon in ALL_WEAPONS {
            for side in [MountSide::Left, MountSide::Right] {
                for recoil in [0.0, 1.0] {
                    let mut me = LocalPlayer::new(3.5, 3.5);
                    me.weapon = weapon;
                    me.aim = 1.0;
                    me.mount = 1.0;
                    me.mounted = Some(side);
                    me.recoil = recoil;
                    out.push(me);
                }
            }
            for &aim in aims(weapon) {
                for k in 0..=10 {
                    let mut me = LocalPlayer::new(3.5, 3.5);
                    me.weapon = weapon;
                    me.aim = aim;
                    me.melee = k as f32 / 10.0;
                    out.push(me);
                }
            }
        }
        out
    }

    /// (sprint, slide) pairs worth checking: a full sprint and one easing
    /// out, and a slide just started, in full swing and nearly over.
    const GAITS: [(f32, f32); 6] = [
        (1.0, 0.0),
        (0.6, 0.0),
        (0.0, 0.95),
        (0.0, 0.7),
        (0.0, 0.2),
        (0.4, 0.8),
    ];

    /// A player at full `speed` in a gait, sights at `aim`.
    fn moving(weapon: Weapon, speed: f32, sprint: f32, slide: f32, aim: f32) -> LocalPlayer {
        let mut me = aiming(weapon, aim);
        me.speed = speed;
        me.sprint = sprint;
        me.slide = slide;
        me
    }

    /// How far the model origin wanders over a stride.
    fn stride_wander(me: &LocalPlayer) -> f32 {
        let mut me = me.clone();
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for step in 0..32 {
            me.walk_phase = step as f32 * PI / 16.0;
            let p = held_pose(&me, Sway::default(), 0.0).transform_point3(Vec3::ZERO);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        (hi - lo).length()
    }

    #[test]
    fn sprinting_lowers_the_gun_across_the_body_and_bobs_it_harder() {
        for weapon in ALL_WEAPONS {
            let at = |me: &LocalPlayer| held_pose(me, Sway::default(), 0.0);
            let run = at(&moving(weapon, 1.0, 0.0, 0.0, 0.0));
            let sprint = at(&moving(weapon, 1.0, 1.0, 0.0, 0.0));
            let (a, b) = (run.transform_point3(Vec3::ZERO), sprint.transform_point3(Vec3::ZERO));
            assert!(b.y < a.y - 0.015, "{weapon:?} {a} -> {b}");
            // The muzzle turned across to the left and down.
            let muzzle = sprint.transform_vector3(Vec3::NEG_Z).normalize();
            assert!(muzzle.x < -0.3 && muzzle.y < -0.1, "{weapon:?} points {muzzle}");
            // Canted over.
            let top = sprint.transform_vector3(Vec3::Y).normalize();
            assert!(top.x < -0.2, "{weapon:?} top {top}");
            // A bigger bob.
            let (bob_run, bob_sprint) = (
                stride_wander(&moving(weapon, 1.0, 0.0, 0.0, 0.0)),
                stride_wander(&moving(weapon, 1.0, 1.0, 0.0, 0.0)),
            );
            assert!(bob_sprint > bob_run * 1.8, "{weapon:?} bob {bob_sprint} vs {bob_run}");
        }
    }

    #[test]
    fn a_walk_bobs_less_than_its_share_of_the_speed() {
        for weapon in ALL_WEAPONS {
            let run = stride_wander(&moving(weapon, 1.0, 0.0, 0.0, 0.0));
            let walk = stride_wander(&moving(weapon, 0.5, 0.0, 0.0, 0.0));
            assert!(walk < run * 0.4, "{weapon:?} walk {walk} run {run}");
        }
    }

    #[test]
    fn a_slide_drops_and_cants_the_gun_in_and_out_smoothly() {
        for weapon in ALL_WEAPONS {
            let at = |slide: f32| held_pose(&moving(weapon, 1.0, 0.0, slide, 0.0), Sway::default(), 0.0);
            let (still, mid) = (at(0.0), at(0.6));
            let (a, b) = (still.transform_point3(Vec3::ZERO), mid.transform_point3(Vec3::ZERO));
            assert!(b.y < a.y - 0.006, "{weapon:?} {a} -> {b}");
            let top = mid.transform_vector3(Vec3::Y).normalize();
            assert!(top.x > 0.1, "{weapon:?} top {top}");
            // The slide's progress jumps to 1 as it starts; the pose does not.
            assert!(close_poses(at(1.0), still), "{weapon:?} snaps in");
            let mut last = at(1.0);
            for step in 1..=100 {
                let now = at(1.0 - step as f32 / 100.0);
                let moved = (now.transform_point3(Vec3::ZERO) - last.transform_point3(Vec3::ZERO)).length();
                assert!(moved < 0.003, "{weapon:?} jumps {moved} at {step}");
                last = now;
            }
        }
    }

    #[test]
    fn sights_up_win_over_the_sprint_and_slide_poses() {
        for weapon in ALL_WEAPONS {
            let aim = if layout(weapon).scoped() { SCOPE_HIDE } else { 1.0 };
            let plain = held_pose(&moving(weapon, 0.0, 0.0, 0.0, aim), Sway::default(), 0.0);
            for (sprint, slide) in [(1.0, 0.0), (0.0, 0.6), (0.5, 0.5)] {
                let pose = held_pose(&moving(weapon, 0.0, sprint, slide, aim), Sway::default(), 0.0);
                assert!(close_poses(pose, plain), "{weapon:?} sprint {sprint} slide {slide}");
            }
        }
    }

    fn close_poses(a: Mat4, b: Mat4) -> bool {
        a.abs_diff_eq(b, 1e-5)
    }

    /// A player standing still with the sights at `aim`.
    fn aiming(weapon: Weapon, aim: f32) -> LocalPlayer {
        let mut me = LocalPlayer::new(3.5, 3.5);
        me.weapon = weapon;
        me.aim = aim;
        me
    }

    #[test]
    fn the_viewmodel_stays_within_reach_of_the_eye_in_every_pose() {
        for me in poses() {
            let l = layout(me.weapon);
            for sway in [
                Sway::default(),
                Sway {
                    yaw: 1.0,
                    pitch: 1.0,
                    settle: 1.0,
                    tilt: 20.0,
                },
                Sway {
                    yaw: -1.0,
                    pitch: -1.0,
                    settle: -1.0,
                    tilt: -20.0,
                },
            ] {
                // The held pose: the gun as it really is, and (seen with the
                // hip field of view) exactly the picture the drawn one makes
                // through the zoom lens, which only brings it nearer the eye.
                let pose = held_pose(&me, sway, 0.8);
                let (lo, hi) = l.bounds();
                for corner in corners(lo, hi) {
                    let p = pose.transform_point3(corner);
                    assert!(
                        p.length() < REACH,
                        "{:?} reaches {} (aim {} recoil {} reload {:?} raise {:?})",
                        me.weapon,
                        p.length(),
                        me.aim,
                        me.recoil,
                        me.reload,
                        me.raise
                    );
                    // The grip may swing back past the near plane while the
                    // gun is lowered, but only well below the frame (even at
                    // a 110 degree view), where the clipping cannot be seen.
                    // A hidden gun (the scope is up) is not drawn at all.
                    assert!(
                        p.z < -0.012 || p.y < -0.03 || hidden(&me),
                        "{:?} cut by the near plane in view at {p} (aim {} recoil {} reload {:?} raise {:?} sway {:?})",
                        me.weapon,
                        me.aim,
                        me.recoil,
                        me.reload,
                        me.raise,
                        sway
                    );
                }
                // And in world space, around the real eye.
                let world = world_pose(&me, me.eye(), sway, 0.8);
                for corner in corners(lo, hi) {
                    assert!((world.transform_point3(corner) - me.eye()).length() < REACH);
                }
            }
        }
    }

    #[test]
    fn at_rest_the_gun_sits_low_right_and_points_ahead() {
        for weapon in ALL_WEAPONS {
            let mut me = LocalPlayer::new(3.5, 3.5);
            me.weapon = weapon;
            let pose = view_pose(&me, Sway::default(), 0.0);
            let centre = pose.transform_point3(Vec3::ZERO);
            assert!(
                centre.x > 0.02 && centre.y < -0.02 && centre.z < -0.05,
                "{weapon:?} at {centre}"
            );
            let forward = pose.transform_vector3(Vec3::NEG_Z).normalize();
            assert!(forward.z < -0.99, "{weapon:?} points {forward}");
        }
    }

    #[test]
    fn the_muzzle_is_ahead_of_the_eye_along_the_aim() {
        let mut me = LocalPlayer::new(2.5, 4.5);
        me.yaw = 1.2;
        me.pitch = 0.3;
        for weapon in ALL_WEAPONS {
            me.weapon = weapon;
            let muzzle = muzzle_point(&me);
            let ahead = (muzzle - me.eye()).dot(me.look());
            assert!(
                ahead > 0.1 && ahead < REACH,
                "{weapon:?} muzzle {ahead} ahead"
            );
        }
    }

    #[test]
    fn aimed_the_optic_lines_up_on_the_screen_centre_along_the_look() {
        for weapon in ALL_WEAPONS {
            let l = layout(weapon);
            // A scoped gun is fully aimed (and last drawn) at SCOPE_HIDE.
            let aim = if l.scoped() { SCOPE_HIDE } else { 1.0 };
            let pose = held_pose(&aiming(weapon, aim), Sway::default(), 0.0);
            // The optic's axis runs through the eye: its eyepiece dead ahead.
            let sight = pose.transform_point3(l.sight());
            assert!(
                sight.truncate().length() < 1e-4,
                "{weapon:?} sight at {sight}"
            );
            assert!(sight.z < -0.04, "{weapon:?} sight at {sight}");
            let (window, half) = l.optic.window();
            // The axis crosses the window dead ahead, well inside it.
            let centre = pose.transform_point3(vec3(0.0, l.optic.at.y, window.z));
            assert!(
                centre.truncate().length() < 1e-4,
                "{weapon:?} window at {centre}"
            );
            let off = (window.y - l.optic.at.y).abs();
            assert!(
                off < half.y * 0.2,
                "{weapon:?} window centre {off} off the axis"
            );
            // The barrel runs straight along the look.
            let forward = pose.transform_vector3(Vec3::NEG_Z).normalize();
            assert!(forward.z < -0.9999, "{weapon:?} points {forward}");
            let muzzle = pose.transform_point3(l.muzzle);
            assert!(
                muzzle.x.abs() < 1e-4 && muzzle.y < 0.0,
                "{weapon:?} muzzle at {muzzle}"
            );
            // The gun itself stays under the window, so the view through the
            // optic is clear. (The rail gun's scope is part of the gun.)
            if l.scoped() {
                continue;
            }
            let top = pose.transform_point3(vec3(0.0, l.max.y, window.z)).y;
            let bottom = pose.transform_point3(window - vec3(0.0, half.y, 0.0)).y;
            assert!(
                top < bottom,
                "{weapon:?} gun top {top} over the window's bottom {bottom}"
            );
        }
    }

    #[test]
    fn aiming_moves_the_gun_smoothly_from_the_hip_to_the_centre() {
        for weapon in ALL_WEAPONS {
            let at = |aim: f32| {
                held_pose(&aiming(weapon, aim), Sway::default(), 0.0).transform_point3(Vec3::ZERO)
            };
            let (hip, aimed) = (at(0.0), at(1.0));
            assert!(aimed.x.abs() < hip.x * 0.2, "{weapon:?} {hip} -> {aimed}");
            assert!(aimed.y > hip.y, "{weapon:?} {hip} -> {aimed}");
            // No jumps along the way.
            let mut last = hip;
            for step in 1..=100 {
                let now = at(step as f32 / 100.0);
                assert!((now - last).length() < 0.004, "{weapon:?} jumps at {step}");
                last = now;
            }
        }
    }

    #[test]
    fn aimed_the_bob_sway_and_breathing_calm_down() {
        for weapon in ALL_WEAPONS {
            // The sight point's wander over a stride, a turn and a breath.
            let wander = |aim: f32| {
                let l = layout(weapon);
                let mut me = aiming(weapon, aim);
                me.speed = 1.0;
                let mut lo = Vec3::splat(f32::INFINITY);
                let mut hi = Vec3::splat(f32::NEG_INFINITY);
                for step in 0..16 {
                    me.walk_phase = step as f32 * PI / 8.0;
                    let sway = Sway {
                        yaw: (step as f32).sin() * SWAY_LIMIT,
                        pitch: (step as f32).cos() * SWAY_LIMIT,
                        ..Sway::default()
                    };
                    let p = held_pose(&me, sway, step as f32 * 0.4).transform_point3(l.sight());
                    lo = lo.min(p);
                    hi = hi.max(p);
                }
                (hi - lo).length()
            };
            let (hip, aimed) = (wander(0.0), wander(1.0));
            assert!(
                aimed < hip * 0.2,
                "{weapon:?} wanders {aimed} aimed vs {hip}"
            );
        }
    }

    #[test]
    fn aimed_recoil_is_smaller_and_straight_back_and_up() {
        for weapon in ALL_WEAPONS {
            let kick = |aim: f32| {
                let mut me = aiming(weapon, aim);
                let calm = held_pose(&me, Sway::default(), 0.0);
                me.recoil = 1.0;
                let shot = held_pose(&me, Sway::default(), 0.0);
                let muzzle = |pose: Mat4| pose.transform_vector3(Vec3::NEG_Z).normalize();
                let rise = muzzle(shot).y - muzzle(calm).y;
                let side = shot.transform_vector3(Vec3::Y).normalize().x;
                let back =
                    shot.transform_point3(Vec3::ZERO).z - calm.transform_point3(Vec3::ZERO).z;
                (rise, side, back)
            };
            let (hip_rise, _, _) = kick(0.0);
            let (rise, side, back) = kick(1.0);
            assert!(
                rise > 0.0 && rise < hip_rise * 0.5,
                "{weapon:?} rise {rise} vs {hip_rise}"
            );
            assert!(side.abs() < 1e-4, "{weapon:?} rolls {side}");
            assert!(back > 0.003, "{weapon:?} only comes back {back}");
        }
    }

    #[test]
    fn the_scoped_gun_comes_up_to_the_eye_then_hands_over_to_the_scope() {
        let rail = Weapon::Railgun;
        let l = layout(rail);
        assert!(rail.spec().scoped);
        assert!(l.scoped());
        let axis = l.sight();
        let up =
            |aim: f32| held_pose(&aiming(rail, aim), Sway::default(), 0.0).transform_point3(axis);
        // Coming up from the hip, then drawn back along the axis to the eye.
        assert!(up(0.3).truncate().length() > 0.005, "{}", up(0.3));
        let top = up(SCOPE_HIDE);
        assert!(top.truncate().length() < 1e-4, "scope axis at {top}");
        assert!(
            top.z > up(SCOPE_RAISE).z + 0.01,
            "{top} vs {}",
            up(SCOPE_RAISE)
        );
        assert!(!hidden(&aiming(rail, SCOPE_HIDE)));
        assert!(hidden(&aiming(rail, 0.9)) && hidden(&aiming(rail, 1.0)));
        // Unscoped guns have no scope and are always drawn.
        for weapon in ALL_WEAPONS {
            assert_eq!(layout(weapon).scoped(), weapon.spec().scoped, "{weapon:?}");
            if !weapon.spec().scoped {
                assert!(!hidden(&aiming(weapon, 1.0)), "{weapon:?}");
            }
        }
    }

    #[test]
    fn the_lens_keeps_the_gun_its_hip_size_on_the_zoomed_screen() {
        let hip_fov = 70f32.to_radians();
        for weapon in ALL_WEAPONS {
            let me = aiming(weapon, 0.8);
            assert!(me.zoom() > 1.05);
            let zoomed = me.zoomed_fov(hip_fov);
            let held = held_pose(&me, Sway::default(), 0.0);
            let drawn = view_pose(&me, Sway::default(), 0.0);
            let (lo, hi) = layout(weapon).bounds();
            for corner in corners(lo, hi) {
                let (h, d) = (
                    held.transform_point3(corner),
                    drawn.transform_point3(corner),
                );
                // Where each lands on screen, in half-heights from the centre.
                let at_hip = h.truncate() / -h.z / (hip_fov * 0.5).tan();
                let at_zoom = d.truncate() / -d.z / (zoomed * 0.5).tan();
                assert!(
                    (at_hip - at_zoom).length() < 1e-4,
                    "{weapon:?} {at_hip} vs {at_zoom}"
                );
            }
        }
    }

    #[test]
    fn the_muzzle_point_follows_the_sights_up() {
        let mut me = LocalPlayer::new(2.5, 4.5);
        me.yaw = 1.2;
        me.pitch = 0.3;
        for weapon in ALL_WEAPONS {
            me.weapon = weapon;
            let off_axis = |me: &LocalPlayer| {
                let to = muzzle_point(me) - me.eye();
                (to - me.look() * to.dot(me.look())).length()
            };
            me.aim = 0.0;
            let hip = off_axis(&me);
            me.aim = 1.0;
            let aimed = off_axis(&me);
            assert!(
                aimed < hip * 0.6,
                "{weapon:?} muzzle {aimed} off the look, {hip} at the hip"
            );
            // It is the drawn muzzle: the pose through the lens.
            let drawn = world_pose(&me, me.eye(), Sway::default(), 0.0)
                .transform_point3(layout(weapon).muzzle);
            assert!((muzzle_point(&me) - drawn).length() < 1e-6);
            let ahead = (muzzle_point(&me) - me.eye()).dot(me.look());
            assert!(
                ahead > 0.08 && ahead < REACH,
                "{weapon:?} muzzle {ahead} ahead"
            );
        }
    }

    #[test]
    fn the_reticle_sits_on_the_aim_point_when_aimed_and_hides_at_the_hip() {
        use super::optics::reticle;
        for weapon in ALL_WEAPONS {
            let l = layout(weapon);
            let pose = |aim: f32, sway: Sway| view_pose(&aiming(weapon, aim), sway, 0.0);
            if l.scoped() {
                // The scope overlay has the reticle.
                assert!(reticle(&l.optic, pose(1.0, Sway::default())).is_none());
                continue;
            }
            let aimed = reticle(&l.optic, pose(1.0, Sway::default())).expect("a dot when aimed");
            assert!(
                aimed.at.truncate().length() < 1e-4,
                "{weapon:?} dot at {}",
                aimed.at
            );
            assert!(
                aimed.strength > 0.999,
                "{weapon:?} dot at {}",
                aimed.strength
            );
            // It lies on the window, in front of the eye and inside reach.
            assert!(
                aimed.distance > 0.04 && aimed.distance < REACH,
                "{weapon:?}"
            );
            // At the hip the eye is nowhere behind the sight.
            assert!(
                reticle(&l.optic, pose(0.0, Sway::default())).is_none(),
                "{weapon:?}"
            );
            // Swaying, it marks where the gun points, not the gun's middle.
            let swaying = Sway {
                yaw: 0.03,
                pitch: -0.02,
                ..Sway::default()
            };
            let p = pose(1.0, swaying);
            let dot = reticle(&l.optic, p).expect("still behind the sight");
            let barrel = p.transform_vector3(Vec3::NEG_Z).normalize();
            assert!((dot.at.normalize() - barrel).length() < 1e-4, "{weapon:?}");
        }
    }

    #[test]
    fn the_sights_settle_and_the_gun_cants_while_they_move() {
        for weapon in ALL_WEAPONS {
            let l = layout(weapon);
            let me = aiming(weapon, 1.0);
            let still = held_pose(&me, Sway::default(), 0.0);
            let over = held_pose(
                &me,
                Sway {
                    settle: 0.1,
                    ..Sway::default()
                },
                0.0,
            );
            // Overshooting lifts the sights a touch; at rest they are exact.
            let rise = over.transform_point3(l.sight()).y - still.transform_point3(l.sight()).y;
            assert!(rise > 0.0 && rise < 0.004, "{weapon:?} settles by {rise}");
            // Coming up, the top of the gun leans left; going down, right.
            let lean = |tilt: f32| {
                held_pose(
                    &me,
                    Sway {
                        tilt,
                        ..Sway::default()
                    },
                    0.0,
                )
                .transform_vector3(Vec3::Y)
                .normalize()
                .x
            };
            assert!(lean(5.0) < -0.02 && lean(-5.0) > 0.02, "{weapon:?}");
            assert!(
                lean(100.0) >= lean(TILT_LIMIT) - 1e-6,
                "{weapon:?} tilt is capped"
            );
        }
    }

    #[test]
    fn angle_delta_wraps() {
        assert!((angle_delta(0.1, 2.0 * PI - 0.1) - 0.2).abs() < 1e-5);
        assert!((angle_delta(-3.0, 3.0) - (2.0 * PI - 6.0)).abs() < 1e-5);
    }

    #[test]
    fn a_melee_strike_drives_out_fast_and_returns_and_drops_the_sights() {
        assert_eq!(melee_arc(0.0), 0.0);
        assert!(melee_arc(0.65) > 0.95, "fully out a third of the way in");
        assert!(melee_arc(0.95) < 0.5 && melee_arc(0.95) > 0.0);
        let mut me = LocalPlayer::new(3.5, 3.5);
        me.weapon = Weapon::Smg;
        me.aim = 1.0;
        let aimed = held_pose(&me, Sway::default(), 0.0).transform_point3(Vec3::ZERO);
        me.melee = 0.65;
        let struck = held_pose(&me, Sway::default(), 0.0).transform_point3(Vec3::ZERO);
        assert!((struck - aimed).length() > 0.01, "the strike moved the gun");
    }

    #[test]
    fn a_mounted_gun_cants_toward_its_edge_and_keeps_the_sights_near_centre() {
        let pose = |side: Option<MountSide>| {
            let mut me = LocalPlayer::new(3.5, 3.5);
            me.weapon = Weapon::Smg;
            me.aim = 1.0;
            me.mount = if side.is_some() { 1.0 } else { 0.0 };
            me.mounted = side;
            held_pose(&me, Sway::default(), 0.0)
        };
        let up = |m: Mat4| m.transform_vector3(Vec3::Y).normalize();
        let (free, left, right) = (up(pose(None)), up(pose(Some(MountSide::Left))), up(pose(Some(MountSide::Right))));
        assert!(left.x > free.x + 0.03 && right.x < free.x - 0.03, "{left:?} {free:?} {right:?}");
        let l = layout(Weapon::Smg);
        let sight = |m: Mat4| m.transform_point3(l.muzzle);
        let drift = (sight(pose(Some(MountSide::Left))) - sight(pose(None))).length();
        assert!(drift < 0.01, "the mount moved the sights {drift}");
    }
}
