//! Pickups: walked over, taken if useful, back after their respawn time.

use crate::game::projectile::GRENADES_MAX;
use crate::game::weapons::ALL_WEAPONS;
use crate::game::{PickupKind, Weapon, MAX_ARMOR, MAX_HEALTH, OVERHEAL_HEALTH};
use crate::protocol::Event;

use super::player::{Player, WeaponSlot};
use super::world::World;
use super::PICKUP_RADIUS;

const HEALTH_AMOUNT: i32 = 25;
const MEGA_AMOUNT: i32 = 50;
const ARMOR_AMOUNT: i32 = 50;

impl World {
    pub(super) fn update_pickups(&mut self, now: f64) {
        for spot in 0..self.map.pickups.len() {
            if self.pickup_back[spot].is_some_and(|back| now >= back) {
                self.pickup_back[spot] = None;
            }
            if self.pickup_back[spot].is_some() {
                continue;
            }
            let pickup = self.map.pickups[spot];
            let (px, py) = pickup.position();
            // The nearest player who wants it gets it: a full-health player
            // standing on a health pack does not block a wounded one.
            let taker = self
                .players
                .values()
                .filter(|p| p.alive && p.wants(pickup.kind))
                .map(|p| (p.id, (p.x - px).hypot(p.y - py)))
                .filter(|&(_, d)| d <= PICKUP_RADIUS)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(id, _)| id);
            let Some(id) = taker else {
                continue;
            };
            if let Some(player) = self.players.get_mut(&id) {
                player.take(pickup.kind);
            }
            self.pickup_back[spot] = Some(now + pickup.kind.respawn_time() as f64);
            self.events.push(
                Event::Pickup {
                    player: id,
                    spot: spot as u16,
                },
                now,
            );
        }
    }

    /// A fresh match starts with everything on the map.
    pub(super) fn reset_pickups(&mut self) {
        self.pickup_back.iter_mut().for_each(|back| *back = None);
    }

    pub(super) fn pickups_available(&self) -> Vec<bool> {
        self.pickup_back.iter().map(Option::is_none).collect()
    }
}

impl Player {
    /// Would taking this change anything? Useless pickups stay on the floor
    /// for someone who needs them.
    pub fn wants(&self, kind: PickupKind) -> bool {
        match kind {
            PickupKind::Health => self.health < MAX_HEALTH,
            PickupKind::MegaHealth => self.health < OVERHEAL_HEALTH,
            PickupKind::Armor => self.armor < MAX_ARMOR,
            // Ammo boxes carry a grenade too.
            PickupKind::Ammo => {
                self.grenades < GRENADES_MAX
                    || ALL_WEAPONS
                        .iter()
                        .any(|&w| self.owns(w) && reserve_room(w, self.slot(w)) > 0)
            }
            PickupKind::Weapon(_) => true,
        }
    }

    pub fn take(&mut self, kind: PickupKind) {
        match kind {
            PickupKind::Health => self.health = (self.health + HEALTH_AMOUNT).min(MAX_HEALTH),
            PickupKind::MegaHealth => {
                self.health = (self.health + MEGA_AMOUNT).min(OVERHEAL_HEALTH)
            }
            PickupKind::Armor => self.armor = (self.armor + ARMOR_AMOUNT).min(MAX_ARMOR),
            PickupKind::Ammo => {
                for weapon in ALL_WEAPONS {
                    if self.owns(weapon) {
                        self.add_reserve(weapon, weapon.spec().reserve_pickup);
                    }
                }
                self.add_grenade();
            }
            PickupKind::Weapon(weapon) => {
                let spec = weapon.spec();
                if self.owns(weapon) {
                    self.add_reserve(weapon, spec.reserve_pickup);
                } else {
                    *self.slot_mut(weapon) = WeaponSlot {
                        owned: true,
                        mag: spec.magazine,
                        reserve: spec.reserve_pickup.min(spec.reserve_max),
                    };
                }
            }
        }
    }

    fn add_reserve(&mut self, weapon: Weapon, amount: u32) {
        let room = reserve_room(weapon, self.slot(weapon));
        self.slot_mut(weapon).reserve += amount.min(room);
    }
}

/// Spare rounds a weapon can still take; none for the bottomless pistol.
fn reserve_room(weapon: Weapon, slot: &WeaponSlot) -> u32 {
    let spec = weapon.spec();
    if spec.infinite_reserve {
        0
    } else {
        spec.reserve_max.saturating_sub(slot.reserve)
    }
}
