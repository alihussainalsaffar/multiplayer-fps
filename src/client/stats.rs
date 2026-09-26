//! Personal stats, medals and the announcer's cues.
//!
//! Everything here is derived from the events this client already sees, so it
//! needs nothing extra from the server: shots fired are our own, hits come back
//! as `HitConfirmed`, kills and deaths as `Kill`. Lifetime totals are saved in
//! a small text file next to the settings.

use std::collections::VecDeque;
use std::path::PathBuf;

use super::state::{ClientState, FxEvent};
use crate::game::weapons::ALL_WEAPONS;
use crate::game::{MatchPhase, Weapon};

/// Kills this close together chain into a multi-kill.
const MULTIKILL_WINDOW: f32 = 4.0;

/// Something worth celebrating, for the HUD popup and the announcer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Medal {
    FirstBlood,
    Headshot,
    DoubleKill,
    TripleKill,
    MultiKill,
    KillingSpree,
    Rampage,
    Unstoppable,
    Godlike,
    /// A melee kill: beaten, not shot.
    Humiliation,
    /// Killed the player who was on a spree.
    Shutdown,
}

impl Medal {
    pub fn title(self) -> &'static str {
        match self {
            Medal::FirstBlood => "FIRST BLOOD",
            Medal::Headshot => "HEADSHOT",
            Medal::DoubleKill => "DOUBLE KILL",
            Medal::TripleKill => "TRIPLE KILL",
            Medal::MultiKill => "MULTI KILL",
            Medal::KillingSpree => "KILLING SPREE",
            Medal::Rampage => "RAMPAGE",
            Medal::Unstoppable => "UNSTOPPABLE",
            Medal::Godlike => "GODLIKE",
            Medal::Humiliation => "HUMILIATION",
            Medal::Shutdown => "SHUTDOWN",
        }
    }

    /// The announcer file for it, under `assets/sounds/announcer/`.
    pub fn voice(self) -> &'static str {
        match self {
            Medal::FirstBlood => "first_blood",
            Medal::Headshot => "headshot",
            Medal::DoubleKill => "double_kill",
            Medal::TripleKill => "triple_kill",
            Medal::MultiKill => "multi_kill",
            Medal::KillingSpree => "killing_spree",
            Medal::Rampage => "rampage",
            Medal::Unstoppable => "unstoppable",
            Medal::Godlike => "godlike",
            Medal::Humiliation => "humiliation",
            Medal::Shutdown => "denied",
        }
    }

    /// When several are earned at once only the grandest is announced.
    pub fn rank(self) -> u8 {
        match self {
            Medal::Headshot => 1,
            Medal::Humiliation => 2,
            Medal::FirstBlood => 3,
            Medal::Shutdown => 4,
            Medal::DoubleKill => 5,
            Medal::KillingSpree => 6,
            Medal::TripleKill => 7,
            Medal::Rampage => 8,
            Medal::MultiKill => 9,
            Medal::Unstoppable => 10,
            Medal::Godlike => 11,
        }
    }
}

/// Counters for one span of play (a match, or a lifetime).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tally {
    pub kills: u32,
    pub deaths: u32,
    pub headshots: u32,
    pub best_streak: u32,
    /// Per weapon index: shots fired, shots that hit, kills.
    pub fired: [u32; 5],
    pub landed: [u32; 5],
    pub weapon_kills: [u32; 5],
    pub matches: u32,
    pub wins: u32,
}

impl Tally {
    /// Share of shots that hit, over every weapon.
    pub fn accuracy(&self) -> f32 {
        let fired: u32 = self.fired.iter().sum();
        if fired == 0 {
            0.0
        } else {
            self.landed.iter().sum::<u32>() as f32 / fired as f32
        }
    }

    pub fn weapon_accuracy(&self, weapon: Weapon) -> f32 {
        let i = weapon.index() as usize;
        if self.fired[i] == 0 {
            0.0
        } else {
            self.landed[i] as f32 / self.fired[i] as f32
        }
    }

    /// Kills per death, with no deaths counting as one so it stays finite.
    pub fn kd(&self) -> f32 {
        self.kills as f32 / self.deaths.max(1) as f32
    }

    /// The weapon this player gets the most kills with.
    pub fn favourite(&self) -> Option<Weapon> {
        ALL_WEAPONS
            .iter()
            .copied()
            .filter(|w| self.weapon_kills[w.index() as usize] > 0)
            .max_by_key(|w| self.weapon_kills[w.index() as usize])
    }

    fn add(&mut self, other: &Tally) {
        self.kills += other.kills;
        self.deaths += other.deaths;
        self.headshots += other.headshots;
        self.best_streak = self.best_streak.max(other.best_streak);
        for i in 0..5 {
            self.fired[i] += other.fired[i];
            self.landed[i] += other.landed[i];
            self.weapon_kills[i] += other.weapon_kills[i];
        }
        self.matches += other.matches;
        self.wins += other.wins;
    }

    fn to_text(&self) -> String {
        let list = |a: &[u32; 5]| a.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        format!(
            "# maze wars lifetime stats\nkills = {}\ndeaths = {}\nheadshots = {}\nbest_streak = {}\n\
             fired = {}\nlanded = {}\nweapon_kills = {}\nmatches = {}\nwins = {}\n",
            self.kills,
            self.deaths,
            self.headshots,
            self.best_streak,
            list(&self.fired),
            list(&self.landed),
            list(&self.weapon_kills),
            self.matches,
            self.wins
        )
    }

    fn parse(text: &str) -> Tally {
        let mut t = Tally::default();
        let array = |v: &str| -> Option<[u32; 5]> {
            let parts: Vec<u32> = v.split(',').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
            parts.try_into().ok()
        };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            let number = value.parse::<u32>().ok();
            match key.trim() {
                "kills" => t.kills = number.unwrap_or(0),
                "deaths" => t.deaths = number.unwrap_or(0),
                "headshots" => t.headshots = number.unwrap_or(0),
                "best_streak" => t.best_streak = number.unwrap_or(0),
                "fired" => t.fired = array(value).unwrap_or_default(),
                "landed" => t.landed = array(value).unwrap_or_default(),
                "weapon_kills" => t.weapon_kills = array(value).unwrap_or_default(),
                "matches" => t.matches = number.unwrap_or(0),
                "wins" => t.wins = number.unwrap_or(0),
                _ => {}
            }
        }
        t
    }
}

/// Tracks this player's match and lifetime stats and hands out medals.
pub struct Stats {
    pub lifetime: Tally,
    pub this_match: Tally,
    streak: u32,
    /// Times of recent kills, for multi-kills.
    recent_kills: VecDeque<f32>,
    /// Anyone has scored this match yet (for first blood).
    blood_drawn: bool,
    /// Medals earned since the HUD last took them.
    earned: Vec<Medal>,
    /// Spree counts of other players, for shutdowns.
    others_streaks: std::collections::HashMap<u32, u32>,
    saved: bool,
}

impl Default for Stats {
    fn default() -> Self {
        Stats::new(Tally::default())
    }
}

impl Stats {
    pub fn new(lifetime: Tally) -> Stats {
        Stats {
            lifetime,
            this_match: Tally::default(),
            streak: 0,
            recent_kills: VecDeque::new(),
            blood_drawn: false,
            earned: Vec::new(),
            others_streaks: Default::default(),
            saved: false,
        }
    }

    pub fn path() -> PathBuf {
        super::settings::Settings::path().with_file_name("stats.txt")
    }

    /// Never fails: a missing or damaged file starts from zero.
    pub fn load() -> Stats {
        let lifetime = std::fs::read_to_string(Stats::path())
            .map(|t| Tally::parse(&t))
            .unwrap_or_default();
        Stats::new(lifetime)
    }

    /// Fold the current match into the lifetime totals and write them out.
    /// Idempotent per match, so calling it on both "match over" and "quit"
    /// cannot count a match twice.
    pub fn save_match(&mut self, won: bool) {
        if self.saved {
            return;
        }
        self.saved = true;
        let mut finished = self.this_match.clone();
        finished.matches = 1;
        finished.wins = u32::from(won);
        self.lifetime.add(&finished);
        let path = Stats::path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, self.lifetime.to_text());
    }

    /// The streak this life, for the HUD.
    pub fn streak(&self) -> u32 {
        self.streak
    }

    /// Medals earned since the last call, grandest first.
    pub fn take_medals(&mut self) -> Vec<Medal> {
        let mut medals = std::mem::take(&mut self.earned);
        medals.sort_by_key(|m| std::cmp::Reverse(m.rank()));
        medals
    }

    pub fn handle(&mut self, event: &FxEvent, state: &ClientState) {
        let me = state.my_id;
        match event {
            FxEvent::Shot { shot, mine: true } => {
                self.this_match.fired[shot.weapon.index() as usize] += 1;
            }
            FxEvent::HitConfirmed { .. } => {
                // A shotgun blast is one Hit event per victim however many
                // pellets landed, so this counts shots that landed, not pellets.
                let weapon = state.me.weapon;
                self.this_match.landed[weapon.index() as usize] += 1;
            }
            FxEvent::Kill {
                killer,
                victim,
                weapon,
                headshot,
                melee,
                ..
            } => self.kill(*killer, *victim, (*weapon, *headshot, *melee), me, state.time),
            FxEvent::PhaseChanged { phase } => {
                if *phase == MatchPhase::Live {
                    // A fresh match: new counters, and first blood is up again.
                    self.this_match = Tally::default();
                    self.streak = 0;
                    self.recent_kills.clear();
                    self.blood_drawn = false;
                    self.others_streaks.clear();
                    self.saved = false;
                }
            }
            _ => {}
        }
    }

    fn kill(&mut self, killer: u32, victim: u32, (weapon, headshot, melee): (Weapon, bool, bool), me: u32, now: f32) {
        let first = !self.blood_drawn && killer != victim && killer != 0;
        if killer != victim && killer != 0 {
            self.blood_drawn = true;
        }

        if victim == me {
            self.this_match.deaths += 1;
            self.streak = 0;
            self.recent_kills.clear();
        }
        if killer != me || victim == me {
            // Someone else scored: remember their spree, for shutdowns.
            if killer != victim && killer != 0 {
                *self.others_streaks.entry(killer).or_insert(0) += 1;
            }
            self.others_streaks.remove(&victim);
            return;
        }

        let t = &mut self.this_match;
        t.kills += 1;
        t.weapon_kills[weapon.index() as usize] += 1;
        if headshot {
            t.headshots += 1;
            self.earned.push(Medal::Headshot);
        }
        if first {
            self.earned.push(Medal::FirstBlood);
        }
        if melee {
            self.earned.push(Medal::Humiliation);
        }
        if self.others_streaks.remove(&victim).is_some_and(|s| s >= 5) {
            self.earned.push(Medal::Shutdown);
        }

        self.streak += 1;
        t.best_streak = t.best_streak.max(self.streak);
        match self.streak {
            5 => self.earned.push(Medal::KillingSpree),
            10 => self.earned.push(Medal::Rampage),
            15 => self.earned.push(Medal::Unstoppable),
            20 => self.earned.push(Medal::Godlike),
            _ => {}
        }

        while self.recent_kills.front().is_some_and(|&at| now - at > MULTIKILL_WINDOW) {
            self.recent_kills.pop_front();
        }
        self.recent_kills.push_back(now);
        match self.recent_kills.len() {
            2 => self.earned.push(Medal::DoubleKill),
            3 => self.earned.push(Medal::TripleKill),
            n if n >= 4 => self.earned.push(Medal::MultiKill),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{GameMode, Map};
    use crate::protocol::Shot;

    fn state() -> ClientState {
        ClientState::new(1, GameMode::Deathmatch, Map::generated(1))
    }

    fn kill(killer: u32, victim: u32, weapon: Weapon, headshot: bool) -> FxEvent {
        FxEvent::Kill {
            killer,
            victim,
            weapon,
            headshot,
            grenade: false,
            melee: false,
        }
    }

    #[test]
    fn two_quick_kills_make_a_double_and_a_slow_one_does_not() {
        let mut stats = Stats::default();
        let mut s = state();
        stats.handle(&kill(1, 2, Weapon::Smg, false), &s);
        s.time = 2.0;
        stats.handle(&kill(1, 3, Weapon::Smg, false), &s);
        assert!(stats.take_medals().contains(&Medal::DoubleKill));
        s.time = 10.0;
        stats.handle(&kill(1, 4, Weapon::Smg, false), &s);
        assert!(!stats.take_medals().contains(&Medal::DoubleKill));
    }

    #[test]
    fn first_blood_goes_to_the_first_kill_of_the_match_only() {
        let mut stats = Stats::default();
        let s = state();
        stats.handle(&kill(1, 2, Weapon::Smg, false), &s);
        assert!(stats.take_medals().contains(&Medal::FirstBlood));
        stats.handle(&kill(1, 3, Weapon::Smg, false), &s);
        assert!(!stats.take_medals().contains(&Medal::FirstBlood));

        // Someone else drew first blood in a new match: ours is not first.
        let mut other = Stats::default();
        other.handle(&kill(5, 6, Weapon::Smg, false), &s);
        other.handle(&kill(1, 2, Weapon::Smg, false), &s);
        assert!(!other.take_medals().contains(&Medal::FirstBlood));
    }

    #[test]
    fn a_spree_is_announced_at_five_and_dying_resets_it() {
        let mut stats = Stats::default();
        let mut s = state();
        for i in 0..5 {
            s.time = i as f32 * 10.0;
            stats.handle(&kill(1, 10 + i, Weapon::Railgun, false), &s);
        }
        assert!(stats.take_medals().contains(&Medal::KillingSpree));
        assert_eq!(stats.streak(), 5);
        stats.handle(&kill(9, 1, Weapon::Smg, false), &s);
        assert_eq!(stats.streak(), 0);
        assert_eq!(stats.this_match.best_streak, 5);
    }

    #[test]
    fn killing_someone_on_a_spree_is_a_shutdown() {
        let mut stats = Stats::default();
        let s = state();
        for victim in 10..15 {
            stats.handle(&kill(7, victim, Weapon::Smg, false), &s);
        }
        stats.take_medals();
        stats.handle(&kill(1, 7, Weapon::Shotgun, false), &s);
        assert!(stats.take_medals().contains(&Medal::Shutdown));
    }

    #[test]
    fn accuracy_counts_our_shots_and_hits_per_weapon() {
        let mut stats = Stats::default();
        let mut s = state();
        s.me.weapon = Weapon::Pistol;
        let shot = FxEvent::Shot {
            shot: Shot {
                shooter: 1,
                weapon: Weapon::Pistol,
                seed: 1,
                origin: (0.0, 0.0, 0.0),
                yaw: 0.0,
                pitch: 0.0,
                aimed: false,
                mounted: false,
            },
            mine: true,
        };
        for _ in 0..4 {
            stats.handle(&shot, &s);
        }
        stats.handle(
            &FxEvent::HitConfirmed {
                victim: 2,
                damage: 22,
                headshot: false,
            },
            &s,
        );
        assert!((stats.this_match.weapon_accuracy(Weapon::Pistol) - 0.25).abs() < 1e-6);
        assert!((stats.this_match.accuracy() - 0.25).abs() < 1e-6);
    }

    #[test]
    fn medals_come_out_grandest_first() {
        let mut stats = Stats::default();
        let s = state();
        stats.handle(&kill(1, 2, Weapon::Pistol, true), &s);
        let medals = stats.take_medals();
        assert_eq!(medals.first(), Some(&Medal::FirstBlood));
        assert!(medals.contains(&Medal::Headshot));
        assert!(!medals.contains(&Medal::Humiliation), "a pistol kill is no humiliation");
        // A melee kill is.
        let beaten = FxEvent::Kill {
            killer: 1,
            victim: 3,
            weapon: Weapon::Smg,
            headshot: false,
            grenade: false,
            melee: true,
        };
        stats.handle(&beaten, &s);
        assert!(stats.take_medals().contains(&Medal::Humiliation));
    }

    #[test]
    fn a_suicide_is_a_death_not_a_kill() {
        let mut stats = Stats::default();
        let s = state();
        stats.handle(&kill(1, 1, Weapon::Rocket, false), &s);
        assert_eq!(stats.this_match.kills, 0);
        assert_eq!(stats.this_match.deaths, 1);
        assert!(stats.take_medals().is_empty());
    }

    #[test]
    fn lifetime_totals_round_trip_through_text_and_a_match_counts_once() {
        let mut stats = Stats::default();
        let s = state();
        stats.handle(&kill(1, 2, Weapon::Railgun, true), &s);
        // Folding without writing a file: exercise the pure parts.
        let mut finished = stats.this_match.clone();
        finished.matches = 1;
        let mut lifetime = Tally::default();
        lifetime.add(&finished);
        assert_eq!(Tally::parse(&lifetime.to_text()), lifetime);
        assert_eq!(lifetime.favourite(), Some(Weapon::Railgun));
        assert_eq!(Tally::parse("junk\nkills = lots\nfired = 1,2"), Tally::default());
    }
}
