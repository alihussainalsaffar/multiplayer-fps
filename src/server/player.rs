//! One seat in the match, human or bot, and its loadout.

use std::net::SocketAddr;

use macroquad::math::{vec3, Vec3};

use crate::bot::Bot;
use crate::game::projectile::GRENADES_START;
use crate::game::trace::Target;
use crate::game::weapons::ALL_WEAPONS;
use crate::game::{Gait, Stance, Team, Weapon, MAX_HEALTH, SLIDE_SPEED, SLIDE_TIME, SPRINT_SPEED, WALK_SPEED};
use crate::protocol::{
    PlayerSnap, FLAG_AIMING, FLAG_ALIVE, FLAG_BOT, FLAG_PROTECTED, FLAG_RELOADING, FLAG_SLIDING,
    FLAG_SPRINTING, FLAG_WALKING,
};

use super::{FIRE_JITTER, STANCE_GRACE};

/// How much earlier than the server measures it a player may have started
/// aiming: the aim flag rides on the next position update, up to a frame
/// and an input interval late.
const AIM_LATENCY_ALLOWANCE: f64 = 0.06;
/// A slide reported a little past its length (the last position update of
/// it may arrive late) is still a slide.
const SLIDE_ALLOWANCE: f32 = 0.25;

/// What a player carries of one weapon.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WeaponSlot {
    pub owned: bool,
    pub mag: u32,
    pub reserve: u32,
}

impl WeaponSlot {
    /// Rounds left to shoot without a pickup, magazine included.
    pub fn has_ammo(&self, weapon: Weapon) -> bool {
        self.mag > 0 || self.reserve > 0 || weapon.spec().infinite_reserve
    }
}

pub(crate) struct Player {
    pub id: u32,
    pub name: String,
    pub skin: u8,
    pub team: Team,
    /// None for bots: no socket, never time out, never sent to.
    pub address: Option<SocketAddr>,
    pub bot: Option<Box<Bot>>,

    pub x: f32,
    pub y: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub alive: bool,
    /// As last reported: standing, crouched or prone, and feet off the floor.
    pub stance: Stance,
    pub lift: f32,
    /// The stance before the last change, and when it changed: for a moment
    /// after one the speed check allows the faster of the two.
    pub prev_stance: Stance,
    pub stance_changed: f64,
    /// Walking, running, sprinting or sliding, as last reported (and
    /// accepted: see `set_gait`), the one before it, and when each changed.
    pub gait: Gait,
    pub prev_gait: Gait,
    pub gait_changed: f64,
    /// When the current slide began.
    pub slide_started: f64,
    /// Braced on a wall edge (reported, and checked against the map), and
    /// when the next melee strike may go.
    pub mounted: bool,
    pub next_melee: f64,
    /// Holding aim-down-sights, as last reported, and since when.
    pub aiming: bool,
    pub aim_since: f64,
    pub grenades: u8,
    /// Earliest time of the next grenade throw.
    pub next_throw: f64,
    pub health: i32,
    pub armor: i32,
    pub frags: i32,
    pub deaths: u32,

    pub weapon: Weapon,
    pub slots: [WeaponSlot; 5],
    /// Some while reloading: when the magazine is refilled.
    pub reload_done: Option<f64>,
    /// After a switch the new weapon cannot fire before this.
    pub raised_at: f64,
    /// Earliest time of the next shot, on the weapon's own schedule.
    pub next_fire: f64,
    pub protected_until: f64,
    /// Some while dead and waiting; None while alive, or while dead in a Last
    /// Man Standing round (they come back with the next round).
    pub respawn_at: Option<f64>,
    /// Seconds of overheal drain carried between ticks.
    pub overheal_drain: f64,

    /// Newest accepted POS sequence number, to drop late datagrams.
    pub last_seq: Option<u32>,
    /// When the position last changed, for the plausible-speed check.
    pub moved_at: f64,
    pub last_seen: f64,
    pub last_chat: f64,
    pub ping: u32,
}

impl Player {
    pub fn new(
        id: u32,
        name: String,
        skin: u8,
        team: Team,
        address: Option<SocketAddr>,
        now: f64,
    ) -> Player {
        Player {
            id,
            name,
            skin,
            team,
            address,
            bot: None,
            x: 0.0,
            y: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            alive: false,
            stance: Stance::Stand,
            lift: 0.0,
            prev_stance: Stance::Stand,
            stance_changed: f64::NEG_INFINITY,
            gait: Gait::Run,
            mounted: false,
            next_melee: f64::NEG_INFINITY,
            prev_gait: Gait::Run,
            gait_changed: f64::NEG_INFINITY,
            slide_started: f64::NEG_INFINITY,
            aiming: false,
            aim_since: f64::NEG_INFINITY,
            grenades: GRENADES_START,
            next_throw: now,
            health: 0,
            armor: 0,
            frags: 0,
            deaths: 0,
            weapon: Weapon::Smg,
            slots: [WeaponSlot::default(); 5],
            reload_done: None,
            raised_at: now,
            next_fire: now,
            protected_until: now,
            respawn_at: None,
            overheal_drain: 0.0,
            last_seq: None,
            moved_at: now,
            last_seen: now,
            last_chat: f64::NEG_INFINITY,
            ping: 0,
        }
    }

    pub fn is_bot(&self) -> bool {
        self.bot.is_some()
    }

    pub fn slot(&self, weapon: Weapon) -> &WeaponSlot {
        &self.slots[weapon.index() as usize]
    }

    pub fn slot_mut(&mut self, weapon: Weapon) -> &mut WeaponSlot {
        &mut self.slots[weapon.index() as usize]
    }

    pub fn owns(&self, weapon: Weapon) -> bool {
        self.slot(weapon).owned
    }

    pub fn owned_mask(&self) -> u8 {
        ALL_WEAPONS
            .iter()
            .filter(|w| self.owns(**w))
            .fold(0, |mask, w| mask | w.bit())
    }

    /// Everyone starts equal: a bottomless pistol and an SMG in hand.
    pub fn give_spawn_loadout(&mut self) {
        self.slots = [WeaponSlot::default(); 5];
        for weapon in [Weapon::Pistol, Weapon::Smg] {
            let spec = weapon.spec();
            *self.slot_mut(weapon) = WeaponSlot {
                owned: true,
                mag: spec.magazine,
                reserve: if spec.infinite_reserve {
                    0
                } else {
                    spec.reserve_pickup
                },
            };
        }
        self.weapon = Weapon::Smg;
    }

    /// Height of the eye above the floor: the stance's, plus any jump.
    pub fn eye_height(&self) -> f32 {
        self.stance.eye_height() + self.lift
    }

    /// Where shots, rockets and grenades leave from.
    pub fn eye(&self) -> Vec3 {
        vec3(self.x, self.eye_height(), self.y)
    }

    /// The tracer's view of this player, in their current pose.
    pub fn target(&self) -> Target {
        Target {
            id: self.id,
            x: self.x,
            y: self.y,
            stance: self.stance,
            lift: self.lift,
            yaw: self.yaw,
        }
    }

    /// Adopt a new stance, remembering the old one for the speed check.
    pub fn set_stance(&mut self, stance: Stance, now: f64) {
        if stance != self.stance {
            self.prev_stance = self.stance;
            self.stance_changed = now;
            self.stance = stance;
        }
    }

    /// Adopt a reported gait, if it is one the player can be in: a sprint
    /// only on their feet, a slide only crouched, straight out of a sprint,
    /// and only for as long as a slide lasts. Anything else is a run.
    pub fn set_gait(&mut self, gait: Gait, now: f64) {
        let gait = match gait {
            Gait::Sprint if self.stance != Stance::Stand => Gait::Run,
            Gait::Slide => {
                let continuing = self.gait == Gait::Slide
                    && now - self.slide_started <= (SLIDE_TIME + SLIDE_ALLOWANCE) as f64;
                let starting = self.gait == Gait::Sprint
                    || (self.prev_gait == Gait::Sprint && now - self.gait_changed < STANCE_GRACE);
                if self.stance == Stance::Crouch && (continuing || starting) {
                    if !continuing {
                        self.slide_started = now;
                    }
                    Gait::Slide
                } else {
                    Gait::Run
                }
            }
            other => other,
        };
        if gait != self.gait {
            self.prev_gait = self.gait;
            self.gait_changed = now;
            self.gait = gait;
        }
    }

    /// The fastest the player may be moving now, as a share of MOVE_SPEED:
    /// their stance and gait, or the ones just before if they changed a
    /// moment ago (the step may have been walked partly in the old ones).
    pub fn speed_allowance(&self, now: f64) -> f32 {
        let of = |stance: Stance, gait: Gait| match gait {
            // A slide runs at sprint pace from a crouch.
            Gait::Slide => SLIDE_SPEED,
            Gait::Sprint => SPRINT_SPEED,
            // Walking is what keeps footsteps silent: it has to be slow too,
            // or reporting "walk" would buy silence at full speed.
            Gait::Walk => stance.speed() * WALK_SPEED,
            Gait::Run => stance.speed(),
        };
        let mut speed = of(self.stance, self.gait);
        if now - self.stance_changed < STANCE_GRACE {
            speed = speed.max(of(self.prev_stance, self.gait));
        }
        if now - self.gait_changed < STANCE_GRACE {
            speed = speed.max(of(self.stance, self.prev_gait)).max(of(self.prev_stance, self.prev_gait));
        }
        speed
    }

    /// Start or stop aiming down the sights.
    pub fn set_aim(&mut self, aim: bool, now: f64) {
        if aim && !self.aiming {
            self.aim_since = now;
        }
        self.aiming = aim;
    }

    /// Are the sights fully up, so a shot gets the aimed spread? The server
    /// times the aim-in itself, from when the player started aiming or the
    /// weapon came up, whichever is later, less a small allowance for the
    /// aim message arriving a little after the player pressed the button.
    pub fn aimed(&self, now: f64) -> bool {
        let from = self.aim_since.max(self.raised_at);
        self.aiming && !self.is_reloading() && now - from + AIM_LATENCY_ALLOWANCE >= self.weapon.spec().ads_time as f64
    }

    pub fn is_protected(&self, now: f64) -> bool {
        self.alive && now < self.protected_until
    }

    pub fn is_reloading(&self) -> bool {
        self.reload_done.is_some()
    }

    /// Would a trigger pull right now be accepted (ammo aside)? Not
    /// mid-sprint: the gun is carried low and has to come up first.
    pub fn ready_to_fire(&self, now: f64) -> bool {
        self.alive
            && self.gait != Gait::Sprint
            && !self.is_reloading()
            && now >= self.raised_at
            && now + FIRE_JITTER >= self.next_fire
    }

    pub fn snap(&self, now: f64) -> PlayerSnap {
        let mut flags = 0;
        if self.alive {
            flags |= FLAG_ALIVE;
        }
        if self.is_reloading() {
            flags |= FLAG_RELOADING;
        }
        if self.is_protected(now) {
            flags |= FLAG_PROTECTED;
        }
        if self.is_bot() {
            flags |= FLAG_BOT;
        }
        if self.aiming {
            flags |= FLAG_AIMING;
        }
        flags |= match self.gait {
            Gait::Walk => FLAG_WALKING,
            Gait::Run => 0,
            Gait::Sprint => FLAG_SPRINTING,
            Gait::Slide => FLAG_SLIDING,
        };
        let slot = self.slot(self.weapon);
        PlayerSnap {
            id: self.id,
            name: self.name.clone(),
            x: self.x,
            y: self.y,
            yaw: self.yaw,
            pitch: self.pitch,
            health: self.health.max(0),
            armor: self.armor,
            frags: self.frags,
            deaths: self.deaths,
            weapon: self.weapon,
            mag: slot.mag,
            reserve: slot.reserve,
            owned: self.owned_mask(),
            skin: self.skin,
            team: self.team,
            flags,
            ping: self.ping,
            stance: self.stance,
            lift: self.lift,
            grenades: self.grenades,
        }
    }

    /// Overheal from mega health bleeds back to normal, one point a second.
    pub fn drain_overheal(&mut self, dt: f64) {
        if self.health <= MAX_HEALTH {
            self.overheal_drain = 0.0;
            return;
        }
        self.overheal_drain += dt;
        while self.overheal_drain >= 1.0 && self.health > MAX_HEALTH {
            self.health -= 1;
            self.overheal_drain -= 1.0;
        }
    }
}
