//! Where a shot's pellets end, for drawing only.
//!
//! The server decides damage; this only has to put tracers and impacts where
//! the player expects them. It runs the same wall trace the server does, with
//! the same pellet pattern (the seed travels with the shot), so a tracer hits
//! the wall where the bullet really went.

use macroquad::math::{vec3, Vec3};

use crate::game::trace::{ray_target, wall_distance, Target};
use crate::game::WALL_HEIGHT;
use crate::maze::Maze;

/// How one pellet ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PelletEnd {
    pub end: Vec3,
    /// Outward normal of the surface it struck; None when it ran out of range
    /// in open air (nothing to spark on).
    pub surface: Option<Vec3>,
    /// First player it crossed before the wall, and where.
    pub victim: Option<(u32, Vec3)>,
}

/// Trace one pellet against the walls and `targets`, everyone who could be
/// hit, posed as they are this frame (stance, jump and facing all shape the
/// hitbox, exactly as on the server); the shooter must already be left out. Without `pierce` the first body
/// stops the pellet; with it the pellet carries on to the wall and `victim`
/// only reports the first body crossed.
pub fn trace_pellet(
    maze: &Maze,
    origin: Vec3,
    dir: Vec3,
    range: f32,
    targets: impl Iterator<Item = Target>,
    pierce: bool,
) -> PelletEnd {
    let wall = wall_distance(maze, origin, dir, range);
    let victim = targets
        .filter_map(|t| {
            ray_target(origin, dir, &t)
                .filter(|&(distance, _)| distance <= wall)
                .map(|(distance, _)| (t.id, distance))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1));

    let at = |d: f32| origin + dir * d;
    match victim {
        Some((id, distance)) if !pierce => PelletEnd {
            end: at(distance),
            surface: None,
            victim: Some((id, at(distance))),
        },
        _ => PelletEnd {
            end: at(wall),
            surface: (wall < range - 1e-3).then(|| surface_normal(at(wall), dir)),
            victim: victim.map(|(id, d)| (id, at(d))),
        },
    }
}

/// Outward normal of the maze surface a ray travelling along `dir` struck
/// at `point`. Floor and ceiling are planes; walls lie on integer x or z, and
/// whichever the point sits closer to is the face it hit.
pub fn surface_normal(point: Vec3, dir: Vec3) -> Vec3 {
    const EDGE: f32 = 1e-3;
    if point.y <= EDGE {
        return Vec3::Y;
    }
    if point.y >= WALL_HEIGHT - EDGE {
        return Vec3::NEG_Y;
    }
    let off_x = (point.x - point.x.round()).abs();
    let off_z = (point.z - point.z.round()).abs();
    if off_x <= off_z {
        vec3(-dir.x.signum(), 0.0, 0.0)
    } else {
        vec3(0.0, 0.0, -dir.z.signum())
    }
}

/// Keep a mark of half-extent `radius` on the one wall face it landed on,
/// so it never hangs off an outside corner into the air or over the top of
/// a wall. Walls are one cell wide and `WALL_HEIGHT` tall; a mark too big
/// for its face is shrunk to fit. Floors and ceilings are left alone: any
/// overhang there runs under a wall, where the wall itself hides it.
/// Returns the (possibly nudged) centre and the (possibly reduced) radius.
pub fn fit_on_face(point: Vec3, normal: Vec3, radius: f32) -> (Vec3, f32) {
    if normal.y.abs() > 0.5 {
        return (point, radius);
    }
    let r = radius.min(0.5).min(WALL_HEIGHT * 0.5);
    let fit = |a: f32, low: f32, high: f32| a.clamp(low + r, high - r);
    let y = fit(point.y, 0.0, WALL_HEIGHT);
    let at = if normal.x.abs() > 0.5 {
        let cell = point.z.floor();
        vec3(point.x, y, fit(point.z, cell, cell + 1.0))
    } else {
        let cell = point.x.floor();
        vec3(fit(point.x, cell, cell + 1.0), y, point.z)
    };
    (at, r)
}

/// The nearest maze surface to `point` within `reach`, as (point on it,
/// outward normal): where an explosion leaves its scorch mark.
pub fn nearest_surface(maze: &Maze, point: Vec3, reach: f32) -> Option<(Vec3, Vec3)> {
    let dirs = [
        Vec3::NEG_Y,
        Vec3::Y,
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Z,
        Vec3::NEG_Z,
    ];
    dirs.iter()
        .map(|&dir| (dir, wall_distance(maze, point, dir, reach)))
        .filter(|&(_, d)| d < reach - 1e-3)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(dir, d)| (point + dir * d, -dir))
}

/// How hard an explosion `distance` away shakes the camera, 0..1: full at
/// point blank, easing to nothing at `SHAKE_RADIUS`.
pub fn explosion_shake(distance: f32) -> f32 {
    let t = (1.0 - distance / SHAKE_RADIUS).clamp(0.0, 1.0);
    t * t
}

/// Beyond this an explosion is heard but not felt.
pub const SHAKE_RADIUS: f32 = 9.0;

/// Where another player's gun muzzle roughly is, from their eye and aim: out
/// in front, a little right and below. Their tracers start here rather than
/// in the middle of their head.
pub fn remote_muzzle(eye: Vec3, yaw: f32, pitch: f32) -> Vec3 {
    muzzle_offset(eye, yaw, pitch, vec3(0.08, -0.13, 0.3))
}

/// The same for a shot fired with the sights up (`Shot::aimed`): the rig
/// then holds the gun at the cheek (see `rig::ADS_*`), so the muzzle is
/// further in and nearly at eye height.
pub fn remote_aimed_muzzle(eye: Vec3, yaw: f32, pitch: f32) -> Vec3 {
    muzzle_offset(eye, yaw, pitch, vec3(0.06, -0.03, 0.34))
}

/// `eye` moved `offset` (right, up, forward) in the frame of an aim.
fn muzzle_offset(eye: Vec3, yaw: f32, pitch: f32, offset: Vec3) -> Vec3 {
    let forward = crate::game::weapons::aim_dir(yaw, pitch);
    let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = right.cross(forward);
    eye + right * offset.x + up * offset.y + forward * offset.z
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 7x3 room: open cells x 1..=5 on row 1, walls all round.
    fn corridor() -> Maze {
        let mut maze = Maze::solid(7, 3);
        for x in 1..=5 {
            maze.set_wall(x, 1, false);
        }
        maze
    }

    #[test]
    fn a_pellet_down_the_corridor_ends_on_the_far_wall() {
        let maze = corridor();
        let origin = vec3(1.5, 0.64, 1.5);
        let end = trace_pellet(&maze, origin, Vec3::X, 40.0, std::iter::empty(), false);
        assert!(
            (end.end - vec3(6.0, 0.64, 1.5)).length() < 1e-4,
            "{}",
            end.end
        );
        assert_eq!(end.surface, Some(Vec3::NEG_X));
        assert_eq!(end.victim, None);
    }

    #[test]
    fn a_body_in_the_way_stops_the_pellet_unless_it_pierces() {
        let maze = corridor();
        let origin = vec3(1.5, 0.4, 1.5);
        let targets = [Target::standing(7, 3.5, 1.5), Target::standing(9, 4.5, 1.5)];
        let stopped = trace_pellet(&maze, origin, Vec3::X, 40.0, targets.into_iter(), false);
        // The body cylinder has radius 0.26, so the front of player 7.
        assert!(
            (stopped.end.x - (3.5 - 0.26)).abs() < 1e-3,
            "{}",
            stopped.end
        );
        assert_eq!(stopped.victim.map(|v| v.0), Some(7));
        assert_eq!(stopped.surface, None);

        let through = trace_pellet(&maze, origin, Vec3::X, 40.0, targets.into_iter(), true);
        assert!((through.end.x - 6.0).abs() < 1e-3);
        assert_eq!(through.victim.map(|v| v.0), Some(7), "first body crossed");
        assert!(through.surface.is_some());
    }

    #[test]
    fn nobody_behind_a_wall_is_hit() {
        let maze = corridor();
        let origin = vec3(1.5, 0.4, 1.5);
        // Standing past the far wall, in line with the shot.
        let end = trace_pellet(
            &maze,
            origin,
            Vec3::X,
            40.0,
            [Target::standing(3, 6.5, 1.5)].into_iter(),
            false,
        );
        assert_eq!(end.victim, None);
    }

    #[test]
    fn a_shot_over_a_prone_player_flies_on() {
        let maze = corridor();
        // Level at standing chest height: it hits a standing body...
        let origin = vec3(1.5, 0.45, 1.5);
        let standing = trace_pellet(
            &maze,
            origin,
            Vec3::X,
            40.0,
            [Target::standing(4, 3.5, 1.5)].into_iter(),
            false,
        );
        assert_eq!(standing.victim.map(|v| v.0), Some(4));
        // ...but passes over the same player lying down, to the wall.
        let prone = Target {
            stance: crate::game::Stance::Prone,
            ..Target::standing(4, 3.5, 1.5)
        };
        let over = trace_pellet(&maze, origin, Vec3::X, 40.0, [prone].into_iter(), false);
        assert_eq!(over.victim, None);
        assert!(over.surface.is_some());
        // And a jumping player is hit higher up.
        let high = vec3(1.5, 0.95, 1.5);
        let jumping = Target {
            lift: 0.4,
            ..Target::standing(4, 3.5, 1.5)
        };
        let hit = trace_pellet(&maze, high, Vec3::X, 40.0, [jumping].into_iter(), false);
        assert_eq!(hit.victim.map(|v| v.0), Some(4));
    }

    #[test]
    fn out_of_range_in_open_air_has_no_surface() {
        let maze = corridor();
        let end = trace_pellet(
            &maze,
            vec3(1.5, 0.64, 1.5),
            Vec3::X,
            2.0,
            std::iter::empty(),
            false,
        );
        assert!((end.end.x - 3.5).abs() < 1e-4);
        assert_eq!(end.surface, None);
    }

    #[test]
    fn all_six_face_orientations_give_outward_normals() {
        // Hit points exactly on each kind of boundary, with the ray that
        // would arrive there.
        let cases = [
            (vec3(3.0, 0.5, 1.4), vec3(1.0, 0.0, 0.2), Vec3::NEG_X),
            (vec3(1.0, 0.5, 1.6), vec3(-1.0, 0.0, 0.3), Vec3::X),
            (vec3(2.3, 0.4, 2.0), vec3(0.1, 0.0, 1.0), Vec3::NEG_Z),
            (vec3(2.7, 0.4, 1.0), vec3(0.2, 0.0, -1.0), Vec3::Z),
            (vec3(2.5, 0.0, 1.5), vec3(0.3, -1.0, 0.0), Vec3::Y),
            (
                vec3(2.5, WALL_HEIGHT, 1.5),
                vec3(0.3, 1.0, 0.0),
                Vec3::NEG_Y,
            ),
        ];
        for (point, dir, want) in cases {
            assert_eq!(surface_normal(point, dir.normalize()), want, "at {point}");
        }
        // And from real traces into each wall of a room.
        let mut maze = Maze::solid(5, 5);
        maze.set_wall(2, 2, false);
        let centre = vec3(2.5, 0.6, 2.5);
        for (dir, want) in [
            (Vec3::X, Vec3::NEG_X),
            (Vec3::NEG_X, Vec3::X),
            (Vec3::Z, Vec3::NEG_Z),
            (Vec3::NEG_Z, Vec3::Z),
            (vec3(0.1, -1.0, 0.1).normalize(), Vec3::Y),
            (vec3(0.1, 1.0, -0.1).normalize(), Vec3::NEG_Y),
        ] {
            let end = trace_pellet(&maze, centre, dir, 40.0, std::iter::empty(), false);
            assert_eq!(end.surface, Some(want), "shooting along {dir}");
        }
    }

    #[test]
    fn marks_are_kept_on_their_own_face() {
        // A hole near the right edge of a face along z is pulled in.
        let (at, r) = fit_on_face(vec3(3.0, 0.5, 1.99), Vec3::NEG_X, 0.03);
        assert!((at.z - 1.97).abs() < 1e-5 && at.x == 3.0 && r == 0.03);
        // Near the top and bottom of the wall.
        let (at, _) = fit_on_face(vec3(3.0, WALL_HEIGHT - 0.01, 1.5), Vec3::NEG_X, 0.05);
        assert!((at.y - (WALL_HEIGHT - 0.05)).abs() < 1e-5);
        let (at, _) = fit_on_face(vec3(1.2, 0.0, 4.0), Vec3::Z, 0.05);
        assert!((at.x - 1.2).abs() < 1e-5 && (at.y - 0.05).abs() < 1e-5);
        // Too big for a face: shrunk to fit, centred.
        let (at, r) = fit_on_face(vec3(3.0, 0.3, 1.1), Vec3::X, 0.8);
        assert!(r <= 0.5 && (at.z - 1.5).abs() < 1e-5);
        // Floors are left as they are.
        let floor = vec3(2.95, 0.0, 2.02);
        assert_eq!(fit_on_face(floor, Vec3::Y, 0.6), (floor, 0.6));
    }

    #[test]
    fn floor_ceiling_and_side_walls_give_their_normals() {
        let maze = corridor();
        let origin = vec3(2.5, 0.64, 1.5);
        let down = vec3(0.3, -1.0, 0.0).normalize();
        let floor = trace_pellet(&maze, origin, down, 40.0, std::iter::empty(), false);
        assert_eq!(floor.surface, Some(Vec3::Y));
        let up = vec3(0.3, 1.0, 0.0).normalize();
        assert_eq!(
            trace_pellet(&maze, origin, up, 40.0, std::iter::empty(), false).surface,
            Some(Vec3::NEG_Y)
        );
        let side = vec3(0.2, 0.0, 1.0).normalize();
        let hit = trace_pellet(&maze, origin, side, 40.0, std::iter::empty(), false);
        assert_eq!(hit.surface, Some(Vec3::NEG_Z));
        assert!((hit.end.z - 2.0).abs() < 1e-4);
    }

    #[test]
    fn explosions_shake_less_with_distance() {
        assert!((explosion_shake(0.0) - 1.0).abs() < 1e-6);
        let mut last = 1.0;
        for step in 1..=20 {
            let shake = explosion_shake(step as f32 * 0.5);
            assert!(shake <= last, "shake rose with distance");
            last = shake;
        }
        assert!(explosion_shake(2.0) > explosion_shake(6.0));
        assert_eq!(explosion_shake(SHAKE_RADIUS), 0.0);
        assert_eq!(explosion_shake(50.0), 0.0);
    }

    #[test]
    fn scorch_marks_find_the_closest_surface() {
        let maze = corridor();
        // Low over the floor, far from the walls.
        let (at, normal) = nearest_surface(&maze, vec3(3.5, 0.1, 1.5), 1.0).unwrap();
        assert_eq!(normal, Vec3::Y);
        assert!(at.y.abs() < 1e-4);
        // Against the far wall.
        let (at, normal) = nearest_surface(&maze, vec3(5.9, 0.5, 1.5), 1.0).unwrap();
        assert_eq!(normal, Vec3::NEG_X);
        assert!((at.x - 6.0).abs() < 1e-4);
    }

    #[test]
    fn an_aimed_remote_muzzle_is_higher_and_further_in() {
        let eye = vec3(3.0, 0.64, 3.0);
        let (hip, aimed) = (
            remote_muzzle(eye, 0.4, 0.1),
            remote_aimed_muzzle(eye, 0.4, 0.1),
        );
        let forward = crate::game::weapons::aim_dir(0.4, 0.1);
        let off_axis = |p: Vec3| {
            let to = p - eye;
            (to - forward * to.dot(forward)).length()
        };
        assert!(off_axis(aimed) < off_axis(hip) * 0.6);
        assert!(aimed.y > hip.y && (aimed - eye).dot(forward) > 0.3);
    }

    #[test]
    fn a_remote_muzzle_sits_ahead_right_and_below_the_eye() {
        let eye = vec3(3.0, 0.64, 3.0);
        let muzzle = remote_muzzle(eye, 0.0, 0.0);
        assert!(muzzle.x > eye.x + 0.2, "ahead along +X");
        assert!(muzzle.y < eye.y, "below");
        // Facing +X, the player's right is +Z.
        assert!(muzzle.z > eye.z, "to the right");
    }
}
