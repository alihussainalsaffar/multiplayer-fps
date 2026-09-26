//! The player at this keyboard: moving, aiming and shooting.
//!
//! Movement and the feel of the weapon are predicted here, so nothing waits a
//! round trip: the gun kicks, flashes and sounds the instant the trigger is
//! pulled. The server stays in charge of what actually happened - whether the
//! shot was allowed, what it hit, how much ammo is left - and its snapshots
//! quietly correct the prediction.

use macroquad::math::{vec2, vec3};

use super::input::{cycle_weapon, Intent};
use super::net::Net;
use super::state::{ClientState, FxEvent};
use crate::game::mount::{
    clamp_to_arc, lunge_to, melee_damage, mount_side, MELEE_COOLDOWN, MELEE_TIME, MOUNT_RECOIL, MOUNT_SWAY,
};
use crate::game::movement::{slide, walk};
use crate::game::trace::clear_line;
use crate::game::projectile::THROW_INTERVAL;
use crate::game::rng::Rng;
use crate::game::{
    Gait, MatchPhase, Stance, Weapon, GRAVITY, JUMP_VELOCITY, MOVE_SPEED, PLAYER_RADIUS, RESPAWN_DELAY,
    SLIDE_COOLDOWN, SLIDE_SPEED, SLIDE_TIME, SPRINT_SPEED, SPRINT_TO_FIRE, WALK_SPEED, WARMUP_RESPAWN_DELAY,
};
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
/// How far a scope sways at its worst, radians (at 3x zoom this is a few
/// body widths at range: enough to need steadying, not enough to frustrate).
const SCOPE_SWAY: f32 = 0.012;
/// Holding breath lasts this long from full, and refills in this long.
const BREATH_HOLD_SECONDS: f32 = 4.0;
const BREATH_RECOVER_SECONDS: f32 = 3.0;
/// Breath needed to start holding it again.
const BREATH_TO_START: f32 = 0.25;
/// Shaky this long after running out of breath.
const WINDED_SECONDS: f32 = 1.5;
/// Seconds after a throw before the sights can come up again.
const THROW_BUSY: f32 = 0.35;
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
    /// Scope sway: its own clock (slowed while holding breath) and the
    /// offset already applied to the aim, so each frame adds only the change.
    sway_clock: f32,
    sway_offset: (f32, f32),
    /// Sliding: seconds left, the direction (fixed when it starts), and the
    /// wait before the next one.
    slide_left: f32,
    slide_dir: (f32, f32),
    slide_cooldown: f32,
    /// Crouch last frame: a slide starts on the press, not the hold.
    was_crouching: bool,
    /// When the last sprint ended: the gun takes a moment to come up.
    sprint_ended: f32,
    /// Where the mount began (the aim may swing only so far from it).
    mount_yaw: f32,
    /// When the last melee strike went out.
    melee_at: f32,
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
            sway_clock: 0.0,
            sway_offset: (0.0, 0.0),
            slide_left: 0.0,
            slide_dir: (1.0, 0.0),
            slide_cooldown: 0.0,
            was_crouching: false,
            sprint_ended: f32::NEG_INFINITY,
            mount_yaw: 0.0,
            melee_at: f32::NEG_INFINITY,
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
        self.sway_offset = (0.0, 0.0);
        self.slide_left = 0.0;
        state.me.mounted = None;
        state.me.mount = 0.0;
        state.me.melee = 0.0;
        state.me.gait = Gait::Run;
        state.me.sprint = 0.0;
        state.me.slide = 0.0;
        state.me.aim = 0.0;
        state.me.sway = 0.0;
        state.me.breath = 1.0;
        state.me.winded = 0.0;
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
        self.gait(state, intent, dt, now);
        self.aim(state, intent, dt, now);
        self.sway(state, intent, dt);
        let mount_used_press = self.mount(state, intent, dt);
        self.walk(state, intent, dt, fx);
        self.melee(state, intent, net, fx, (dt, now), mount_used_press);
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
            // The warmup brings the dead straight back.
            state.me.respawn_in = if state.phase == MatchPhase::Warmup {
                WARMUP_RESPAWN_DELAY
            } else {
                RESPAWN_DELAY
            };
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

    /// Walk, run, sprint or slide. A sprint needs the player on their feet,
    /// moving forward, not aiming and not shooting; crouching during one
    /// starts a slide: a burst of speed in a fixed direction at crouch
    /// height that eases off over SLIDE_TIME. Walking is half speed and
    /// silent.
    fn gait(&mut self, state: &mut ClientState, intent: &Intent, dt: f32, now: f32) {
        let me = &mut state.me;
        let crouch_pressed = intent.crouch && !self.was_crouching;
        self.was_crouching = intent.crouch;
        self.slide_cooldown = (self.slide_cooldown - dt).max(0.0);
        let before = me.gait;

        if self.slide_left > 0.0 {
            self.slide_left -= dt;
            // A jump or the end of it: back on the feet the stance says.
            if self.slide_left <= 0.0 || intent.jump {
                self.slide_left = 0.0;
                self.slide_cooldown = SLIDE_COOLDOWN;
            }
        } else if crouch_pressed && me.gait == Gait::Sprint && self.slide_cooldown <= 0.0 && !me.airborne() {
            self.slide_left = SLIDE_TIME;
            // Along the way the sprint was going: forward, give or take strafe.
            let (sin, cos) = me.yaw.sin_cos();
            let (f, s) = (intent.forward.max(0.3), intent.strafe);
            let (dx, dy) = (cos * f - sin * s, sin * f + cos * s);
            let len = dx.hypot(dy).max(1e-3);
            self.slide_dir = (dx / len, dy / len);
        }

        me.gait = if self.slide_left > 0.0 {
            me.stance = Stance::Crouch;
            Gait::Slide
        } else if intent.sprint
            && intent.forward > 0.3
            && me.stance == Stance::Stand
            && !intent.aim
            && !intent.fire_held
            && me.alive
        {
            Gait::Sprint
        } else if intent.walk {
            Gait::Walk
        } else {
            Gait::Run
        };
        if before == Gait::Sprint && me.gait != Gait::Sprint {
            self.sprint_ended = now;
        }
        let sprinting = if me.gait == Gait::Sprint { 1.0 } else { 0.0 };
        me.sprint += (sprinting - me.sprint) * (dt * 8.0).min(1.0);
        me.slide = (self.slide_left / SLIDE_TIME).clamp(0.0, 1.0);
    }

    /// Aiming down the sights: held (or toggled) aim brings the sights up
    /// over the weapon's aim-in time; reloading, raising a weapon or
    /// throwing drops them.
    fn aim(&mut self, state: &mut ClientState, intent: &Intent, dt: f32, now: f32) {
        let raised = self.raise_started.is_none_or(|at| now - at >= RAISE_TIME);
        let busy = self.reload_started.is_some() || !raised || state.me.since_throw < THROW_BUSY;
        state.me.aiming = intent.aim && !busy;
        let step = dt / state.me.weapon.spec().ads_time.max(0.05);
        state.me.aim = if state.me.aiming {
            (state.me.aim + step).min(1.0)
        } else {
            // Dropping the sights is a little quicker than raising them.
            (state.me.aim - step * 1.5).max(0.0)
        };
    }

    /// A scope sways with the body: a slow figure-eight, calmer crouched and
    /// prone, worse on the move. Holding breath steadies it for a few
    /// seconds; running out leaves it shaky for a moment. The sway really
    /// moves the aim, so what the scope shows is where the shot goes.
    fn sway(&mut self, state: &mut ClientState, intent: &Intent, dt: f32) {
        let me = &mut state.me;
        let scoped = me.weapon.spec().scoped;
        let focus = if scoped { me.aim } else { 0.0 };

        // Breath: held only while scoped and aimed, and not while winded.
        me.winded = (me.winded - dt).max(0.0);
        let can_hold = focus > 0.9 && me.winded <= 0.0 && me.breath > 0.0;
        me.holding_breath = intent.hold_breath && can_hold && (me.holding_breath || me.breath > BREATH_TO_START);
        if me.holding_breath {
            me.breath -= dt / BREATH_HOLD_SECONDS;
            if me.breath <= 0.0 {
                me.breath = 0.0;
                me.holding_breath = false;
                me.winded = WINDED_SECONDS;
            }
        } else {
            me.breath = (me.breath + dt / BREATH_RECOVER_SECONDS).min(1.0);
        }

        // How hard it sways now.
        let posture = match me.stance {
            Stance::Stand => 1.0,
            Stance::Crouch => 0.6,
            Stance::Prone => 0.3,
        };
        let moving = 1.0 + me.speed * 1.2;
        let steadiness = if me.holding_breath {
            0.08
        } else if me.winded > 0.0 {
            2.2
        } else {
            1.0
        };
        // Braced on an edge, a scope barely moves.
        let braced = if me.mounted.is_some() { MOUNT_SWAY } else { 1.0 };
        let target = focus * posture * moving * steadiness * braced;
        me.sway += (target - me.sway) * (dt * 6.0).min(1.0);

        // A figure-eight, slower while holding breath.
        self.sway_clock += dt * if me.holding_breath { 0.35 } else { 1.0 };
        let t = self.sway_clock;
        let amplitude = SCOPE_SWAY * me.sway;
        let offset = (amplitude * (t * 1.1).sin(), amplitude * 0.55 * (t * 2.2 + 0.6).sin());
        me.yaw += offset.0 - self.sway_offset.0;
        me.pitch = (me.pitch + offset.1 - self.sway_offset.1).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        self.sway_offset = offset;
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

    /// Mounting on a wall edge, Call of Duty style: aimed, beside an edge
    /// with a view past it, the mount key braces the gun. Braced, the player
    /// stays put, the aim may swing only within an arc around where the
    /// mount began, a scope hardly sways and the gun hardly kicks; the
    /// server grants mounted shots a tighter spread after checking the edge
    /// itself. Moving, jumping, sprinting, going prone or letting the sights
    /// down unmounts; so does the key again. One button may be both mount and
    /// melee (R3 on a pad): aimed at a mountable edge it mounts, otherwise it
    /// strikes.
    /// Returns whether the mount key was used this frame (mounted or
    /// unmounted), so a shared melee button does not also strike.
    fn mount(&mut self, state: &mut ClientState, intent: &Intent, dt: f32) -> bool {
        let me = &mut state.me;
        let spot = mount_side(&state.map.maze, (me.x, me.y), me.yaw);
        let steady = me.aim > 0.5
            && me.alive
            && me.stance != Stance::Prone
            && matches!(me.gait, Gait::Run | Gait::Walk)
            && !me.airborne();
        me.can_mount = steady && spot.is_some() && me.mounted.is_none();

        let moving = intent.forward.abs() > 0.25 || intent.strafe.abs() > 0.25;
        let mut used = false;
        if me.mounted.is_some() && (!steady || moving || intent.jump || intent.sprint) {
            me.mounted = None;
        } else if intent.mount {
            if me.mounted.is_some() {
                me.mounted = None;
                used = true;
            } else if steady && spot.is_some() {
                me.mounted = spot;
                self.mount_yaw = me.yaw;
                used = true;
            }
        }
        if me.mounted.is_some() {
            (me.yaw, me.pitch) = clamp_to_arc(self.mount_yaw, me.yaw, me.pitch);
        }
        let target = if me.mounted.is_some() { 1.0 } else { 0.0 };
        me.mount += (target - me.mount) * (dt * 10.0).min(1.0);
        used
    }

    /// A melee strike: sent to the server (which decides the hit), shown at
    /// once, with a short lunge toward an enemy in reach so a strike that
    /// connects looks like it.
    fn melee(
        &mut self,
        state: &mut ClientState,
        intent: &Intent,
        net: &Net,
        fx: &mut Vec<FxEvent>,
        (dt, now): (f32, f32),
        mount_used_press: bool,
    ) {
        state.me.melee = (state.me.melee - dt / MELEE_TIME).max(0.0);
        // A shared button (R3) that just mounted or unmounted does not strike.
        let wants = intent.melee && !(intent.mount && mount_used_press);
        if !wants || !state.me.alive || now - self.melee_at < MELEE_COOLDOWN {
            return;
        }
        self.melee_at = now;
        state.me.mounted = None;
        state.me.melee = 1.0;
        net.send(&ClientMessage::Melee {
            yaw: state.me.yaw,
            pitch: state.me.pitch,
        });
        fx.push(FxEvent::Melee { player: state.my_id });

        let me = vec2(state.me.x, state.me.y);
        let my_team = state.my_snap.as_ref().map(|s| s.team);
        let teams = state.mode.has_teams();
        let target = state
            .remotes
            .iter()
            .filter(|r| r.snap.alive() && !(teams && Some(r.snap.team) == my_team))
            .map(|r| vec2(r.x, r.y))
            .filter(|at| {
                melee_damage(me, state.me.yaw, *at, 0.0).is_some() && clear_line(&state.map.maze, me, *at)
            })
            .min_by(|a, b| a.distance(me).total_cmp(&b.distance(me)));
        if let Some(at) = target {
            let to = lunge_to(me, at);
            let (x, y) = slide(&state.map.maze, me.x, me.y, to.x - me.x, to.y - me.y);
            (state.me.x, state.me.y) = (x, y);
        }
    }

    fn walk(&mut self, state: &mut ClientState, intent: &Intent, dt: f32, fx: &mut Vec<FxEvent>) {
        // Braced on a mount the feet stay put.
        if state.me.mounted.is_some() {
            state.me.speed += (0.0 - state.me.speed) * (dt * 10.0).min(1.0);
            return;
        }
        let before = (state.me.x, state.me.y);
        let (x, y) = if state.me.gait == Gait::Slide {
            // A slide goes where it started going, easing from SLIDE_SPEED
            // down to crouch pace; the stick no longer steers.
            let t = 1.0 - state.me.slide;
            let pace = SLIDE_SPEED + (Stance::Crouch.speed() - SLIDE_SPEED) * t;
            let step = MOVE_SPEED * pace * dt;
            slide(
                &state.map.maze,
                before.0,
                before.1,
                self.slide_dir.0 * step,
                self.slide_dir.1 * step,
            )
        } else {
            // Aiming slows the walk, by the weapon's own amount; the gait
            // walks, runs or sprints.
            let ads = 1.0 + (state.me.weapon.spec().ads_move - 1.0) * state.me.aim;
            let gait = match state.me.gait {
                Gait::Walk => WALK_SPEED,
                Gait::Sprint => SPRINT_SPEED,
                _ => 1.0,
            };
            let pace = state.me.stance.speed() * ads * gait;
            // The pace scales the time step, not the stick: `walk` caps the
            // stick at full so diagonals are no faster, which would also cap
            // a sprint.
            walk(
                &state.map.maze,
                before,
                state.me.yaw,
                intent.forward,
                intent.strafe,
                dt * pace,
            )
        };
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

        // Feet in the air make no sound, and neither does walking (that is
        // what it is for) or a slide.
        let silent = state.me.airborne() || matches!(state.me.gait, Gait::Walk | Gait::Slide);
        self.step_distance += if silent { 0.0 } else { travelled };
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
        // Out of a sprint the gun has to come up first.
        let ready = state.me.gait != Gait::Sprint
            && now - self.sprint_ended >= SPRINT_TO_FIRE
            && now - self.melee_at >= MELEE_TIME;
        if !trigger || !raised || !ready || reloading || state.me.since_fire < spec.interval {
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
        // A mounted gun kicks far less.
        state.me.recoil = if state.me.mounted.is_some() { MOUNT_RECOIL } else { 1.0 };
        let eye = state.me.eye();
        fx.push(FxEvent::Shot {
            shot: Shot {
                shooter: state.my_id,
                weapon: current,
                seed: self.rng.next_u64(),
                origin: (eye.x, eye.y, eye.z),
                aimed: state.me.aimed(),
                mounted: state.me.aimed() && state.me.mounted.is_some(),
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
        state.phase = MatchPhase::Live;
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

    #[test]
    fn the_sights_come_up_over_the_weapons_aim_in_time_and_drop_on_reload() {
        let (mut local, mut state, net) = setup(Weapon::Smg, 30);
        let aim = Intent {
            aim: true,
            ..Default::default()
        };
        let ads_time = Weapon::Smg.spec().ads_time;
        let frames = (ads_time / 0.016) as usize;
        run(&mut local, &mut state, &net, &aim, frames / 2);
        assert!(state.me.aiming);
        assert!(state.me.aim > 0.3 && state.me.aim < 0.8, "halfway: {}", state.me.aim);
        assert!(!state.me.aimed());
        run(&mut local, &mut state, &net, &aim, frames);
        assert!(state.me.aimed());
        assert!((state.me.zoom() - Weapon::Smg.spec().ads_zoom).abs() < 1e-4);

        // Reloading drops the sights.
        state.my_snap.as_mut().unwrap().mag = 5;
        let reload = Intent {
            aim: true,
            reload: true,
            ..Default::default()
        };
        run(&mut local, &mut state, &net, &reload, 1);
        // Checked while the reload runs (with no server to confirm it, the
        // client gives up on it after a moment and the sights may come back).
        run(&mut local, &mut state, &net, &aim, 8);
        assert!(!state.me.aiming);
        assert!(state.me.aim < 0.5, "sights still up: {}", state.me.aim);
    }

    #[test]
    fn aiming_slows_the_walk_by_the_weapons_amount() {
        let (mut local, mut state, net) = setup(Weapon::Railgun, 4);
        let (x, y) = (state.me.x, state.me.y);
        let walk = |local: &mut LocalControl, state: &mut ClientState, aim: bool| {
            // Settle the sights first, then measure a short walk.
            let settle = Intent { aim, ..Default::default() };
            run(local, state, &net, &settle, 40);
            state.me.x = x;
            state.me.y = y;
            let intent = Intent {
                forward: 1.0,
                aim,
                ..Default::default()
            };
            run(local, state, &net, &intent, 5);
            (state.me.x - x).hypot(state.me.y - y)
        };
        let aimed = walk(&mut local, &mut state, true);
        let hip = walk(&mut local, &mut state, false);
        let expected = Weapon::Railgun.spec().ads_move;
        assert!((aimed / hip - expected).abs() < 0.05, "{aimed} vs {hip}");
    }

    #[test]
    fn looking_while_aimed_is_matched_to_the_zoom() {
        let (_, mut state, _) = setup(Weapon::Railgun, 4);
        state.me.weapon = Weapon::Railgun;
        assert_eq!(state.me.look_scale(1.0), 1.0, "hip fire is untouched");
        state.me.aim = 1.0;
        let zoom = Weapon::Railgun.spec().ads_zoom;
        assert!((state.me.look_scale(1.0) - 1.0 / zoom).abs() < 1e-5);
        assert!((state.me.look_scale(0.5) - 0.5 / zoom).abs() < 1e-5);
        // The narrowed field of view magnifies by exactly the zoom.
        let hip = 1.0f32;
        let ratio = (hip * 0.5).tan() / (state.me.zoomed_fov(hip) * 0.5).tan();
        assert!((ratio - zoom).abs() < 1e-4);
    }

    /// Aim a scoped railgun and watch the view drift over `frames`.
    fn scope_drift(hold_breath: bool, stance: Stance, frames: usize) -> f32 {
        let (mut local, mut state, net) = setup(Weapon::Railgun, 4);
        state.me.weapon = Weapon::Railgun;
        let settle = Intent {
            aim: true,
            crouch: stance == Stance::Crouch,
            prone: stance == Stance::Prone,
            ..Default::default()
        };
        run(&mut local, &mut state, &net, &settle, 60);
        let hold = Intent {
            hold_breath,
            ..settle
        };
        // Let the scope settle into the new state, then measure relative to
        // where it was, the short way round (yaw wraps at 2 pi).
        run(&mut local, &mut state, &net, &hold, 30);
        let start = state.me.yaw;
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for _ in 0..frames {
            run(&mut local, &mut state, &net, &hold, 1);
            let pi = std::f32::consts::PI;
            let d = (state.me.yaw - start + pi).rem_euclid(2.0 * pi) - pi;
            low = low.min(d);
            high = high.max(d);
        }
        high - low
    }

    #[test]
    fn a_scope_sways_less_crouched_and_prone_and_almost_not_holding_breath() {
        let standing = scope_drift(false, Stance::Stand, 120);
        assert!(standing > 0.005, "a scope should drift: {standing}");
        assert!(scope_drift(false, Stance::Crouch, 120) < standing);
        assert!(scope_drift(false, Stance::Prone, 120) < scope_drift(false, Stance::Crouch, 120));
        assert!(scope_drift(true, Stance::Stand, 120) < standing * 0.3);
    }

    #[test]
    fn breath_runs_out_leaves_you_winded_and_comes_back() {
        let (mut local, mut state, net) = setup(Weapon::Railgun, 4);
        state.me.weapon = Weapon::Railgun;
        let aim = Intent { aim: true, ..Default::default() };
        run(&mut local, &mut state, &net, &aim, 60);
        let hold = Intent { hold_breath: true, ..aim.clone() };
        run(&mut local, &mut state, &net, &hold, 10);
        assert!(state.me.holding_breath);
        // Past the 4 s limit: out of breath, shaky, can't hold again at once.
        run(&mut local, &mut state, &net, &hold, 260);
        assert!(!state.me.holding_breath);
        assert!(state.me.winded > 0.0 || state.me.breath < 0.3);
        run(&mut local, &mut state, &net, &aim, 250);
        assert!(state.me.breath > 0.9, "breath back: {}", state.me.breath);
        // No scope, no breath holding.
        let (mut local, mut state, net) = setup(Weapon::Smg, 30);
        state.me.weapon = Weapon::Smg;
        run(&mut local, &mut state, &net, &Intent { aim: true, hold_breath: true, ..Default::default() }, 60);
        assert!(!state.me.holding_breath);
        assert_eq!(state.me.sway, 0.0);
    }

    /// Distance covered in `frames` of `intent` from a fixed spot in the
    /// long open hall of level 1's first corridor... or wherever the test map
    /// allows: measured straight, and put back afterwards.
    fn covered(local: &mut LocalControl, state: &mut ClientState, net: &Net, intent: &Intent, frames: usize) -> f32 {
        let start = (state.me.x, state.me.y);
        run(local, state, net, intent, frames);
        let d = (state.me.x - start.0).hypot(state.me.y - start.1);
        (state.me.x, state.me.y) = start;
        d
    }

    /// An empty 30x5 hall to run in, facing along it.
    fn hall() -> (LocalControl, ClientState, Net) {
        let (local, mut state, net) = setup(Weapon::Smg, 30);
        let mut maze = crate::maze::Maze::solid(30, 5);
        for y in 1..4 {
            for x in 1..29 {
                maze.set_wall(x, y, false);
            }
        }
        state.map = Map::from_maze("hall", maze, crate::game::Theme::Classic);
        (state.me.x, state.me.y, state.me.yaw) = (2.5, 2.5, 0.0);
        (local, state, net)
    }

    #[test]
    fn sprinting_is_faster_walking_slower_and_both_need_the_right_conditions() {
        let (mut local, mut state, net) = hall();
        let run_ = Intent { forward: 1.0, ..Default::default() };
        let sprint = Intent { sprint: true, ..run_.clone() };
        let walk = Intent { walk: true, ..run_.clone() };
        let running = covered(&mut local, &mut state, &net, &run_, 30);
        let sprinting = covered(&mut local, &mut state, &net, &sprint, 30);
        assert_eq!(state.me.gait, Gait::Sprint);
        let walking = covered(&mut local, &mut state, &net, &walk, 30);
        assert_eq!(state.me.gait, Gait::Walk);
        assert!((sprinting / running - SPRINT_SPEED).abs() < 0.1, "{sprinting} vs {running}");
        assert!((walking / running - WALK_SPEED).abs() < 0.1, "{walking} vs {running}");
        // No sprinting backwards, aimed, or crouched.
        for bad in [
            Intent { forward: -1.0, sprint: true, ..Default::default() },
            Intent { sprint: true, aim: true, ..run_.clone() },
        ] {
            run(&mut local, &mut state, &net, &bad, 2);
            assert_ne!(state.me.gait, Gait::Sprint, "{bad:?}");
        }
    }

    #[test]
    fn crouching_mid_sprint_slides_fast_then_slows_and_has_a_cooldown() {
        let (mut local, mut state, net) = hall();
        let sprint = Intent { forward: 1.0, sprint: true, ..Default::default() };
        run(&mut local, &mut state, &net, &sprint, 20);
        let start = state.me.x;
        let slide = Intent { crouch: true, ..sprint.clone() };
        run(&mut local, &mut state, &net, &slide, 1);
        assert_eq!(state.me.gait, Gait::Slide);
        assert_eq!(state.me.stance, Stance::Crouch);
        // The first stretch is faster than a sprint...
        run(&mut local, &mut state, &net, &slide, 9);
        let early = (state.me.x - start) / (10.0 * 0.016);
        assert!(early > MOVE_SPEED * SPRINT_SPEED, "slide start {early}");
        // ...and it ends by itself.
        run(&mut local, &mut state, &net, &slide, 60);
        assert_ne!(state.me.gait, Gait::Slide);
        // Straight into another is not allowed: stand, sprint, crouch again.
        run(&mut local, &mut state, &net, &sprint, 3);
        run(&mut local, &mut state, &net, &slide, 1);
        assert_ne!(state.me.gait, Gait::Slide, "no slide during the cooldown");
    }

    #[test]
    fn no_shot_leaves_a_sprint_and_walking_is_silent() {
        let (mut local, mut state, net) = hall();
        let sprint = Intent { forward: 1.0, sprint: true, ..Default::default() };
        run(&mut local, &mut state, &net, &sprint, 10);
        let mut fx = Vec::new();
        let fire = Intent { fire_pressed: true, fire_held: true, ..sprint.clone() };
        local.update(&mut state, &fire, 0.016, &net, &mut fx);
        assert_eq!(shots(&fx), 0, "fired straight out of a sprint");
        // Held a moment longer, the gun is up and fires.
        for _ in 0..20 {
            state.time += 0.016;
            local.update(&mut state, &fire, 0.016, &net, &mut fx);
        }
        assert!(shots(&fx) > 0);

        let walk = Intent { forward: 1.0, walk: true, ..Default::default() };
        let mut fx = Vec::new();
        for _ in 0..120 {
            state.time += 0.016;
            local.update(&mut state, &walk, 0.016, &net, &mut fx);
        }
        assert!(!fx.iter().any(|e| matches!(e, FxEvent::Footstep { .. })), "walking made a sound");
    }

    /// Aimed in a doorway, against the edge of the wall column, looking down
    /// the corridor: a place a mount is possible.
    fn doorway() -> (LocalControl, ClientState, Net) {
        let (mut local, mut state, net) = setup(Weapon::Smg, 30);
        let maze = crate::maze::Maze::decode("##########|#....#...#|#........#|#....#...#|##########").unwrap();
        state.map = Map::from_maze("doorway", maze, crate::game::Theme::Classic);
        (state.me.x, state.me.y, state.me.yaw) = (5.5, 2.4, 0.0);
        state.me.weapon = Weapon::Smg;
        run(&mut local, &mut state, &net, &Intent { aim: true, ..Default::default() }, 30);
        (local, state, net)
    }

    #[test]
    fn mounting_braces_the_aim_holds_the_feet_and_moving_unmounts() {
        let (mut local, mut state, net) = doorway();
        assert!(state.me.can_mount);
        let mount = Intent { aim: true, mount: true, ..Default::default() };
        run(&mut local, &mut state, &net, &mount, 1);
        assert!(state.me.mounted.is_some());
        // The feet stay put and the aim stays inside the arc.
        let (x, y) = (state.me.x, state.me.y);
        let turn = Intent { aim: true, turn: 0.5, ..Default::default() };
        run(&mut local, &mut state, &net, &turn, 20);
        assert_eq!((state.me.x, state.me.y), (x, y));
        let off = (state.me.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        assert!(off <= crate::game::mount::MOUNT_YAW_ARC + 1e-4, "{off}");
        // Moving off it unmounts, and so does lowering the sights.
        run(&mut local, &mut state, &net, &Intent { aim: true, forward: 1.0, ..Default::default() }, 1);
        assert!(state.me.mounted.is_none());
        // Back in the doorway, looking down the corridor again.
        (state.me.x, state.me.y, state.me.yaw) = (5.5, 2.4, 0.0);
        run(&mut local, &mut state, &net, &mount, 1);
        assert!(state.me.mounted.is_some());
        run(&mut local, &mut state, &net, &Intent::default(), 30);
        assert!(state.me.mounted.is_none());
        // Nothing to brace on in the open.
        (state.me.x, state.me.y) = (2.5, 2.0);
        run(&mut local, &mut state, &net, &Intent { aim: true, ..Default::default() }, 30);
        run(&mut local, &mut state, &net, &mount, 1);
        assert!(state.me.mounted.is_none());
    }

    #[test]
    fn one_button_for_both_mounts_where_it_can_and_strikes_elsewhere() {
        // R3 on a pad is mount and melee at once.
        let (mut local, mut state, net) = doorway();
        let r3 = Intent { aim: true, mount: true, melee: true, ..Default::default() };
        let mut fx = Vec::new();
        local.update(&mut state, &r3, 0.016, &net, &mut fx);
        assert!(state.me.mounted.is_some());
        assert!(!fx.iter().any(|e| matches!(e, FxEvent::Melee { .. })), "struck as well as mounted");

        // At the hip there is no mount to make: it strikes.
        let (mut local, mut state, net) = setup(Weapon::Smg, 30);
        let r3 = Intent { mount: true, melee: true, ..Default::default() };
        let mut fx = Vec::new();
        local.update(&mut state, &r3, 0.016, &net, &mut fx);
        assert!(fx.iter().any(|e| matches!(e, FxEvent::Melee { .. })));
        assert!(state.me.melee > 0.9);
    }

    #[test]
    fn a_strike_has_a_cooldown_and_lunges_at_someone_in_reach() {
        let (mut local, mut state, net) = hall();
        let mut enemy = snap(Weapon::Smg, 30, 60);
        enemy.id = 2;
        state.remotes.push(crate::client::state::RemotePlayer {
            snap: enemy,
            x: 3.7,
            y: 2.5,
            yaw: 0.0,
            pitch: 0.0,
            anim: Default::default(),
        });
        let melee = Intent { melee: true, ..Default::default() };
        let mut fx = Vec::new();
        state.time += 1.0;
        local.update(&mut state, &melee, 0.016, &net, &mut fx);
        assert!(state.me.x > 2.5 + 0.2, "no lunge: {}", state.me.x);
        assert!(state.me.x < 3.7 - 0.44, "lunged into the target");
        // Again at once: nothing.
        local.update(&mut state, &melee, 0.016, &net, &mut fx);
        assert_eq!(fx.iter().filter(|e| matches!(e, FxEvent::Melee { .. })).count(), 1);
    }
}
