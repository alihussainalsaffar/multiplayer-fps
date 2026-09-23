//! Walking through the maze, shared by the client (which moves its own player
//! immediately, without waiting for the server) and the server (which checks
//! that what the client reports is physically possible).

use super::{MOVE_SPEED, PLAYER_RADIUS};
use crate::maze::Maze;

/// Would a player standing at (x, y) overlap a wall? The player is a square
/// of half-width PLAYER_RADIUS for collision, which slides cleanly along the
/// grid's axis-aligned walls.
pub fn collides(maze: &Maze, x: f32, y: f32) -> bool {
    [
        (-PLAYER_RADIUS, -PLAYER_RADIUS),
        (PLAYER_RADIUS, -PLAYER_RADIUS),
        (-PLAYER_RADIUS, PLAYER_RADIUS),
        (PLAYER_RADIUS, PLAYER_RADIUS),
    ]
    .iter()
    .any(|(ox, oy)| maze.is_wall((x + ox).floor() as i32, (y + oy).floor() as i32))
}

/// Move by (vx, vy) with wall sliding: each axis is resolved on its own, so
/// running into a wall at an angle carries you along it instead of stopping.
pub fn slide(maze: &Maze, x: f32, y: f32, vx: f32, vy: f32) -> (f32, f32) {
    let mut at = (x, y);
    if !collides(maze, at.0 + vx, at.1) {
        at.0 += vx;
    }
    if !collides(maze, at.0, at.1 + vy) {
        at.1 += vy;
    }
    at
}

/// One frame of walking. `forward` and `strafe` are -1..1 from the keys.
pub fn walk(
    maze: &Maze,
    (x, y): (f32, f32),
    yaw: f32,
    forward: f32,
    strafe: f32,
    dt: f32,
) -> (f32, f32) {
    let (sin, cos) = yaw.sin_cos();
    let mut vx = cos * forward - sin * strafe;
    let mut vy = sin * forward + cos * strafe;
    // Diagonal input is not faster than straight input.
    let length = (vx * vx + vy * vy).sqrt();
    if length > 1.0 {
        vx /= length;
        vy /= length;
    }
    slide(maze, x, y, vx * MOVE_SPEED * dt, vy * MOVE_SPEED * dt)
}

/// Could a player honestly have covered `from` -> `to` in `elapsed` seconds?
///
/// The server's guard against a modified client teleporting. It is generous
/// on purpose: packets bunch up and arrive in bursts, so a legitimate client
/// can look briefly faster than MOVE_SPEED, and a false positive (rubber
/// banding an honest player) is worse than letting a cheat gain a little.
pub fn plausible_step(from: (f32, f32), to: (f32, f32), elapsed: f32) -> bool {
    plausible_step_scaled(from, to, elapsed, 1.0)
}

/// The same check for someone moving at `speed` times MOVE_SPEED: a stance's
/// `speed()`, so a prone crawl cannot cover ground at a run. The fixed slack
/// for bunched packets stays the same whatever the speed.
pub fn plausible_step_scaled(from: (f32, f32), to: (f32, f32), elapsed: f32, speed: f32) -> bool {
    let distance = ((to.0 - from.0).powi(2) + (to.1 - from.1).powi(2)).sqrt();
    distance <= MOVE_SPEED * speed * elapsed.max(0.0) * 1.6 + 0.4
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room() -> Maze {
        // 5x5 with the inner 3x3 open.
        let mut maze = Maze::solid(5, 5);
        for y in 1..4 {
            for x in 1..4 {
                maze.set_wall(x, y, false);
            }
        }
        maze
    }

    #[test]
    fn the_middle_of_a_room_is_free_and_hugging_a_wall_is_not() {
        let maze = room();
        assert!(!collides(&maze, 2.5, 2.5));
        assert!(collides(&maze, 1.1, 2.5));
    }

    #[test]
    fn walking_into_a_wall_at_an_angle_slides_along_it() {
        let maze = room();
        // Heading north-east into the east wall.
        let (x, y) = slide(&maze, 3.7, 2.0, 0.3, 0.3);
        assert!((x - 3.7).abs() < 1e-6, "blocked on x");
        assert!((y - 2.3).abs() < 1e-6, "still slides on y");
    }

    #[test]
    fn diagonal_walking_is_not_faster() {
        let maze = room();
        let straight = walk(&maze, (2.0, 2.0), 0.0, 1.0, 0.0, 0.1);
        let diagonal = walk(&maze, (2.0, 2.0), 0.0, 1.0, 1.0, 0.1);
        let d_straight = (straight.0 - 2.0).hypot(straight.1 - 2.0);
        let d_diagonal = (diagonal.0 - 2.0).hypot(diagonal.1 - 2.0);
        assert!((d_straight - d_diagonal).abs() < 1e-5);
    }

    #[test]
    fn a_teleport_is_implausible_and_normal_walking_is_fine() {
        assert!(plausible_step((1.0, 1.0), (1.16, 1.0), 0.05));
        assert!(!plausible_step((1.0, 1.0), (8.0, 1.0), 0.05));
        // A burst of delayed packets: 0.2 s worth of movement at once is fine.
        assert!(plausible_step((1.0, 1.0), (1.64, 1.0), 0.05));
    }

    #[test]
    fn a_slower_speed_allows_less_ground() {
        // 1.5 tiles in half a second: a walk, but not a crawl.
        assert!(plausible_step_scaled((1.0, 1.0), (2.5, 1.0), 0.5, 1.0));
        assert!(!plausible_step_scaled((1.0, 1.0), (2.5, 1.0), 0.5, 0.28));
        // The burst slack is kept at any speed.
        assert!(plausible_step_scaled((1.0, 1.0), (1.35, 1.0), 0.0, 0.28));
    }
}
