//! The rules of the game, shared by the server, the client and the bots.
//!
//! Nothing in here touches a socket, a window or a clock, so every rule can be
//! unit-tested and the server and client can never disagree about one: they
//! run the same function. The server's copy is the one that counts; the
//! client's copy is for prediction and effects.

pub mod arena;
pub mod map;
pub mod mount;
pub mod movement;
pub mod projectile;
pub mod rng;
pub mod trace;
pub mod weapons;

pub use map::{Map, PickupKind, PickupSpot, Prop, Theme};
pub use weapons::{Weapon, WeaponSpec};

/// Height of the camera, and of the ray a shot is traced along.
pub const EYE_HEIGHT: f32 = 0.64;
/// Walls are a little taller than a tile is wide, so a jumping player's head
/// clears the ceiling; the floor is y = 0.
pub const WALL_HEIGHT: f32 = 1.3;
/// How tall a standing player is. The body hitbox and the models use it.
pub const PLAYER_HEIGHT: f32 = 0.78;
/// Collision radius against walls.
pub const PLAYER_RADIUS: f32 = 0.22;
/// Tiles per second.
pub const MOVE_SPEED: f32 = 3.2;

pub const MAX_HEALTH: i32 = 100;
/// Mega health can push past MAX_HEALTH up to this, then it drains back.
pub const OVERHEAL_HEALTH: i32 = 150;
pub const MAX_ARMOR: i32 = 100;
/// The share of incoming damage that armour soaks up while it lasts.
pub const ARMOR_ABSORB: f32 = 0.66;

/// Upward speed at take-off, and the pull back down, in tiles and seconds.
/// Together they set the apex (v^2 / 2g, about 0.42 of a tile) and the time
/// in the air (about 0.54 s): high enough to hop a rocket's splash, low enough
/// that a jumping head never reaches the ceiling.
pub const JUMP_VELOCITY: f32 = 3.1;
pub const GRAVITY: f32 = 11.5;
/// The highest the feet can get off the floor, for validating positions.
pub const MAX_JUMP_HEIGHT: f32 = 0.42;

/// Seconds it takes to raise a freshly selected weapon before it can fire.
pub const SWITCH_TIME: f32 = 0.25;
/// How close a player's centre must come to a pickup to take it.
pub const PICKUP_RADIUS: f32 = 0.6;
pub const HEALTH_PICKUP: i32 = 25;
pub const MEGA_HEALTH_PICKUP: i32 = 50;
pub const ARMOR_PICKUP: i32 = 50;

/// Seconds a dead player waits before coming back.
pub const RESPAWN_DELAY: f32 = 2.5;
/// Seconds after spawning during which a player cannot be hurt. Ends early
/// the moment they fire, so it cannot be used to walk up and shoot someone.
pub const SPAWN_PROTECTION: f32 = 3.0;
/// Seconds to respawn during the warmup: it is practice, so straight back in.
pub const WARMUP_RESPAWN_DELAY: f32 = 1.0;
/// The warmup before a match, by default, and the range it may be set to.
pub const DEFAULT_WARMUP: f32 = 30.0;
pub const WARMUP_RANGE: (f32, f32) = (5.0, 120.0);

/// Game modes the server can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameMode {
    Deathmatch,
    TeamDeathmatch,
    /// Everyone has one life per round; the last one standing wins the round.
    LastManStanding,
}

impl GameMode {
    pub fn code(self) -> &'static str {
        match self {
            GameMode::Deathmatch => "dm",
            GameMode::TeamDeathmatch => "tdm",
            GameMode::LastManStanding => "lms",
        }
    }

    pub fn from_code(code: &str) -> Option<GameMode> {
        match code {
            "dm" => Some(GameMode::Deathmatch),
            "tdm" => Some(GameMode::TeamDeathmatch),
            "lms" => Some(GameMode::LastManStanding),
            _ => None,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            GameMode::Deathmatch => "Deathmatch",
            GameMode::TeamDeathmatch => "Team Deathmatch",
            GameMode::LastManStanding => "Last Man Standing",
        }
    }

    pub fn has_teams(self) -> bool {
        self == GameMode::TeamDeathmatch
    }
}

/// Where a match is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MatchPhase {
    /// Waiting for enough players; fights happen but do not score.
    Warmup,
    Live,
    /// The scoreboard is up; the next match starts when it runs out.
    Ended,
}

impl MatchPhase {
    pub fn code(self) -> &'static str {
        match self {
            MatchPhase::Warmup => "w",
            MatchPhase::Live => "l",
            MatchPhase::Ended => "e",
        }
    }

    pub fn from_code(code: &str) -> Option<MatchPhase> {
        match code {
            "w" => Some(MatchPhase::Warmup),
            "l" => Some(MatchPhase::Live),
            "e" => Some(MatchPhase::Ended),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Team {
    #[default]
    None,
    Red,
    Blue,
}

impl Team {
    pub fn code(self) -> u8 {
        match self {
            Team::None => 0,
            Team::Red => 1,
            Team::Blue => 2,
        }
    }

    pub fn from_code(code: u8) -> Option<Team> {
        match code {
            0 => Some(Team::None),
            1 => Some(Team::Red),
            2 => Some(Team::Blue),
            _ => None,
        }
    }
}

/// How a player holds themselves. Lower is slower but harder to hit: the
/// hitbox shrinks with the stance, and the server traces shots against it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Stance {
    #[default]
    Stand,
    Crouch,
    Prone,
}

impl Stance {
    pub fn code(self) -> u8 {
        match self {
            Stance::Stand => 0,
            Stance::Crouch => 1,
            Stance::Prone => 2,
        }
    }

    pub fn from_code(code: u8) -> Option<Stance> {
        match code {
            0 => Some(Stance::Stand),
            1 => Some(Stance::Crouch),
            2 => Some(Stance::Prone),
            _ => None,
        }
    }

    /// Camera height above the feet.
    pub fn eye_height(self) -> f32 {
        match self {
            Stance::Stand => EYE_HEIGHT,
            Stance::Crouch => 0.44,
            Stance::Prone => 0.20,
        }
    }

    /// Top of the body cylinder above the feet.
    pub fn body_top(self) -> f32 {
        match self {
            Stance::Stand => trace::BODY_TOP,
            Stance::Crouch => 0.40,
            Stance::Prone => 0.16,
        }
    }

    /// How far ahead of the player's (x, y), along their facing, the head
    /// is drawn: a crouch leans the back forward, and lying prone puts the
    /// head out in front of the spot the player stands on.
    pub fn head_forward(self) -> f32 {
        match self {
            Stance::Stand => 0.0,
            Stance::Crouch => 0.06,
            Stance::Prone => 0.22,
        }
    }

    /// Centre of the head sphere above the feet.
    pub fn head_center(self) -> f32 {
        match self {
            Stance::Stand => trace::HEAD_CENTER,
            Stance::Crouch => 0.49,
            Stance::Prone => 0.22,
        }
    }

    /// Share of full walking speed.
    pub fn speed(self) -> f32 {
        match self {
            Stance::Stand => 1.0,
            Stance::Crouch => 0.55,
            Stance::Prone => 0.28,
        }
    }

    /// Only from your feet: nobody jumps out of a prone crawl.
    pub fn can_jump(self) -> bool {
        self != Stance::Prone
    }
}

/// How fast a player is moving on their feet, on top of the stance: a
/// silent walk, the normal run, a sprint, or a slide (a burst of speed at
/// crouch height, started by crouching mid-sprint).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Gait {
    Walk,
    #[default]
    Run,
    Sprint,
    Slide,
}

/// Share of the normal speed while walking (quiet: no footsteps).
pub const WALK_SPEED: f32 = 0.5;
/// Share of the normal speed while sprinting (standing, moving forward).
pub const SPRINT_SPEED: f32 = 1.5;
/// Share of the normal speed a slide starts at; it slows to crouch speed.
pub const SLIDE_SPEED: f32 = 1.9;
/// How long a slide lasts, and the wait before the next one.
pub const SLIDE_TIME: f32 = 0.75;
pub const SLIDE_COOLDOWN: f32 = 0.9;
/// After a sprint the gun takes this long to come up before it can fire.
pub const SPRINT_TO_FIRE: f32 = 0.18;

impl Gait {
    pub fn code(self) -> u8 {
        match self {
            Gait::Walk => 0,
            Gait::Run => 1,
            Gait::Sprint => 2,
            Gait::Slide => 3,
        }
    }

    pub fn from_code(code: u8) -> Option<Gait> {
        match code {
            0 => Some(Gait::Walk),
            1 => Some(Gait::Run),
            2 => Some(Gait::Sprint),
            3 => Some(Gait::Slide),
            _ => None,
        }
    }

    /// The most this gait multiplies the stance's speed by (a slide at its
    /// start; the server's movement check allows up to this).
    pub fn top_speed(self) -> f32 {
        match self {
            Gait::Walk => WALK_SPEED,
            Gait::Run => 1.0,
            Gait::Sprint => SPRINT_SPEED,
            Gait::Slide => SLIDE_SPEED,
        }
    }
}

/// Apply `damage` to a player, armour first, and return what is left of both.
pub fn absorb(health: i32, armor: i32, damage: i32) -> (i32, i32) {
    if damage <= 0 {
        return (health, armor);
    }
    let soaked = ((damage as f32 * ARMOR_ABSORB).round() as i32).min(armor);
    (health - (damage - soaked), armor - soaked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn armour_soaks_two_thirds_until_it_runs_out() {
        // 30 damage into 100 armour: 20 soaked, 10 through.
        assert_eq!(absorb(100, 100, 30), (90, 80));
        // Only 5 armour left: it soaks 5, the rest lands.
        assert_eq!(absorb(100, 5, 30), (75, 0));
        // No armour at all.
        assert_eq!(absorb(100, 0, 30), (70, 0));
        // Zero and negative damage change nothing.
        assert_eq!(absorb(50, 20, 0), (50, 20));
        assert_eq!(absorb(50, 20, -5), (50, 20));
    }

    #[test]
    fn lower_stances_are_smaller_and_slower() {
        let stances = [Stance::Stand, Stance::Crouch, Stance::Prone];
        for pair in stances.windows(2) {
            let (high, low) = (pair[0], pair[1]);
            assert!(low.eye_height() < high.eye_height());
            assert!(low.body_top() < high.body_top());
            assert!(low.head_center() < high.head_center());
            assert!(low.speed() < high.speed());
        }
        for stance in stances {
            assert_eq!(Stance::from_code(stance.code()), Some(stance));
            // The head always sits above the body and the eye inside the head's reach.
            assert!(stance.head_center() > stance.body_top());
        }
        assert!(!Stance::Prone.can_jump() && Stance::Crouch.can_jump());
        // The lower the stance, the further the head is out in front.
        assert_eq!(Stance::Stand.head_forward(), 0.0);
        assert!(Stance::Crouch.head_forward() < Stance::Prone.head_forward());
    }

    #[test]
    fn a_jump_peaks_where_the_constant_says_and_stays_under_the_ceiling() {
        let apex = JUMP_VELOCITY * JUMP_VELOCITY / (2.0 * GRAVITY);
        assert!((apex - MAX_JUMP_HEIGHT).abs() < 0.01, "{apex}");
        let top_of_head = MAX_JUMP_HEIGHT + trace::HEAD_CENTER + trace::HEAD_RADIUS;
        assert!(
            top_of_head < WALL_HEIGHT,
            "a jumping head at {top_of_head} hits the ceiling"
        );
    }

    #[test]
    fn codes_round_trip() {
        for mode in [
            GameMode::Deathmatch,
            GameMode::TeamDeathmatch,
            GameMode::LastManStanding,
        ] {
            assert_eq!(GameMode::from_code(mode.code()), Some(mode));
        }
        for phase in [MatchPhase::Warmup, MatchPhase::Live, MatchPhase::Ended] {
            assert_eq!(MatchPhase::from_code(phase.code()), Some(phase));
        }
        for team in [Team::None, Team::Red, Team::Blue] {
            assert_eq!(Team::from_code(team.code()), Some(team));
        }
        assert_eq!(GameMode::from_code("ctf"), None);
    }
}
