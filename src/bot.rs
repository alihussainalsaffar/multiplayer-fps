//! AI opponents: a self-contained bot brain.
//!
//! No sockets, no clock and no world state live here, so the brain can be
//! unit tested on a hand-made maze. The server hands a bot a [`BotView`] of
//! what it can know, and applies the [`BotAction`] it returns through the
//! same code paths as a human's messages: a bot asks to fire along an aim,
//! exactly like a client's FIRE, and never deals damage itself.
//!
//! Per tick: react to the nearest enemy in sight (with a reaction delay and
//! skill-dependent aim error), pick the weapon for the range, strafe while
//! fighting, go for health when hurt, hunt where an enemy was last seen, and
//! otherwise patrol BFS routes through the maze, mostly towards the fighting.
//! Now and then a bot crouches to shoot at range, lobs a grenade at someone
//! at middle distance, or hops.

use std::collections::VecDeque;

use crate::game::movement::slide;
use crate::game::projectile::{GRENADE_SPEED, THROW_LIFT};
use crate::game::rng::Rng;
use crate::game::trace::{clear_line, Target, BODY_RADIUS};
use crate::game::{Stance, Weapon, GRAVITY, JUMP_VELOCITY};
use crate::maze::Maze;
use crate::server::WeaponSlot;
use macroquad::math::vec2;

/// Tiles per second. Below the human MOVE_SPEED of 3.2 so a player can
/// always break away from a bot that is chasing them.
const BOT_SPEED: f32 = 2.4;
/// Sideways speed while fighting: enough to spoil a lazy shot.
const STRAFE_SPEED: f32 = 1.8;
/// Half-angle of what a bot sees in front of it...
const VIEW_HALF_ANGLE: f32 = 1.75;
/// ...and how close an enemy behind it has to be for it to notice anyway.
const HEARING: f32 = 3.0;
/// Below this health a bot goes looking for a health pickup.
const LOW_HEALTH: i32 = 45;
/// Aim height on a target, as a share of its body's height: the middle of
/// the body, the biggest part (0.35 on someone standing).
const BODY_AIM: f32 = 0.58;
/// Rockets go at the feet, where the splash still lands on a near miss.
const FEET_AIM: f32 = 0.08;
/// Drop a route after this long: a path can go stale when the bot was
/// pushed off it, and a stuck bot is worse than a lost one.
const PATH_LIFETIME: f32 = 4.0;
/// How often a fresh patrol route heads for the nearest enemy rather than a
/// random cell. Twisty mazes are big: without this, bots rarely meet.
const HUNT_CHANCE: f32 = 0.6;
/// Seconds between weapon changes, so a target at a boundary distance does
/// not make the bot flick between two guns and never fire.
const WEAPON_HOLD: f32 = 1.0;
/// Guards against a huge `dt` after a stall teleporting bots across the maze.
const MAX_STEP: f32 = 0.25;
/// Beyond this range a bot may take a knee to shoot...
const CROUCH_RANGE: f32 = 6.0;
/// ...on this share of the enemies it engages there.
const CROUCH_CHANCE: f32 = 0.4;
/// Bots aim down the sights at enemies further than this.
const ADS_RANGE: f32 = 6.0;
/// Grenades go at enemies this far away: well beyond its own blast (a
/// grenade bounces, and one that rolls back is a suicide), near enough to
/// land the throw.
const GRENADE_MIN_RANGE: f32 = 5.0;
const GRENADE_MAX_RANGE: f32 = 9.0;
/// Seconds between a bot's throws, give or take a couple.
const THROW_PAUSE: f32 = 12.0;
/// Hops per second on average, roaming and fighting.
const JUMP_RATE_ROAMING: f32 = 0.04;
const JUMP_RATE_FIGHTING: f32 = 0.08;

/// How well bots play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BotSkill {
    Easy,
    #[default]
    Normal,
    Hard,
}

/// The knobs a skill level turns.
struct Profile {
    /// Spread of the random error added to each shot's aim, radians.
    aim_error: f32,
    /// Seconds between spotting someone and the first shot at them.
    reaction: f32,
    /// How far off target (beyond the target's own width) it still fires.
    slack: f32,
    /// Radians per second it can turn.
    turn_speed: f32,
    /// Extra pause after each shot: fire discipline.
    trigger_pause: f32,
    /// How far it can see, tiles.
    sight: f32,
}

impl BotSkill {
    pub fn code(self) -> &'static str {
        match self {
            BotSkill::Easy => "easy",
            BotSkill::Normal => "normal",
            BotSkill::Hard => "hard",
        }
    }

    pub fn from_code(code: &str) -> Option<BotSkill> {
        [BotSkill::Easy, BotSkill::Normal, BotSkill::Hard]
            .into_iter()
            .find(|s| s.code() == code)
    }

    fn profile(self) -> Profile {
        match self {
            BotSkill::Easy => Profile {
                aim_error: 0.09,
                reaction: 0.65,
                slack: 0.10,
                turn_speed: 3.0,
                trigger_pause: 0.35,
                sight: 12.0,
            },
            BotSkill::Normal => Profile {
                aim_error: 0.045,
                reaction: 0.38,
                slack: 0.05,
                turn_speed: 5.0,
                trigger_pause: 0.12,
                sight: 16.0,
            },
            BotSkill::Hard => Profile {
                aim_error: 0.018,
                reaction: 0.2,
                slack: 0.015,
                turn_speed: 8.0,
                trigger_pause: 0.0,
                sight: 22.0,
            },
        }
    }
}

/// What a bot may know this tick, gathered by the server.
pub struct BotView<'a> {
    pub maze: &'a Maze,
    pub x: f32,
    pub y: f32,
    pub health: i32,
    pub weapon: Weapon,
    pub slots: &'a [WeaponSlot; 5],
    pub reloading: bool,
    /// A trigger pull now would be accepted (not reloading, raising or
    /// inside the weapon's interval); ammo aside.
    pub ready: bool,
    /// Living enemies only, in their current pose: teammates and the bot
    /// itself are left out.
    pub enemies: &'a [Target],
    /// Centres of health pickups that are there to be taken.
    pub health_pickups: &'a [(f32, f32)],
    /// Frag grenades carried.
    pub grenades: u8,
}

impl BotView<'_> {
    fn slot(&self, weapon: Weapon) -> &WeaponSlot {
        &self.slots[weapon.index() as usize]
    }

    fn usable(&self, weapon: Weapon) -> bool {
        let slot = self.slot(weapon);
        slot.owned && slot.has_ammo(weapon)
    }
}

/// What the brain decided; the server applies it like client input.
#[derive(Debug, Clone, PartialEq)]
pub struct BotAction {
    pub x: f32,
    pub y: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// Pull the trigger along `yaw`/`pitch`.
    pub fire: bool,
    /// Throw a grenade along `yaw`/`pitch` (never together with `fire`).
    pub throw: bool,
    pub switch_to: Option<Weapon>,
    pub reload: bool,
    /// How the bot holds itself, and its feet off the floor mid-hop.
    pub stance: Stance,
    pub lift: f32,
    /// Aiming down the sights (at range, with anything but the rocket).
    pub aim: bool,
}

pub struct Bot {
    pub id: u32,
    skill: BotSkill,
    yaw: f32,
    pitch: f32,
    /// Remaining cells of the current route.
    path: VecDeque<(usize, usize)>,
    path_age: f32,
    /// The enemy being fought, and how long until the bot reacts to them.
    target: Option<u32>,
    reaction_left: f32,
    trigger_pause: f32,
    weapon_hold: f32,
    /// Where the last enemy was seen, to go and look.
    last_seen: Option<(f32, f32)>,
    strafe_dir: f32,
    strafe_left: f32,
    stance: Stance,
    /// Seconds since take-off, mid-hop.
    airborne: Option<f32>,
    /// Whether to take a knee against the current target.
    crouch_on_target: bool,
    throw_wait: f32,
    rng: Rng,
}

impl Bot {
    /// `seed` is mixed with the id so every bot plays differently, yet a
    /// given match replays identically.
    pub fn new(id: u32, skill: BotSkill, seed: u64) -> Bot {
        Bot {
            id,
            skill,
            yaw: 0.0,
            pitch: 0.0,
            path: VecDeque::new(),
            path_age: PATH_LIFETIME, // force a route on the first tick
            target: None,
            reaction_left: 0.0,
            trigger_pause: 0.0,
            weapon_hold: 0.0,
            last_seen: None,
            strafe_dir: 1.0,
            strafe_left: 0.0,
            stance: Stance::Stand,
            airborne: None,
            crouch_on_target: false,
            throw_wait: THROW_PAUSE * 0.5,
            rng: Rng::new(seed ^ (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)),
        }
    }

    /// Feet above the floor: a hop is the same arc a player's jump makes.
    fn lift(&self) -> f32 {
        self.airborne.map_or(0.0, |t| {
            (JUMP_VELOCITY * t - 0.5 * GRAVITY * t * t).max(0.0)
        })
    }

    /// Where its shots leave from.
    fn eye_height(&self) -> f32 {
        self.stance.eye_height() + self.lift()
    }

    /// Hop now and then, only from its feet and not mid-hop already.
    fn maybe_jump(&mut self, rate: f32, dt: f32) {
        if self.stance == Stance::Stand
            && self.airborne.is_none()
            && self.rng.next_f32() < rate * dt
        {
            self.airborne = Some(0.0);
        }
    }

    /// Back from the dead somewhere else: every plan is void.
    pub fn respawn(&mut self) {
        self.path.clear();
        self.path_age = PATH_LIFETIME;
        self.target = None;
        self.last_seen = None;
        self.trigger_pause = 0.0;
        self.stance = Stance::Stand;
        self.airborne = None;
    }

    /// Advance one server tick.
    pub fn think(&mut self, view: &BotView, dt: f32) -> BotAction {
        let dt = dt.clamp(0.0, MAX_STEP);
        let profile = self.skill.profile();
        self.path_age += dt;
        self.reaction_left -= dt;
        self.trigger_pause -= dt;
        self.weapon_hold -= dt;
        self.throw_wait -= dt;
        if let Some(t) = self.airborne.as_mut() {
            *t += dt;
            if *t >= 2.0 * JUMP_VELOCITY / GRAVITY {
                self.airborne = None;
            }
        }

        let mut action = BotAction {
            x: view.x,
            y: view.y,
            yaw: self.yaw,
            pitch: self.pitch,
            fire: false,
            throw: false,
            switch_to: None,
            reload: false,
            stance: self.stance,
            lift: 0.0,
            aim: false,
        };
        let wants_health = view.health < LOW_HEALTH && !view.health_pickups.is_empty();

        match self.spot(view, &profile) {
            Some(enemy) => self.fight(view, &profile, enemy, wants_health, dt, &mut action),
            None => self.roam(view, &profile, wants_health, dt, &mut action),
        }
        action.reload = self.wants_reload(view);
        if action.switch_to.is_none() && !view.usable(view.weapon) {
            action.switch_to = self.best_weapon(view, None);
        }
        action.stance = self.stance;
        action.lift = self.lift();
        action
    }

    fn fight(
        &mut self,
        view: &BotView,
        profile: &Profile,
        enemy: Target,
        wants_health: bool,
        dt: f32,
        action: &mut BotAction,
    ) {
        let (dx, dy) = (enemy.x - view.x, enemy.y - view.y);
        let distance = dx.hypot(dy).max(0.01);
        if self.target != Some(enemy.id) {
            self.target = Some(enemy.id);
            self.reaction_left = profile.reaction * self.rng.range(0.8, 1.2);
            self.crouch_on_target = distance > CROUCH_RANGE && self.rng.next_f32() < CROUCH_CHANCE;
        }
        self.last_seen = Some((enemy.x, enemy.y));
        // Down on one knee for a steadier, smaller profile at range; up again
        // to run for health or when the enemy closes in.
        let kneel = self.crouch_on_target && !wants_health && distance > CROUCH_RANGE - 2.0;
        if kneel && self.airborne.is_none() {
            self.stance = Stance::Crouch;
        } else if !kneel {
            self.stance = Stance::Stand;
            self.maybe_jump(JUMP_RATE_FIGHTING, dt);
        }

        if self.weapon_hold <= 0.0 {
            let best = self.best_weapon(view, Some(distance));
            if best.is_some_and(|w| w != view.weapon) {
                action.switch_to = best;
                self.weapon_hold = WEAPON_HOLD;
            }
        }
        let aim_height = if view.weapon == Weapon::Rocket {
            FEET_AIM
        } else {
            enemy.lift + enemy.stance.body_top() * BODY_AIM
        };
        let want_yaw = dy.atan2(dx);
        let want_pitch = (aim_height - self.eye_height()).atan2(distance);
        self.turn_toward(want_yaw, want_pitch, profile.turn_speed * dt);

        // Wounded: keep shooting, but head for the health.
        let moved = if wants_health {
            self.go_for_health(view, dt)
        } else {
            self.path.clear();
            let speed = self.stance.speed();
            self.strafe(view, want_yaw, speed, dt)
        };
        (action.x, action.y) = moved;

        // Sights up for a fight at range, the way a player would.
        action.aim = distance > ADS_RANGE && view.weapon != Weapon::Rocket && !wants_health;

        let on_target = angle_difference(want_yaw, self.yaw).abs()
            <= (BODY_RADIUS / distance).atan() + profile.slack
            && (want_pitch - self.pitch).abs() <= 0.12 + profile.slack;
        if self.reaction_left <= 0.0 && self.wants_to_throw(view, distance, want_yaw) {
            action.throw = true;
            action.yaw = self.yaw;
            action.pitch = throw_pitch(distance);
            self.throw_wait = THROW_PAUSE * self.rng.range(0.8, 1.2);
            return;
        }
        let loaded = view.slot(view.weapon).mag > 0;
        if self.reaction_left <= 0.0
            && self.trigger_pause <= 0.0
            && view.ready
            && loaded
            && on_target
            && action.switch_to.is_none()
        {
            action.fire = true;
            // The error is per shot: a wobble of the hand, not a bias.
            let spread = profile.aim_error;
            action.yaw = wrap_angle(
                self.yaw + (self.rng.next_f32() + self.rng.next_f32() - 1.0) * spread * 2.0,
            );
            action.pitch = self.pitch + (self.rng.next_f32() + self.rng.next_f32() - 1.0) * spread;
            self.trigger_pause = profile.trigger_pause;
        } else {
            (action.yaw, action.pitch) = (self.yaw, self.pitch);
        }
    }

    /// A grenade for an enemy at middle range it is facing, if it has one
    /// and has not thrown for a while.
    fn wants_to_throw(&self, view: &BotView, distance: f32, want_yaw: f32) -> bool {
        view.grenades > 0
            && self.throw_wait <= 0.0
            && (GRENADE_MIN_RANGE..=GRENADE_MAX_RANGE).contains(&distance)
            && angle_difference(want_yaw, self.yaw).abs() < 0.3
    }

    fn roam(
        &mut self,
        view: &BotView,
        profile: &Profile,
        wants_health: bool,
        dt: f32,
        action: &mut BotAction,
    ) {
        self.target = None;
        self.stance = Stance::Stand;
        self.maybe_jump(JUMP_RATE_ROAMING, dt);
        let moved = if wants_health {
            self.go_for_health(view, dt)
        } else {
            if let Some(spot) = self.last_seen.take() {
                // Go and look where the enemy vanished.
                self.route_to(
                    view.maze,
                    (view.x, view.y),
                    (spot.0 as usize, spot.1 as usize),
                );
            }
            if self.path.is_empty() || self.path_age >= PATH_LIFETIME {
                self.pick_route(view);
            }
            self.walk((view.x, view.y), dt)
        };
        let (dx, dy) = (moved.0 - view.x, moved.1 - view.y);
        if dx.abs() + dy.abs() > 1e-4 {
            self.turn_toward(dy.atan2(dx), 0.0, profile.turn_speed * dt);
        }
        (action.x, action.y) = moved;
        (action.yaw, action.pitch) = (self.yaw, self.pitch);
    }

    /// The nearest enemy in view: in range, in front (or close enough to be
    /// heard), and not behind a wall.
    fn spot(&self, view: &BotView, profile: &Profile) -> Option<Target> {
        view.enemies
            .iter()
            .filter(|e| e.id != self.id)
            .map(|e| (*e, (e.x - view.x).hypot(e.y - view.y)))
            .filter(|&(e, d)| {
                let bearing = (e.y - view.y).atan2(e.x - view.x);
                let in_front = angle_difference(bearing, self.yaw).abs() <= VIEW_HALF_ANGLE;
                d <= profile.sight
                    && (in_front || d <= HEARING || Some(e.id) == self.target)
                    && clear_line(view.maze, vec2(view.x, view.y), vec2(e.x, e.y))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(e, _)| e)
    }

    /// The best weapon it has ammo for: by range when fighting, otherwise
    /// the best all-rounder.
    fn best_weapon(&self, view: &BotView, distance: Option<f32>) -> Option<Weapon> {
        use Weapon::*;
        let order: &[Weapon] = match distance {
            // Close: the rocket would hurt its owner.
            Some(d) if d < 3.0 => &[Shotgun, Smg, Railgun, Pistol, Rocket],
            Some(d) if d < 5.0 => &[Rocket, Shotgun, Smg, Railgun, Pistol],
            Some(d) if d < 9.0 => &[Rocket, Smg, Railgun, Shotgun, Pistol],
            Some(_) => &[Railgun, Smg, Rocket, Pistol, Shotgun],
            None => &[Smg, Railgun, Rocket, Shotgun, Pistol],
        };
        order.iter().copied().find(|&w| view.usable(w))
    }

    /// Reload an empty gun at once, and a half-empty one when nobody is around.
    fn wants_reload(&self, view: &BotView) -> bool {
        let spec = view.weapon.spec();
        let slot = view.slot(view.weapon);
        let spare = slot.reserve > 0 || spec.infinite_reserve;
        let calm = self.target.is_none() && slot.mag < spec.magazine / 2;
        !view.reloading && spare && (slot.mag == 0 || calm)
    }

    fn turn_toward(&mut self, yaw: f32, pitch: f32, max: f32) {
        let delta = angle_difference(yaw, self.yaw).clamp(-max, max);
        self.yaw = wrap_angle(self.yaw + delta);
        self.pitch += (pitch - self.pitch).clamp(-max, max);
    }

    /// Side-step across the line of fire, turning back when blocked. Uses
    /// the shared wall sliding, so it can never end up inside a wall.
    fn strafe(&mut self, view: &BotView, facing: f32, speed: f32, dt: f32) -> (f32, f32) {
        self.strafe_left -= dt;
        if self.strafe_left <= 0.0 {
            self.strafe_left = self.rng.range(0.6, 1.4);
            if self.rng.next_f32() < 0.5 {
                self.strafe_dir = -self.strafe_dir;
            }
        }
        let side = facing + std::f32::consts::FRAC_PI_2 * self.strafe_dir;
        let step = STRAFE_SPEED * speed * dt;
        let to = slide(
            view.maze,
            view.x,
            view.y,
            side.cos() * step,
            side.sin() * step,
        );
        if (to.0 - view.x).hypot(to.1 - view.y) < step * 0.5 {
            self.strafe_dir = -self.strafe_dir;
        }
        to
    }

    fn go_for_health(&mut self, view: &BotView, dt: f32) -> (f32, f32) {
        let nearest = view
            .health_pickups
            .iter()
            .min_by(|a, b| {
                let da = (a.0 - view.x).hypot(a.1 - view.y);
                let db = (b.0 - view.x).hypot(b.1 - view.y);
                da.total_cmp(&db)
            })
            .map(|&(x, y)| (x as usize, y as usize));
        let heading_there = self.path.back().copied() == nearest;
        if let Some(goal) = nearest.filter(|_| !heading_there || self.path_age >= PATH_LIFETIME) {
            self.route_to(view.maze, (view.x, view.y), goal);
        }
        self.walk((view.x, view.y), dt)
    }

    /// Follow the current route for one tick.
    fn walk(&mut self, (mut x, mut y): (f32, f32), dt: f32) -> (f32, f32) {
        let mut budget = BOT_SPEED * dt;
        while budget > 0.0 {
            let Some(&(cx, cy)) = self.path.front() else {
                break;
            };
            let (tx, ty) = (cx as f32 + 0.5, cy as f32 + 0.5);
            let distance = (tx - x).hypot(ty - y);
            if distance > budget {
                x += (tx - x) / distance * budget;
                y += (ty - y) / distance * budget;
                break;
            }
            // Snap onto the waypoint: consecutive waypoints are neighbouring
            // open cells, so the segment between them never crosses a wall.
            (x, y) = (tx, ty);
            self.path.pop_front();
            // max() keeps the loop finite when already on the centre.
            budget -= distance.max(1e-4);
        }
        (x, y)
    }

    /// Usually towards the nearest enemy's area, as if following the noise
    /// of the fight; otherwise to a random cell, so bots also cover the map.
    fn pick_route(&mut self, view: &BotView) {
        let from = (view.x, view.y);
        let nearest = view
            .enemies
            .iter()
            .filter(|e| e.id != self.id)
            .min_by(|a, b| {
                let da = (a.x - from.0).hypot(a.y - from.1);
                let db = (b.x - from.0).hypot(b.y - from.1);
                da.total_cmp(&db)
            });
        let goal = match nearest {
            Some(enemy) if self.rng.next_f32() < HUNT_CHANCE => {
                (enemy.x as usize, enemy.y as usize)
            }
            _ => {
                let open = view.maze.open_cells();
                if open.is_empty() {
                    return;
                }
                open[self.rng.below(open.len())]
            }
        };
        self.route_to(view.maze, from, goal);
    }

    fn route_to(&mut self, maze: &Maze, from: (f32, f32), goal: (usize, usize)) {
        self.path_age = 0.0;
        self.path = shortest_path(maze, (from.0 as usize, from.1 as usize), goal)
            .map(VecDeque::from)
            .unwrap_or_default();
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

/// The pitch that lobs a grenade about `distance` before its first bounce
/// (the textbook range of a throw from the floor; the rest is rolling).
/// Out of reach, it goes at 45 degrees and rolls the rest of the way.
fn throw_pitch(distance: f32) -> f32 {
    let reach = (distance * GRAVITY / (GRENADE_SPEED * GRENADE_SPEED)).clamp(0.0, 1.0);
    0.5 * reach.asin() - THROW_LIFT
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
    use crate::game::movement::collides;
    use crate::game::MOVE_SPEED;
    use crate::maze::generate;

    /// 7x3 grid: an open corridor on row 1 with a single wall pillar at x=3.
    fn corridor_with_pillar() -> Maze {
        Maze::decode("#######|#..#..#|#######").unwrap()
    }

    fn open_room() -> Maze {
        Maze::decode("############|#..........#|#..........#|#..........#|############").unwrap()
    }

    fn loadout(weapons: &[Weapon]) -> [WeaponSlot; 5] {
        let mut slots = [WeaponSlot::default(); 5];
        for &w in weapons {
            slots[w.index() as usize] = WeaponSlot {
                owned: true,
                mag: w.spec().magazine,
                reserve: w.spec().reserve_pickup,
            };
        }
        slots
    }

    /// A little world for one bot: it moves where it says (walls allowing).
    struct Sim {
        maze: Maze,
        x: f32,
        y: f32,
        health: i32,
        weapon: Weapon,
        slots: [WeaponSlot; 5],
        enemies: Vec<Target>,
        health_pickups: Vec<(f32, f32)>,
        grenades: u8,
    }

    impl Sim {
        fn new(maze: Maze, at: (f32, f32)) -> Sim {
            Sim {
                maze,
                x: at.0,
                y: at.1,
                health: 100,
                weapon: Weapon::Smg,
                slots: loadout(&[Weapon::Pistol, Weapon::Smg]),
                enemies: Vec::new(),
                health_pickups: Vec::new(),
                grenades: 0,
            }
        }

        fn step(&mut self, bot: &mut Bot, dt: f32) -> BotAction {
            let view = BotView {
                maze: &self.maze,
                x: self.x,
                y: self.y,
                health: self.health,
                weapon: self.weapon,
                slots: &self.slots,
                reloading: false,
                ready: true,
                enemies: &self.enemies,
                health_pickups: &self.health_pickups,
                grenades: self.grenades,
            };
            let action = bot.think(&view, dt);
            if !collides(&self.maze, action.x, action.y) {
                (self.x, self.y) = (action.x, action.y);
            }
            if let Some(weapon) = action.switch_to {
                self.weapon = weapon;
            }
            action
        }
    }

    fn enemy(id: u32, x: f32, y: f32) -> Target {
        Target::standing(id, x, y)
    }

    #[test]
    fn a_patrolling_bot_never_walks_into_a_wall() {
        let maze = generate(2);
        let start = maze.open_cells()[0];
        let mut sim = Sim::new(maze, (start.0 as f32 + 0.5, start.1 as f32 + 0.5));
        let mut bot = Bot::new(1, BotSkill::Normal, 7);
        for tick in 0..4000 {
            let action = sim.step(&mut bot, 0.05);
            assert!(
                !collides(&sim.maze, action.x, action.y),
                "tick {tick}: bot walked into a wall at {},{}",
                action.x,
                action.y
            );
        }
    }

    #[test]
    fn a_bot_fires_at_a_visible_enemy_but_only_after_reacting() {
        for skill in [BotSkill::Easy, BotSkill::Normal, BotSkill::Hard] {
            let mut sim = Sim::new(open_room(), (1.5, 2.5));
            sim.enemies = vec![enemy(9, 6.5, 2.5)];
            let mut bot = Bot::new(4, skill, 3);
            let first_shot = (1..200).find(|_| sim.step(&mut bot, 0.02).fire);
            let tick = first_shot.unwrap_or_else(|| panic!("{skill:?} bot never fired"));
            let reaction = skill.profile().reaction;
            assert!(
                tick as f32 * 0.02 >= reaction * 0.8,
                "{skill:?} fired after {tick} ticks"
            );
        }
    }

    #[test]
    fn a_bot_holds_fire_when_a_wall_hides_the_enemy() {
        let mut sim = Sim::new(corridor_with_pillar(), (1.5, 1.5));
        sim.enemies = vec![enemy(2, 5.5, 1.5)];
        let mut bot = Bot::new(1, BotSkill::Hard, 11);
        for _ in 0..100 {
            // Pinned, so it cannot walk around the pillar to look.
            (sim.x, sim.y) = (1.5, 1.5);
            assert!(!sim.step(&mut bot, 0.05).fire);
        }
    }

    #[test]
    fn a_bot_aims_worse_on_easy_than_on_hard() {
        let error = |skill: BotSkill| {
            let mut total = 0.0;
            let mut shots = 0;
            let mut bot = Bot::new(4, skill, 99);
            let mut sim = Sim::new(open_room(), (1.5, 2.5));
            sim.enemies = vec![enemy(9, 8.5, 2.5)];
            for _ in 0..3000 {
                (sim.x, sim.y) = (1.5, 2.5);
                let action = sim.step(&mut bot, 0.02);
                if action.fire {
                    total += angle_difference(action.yaw, 0.0).abs();
                    shots += 1;
                }
            }
            assert!(shots > 10, "{skill:?} fired {shots} times");
            total / shots as f32
        };
        let (easy, hard) = (error(BotSkill::Easy), error(BotSkill::Hard));
        assert!(easy > hard * 2.0, "easy {easy} vs hard {hard}");
    }

    #[test]
    fn a_bot_takes_the_shotgun_close_the_rocket_mid_and_the_railgun_far() {
        let all = [
            Weapon::Pistol,
            Weapon::Smg,
            Weapon::Shotgun,
            Weapon::Railgun,
            Weapon::Rocket,
        ];
        for (distance, wanted) in [
            (1.5, Weapon::Shotgun),
            (6.0, Weapon::Rocket),
            (9.5, Weapon::Railgun),
        ] {
            let mut sim = Sim::new(open_room(), (1.5, 2.5));
            sim.slots = loadout(&all);
            sim.enemies = vec![enemy(9, 1.5 + distance, 2.5)];
            let mut bot = Bot::new(4, BotSkill::Normal, 3);
            let switched = (0..20).find_map(|_| sim.step(&mut bot, 0.05).switch_to);
            assert_eq!(switched, Some(wanted), "at {distance} tiles");
        }
    }

    #[test]
    fn an_empty_gun_is_reloaded_or_swapped() {
        let mut sim = Sim::new(open_room(), (1.5, 2.5));
        sim.slots[Weapon::Smg.index() as usize].mag = 0;
        let mut bot = Bot::new(4, BotSkill::Normal, 3);
        assert!(sim.step(&mut bot, 0.05).reload);

        // Nothing left at all: change weapon instead.
        sim.slots[Weapon::Smg.index() as usize].reserve = 0;
        let action = sim.step(&mut bot, 0.05);
        assert!(!action.reload);
        assert_eq!(action.switch_to, Some(Weapon::Pistol));
    }

    #[test]
    fn a_hurt_bot_walks_to_the_health() {
        let mut sim = Sim::new(open_room(), (1.5, 1.5));
        sim.health = 20;
        sim.health_pickups = vec![(9.5, 3.5)];
        let mut bot = Bot::new(4, BotSkill::Normal, 3);
        for _ in 0..200 {
            sim.step(&mut bot, 0.05);
        }
        assert!(
            (sim.x - 9.5).abs() < 0.1 && (sim.y - 3.5).abs() < 0.1,
            "at {} {}",
            sim.x,
            sim.y
        );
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
            assert_eq!(
                a.0.abs_diff(b.0) + a.1.abs_diff(b.1),
                1,
                "one cell at a time"
            );
            assert!(!maze.is_wall(b.0 as i32, b.1 as i32));
        }
    }

    #[test]
    fn a_bot_is_slower_than_a_player_and_forgets_its_route_on_respawn() {
        let maze = generate(1);
        let start = maze.open_cells()[0];
        let at = (start.0 as f32 + 0.5, start.1 as f32 + 0.5);
        let mut sim = Sim::new(maze, at);
        let mut bot = Bot::new(2, BotSkill::Normal, 5);
        let action = sim.step(&mut bot, 0.25);
        let travelled = (action.x - at.0).hypot(action.y - at.1);
        assert!(
            travelled <= BOT_SPEED * 0.25 + 1e-3,
            "moved {travelled} in a quarter second"
        );
        const { assert!(BOT_SPEED < MOVE_SPEED, "a bot must be outrunnable") };

        bot.respawn();
        assert!(bot.path.is_empty() && bot.target.is_none());
    }

    #[test]
    fn a_bot_throws_a_grenade_at_middle_range_now_and_then() {
        let mut sim = Sim::new(open_room(), (1.5, 2.5));
        sim.enemies = vec![enemy(9, 6.5, 2.5)];
        sim.grenades = 2;
        let mut bot = Bot::new(4, BotSkill::Normal, 3);
        let mut throws = Vec::new();
        for tick in 0..1500 {
            // Pinned, facing the enemy five tiles away, for 30 s.
            (sim.x, sim.y) = (1.5, 2.5);
            let action = sim.step(&mut bot, 0.02);
            assert!(!(action.throw && action.fire), "throw and fire at once");
            if action.throw {
                assert!(
                    action.pitch > -0.3 && action.pitch < 1.0,
                    "lobbed at {}",
                    action.pitch
                );
                throws.push(tick as f32 * 0.02);
            }
        }
        assert!(
            (1..=4).contains(&throws.len()),
            "{} throws in 30 s: {throws:?}",
            throws.len()
        );
        for pair in throws.windows(2) {
            assert!(pair[1] - pair[0] >= THROW_PAUSE * 0.75, "{throws:?}");
        }

        // None left, or the enemy too close: no throw.
        for (grenades, x) in [(0, 6.5), (2, 2.5)] {
            let mut sim = Sim::new(open_room(), (1.5, 2.5));
            sim.enemies = vec![enemy(9, x, 2.5)];
            sim.grenades = grenades;
            let mut bot = Bot::new(4, BotSkill::Normal, 3);
            for _ in 0..1500 {
                (sim.x, sim.y) = (1.5, 2.5);
                assert!(!sim.step(&mut bot, 0.02).throw);
            }
        }
    }

    #[test]
    fn a_bot_sometimes_kneels_at_range_but_never_up_close() {
        let mut kneeled = 0;
        for seed in 0..20 {
            let mut sim = Sim::new(open_room(), (1.5, 2.5));
            sim.enemies = vec![enemy(9, 9.5, 2.5)];
            let mut bot = Bot::new(4, BotSkill::Hard, seed);
            for _ in 0..100 {
                (sim.x, sim.y) = (1.5, 2.5);
                let action = sim.step(&mut bot, 0.02);
                if action.stance == Stance::Crouch {
                    kneeled += 1;
                    assert_eq!(action.lift, 0.0, "nobody hops on one knee");
                    break;
                }
            }
        }
        assert!((1..20).contains(&kneeled), "{kneeled} of 20 bots kneeled");

        // Close in, nobody kneels.
        for seed in 0..20 {
            let mut sim = Sim::new(open_room(), (1.5, 2.5));
            sim.enemies = vec![enemy(9, 3.5, 2.5)];
            let mut bot = Bot::new(4, BotSkill::Hard, seed);
            for _ in 0..100 {
                (sim.x, sim.y) = (1.5, 2.5);
                assert_eq!(sim.step(&mut bot, 0.02).stance, Stance::Stand);
            }
        }
    }

    #[test]
    fn a_roaming_bot_hops_rarely_and_lands_again() {
        let maze = generate(2);
        let start = maze.open_cells()[0];
        let mut sim = Sim::new(maze, (start.0 as f32 + 0.5, start.1 as f32 + 0.5));
        let mut bot = Bot::new(1, BotSkill::Normal, 7);
        let (mut airborne_ticks, mut hops, mut was_up) = (0, 0, false);
        for _ in 0..6000 {
            let action = sim.step(&mut bot, 0.05);
            assert!(action.lift <= crate::game::MAX_JUMP_HEIGHT + 1e-3);
            let up = action.lift > 0.0;
            if up && !was_up {
                hops += 1;
            }
            airborne_ticks += up as usize;
            was_up = up;
        }
        // 300 s of roaming at 0.04 hops a second: about a dozen.
        assert!((2..=40).contains(&hops), "{hops} hops");
        assert!(
            airborne_ticks < 6000 / 10,
            "in the air {airborne_ticks} of 6000 ticks"
        );
    }

    #[test]
    fn skills_parse_from_their_codes() {
        for skill in [BotSkill::Easy, BotSkill::Normal, BotSkill::Hard] {
            assert_eq!(BotSkill::from_code(skill.code()), Some(skill));
        }
        assert_eq!(BotSkill::from_code("godlike"), None);
    }
}
