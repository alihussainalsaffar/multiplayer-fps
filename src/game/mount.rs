//! Mounting a weapon on cover, and the melee strike.
//!
//! The walls here are full height, so there is no waist-high cover to rest a
//! gun on; the mount is the side mount: standing (or crouched) right beside a
//! wall edge - a doorway, a corridor corner - and aiming past it, the gun is
//! braced against the edge. Client and server run the same test, so a mount
//! the geometry does not allow is never honoured.

use macroquad::math::Vec2;

use super::trace::wall_distance;
use super::weapons::aim_dir;
use super::EYE_HEIGHT;
use crate::maze::Maze;

/// The wall beside the player must be this close (tiles, from their centre).
pub const MOUNT_REACH: f32 = 0.5;
/// And the view past the edge must be open for at least this far.
pub const MOUNT_CLEAR: f32 = 1.5;
/// Once mounted, the aim can swing this far either way from where the mount
/// started (radians), and tilt this far up or down.
pub const MOUNT_YAW_ARC: f32 = 1.0;
pub const MOUNT_PITCH_ARC: f32 = 0.45;
/// Mounted shots keep this share of the aimed spread.
pub const MOUNT_SPREAD: f32 = 0.55;
/// Mounted, a scope's sway and the gun's kick keep these shares.
pub const MOUNT_SWAY: f32 = 0.12;
pub const MOUNT_RECOIL: f32 = 0.35;

/// Which side the bracing edge is on, seen along the aim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MountSide {
    Left,
    Right,
}

/// Can a player at (x, y) looking along `yaw` mount here, and on which side?
/// Needs a wall within MOUNT_REACH beside them (perpendicular to the aim)
/// and an open view ahead, so the gun rests on an edge while looking past
/// it. A wall straight ahead is not a mount: there is nothing to aim at.
pub fn mount_side(maze: &Maze, (x, y): (f32, f32), yaw: f32) -> Option<MountSide> {
    let eye = macroquad::math::vec3(x, EYE_HEIGHT, y);
    if wall_distance(maze, eye, aim_dir(yaw, 0.0), MOUNT_CLEAR + 0.1) < MOUNT_CLEAR {
        return None;
    }
    let side = |turn: f32| wall_distance(maze, eye, aim_dir(yaw + turn, 0.0), MOUNT_REACH + 0.05) <= MOUNT_REACH;
    // Left is a quarter turn anticlockwise from the aim in maze terms: with
    // x right and y down the screen, that is yaw - pi/2.
    let half = std::f32::consts::FRAC_PI_2;
    match (side(-half), side(half)) {
        (true, _) => Some(MountSide::Left),
        (false, true) => Some(MountSide::Right),
        _ => None,
    }
}

/// Keep a mounted aim inside the arc around where the mount began.
pub fn clamp_to_arc(mount_yaw: f32, yaw: f32, pitch: f32) -> (f32, f32) {
    let tau = std::f32::consts::TAU;
    let off = (yaw - mount_yaw + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI;
    (
        mount_yaw + off.clamp(-MOUNT_YAW_ARC, MOUNT_YAW_ARC),
        pitch.clamp(-MOUNT_PITCH_ARC, MOUNT_PITCH_ARC),
    )
}

// ------------------------------------------------------------------ melee

/// How far a melee strike reaches (tiles, centre to centre), including the
/// short lunge toward a target.
pub const MELEE_RANGE: f32 = 1.4;
/// Half-angle of the strike's cone, radians.
pub const MELEE_CONE: f32 = 0.6;
/// Damage from the front: two strikes put a fresh player down.
pub const MELEE_DAMAGE: i32 = 55;
// Two front strikes put a fresh player down: checked when compiling.
const _: () = assert!(MELEE_DAMAGE * 2 >= super::MAX_HEALTH);
/// From behind it is over at once.
pub const MELEE_BACKSTAB_DAMAGE: i32 = 200;
/// A strike counts as from behind when the attacker is within this angle
/// of straight behind the target's facing.
pub const BACKSTAB_ARC: f32 = 1.1;
/// Seconds between strikes.
pub const MELEE_COOLDOWN: f32 = 0.8;
/// How long the strike itself takes (the gun can't fire meanwhile).
pub const MELEE_TIME: f32 = 0.35;
/// How far the lunge carries the attacker toward a target in reach.
pub const MELEE_LUNGE: f32 = 0.45;

/// Is `target` (x, y, facing yaw) inside the strike of an attacker at `from`
/// swinging along `yaw`? Returns the damage if so: backstab or not. Walls
/// are the caller's to check (clear line).
pub fn melee_damage(from: Vec2, yaw: f32, target: Vec2, target_yaw: f32) -> Option<i32> {
    let to = target - from;
    let distance = to.length();
    if !(0.01..=MELEE_RANGE).contains(&distance) {
        return None;
    }
    let angle = angle_between(yaw, to.y.atan2(to.x));
    // Close up the cone widens: a body right in front fills the view.
    let cone = MELEE_CONE + (0.35 / distance).atan();
    if angle.abs() > cone {
        return None;
    }
    // The target's back faces the attacker when the direction from the target
    // to the attacker is opposite to where the target looks.
    let back = angle_between(target_yaw, (from - target).y.atan2((from - target).x)).abs();
    Some(if back > std::f32::consts::PI - BACKSTAB_ARC {
        MELEE_BACKSTAB_DAMAGE
    } else {
        MELEE_DAMAGE
    })
}

fn angle_between(from: f32, to: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    (to - from + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI
}

/// Where the lunge carries the attacker: toward the target, stopping short
/// of their body. None when there is no target in reach.
pub fn lunge_to(from: Vec2, target: Vec2) -> Vec2 {
    let to = target - from;
    let distance = to.length();
    let step = (distance - 0.55).clamp(0.0, MELEE_LUNGE);
    from + to.normalize_or_zero() * step
}

#[cfg(test)]
mod tests {
    use super::*;
    use macroquad::math::vec2;

    /// A corridor running along x, with a doorway: the wall column at x = 5
    /// has a gap at y = 2.
    ///
    /// ```text
    /// ##########
    /// #....#...#
    /// #........#
    /// #....#...#
    /// ##########
    /// ```
    fn doorway() -> Maze {
        Maze::decode("##########|#....#...#|#........#|#....#...#|##########").unwrap()
    }

    #[test]
    fn a_wall_edge_beside_the_player_with_a_clear_view_is_a_mount() {
        let maze = doorway();
        // Standing in the doorway's gap, right against the edge of the column
        // above, looking along the corridor to the right.
        let side = mount_side(&maze, (5.5, 2.4), 0.0);
        assert!(side.is_some());
        // In the middle of an open room, nothing to brace on.
        assert_eq!(mount_side(&maze, (2.5, 2.0), 0.0), None);
        // Nose to a wall: nothing to aim at.
        assert_eq!(mount_side(&maze, (4.6, 1.5), 0.0), None);
    }

    #[test]
    fn the_mounted_aim_stays_inside_its_arc() {
        let (yaw, pitch) = clamp_to_arc(0.0, 2.0, -1.0);
        assert!((yaw - MOUNT_YAW_ARC).abs() < 1e-6);
        assert!((pitch + MOUNT_PITCH_ARC).abs() < 1e-6);
        // Across the wrap-around.
        let (yaw, _) = clamp_to_arc(3.0, -3.0, 0.0);
        assert!((yaw - (3.0 + (std::f32::consts::TAU - 6.0))).abs() < 1e-5);
    }

    #[test]
    fn a_strike_hits_in_front_in_reach_and_kills_from_behind() {
        let me = vec2(0.0, 0.0);
        let ahead = vec2(1.0, 0.0);
        // Facing me: an ordinary hit.
        assert_eq!(melee_damage(me, 0.0, ahead, std::f32::consts::PI), Some(MELEE_DAMAGE));
        // Facing away: a backstab.
        assert_eq!(melee_damage(me, 0.0, ahead, 0.0), Some(MELEE_BACKSTAB_DAMAGE));
        // Out of reach, or behind me: nothing.
        assert_eq!(melee_damage(me, 0.0, vec2(2.0, 0.0), 0.0), None);
        assert_eq!(melee_damage(me, 0.0, vec2(-1.0, 0.0), 0.0), None);
    }

    #[test]
    fn the_lunge_stops_short_of_the_target() {
        let end = lunge_to(vec2(0.0, 0.0), vec2(1.2, 0.0));
        assert!((end.x - MELEE_LUNGE).abs() < 1e-6);
        let close = lunge_to(vec2(0.0, 0.0), vec2(0.5, 0.0));
        assert_eq!(close, vec2(0.0, 0.0));
    }
}
