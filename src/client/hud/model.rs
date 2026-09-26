//! The HUD's memory: everything that animates or ages, with no drawing in it.
//!
//! Kept apart from the drawing code so every rule here (how long a kill feed
//! line lives, how hit markers stack, which way a damage arrow points, how the
//! scoreboard sorts) is plain data and can be unit-tested without a GPU.

use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};

use macroquad::math::Vec2;

use crate::client::stats::{Medal, Tally};
use crate::game::weapons::ALL_WEAPONS;
use crate::game::{GameMode, Team, Weapon};
use crate::protocol::PlayerSnap;

// ------------------------------------------------------------ timed logs

/// A capped queue of items that expire. Used for the kill feed, chat,
/// announcements and pickup toasts, which all behave the same way.
#[derive(Debug, Clone)]
pub struct TimedLog<T> {
    items: VecDeque<(T, f32)>,
    cap: usize,
    life: f32,
}

impl<T> TimedLog<T> {
    pub fn new(cap: usize, life: f32) -> TimedLog<T> {
        TimedLog {
            items: VecDeque::with_capacity(cap + 1),
            cap,
            life,
        }
    }

    /// Newest last; the oldest is dropped when full.
    pub fn push(&mut self, item: T) {
        if self.items.len() == self.cap {
            self.items.pop_front();
        }
        self.items.push_back((item, 0.0));
    }

    pub fn tick(&mut self, dt: f32) {
        for (_, age) in &mut self.items {
            *age += dt;
        }
        let life = self.life;
        self.items.retain(|(_, age)| *age < life);
    }

    /// Oldest first, with each item's age.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&T, f32)> + ExactSizeIterator {
        self.items.iter().map(|(item, age)| (item, *age))
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn life(&self) -> f32 {
        self.life
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

/// Opacity of something that lives `life` seconds and fades over its last
/// `fade` seconds; also fades in over the first `fade_in`.
pub fn fade(age: f32, life: f32, fade_in: f32, fade: f32) -> f32 {
    let appear = if fade_in > 0.0 { (age / fade_in).min(1.0) } else { 1.0 };
    let vanish = ((life - age) / fade.max(1e-3)).clamp(0.0, 1.0);
    appear * vanish
}

// ------------------------------------------------------------- kill feed

pub const FEED_MAX: usize = 5;
pub const FEED_LIFE: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedKind {
    Frag,
    Suicide,
    /// Killed by the level or by someone who has since left without a name.
    World,
}

#[derive(Debug, Clone)]
pub struct FeedEntry {
    pub kind: FeedKind,
    pub killer: String,
    pub killer_team: Team,
    pub victim: String,
    pub victim_team: Team,
    pub weapon: Weapon,
    pub headshot: bool,
    /// A frag grenade did it: the feed shows a grenade, not the weapon.
    pub grenade: bool,
    /// A melee strike did it: the feed shows a knife.
    pub melee: bool,
    /// This player did the killing.
    pub by_me: bool,
    /// This player was killed.
    pub on_me: bool,
    /// Measured text widths (font px, killer, victim), cached so a line is
    /// measured once per font size instead of every frame.
    pub widths: Cell<(u16, f32, f32)>,
}

impl FeedEntry {
    pub fn classify(killer: u32, victim: u32) -> FeedKind {
        if killer == 0 {
            FeedKind::World
        } else if killer == victim {
            FeedKind::Suicide
        } else {
            FeedKind::Frag
        }
    }
}

pub fn new_feed() -> TimedLog<FeedEntry> {
    TimedLog::new(FEED_MAX, FEED_LIFE)
}

// ------------------------------------------------------------ hit marker

/// Seconds a plain hit marker stays up.
pub const HIT_LIFE: f32 = 0.25;
pub const HEAD_LIFE: f32 = 0.35;
pub const KILL_LIFE: f32 = 0.5;
/// Hits closer together than this build one heavier marker instead of
/// restarting it, so an SMG burst reads as a burst.
pub const STACK_WINDOW: f32 = 0.3;
pub const MAX_STACK: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitMarker {
    pub age: f32,
    pub stack: u32,
    pub headshot: bool,
    pub kill: bool,
}

impl Default for HitMarker {
    fn default() -> HitMarker {
        HitMarker {
            age: f32::INFINITY,
            stack: 0,
            headshot: false,
            kill: false,
        }
    }
}

impl HitMarker {
    pub fn hit(&mut self, headshot: bool) {
        if self.age < STACK_WINDOW {
            self.stack = (self.stack + 1).min(MAX_STACK);
            self.headshot |= headshot;
        } else {
            self.stack = 1;
            self.headshot = headshot;
            self.kill = false;
        }
        self.age = 0.0;
    }

    /// The last hit was a kill: the marker turns into a frag confirm.
    pub fn confirm_kill(&mut self, headshot: bool) {
        self.kill = true;
        self.headshot |= headshot;
        self.stack = self.stack.max(1);
        self.age = 0.0;
    }

    pub fn life(&self) -> f32 {
        if self.kill {
            KILL_LIFE
        } else if self.headshot {
            HEAD_LIFE
        } else {
            HIT_LIFE
        }
    }

    pub fn visible(&self) -> bool {
        self.age < self.life()
    }

    pub fn tick(&mut self, dt: f32) {
        self.age += dt;
    }

    /// 1.0 for a single hit, heavier for each stacked one.
    pub fn weight(&self) -> f32 {
        1.0 + 0.45 * (self.stack.max(1) - 1) as f32
    }
}

// ---------------------------------------------------------- damage numbers

/// Hits closer together than this add up into one number (a shotgun blast
/// reads as "80", not ten overlapping "8"s).
pub const NUMBER_MERGE: f32 = 0.12;
pub const NUMBER_LIFE: f32 = 0.8;
pub const NUMBERS_MAX: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DamageNumber {
    pub amount: i32,
    pub headshot: bool,
    /// Horizontal scatter so consecutive numbers do not sit on each other.
    pub drift: f32,
}

#[derive(Debug, Clone)]
pub struct DamageNumbers {
    pub log: TimedLog<DamageNumber>,
    serial: u32,
}

impl Default for DamageNumbers {
    fn default() -> DamageNumbers {
        DamageNumbers {
            log: TimedLog::new(NUMBERS_MAX, NUMBER_LIFE),
            serial: 0,
        }
    }
}

impl DamageNumbers {
    pub fn add(&mut self, amount: i32, headshot: bool) {
        if let Some((last, age)) = self.log.items.back_mut() {
            if *age < NUMBER_MERGE {
                last.amount += amount;
                last.headshot |= headshot;
                *age = 0.0;
                return;
            }
        }
        self.serial = self.serial.wrapping_add(1);
        // Golden-ratio scatter: evenly spread, never random-looking clumps.
        let drift = ((self.serial as f32 * 0.618_034).fract() - 0.5) * 2.0;
        self.log.push(DamageNumber {
            amount,
            headshot,
            drift,
        });
    }
}

// ---------------------------------------------------------- damage arrows

pub const ARROW_LIFE: f32 = 1.1;
pub const ARROWS_MAX: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DamageArrow {
    /// Where the shooter stood. Stored rather than the angle, so the arrow
    /// keeps pointing at them while the player turns.
    pub from: Vec2,
    pub damage: i32,
}

/// Wrap an angle into (-PI, PI].
pub fn wrap_angle(a: f32) -> f32 {
    let mut a = (a + PI).rem_euclid(TAU) - PI;
    if a <= -PI {
        a += TAU;
    }
    a
}

/// Where an attacker is relative to the view, in radians: 0 straight ahead,
/// positive to the right, +-PI behind.
///
/// A player with yaw `a` looks along (cos a, sin a) in maze x/y, and the world
/// is drawn with maze y as +z under a right-handed camera, so the right hand
/// points along (-sin a, cos a): turning towards +y is turning right.
pub fn damage_angle(me: Vec2, yaw: f32, from: Vec2) -> f32 {
    let d = from - me;
    if d.length_squared() < 1e-8 {
        return 0.0;
    }
    wrap_angle(d.y.atan2(d.x) - yaw)
}

/// Screen-space unit vector (y down) for a relative angle: 0 is up.
pub fn screen_dir(relative: f32) -> Vec2 {
    Vec2::new(relative.sin(), -relative.cos())
}

// ---------------------------------------------------------------- clock

/// "mm:ss", rounding up so a timer never shows 00:00 while time remains.
pub fn format_clock(seconds: f32) -> String {
    let total = if seconds.is_finite() { seconds.max(0.0).ceil() as u32 } else { 0 };
    format!("{:02}:{:02}", total / 60, total % 60)
}

pub fn ordinal(n: usize) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

// ------------------------------------------------------------ scoreboard

/// Frags high to low, then deaths low to high, then name, so the order is
/// stable from frame to frame.
pub fn score_order(a: &PlayerSnap, b: &PlayerSnap) -> Ordering {
    b.frags
        .cmp(&a.frags)
        .then(a.deaths.cmp(&b.deaths))
        .then_with(|| a.name.cmp(&b.name))
        .then(a.id.cmp(&b.id))
}

pub fn ranked(players: &[PlayerSnap]) -> Vec<&PlayerSnap> {
    let mut sorted: Vec<&PlayerSnap> = players.iter().collect();
    sorted.sort_by(|a, b| score_order(a, b));
    sorted
}

#[derive(Debug, Default)]
pub struct TeamSplit<'a> {
    pub red: Vec<&'a PlayerSnap>,
    pub blue: Vec<&'a PlayerSnap>,
    /// Players not on a team yet (joining mid-switch); listed after both.
    pub unassigned: Vec<&'a PlayerSnap>,
    pub red_frags: i32,
    pub blue_frags: i32,
}

pub fn split_teams(players: &[PlayerSnap]) -> TeamSplit<'_> {
    let mut split = TeamSplit::default();
    for p in ranked(players) {
        match p.team {
            Team::Red => {
                split.red_frags += p.frags;
                split.red.push(p);
            }
            Team::Blue => {
                split.blue_frags += p.frags;
                split.blue.push(p);
            }
            Team::None => split.unassigned.push(p),
        }
    }
    split
}

/// 1-based rank of a player and how many are playing.
pub fn placement(players: &[PlayerSnap], id: u32) -> Option<(usize, usize)> {
    let me = players.iter().find(|p| p.id == id)?;
    let ahead = players
        .iter()
        .filter(|p| score_order(p, me) == Ordering::Less)
        .count();
    Some((ahead + 1, players.len()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Winner {
    Team(Team),
    Player(String),
    Draw,
    Nobody,
}

/// Who took the match, from what the client can see.
pub fn winner(mode: GameMode, team_score: (i32, i32), players: &[PlayerSnap]) -> Winner {
    if mode.has_teams() {
        return match team_score.0.cmp(&team_score.1) {
            Ordering::Greater => Winner::Team(Team::Red),
            Ordering::Less => Winner::Team(Team::Blue),
            Ordering::Equal => Winner::Draw,
        };
    }
    let order = ranked(players);
    match (order.first(), order.get(1)) {
        (None, _) => Winner::Nobody,
        (Some(a), Some(b)) if a.frags == b.frags && a.deaths == b.deaths => Winner::Draw,
        (Some(a), _) => Winner::Player(a.name.clone()),
    }
}

// ------------------------------------------------------------- crosshair

/// Screen pixels per radian at the centre of a perspective view with this
/// vertical field of view, so the crosshair can show a weapon's real cone.
pub fn pixels_per_radian(fov_deg: f32, screen_h: f32) -> f32 {
    let half = (fov_deg.clamp(20.0, 150.0) * 0.5).to_radians();
    (screen_h * 0.5) / half.tan()
}

/// How far the crosshair opens right after a shot: a quick kick that
/// settles in about a quarter of a second.
pub fn fire_kick(since_fire: f32) -> f32 {
    if since_fire.is_finite() && since_fire >= 0.0 {
        (-since_fire * 14.0).exp()
    } else {
        0.0
    }
}

// ----------------------------------------------------- aiming down sights

/// A non-scoped gun's crosshair is fully gone at this aim: its sights are
/// the crosshair now.
pub const CROSSHAIR_GONE: f32 = 0.7;
/// A scoped gun's scope comes in from this aim (the viewmodel is hidden past
/// it, see `render::viewmodel::SCOPE_HIDE`) and is fully up at 1.
pub const SCOPE_IN: f32 = crate::client::render::viewmodel::SCOPE_HIDE;

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of the crosshair shows at this aim (0 hip .. 1 sights up). An
/// iron-sighted gun fades it out as the sights come up; a scoped gun keeps
/// it until the scope's own reticle takes over.
pub fn crosshair_alpha(scoped: bool, aim: f32) -> f32 {
    if scoped {
        1.0 - scope_alpha(true, aim)
    } else {
        1.0 - smoothstep(aim / CROSSHAIR_GONE)
    }
}

/// How far the scope overlay has faded in at this aim: nothing below
/// [`SCOPE_IN`], all of it at 1. Always 0 for a gun without a scope.
pub fn scope_alpha(scoped: bool, aim: f32) -> f32 {
    if scoped {
        smoothstep((aim - SCOPE_IN) / (1.0 - SCOPE_IN))
    } else {
        0.0
    }
}

/// The share of the hip-fire spread a shot has at this aim, for the
/// crosshair's cone: the weapon's `ads_spread` fully aimed.
pub fn aimed_spread(weapon: Weapon, aim: f32) -> f32 {
    let spec = weapon.spec();
    spec.spread * (1.0 + (spec.ads_spread - 1.0) * smoothstep(aim))
}

// ---------------------------------------------------------------- medals

/// Seconds a medal takes to pop in, stays up, and fades out.
pub const MEDAL_POP: f32 = 0.22;
pub const MEDAL_HOLD: f32 = 1.6;
pub const MEDAL_FADE: f32 = 0.4;
pub const MEDAL_LIFE: f32 = MEDAL_POP + MEDAL_HOLD + MEDAL_FADE;
/// More than this many waiting and the queue plays faster.
pub const MEDAL_BACKLOG: usize = 3;
pub const MEDAL_RUSH: f32 = 2.5;
/// A burst beyond this is not worth replaying; the oldest waiting go first.
pub const MEDAL_QUEUE_MAX: usize = 10;

/// Medals shown one at a time, in the order earned.
#[derive(Debug, Clone, Default)]
pub struct MedalQueue {
    pending: VecDeque<Medal>,
    current: Option<(Medal, f32)>,
}

impl MedalQueue {
    pub fn push(&mut self, medal: Medal) {
        if self.current.is_none() {
            self.current = Some((medal, 0.0));
            return;
        }
        if self.pending.len() == MEDAL_QUEUE_MAX {
            self.pending.pop_front();
        }
        self.pending.push_back(medal);
    }

    /// How fast the current medal ages: normal, or rushed through a backlog.
    pub fn speed(&self) -> f32 {
        if self.pending.len() > MEDAL_BACKLOG {
            MEDAL_RUSH
        } else {
            1.0
        }
    }

    pub fn tick(&mut self, dt: f32) {
        let speed = self.speed();
        if let Some((_, age)) = &mut self.current {
            *age += dt * speed;
            if *age >= MEDAL_LIFE {
                self.current = None;
            }
        }
        if self.current.is_none() {
            self.current = self.pending.pop_front().map(|m| (m, 0.0));
        }
    }

    /// The medal on screen and its age in medal-seconds.
    pub fn current(&self) -> Option<(Medal, f32)> {
        self.current
    }

    pub fn waiting(&self) -> usize {
        self.pending.len()
    }

    pub fn clear(&mut self) {
        self.pending.clear();
        self.current = None;
    }
}

/// 0 (plain) to 3 (legendary), from `Medal::rank`.
pub fn medal_tier(medal: Medal) -> u8 {
    match medal.rank() {
        0..=2 => 0,
        3..=5 => 1,
        6..=8 => 2,
        _ => 3,
    }
}

/// Size and opacity of a medal banner at `age`: overshoots in, holds, fades.
pub fn medal_pop(age: f32) -> (f32, f32) {
    let a = fade(age, MEDAL_LIFE, MEDAL_POP * 0.5, MEDAL_FADE);
    let t = (age / MEDAL_POP).clamp(0.0, 1.0);
    // Ease-out-back from 0.4: lands a little past full size and settles.
    let c = 2.2;
    let back = 1.0 + (c + 1.0) * (t - 1.0).powi(3) + c * (t - 1.0).powi(2);
    let scale = 0.4 + 0.6 * back;
    // And shrinks slightly as it leaves.
    let out = ((age - (MEDAL_LIFE - MEDAL_FADE)) / MEDAL_FADE).clamp(0.0, 1.0);
    (scale * (1.0 - 0.12 * out), a)
}

/// Medals earned this match, grandest first, with counts.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MedalTally {
    counts: Vec<(Medal, u32)>,
}

impl MedalTally {
    pub fn add(&mut self, medal: Medal) {
        match self.counts.iter_mut().find(|(m, _)| *m == medal) {
            Some((_, n)) => *n += 1,
            None => {
                self.counts.push((medal, 1));
                self.counts.sort_by_key(|(m, _)| std::cmp::Reverse(m.rank()));
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (Medal, u32)> + '_ {
        self.counts.iter().copied()
    }

    pub fn total(&self) -> u32 {
        self.counts.iter().map(|(_, n)| n).sum()
    }

    pub fn clear(&mut self) {
        self.counts.clear();
    }
}

// ----------------------------------------------------------- match summary

/// One weapon's line on the end-of-match panel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeaponLine {
    pub weapon: Weapon,
    pub fired: u32,
    pub landed: u32,
    pub kills: u32,
}

impl WeaponLine {
    pub fn accuracy(&self) -> f32 {
        if self.fired == 0 {
            0.0
        } else {
            (self.landed as f32 / self.fired as f32).min(1.0)
        }
    }
}

/// This player's match in numbers, for the results screen. Plain data, so
/// the HUD never holds on to `Stats` itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MatchSummary {
    pub kills: u32,
    pub deaths: u32,
    pub headshots: u32,
    pub best_streak: u32,
    /// Weapons actually used (fired or scored with), in slot order.
    pub weapons: Vec<WeaponLine>,
}

impl MatchSummary {
    pub fn from_tally(t: &Tally) -> MatchSummary {
        let weapons = ALL_WEAPONS
            .iter()
            .map(|&weapon| {
                let i = weapon.index() as usize;
                WeaponLine {
                    weapon,
                    fired: t.fired[i],
                    landed: t.landed[i],
                    kills: t.weapon_kills[i],
                }
            })
            .filter(|l| l.fired > 0 || l.kills > 0)
            .collect();
        MatchSummary {
            kills: t.kills,
            deaths: t.deaths,
            headshots: t.headshots,
            best_streak: t.best_streak,
            weapons,
        }
    }

    /// The same finite K/D as `Tally::kd`.
    pub fn kd(&self) -> f32 {
        self.kills as f32 / self.deaths.max(1) as f32
    }

    pub fn accuracy(&self) -> f32 {
        let fired: u32 = self.weapons.iter().map(|w| w.fired).sum();
        let landed: u32 = self.weapons.iter().map(|w| w.landed).sum();
        if fired == 0 {
            0.0
        } else {
            (landed as f32 / fired as f32).min(1.0)
        }
    }
}

// ------------------------------------------------------------ team chat

pub const TEAM_PREFIX: &str = "(team) ";

/// Splits the "(team) " marker off a chat line.
pub fn team_chat(text: &str) -> (bool, &str) {
    match text.strip_prefix(TEAM_PREFIX) {
        Some(rest) => (true, rest),
        None => (false, text),
    }
}

// ------------------------------------------------------------- net graph

/// The graph keeps one bar per bin, so its time span does not depend on the
/// frame rate: 60 bins of 0.1 s is the last six seconds.
pub const NET_BIN: f32 = 0.1;
pub const NET_BINS: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NetBin {
    /// Worst ping seen in the bin.
    pub ping: u32,
    pub stalled: bool,
}

#[derive(Debug, Clone, Default)]
pub struct NetGraph {
    bins: VecDeque<NetBin>,
    open: Option<NetBin>,
    bin_age: f32,
    last_time: Option<f32>,
    /// Frame-to-frame times (ms) this window, for the worst-frame readout.
    worst_frame: VecDeque<f32>,
    frame_bin_worst: f32,
    stall_since: Option<f32>,
}

impl NetGraph {
    /// Called once per frame with the clock and the connection's state.
    pub fn sample(&mut self, time: f32, ping: u32, stalled: bool) {
        let dt = match self.last_time {
            Some(last) if time >= last => (time - last).min(1.0),
            Some(_) => {
                // The clock went backwards (a new session): start over.
                *self = NetGraph::default();
                0.0
            }
            None => 0.0,
        };
        self.last_time = Some(time);
        self.stall_since = if stalled { Some(self.stall_since.unwrap_or(time)) } else { None };
        self.frame_bin_worst = self.frame_bin_worst.max(dt * 1000.0);

        let bin = self.open.get_or_insert(NetBin { ping, stalled });
        bin.ping = bin.ping.max(ping);
        bin.stalled |= stalled;
        self.bin_age += dt;
        while self.bin_age >= NET_BIN {
            self.bin_age -= NET_BIN;
            let closed = self.open.take().unwrap_or(NetBin { ping, stalled });
            if self.bins.len() == NET_BINS {
                self.bins.pop_front();
                self.worst_frame.pop_front();
            }
            self.bins.push_back(closed);
            self.worst_frame.push_back(self.frame_bin_worst);
            self.frame_bin_worst = 0.0;
            self.open = Some(NetBin { ping, stalled });
        }
    }

    /// Oldest first.
    pub fn bins(&self) -> impl ExactSizeIterator<Item = &NetBin> {
        self.bins.iter()
    }

    pub fn peak(&self) -> u32 {
        self.bins.iter().map(|b| b.ping).max().unwrap_or(0)
    }

    /// Mean change between neighbouring bins, in ms.
    pub fn jitter(&self) -> f32 {
        if self.bins.len() < 2 {
            return 0.0;
        }
        let total: u32 = self
            .bins
            .iter()
            .zip(self.bins.iter().skip(1))
            .map(|(a, b)| a.ping.abs_diff(b.ping))
            .sum();
        total as f32 / (self.bins.len() - 1) as f32
    }

    /// The longest frame in the window, in ms.
    pub fn worst_frame_ms(&self) -> f32 {
        self.worst_frame.iter().copied().fold(self.frame_bin_worst, f32::max)
    }

    /// Seconds since snapshots stopped arriving, while they have.
    pub fn stale_for(&self) -> Option<f32> {
        Some(self.last_time? - self.stall_since?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::FLAG_ALIVE;
    use std::f32::consts::FRAC_PI_2;

    fn snap(id: u32, name: &str, frags: i32, deaths: u32, team: Team) -> PlayerSnap {
        PlayerSnap {
            id,
            name: name.into(),
            x: 0.0,
            y: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            health: 100,
            armor: 0,
            frags,
            deaths,
            weapon: Weapon::Pistol,
            mag: 12,
            reserve: 0,
            owned: 1,
            skin: 1,
            team,
            flags: FLAG_ALIVE,
            ping: 20,
            stance: crate::game::Stance::Stand,
            lift: 0.0,
            grenades: 2,
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (wrap_angle(a - b)).abs() < 1e-4
    }

    #[test]
    fn damage_arrow_points_at_the_attacker_in_all_four_quadrants() {
        let me = Vec2::new(5.0, 5.0);
        // Facing +x (yaw 0).
        assert!(close(damage_angle(me, 0.0, Vec2::new(9.0, 5.0)), 0.0), "ahead");
        assert!(close(damage_angle(me, 0.0, Vec2::new(5.0, 9.0)), FRAC_PI_2), "+y is on the right");
        assert!(close(damage_angle(me, 0.0, Vec2::new(5.0, 1.0)), -FRAC_PI_2), "-y is on the left");
        assert!(close(damage_angle(me, 0.0, Vec2::new(1.0, 5.0)).abs(), PI), "behind");
        // Diagonals, one per quadrant.
        let q = PI / 4.0;
        assert!(close(damage_angle(me, 0.0, Vec2::new(6.0, 6.0)), q));
        assert!(close(damage_angle(me, 0.0, Vec2::new(4.0, 6.0)), 3.0 * q));
        assert!(close(damage_angle(me, 0.0, Vec2::new(4.0, 4.0)), -3.0 * q));
        assert!(close(damage_angle(me, 0.0, Vec2::new(6.0, 4.0)), -q));
        // Turning towards the attacker brings the arrow to the front.
        assert!(close(damage_angle(me, FRAC_PI_2, Vec2::new(5.0, 9.0)), 0.0));
        // Facing -y: an attacker at +x is on the right.
        assert!(close(damage_angle(me, -FRAC_PI_2, Vec2::new(9.0, 5.0)), FRAC_PI_2));
        // Yaw far outside (-PI, PI] still wraps.
        assert!(close(damage_angle(me, 4.0 * TAU, Vec2::new(9.0, 5.0)), 0.0));
        // Standing on the same spot does not produce NaN.
        assert_eq!(damage_angle(me, 1.0, me), 0.0);
    }

    #[test]
    fn screen_direction_puts_zero_up_and_positive_right() {
        let up = screen_dir(0.0);
        assert!(up.x.abs() < 1e-6 && (up.y + 1.0).abs() < 1e-6);
        let right = screen_dir(FRAC_PI_2);
        assert!((right.x - 1.0).abs() < 1e-6 && right.y.abs() < 1e-6);
        let down = screen_dir(PI);
        assert!((down.y - 1.0).abs() < 1e-6);
    }

    #[test]
    fn wrap_angle_stays_in_range() {
        for i in -50..50 {
            let a = wrap_angle(i as f32 * 0.7);
            assert!(a > -PI - 1e-5 && a <= PI + 1e-5, "{a}");
        }
        assert!(close(wrap_angle(3.0 * PI), PI));
    }

    #[test]
    fn kill_feed_caps_at_five_and_ages_out() {
        let mut feed = new_feed();
        for i in 0..8 {
            feed.push(FeedEntry {
                kind: FeedKind::Frag,
                killer: format!("k{i}"),
                killer_team: Team::None,
                victim: "v".into(),
                victim_team: Team::None,
                weapon: Weapon::Smg,
                headshot: false,
                grenade: false,
                melee: false,
                by_me: false,
                on_me: false,
                widths: Cell::new((0, 0.0, 0.0)),
            });
            feed.tick(0.1);
        }
        assert_eq!(feed.len(), FEED_MAX);
        // Oldest dropped first: k3..k7 remain.
        let names: Vec<&str> = feed.iter().map(|(e, _)| e.killer.as_str()).collect();
        assert_eq!(names, ["k3", "k4", "k5", "k6", "k7"]);
        // k3 is 0.5 s old; after 4.6 s more it is past the 5 s life, k7 is not.
        feed.tick(4.55);
        let names: Vec<&str> = feed.iter().map(|(e, _)| e.killer.as_str()).collect();
        assert_eq!(names, ["k4", "k5", "k6", "k7"]);
        feed.tick(1.0);
        assert!(feed.is_empty());
    }

    #[test]
    fn feed_kinds_word_suicides_and_world_kills() {
        assert_eq!(FeedEntry::classify(3, 4), FeedKind::Frag);
        assert_eq!(FeedEntry::classify(4, 4), FeedKind::Suicide);
        assert_eq!(FeedEntry::classify(0, 4), FeedKind::World);
    }

    #[test]
    fn fade_rises_holds_and_falls() {
        assert_eq!(fade(0.0, 5.0, 0.2, 0.5), 0.0);
        assert!((fade(0.1, 5.0, 0.2, 0.5) - 0.5).abs() < 1e-6);
        assert_eq!(fade(2.0, 5.0, 0.2, 0.5), 1.0);
        assert!((fade(4.75, 5.0, 0.2, 0.5) - 0.5).abs() < 1e-5);
        assert_eq!(fade(6.0, 5.0, 0.2, 0.5), 0.0);
    }

    #[test]
    fn hit_markers_stack_within_the_window_and_reset_after() {
        let mut m = HitMarker::default();
        assert!(!m.visible());
        m.hit(false);
        assert_eq!(m.stack, 1);
        assert!(m.visible());
        m.tick(0.1);
        m.hit(false);
        m.tick(0.1);
        m.hit(true);
        assert_eq!(m.stack, 3);
        assert!(m.headshot, "a headshot anywhere in the burst marks it");
        assert!(m.weight() > 1.8);
        for _ in 0..5 {
            m.hit(false);
        }
        assert_eq!(m.stack, MAX_STACK, "capped");
        m.tick(0.4);
        assert!(!m.visible(), "fades within its life");
        m.hit(false);
        assert_eq!(m.stack, 1, "a new burst starts fresh");
        assert!(!m.headshot);
        m.confirm_kill(false);
        assert!(m.kill && m.life() == KILL_LIFE);
    }

    #[test]
    fn damage_numbers_merge_quick_hits() {
        let mut n = DamageNumbers::default();
        for _ in 0..10 {
            n.add(8, false);
        }
        assert_eq!(n.log.len(), 1);
        assert_eq!(n.log.iter().next().unwrap().0.amount, 80);
        n.log.tick(NUMBER_MERGE + 0.01);
        n.add(22, true);
        assert_eq!(n.log.len(), 2);
    }

    #[test]
    fn scoreboard_sorts_by_frags_then_deaths_and_splits_teams() {
        let players = vec![
            snap(1, "ann", 5, 3, Team::Red),
            snap(2, "bob", 9, 1, Team::Blue),
            snap(3, "cat", 5, 1, Team::Red),
            snap(4, "dan", -1, 4, Team::Blue),
            snap(5, "eve", 5, 1, Team::None),
        ];
        let order: Vec<u32> = ranked(&players).iter().map(|p| p.id).collect();
        // bob 9; then cat and eve (5 frags, 1 death, by name); ann (5, 3); dan.
        assert_eq!(order, [2, 3, 5, 1, 4]);

        let split = split_teams(&players);
        assert_eq!(split.red.iter().map(|p| p.id).collect::<Vec<_>>(), [3, 1]);
        assert_eq!(split.blue.iter().map(|p| p.id).collect::<Vec<_>>(), [2, 4]);
        assert_eq!(split.unassigned.len(), 1);
        assert_eq!((split.red_frags, split.blue_frags), (10, 8));

        assert_eq!(placement(&players, 2), Some((1, 5)));
        assert_eq!(placement(&players, 1), Some((4, 5)));
        assert_eq!(placement(&players, 99), None);
    }

    #[test]
    fn winner_comes_from_team_score_or_the_top_player() {
        let players = vec![snap(1, "ann", 5, 3, Team::None), snap(2, "bob", 9, 1, Team::None)];
        assert_eq!(winner(GameMode::Deathmatch, (0, 0), &players), Winner::Player("bob".into()));
        assert_eq!(winner(GameMode::TeamDeathmatch, (30, 12), &players), Winner::Team(Team::Red));
        assert_eq!(winner(GameMode::TeamDeathmatch, (3, 12), &players), Winner::Team(Team::Blue));
        assert_eq!(winner(GameMode::TeamDeathmatch, (7, 7), &players), Winner::Draw);
        let tied = vec![snap(1, "ann", 4, 2, Team::None), snap(2, "bob", 4, 2, Team::None)];
        assert_eq!(winner(GameMode::Deathmatch, (0, 0), &tied), Winner::Draw);
        assert_eq!(winner(GameMode::Deathmatch, (0, 0), &[]), Winner::Nobody);
    }

    #[test]
    fn clock_formats_as_minutes_and_seconds() {
        assert_eq!(format_clock(0.0), "00:00");
        assert_eq!(format_clock(0.2), "00:01", "rounds up while time remains");
        assert_eq!(format_clock(59.0), "00:59");
        assert_eq!(format_clock(60.0), "01:00");
        assert_eq!(format_clock(272.4), "04:33");
        assert_eq!(format_clock(-3.0), "00:00");
        assert_eq!(format_clock(f32::NAN), "00:00");
        assert_eq!(format_clock(6000.0), "100:00");
    }

    #[test]
    fn ordinals() {
        let got: Vec<String> = [1, 2, 3, 4, 11, 12, 13, 21, 22, 101, 111].iter().map(|&n| ordinal(n)).collect();
        assert_eq!(got, ["1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "101st", "111th"]);
    }

    #[test]
    fn crosshair_follows_the_real_cone() {
        // 60 degree vertical fov on 768 px: 384 / tan(30deg) = 665 px per radian.
        let ppr = pixels_per_radian(60.0, 768.0);
        assert!((ppr - 665.1).abs() < 0.5, "{ppr}");
        assert!(pixels_per_radian(90.0, 768.0) < ppr, "wider fov, tighter pixels");
        assert!((fire_kick(0.0) - 1.0).abs() < 1e-6);
        assert!(fire_kick(0.3) < 0.02);
        assert_eq!(fire_kick(f32::INFINITY), 0.0);
    }

    #[test]
    fn timed_log_caps_and_expires() {
        let mut log: TimedLog<u32> = TimedLog::new(3, 1.0);
        for i in 0..5 {
            log.push(i);
        }
        assert_eq!(log.iter().map(|(v, _)| *v).collect::<Vec<_>>(), [2, 3, 4]);
        log.tick(0.99);
        assert_eq!(log.len(), 3);
        log.tick(0.02);
        assert!(log.is_empty());
    }

    #[test]
    fn medals_show_one_at_a_time_in_order() {
        let mut q = MedalQueue::default();
        assert!(q.current().is_none());
        q.push(Medal::FirstBlood);
        q.push(Medal::Headshot);
        assert_eq!(q.current().map(|c| c.0), Some(Medal::FirstBlood), "the first shows at once");
        assert_eq!(q.waiting(), 1);
        q.tick(MEDAL_LIFE - 0.01);
        assert_eq!(q.current().map(|c| c.0), Some(Medal::FirstBlood));
        q.tick(0.02);
        assert_eq!(q.current(), Some((Medal::Headshot, 0.0)), "the next starts fresh");
        q.tick(MEDAL_LIFE);
        assert!(q.current().is_none());
    }

    #[test]
    fn a_medal_backlog_plays_faster_and_is_capped() {
        let mut q = MedalQueue::default();
        for _ in 0..4 {
            q.push(Medal::Headshot);
        }
        assert_eq!(q.speed(), 1.0, "three waiting is still normal speed");
        q.push(Medal::DoubleKill);
        assert_eq!(q.speed(), MEDAL_RUSH);
        q.tick(MEDAL_LIFE / MEDAL_RUSH + 0.01);
        assert_eq!(q.waiting(), 3, "rushed through one medal");
        assert_eq!(q.speed(), 1.0, "and back to normal once the backlog is small");
        for _ in 0..30 {
            q.push(Medal::Godlike);
        }
        assert_eq!(q.waiting(), MEDAL_QUEUE_MAX);
        q.clear();
        assert!(q.current().is_none() && q.waiting() == 0);
    }

    #[test]
    fn medal_pop_overshoots_then_holds_then_fades() {
        let (s0, a0) = medal_pop(0.0);
        assert!(s0 < 0.5 && a0 == 0.0);
        let peak = (0..=20).map(|i| medal_pop(MEDAL_POP * i as f32 / 20.0).0).fold(0.0, f32::max);
        assert!(peak > 1.02, "overshoots: {peak}");
        let (s, a) = medal_pop(1.0);
        assert!((s - 1.0).abs() < 1e-4 && a == 1.0);
        let (s_end, a_end) = medal_pop(MEDAL_LIFE);
        assert!(a_end == 0.0 && s_end < 1.0);
    }

    #[test]
    fn grander_medals_get_higher_tiers_and_the_tally_counts() {
        assert_eq!(medal_tier(Medal::Headshot), 0);
        assert_eq!(medal_tier(Medal::FirstBlood), 1);
        assert_eq!(medal_tier(Medal::KillingSpree), 2);
        assert_eq!(medal_tier(Medal::Godlike), 3);
        let mut t = MedalTally::default();
        for m in [Medal::Headshot, Medal::Godlike, Medal::Headshot, Medal::DoubleKill] {
            t.add(m);
        }
        let got: Vec<(Medal, u32)> = t.iter().collect();
        assert_eq!(got, [(Medal::Godlike, 1), (Medal::DoubleKill, 1), (Medal::Headshot, 2)]);
        assert_eq!(t.total(), 4);
    }

    #[test]
    fn match_summary_lists_only_weapons_used() {
        let mut t = Tally {
            kills: 9,
            deaths: 3,
            best_streak: 5,
            ..Default::default()
        };
        t.fired[Weapon::Smg.index() as usize] = 40;
        t.landed[Weapon::Smg.index() as usize] = 10;
        t.weapon_kills[Weapon::Rocket.index() as usize] = 2;
        let s = MatchSummary::from_tally(&t);
        let used: Vec<Weapon> = s.weapons.iter().map(|w| w.weapon).collect();
        assert_eq!(used, [Weapon::Smg, Weapon::Rocket]);
        assert!((s.weapons[0].accuracy() - 0.25).abs() < 1e-6);
        assert_eq!(s.weapons[1].accuracy(), 0.0, "kills without shots do not divide by zero");
        assert!((s.kd() - 3.0).abs() < 1e-6);
        assert!((s.accuracy() - 0.25).abs() < 1e-6);
        assert_eq!(MatchSummary::default().kd(), 0.0);
    }

    #[test]
    fn team_chat_prefix_is_recognised() {
        assert_eq!(team_chat("(team) push mid"), (true, "push mid"));
        assert_eq!(team_chat("push mid"), (false, "push mid"));
        assert_eq!(team_chat("(team)"), (false, "(team)"));
    }

    #[test]
    fn net_graph_bins_by_time_not_frames() {
        let mut g = NetGraph::default();
        // 120 fps for 1.05 s with a spike in the middle.
        for i in 0..=126 {
            let ping = if i == 60 { 180 } else { 30 };
            g.sample(i as f32 / 120.0, ping, false);
        }
        assert_eq!(g.bins().len(), 10);
        assert_eq!(g.peak(), 180, "a one-frame spike survives the binning");
        assert!(g.jitter() > 0.0);
        assert!((g.worst_frame_ms() - 1000.0 / 120.0).abs() < 0.1);
        assert_eq!(g.stale_for(), None);
        // Ten seconds later the window has rolled over.
        for i in 0..=1200 {
            g.sample(2.0 + i as f32 / 120.0, 40, i > 1080);
        }
        assert_eq!(g.bins().len(), NET_BINS);
        assert_eq!(g.peak(), 40);
        let stale = g.stale_for().unwrap();
        assert!((stale - 1.0).abs() < 0.02, "{stale}");
        assert!(g.bins().last().unwrap().stalled);
        // A clock that jumps back starts a fresh graph.
        g.sample(0.0, 20, false);
        assert_eq!(g.bins().len(), 0);
    }
    #[test]
    fn the_crosshair_fades_as_the_sights_come_up() {
        // Iron sights: all there at the hip, gone by CROSSHAIR_GONE, and
        // falling the whole way in between.
        assert_eq!(crosshair_alpha(false, 0.0), 1.0);
        assert_eq!(crosshair_alpha(false, CROSSHAIR_GONE), 0.0);
        assert_eq!(crosshair_alpha(false, 1.0), 0.0);
        let mut last = 1.0;
        for step in 1..=70 {
            let a = crosshair_alpha(false, step as f32 / 100.0);
            assert!(a <= last, "rises at {step}");
            last = a;
        }
        assert!((crosshair_alpha(false, 0.35) - 0.5).abs() < 0.01);
        // No scope, no overlay.
        for aim in [0.0, 0.5, 1.0] {
            assert_eq!(scope_alpha(false, aim), 0.0);
        }
    }

    #[test]
    fn a_scoped_gun_keeps_its_crosshair_until_the_scope_takes_over() {
        assert_eq!(crosshair_alpha(true, 0.7), 1.0);
        assert_eq!(scope_alpha(true, SCOPE_IN), 0.0);
        assert_eq!(scope_alpha(true, 1.0), 1.0);
        assert_eq!(crosshair_alpha(true, 1.0), 0.0);
        // A cross-fade: the two always add up to one.
        for step in 0..=20 {
            let aim = step as f32 / 20.0;
            assert!((crosshair_alpha(true, aim) + scope_alpha(true, aim) - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn the_crosshair_cone_tightens_to_the_aimed_spread() {
        let spec = Weapon::Shotgun.spec();
        assert_eq!(aimed_spread(Weapon::Shotgun, 0.0), spec.spread);
        assert!((aimed_spread(Weapon::Shotgun, 1.0) - spec.spread * spec.ads_spread).abs() < 1e-6);
        assert_eq!(aimed_spread(Weapon::Railgun, 1.0), 0.0);
    }
}
