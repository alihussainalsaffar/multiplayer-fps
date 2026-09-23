//! Shooting, damage and death, plus the weapon handling around them.
//!
//! Every hit is decided here from the shooter's eye along the aim the client
//! sent; a client never names a victim. Bots come through the same `fire`.

use macroquad::math::vec3;

use crate::game::trace::{self, Target, Zone};
use crate::game::weapons::pellet_directions;
use crate::game::{absorb, GameMode, MatchPhase, Weapon, EYE_HEIGHT, RESPAWN_DELAY};
use crate::protocol::{Event, ServerMessage, Shot};

use super::world::World;
use super::{Outgoing, MAX_PITCH, SWITCH_TIME};

impl World {
    /// A trigger pull. Returns whether a shot actually went off.
    pub(super) fn fire(&mut self, id: u32, yaw: f32, pitch: f32, now: f64) -> bool {
        if self.phase == MatchPhase::Ended {
            return false;
        }
        let Some(player) = self.players.get_mut(&id) else {
            return false;
        };
        if !player.ready_to_fire(now) {
            return false;
        }
        let weapon = player.weapon;
        let spec = weapon.spec();
        if player.slot(weapon).mag == 0 {
            self.start_reload(id, now);
            return false;
        }

        player.slot_mut(weapon).mag -= 1;
        // On the weapon's schedule rather than from `now`, so the jitter
        // allowance never adds up to a faster rate of fire.
        player.next_fire = player.next_fire.max(now) + spec.interval as f64;
        // Firing gives up spawn protection: it is for getting your bearings,
        // not for walking up to someone and shooting them unharmed.
        player.protected_until = player.protected_until.min(now);
        player.yaw = yaw;
        player.pitch = pitch.clamp(-MAX_PITCH, MAX_PITCH);
        let pitch = player.pitch;
        let eye = vec3(player.x, EYE_HEIGHT, player.y);

        let seed = self.rng.next_u64();
        self.outbox
            .push(Outgoing::Broadcast(ServerMessage::Shot(Shot {
                shooter: id,
                weapon,
                seed,
                origin: (eye.x, eye.y, eye.z),
                yaw,
                pitch,
            })));

        if weapon.is_projectile() {
            self.launch_rocket(id, eye, yaw, pitch, now);
        } else {
            self.hitscan(id, weapon, eye, (yaw, pitch), seed, now);
        }
        true
    }

    /// Everyone a shot can hit: the living. Teammates and protected players
    /// are in the list too - they stop bullets, they just take no damage.
    pub(super) fn targets(&self) -> Vec<Target> {
        self.players
            .values()
            .filter(|p| p.alive)
            .map(|p| Target {
                id: p.id,
                x: p.x,
                y: p.y,
            })
            .collect()
    }

    fn hitscan(
        &mut self,
        shooter: u32,
        weapon: Weapon,
        eye: macroquad::math::Vec3,
        (yaw, pitch): (f32, f32),
        seed: u64,
        now: f64,
    ) {
        let spec = weapon.spec();
        let targets = self.targets();
        // (victim, damage summed over pellets, any pellet in the head)
        let mut struck: Vec<(u32, i32, bool)> = Vec::new();
        for dir in pellet_directions(weapon, yaw, pitch, seed) {
            let shot = trace::trace(
                &self.map.maze,
                eye,
                dir,
                spec.range,
                &targets,
                shooter,
                spec.pierce,
            );
            for hit in shot.hits {
                let head = hit.zone == Zone::Head;
                let damage = if head {
                    (spec.damage as f32 * spec.headshot_multiplier).round() as i32
                } else {
                    spec.damage
                };
                match struck.iter_mut().find(|s| s.0 == hit.id) {
                    Some(entry) => {
                        entry.1 += damage;
                        entry.2 |= head;
                    }
                    None => struck.push((hit.id, damage, head)),
                }
            }
        }
        for (victim, damage, head) in struck {
            self.hurt(shooter, victim, damage, weapon, head, now);
        }
    }

    /// Deal damage through armour. The one door every source of damage goes
    /// through, so protection and friendly fire are enforced in one place.
    pub(super) fn hurt(
        &mut self,
        attacker: u32,
        victim_id: u32,
        damage: i32,
        weapon: Weapon,
        headshot: bool,
        now: f64,
    ) {
        if damage <= 0 || self.phase == MatchPhase::Ended {
            return;
        }
        let attacker_team = self.players.get(&attacker).map(|p| p.team);
        let teams = self.config.mode.has_teams();
        let Some(victim) = self.players.get_mut(&victim_id) else {
            return;
        };
        if !victim.alive || victim.is_protected(now) {
            return;
        }
        if teams && attacker != victim_id && attacker_team == Some(victim.team) {
            return;
        }
        (victim.health, victim.armor) = absorb(victim.health, victim.armor, damage);
        let dead = victim.health <= 0;
        self.events.push(
            Event::Hit {
                shooter: attacker,
                victim: victim_id,
                damage,
                headshot,
            },
            now,
        );
        if dead {
            self.kill(attacker, victim_id, weapon, headshot, now);
        }
    }

    fn kill(&mut self, killer: u32, victim_id: u32, weapon: Weapon, headshot: bool, now: f64) {
        let live = self.phase == MatchPhase::Live;
        let lms = self.config.mode == GameMode::LastManStanding;
        let one_life = self.one_life();
        let Some(victim) = self.players.get_mut(&victim_id) else {
            return;
        };
        victim.alive = false;
        victim.health = 0;
        victim.reload_done = None;
        // In a Last Man Standing round the dead wait for the next round.
        victim.respawn_at = (!one_life).then_some(now + RESPAWN_DELAY as f64);
        if live {
            victim.deaths += 1;
        }
        // Warmup fights do not score, and Last Man Standing scores rounds.
        if live && !lms {
            if let Some(player) = self.players.get_mut(&killer) {
                player.frags += if killer == victim_id { -1 } else { 1 };
            }
        }

        let (killer_name, victim_name) = (self.name_of(killer), self.name_of(victim_id));
        let how = if headshot { ", headshot" } else { "" };
        self.log.push(if killer == victim_id {
            format!(
                "kill: {victim_name} blew themselves up ({}{how})",
                weapon.code()
            )
        } else {
            format!(
                "kill: {killer_name} fragged {victim_name} ({}{how})",
                weapon.code()
            )
        });
        self.events.push(
            Event::Kill {
                killer,
                victim: victim_id,
                weapon,
                headshot,
            },
            now,
        );
    }

    /// Change weapon, only to one the player carries. It takes SWITCH_TIME to
    /// raise, and a reload in progress is abandoned.
    pub(super) fn switch_weapon(&mut self, id: u32, weapon: Weapon, now: f64) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        if !player.alive || !player.owns(weapon) || player.weapon == weapon {
            return;
        }
        player.weapon = weapon;
        player.reload_done = None;
        player.raised_at = now + SWITCH_TIME;
    }

    /// Begin reloading if it would change anything. Returns whether it began.
    pub(super) fn start_reload(&mut self, id: u32, now: f64) -> bool {
        let Some(player) = self.players.get_mut(&id) else {
            return false;
        };
        let spec = player.weapon.spec();
        let slot = player.slot(player.weapon);
        let can = player.alive
            && !player.is_reloading()
            && slot.mag < spec.magazine
            && (slot.reserve > 0 || spec.infinite_reserve);
        if can {
            player.reload_done = Some(now + spec.reload_time as f64);
        }
        can
    }

    /// Finish reloads that are due and bleed off overheal.
    pub(super) fn update_timers(&mut self, now: f64, dt: f64) {
        for player in self.players.values_mut().filter(|p| p.alive) {
            if player.reload_done.is_some_and(|done| now >= done) {
                player.reload_done = None;
                let spec = player.weapon.spec();
                let slot = player.slot_mut(player.weapon);
                let wanted = spec.magazine.saturating_sub(slot.mag);
                let taken = if spec.infinite_reserve {
                    wanted
                } else {
                    wanted.min(slot.reserve)
                };
                slot.mag += taken;
                if !spec.infinite_reserve {
                    slot.reserve -= taken;
                }
            }
            player.drain_overheal(dt);
        }
    }
}
