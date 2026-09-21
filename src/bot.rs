//! AI opponents (bonus): a self-contained bot brain.
//!
//! No rendering and no sockets live here so the same code can be unit
//! tested without a window: the server calls [`Bot::think`] once per tick
//! and applies the result exactly as it applies a human `POS` + `SHOOT`,
//! which is why bots look like ordinary players on the wire.
//!
//! Priorities per tick: hunt a visible player, otherwise patrol a BFS path
//! to a random open cell.

use std::collections::VecDeque;

use crate::maze::Maze;
use crate::protocol::PlayerState;

/// Tiles per second. Below the human MOVE_SPEED of 3.2 so a player can
/// always break away from a bot that is chasing them.
const BOT_SPEED: f32 = 2.4;
/// Radians per second: bots swing around slowly enough to be dodged.
const TURN_SPEED: f32 = 2.8;
/// A player closer than this (in tiles) and in sight becomes the target.
const SIGHT_RANGE: f32 = 8.0;
/// Fire only once the aim is this close, so bots miss while turning.
const AIM_TOLERANCE: f32 = 0.15;
/// Shot cooldown window; the exact value is drawn per bot and per shot.
const COOLDOWN_MIN: f32 = 0.6;
const COOLDOWN_SPAN: f32 = 0.4;
/// Drop a patrol route after this long: a path can go stale when the bot
/// was pushed around by a respawn, and a stuck bot is worse than a lost one.
const PATH_LIFETIME: f32 = 4.0;
/// Guards against a huge `dt` after a stall teleporting bots across the maze.
const MAX_STEP: f32 = 0.25;

/// What the brain decided this tick; the server validates it like client input.
#[derive(Debug, Clone, PartialEq)]
pub struct BotAction {
    pub x: f32,
    pub y: f32,
    pub angle: f32,
    /// Id of the player to fire at, if the bot is aimed and off cooldown.
    pub shoot_at: Option<u32>,
}

pub struct Bot {
    pub id: u32,
    pub name: String,
    x: f32,
    y: f32,
    /// Where the bot faces; it turns toward its goal instead of snapping.
    angle: f32,
    /// Remaining cells of the current patrol route, centres of open cells.
    path: VecDeque<(usize, usize)>,
    path_age: f32,
    cooldown: f32,
    rng: u64,
}

impl Bot {
    /// `seed` is mixed with the id so every bot wanders differently, yet a
    /// given match replays identically.
    pub fn new(id: u32, name: String, x: f32, y: f32, seed: u64) -> Bot {
        Bot {
            id,
            name,
            x,
            y,
            angle: 0.0,
            path: VecDeque::new(),
            path_age: PATH_LIFETIME, // force a route on the first tick
            cooldown: 0.0,
            // xorshift dies on a zero state, so never let the seed be zero.
            rng: (seed ^ (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)) | 1,
        }
    }

    /// Advance one server tick. `players` is everyone the server knows, bots
    /// included; the bot's own entry is ignored so it never shoots itself.
    pub fn think(&mut self, maze: &Maze, players: &[PlayerState], dt: f32) -> BotAction {
        let dt = dt.clamp(0.0, MAX_STEP);
        self.cooldown = (self.cooldown - dt).max(0.0);
        self.path_age += dt;

        let mut shoot_at = None;
        let desired = match self.spot_target(maze, players) {
            Some((victim, angle)) => {
                // Standing still while engaging keeps the bot out of walls and
                // makes it a fair target; a fleeing player breaks sight anyway.
                self.path.clear();
                if self.cooldown <= 0.0
                    && angle_difference(angle, self.angle).abs() <= AIM_TOLERANCE
                {
                    shoot_at = Some(victim);
                    self.cooldown = COOLDOWN_MIN + self.unit() * COOLDOWN_SPAN;
                }
                angle
            }
            None => self.patrol(maze, dt).unwrap_or(self.angle),
        };

        // Smooth turning: never more than TURN_SPEED radians this tick.
        let delta = angle_difference(desired, self.angle);
        self.angle = wrap_angle(self.angle + delta.clamp(-TURN_SPEED * dt, TURN_SPEED * dt));

        BotAction {
            x: self.x,
            y: self.y,
            angle: self.angle,
            shoot_at,
        }
    }

    /// Teleport after a frag; the old route starts somewhere else entirely.
    pub fn respawn(&mut self, x: f32, y: f32) {
        self.x = x;
        self.y = y;
        self.path.clear();
        self.path_age = PATH_LIFETIME;
        self.cooldown = COOLDOWN_MIN;
    }

    pub fn position(&self) -> (f32, f32) {
        (self.x, self.y)
    }

    /// Closest player in range and in sight, with the angle to them.
    fn spot_target(&self, maze: &Maze, players: &[PlayerState]) -> Option<(u32, f32)> {
        let mut best: Option<(u32, f32, f32)> = None;
        for player in players {
            if player.id == self.id {
                continue;
            }
            let (dx, dy) = (player.x - self.x, player.y - self.y);
            let distance = (dx * dx + dy * dy).sqrt();
            if distance > SIGHT_RANGE {
                continue;
            }
            if !line_of_sight(maze, (self.x, self.y), (player.x, player.y)) {
                continue;
            }
            if best.is_none_or(|(_, closest, _)| distance < closest) {
                best = Some((player.id, distance, dy.atan2(dx)));
            }
        }
        best.map(|(id, _, angle)| (id, angle))
    }

    /// Walk the current route, picking a fresh one when it is done or stale.
    /// Returns the direction of travel so the bot can face where it goes.
    fn patrol(&mut self, maze: &Maze, dt: f32) -> Option<f32> {
        if self.path.is_empty() || self.path_age >= PATH_LIFETIME {
            self.pick_route(maze);
        }
        let mut budget = BOT_SPEED * dt;
        let mut heading = None;
        while budget > 0.0 {
            let &(cx, cy) = self.path.front()?;
            let (tx, ty) = (cx as f32 + 0.5, cy as f32 + 0.5);
            let (dx, dy) = (tx - self.x, ty - self.y);
            let distance = (dx * dx + dy * dy).sqrt();
            if distance > 0.0 {
                heading = Some(dy.atan2(dx));
            }
            if distance > budget {
                self.x += dx / distance * budget;
                self.y += dy / distance * budget;
                break;
            }
            // Snap onto the waypoint: consecutive waypoints are neighbouring
            // open cells, so the segment between them never crosses a wall.
            self.x = tx;
            self.y = ty;
            self.path.pop_front();
            // max() keeps the loop finite when the bot is already on the centre.
            budget -= distance.max(1e-4);
        }
        heading
    }

    /// BFS route from the current cell to a random open cell.
    fn pick_route(&mut self, maze: &Maze) {
        self.path_age = 0.0;
        self.path.clear();
        let open = maze.open_cells();
        if open.is_empty() {
            return;
        }
        let start = (self.x as usize, self.y as usize);
        let goal = open[self.below(open.len())];
        if let Some(route) = shortest_path(maze, start, goal) {
            self.path = route.into_iter().collect();
        }
    }

    fn next_u64(&mut self) -> u64 {
        // Same xorshift as the maze generator: tiny and deterministic.
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    /// Uniform in 0.0..1.0.
    fn unit(&mut self) -> f32 {
        (self.next_u64() % 1024) as f32 / 1024.0
    }
}

/// Shortest cell path including both ends, or None if the goal is walled off.
fn shortest_path(
    maze: &Maze,
    start: (usize, usize),
    goal: (usize, usize),
) -> Option<Vec<(usize, usize)>> {
    if maze.is_wall(start.0 as i32, start.1 as i32) || maze.is_wall(goal.0 as i32, goal.1 as i32) {
        return None;
    }
    let index = |(x, y): (usize, usize)| y * maze.width + x;
    let mut came_from = vec![usize::MAX; maze.width * maze.height];
    came_from[index(start)] = index(start);
    let mut queue = VecDeque::from([start]);
    while let Some((x, y)) = queue.pop_front() {
        if (x, y) == goal {
            // Walk the parents back and reverse into a forward route.
            let mut route = vec![goal];
            let mut cursor = index(goal);
            while came_from[cursor] != cursor {
                cursor = came_from[cursor];
                route.push((cursor % maze.width, cursor / maze.width));
            }
            route.reverse();
            return Some(route);
        }
        for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
            let (nx, ny) = (x as i32 + dx, y as i32 + dy);
            if maze.is_wall(nx, ny) {
                continue;
            }
            let next = (nx as usize, ny as usize);
            if came_from[index(next)] == usize::MAX {
                came_from[index(next)] = index((x, y));
                queue.push_back(next);
            }
        }
    }
    None
}

/// Grid ray cast (DDA): true when no wall cell sits between the two points.
pub fn line_of_sight(maze: &Maze, from: (f32, f32), to: (f32, f32)) -> bool {
    let (mut cell_x, mut cell_y) = (from.0.floor() as i32, from.1.floor() as i32);
    let (goal_x, goal_y) = (to.0.floor() as i32, to.1.floor() as i32);
    if maze.is_wall(cell_x, cell_y) || maze.is_wall(goal_x, goal_y) {
        return false;
    }
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let (step_x, step_y) = (if dx < 0.0 { -1 } else { 1 }, if dy < 0.0 { -1 } else { 1 });
    // Ray length needed to cross one full cell on each axis.
    let delta_x = if dx == 0.0 {
        f32::INFINITY
    } else {
        (1.0 / dx).abs()
    };
    let delta_y = if dy == 0.0 {
        f32::INFINITY
    } else {
        (1.0 / dy).abs()
    };
    // Ray length to the first grid line on each axis.
    let mut side_x = if dx == 0.0 {
        f32::INFINITY
    } else if dx > 0.0 {
        (cell_x as f32 + 1.0 - from.0) * delta_x
    } else {
        (from.0 - cell_x as f32) * delta_x
    };
    let mut side_y = if dy == 0.0 {
        f32::INFINITY
    } else if dy > 0.0 {
        (cell_y as f32 + 1.0 - from.1) * delta_y
    } else {
        (from.1 - cell_y as f32) * delta_y
    };

    // A straight line can never visit more cells than the grid perimeter.
    for _ in 0..(maze.width + maze.height) * 2 {
        if cell_x == goal_x && cell_y == goal_y {
            return true;
        }
        if side_x < side_y {
            side_x += delta_x;
            cell_x += step_x;
        } else {
            side_y += delta_y;
            cell_y += step_y;
        }
        if maze.is_wall(cell_x, cell_y) {
            return false;
        }
    }
    false
}

/// Shortest signed rotation from `b` to `a`, in -PI..=PI.
fn angle_difference(a: f32, b: f32) -> f32 {
    wrap_angle(a - b)
}

fn wrap_angle(angle: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    let mut angle = angle % tau;
    if angle > std::f32::consts::PI {
        angle -= tau;
    } else if angle < -std::f32::consts::PI {
        angle += tau;
    }
    angle
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maze::generate;

    /// 7x3 grid: an open corridor on row 1 with a single wall pillar at x=3.
    fn corridor_with_pillar() -> Maze {
        Maze::decode("#######|#..#..#|#######").unwrap()
    }

    fn open_room() -> Maze {
        Maze::decode("#######|#.....#|#.....#|#.....#|#######").unwrap()
    }

    fn player(id: u32, x: f32, y: f32) -> PlayerState {
        PlayerState {
            id,
            name: format!("p{id}"),
            x,
            y,
            angle: 0.0,
            health: 100,
            score: 0,
        }
    }

    #[test]
    fn a_wall_blocks_line_of_sight() {
        let maze = corridor_with_pillar();
        assert!(!line_of_sight(&maze, (1.5, 1.5), (5.5, 1.5)));
        assert!(!line_of_sight(&maze, (5.5, 1.5), (1.5, 1.5)));
    }

    #[test]
    fn an_open_corridor_has_line_of_sight() {
        let maze = corridor_with_pillar();
        assert!(line_of_sight(&maze, (1.5, 1.5), (2.5, 1.5)));
        assert!(line_of_sight(&maze, (4.5, 1.5), (5.5, 1.5)));
        // A diagonal across an open room is clear as well.
        assert!(line_of_sight(&open_room(), (1.5, 1.5), (5.5, 3.5)));
    }

    #[test]
    fn a_patrolling_bot_never_stands_in_a_wall() {
        let maze = generate(2);
        let start = maze.open_cells()[0];
        let mut bot = Bot::new(
            1,
            "BOT-Nomad".to_string(),
            start.0 as f32 + 0.5,
            start.1 as f32 + 0.5,
            7,
        );
        for tick in 0..4000 {
            let action = bot.think(&maze, &[], 0.05);
            assert!(
                !maze.is_wall(action.x as i32, action.y as i32),
                "tick {tick}: bot walked into a wall at {},{}",
                action.x,
                action.y
            );
        }
    }

    #[test]
    fn a_bot_shoots_a_visible_neighbour_but_never_itself() {
        let maze = open_room();
        let mut bot = Bot::new(4, "BOT-Hunter".to_string(), 1.5, 1.5, 3);
        let world = [player(4, 1.5, 1.5), player(9, 4.5, 1.5)];
        let mut fired = None;
        for _ in 0..60 {
            let action = bot.think(&maze, &world, 0.05);
            assert_ne!(action.shoot_at, Some(4), "a bot must not shoot itself");
            if let Some(victim) = action.shoot_at {
                fired = Some(victim);
                break;
            }
        }
        assert_eq!(fired, Some(9), "the bot never fired at the visible player");
    }

    #[test]
    fn a_bot_holds_fire_when_a_wall_hides_the_player() {
        let maze = corridor_with_pillar();
        let mut bot = Bot::new(1, "BOT-Ghost".to_string(), 1.5, 1.5, 11);
        let world = [player(1, 1.5, 1.5), player(2, 5.5, 1.5)];
        for _ in 0..60 {
            assert_eq!(bot.think(&maze, &world, 0.05).shoot_at, None);
        }
    }

    #[test]
    fn bfs_pathing_reaches_a_target() {
        let maze = generate(1);
        let open = maze.open_cells();
        let (start, goal) = (open[0], open[open.len() - 1]);
        let route = shortest_path(&maze, start, goal).expect("a generated maze is connected");
        assert_eq!(route.first(), Some(&start));
        assert_eq!(route.last(), Some(&goal));
        for window in route.windows(2) {
            let (a, b) = (window[0], window[1]);
            let step = a.0.abs_diff(b.0) + a.1.abs_diff(b.1);
            assert_eq!(step, 1, "route must move one cell at a time");
            assert!(!maze.is_wall(b.0 as i32, b.1 as i32));
        }
    }

    #[test]
    fn a_bot_is_slower_than_a_player_and_respawns_cleanly() {
        let maze = generate(1);
        let start = maze.open_cells()[0];
        let mut bot = Bot::new(
            2,
            "BOT-Ranger".to_string(),
            start.0 as f32 + 0.5,
            start.1 as f32 + 0.5,
            5,
        );
        let before = bot.position();
        let action = bot.think(&maze, &[], 0.5);
        let travelled = ((action.x - before.0).powi(2) + (action.y - before.1).powi(2)).sqrt();
        assert!(
            travelled <= BOT_SPEED * 0.5 + 1e-3,
            "bot moved {travelled} tiles in half a second"
        );
        assert!(travelled < 3.2 * 0.5, "a bot must be outrunnable");

        bot.respawn(1.5, 1.5);
        assert_eq!(bot.position(), (1.5, 1.5));
        assert!(bot.path.is_empty(), "respawn must drop the stale route");
    }
}
