//! Frag grenades: thrown on THROW, bounced around by the shared simulation in
//! `game::projectile`, and blown up by the server when the fuse runs out.

use crate::game::projectile::{
    blast_center, blocked, grenade_splash, Grenade, GRENADES_MAX, GRENADE_SELF_DAMAGE,
    THROW_INTERVAL,
};
use crate::game::{MatchPhase, Weapon};
use crate::protocol::{ProjectileKind, RocketSnap};

use super::combat::Cause;
use super::player::Player;
use super::world::World;
use super::{FIRE_JITTER, MAX_PITCH};

pub(crate) struct LiveGrenade {
    pub id: u32,
    pub owner: u32,
    /// What the thrower had in hand, in case they are gone by the bang.
    pub in_hand: Weapon,
    pub grenade: Grenade,
}

impl LiveGrenade {
    pub fn snap(&self) -> RocketSnap {
        RocketSnap {
            kind: ProjectileKind::Grenade,
            id: self.id,
            x: self.grenade.pos.x,
            y: self.grenade.pos.y,
            z: self.grenade.pos.z,
            yaw: 0.0,
            pitch: 0.0,
            owner: self.owner,
        }
    }
}

impl Player {
    /// Would a THROW right now be accepted?
    pub fn ready_to_throw(&self, now: f64) -> bool {
        self.alive && self.grenades > 0 && now + FIRE_JITTER >= self.next_throw
    }

    /// One more grenade, up to what a player can carry.
    pub fn add_grenade(&mut self) {
        self.grenades = (self.grenades + 1).min(GRENADES_MAX);
    }
}

impl World {
    /// A THROW: a live player with a grenade in stock, not too soon after
    /// the last one, lobs it from the eye along the aim. Returns whether a
    /// grenade left the hand.
    pub(super) fn throw(&mut self, id: u32, yaw: f32, pitch: f32, now: f64) -> bool {
        if self.phase == MatchPhase::Ended {
            return false;
        }
        let Some(player) = self.players.get_mut(&id) else {
            return false;
        };
        if !player.ready_to_throw(now) {
            return false;
        }
        player.grenades -= 1;
        player.next_throw = now + THROW_INTERVAL as f64;
        // Like firing, throwing gives up spawn protection.
        player.protected_until = player.protected_until.min(now);
        player.yaw = yaw;
        player.pitch = pitch.clamp(-MAX_PITCH, MAX_PITCH);
        let eye = player.eye();
        let in_hand = player.weapon;

        let mut grenade = Grenade::thrown(eye, player.yaw, player.pitch);
        // Thrown with the face against a wall, the hand would be inside it:
        // let go at the eye instead, which is always in the open.
        if blocked(&self.map.maze, grenade.pos) {
            grenade.pos = eye;
        }
        let live = LiveGrenade {
            id: self.next_projectile_id(),
            owner: id,
            in_hand,
            grenade,
        };
        self.grenades.push(live);
        true
    }

    /// Fly every grenade one tick and set off the ones whose fuse is out.
    pub(super) fn update_grenades(&mut self, now: f64, dt: f64) {
        if self.grenades.is_empty() {
            return;
        }
        let mut grenades = std::mem::take(&mut self.grenades);
        grenades.retain_mut(|live| {
            live.grenade.step(&self.map.maze, dt as f32);
            if live.grenade.exploded() {
                self.detonate(live, now);
                false
            } else {
                true
            }
        });
        grenades.append(&mut self.grenades);
        self.grenades = grenades;
    }

    /// The bang: splash with line of sight, like a rocket's, and the thrower
    /// takes their share. The kill feed names the weapon in their hand.
    fn detonate(&mut self, live: &LiveGrenade, now: f64) {
        let at = blast_center(&live.grenade);
        let in_hand = self
            .players
            .get(&live.owner)
            .map_or(live.in_hand, |p| p.weapon);
        self.push_explosion(at, now);
        self.splash(
            live.owner,
            at,
            None,
            Cause::grenade(in_hand),
            now,
            grenade_splash,
            GRENADE_SELF_DAMAGE,
        );
    }
}
