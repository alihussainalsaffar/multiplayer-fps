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
}
