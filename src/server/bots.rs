//! Bots as players: seated like humans, and acting through the same doors.
//!
//! A bot's brain (`crate::bot`) only decides. Its moves are checked against
//! the walls and the same speed limits as a client's (its gait too), and its
//! trigger pulls, switches and reloads go through `fire`, `switch_weapon` and
//! `start_reload`, exactly like a client's.
//!
//! Here the bots also play as a team: every tick each one is told where its
//! friends are, where their routes end and whom they are fighting, which
//! parts of the map its side has walked lately, and roughly where each team
//! comes in. Every minute the roles in each team are handed round again.

use crate::bot::{Bot, BotView, Coverage, Role};
use crate::game::movement::{collides, plausible_step_scaled};
use crate::game::trace::Target;
use crate::game::{Map, MatchPhase, PickupKind, Team, Weapon, MAX_JUMP_HEIGHT};
use crate::protocol::MAX_PLAYERS;

use super::world::World;

/// Recognisable names; the BOT- prefix tells humans apart on the scoreboard.
const BOT_NAMES: [&str; 15] = [
    "BOT-Hunter",
    "BOT-Nomad",
    "BOT-Stalker",
    "BOT-Ranger",
    "BOT-Ghost",
    "BOT-Reaper",
    "BOT-Drifter",
    "BOT-Prowler",
    "BOT-Sentry",
    "BOT-Raider",
    "BOT-Wraith",
    "BOT-Scout",
    "BOT-Vulture",
    "BOT-Rogue",
    "BOT-Shade",
];
/// Bots wear the humanoid skins 1..=BOT_SKINS (0 is the classic eyeball).
const BOT_SKINS: usize = 18;
/// Seconds between hand-outs of the team roles.
const ROLE_PERIOD: f64 = 60.0;
/// How far each spawn moves a team's idea of where it comes in.
const HOME_BLEND: f32 = 0.25;
/// Holders guard at most this many posts per team.
const MAX_POSTS: usize = 3;

impl World {
    /// Seat up to `count` bots, always leaving one seat for a human.
    /// Returns how many were seated.
    pub fn add_bots(&mut self, count: usize, now: f64) -> usize {
        let room = (MAX_PLAYERS - 1).saturating_sub(self.players.len());
        let seated = count.min(room);
        for _ in 0..seated {
            let index = self.players.values().filter(|p| p.is_bot()).count();
            let name = BOT_NAMES[index % BOT_NAMES.len()];
            let skin = (1 + index % BOT_SKINS) as u8;
            let id = self.seat(name, skin, None, now);
            let brain = Bot::new(id, self.config.bot_skill, self.config.seed);
            if let Some(player) = self.players.get_mut(&id) {
                player.bot = Some(Box::new(brain));
            }
        }
        seated
    }

    /// Let every living bot think, then act on what it decided. The lists a
    /// bot sees are rebuilt into buffers kept between ticks, so a tick
    /// allocates nothing once they have grown to size.
    pub(super) fn update_bots(&mut self, now: f64, dt: f64) {
        let mut scratch = std::mem::take(&mut self.bot_scratch);
        scratch.bots.clear();
        scratch.bots.extend(
            self.players
                .values()
                .filter(|p| p.alive && p.is_bot())
                .map(|p| p.id),
        );
        if scratch.bots.is_empty() {
            self.bot_scratch = scratch;
            return;
        }
        if scratch.open.is_empty() {
            // The map never changes under a running world: list it once.
            scratch.open = self.map.maze.open_cells();
            scratch.coverage = vec![Coverage::new(&self.map.maze); 3];
            scratch.posts = posts(&self.map, &scratch.open);
        }
        // Everyone sees the world as it was at the start of the tick.
        scratch.living.clear();
        scratch.living.extend(
            self.players
                .values()
                .filter(|p| p.alive)
                .map(|p| (p.target(), p.team)),
        );
        self.track_sides(&mut scratch, now);
        scratch.health.clear();
        scratch.health.extend(
            self.map
                .pickups
                .iter()
                .zip(&self.pickup_back)
                .filter(|(spot, back)| {
                    back.is_none()
                        && matches!(spot.kind, PickupKind::Health | PickupKind::MegaHealth)
                })
                .map(|(spot, _)| spot.position()),
        );
        let teams = self.config.mode.has_teams();
        let can_fire = self.phase != MatchPhase::Ended;
        let roster = self.players.values().filter(|p| p.is_bot()).count();
        if now >= scratch.roles_at || roster != scratch.roster_size {
            self.hand_out_roles(&mut scratch, now, roster);
        }
        if !scratch.spawned.is_empty() {
            self.repost_holders(&scratch);
        }
        // What each bot is up to as the tick starts; updated as each thinks.
        scratch.plans.clear();
        for &id in &scratch.bots {
            let player = &self.players[&id];
            let brain = player.bot.as_deref();
            scratch.plans.push(Plan {
                id,
                team: player.team,
                goal: brain.and_then(Bot::goal),
                target: brain.and_then(Bot::engaged),
            });
        }

        for index in 0..scratch.bots.len() {
            let id = scratch.bots[index];
            let Some(mut brain) = self
                .players
                .get_mut(&id)
                .filter(|p| p.alive)
                .and_then(|p| p.bot.take())
            else {
                continue;
            };
            let player = &self.players[&id];
            let team = player.team;
            let friend = |other: Team| !teams || other == team;
            scratch.enemies.clear();
            scratch.enemies.extend(
                scratch
                    .living
                    .iter()
                    .filter(|(t, other)| t.id != id && !(teams && *other == team))
                    .map(|(t, _)| *t),
            );
            // Without teams nobody is a friend to keep near, but bots still
            // keep off each other's destinations and fights.
            scratch.allies.clear();
            if teams {
                scratch.allies.extend(
                    scratch
                        .living
                        .iter()
                        .filter(|(t, other)| t.id != id && *other == team)
                        .map(|(t, _)| (t.x, t.y)),
                );
            }
            scratch.claimed.clear();
            scratch.claimed.extend(
                scratch
                    .plans
                    .iter()
                    .filter(|p| p.id != id && friend(p.team))
                    .filter_map(|p| p.goal),
            );
            scratch.engaged.clear();
            scratch.engaged.extend(
                scratch
                    .plans
                    .iter()
                    .filter(|p| p.id != id && friend(p.team))
                    .filter_map(|p| p.target),
            );
            scratch.items.clear();
            scratch.items.extend(
                self.map
                    .pickups
                    .iter()
                    .zip(&self.pickup_back)
                    .filter(|(spot, back)| back.is_none() && player.wants(spot.kind))
                    .map(|(spot, _)| (spot.cell.0 as usize, spot.cell.1 as usize)),
            );
            let (home, enemy_home) = if teams {
                (scratch.home(team), scratch.home(other_team(team)))
            } else {
                (None, None)
            };
            let view = BotView {
                maze: &self.map.maze,
                open_cells: &scratch.open,
                x: player.x,
                y: player.y,
                health: player.health,
                weapon: player.weapon,
                slots: &player.slots,
                reloading: player.is_reloading(),
                ready: can_fire && player.ready_to_fire(now),
                enemies: &scratch.enemies,
                health_pickups: &scratch.health,
                items: &scratch.items,
                grenades: player.grenades,
                allies: &scratch.allies,
                claimed: &scratch.claimed,
                engaged: &scratch.engaged,
                home,
                enemy_home,
                coverage: scratch.coverage.get(team.code() as usize),
            };
            let action = brain.think(&view, dt as f32);
            scratch.plans[index].goal = brain.goal();
            scratch.plans[index].target = brain.engaged();
            let from = (player.x, player.y);
            let to = self.bot_step(id, from, (action.x, action.y));

            if let Some(player) = self.players.get_mut(&id) {
                player.bot = Some(brain);
                player.yaw = action.yaw;
                player.pitch = action.pitch;
                // As for a client: the stance, then the gait that depends on
                // it, then the move checked against both.
                player.set_stance(action.stance, now);
                player.set_gait(action.gait, now);
                if player.gait != action.gait {
                    scratch.refused_gaits += 1;
                }
                player.set_aim(action.aim, now);
                if let Some(to) = to {
                    let speed = player.speed_allowance(now);
                    let elapsed = (now - player.moved_at) as f32;
                    if plausible_step_scaled(from, to, elapsed, speed) {
                        (player.x, player.y) = to;
                        player.moved_at = now;
                    } else {
                        scratch.refused_moves += 1;
                    }
                }
                player.lift = if action.stance.can_jump() {
                    action.lift.clamp(0.0, MAX_JUMP_HEIGHT)
                } else {
                    0.0
                };
            }
            if let Some(weapon) = action.switch_to {
                self.switch_weapon(id, weapon, now);
            }
            if action.reload {
                self.start_reload(id, now);
            }
            if action.melee {
                self.melee(id, action.yaw, action.pitch, now);
            } else if action.throw {
                self.throw(id, action.yaw, action.pitch, now);
            } else if action.fire {
                self.fire(id, action.yaw, action.pitch, None, now);
            }
        }
        self.bot_scratch = scratch;
    }

    /// Mark where everyone stands on their side's coverage, and move each
    /// team's home towards where its players come into the map.
    fn track_sides(&self, scratch: &mut BotScratch, now: f64) {
        for coverage in &mut scratch.coverage {
            coverage.set_time(now as f32);
        }
        let BotScratch {
            living,
            alive_before,
            homes,
            coverage,
            spawned,
            ..
        } = scratch;
        spawned.clear();
        for (t, team) in living.iter() {
            coverage[team.code() as usize].visit(t.x, t.y);
            if alive_before.binary_search(&t.id).is_err() {
                // Just spawned (or joined): that is where this side comes in.
                spawned.push(t.id);
                let home = &mut homes[team.code() as usize];
                *home = Some(match *home {
                    Some((x, y)) => (x + (t.x - x) * HOME_BLEND, y + (t.y - y) * HOME_BLEND),
                    None => (t.x, t.y),
                });
            }
        }
        alive_before.clear();
        alive_before.extend(living.iter().map(|(t, _)| t.id));
        alive_before.sort_unstable();
    }

    /// Give every bot a role: in each team about a third hold posts (power
    /// items or chokepoints on their own half), a quarter flank, and the
    /// rest roam. The order turns each time, so the roles go round.
    fn hand_out_roles(&mut self, scratch: &mut BotScratch, now: f64, roster: usize) {
        scratch.roles_at = now + ROLE_PERIOD;
        scratch.roster_size = roster;
        scratch.turn = scratch.turn.wrapping_add(1);
        let teams = self.config.mode.has_teams();
        for team in [Team::Red, Team::Blue, Team::None] {
            scratch.team_bots.clear();
            scratch.team_bots.extend(
                self.players
                    .values()
                    .filter(|p| p.is_bot() && p.team == team)
                    .map(|p| p.id),
            );
            let n = scratch.team_bots.len();
            if n == 0 {
                continue;
            }
            scratch.team_bots.rotate_left(scratch.turn % n);
            // This side's half first: nearer its home than the enemy's.
            if let (Some(home), Some(enemy)) = (scratch.home(team), scratch.home(other_team(team)))
            {
                let lean = |&(x, y): &(usize, usize)| {
                    let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
                    (cx - home.0).hypot(cy - home.1) - (cx - enemy.0).hypot(cy - enemy.1)
                };
                scratch
                    .posts
                    .sort_unstable_by(|a, b| lean(a).total_cmp(&lean(b)));
            }
            let posts = &scratch.posts;
            let holders = if teams && n >= 3 && !posts.is_empty() {
                (n / 3).min(MAX_POSTS)
            } else {
                0
            };
            let flankers = if teams && n >= 2 { n.div_ceil(4) } else { 0 };
            for (k, &id) in scratch.team_bots.iter().enumerate() {
                let role = if k < holders {
                    Role::Holder {
                        post: posts[k % posts.len()],
                    }
                } else if k < holders + flankers {
                    Role::Flanker
                } else {
                    Role::Roamer
                };
                if let Some(bot) = self.players.get_mut(&id).and_then(|p| p.bot.as_mut()) {
                    bot.set_role(role);
                }
            }
        }
    }

    /// TDM spawns follow the fight, not a fixed side: a holder that comes
    /// back takes the post nearest where it came in that no teammate holds.
    fn repost_holders(&mut self, scratch: &BotScratch) {
        for &id in &scratch.spawned {
            let Some(me) = self.players.get(&id) else {
                continue;
            };
            let Some(Role::Holder { post: old }) = me.bot.as_ref().map(|b| b.role()) else {
                continue;
            };
            let held = |post: (usize, usize)| {
                self.players.values().any(|p| {
                    p.id != id
                        && p.team == me.team
                        && p.bot
                            .as_ref()
                            .is_some_and(|b| b.role() == Role::Holder { post })
                })
            };
            let distance =
                |&(x, y): &(usize, usize)| (x as f32 + 0.5 - me.x).hypot(y as f32 + 0.5 - me.y);
            let post = scratch
                .posts
                .iter()
                .filter(|&&p| !held(p))
                .min_by(|a, b| distance(a).total_cmp(&distance(b)))
                .copied()
                .unwrap_or(old);
            if let Some(bot) = self.players.get_mut(&id).and_then(|p| p.bot.as_mut()) {
                bot.set_role(Role::Holder { post });
            }
        }
    }

    /// Where a bot that wants to go `from` -> `to` ends up: walls stop it,
    /// and so do other players, which it steers around - along one axis,
    /// else sideways - instead of walking into them. None: it stays put.
    pub(super) fn bot_step(&self, id: u32, from: (f32, f32), to: (f32, f32)) -> Option<(f32, f32)> {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        if dx.abs() + dy.abs() < 1e-6 {
            return None;
        }
        let free = |at: (f32, f32)| {
            !collides(&self.map.maze, at.0, at.1) && !self.blocked_by_player(id, at)
        };
        if free(to) {
            return Some(to);
        }
        // Blocked by a wall alone: stay (the brain's own sliding already
        // kept it off walls, so this is rare).
        if collides(&self.map.maze, to.0, to.1) {
            return None;
        }
        [
            (to.0, from.1),
            (from.0, to.1),
            (from.0 - dy, from.1 + dx),
            (from.0 + dy, from.1 - dx),
        ]
        .into_iter()
        .find(|&at| free(at))
    }
}

/// Cells worth holding: the power items (mega health, rocket launcher,
/// railgun), or on a map without any, a few corridor cells near the middle,
/// apart from each other. Worked out once per world.
fn posts(map: &Map, open: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let power: Vec<(usize, usize)> = map
        .pickups
        .iter()
        .filter(|p| {
            matches!(
                p.kind,
                PickupKind::MegaHealth
                    | PickupKind::Weapon(Weapon::Rocket)
                    | PickupKind::Weapon(Weapon::Railgun)
            )
        })
        .map(|p| (p.cell.0 as usize, p.cell.1 as usize))
        .collect();
    if !power.is_empty() {
        return power;
    }
    let maze = &map.maze;
    let wall = |x: usize, y: usize, dx: i32, dy: i32| maze.is_wall(x as i32 + dx, y as i32 + dy);
    let middle = (maze.width as f32 / 2.0, maze.height as f32 / 2.0);
    let mut corridors: Vec<(usize, usize)> = open
        .iter()
        .copied()
        .filter(|&(x, y)| {
            let across =
                wall(x, y, 0, -1) && wall(x, y, 0, 1) && !wall(x, y, -1, 0) && !wall(x, y, 1, 0);
            let down =
                wall(x, y, -1, 0) && wall(x, y, 1, 0) && !wall(x, y, 0, -1) && !wall(x, y, 0, 1);
            across || down
        })
        .collect();
    let off_middle =
        |&(x, y): &(usize, usize)| (x as f32 + 0.5 - middle.0).hypot(y as f32 + 0.5 - middle.1);
    corridors.sort_by(|a, b| off_middle(a).total_cmp(&off_middle(b)));
    let mut posts: Vec<(usize, usize)> = Vec::new();
    for cell in corridors {
        if posts.len() == MAX_POSTS * 2 {
            break;
        }
        if posts
            .iter()
            .all(|p| p.0.abs_diff(cell.0) + p.1.abs_diff(cell.1) >= 6)
        {
            posts.push(cell);
        }
    }
    posts
}

impl BotScratch {
    /// Where `team` comes into the map, once anyone of it has spawned.
    fn home(&self, team: Team) -> Option<(f32, f32)> {
        self.homes[team.code() as usize]
    }

    /// Bot moves the server's speed check turned down.
    #[cfg(test)]
    pub(crate) fn refused_moves(&self) -> u32 {
        self.refused_moves
    }

    /// Gaits a bot asked for that the rules turned into another.
    #[cfg(test)]
    pub(crate) fn refused_gaits(&self) -> u32 {
        self.refused_gaits
    }
}

fn other_team(team: Team) -> Team {
    match team {
        Team::Red => Team::Blue,
        Team::Blue => Team::Red,
        Team::None => Team::None,
    }
}

/// One bot's plan as its friends see it.
#[derive(Clone, Copy)]
struct Plan {
    id: u32,
    team: Team,
    goal: Option<(usize, usize)>,
    target: Option<u32>,
}

/// Buffers `update_bots` refills every tick instead of allocating, and what
/// the bots share between ticks.
#[derive(Default)]
pub(crate) struct BotScratch {
    bots: Vec<u32>,
    living: Vec<(Target, Team)>,
    enemies: Vec<Target>,
    health: Vec<(f32, f32)>,
    items: Vec<(usize, usize)>,
    allies: Vec<(f32, f32)>,
    claimed: Vec<(usize, usize)>,
    engaged: Vec<u32>,
    plans: Vec<Plan>,
    /// The maze's open cells, listed once.
    open: Vec<(usize, usize)>,
    /// Per team (by code): which sectors its players walked when, and
    /// roughly where it comes into the map.
    coverage: Vec<Coverage>,
    homes: [Option<(f32, f32)>; 3],
    /// Ids alive last tick, sorted, to notice spawns, and this tick's.
    alive_before: Vec<u32>,
    spawned: Vec<u32>,
    /// Cells worth holding, listed once (sorted for a side when handed out).
    posts: Vec<(usize, usize)>,
    /// When the roles are next handed out, for how many bots they were, and
    /// how far the order has turned.
    roles_at: f64,
    roster_size: usize,
    turn: usize,
    team_bots: Vec<u32>,
    /// Moves the speed check turned down, and gaits the rules turned into
    /// something else: both should stay at zero.
    refused_moves: u32,
    refused_gaits: u32,
}
