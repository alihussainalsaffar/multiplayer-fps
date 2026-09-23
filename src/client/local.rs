//! The player at this keyboard: moving, aiming and shooting.
//!
//! Movement and the feel of the weapon are predicted here, so nothing waits a
//! round trip: the gun kicks, flashes and sounds the instant the trigger is
//! pulled. The server stays in charge of what actually happened - whether the
//! shot was allowed, what it hit, how much ammo is left - and its snapshots
//! quietly correct the prediction.

use macroquad::math::vec3;

use super::input::{cycle_weapon, Intent};
use super::net::Net;
use super::state::{ClientState, FxEvent};
use crate::game::movement::walk;
use crate::game::projectile::THROW_INTERVAL;
use crate::game::rng::Rng;
use crate::game::{Stance, Weapon, GRAVITY, JUMP_VELOCITY, PLAYER_RADIUS, RESPAWN_DELAY};
use crate::protocol::{ClientMessage, Shot, FLAG_PROTECTED, FLAG_RELOADING};

/// Look limit up and down, radians. Matches what the server accepts.
pub const PITCH_LIMIT: f32 = 1.2;
/// Seconds to raise a newly selected weapon before it can fire.
pub const RAISE_TIME: f32 = 0.25;
/// Weapons faster than this fire for as long as the trigger is held.
const AUTOMATIC_BELOW: f32 = 0.15;
/// Metres walked per footstep.
const STRIDE: f32 = 0.62;
/// A switch the server has not confirmed by then was refused.
const SWITCH_TIMEOUT: f32 = 0.6;
/// How fast the eye glides to a new stance's height, per second.
const STANCE_EASE: f32 = 12.0;
/// A chat line starting with this goes to the team only.
pub const TEAM_CHAT_PREFIX: &str = "/t ";

pub struct LocalControl {
    /// Rounds we believe are in the magazine, counted down as we fire and
    /// re-read from the server whenever we are not mid-burst.
    predicted_mag: Option<u32>,
    pending_switch: Option<(Weapon, f32)>,
    previous_weapon: Weapon,
    reload_started: Option<f32>,
    raise_started: Option<f32>,
    step_distance: f32,
    rng: Rng,
    was_alive: bool,
    /// Our own count right after a throw, before the server has had time to
    /// agree; the lower of it and the server's is shown.
    predicted_grenades: Option<u8>,
    last_throw_at: f32,
}

impl Default for LocalControl {
    fn default() -> Self {
        LocalControl::new()
    }
}

impl LocalControl {
    pub fn new() -> LocalControl {
        LocalControl {
            predicted_mag: None,
            pending_switch: None,
            previous_weapon: Weapon::Pistol,
            reload_started: None,
            raise_started: None,
            step_distance: 0.0,
            // Seeds only this client's own tracer pattern; the server picks
            // the one that decides damage.
            rng: Rng::new(0x5EED_1234_ABCD),
            was_alive: false,
            predicted_grenades: None,
            last_throw_at: f32::NEG_INFINITY,
        }
    }

    /// We (re)spawned: forget everything about the previous life.
    pub fn respawned(&mut self, state: &mut ClientState, x: f32, y: f32) {
        state.me.x = x;
        state.me.y = y;
        state.me.pitch = 0.0;
        state.me.alive = true;
        state.me.recoil = 0.0;
        state.me.stance = Stance::Stand;
        state.me.eye_height = Stance::Stand.eye_height();
        state.me.lift = 0.0;
        state.me.vertical_speed = 0.0;
        self.predicted_grenades = None;
        self.predicted_mag = None;
        self.pending_switch = None;
        self.reload_started = None;
        self.raise_started = Some(state.time);
    }

    pub fn update(
        &mut self,
        state: &mut ClientState,
        intent: &Intent,
        dt: f32,
        net: &Net,
        fx: &mut Vec<FxEvent>,
    ) {
        let now = state.time;
        self.sync_from_server(state, now);

        // Looking around works dead or alive: it is how you watch your killer.
        state.me.yaw = (state.me.yaw + intent.turn).rem_euclid(std::f32::consts::TAU);
        state.me.pitch = (state.me.pitch + intent.look_up).clamp(-PITCH_LIMIT, PITCH_LIMIT);

        for text in intent.chat.iter().chain(intent.quick_chat.iter()) {
            net.send(&chat_message(text));
        }

        state.me.since_fire += dt;
        state.me.since_throw += dt;
        state.me.recoil = (state.me.recoil - dt * 6.0).max(0.0);

        if !state.me.alive {
            state.me.respawn_in = (state.me.respawn_in - dt).max(0.0);
            state.me.speed = 0.0;
            self.refresh_progress(state, now);
            return;
        }

        self.body(state, intent, dt, fx);
        self.walk(state, intent, dt, fx);
        self.throw(state, intent, net, now);
        self.weapon_actions(state, intent, net, fx, now);
        self.refresh_progress(state, now);
    }

    fn sync_from_server(&mut self, state: &mut ClientState, now: f32) {
        let Some(snap) = state.my_snap.clone() else {
            return;
        };

        let alive = snap.alive();
        if self.was_alive && !alive {
            state.me.respawn_in = RESPAWN_DELAY;
            self.reload_started = None;
        }
        self.was_alive = alive;
        if !alive {
            state.me.alive = false;
        }
        state.me.protected = snap.flags & FLAG_PROTECTED != 0;

        // Our throws show at once; the server's count catches up a round
        // trip later, or says a throw was refused.
        if now - self.last_throw_at > 0.6 {
            self.predicted_grenades = None;
        }
        state.me.grenades = self.predicted_grenades.map_or(snap.grenades, |p| p.min(snap.grenades));

        // A switch is shown the moment the key is pressed; the snapshot either
        // confirms it or, after a while, has plainly refused it.
        if let Some((weapon, at)) = self.pending_switch {
            if snap.weapon == weapon || now - at > SWITCH_TIMEOUT {
                self.pending_switch = None;
            }
        }
        state.me.weapon = self.pending_switch.map_or(snap.weapon, |(w, _)| w);

        let reloading = snap.flags & FLAG_RELOADING != 0;
        match (reloading, self.reload_started) {
            // The server started one we did not ask for (an automatic reload
            // on an empty magazine): show it from now.
            (true, None) => self.reload_started = Some(now),
            (false, Some(at)) if now - at > 0.2 => {
                self.reload_started = None;
                self.predicted_mag = Some(snap.mag);
            }
            _ => {}
        }

        // Between bursts the server's count is the truth. Mid-burst it lags by
        // a round trip, so our own count is fresher.
        if state.me.since_fire > 0.35 && self.pending_switch.is_none() && snap.weapon == state.me.weapon {
            self.predicted_mag = Some(snap.mag);
        }
    }

    /// Stance and jumping: the body under the camera.
    fn body(&mut self, state: &mut ClientState, intent: &Intent, dt: f32, fx: &mut Vec<FxEvent>) {
        let me = &mut state.me;
        // Mid-air there is no ducking to the floor; a crouch in the air is
        // fine (it tucks the legs), prone waits for the landing.
        let wanted = if intent.prone {
            Stance::Prone
        } else if intent.crouch {
            Stance::Crouch
        } else {
            Stance::Stand
        };
        if !(me.airborne() && wanted == Stance::Prone) {
            me.stance = wanted;
        }
        if intent.jump && !me.airborne() && me.stance.can_jump() {
            me.vertical_speed = JUMP_VELOCITY;
            me.lift = f32::EPSILON;
        }
        if me.airborne() {
            me.vertical_speed -= GRAVITY * dt;
            me.lift += me.vertical_speed * dt;
            if me.lift <= 0.0 {
                me.lift = 0.0;
                me.vertical_speed = 0.0;
                fx.push(FxEvent::Footstep {
                    pos: vec3(me.x, 0.0, me.y),
                    mine: true,
                });
            }
        }
        let target = me.stance.eye_height();
        me.eye_height += (target - me.eye_height) * (dt * STANCE_EASE).min(1.0);
    }

    fn throw(&mut self, state: &mut ClientState, intent: &Intent, net: &Net, now: f32) {
        if !intent.throw_grenade || state.me.grenades == 0 || now - self.last_throw_at < THROW_INTERVAL {
            return;
        }
        net.send(&ClientMessage::Throw {
            yaw: state.me.yaw,
            pitch: state.me.pitch,
        });
        self.last_throw_at = now;
        state.me.grenades -= 1;
        self.predicted_grenades = Some(state.me.grenades);
        state.me.since_throw = 0.0;
    }

    fn walk(&mut self, state: &mut ClientState, intent: &Intent, dt: f32, fx: &mut Vec<FxEvent>) {
        let before = (state.me.x, state.me.y);
        let pace = state.me.stance.speed();
        let (x, y) = walk(
            &state.map.maze,
            before,
            state.me.yaw,
            intent.forward * pace,
            intent.strafe * pace,
            dt,
        );
        // Other players are solid, as the server sees it: take as much of the
        // step as does not walk into someone (whole, then one axis at a time).
        let (x, y) = [(x, y), (x, before.1), (before.0, y), before]
            .into_iter()
            .find(|&at| !crowds(state, before, at))
            .unwrap_or(before);
        state.me.x = x;
        state.me.y = y;

        let travelled = (x - before.0).hypot(y - before.1);
        state.me.walk_phase += travelled * 7.0;
        let target = if dt > 0.0 {
            (travelled / dt / crate::game::MOVE_SPEED).clamp(0.0, 1.0)
        } else {
            0.0
        };
        state.me.speed += (target - state.me.speed) * (dt * 10.0).min(1.0);

        // Feet in the air make no sound.
        self.step_distance += if state.me.airborne() { 0.0 } else { travelled };
        if self.step_distance >= STRIDE {
            self.step_distance = 0.0;
            fx.push(FxEvent::Footstep {
                pos: vec3(x, 0.0, y),
                mine: true,
            });
        }
    }

    fn weapon_actions(
        &mut self,
        state: &mut ClientState,
        intent: &Intent,
        net: &Net,
        fx: &mut Vec<FxEvent>,
        now: f32,
    ) {
        let Some(snap) = state.my_snap.clone() else {
            return;
        };
        let current = state.me.weapon;

        let wanted = intent
            .select
            .or_else(|| (intent.cycle != 0).then(|| cycle_weapon(current, snap.owned, intent.cycle)).flatten())
            .or_else(|| intent.last_weapon.then_some(self.previous_weapon));
        if let Some(weapon) = wanted.filter(|w| *w != current && snap.has(*w)) {
            net.send(&ClientMessage::Switch { weapon });
            self.previous_weapon = current;
            self.pending_switch = Some((weapon, now));
            self.raise_started = Some(now);
            self.reload_started = None;
            self.predicted_mag = None;
            state.me.weapon = weapon;
            fx.push(FxEvent::Switch { weapon });
            return;
        }

        let spec = current.spec();
        let mag = self.predicted_mag.unwrap_or(snap.mag);
        let has_spare = spec.infinite_reserve || snap.reserve > 0;
        let reloading = self.reload_started.is_some();

        if intent.reload && !reloading && mag < spec.magazine && has_spare {
            self.start_reload(net, fx, now, current);
            return;
        }

        let trigger = if spec.interval < AUTOMATIC_BELOW {
            intent.fire_held
        } else {
            intent.fire_pressed
        };
        let raised = self.raise_started.is_none_or(|at| now - at >= RAISE_TIME);
        if !trigger || !raised || reloading || state.me.since_fire < spec.interval {
            return;
        }

        if mag == 0 {
            if intent.fire_pressed {
                fx.push(FxEvent::DryFire);
            }
            if has_spare {
                self.start_reload(net, fx, now, current);
            }
            return;
        }

        net.send(&ClientMessage::Fire {
            yaw: state.me.yaw,
            pitch: state.me.pitch,
            view_ms: state.view_ms,
        });
        self.predicted_mag = Some(mag - 1);
        state.me.since_fire = 0.0;
        state.me.recoil = 1.0;
        let eye = state.me.eye();
        fx.push(FxEvent::Shot {
            shot: Shot {
                shooter: state.my_id,
                weapon: current,
                seed: self.rng.next_u64(),
                origin: (eye.x, eye.y, eye.z),
                yaw: state.me.yaw,
                pitch: state.me.pitch,
            },
            mine: true,
        });
    }

    fn start_reload(&mut self, net: &Net, fx: &mut Vec<FxEvent>, now: f32, weapon: Weapon) {
        net.send(&ClientMessage::Reload);
        self.reload_started = Some(now);
        fx.push(FxEvent::Reload { weapon });
    }

    fn refresh_progress(&self, state: &mut ClientState, now: f32) {
        let spec = state.me.weapon.spec();
        state.me.reload = self
            .reload_started
            .map(|at| ((now - at) / spec.reload_time).clamp(0.0, 1.0));
        state.me.raise = self
            .raise_started
            .map(|at| (now - at) / RAISE_TIME)
            .filter(|&p| p < 1.0);
    }

    /// Rounds in the magazine as far as this client can tell right now.
    pub fn magazine(&self, state: &ClientState) -> Option<u32> {
        self.predicted_mag.or(state.my_snap.as_ref().map(|s| s.mag))
    }
}

/// Would standing at `to` put us inside another living player we were not
/// already overlapping at `from`? (Overlaps from a spawn or lag are allowed
/// to walk apart, never deeper in.)
fn crowds(state: &ClientState, from: (f32, f32), to: (f32, f32)) -> bool {
    let reach = 2.0 * PLAYER_RADIUS;
    state.remotes.iter().filter(|r| r.snap.alive()).any(|r| {
        let now = (to.0 - r.x).hypot(to.1 - r.y);
        let before = (from.0 - r.x).hypot(from.1 - r.y);
        now < reach && now < before
    })
}

/// A typed chat line as sent: "/t hello" goes to the team only.
fn chat_message(text: &str) -> ClientMessage {
    match text.strip_prefix(TEAM_CHAT_PREFIX) {
        Some(rest) => ClientMessage::Chat {
            team: true,
            text: rest.to_string(),
        },
        None => ClientMessage::Chat {
            team: false,
            text: text.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{GameMode, Map, Team};
    use crate::protocol::{PlayerSnap, FLAG_ALIVE};
    use std::net::UdpSocket;

    fn snap(weapon: Weapon, mag: u32, reserve: u32) -> PlayerSnap {
        PlayerSnap {
            id: 1,
            name: "me".into(),
            x: 1.5,
            y: 1.5,
            yaw: 0.0,
            pitch: 0.0,
            health: 100,
            armor: 0,
            frags: 0,
            deaths: 0,
            weapon,
            mag,
            reserve,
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

    fn setup(weapon: Weapon, mag: u32) -> (LocalControl, ClientState, Net) {
        let mut state = ClientState::new(1, GameMode::Deathmatch, Map::generated(1));
        state.my_snap = Some(snap(weapon, mag, 60));
        state.me.alive = true;
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.connect("127.0.0.1:9").unwrap();
        let mut local = LocalControl::new();
        local.was_alive = true;
        (local, state, Net::new(socket))
    }

    fn shots(fx: &[FxEvent]) -> usize {
        fx.iter().filter(|e| matches!(e, FxEvent::Shot { .. })).count()
    }

    #[test]
    fn a_semi_automatic_weapon_fires_once_per_press() {
        let (mut local, mut state, net) = setup(Weapon::Pistol, 12);
        let mut fx = Vec::new();
        let press = Intent {
            fire_pressed: true,
            fire_held: true,
            ..Default::default()
        };
        let hold = Intent {
            fire_held: true,
            ..Default::default()
        };
        local.update(&mut state, &press, 0.016, &net, &mut fx);
        for _ in 0..60 {
            state.time += 0.016;
            local.update(&mut state, &hold, 0.016, &net, &mut fx);
        }
        assert_eq!(shots(&fx), 1);
    }

    #[test]
    fn an_automatic_weapon_keeps_firing_at_its_rate_while_held() {
        let (mut local, mut state, net) = setup(Weapon::Smg, 30);
        let mut fx = Vec::new();
        let hold = Intent {
            fire_held: true,
            ..Default::default()
        };
        // One second of holding the trigger.
        for _ in 0..100 {
            state.time += 0.01;
            local.update(&mut state, &hold, 0.01, &net, &mut fx);
        }
        let expected = (1.0 / Weapon::Smg.spec().interval) as usize;
        let fired = shots(&fx);
        assert!(fired + 1 >= expected && fired <= expected + 1, "{fired} vs {expected}");
    }

    #[test]
    fn an_empty_magazine_clicks_and_reloads_instead_of_firing() {
        let (mut local, mut state, net) = setup(Weapon::Pistol, 0);
        let mut fx = Vec::new();
        let press = Intent {
            fire_pressed: true,
            ..Default::default()
        };
        local.update(&mut state, &press, 0.016, &net, &mut fx);
        assert_eq!(shots(&fx), 0);
        assert!(fx.contains(&FxEvent::DryFire));
        assert!(fx.iter().any(|e| matches!(e, FxEvent::Reload { .. })));
    }

    #[test]
    fn switching_shows_at_once_and_blocks_firing_while_the_weapon_comes_up() {
        let (mut local, mut state, net) = setup(Weapon::Pistol, 12);
        let mut fx = Vec::new();
        let switch = Intent {
            select: Some(Weapon::Smg),
            ..Default::default()
        };
        local.update(&mut state, &switch, 0.016, &net, &mut fx);
        assert_eq!(state.me.weapon, Weapon::Smg);
        assert!(fx.contains(&FxEvent::Switch { weapon: Weapon::Smg }));

        let fire = Intent {
            fire_held: true,
            fire_pressed: true,
            ..Default::default()
        };
        fx.clear();
        state.time += 0.05;
        local.update(&mut state, &fire, 0.05, &net, &mut fx);
        assert_eq!(shots(&fx), 0, "still raising");
        state.time += RAISE_TIME;
        local.update(&mut state, &fire, 0.05, &net, &mut fx);
        assert_eq!(shots(&fx), 1);
    }

    #[test]
    fn a_weapon_we_do_not_carry_cannot_be_selected() {
        let (mut local, mut state, net) = setup(Weapon::Pistol, 12);
        let mut fx = Vec::new();
        let rocket = Intent {
            select: Some(Weapon::Rocket),
            ..Default::default()
        };
        local.update(&mut state, &rocket, 0.016, &net, &mut fx);
        assert_eq!(state.me.weapon, Weapon::Pistol);
        assert!(fx.is_empty());
    }

    #[test]
    fn dying_starts_the_respawn_countdown_and_stops_movement() {
        let (mut local, mut state, net) = setup(Weapon::Pistol, 12);
        let mut dead = snap(Weapon::Pistol, 12, 0);
        dead.flags = 0;
        state.my_snap = Some(dead);
        let walk_on = Intent {
            forward: 1.0,
            ..Default::default()
        };
        let before = (state.me.x, state.me.y);
        local.update(&mut state, &walk_on, 0.1, &net, &mut Vec::new());
        assert!(!state.me.alive);
        assert!(state.me.respawn_in > RESPAWN_DELAY - 0.2);
        assert_eq!((state.me.x, state.me.y), before);
    }

    fn run(local: &mut LocalControl, state: &mut ClientState, net: &Net, intent: &Intent, frames: usize) {
        let mut fx = Vec::new();
        for _ in 0..frames {
            state.time += 0.016;
            local.update(state, intent, 0.016, net, &mut fx);
        }
    }

    #[test]
    fn a_jump_rises_to_the_jump_height_and_lands() {
        let (mut local, mut state, net) = setup(Weapon::Smg, 30);
        let jump = Intent {
            jump: true,
            ..Default::default()
        };
        run(&mut local, &mut state, &net, &jump, 1);
        let mut highest: f32 = 0.0;
        for _ in 0..90 {
            run(&mut local, &mut state, &net, &Intent::default(), 1);
            highest = highest.max(state.me.lift);
        }
        assert!((highest - crate::game::MAX_JUMP_HEIGHT).abs() < 0.05, "{highest}");
        assert_eq!(state.me.lift, 0.0, "never landed");
    }

    #[test]
    fn crouching_lowers_the_eye_and_slows_the_walk_and_prone_blocks_jumping() {
        let (mut local, mut state, net) = setup(Weapon::Smg, 30);
        let (x, y) = (state.me.x, state.me.y);
        let crouch = Intent {
            crouch: true,
            ..Default::default()
        };
        run(&mut local, &mut state, &net, &crouch, 60);
        assert_eq!(state.me.stance, Stance::Crouch);
        assert!((state.me.eye().y - Stance::Crouch.eye_height()).abs() < 0.01);
        let prone_jump = Intent {
            prone: true,
            jump: true,
            ..Default::default()
        };
        run(&mut local, &mut state, &net, &prone_jump, 30);
        assert_eq!(state.me.stance, Stance::Prone);
        assert_eq!(state.me.lift, 0.0, "jumped out of a prone crawl");

        // Same push, crouched vs standing: the crouched walk covers less ground.
        let walk = |local: &mut LocalControl, state: &mut ClientState, crouch: bool| {
            state.me.x = x;
            state.me.y = y;
            let before = (state.me.x, state.me.y);
            let intent = Intent {
                forward: 1.0,
                crouch,
                ..Default::default()
            };
            run(local, state, &net, &intent, 5);
            (state.me.x - before.0).hypot(state.me.y - before.1)
        };
        let crouched = walk(&mut local, &mut state, true);
        let standing = walk(&mut local, &mut state, false);
        assert!(crouched < standing * 0.7, "{crouched} vs {standing}");
    }

    #[test]
    fn grenades_are_counted_and_rate_limited() {
        let (mut local, mut state, net) = setup(Weapon::Smg, 30);
        state.my_snap.as_mut().unwrap().grenades = 2;
        let throw = Intent {
            throw_grenade: true,
            ..Default::default()
        };
        run(&mut local, &mut state, &net, &throw, 1);
        assert_eq!(state.me.grenades, 1, "shown at once");
        // Held down: no second throw until the interval has passed.
        run(&mut local, &mut state, &net, &throw, 10);
        assert_eq!(state.me.grenades, 1);
        // The server agrees a moment later; the count must not drop twice.
        state.my_snap.as_mut().unwrap().grenades = 1;
        run(&mut local, &mut state, &net, &Intent::default(), 1);
        assert_eq!(state.me.grenades, 1);
        run(&mut local, &mut state, &net, &throw, 60);
        assert_eq!(state.me.grenades, 0);
        // A throw the server never counted (refused) is given back.
        run(&mut local, &mut state, &net, &Intent::default(), 60);
        assert_eq!(state.me.grenades, 1);
        state.my_snap.as_mut().unwrap().grenades = 0;
        run(&mut local, &mut state, &net, &throw, 60);
        assert_eq!(state.me.grenades, 0, "threw with none left");
    }

    #[test]
    fn walking_into_another_player_stops_but_walking_away_does_not() {
        let (_, mut state, _) = setup(Weapon::Smg, 30);
        let mut other = snap(Weapon::Smg, 30, 60);
        other.id = 2;
        state.remotes.push(crate::client::state::RemotePlayer {
            snap: other,
            x: 5.0,
            y: 5.0,
            yaw: 0.0,
            pitch: 0.0,
            anim: Default::default(),
        });
        assert!(crowds(&state, (4.0, 5.0), (4.7, 5.0)));
        assert!(!crowds(&state, (3.0, 5.0), (4.0, 5.0)));
        // Already overlapping (a shared spawn): moving apart is fine.
        assert!(!crowds(&state, (4.8, 5.0), (4.7, 5.0)));
    }
}
