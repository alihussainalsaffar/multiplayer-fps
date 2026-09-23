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

use crate::client::state::LocalPlayer;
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
}

pub fn layout(weapon: Weapon) -> Layout {
    // Each gun is scaled to look its own size in the hand - the rail gun
    // long, the pistol compact - and set right-of-centre and low, then
    // checked against REACH by the tests below.
    match weapon {
        Weapon::Pistol => Layout {
            min: vec3(-0.077, -0.167, -0.23),
            max: vec3(0.077, 0.167, 0.23),
            muzzle: vec3(0.0, 0.07, -0.23),
            scale: 0.14,
            rest: vec3(0.056, -0.056, -0.1),
            kick: 1.0,
        },
        Weapon::Smg => Layout {
            min: vec3(-0.085, -0.165, -0.32),
            max: vec3(0.085, 0.165, 0.32),
            muzzle: vec3(0.0, 0.06, -0.32),
            scale: 0.135,
            rest: vec3(0.056, -0.056, -0.1),
            kick: 0.45,
        },
        Weapon::Shotgun => Layout {
            min: vec3(-0.122, -0.153, -0.195),
            max: vec3(0.122, 0.181, 0.285),
            muzzle: vec3(0.0, 0.07, -0.195),
            scale: 0.145,
            rest: vec3(0.058, -0.058, -0.108),
            kick: 1.6,
        },
        Weapon::Railgun => Layout {
            min: vec3(-0.085, -0.223, -0.655),
            max: vec3(0.085, 0.223, 0.655),
            muzzle: vec3(0.0, 0.03, -0.655),
            scale: 0.095,
            rest: vec3(0.054, -0.054, -0.1),
            kick: 1.4,
        },
        Weapon::Rocket => Layout {
            min: vec3(-0.083, -0.137, -0.324),
            max: vec3(0.083, 0.137, 0.324),
            muzzle: vec3(0.0, 0.02, -0.324),
            scale: 0.145,
            rest: vec3(0.058, -0.056, -0.105),
            kick: 1.3,
        },
    }
}

/// How far the gun lags behind the view, radians: set by the renderer from
/// how fast the view is turning.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sway {
    pub yaw: f32,
    pub pitch: f32,
}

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

/// Model space to view space for the held weapon this frame.
pub fn view_pose(me: &LocalPlayer, sway: Sway, time: f32) -> Mat4 {
    let l = layout(me.weapon);
    let mut offset = l.rest;
    let mut pitch = 0.0;
    let mut roll = 0.0;
    // Turned in a touch, so the barrel converges on the crosshair and the
    // gun shows a little of its flank instead of just its back.
    let mut yaw = 0.05;

    // Walk bob: side to side once a stride, dipping twice.
    let speed = me.speed.clamp(0.0, 1.0);
    let phase = me.walk_phase;
    offset.x += phase.sin() * 0.0045 * speed;
    offset.y -= phase.sin().powi(2) * 0.004 * speed;
    roll += phase.sin() * 0.03 * speed;
    // Breathing, so a still gun is not dead.
    offset.y += (time * 1.7).sin() * 0.0008;

    // Sway: the gun trails the turn, swinging against it a touch.
    yaw += sway.yaw.clamp(-SWAY_LIMIT, SWAY_LIMIT);
    pitch += sway.pitch.clamp(-SWAY_LIMIT, SWAY_LIMIT);
    offset.x += sway.yaw.clamp(-SWAY_LIMIT, SWAY_LIMIT) * 0.06;
    offset.y += sway.pitch.clamp(-SWAY_LIMIT, SWAY_LIMIT) * 0.06;

    // Recoil: shoved back into the hand and the muzzle flips up. The kick
    // eases out so the snap is instant and the recovery smooth.
    let r = me.recoil.clamp(0.0, 1.0);
    let r = r * r * (2.0 - r);
    offset.z += r * 0.012 * l.kick.min(1.2);
    pitch += r * 0.16 * l.kick;
    roll -= r * 0.04 * l.kick;

    // Stance: from standing (0) through a crouch to prone (1), read off the
    // eased eye height so the gun glides with the camera. Lying down it
    // sits lower and cants over, resting on its side.
    let down =
        ((EYE_HEIGHT - me.eye_height) / (EYE_HEIGHT - Stance::Prone.eye_height())).clamp(0.0, 1.0);
    offset.y -= down * 0.012;
    offset.x -= down * 0.006;
    roll += down * down * 0.22;

    // A jump: the gun lags the body, dipping on the way up and floating up
    // as it falls.
    let lag = (me.vertical_speed * 0.004).clamp(-0.012, 0.012);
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

    // Lowering moves also draw the gun back a little, so it drops out of
    // frame the way a gun held close would.

    // Reload: drop and roll the gun inward, a jolt as the magazine seats,
    // then bring it back.
    if let Some(p) = me.reload {
        let p = p.clamp(0.0, 1.0);
        let down = smooth((p / 0.25).min(1.0)) * smooth(((1.0 - p) / 0.2).min(1.0));
        let seat = (-((p - 0.62) / 0.05).powi(2)).exp();
        offset.y -= down * 0.026 + seat * 0.005;
        offset.z += down * 0.012 + seat * 0.003;
        offset.x -= down * 0.01;
        pitch -= down * 0.32 - seat * 0.08;
        roll += down * 0.5;
    }

    // Raise: swings up from below the frame after a switch.
    if let Some(p) = me.raise {
        let e = (1.0 - p.clamp(0.0, 1.0)).powi(2);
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
    let reach = corners(l.min, l.max)
        .iter()
        .map(|&c| pose.transform_point3(c).length())
        .fold(0.0, f32::max);
    if reach > FIT {
        Mat4::from_scale(Vec3::splat(FIT / reach)) * pose
    } else {
        pose
    }
}

/// What the gun is shrunk to when a pose would take it past [`REACH`].
const FIT: f32 = REACH * 0.96;

/// Model space to world space.
pub fn world_pose(me: &LocalPlayer, eye: Vec3, sway: Sway, time: f32) -> Mat4 {
    camera_frame(eye, me.yaw, me.pitch) * view_pose(me, sway, time)
}

/// Where this player's shots visibly leave from, in world space.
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

    fn poses() -> Vec<LocalPlayer> {
        let mut out = Vec::new();
        for weapon in ALL_WEAPONS {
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
        out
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
                },
                Sway {
                    yaw: -1.0,
                    pitch: -1.0,
                },
            ] {
                let pose = view_pose(&me, sway, 0.8);
                for corner in corners(l.min, l.max) {
                    let p = pose.transform_point3(corner);
                    assert!(
                        p.length() < REACH,
                        "{:?} reaches {} (recoil {} reload {:?} raise {:?})",
                        me.weapon,
                        p.length(),
                        me.recoil,
                        me.reload,
                        me.raise
                    );
                    // The grip may swing back past the near plane while the
                    // gun is lowered, but only well below the frame (even at
                    // a 110 degree view), where the clipping cannot be seen.
                    assert!(
                        p.z < -0.012 || p.y < -0.03,
                        "{:?} cut by the near plane in view at {p} (recoil {} reload {:?} raise {:?} sway {:?})",
                        me.weapon,
                        me.recoil,
                        me.reload,
                        me.raise,
                        sway
                    );
                }
                // And in world space, around the real eye.
                let world = world_pose(&me, me.eye(), sway, 0.8);
                for corner in corners(l.min, l.max) {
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
    fn angle_delta_wraps() {
        assert!((angle_delta(0.1, 2.0 * PI - 0.1) - 0.2).abs() < 1e-5);
        assert!((angle_delta(-3.0, 3.0) - (2.0 * PI - 6.0)).abs() < 1e-5);
    }
}
