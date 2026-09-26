//! Where players come back, and coming back.

use macroquad::math::{vec2, Vec2};

use crate::game::projectile::GRENADES_START;
use crate::game::trace::clear_line;
use crate::game::{GameMode, Gait, MatchPhase, Stance, MAX_HEALTH, SPAWN_PROTECTION};
use crate::protocol::Event;

use super::world::World;

/// A teammate this close to a spawn point makes it a poor choice: two
/// players dropped on one spot is a free double kill.
const CROWDED: f32 = 1.0;
/// Enemies further than this all count the same: past it a spot is safe
/// enough, and other things (sight, side, chance) should decide.
const DISTANCE_CAP: f32 = 16.0;
/// Coming back closer than this to an enemy is a last resort.
const SAFE_DISTANCE: f32 = 6.0;
const UNSAFE_PENALTY: f32 = 10.0;
/// Coming back in an enemy's line of sight (within this range) is nearly
/// as bad: that is how a spawn gets camped.
const SIGHT_RANGE: f32 = 20.0;
const SEEN_PENALTY: f32 = 12.0;
/// Team play: how much being on the own team's side counts, per tile.
const SIDE_WEIGHT: f32 = 0.35;
/// Spots within this much of the best score are equally likely picks.
const CLOSE_ENOUGH: f32 = 2.0;

impl World {
    /// A safe place to come back: away from every living enemy and out of
    /// their sight, on the team's own side in team play, and not predictable.
    ///
    /// Each candidate is scored: distance to the nearest enemy (capped, so a
    /// far corner is not always the answer), a heavy penalty if any enemy can
    /// see it or stands within SAFE_DISTANCE, a teammate standing on it rules
    /// it out, and in team modes a bonus for lying nearer the own team than
    /// the enemy. The pick is random among the spots close to the best score,
    /// so nobody can camp "the" spawn point.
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
        let (mut friends, mut enemies) = (Vec::new(), Vec::new());
        for p in self.players.values().filter(|p| p.alive && p.id != for_id) {
            if teams && Some(p.team) == team {
                friends.push(vec2(p.x, p.y));
            } else {
                enemies.push(vec2(p.x, p.y));
            }
        }
        let centroid = |group: &[Vec2]| {
            (!group.is_empty()).then(|| group.iter().copied().sum::<Vec2>() / group.len() as f32)
        };
        let sides = centroid(&friends).zip(centroid(&enemies));
        let maze = &self.map.maze;

        let score = |&(x, y): &(f32, f32)| -> f32 {
            let at = vec2(x, y);
            if friends.iter().any(|f| f.distance(at) < CROWDED) {
                return f32::MIN;
            }
            let nearest = enemies
                .iter()
                .map(|e| e.distance(at))
                .fold(DISTANCE_CAP, f32::min);
            let mut score = nearest;
            if nearest < SAFE_DISTANCE {
                score -= UNSAFE_PENALTY;
            }
            let seen = enemies
                .iter()
                .any(|e| e.distance(at) < SIGHT_RANGE && clear_line(maze, *e, at));
            if seen {
                score -= SEEN_PENALTY;
            }
            if let Some((own, theirs)) = sides {
                // Positive on the own team's side of the map.
                score += (theirs.distance(at) - own.distance(at)) * SIDE_WEIGHT;
            }
            score
        };
        let scores: Vec<f32> = points.iter().map(score).collect();
        let best = scores.iter().copied().fold(f32::MIN, f32::max);
        let finalists: Vec<usize> = (0..points.len())
            .filter(|&i| scores[i] >= best - CLOSE_ENOUGH)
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
        player.mounted = false;
        player.gait = Gait::Run;
        player.prev_gait = Gait::Run;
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
