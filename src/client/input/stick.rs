//! Turning raw stick positions into movement and look that feel right.
//!
//! The deadzone is radial: one circle around the centre, not a cross of two
//! per-axis bands. Per-axis deadzones snap a slightly-off-diagonal push onto
//! the nearest axis and square off the edge; a radial one keeps every
//! direction reachable. Past the deadzone the magnitude is rescaled so the
//! output starts from zero instead of jumping to the deadzone's size.

use macroquad::math::Vec2;

/// Radians per second of turn at full deflection and sensitivity 1: a half
/// turn in just under a second.
pub const LOOK_YAW_SPEED: f32 = 3.4;
/// Up and down is a shorter range, so it runs slower for the same push.
pub const LOOK_PITCH_SPEED: f32 = 2.2;

/// Remove the deadzone and rescale: inside `inner` is zero, at `outer` and
/// beyond is full, and the direction is kept exactly.
pub fn radial_deadzone(raw: Vec2, inner: f32, outer: f32) -> Vec2 {
    let magnitude = raw.length();
    if !magnitude.is_finite() || magnitude <= inner {
        return Vec2::ZERO;
    }
    let span = (outer - inner).max(0.01);
    let scaled = ((magnitude - inner) / span).clamp(0.0, 1.0);
    raw / magnitude * scaled
}

/// Raise the magnitude to `exponent`, keeping the direction. Above 1 the
/// first part of the throw becomes finer (precise aim) while full
/// deflection still turns at full speed.
pub fn response_curve(v: Vec2, exponent: f32) -> Vec2 {
    let magnitude = v.length();
    if magnitude <= 0.0 {
        return Vec2::ZERO;
    }
    let curved = magnitude.min(1.0).powf(exponent.max(0.1));
    v / magnitude * curved
}

/// Extra turn speed when the look stick is held at the edge, so turning
/// around does not take forever while fine aim stays slow. It ramps in after
/// a short delay: a flick to the edge and back should not trigger it.
#[derive(Debug, Clone, Copy, Default)]
pub struct TurnBoost {
    held: f32,
}

/// How far out the stick must be to count as "at the edge".
const BOOST_EDGE: f32 = 0.92;
const BOOST_DELAY: f32 = 0.12;
const BOOST_RAMP: f32 = 0.35;

impl TurnBoost {
    /// `look` is the processed look stick (after deadzone and curve). The
    /// result multiplies the turn rate: 1 normally, up to `1 + strength`.
    pub fn update(&mut self, look: Vec2, dt: f32, strength: f32) -> f32 {
        let turning = look.length() >= BOOST_EDGE && look.x.abs() > 0.7;
        if turning {
            self.held += dt;
        } else {
            self.held = 0.0;
        }
        let ramp = ((self.held - BOOST_DELAY) / BOOST_RAMP).clamp(0.0, 1.0);
        // Smoothstep so the boost eases in rather than lurching.
        1.0 + strength.max(0.0) * ramp * ramp * (3.0 - 2.0 * ramp)
    }

    pub fn reset(&mut self) {
        self.held = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use macroquad::math::vec2;

    const INNER: f32 = 0.15;
    const OUTER: f32 = 0.95;

    #[test]
    fn inside_the_deadzone_is_exactly_zero() {
        assert_eq!(radial_deadzone(vec2(0.1, 0.1), INNER, OUTER), Vec2::ZERO);
        assert_eq!(radial_deadzone(vec2(0.0, -0.15), INNER, OUTER), Vec2::ZERO);
        assert_eq!(radial_deadzone(vec2(f32::NAN, 0.0), INNER, OUTER), Vec2::ZERO);
    }

    #[test]
    fn just_outside_the_deadzone_is_small_not_a_jump() {
        let v = radial_deadzone(vec2(INNER + 0.01, 0.0), INNER, OUTER);
        assert!(v.x > 0.0 && v.x < 0.02, "{v:?}");
    }

    #[test]
    fn full_deflection_is_one_and_past_the_outer_ring_clamps() {
        let v = radial_deadzone(vec2(0.0, OUTER), INNER, OUTER);
        assert!((v.length() - 1.0).abs() < 1e-5);
        let over = radial_deadzone(vec2(1.0, 1.0), INNER, OUTER);
        assert!((over.length() - 1.0).abs() < 1e-5, "square gates still give a circle");
    }

    #[test]
    fn the_diagonal_stays_circular_and_keeps_its_direction() {
        let raw = vec2(0.5, 0.5);
        let v = radial_deadzone(raw, INNER, OUTER);
        assert!((v.x - v.y).abs() < 1e-6, "no snapping to an axis");
        // Same output magnitude as a straight push of the same length.
        let straight = radial_deadzone(vec2(raw.length(), 0.0), INNER, OUTER);
        assert!((v.length() - straight.length()).abs() < 1e-5);
        // A shallow angle stays shallow instead of snapping to the axis, as a
        // per-axis deadzone would do with its 0.08 < INNER component.
        let shallow = radial_deadzone(vec2(0.6, 0.08), INNER, OUTER);
        assert!(shallow.y > 0.0);
    }

    #[test]
    fn the_response_curve_is_monotonic_and_keeps_the_ends() {
        for exponent in [1.0, 1.5, 2.0, 3.0] {
            let mut last = -1.0;
            for i in 0..=100 {
                let x = i as f32 / 100.0;
                let y = response_curve(vec2(x, 0.0), exponent).x;
                assert!(y >= last, "exponent {exponent} at {x}");
                last = y;
            }
            assert!((response_curve(vec2(0.0, 1.0), exponent).y - 1.0).abs() < 1e-6);
            assert_eq!(response_curve(Vec2::ZERO, exponent), Vec2::ZERO);
        }
        // Above 1 the middle is finer than linear.
        assert!(response_curve(vec2(0.5, 0.0), 2.0).x < 0.5);
    }

    #[test]
    fn the_turn_boost_waits_then_ramps_and_drops_when_released() {
        let mut boost = TurnBoost::default();
        let edge = vec2(1.0, 0.0);
        assert_eq!(boost.update(edge, 0.05, 0.8), 1.0, "a flick gets nothing");
        let mut last = 1.0;
        for _ in 0..20 {
            let m = boost.update(edge, 0.05, 0.8);
            assert!(m >= last);
            last = m;
        }
        assert!((last - 1.8).abs() < 1e-4, "full boost after the ramp: {last}");
        assert_eq!(boost.update(vec2(0.5, 0.0), 0.05, 0.8), 1.0);
        // Looking up at the edge is not a turn.
        let mut up = TurnBoost::default();
        for _ in 0..20 {
            assert_eq!(up.update(vec2(0.0, 1.0), 0.05, 0.8), 1.0);
        }
    }
}
