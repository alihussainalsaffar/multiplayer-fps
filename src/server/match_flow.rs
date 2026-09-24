//! The life of a match: warmup, countdown, live play, results, and again.
//! Last Man Standing splits the live phase into rounds.

use crate::game::{GameMode, MatchPhase, Team};

use super::world::World;
use super::{COUNTDOWN, END_SCREEN, ROUND_PAUSE};

/// A match needs someone to fight; bots count.
const MIN_PLAYERS: usize = 2;
/// A long warmup warns this many seconds before the match starts.
const WARMUP_WARNING: f64 = 10.0;

impl World {
    pub(super) fn update_match(&mut self, now: f64) {
        let enough = self.players.len() >= MIN_PLAYERS;
        match self.phase {
            MatchPhase::Warmup => match self.phase_end {
                None if enough => {
                    let warmup = (self.config.warmup as f64).max(COUNTDOWN);
                    self.phase_end = Some(now + warmup);
                    self.warned = false;
                    self.log.push(format!("phase: countdown ({warmup:.0} s warmup)"));
                    self.announce(
                        format!("Warmup: the match starts in {warmup:.0} seconds. Kills don't count yet"),
                        now,
                    );
                }
                Some(_) if !enough => {
                    self.phase_end = None;
                    self.announce("Waiting for more players".to_string(), now);
                }
                Some(end) if now >= end => self.start_live(now),
                Some(end) if !self.warned && end - now <= WARMUP_WARNING && self.config.warmup as f64 > WARMUP_WARNING + 5.0 => {
                    self.warned = true;
                    self.announce(format!("{WARMUP_WARNING:.0} seconds to the match"), now);
                }
                _ => {}
            },
            MatchPhase::Live => {
                if !enough {
                    self.enter_warmup("not enough players", now);
                    return;
                }
                if self.config.mode == GameMode::LastManStanding {
                    self.update_round(now);
                }
                let out_of_time = self.phase_end.is_some_and(|end| now >= end);
                if self.phase == MatchPhase::Live && (out_of_time || self.frag_limit_reached()) {
                    self.end_match(now);
                }
            }
            MatchPhase::Ended => {
                if self.phase_end.is_some_and(|end| now >= end) {
                    if enough {
                        self.start_live(now);
                    } else {
                        self.enter_warmup("waiting for players", now);
                    }
                }
            }
        }
    }

    /// Seconds left in the current phase, for the HUD clock.
    pub(super) fn time_left(&self, now: f64) -> f32 {
        self.phase_end
            .map_or(0.0, |end| (end - now).max(0.0) as f32)
    }

    /// Red and blue: the sums of their players' frags.
    pub(super) fn team_score(&self) -> (i32, i32) {
        if !self.config.mode.has_teams() {
            return (0, 0);
        }
        let sum = |team| {
            self.players
                .values()
                .filter(|p| p.team == team)
                .map(|p| p.frags)
                .sum()
        };
        (sum(Team::Red), sum(Team::Blue))
    }

    fn frag_limit_reached(&self) -> bool {
        let limit = self.config.frag_limit;
        if limit <= 0 {
            return false;
        }
        if self.config.mode.has_teams() {
            let (red, blue) = self.team_score();
            red.max(blue) >= limit
        } else {
            self.players.values().any(|p| p.frags >= limit)
        }
    }

    /// Scores reset, everyone respawns spread out, the clock starts.
    fn start_live(&mut self, now: f64) {
        self.phase = MatchPhase::Live;
        self.phase_end = Some(now + self.config.time_limit as f64);
        self.round = 1;
        self.round_restart = None;
        for player in self.players.values_mut() {
            player.frags = 0;
            player.deaths = 0;
        }
        self.clear_projectiles();
        self.reset_pickups();
        self.respawn_everyone(now);
        let goal = match self.config.mode {
            GameMode::LastManStanding => format!("first to {} rounds", self.config.frag_limit),
            _ => format!("first to {} frags", self.config.frag_limit),
        };
        self.log.push(format!(
            "phase: live ({}, {goal})",
            self.config.mode.title()
        ));
        self.announce(format!("{}: fight! {goal}", self.config.mode.title()), now);
    }

    fn end_match(&mut self, now: f64) {
        self.phase = MatchPhase::Ended;
        self.phase_end = Some(now + END_SCREEN);
        self.round_restart = None;
        self.clear_projectiles();
        let result = self.result_text();
        self.log.push(format!("phase: ended ({result})"));
        self.announce(result, now);
    }

    fn enter_warmup(&mut self, why: &str, now: f64) {
        self.phase = MatchPhase::Warmup;
        self.phase_end = None;
        self.round_restart = None;
        self.log.push(format!("phase: warmup ({why})"));
        self.announce("Warmup: waiting for players".to_string(), now);
        // Last Man Standing's dead were waiting for a round that will not come.
        let waiting: Vec<u32> = self
            .players
            .values()
            .filter(|p| !p.alive)
            .map(|p| p.id)
            .collect();
        for id in waiting {
            self.respawn(id, now);
        }
    }

    /// One life each: when one player (or nobody) is left, the round is
    /// theirs, and after a pause everyone comes back for the next.
    fn update_round(&mut self, now: f64) {
        if let Some(restart) = self.round_restart {
            if now >= restart {
                self.round_restart = None;
                self.round += 1;
                self.clear_projectiles();
                self.respawn_everyone(now);
                self.announce(format!("Round {}: fight!", self.round), now);
            }
            return;
        }
        let living: Vec<u32> = self
            .players
            .values()
            .filter(|p| p.alive)
            .map(|p| p.id)
            .collect();
        if living.len() > 1 {
            return;
        }
        let text = match living.first().and_then(|id| self.players.get_mut(id)) {
            Some(winner) => {
                winner.frags += 1;
                format!("{} wins round {}", winner.name, self.round)
            }
            None => format!("Nobody survived round {}", self.round),
        };
        self.log.push(format!("round: {text}"));
        self.announce(text, now);
        self.round_restart = Some(now + ROUND_PAUSE);
    }

    /// Who won, for the announcement and the log.
    fn result_text(&self) -> String {
        if self.config.mode.has_teams() {
            let (red, blue) = self.team_score();
            return match red.cmp(&blue) {
                std::cmp::Ordering::Greater => format!("Red team wins {red} to {blue}"),
                std::cmp::Ordering::Less => format!("Blue team wins {blue} to {red}"),
                std::cmp::Ordering::Equal => format!("Draw, {red} to {blue}"),
            };
        }
        let unit = |n: i32| match (self.config.mode, n) {
            (GameMode::LastManStanding, 1) => "round",
            (GameMode::LastManStanding, _) => "rounds",
            (_, 1) => "frag",
            _ => "frags",
        };
        // Fewer deaths breaks a tie on frags.
        let mut ranked: Vec<_> = self.players.values().collect();
        ranked.sort_by_key(|p| (std::cmp::Reverse(p.frags), p.deaths));
        match ranked.as_slice() {
            [] => "The match is over".to_string(),
            [first, second, ..] if (first.frags, first.deaths) == (second.frags, second.deaths) => {
                format!("Draw at {} {}", first.frags, unit(first.frags))
            }
            [first, ..] => format!(
                "{} wins with {} {}",
                first.name,
                first.frags,
                unit(first.frags)
            ),
        }
    }
}
