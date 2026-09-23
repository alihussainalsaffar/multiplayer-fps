//! Where players come back, and coming back.

use crate::game::projectile::GRENADES_START;
use crate::game::{GameMode, MatchPhase, Stance, MAX_HEALTH, SPAWN_PROTECTION};
use crate::protocol::Event;

use super::world::World;

/// A teammate this close to a spawn point makes it a poor choice: two
/// players dropped on one spot is a free double kill.
const CROWDED: f32 = 1.0;

impl World {
    /// The spawn point farthest from every living enemy, so nobody respawns
    /// in someone's crosshair. Ties (an empty map) are broken at random.
    pub(super) fn spawn_point(&mut self, for_id: u32) -> (f32, f32) {
        let mut points = self.map.spawns.clone();
        if points.is_empty() {
            points = self
                .map
                .maze
                .open_cells()
                .into_iter()
                .map(|(x, y)| (x as f32 + 0.5, y as f32 + 0.5))
                .collect();
        }
        let team = self.players.get(&for_id).map(|p| p.team);
        let teams = self.config.mode.has_teams();
        let others: Vec<(f32, f32, bool)> = self
            .players
            .values()
            .filter(|p| p.alive && p.id != for_id)
            .map(|p| (p.x, p.y, teams && Some(p.team) == team))
            .collect();

        let score = |&(x, y): &(f32, f32)| {
            others
                .iter()
                .map(|&(ox, oy, friend)| {
                    let d = (ox - x).hypot(oy - y);
                    match friend {
                        true if d < CROWDED => 0.0,
                        true => f32::MAX,
                        false => d,
                    }
                })
                .fold(f32::MAX, f32::min)
        };
        let scores: Vec<f32> = points.iter().map(score).collect();
        let best = scores.iter().copied().fold(f32::MIN, f32::max);
        let finalists: Vec<usize> = (0..points.len())
            .filter(|&i| scores[i] >= best - 1e-3)
            .collect();
        points[finalists[self.rng.below(finalists.len())]]
    }

    /// Back into the match with a fresh body and loadout.
    pub(super) fn respawn(&mut self, id: u32, now: f64) {
        let (x, y) = self.spawn_point(id);
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        (player.x, player.y) = (x, y);
        player.alive = true;
        player.health = MAX_HEALTH;
        player.armor = 0;
        player.give_spawn_loadout();
        player.reload_done = None;
        player.raised_at = now;
        player.next_fire = now;
        player.protected_until = now + SPAWN_PROTECTION as f64;
        player.respawn_at = None;
        player.overheal_drain = 0.0;
        player.moved_at = now;
        player.stance = Stance::Stand;
        player.prev_stance = Stance::Stand;
        player.lift = 0.0;
        player.aiming = false;
        player.grenades = GRENADES_START;
        let yaw = player.yaw;
        if let Some(bot) = player.bot.as_mut() {
            bot.respawn();
        }
        self.events.push(
            Event::Spawn {
                player: id,
                x,
                y,
                yaw,
            },
            now,
        );
    }

    /// Bring back the dead whose wait is over. Nobody comes back while the
    /// results are up, or mid-round in Last Man Standing.
    pub(super) fn update_respawns(&mut self, now: f64) {
        if self.phase == MatchPhase::Ended {
            return;
        }
        let due: Vec<u32> = self
            .players
            .values()
            .filter(|p| !p.alive && p.respawn_at.is_some_and(|at| now >= at))
            .map(|p| p.id)
            .collect();
        for id in due {
            self.respawn(id, now);
        }
    }

    /// Everyone back at once, spread out: each is placed away from the ones
    /// already placed. For match and round starts.
    pub(super) fn respawn_everyone(&mut self, now: f64) {
        // Everyone jumps to a new place at once: no shot fired from before
        // may be traced against where they were.
        self.history.clear();
        for player in self.players.values_mut() {
            player.alive = false;
        }
        let ids: Vec<u32> = self.players.keys().copied().collect();
        for id in ids {
            self.respawn(id, now);
        }
    }

    /// The dead of a Last Man Standing round wait for the next one; everyone
    /// else waits RESPAWN_DELAY.
    pub(super) fn one_life(&self) -> bool {
        self.config.mode == GameMode::LastManStanding && self.phase == MatchPhase::Live
    }
}
