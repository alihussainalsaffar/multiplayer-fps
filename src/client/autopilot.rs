//! Autoplay: the client plays itself.
//!
//! An attract mode for demos and footage, and the way the whole client is
//! tested end to end: it produces the same `Intent` a player's hands would,
//! so everything downstream of input - prediction, the network, the server,
//! effects, HUD, sound - runs exactly as in a real game.

use macroquad::math::vec2;

use super::input::Intent;
use super::state::ClientState;
use crate::game::rng::Rng;
use crate::game::trace::{clear_line, wall_distance};
use crate::game::weapons::aim_dir;
use crate::game::{Weapon, EYE_HEIGHT};

/// Fire when the aim is within this many radians of the target.
const AIM_TOLERANCE: f32 = 0.06;
/// How fast it swings its aim, radians per second: quick, but visibly a turn.
const TURN_RATE: f32 = 4.0;
/// Enemies further than this are ignored.
const SIGHT: f32 = 18.0;

pub struct Autopilot {
    rng: Rng,
    /// Wander heading and when to pick a new one.
    heading: f32,
    rethink_in: f32,
    /// Alternate trigger frames so semi-automatic weapons see a fresh press.
    trigger_up: bool,
    switch_in: f32,
    /// Countdowns to the next grenade and the next jump.
    grenade_in: f32,
    jump_in: f32,
}

impl Default for Autopilot {
    fn default() -> Self {
        Autopilot::new(0xA070_91A7)
    }
}

impl Autopilot {
    pub fn new(seed: u64) -> Autopilot {
        Autopilot {
            rng: Rng::new(seed),
            heading: 0.0,
            rethink_in: 0.0,
            trigger_up: false,
            switch_in: 6.0,
            grenade_in: 4.0,
            jump_in: 3.0,
        }
    }

    pub fn intent(&mut self, state: &ClientState, dt: f32) -> Intent {
        let mut intent = Intent::default();
        if !state.me.alive {
            return intent;
        }
        let me = vec2(state.me.x, state.me.y);
        self.grenade_in -= dt;
        self.jump_in -= dt;

        // The nearest living enemy we can actually see (never a teammate).
        let my_team = state.my_snap.as_ref().map(|m| m.team);
        let target = state
            .remotes
            .iter()
            .filter(|r| r.snap.alive())
            .filter(|r| !state.mode.has_teams() || Some(r.snap.team) != my_team)
            .map(|r| vec2(r.x, r.y))
            .filter(|at| at.distance(me) < SIGHT && clear_line(&state.map.maze, me, *at))
            .min_by(|a, b| a.distance(me).total_cmp(&b.distance(me)));

        if let Some(at) = target {
            let offset = at - me;
            let want_yaw = offset.y.atan2(offset.x);
            // Aim at the chest from eye height.
            let want_pitch = ((0.4 - EYE_HEIGHT) / offset.length().max(0.1)).atan();
            intent.turn = step_angle(state.me.yaw, want_yaw, TURN_RATE * dt);
            intent.look_up = (want_pitch - state.me.pitch).clamp(-TURN_RATE * dt, TURN_RATE * dt);

            let error = angle_between(state.me.yaw, want_yaw).abs() + (want_pitch - state.me.pitch).abs();
            if error < AIM_TOLERANCE {
                self.trigger_up = !self.trigger_up;
                intent.fire_held = true;
                intent.fire_pressed = self.trigger_up;
            }
            // Strafe while fighting so it is not a sitting duck, and pick the
            // weapon for the range the way a player would.
            intent.strafe = if (state.time * 0.8).sin() > 0.0 { 1.0 } else { -1.0 };
            let distance = offset.length();
            // Crouch to steady long shots now and then; lob a grenade at a
            // middle distance when one is ready.
            intent.crouch = distance > 7.0 && (state.time * 0.3).sin() > 0.3;
            // Sights up for anything but point blank, as a player would, and
            // a strike at arm's length.
            intent.aim = distance > 4.0 && state.me.weapon != Weapon::Rocket;
            intent.melee = distance < 1.1;
            if (5.0..9.0).contains(&distance) && self.grenade_in <= 0.0 && state.me.grenades > 0 {
                intent.throw_grenade = true;
                self.grenade_in = self.rng.range(8.0, 14.0);
            }
            intent.select = best_weapon(state, distance).filter(|w| *w != state.me.weapon);
        } else {
            // Wander: walk forward, turning away from walls and now and then
            // for no reason at all, so it explores the whole map.
            self.rethink_in -= dt;
            let ahead = wall_distance(
                &state.map.maze,
                state.me.eye(),
                aim_dir(state.me.yaw, 0.0),
                3.0,
            );
            if ahead < 1.2 || self.rethink_in <= 0.0 {
                self.heading = self.open_heading(state);
                self.rethink_in = self.rng.range(1.5, 4.0);
            }
            intent.turn = step_angle(state.me.yaw, self.heading, TURN_RATE * 0.6 * dt);
            intent.look_up = (-state.me.pitch).clamp(-dt, dt);
            intent.forward = if ahead < 0.5 { 0.0 } else { 1.0 };
            // Sprint down open corridors.
            intent.sprint = ahead > 3.0;
            // A hop now and then, like a bored player.
            if self.jump_in <= 0.0 {
                intent.jump = true;
                self.jump_in = self.rng.range(2.5, 6.0);
            }

            // Show off the arsenal between fights.
            self.switch_in -= dt;
            if self.switch_in <= 0.0 {
                self.switch_in = self.rng.range(5.0, 9.0);
                intent.cycle = 1;
            }
        }

        // Reload between fights rather than mid-fight when it can.
        if let Some(snap) = &state.my_snap {
            if target.is_none() && snap.mag < snap.weapon.spec().magazine / 2 {
                intent.reload = true;
            }
        }
        intent
    }
}

impl Autopilot {
    /// A heading with room to walk: the longest clear view of a few tried
    /// around the compass (a little randomness so it does not pace one
    /// corridor forever), never straight back the way it came when avoidable.
    fn open_heading(&mut self, state: &ClientState) -> f32 {
        let mut best = (f32::MIN, state.me.yaw);
        for k in 0..12 {
            let heading = state.me.yaw + k as f32 * std::f32::consts::TAU / 12.0;
            let room = wall_distance(&state.map.maze, state.me.eye(), aim_dir(heading, 0.0), 12.0);
            let behind = angle_between(state.me.yaw, heading).abs() > 2.6;
            let score = room * self.rng.range(0.6, 1.0) - if behind { 3.0 } else { 0.0 };
            if score > best.0 {
                best = (score, heading);
            }
        }
        best.1
    }
}

/// The owned weapon a player would reach for at this range.
fn best_weapon(state: &ClientState, distance: f32) -> Option<Weapon> {
    let snap = state.my_snap.as_ref()?;
    let order: &[Weapon] = if distance < 3.0 {
        &[Weapon::Shotgun, Weapon::Smg, Weapon::Rocket, Weapon::Pistol]
    } else if distance < 8.0 {
        &[Weapon::Rocket, Weapon::Smg, Weapon::Shotgun, Weapon::Railgun, Weapon::Pistol]
    } else {
        &[Weapon::Railgun, Weapon::Smg, Weapon::Pistol]
    };
    order.iter().copied().find(|w| snap.has(*w))
}

/// Signed shortest turn from `from` to `to`, radians.
fn angle_between(from: f32, to: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    let mut d = (to - from) % tau;
    if d > std::f32::consts::PI {
        d -= tau;
    } else if d < -std::f32::consts::PI {
        d += tau;
    }
    d
}

/// A turn toward `to`, no bigger than `max`.
fn step_angle(from: f32, to: f32, max: f32) -> f32 {
    angle_between(from, to).clamp(-max, max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{GameMode, Map, Team};
    use crate::protocol::{PlayerSnap, FLAG_ALIVE};
    use crate::rig::AnimState;

    fn snap(id: u32, x: f32, y: f32) -> PlayerSnap {
        PlayerSnap {
            id,
            name: format!("p{id}"),
            x,
            y,
            yaw: 0.0,
            pitch: 0.0,
            health: 100,
            armor: 0,
            frags: 0,
            deaths: 0,
            weapon: Weapon::Smg,
            mag: 30,
            reserve: 60,
            owned: Weapon::Pistol.bit() | Weapon::Smg.bit(),
            skin: 1,
            team: Team::None,
            flags: FLAG_ALIVE,
            ping: 0,
            stance: crate::game::Stance::Stand,
            lift: 0.0,
            grenades: 2,
        }
    }

    /// A long corridor: an enemy straight down it is in plain sight.
    fn corridor_state() -> ClientState {
        let mut maze = crate::maze::Maze::solid(14, 3);
        for x in 1..13 {
            maze.set_wall(x, 1, false);
        }
        let mut s = ClientState::new(1, GameMode::Deathmatch, Map::from_maze("t", maze, crate::game::Theme::Classic));
        s.me.x = 1.5;
        s.me.y = 1.5;
        s.me.alive = true;
        s.my_snap = Some(snap(1, 1.5, 1.5));
        s
    }

    #[test]
    fn it_turns_toward_a_visible_enemy_and_fires_once_on_target() {
        let mut s = corridor_state();
        s.me.yaw = 1.0; // looking at the wall
        s.remotes.push(crate::client::state::RemotePlayer {
            snap: snap(2, 8.5, 1.5),
            x: 8.5,
            y: 1.5,
            yaw: 0.0,
            pitch: 0.0,
            anim: AnimState::default(),
        });
        let mut pilot = Autopilot::default();
        let mut fired = false;
        for _ in 0..120 {
            let i = pilot.intent(&s, 1.0 / 60.0);
            s.me.yaw += i.turn;
            s.me.pitch += i.look_up;
            fired |= i.fire_held;
        }
        assert!(angle_between(s.me.yaw, 0.0).abs() < AIM_TOLERANCE, "yaw {}", s.me.yaw);
        assert!(fired);
    }

    #[test]
    fn it_does_not_shoot_at_nothing_and_walks_when_alone() {
        let s = corridor_state();
        let mut pilot = Autopilot::default();
        let i = pilot.intent(&s, 1.0 / 60.0);
        assert!(!i.fire_held);
        assert!(i.forward > 0.0);
    }

    #[test]
    fn a_dead_pilot_does_nothing() {
        let mut s = corridor_state();
        s.me.alive = false;
        let i = Autopilot::default().intent(&s, 0.1);
        assert_eq!((i.forward, i.turn, i.fire_held), (0.0, 0.0, false));
    }

    #[test]
    fn angles_wrap_the_short_way() {
        let tau = std::f32::consts::TAU;
        assert!((angle_between(0.1, tau - 0.1) + 0.2).abs() < 1e-5);
        assert!((step_angle(0.0, 3.0, 0.5) - 0.5).abs() < 1e-6);
    }
}
