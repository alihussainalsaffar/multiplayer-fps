//! Shooting, damage and death, plus the weapon handling around them.
//!
//! Every hit is decided here from the shooter's eye along the aim the client
//! sent; a client never names a victim. Bots come through the same `fire`.
//! Hitscan is traced against everyone as the shooter saw them (see
//! `history`), each in their own stance and jump.

use macroquad::math::{vec2, Vec3};

use crate::game::trace::{self, Zone};

use crate::game::mount::{melee_damage, MELEE_COOLDOWN, MELEE_TIME};
use crate::game::trace::clear_line;
use crate::game::weapons::pellets_held;
use crate::game::{absorb, GameMode, MatchPhase, Weapon, RESPAWN_DELAY, WARMUP_RESPAWN_DELAY};
use crate::protocol::{Event, ServerMessage, Shot};

use super::history::MAX_REWIND;
use super::world::World;
use super::{Outgoing, MAX_PITCH, SWITCH_TIME};

/// What dealt some damage: for the kill feed and the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cause {
    pub weapon: Weapon,
    pub headshot: bool,
    /// A frag grenade; `weapon` is then what the thrower had in hand.
    pub grenade: bool,
    /// A melee strike; `weapon` is then what the attacker had in hand.
    pub melee: bool,
}

impl Cause {
    pub fn weapon(weapon: Weapon, headshot: bool) -> Cause {
        Cause {
            weapon,
            headshot,
            grenade: false,
            melee: false,
        }
    }

    pub fn grenade(in_hand: Weapon) -> Cause {
        Cause {
            weapon: in_hand,
            headshot: false,
            grenade: true,
            melee: false,
        }
    }

    pub fn melee(in_hand: Weapon) -> Cause {
        Cause {
            weapon: in_hand,
            headshot: false,
            grenade: false,
            melee: true,
        }
    }
}

impl World {
    /// A trigger pull. `view` is the server time (seconds) the shooter's
    /// screen showed, for lag compensation; None traces against the present
    /// (bots, and clients that have no snapshot yet). Returns whether a shot
    /// actually went off.
    pub(super) fn fire(
        &mut self,
        id: u32,
        yaw: f32,
        pitch: f32,
        view: Option<f64>,
        now: f64,
    ) -> bool {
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
        // From the real eye: a crouching or jumping shooter shoots from lower
        // or higher up.
        let eye = player.eye();
        let aimed = player.aimed(now);
        let mounted = aimed && player.mounted;

        let seed = self.rng.next_u64();
        self.outbox
            .push(Outgoing::Broadcast(ServerMessage::Shot(Shot {
                shooter: id,
                weapon,
                seed,
                origin: (eye.x, eye.y, eye.z),
                yaw,
                pitch,
                aimed,
                mounted,
            })));

        if weapon.is_projectile() {
            self.launch_rocket(id, eye, yaw, pitch, now);
        } else {
            // Never further back than MAX_REWIND, never in the future.
            let view = view.map(|at| at.clamp(now - MAX_REWIND, now));
            self.hitscan(id, weapon, eye, (yaw, pitch), (seed, aimed, mounted), view, now);
        }
        true
    }

    /// A melee strike: whoever is in reach in front of the attacker, nearest
    /// first, takes MELEE_DAMAGE, or dies at once if struck from behind.
    /// Everyone is told a strike happened, hit or miss, for the animation.
    /// Returns whether a strike went out (it is on a cooldown).
    pub(super) fn melee(&mut self, id: u32, yaw: f32, pitch: f32, now: f64) -> bool {
        if self.phase == MatchPhase::Ended {
            return false;
        }
        let Some(player) = self.players.get_mut(&id) else {
            return false;
        };
        if !player.alive || now < player.next_melee {
            return false;
        }
        player.next_melee = now + MELEE_COOLDOWN as f64;
        // The gun is busy while the strike lands.
        player.next_fire = player.next_fire.max(now + MELEE_TIME as f64);
        player.protected_until = player.protected_until.min(now);
        player.yaw = yaw;
        player.pitch = pitch.clamp(-MAX_PITCH, MAX_PITCH);
        let (from, in_hand, team) = (vec2(player.x, player.y), player.weapon, player.team);
        let teams = self.config.mode.has_teams();

        let victim = self
            .players
            .values()
            .filter(|p| p.alive && p.id != id && !(teams && p.team == team))
            .filter_map(|p| {
                let at = vec2(p.x, p.y);
                let damage = melee_damage(from, yaw, at, p.yaw)?;
                clear_line(&self.map.maze, from, at).then_some((p.id, damage, from.distance(at)))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2));

        self.events.push(Event::Swing { player: id }, now);
        if let Some((victim, damage, _)) = victim {
            self.hurt(id, victim, damage, Cause::melee(in_hand), now);
        }
        true
    }

    /// Everyone a shot can hit, in their current pose, into the reusable
    /// `self.targets` buffer: the living. Teammates and protected players
    /// are in the list too - they stop bullets, they just take no damage.
    pub(super) fn gather_targets(&mut self) {
        self.targets.clear();
        self.targets.extend(
            self.players
                .values()
                .filter(|p| p.alive)
                .map(|p| p.target()),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn hitscan(
        &mut self,
        shooter: u32,
        weapon: Weapon,
        eye: Vec3,
        (yaw, pitch): (f32, f32),
        (seed, aimed, mounted): (u64, bool, bool),
        view: Option<f64>,
        now: f64,
    ) {
        let spec = weapon.spec();
        self.gather_targets();
        if let Some(at) = view {
            self.history.rewind(at, &mut self.targets);
        }
        // (victim, damage summed over pellets, any pellet in the head)
        let mut struck: Vec<(u32, i32, bool)> = Vec::new();
        for dir in pellets_held(weapon, yaw, pitch, seed, aimed, mounted) {
            let shot = trace::trace(
                &self.map.maze,
                eye,
                dir,
                spec.range,
                &self.targets,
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
            self.hurt(shooter, victim, damage, Cause::weapon(weapon, head), now);
        }
    }

    /// Deal damage through armour. The one door every source of damage goes
    /// through, so protection and friendly fire are enforced in one place.
    pub(super) fn hurt(
        &mut self,
        attacker: u32,
        victim_id: u32,
        damage: i32,
        cause: Cause,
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
                headshot: cause.headshot,
            },
            now,
        );
        if dead {
            self.kill(attacker, victim_id, cause, now);
        }
    }

    fn kill(&mut self, killer: u32, victim_id: u32, cause: Cause, now: f64) {
        let live = self.phase == MatchPhase::Live;
        let lms = self.config.mode == GameMode::LastManStanding;
        let one_life = self.one_life();
        let warming_up = self.phase == MatchPhase::Warmup;
        let Some(victim) = self.players.get_mut(&victim_id) else {
            return;
        };
        victim.alive = false;
        victim.health = 0;
        victim.reload_done = None;
        // In a Last Man Standing round the dead wait for the next round;
        // during the warmup it is straight back in: it is practice.
        let delay = if warming_up { WARMUP_RESPAWN_DELAY } else { RESPAWN_DELAY };
        victim.respawn_at = (!one_life).then_some(now + delay as f64);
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
        let how = match (cause.grenade, cause.melee, cause.headshot) {
            (true, _, _) => "grenade".to_string(),
            (_, true, _) => "melee".to_string(),
            (false, false, true) => format!("{}, headshot", cause.weapon.code()),
            (false, false, false) => cause.weapon.code().to_string(),
        };
        self.log.push(if killer == victim_id {
            format!("kill: {victim_name} blew themselves up ({how})")
        } else {
            format!("kill: {killer_name} fragged {victim_name} ({how})")
        });
        self.events.push(
            Event::Kill {
                killer,
                victim: victim_id,
                weapon: cause.weapon,
                headshot: cause.headshot,
                grenade: cause.grenade,
                melee: cause.melee,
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
