//! Bots as players: seated like humans, and acting through the same doors.
//!
//! A bot's brain (`crate::bot`) only decides. Its moves are checked against
//! the walls, and its trigger pulls, switches and reloads go through
//! `fire`, `switch_weapon` and `start_reload`, exactly like a client's.

use crate::bot::{Bot, BotView};
use crate::game::movement::collides;
use crate::game::trace::Target;
use crate::game::{MatchPhase, PickupKind, Team, MAX_JUMP_HEIGHT};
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
        // Everyone sees the world as it was at the start of the tick.
        scratch.living.clear();
        scratch.living.extend(
            self.players
                .values()
                .filter(|p| p.alive)
                .map(|p| (p.target(), p.team)),
        );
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

        for &id in &scratch.bots {
            let Some(mut brain) = self
                .players
                .get_mut(&id)
                .filter(|p| p.alive)
                .and_then(|p| p.bot.take())
            else {
                continue;
            };
            let player = &self.players[&id];
            scratch.enemies.clear();
            scratch.enemies.extend(
                scratch
                    .living
                    .iter()
                    .filter(|(t, team)| t.id != id && !(teams && *team == player.team))
                    .map(|(t, _)| *t),
            );
            let view = BotView {
                maze: &self.map.maze,
                x: player.x,
                y: player.y,
                health: player.health,
                weapon: player.weapon,
                slots: &player.slots,
                reloading: player.is_reloading(),
                ready: can_fire && player.ready_to_fire(now),
                enemies: &scratch.enemies,
                health_pickups: &scratch.health,
                grenades: player.grenades,
            };
            let action = brain.think(&view, dt as f32);
            let from = (player.x, player.y);
            let to = self.bot_step(id, from, (action.x, action.y));

            if let Some(player) = self.players.get_mut(&id) {
                player.bot = Some(brain);
                if let Some((x, y)) = to {
                    (player.x, player.y) = (x, y);
                    player.moved_at = now;
                }
                player.yaw = action.yaw;
                player.pitch = action.pitch;
                player.set_stance(action.stance, now);
                player.set_aim(action.aim, now);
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
            if action.throw {
                self.throw(id, action.yaw, action.pitch, now);
            } else if action.fire {
                self.fire(id, action.yaw, action.pitch, None, now);
            }
        }
        self.bot_scratch = scratch;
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

/// Buffers `update_bots` refills every tick instead of allocating.
#[derive(Default)]
pub(crate) struct BotScratch {
    bots: Vec<u32>,
    living: Vec<(Target, Team)>,
    enemies: Vec<Target>,
    health: Vec<(f32, f32)>,
}
