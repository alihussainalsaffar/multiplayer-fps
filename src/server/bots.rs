//! Bots as players: seated like humans, and acting through the same doors.
//!
//! A bot's brain (`crate::bot`) only decides. Its moves are checked against
//! the walls, and its trigger pulls, switches and reloads go through
//! `fire`, `switch_weapon` and `start_reload`, exactly like a client's.

use crate::bot::{Bot, BotView};
use crate::game::movement::collides;
use crate::game::{MatchPhase, PickupKind};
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

    /// Let every living bot think, then act on what it decided.
    pub(super) fn update_bots(&mut self, now: f64, dt: f64) {
        let bots: Vec<u32> = self
            .players
            .values()
            .filter(|p| p.alive && p.is_bot())
            .map(|p| p.id)
            .collect();
        if bots.is_empty() {
            return;
        }
        // Everyone sees the world as it was at the start of the tick.
        let living = self.targets();
        let health_pickups: Vec<(f32, f32)> = self
            .map
            .pickups
            .iter()
            .zip(&self.pickup_back)
            .filter(|(spot, back)| {
                back.is_none() && matches!(spot.kind, PickupKind::Health | PickupKind::MegaHealth)
            })
            .map(|(spot, _)| spot.position())
            .collect();
        let teams = self.config.mode.has_teams();
        let can_fire = self.phase != MatchPhase::Ended;

        for id in bots {
            let Some(mut brain) = self
                .players
                .get_mut(&id)
                .filter(|p| p.alive)
                .and_then(|p| p.bot.take())
            else {
                continue;
            };
            let player = &self.players[&id];
            let enemies: Vec<_> = living
                .iter()
                .filter(|t| {
                    let other = &self.players[&t.id];
                    t.id != id && !(teams && other.team == player.team)
                })
                .copied()
                .collect();
            let view = BotView {
                maze: &self.map.maze,
                x: player.x,
                y: player.y,
                health: player.health,
                weapon: player.weapon,
                slots: &player.slots,
                reloading: player.is_reloading(),
                ready: can_fire && player.ready_to_fire(now),
                enemies: &enemies,
                health_pickups: &health_pickups,
            };
            let action = brain.think(&view, dt as f32);

            let blocked = collides(&self.map.maze, action.x, action.y);
            if let Some(player) = self.players.get_mut(&id) {
                player.bot = Some(brain);
                if !blocked {
                    (player.x, player.y) = (action.x, action.y);
                    player.moved_at = now;
                }
                player.yaw = action.yaw;
                player.pitch = action.pitch;
            }
            if let Some(weapon) = action.switch_to {
                self.switch_weapon(id, weapon, now);
            }
            if action.reload {
                self.start_reload(id, now);
            }
            if action.fire {
                self.fire(id, action.yaw, action.pitch, now);
            }
        }
    }
}
