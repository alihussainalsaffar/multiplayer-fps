//! One seat in the match, human or bot, and its loadout.

use std::net::SocketAddr;

use crate::bot::Bot;
use crate::game::weapons::ALL_WEAPONS;
use crate::game::{Team, Weapon, MAX_HEALTH};
use crate::protocol::{PlayerSnap, FLAG_ALIVE, FLAG_BOT, FLAG_PROTECTED, FLAG_RELOADING};

use super::FIRE_JITTER;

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

    pub fn is_protected(&self, now: f64) -> bool {
        self.alive && now < self.protected_until
    }

    pub fn is_reloading(&self) -> bool {
        self.reload_done.is_some()
    }

    /// Would a trigger pull right now be accepted (ammo aside)?
    pub fn ready_to_fire(&self, now: f64) -> bool {
        self.alive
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
