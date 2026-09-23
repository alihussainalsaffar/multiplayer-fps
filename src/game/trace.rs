//! Rays through the world: walls, floor, ceiling and player hitboxes.
//!
//! The server decides every hit with these, from the shooter's eye along the
//! aim the client sent. So what the crosshair was over is what gets hit, and a
//! client can claim nothing: it only says where it was aiming.

use macroquad::math::{vec2, vec3, Vec2, Vec3};

use super::{Stance, WALL_HEIGHT};
use crate::maze::Maze;

/// The body is an upright cylinder from the floor to the shoulders...
pub const BODY_RADIUS: f32 = 0.26;
pub const BODY_TOP: f32 = 0.60;
/// ...with a sphere for a head on top. Hitting the sphere is a headshot.
pub const HEAD_CENTER: f32 = 0.69;
pub const HEAD_RADIUS: f32 = 0.12;
/// Lying prone the body is a flat box along the facing instead: from the
/// shoulders this far ahead of the player's (x, y)...
pub const PRONE_BODY_FRONT: f32 = 0.15;
/// ...back to the feet this far behind it...
pub const PRONE_BODY_BACK: f32 = 0.45;
/// ...this wide either side, and `Stance::Prone.body_top()` high. It is only
/// ever hit-tested: it never blocks movement, so it may poke into a wall.
pub const PRONE_HALF_WIDTH: f32 = 0.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Body,
    Head,
}

/// A player as the tracer sees them: an id, where they stand and how.
#[derive(Debug, Clone, Copy)]
pub struct Target {
    pub id: u32,
    /// Maze coordinates: world x and world z.
    pub x: f32,
    pub y: f32,
    /// Standing, crouched or prone: the hitbox shrinks with it.
    pub stance: Stance,
    /// Feet above the floor, mid-jump.
    pub lift: f32,
    /// Facing, radians: `(cos yaw, sin yaw)` in the maze plane. A leaning or
    /// lying body is laid out along it.
    pub yaw: f32,
}

impl Target {
    /// Someone standing on the floor at (x, y), facing +x.
    pub fn standing(id: u32, x: f32, y: f32) -> Target {
        Target {
            id,
            x,
            y,
            stance: Stance::Stand,
            lift: 0.0,
            yaw: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub id: u32,
    pub distance: f32,
    pub zone: Zone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    /// How far the shot went before a wall, the floor, the ceiling or its
    /// range stopped it (or the first body, for a weapon that does not pierce).
    pub distance: f32,
    /// Players struck, nearest first.
    pub hits: Vec<Hit>,
}

/// Distance along a ray to the first wall face, floor or ceiling, capped at
/// `max`. `dir` must be a unit vector.
pub fn wall_distance(maze: &Maze, origin: Vec3, dir: Vec3, max: f32) -> f32 {
    let mut limit = max;

    // Floor and ceiling are flat planes; a ray pitched at them stops there.
    if dir.y < -1e-6 {
        limit = limit.min(-origin.y / dir.y);
    } else if dir.y > 1e-6 {
        limit = limit.min((WALL_HEIGHT - origin.y) / dir.y);
    }

    // Walls: a grid walk in the ground plane. Distances measured along the
    // flat projection convert back to the 3D ray by dividing by its length.
    let flat = vec2(dir.x, dir.z);
    let flat_length = flat.length();
    if flat_length < 1e-6 {
        return limit.max(0.0);
    }
    let wall = grid_distance(
        maze,
        vec2(origin.x, origin.z),
        flat / flat_length,
        limit * flat_length,
    );
    (wall / flat_length).min(limit).max(0.0)
}

/// Distance in the ground plane from `from` to the first wall along the unit
/// direction `dir`, capped at `max`. A DDA walk over the maze grid.
pub fn grid_distance(maze: &Maze, from: Vec2, dir: Vec2, max: f32) -> f32 {
    let mut cell = (from.x.floor() as i32, from.y.floor() as i32);
    if maze.is_wall(cell.0, cell.1) {
        return 0.0;
    }
    let step = (
        if dir.x < 0.0 { -1 } else { 1 },
        if dir.y < 0.0 { -1 } else { 1 },
    );
    let delta = vec2(
        if dir.x == 0.0 {
            f32::MAX
        } else {
            (1.0 / dir.x).abs()
        },
        if dir.y == 0.0 {
            f32::MAX
        } else {
            (1.0 / dir.y).abs()
        },
    );
    let mut side = vec2(
        if dir.x < 0.0 {
            (from.x - cell.0 as f32) * delta.x
        } else {
            (cell.0 as f32 + 1.0 - from.x) * delta.x
        },
        if dir.y < 0.0 {
            (from.y - cell.1 as f32) * delta.y
        } else {
            (cell.1 as f32 + 1.0 - from.y) * delta.y
        },
    );

    loop {
        let travelled = if side.x < side.y {
            cell.0 += step.0;
            let d = side.x;
            side.x += delta.x;
            d
        } else {
            cell.1 += step.1;
            let d = side.y;
            side.y += delta.y;
            d
        };
        if travelled >= max {
            return max;
        }
        if maze.is_wall(cell.0, cell.1) {
            return travelled;
        }
    }
}

/// True when no wall stands between two points in the ground plane.
pub fn clear_line(maze: &Maze, from: Vec2, to: Vec2) -> bool {
    let offset = to - from;
    let length = offset.length();
    if length < 1e-6 {
        return !maze.is_wall(from.x.floor() as i32, from.y.floor() as i32);
    }
    grid_distance(maze, from, offset / length, length) >= length
}

/// Nearest intersection of a ray with a standing player's hitbox, if any.
pub fn ray_player(origin: Vec3, dir: Vec3, x: f32, y: f32) -> Option<(f32, Zone)> {
    ray_target(origin, dir, &Target::standing(0, x, y))
}

/// The same for a player in any stance, with their feet `lift` above the
/// floor (mid-jump), facing +x. Prefer [`ray_target`], which knows the
/// facing: a crouching or prone head is out in front of the body.
pub fn ray_player_posed(
    origin: Vec3,
    dir: Vec3,
    x: f32,
    y: f32,
    lift: f32,
    stance: Stance,
) -> Option<(f32, Zone)> {
    let target = Target {
        stance,
        lift,
        ..Target::standing(0, x, y)
    };
    ray_target(origin, dir, &target)
}

/// Nearest intersection of a ray with a player's hitbox in their pose, as
/// drawn: the head sphere sits `head_forward()` ahead along the facing, and
/// a prone body is a flat box lying along it. A crouching or prone player
/// really is a smaller target.
pub fn ray_target(origin: Vec3, dir: Vec3, target: &Target) -> Option<(f32, Zone)> {
    let stance = target.stance;
    // Shift the ray down by the lift instead of moving the body up: the
    // shapes below stand on y = 0.
    let origin = origin - Vec3::Y * target.lift;
    let centre = vec2(target.x, target.y);
    let (sin, cos) = target.yaw.sin_cos();
    let body = if stance == Stance::Prone {
        ray_prone_body(origin, dir, centre, (cos, sin))
    } else {
        ray_cylinder(origin, dir, centre, BODY_RADIUS, stance.body_top())
    };
    let ahead = stance.head_forward();
    let head_at = vec3(
        target.x + cos * ahead,
        stance.head_center(),
        target.y + sin * ahead,
    );
    let head = ray_sphere(origin, dir, head_at, HEAD_RADIUS);
    match (body, head) {
        (Some(b), Some(h)) if h < b => Some((h, Zone::Head)),
        (Some(b), _) => Some((b, Zone::Body)),
        (None, Some(h)) => Some((h, Zone::Head)),
        (None, None) => None,
    }
}

/// Fire one ray: walls stop it, players are collected in order. Without
/// `pierce` the first player also stops it. Each target is traced in its own
/// stance and lift.
pub fn trace(
    maze: &Maze,
    origin: Vec3,
    dir: Vec3,
    range: f32,
    targets: &[Target],
    shooter: u32,
    pierce: bool,
) -> Trace {
    let wall = wall_distance(maze, origin, dir, range);
    let mut hits: Vec<Hit> = targets
        .iter()
        .filter(|t| t.id != shooter)
        .filter_map(|t| {
            ray_target(origin, dir, t)
                .filter(|&(distance, _)| distance <= wall)
                .map(|(distance, zone)| Hit {
                    id: t.id,
                    distance,
                    zone,
                })
        })
        .collect();
    hits.sort_by(|a, b| a.distance.total_cmp(&b.distance));

    if !pierce {
        hits.truncate(1);
    }
    let distance = if pierce {
        wall
    } else {
        hits.first().map_or(wall, |h| h.distance)
    };
    Trace { distance, hits }
}

/// Ray against a vertical cylinder standing on the floor, including its top.
fn ray_cylinder(origin: Vec3, dir: Vec3, center: Vec2, radius: f32, top: f32) -> Option<f32> {
    let mut best: Option<f32> = None;
    let mut consider = |t: f32| {
        if t > 1e-4 && best.is_none_or(|b| t < b) {
            best = Some(t);
        }
    };

    // The side: solve |origin.xz + t dir.xz - center|^2 = r^2 and keep roots
    // whose height lands between the floor and the top.
    let o = vec2(origin.x, origin.z) - center;
    let d = vec2(dir.x, dir.z);
    let a = d.dot(d);
    if a > 1e-9 {
        let b = 2.0 * o.dot(d);
        let c = o.dot(o) - radius * radius;
        let disc = b * b - 4.0 * a * c;
        if disc >= 0.0 {
            let root = disc.sqrt();
            for t in [(-b - root) / (2.0 * a), (-b + root) / (2.0 * a)] {
                let height = origin.y + dir.y * t;
                if (0.0..=top).contains(&height) {
                    consider(t);
                }
            }
        }
    }

    // The top cap, for a shot coming down on someone's shoulders.
    if dir.y.abs() > 1e-6 {
        let t = (top - origin.y) / dir.y;
        let at = vec2(origin.x + dir.x * t, origin.z + dir.z * t);
        if (at - center).length_squared() <= radius * radius {
            consider(t);
        }
    }
    best
}

/// Ray against a prone body: a box on the floor, `facing` (a unit vector in
/// the maze plane) running from the feet to the shoulders. The ray is turned
/// into the box's own frame, where it is a plain slab test.
fn ray_prone_body(origin: Vec3, dir: Vec3, centre: Vec2, (cos, sin): (f32, f32)) -> Option<f32> {
    // Along the facing, up, and across it.
    let local = |x: f32, y: f32, z: f32| vec3(x * cos + z * sin, y, z * cos - x * sin);
    let o = local(origin.x - centre.x, origin.y, origin.z - centre.y);
    let d = local(dir.x, dir.y, dir.z);
    let low = vec3(-PRONE_BODY_BACK, 0.0, -PRONE_HALF_WIDTH);
    let high = vec3(PRONE_BODY_FRONT, Stance::Prone.body_top(), PRONE_HALF_WIDTH);

    let (mut near, mut far) = (f32::NEG_INFINITY, f32::INFINITY);
    for axis in 0..3 {
        if d[axis].abs() < 1e-9 {
            if o[axis] < low[axis] || o[axis] > high[axis] {
                return None;
            }
            continue;
        }
        let a = (low[axis] - o[axis]) / d[axis];
        let b = (high[axis] - o[axis]) / d[axis];
        near = near.max(a.min(b));
        far = far.min(a.max(b));
    }
    if near > far || far <= 1e-4 {
        return None;
    }
    // From inside (a shooter lying on someone), the way out counts.
    Some(if near > 1e-4 { near } else { far })
}

fn ray_sphere(origin: Vec3, dir: Vec3, center: Vec3, radius: f32) -> Option<f32> {
    let o = origin - center;
    let b = o.dot(dir);
    let c = o.dot(o) - radius * radius;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let root = disc.sqrt();
    [-b - root, -b + root].into_iter().find(|&t| t > 1e-4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::weapons::aim_dir;
    use crate::game::EYE_HEIGHT;

    /// A long open corridor from x = 1 to x = 10 at y = 1, walls all round.
    fn corridor() -> Maze {
        let mut maze = Maze::solid(12, 3);
        for x in 1..11 {
            maze.set_wall(x, 1, false);
        }
        maze
    }

    fn eye(x: f32, y: f32) -> Vec3 {
        vec3(x, EYE_HEIGHT, y)
    }

    #[test]
    fn a_level_shot_down_the_corridor_stops_at_the_far_wall() {
        let maze = corridor();
        let d = wall_distance(&maze, eye(1.5, 1.5), aim_dir(0.0, 0.0), 100.0);
        // The last open cell is x = 10, so the wall face is at x = 11.
        assert!((d - 9.5).abs() < 1e-4, "{d}");
    }

    #[test]
    fn a_shot_into_the_side_wall_stops_half_a_tile_away() {
        let maze = corridor();
        let d = wall_distance(
            &maze,
            eye(3.5, 1.5),
            aim_dir(std::f32::consts::FRAC_PI_2, 0.0),
            100.0,
        );
        assert!((d - 0.5).abs() < 1e-4, "{d}");
    }

    #[test]
    fn a_shot_at_the_floor_stops_at_the_floor() {
        let maze = corridor();
        let dir = aim_dir(0.0, -0.5);
        let d = wall_distance(&maze, eye(1.5, 1.5), dir, 100.0);
        let landed = eye(1.5, 1.5) + dir * d;
        assert!(landed.y.abs() < 1e-4, "landed at height {}", landed.y);
    }

    #[test]
    fn range_caps_the_distance() {
        let maze = corridor();
        let d = wall_distance(&maze, eye(1.5, 1.5), aim_dir(0.0, 0.0), 3.0);
        assert!((d - 3.0).abs() < 1e-4);
    }

    #[test]
    fn a_player_straight_ahead_is_hit_in_the_body_and_above_that_in_the_head() {
        let (distance, zone) = ray_player(eye(1.5, 1.5), aim_dir(0.0, -0.1), 5.5, 1.5).unwrap();
        assert_eq!(zone, Zone::Body);
        assert!(distance > 3.5 && distance < 4.0);

        // Aim at the head centre from eye height.
        let from = eye(1.5, 1.5);
        let head = vec3(5.5, HEAD_CENTER, 1.5);
        let dir = (head - from).normalize();
        assert_eq!(ray_player(from, dir, 5.5, 1.5).unwrap().1, Zone::Head);
    }

    #[test]
    fn a_shot_over_a_crouching_player_misses_but_the_same_shot_hits_them_standing() {
        // Level at standing head height: above the top of a crouching head
        // (0.61), inside a standing one (0.57..0.81).
        let from = vec3(1.5, 0.66, 1.5);
        let dir = aim_dir(0.0, 0.0);
        assert!(ray_player_posed(from, dir, 3.5, 1.5, 0.0, Stance::Stand).is_some());
        assert!(ray_player_posed(from, dir, 3.5, 1.5, 0.0, Stance::Crouch).is_none());
        assert!(ray_player_posed(from, dir, 3.5, 1.5, 0.0, Stance::Prone).is_none());
    }

    #[test]
    fn a_jumping_player_is_hit_higher_up() {
        // Just above a standing head: misses on the ground, hits mid-jump.
        let from = vec3(1.5, HEAD_CENTER + HEAD_RADIUS + 0.05, 1.5);
        let dir = aim_dir(0.0, 0.0);
        assert!(ray_player_posed(from, dir, 3.5, 1.5, 0.0, Stance::Stand).is_none());
        assert!(ray_player_posed(from, dir, 3.5, 1.5, 0.3, Stance::Stand).is_some());
    }

    /// Someone at (5.5, 1.5) facing +y (towards larger maze y), in `stance`.
    fn facing_south(stance: Stance) -> Target {
        Target {
            stance,
            yaw: std::f32::consts::FRAC_PI_2,
            ..Target::standing(2, 5.5, 1.5)
        }
    }

    /// A level ray along +x at maze y = `y` and `height`.
    fn across(y: f32, height: f32) -> (Vec3, Vec3) {
        (vec3(1.5, height, y), aim_dir(0.0, 0.0))
    }

    #[test]
    fn a_shot_at_the_drawn_prone_head_out_in_front_is_a_headshot() {
        let prone = facing_south(Stance::Prone);
        let ahead = 1.5 + Stance::Prone.head_forward();
        let (from, dir) = across(ahead, Stance::Prone.head_center());
        let (distance, zone) = ray_target(from, dir, &prone).expect("hit the head");
        assert_eq!(zone, Zone::Head);
        assert!((distance - (4.0 - HEAD_RADIUS)).abs() < 0.01, "{distance}");

        // The same height over the spot the player stands on is not the head
        // any more: it is above the flat body, so it is no hit at all.
        let (from, dir) = across(1.5, Stance::Prone.head_center());
        assert_ne!(ray_target(from, dir, &prone).map(|h| h.1), Some(Zone::Head));
    }

    #[test]
    fn a_shot_along_the_legs_behind_the_spot_hits_a_prone_body() {
        let prone = facing_south(Stance::Prone);
        let (from, dir) = across(1.5 - 0.35, 0.08);
        let (distance, zone) = ray_target(from, dir, &prone).expect("hit the legs");
        assert_eq!(zone, Zone::Body);
        assert!(
            (distance - (4.0 - PRONE_HALF_WIDTH)).abs() < 0.01,
            "{distance}"
        );
        // Past the feet, or over the back, it misses.
        let (from, dir) = across(1.5 - PRONE_BODY_BACK - 0.05, 0.08);
        assert!(ray_target(from, dir, &prone).is_none());
        let (from, dir) = across(1.5 - 0.35, Stance::Prone.body_top() + 0.02);
        assert!(ray_target(from, dir, &prone).is_none());
        // A standing player's round body is nowhere near that line.
        let (from, dir) = across(1.5 - 0.35, 0.08);
        assert!(ray_target(from, dir, &facing_south(Stance::Stand)).is_none());
    }

    #[test]
    fn the_prone_body_turns_with_the_facing() {
        // Facing +x, the legs lie back towards the shooter at x < 5.5: a ray
        // down the length of the body meets the feet first.
        let prone = Target {
            stance: Stance::Prone,
            ..Target::standing(2, 5.5, 1.5)
        };
        let (from, dir) = across(1.5, 0.08);
        let (distance, zone) = ray_target(from, dir, &prone).unwrap();
        assert_eq!(zone, Zone::Body);
        assert!(
            (distance - (4.0 - PRONE_BODY_BACK)).abs() < 0.01,
            "{distance}"
        );
        // Turned the other way round, the shoulders are nearest.
        let turned = Target {
            yaw: std::f32::consts::PI,
            ..prone
        };
        let (distance, _) = ray_target(from, dir, &turned).unwrap();
        assert!(
            (distance - (4.0 - PRONE_BODY_FRONT)).abs() < 0.01,
            "{distance}"
        );
    }

    #[test]
    fn a_crouched_head_is_hit_where_the_lean_puts_it() {
        let crouched = facing_south(Stance::Crouch);
        let ahead = 1.5 + Stance::Crouch.head_forward();
        let height = Stance::Crouch.head_center();
        let (from, dir) = across(ahead, height);
        assert_eq!(ray_target(from, dir, &crouched).unwrap().1, Zone::Head);
        // Grazing the far side of the leaned head: inside it, though it
        // would pass beside a head right over the spot.
        let graze = ahead + HEAD_RADIUS - 0.02;
        assert!(graze - 1.5 > HEAD_RADIUS);
        let (from, dir) = across(graze, height);
        assert_eq!(ray_target(from, dir, &crouched).unwrap().1, Zone::Head);
        let (from, dir) = across(1.5 - HEAD_RADIUS - 0.01, height);
        assert!(
            ray_target(from, dir, &crouched).is_none(),
            "the head leaned away"
        );
    }

    #[test]
    fn a_ray_that_passes_beside_or_above_misses() {
        assert!(ray_player(eye(1.5, 1.5), aim_dir(0.0, 0.0), 5.5, 2.3).is_none());
        assert!(ray_player(eye(1.5, 1.5), aim_dir(0.0, 0.6), 5.5, 1.5).is_none());
        // Behind the shooter.
        assert!(ray_player(eye(5.5, 1.5), aim_dir(0.0, 0.0), 1.5, 1.5).is_none());
    }

    #[test]
    fn a_wall_between_shooter_and_target_blocks_the_hit() {
        let mut maze = corridor();
        maze.set_wall(4, 1, true);
        let targets = [Target::standing(2, 6.5, 1.5)];
        let shot = trace(
            &maze,
            eye(1.5, 1.5),
            aim_dir(0.0, -0.05),
            40.0,
            &targets,
            1,
            false,
        );
        assert!(shot.hits.is_empty());
        assert!((shot.distance - 2.5).abs() < 0.1);
    }

    #[test]
    fn a_normal_shot_stops_at_the_first_player_and_a_piercing_one_does_not() {
        let maze = corridor();
        let targets = [Target::standing(3, 7.5, 1.5), Target::standing(2, 4.5, 1.5)];
        let dir = aim_dir(0.0, -0.05);
        let normal = trace(&maze, eye(1.5, 1.5), dir, 40.0, &targets, 1, false);
        assert_eq!(normal.hits.len(), 1);
        assert_eq!(normal.hits[0].id, 2, "the nearer player takes the shot");
        assert!(normal.distance < 3.5);

        let pierce = trace(&maze, eye(1.5, 1.5), dir, 40.0, &targets, 1, true);
        let ids: Vec<u32> = pierce.hits.iter().map(|h| h.id).collect();
        assert_eq!(ids, vec![2, 3], "nearest first, both hit");
    }

    #[test]
    fn trace_sees_each_target_in_its_own_stance() {
        let maze = corridor();
        let from = vec3(1.5, 0.66, 1.5);
        let dir = aim_dir(0.0, 0.0);
        let prone = Target {
            stance: Stance::Prone,
            ..Target::standing(2, 4.5, 1.5)
        };
        let standing = Target::standing(3, 7.5, 1.5);
        let shot = trace(&maze, from, dir, 40.0, &[prone, standing], 1, false);
        let ids: Vec<u32> = shot.hits.iter().map(|h| h.id).collect();
        assert_eq!(ids, vec![3], "the shot passes over the prone player");
    }

    #[test]
    fn nobody_can_shoot_themselves() {
        let maze = corridor();
        let targets = [Target::standing(1, 1.5, 1.5)];
        let shot = trace(
            &maze,
            eye(1.5, 1.5),
            aim_dir(0.0, -1.2),
            40.0,
            &targets,
            1,
            true,
        );
        assert!(shot.hits.is_empty());
    }

    #[test]
    fn clear_line_sees_down_a_corridor_but_not_through_a_wall() {
        let maze = corridor();
        assert!(clear_line(&maze, vec2(1.5, 1.5), vec2(9.5, 1.5)));
        assert!(!clear_line(&maze, vec2(1.5, 1.5), vec2(1.5, 5.5)));
        let mut blocked = corridor();
        blocked.set_wall(5, 1, true);
        assert!(!clear_line(&blocked, vec2(1.5, 1.5), vec2(9.5, 1.5)));
    }
}
