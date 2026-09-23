//! Aim assist for gamepads.
//!
//! A thumbstick cannot match a mouse for small, fast corrections, so shooters
//! give it two gentle helpers:
//!
//! * friction: the look slows down while the crosshair is on or near an
//!   enemy, so it does not sail past them;
//! * magnetism: while the player is actively aiming or moving, the view is
//!   nudged toward the enemy they are tracking.
//!
//! Aiming down the sights strengthens both a little, the way console
//! shooters do, and while the sights are coming up the view drifts onto a
//! target already near the crosshair: raising the gun at someone ends up on
//! them.
//!
//! Both only apply to enemies in clear line of sight within range, never to
//! teammates, never with a mouse, and the pull is capped far below the
//! stick's own turn speed, so it can always be overpowered: it helps, it
//! never locks on.

use macroquad::math::{vec2, Vec2};

use super::config::AimAssist;
use crate::client::state::ClientState;
use crate::game::trace::{clear_line, BODY_RADIUS};
use crate::game::{Stance, Team, EYE_HEIGHT};
use crate::protocol::PlayerSnap;

/// Tiles. Past this a target gets no help at all.
pub const ASSIST_RANGE: f32 = 20.0;
/// Where on the body the assist aims, as a share of the body's height: the
/// middle of the chest.
const CHEST_SHARE: f32 = 0.7;
/// The body is taller than it is wide: vertical misses count for less.
const VERTICAL_WEIGHT: f32 = 0.5;

/// The player's aim this frame and what their hands are doing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aim {
    pub yaw: f32,
    pub pitch: f32,
    /// The processed look stick, -1..1 each way (x right, y up).
    pub look: Vec2,
    /// 0..1: how far the move stick is pushed.
    pub moving: f32,
    /// False for mouse aim: then there is no assist whatsoever.
    pub gamepad: bool,
    pub dt: f32,
}

/// How to change this frame's look.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Assist {
    /// Multiplies the stick's own turn (friction): 1 is untouched.
    pub turn_scale: f32,
    /// Radians to add to the turn and to the look up this frame (magnetism).
    pub extra_turn: f32,
    pub extra_pitch: f32,
}

impl Assist {
    pub const NONE: Assist = Assist {
        turn_scale: 1.0,
        extra_turn: 0.0,
        extra_pitch: 0.0,
    };
}

struct Tuning {
    /// Most the turn is slowed, at the centre of a target.
    friction: f32,
    /// Most the view is pulled, radians per second.
    pull: f32,
}

fn tuning(strength: AimAssist) -> Option<Tuning> {
    match strength {
        AimAssist::Off => None,
        AimAssist::Low => Some(Tuning {
            friction: 0.35,
            pull: 0.45,
        }),
        AimAssist::High => Some(Tuning {
            friction: 0.55,
            pull: 0.9,
        }),
    }
}

/// The most the pull can ever turn the view, radians per second. Well under
/// the stick's own 3.4 rad/s, so a player can always turn away.
pub const MAX_PULL: f32 = 0.9;
/// The cap while aimed down the sights: stronger, still easily overpowered.
pub const MAX_ADS_PULL: f32 = 1.4;
/// Friction never slows the stick more than this, aimed or not.
const MAX_FRICTION: f32 = 0.8;

/// The chest of a player in their stance, mid-jump included: a crouching or
/// prone target is aimed at where their body really is.
fn chest_height(snap: &PlayerSnap) -> f32 {
    snap.stance.body_top() * CHEST_SHARE + snap.lift.max(0.0)
}

fn wrap_angle(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// 1 at the centre, easing to 0 at the edge of the zone.
fn falloff(x: f32) -> f32 {
    if x >= 1.0 {
        return 0.0;
    }
    let t = 1.0 - x.max(0.0);
    t * t * (3.0 - 2.0 * t)
}

/// The assist for this frame. Pure: reads the state, changes nothing.
pub fn aim_assist(state: &ClientState, aim: &Aim, strength: AimAssist) -> Assist {
    let Some(tune) = tuning(strength) else {
        return Assist::NONE;
    };
    if !aim.gamepad || !state.me.alive {
        return Assist::NONE;
    }
    let me = vec2(state.me.x, state.me.y);
    let my_team = state.my_snap.as_ref().map(|s| s.team).unwrap_or_default();
    let teams = state.mode.has_teams() && my_team != Team::None;
    let eye = state
        .my_snap
        .as_ref()
        .map_or(EYE_HEIGHT, |s| s.stance.eye_height() + s.lift.max(0.0));

    // (pull weight, friction weight, yaw offset, pitch offset) of the target
    // nearest the crosshair.
    let mut best: Option<(f32, f32, f32, f32)> = None;
    for remote in &state.remotes {
        let snap = &remote.snap;
        if !snap.alive() || snap.id == state.my_id || (teams && snap.team == my_team) {
            continue;
        }
        let at = vec2(remote.x, remote.y);
        let to = at - me;
        let distance = to.length();
        if !(0.05..=ASSIST_RANGE).contains(&distance) || !clear_line(&state.map.maze, me, at) {
            continue;
        }
        let d_yaw = wrap_angle(to.y.atan2(to.x) - aim.yaw);
        let d_pitch = (chest_height(snap) - eye).atan2(distance) - aim.pitch;
        // The body's angular half-width (a prone body is wider), floored so a
        // far target still gets a bubble a thumb can find.
        let radius = if snap.stance == Stance::Prone {
            BODY_RADIUS * 1.2
        } else {
            BODY_RADIUS
        };
        let half = (radius / distance).atan().max(0.012);
        let off = d_yaw.hypot(d_pitch * VERTICAL_WEIGHT);
        let friction = falloff(off / (half * 2.5));
        let pull = falloff(off / (half * 4.0 + 0.03));
        if pull > 0.0 && best.is_none_or(|b| pull > b.0) {
            best = Some((pull, friction, d_yaw, d_pitch));
        }
    }
    let Some((pull, friction, d_yaw, d_pitch)) = best else {
        return Assist::NONE;
    };

    // Sights up: a little more of each.
    let ads = state.me.aim.clamp(0.0, 1.0);
    let mut assist = Assist {
        turn_scale: 1.0 - (tune.friction * (1.0 + 0.4 * ads)).min(MAX_FRICTION) * friction,
        ..Assist::NONE
    };
    // Magnetism only follows the player's own effort: standing still with
    // hands off the pad, nothing moves the view. Bringing the sights up
    // counts as effort, so aiming at someone settles onto them.
    let raising = state.me.aiming && ads < 1.0;
    let effort = aim.look.length().max(aim.moving).max(if raising { 1.0 } else { 0.0 }).clamp(0.0, 1.0);
    if effort > 0.1 {
        let cap = MAX_PULL + (MAX_ADS_PULL - MAX_PULL) * ads;
        let step = (tune.pull * (1.0 + 0.6 * ads)).min(cap) * pull * effort * aim.dt;
        // Never fight a push away from the target.
        if aim.look.x * d_yaw >= 0.0 {
            assist.extra_turn = d_yaw.clamp(-step, step);
        }
        if aim.look.y * d_pitch >= 0.0 {
            assist.extra_pitch = d_pitch.clamp(-step * 0.5, step * 0.5);
        }
    }
    assist
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::state::RemotePlayer;
    use crate::game::{GameMode, Map, Theme, Weapon};
    use crate::maze::Maze;
    use crate::protocol::{PlayerSnap, FLAG_ALIVE};
    use crate::rig::AnimState;

    const DT: f32 = 1.0 / 60.0;

    fn snap(id: u32, team: Team) -> PlayerSnap {
        PlayerSnap {
            id,
            name: format!("p{id}"),
            x: 0.0,
            y: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            health: 100,
            armor: 0,
            frags: 0,
            deaths: 0,
            weapon: Weapon::Pistol,
            mag: 12,
            reserve: 0,
            owned: 1,
            skin: 1,
            team,
            flags: FLAG_ALIVE,
            ping: 0,
            stance: Stance::Stand,
            lift: 0.0,
            grenades: 0,
        }
    }

    /// A long open hall with one pillar at (10, 6). We stand at (2.5, 4.5)
    /// looking along +x.
    fn world(mode: GameMode, team: Team) -> ClientState {
        let mut maze = Maze::solid(40, 9);
        for y in 1..8 {
            for x in 1..39 {
                maze.set_wall(x, y, false);
            }
        }
        maze.set_wall(10, 6, true);
        let map = Map::from_maze("hall", maze, Theme::Classic);
        let mut state = ClientState::new(1, mode, map);
        state.me.x = 2.5;
        state.me.y = 4.5;
        state.me.alive = true;
        state.my_snap = Some(snap(1, team));
        state
    }

    fn enemy(state: &mut ClientState, id: u32, x: f32, y: f32, team: Team) {
        let mut s = snap(id, team);
        s.x = x;
        s.y = y;
        state.remotes.push(RemotePlayer {
            snap: s,
            x,
            y,
            yaw: 0.0,
            pitch: 0.0,
            anim: AnimState::default(),
        });
    }

    /// Aiming at yaw `yaw`, level with the target's chest, stick pushed right.
    fn aim(yaw: f32, pitch: f32) -> Aim {
        Aim {
            yaw,
            pitch,
            look: vec2(0.5, 0.0),
            moving: 0.0,
            gamepad: true,
            dt: DT,
        }
    }

    fn chest_pitch(distance: f32) -> f32 {
        (Stance::Stand.body_top() * CHEST_SHARE - EYE_HEIGHT).atan2(distance)
    }

    #[test]
    fn friction_only_near_a_target() {
        let mut state = world(GameMode::Deathmatch, Team::None);
        enemy(&mut state, 2, 8.5, 4.5, Team::None);
        let on = aim_assist(&state, &aim(0.0, chest_pitch(6.0)), AimAssist::High);
        assert!(on.turn_scale < 0.6, "slowed on target: {on:?}");
        assert!(on.turn_scale >= 1.0 - 0.55 - 1e-6, "never stops the stick");
        let near = aim_assist(&state, &aim(0.05, chest_pitch(6.0)), AimAssist::High);
        assert!(near.turn_scale > on.turn_scale && near.turn_scale < 1.0, "{near:?}");
        let away = aim_assist(&state, &aim(0.8, 0.0), AimAssist::High);
        assert_eq!(away, Assist::NONE);
        // Low is gentler than high.
        let low = aim_assist(&state, &aim(0.0, chest_pitch(6.0)), AimAssist::Low);
        assert!(low.turn_scale > on.turn_scale);
    }

    #[test]
    fn a_crouching_target_is_aimed_at_lower() {
        let mut state = world(GameMode::Deathmatch, Team::None);
        enemy(&mut state, 2, 8.5, 4.5, Team::None);
        state.remotes[0].snap.stance = Stance::Crouch;
        let crouched = (Stance::Crouch.body_top() * CHEST_SHARE - EYE_HEIGHT).atan2(6.0);
        let on = aim_assist(&state, &aim(0.0, crouched), AimAssist::High);
        let standing = aim_assist(&state, &aim(0.0, chest_pitch(6.0)), AimAssist::High);
        assert!(on.turn_scale < standing.turn_scale, "{on:?} vs {standing:?}");
    }

    #[test]
    fn nothing_through_a_wall_or_out_of_range() {
        let mut state = world(GameMode::Deathmatch, Team::None);
        // Behind the pillar at (10, 6): straight line from (2.5, 4.5) to (17.5, 7.5) crosses it.
        enemy(&mut state, 2, 17.5, 7.5, Team::None);
        let to = vec2(17.5 - 2.5, 7.5 - 4.5);
        assert!(!clear_line(&state.map.maze, vec2(2.5, 4.5), vec2(17.5, 7.5)));
        let yaw = to.y.atan2(to.x);
        assert_eq!(aim_assist(&state, &aim(yaw, chest_pitch(to.length())), AimAssist::High), Assist::NONE);

        let mut far = world(GameMode::Deathmatch, Team::None);
        enemy(&mut far, 2, 2.5 + ASSIST_RANGE + 2.0, 4.5, Team::None);
        assert_eq!(aim_assist(&far, &aim(0.0, 0.0), AimAssist::High), Assist::NONE);
    }

    #[test]
    fn nothing_on_teammates_but_enemies_in_team_modes_count() {
        let mut state = world(GameMode::TeamDeathmatch, Team::Red);
        enemy(&mut state, 2, 8.5, 4.5, Team::Red);
        assert_eq!(aim_assist(&state, &aim(0.0, chest_pitch(6.0)), AimAssist::High), Assist::NONE);
        state.remotes[0].snap.team = Team::Blue;
        assert!(aim_assist(&state, &aim(0.0, chest_pitch(6.0)), AimAssist::High).turn_scale < 1.0);
    }

    #[test]
    fn nothing_for_the_mouse_when_off_or_when_dead() {
        let mut state = world(GameMode::Deathmatch, Team::None);
        enemy(&mut state, 2, 8.5, 4.5, Team::None);
        let mut mouse = aim(0.0, chest_pitch(6.0));
        mouse.gamepad = false;
        assert_eq!(aim_assist(&state, &mouse, AimAssist::High), Assist::NONE);
        assert_eq!(aim_assist(&state, &aim(0.0, chest_pitch(6.0)), AimAssist::Off), Assist::NONE);
        state.remotes[0].snap.flags = 0;
        assert_eq!(aim_assist(&state, &aim(0.0, chest_pitch(6.0)), AimAssist::High), Assist::NONE);
    }

    #[test]
    fn the_pull_is_bounded_follows_effort_and_never_overshoots() {
        let mut state = world(GameMode::Deathmatch, Team::None);
        enemy(&mut state, 2, 8.5, 4.5, Team::None);
        let pitch = chest_pitch(6.0);
        // Slightly to the right of us means a positive yaw offset.
        let a = aim_assist(&state, &aim(-0.05, pitch), AimAssist::High);
        assert!(a.extra_turn > 0.0, "pulled toward the target: {a:?}");
        assert!(a.extra_turn <= MAX_PULL * DT + 1e-6, "bounded: {a:?}");
        assert!(a.extra_turn <= 0.05, "never past the target");

        // Hands off: no pull at all, however close.
        let mut idle = aim(-0.05, pitch);
        idle.look = Vec2::ZERO;
        assert_eq!(aim_assist(&state, &idle, AimAssist::High).extra_turn, 0.0);
        // Moving with the other stick counts as effort.
        idle.moving = 1.0;
        assert!(aim_assist(&state, &idle, AimAssist::High).extra_turn > 0.0);
        // Pushing away from the target is not fought.
        let mut away = aim(-0.05, pitch);
        away.look = vec2(-0.8, 0.0);
        assert_eq!(aim_assist(&state, &away, AimAssist::High).extra_turn, 0.0);

        // Over a long hold the pull alone can never turn faster than MAX_PULL.
        let mut yaw = -0.08;
        for _ in 0..600 {
            let step = aim_assist(&state, &aim(yaw, pitch), AimAssist::High);
            assert!(step.extra_turn.abs() <= MAX_PULL * DT + 1e-6);
            yaw += step.extra_turn;
        }
        assert!(yaw.abs() < 0.08, "it did converge a little");
    }

    #[test]
    fn aiming_down_sights_strengthens_the_assist_and_raising_the_sights_settles_on_a_target() {
        let mut state = world(GameMode::Deathmatch, Team::None);
        enemy(&mut state, 2, 8.5, 4.5, Team::None);
        let on = aim(0.0, chest_pitch(6.0));
        let hip = aim_assist(&state, &on, AimAssist::Low);
        state.me.aim = 1.0;
        let aimed = aim_assist(&state, &on, AimAssist::Low);
        assert!(aimed.turn_scale < hip.turn_scale, "more friction aimed: {aimed:?} vs {hip:?}");
        assert!(aimed.turn_scale >= 1.0 - MAX_FRICTION - 1e-6);

        // Hands off the stick while the sights come up: the view settles onto
        // a target just off the crosshair; at the hip nothing moves.
        let still = Aim {
            look: vec2(0.0, 0.0),
            ..aim(0.04, chest_pitch(6.0))
        };
        state.me.aim = 0.0;
        state.me.aiming = false;
        assert_eq!(aim_assist(&state, &still, AimAssist::High).extra_turn, 0.0);
        state.me.aim = 0.4;
        state.me.aiming = true;
        let raising = aim_assist(&state, &still, AimAssist::High);
        assert!(raising.extra_turn < 0.0, "pulled toward the target: {raising:?}");
        assert!(raising.extra_turn.abs() <= MAX_ADS_PULL * DT + 1e-6);
    }
}
