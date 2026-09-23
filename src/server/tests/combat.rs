use super::*;
use crate::game::{absorb, MAX_HEALTH, RESPAWN_DELAY, SPAWN_PROTECTION};
use crate::protocol::{FLAG_ALIVE, FLAG_PROTECTED};

/// Two players in a live match, facing each other across open floor:
/// the shooter at (2.5, 3.5) holding a pistol, the target at (5.5, 3.5).
fn duel() -> (World, u32, u32, f64) {
    let (mut w, ids, now) = live_world(GameMode::Deathmatch, 2);
    let (shooter, target) = (ids[0], ids[1]);
    place(&mut w, shooter, 2.5, 3.5);
    place(&mut w, target, 5.5, 3.5);
    arm(&mut w, shooter, Weapon::Pistol);
    (w, shooter, target, now)
}

fn hits(events: &[Event]) -> Vec<(u32, u32, i32, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Hit {
                shooter,
                victim,
                damage,
                headshot,
            } => Some((*shooter, *victim, *damage, *headshot)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_pistol_shot_at_a_player_in_the_open_hits_and_is_broadcast() {
    let (mut w, shooter, target, now) = duel();
    let out = shoot_at(&mut w, shooter, target, BODY, now);
    let damage = Weapon::Pistol.spec().damage;
    assert_eq!(health(&w, target), MAX_HEALTH - damage);
    assert_eq!(
        hits(&events(&mut w, now)),
        [(shooter, target, damage, false)]
    );

    let fired = shots(&out);
    assert_eq!(fired.len(), 1, "every accepted shot is broadcast");
    assert_eq!(fired[0].shooter, shooter);
    assert_eq!(fired[0].weapon, Weapon::Pistol);
    assert_eq!(fired[0].origin, (2.5, EYE_HEIGHT, 3.5));
    assert_eq!(
        w.players[&shooter].slot(Weapon::Pistol).mag,
        Weapon::Pistol.spec().magazine - 1
    );
}

#[test]
fn a_shot_blocked_by_a_wall_does_not_hit_but_is_still_broadcast() {
    let (mut w, shooter, target, now) = duel();
    // Straight through the pillar at (7, 3).
    place(&mut w, target, 9.5, 3.5);
    let out = shoot_at(&mut w, shooter, target, BODY, now);
    assert_eq!(health(&w, target), MAX_HEALTH);
    assert!(hits(&events(&mut w, now)).is_empty());
    assert_eq!(shots(&out).len(), 1, "a miss is drawn too");
}

#[test]
fn a_headshot_does_more_damage() {
    let (mut w, shooter, target, now) = duel();
    shoot_at(&mut w, shooter, target, HEAD, now);
    let spec = Weapon::Pistol.spec();
    let expected = (spec.damage as f32 * spec.headshot_multiplier).round() as i32;
    assert!(expected > spec.damage);
    assert_eq!(health(&w, target), MAX_HEALTH - expected);
    assert_eq!(
        hits(&events(&mut w, now)),
        [(shooter, target, expected, true)]
    );
}

#[test]
fn armour_absorbs_part_of_the_damage() {
    let (mut w, shooter, target, now) = duel();
    w.players.get_mut(&target).unwrap().armor = 100;
    shoot_at(&mut w, shooter, target, BODY, now);
    let (health_left, armor_left) = absorb(100, 100, Weapon::Pistol.spec().damage);
    assert_eq!(
        (health(&w, target), w.players[&target].armor),
        (health_left, armor_left)
    );
    assert!(health_left > MAX_HEALTH - Weapon::Pistol.spec().damage);
}

#[test]
fn shotgun_pellets_add_up_to_one_hit_per_victim() {
    let (mut w, shooter, target, now) = duel();
    arm(&mut w, shooter, Weapon::Shotgun);
    place(&mut w, target, 3.8, 3.5);
    shoot_at(&mut w, shooter, target, BODY, now);
    let landed = hits(&events(&mut w, now));
    assert_eq!(landed.len(), 1, "one Hit event per victim per shot");
    let spec = Weapon::Shotgun.spec();
    assert!(
        landed[0].2 > spec.damage,
        "several pellets landed: {landed:?}"
    );
    assert_eq!(health(&w, target), MAX_HEALTH - landed[0].2);
}

#[test]
fn a_railgun_slug_pierces_everyone_in_line() {
    let (mut w, ids, now) = live_world(GameMode::Deathmatch, 3);
    place(&mut w, ids[0], 1.5, 1.5);
    place(&mut w, ids[1], 4.5, 1.5);
    place(&mut w, ids[2], 8.5, 1.5);
    arm(&mut w, ids[0], Weapon::Railgun);
    shoot_at(&mut w, ids[0], ids[2], BODY, now);
    let damage = Weapon::Railgun.spec().damage;
    assert_eq!(health(&w, ids[1]), MAX_HEALTH - damage);
    assert_eq!(health(&w, ids[2]), MAX_HEALTH - damage);
}

#[test]
fn a_kill_scores_and_the_victim_comes_back_protected_with_a_fresh_loadout() {
    let (mut w, shooter, target, now) = duel();
    place(&mut w, shooter, 2.5, 1.5);
    place(&mut w, target, 5.5, 1.5);
    {
        let victim = w.players.get_mut(&target).unwrap();
        victim.health = 10;
        victim.armor = 0;
        victim.weapon = Weapon::Rocket;
        victim.slot_mut(Weapon::Rocket).owned = true;
    }
    shoot_at(&mut w, shooter, target, BODY, now);
    let seen = events(&mut w, now);
    assert!(seen.iter().any(|e| matches!(e,
        Event::Kill { killer, victim, weapon: Weapon::Pistol, headshot: false, .. }
            if *killer == shooter && *victim == target)));
    assert_eq!(w.players[&shooter].frags, 1);
    assert_eq!(w.players[&target].deaths, 1);
    assert!(!w.players[&target].alive);
    assert!(w
        .take_log()
        .iter()
        .any(|l| l.starts_with("kill: p0 fragged p1")));

    // Still dead just before the delay is up...
    let back = now + RESPAWN_DELAY as f64;
    run(&mut w, now, back - 0.05);
    assert!(!w.players[&target].alive);
    // ...and back after it, at the spawn point farthest from the shooter.
    run(&mut w, back - 0.05, back + 0.05);
    let snap = w.snapshot(back + 0.05);
    let me = snap.players.iter().find(|p| p.id == target).unwrap();
    assert_eq!((me.x, me.y), (12.5, 5.5));
    assert_eq!(
        me.flags & (FLAG_ALIVE | FLAG_PROTECTED),
        FLAG_ALIVE | FLAG_PROTECTED
    );
    assert_eq!((me.health, me.armor), (MAX_HEALTH, 0));
    assert_eq!(me.owned, Weapon::Pistol.bit() | Weapon::Smg.bit());
    assert_eq!(me.weapon, Weapon::Smg);
    assert_eq!(
        (me.mag, me.reserve),
        (
            Weapon::Smg.spec().magazine,
            Weapon::Smg.spec().reserve_pickup
        )
    );
    assert!(snap.events.iter().any(|e| matches!(e.event,
        Event::Spawn { player, x, y, .. } if player == target && (x, y) == (12.5, 5.5))));

    // Spawn protection: shots do nothing until it runs out.
    let t = back + 0.1;
    place(&mut w, shooter, 9.5, 5.5);
    shoot_at(&mut w, shooter, target, BODY, t);
    assert_eq!(health(&w, target), MAX_HEALTH);
    let later = back + SPAWN_PROTECTION as f64 + 0.2;
    run(&mut w, back + 0.05, later);
    shoot_at(&mut w, shooter, target, BODY, later);
    assert_eq!(
        health(&w, target),
        MAX_HEALTH - Weapon::Pistol.spec().damage
    );
}

#[test]
fn firing_ends_spawn_protection() {
    let (mut w, shooter, target, now) = duel();
    w.players.get_mut(&target).unwrap().protected_until = now + 1.0;
    arm(&mut w, target, Weapon::Pistol);
    shoot_at(&mut w, shooter, target, BODY, now);
    assert_eq!(health(&w, target), MAX_HEALTH, "protected");
    // The protected player shoots back, and loses the protection for it.
    shoot_at(&mut w, target, shooter, BODY, now + 0.05);
    shoot_at(&mut w, shooter, target, BODY, now + 0.3);
    assert_eq!(
        health(&w, target),
        MAX_HEALTH - Weapon::Pistol.spec().damage
    );
}

#[test]
fn the_fire_rate_is_enforced() {
    let (mut w, shooter, target, now) = duel();
    let interval = Weapon::Pistol.spec().interval as f64;
    assert_eq!(
        shots(&shoot_at(&mut w, shooter, target, BODY, now)).len(),
        1
    );
    assert!(shots(&shoot_at(&mut w, shooter, target, BODY, now + 0.1)).is_empty());
    assert!(shots(&shoot_at(
        &mut w,
        shooter,
        target,
        BODY,
        now + interval * 0.8
    ))
    .is_empty());
    assert_eq!(
        shots(&shoot_at(
            &mut w,
            shooter,
            target,
            BODY,
            now + interval + 0.01
        ))
        .len(),
        1
    );
}

#[test]
fn jittery_trigger_pulls_never_beat_the_weapon_interval_over_time() {
    let (mut w, shooter, target, now) = duel();
    w.players
        .get_mut(&shooter)
        .unwrap()
        .slot_mut(Weapon::Pistol)
        .mag = 1000;
    let interval = Weapon::Pistol.spec().interval as f64;
    // A client hammering slightly faster than the weapon allows.
    let mut fired = 0;
    let mut t = now;
    while t < now + 10.0 {
        fired += shots(&shoot_at(&mut w, shooter, target, BODY, t)).len();
        w.players.get_mut(&target).unwrap().health = MAX_HEALTH;
        t += interval - 0.02;
    }
    assert!(
        fired as f64 <= 10.0 / interval + 1.0,
        "{fired} shots in 10 s"
    );
}

#[test]
fn an_empty_magazine_refuses_to_fire_and_starts_a_reload() {
    let (mut w, shooter, target, now) = duel();
    arm(&mut w, shooter, Weapon::Smg);
    w.players
        .get_mut(&shooter)
        .unwrap()
        .slot_mut(Weapon::Smg)
        .mag = 0;
    let out = shoot_at(&mut w, shooter, target, BODY, now);
    assert!(shots(&out).is_empty());
    assert_eq!(health(&w, target), MAX_HEALTH);
    assert!(w.players[&shooter].is_reloading());

    // With nothing in reserve there is nothing to reload.
    arm(&mut w, shooter, Weapon::Shotgun);
    let slot = w
        .players
        .get_mut(&shooter)
        .unwrap()
        .slot_mut(Weapon::Shotgun);
    (slot.mag, slot.reserve) = (0, 0);
    assert!(shots(&shoot_at(&mut w, shooter, target, BODY, now + 1.0)).is_empty());
    assert!(!w.players[&shooter].is_reloading());
}

#[test]
fn a_reload_takes_its_time_then_refills_from_the_reserve() {
    let (mut w, shooter, target, now) = duel();
    arm(&mut w, shooter, Weapon::Smg);
    w.players
        .get_mut(&shooter)
        .unwrap()
        .slot_mut(Weapon::Smg)
        .mag = 10;
    let address = address_of(&w, shooter);
    w.handle(address, ClientMessage::Reload, now);
    assert!(w.players[&shooter].is_reloading());
    // No shooting while reloading.
    assert!(shots(&shoot_at(&mut w, shooter, target, BODY, now + 0.1)).is_empty());

    let spec = Weapon::Smg.spec();
    run(&mut w, now, now + spec.reload_time as f64 - 0.1);
    assert_eq!(w.players[&shooter].slot(Weapon::Smg).mag, 10);
    run(
        &mut w,
        now + spec.reload_time as f64 - 0.1,
        now + spec.reload_time as f64 + 0.1,
    );
    let slot = *w.players[&shooter].slot(Weapon::Smg);
    assert_eq!(
        (slot.mag, slot.reserve),
        (spec.magazine, spec.reserve_pickup - (spec.magazine - 10))
    );
    assert!(!w.players[&shooter].is_reloading());

    // A full magazine does not reload.
    w.handle(address, ClientMessage::Reload, now + 3.0);
    assert!(!w.players[&shooter].is_reloading());
}

#[test]
fn switching_needs_the_weapon_and_takes_a_moment() {
    let (mut w, shooter, target, now) = duel();
    let address = address_of(&w, shooter);
    w.handle(
        address,
        ClientMessage::Switch {
            weapon: Weapon::Railgun,
        },
        now,
    );
    assert_eq!(w.players[&shooter].weapon, Weapon::Pistol, "not owned");

    w.players
        .get_mut(&shooter)
        .unwrap()
        .slot_mut(Weapon::Pistol)
        .mag = 3;
    w.handle(address, ClientMessage::Reload, now);
    w.handle(
        address,
        ClientMessage::Switch {
            weapon: Weapon::Smg,
        },
        now,
    );
    assert_eq!(w.players[&shooter].weapon, Weapon::Smg);
    assert!(
        !w.players[&shooter].is_reloading(),
        "switching cancels the reload"
    );
    assert!(
        shots(&shoot_at(&mut w, shooter, target, BODY, now + 0.1)).is_empty(),
        "still raising"
    );
    assert_eq!(
        shots(&shoot_at(&mut w, shooter, target, BODY, now + 0.3)).len(),
        1
    );
}

#[test]
fn nobody_fires_while_the_results_are_up() {
    let (mut w, shooter, target, now) = duel();
    w.phase = MatchPhase::Ended;
    assert!(shots(&shoot_at(&mut w, shooter, target, BODY, now)).is_empty());
}

#[test]
fn a_shot_at_standing_head_height_misses_a_prone_target_and_hits_a_standing_one() {
    use crate::game::Stance;
    let (mut w, shooter, target, now) = duel();
    w.players.get_mut(&target).unwrap().stance = Stance::Prone;
    shoot_at(&mut w, shooter, target, HEAD, now);
    assert_eq!(health(&w, target), MAX_HEALTH, "over the prone body");
    assert!(hits(&events(&mut w, now)).is_empty());

    w.players.get_mut(&target).unwrap().stance = Stance::Stand;
    let later = now + 1.0;
    shoot_at(&mut w, shooter, target, HEAD, later);
    assert!(
        health(&w, target) < MAX_HEALTH,
        "the same shot finds a standing head"
    );
    assert!(
        hits(&events(&mut w, later)).iter().any(|h| h.3),
        "a headshot"
    );
}

#[test]
fn a_jumping_target_is_hit_higher_up() {
    let (mut w, shooter, target, now) = duel();
    // Just over the top of a standing head.
    let over = HEAD + crate::game::trace::HEAD_RADIUS + 0.05;
    shoot_at(&mut w, shooter, target, over, now);
    assert_eq!(health(&w, target), MAX_HEALTH);
    w.players.get_mut(&target).unwrap().lift = 0.3;
    shoot_at(&mut w, shooter, target, over, now + 1.0);
    assert!(
        health(&w, target) < MAX_HEALTH,
        "mid-jump the head is up there"
    );
}

#[test]
fn shots_leave_from_the_shooters_real_eye() {
    use crate::game::Stance;
    let (mut w, shooter, target, now) = duel();
    let mut t = now;
    for (stance, lift, height) in [
        (Stance::Crouch, 0.0, Stance::Crouch.eye_height()),
        (Stance::Prone, 0.0, Stance::Prone.eye_height()),
        (Stance::Stand, 0.3, EYE_HEIGHT + 0.3),
    ] {
        {
            let p = w.players.get_mut(&shooter).unwrap();
            (p.stance, p.lift) = (stance, lift);
        }
        let fired = shots(&shoot_at(&mut w, shooter, target, BODY, t));
        assert_eq!(fired.len(), 1);
        assert!(
            (fired[0].origin.1 - height).abs() < 1e-5,
            "{stance:?}: {:?}",
            fired[0].origin
        );
        t += 1.0;
    }
}

#[test]
fn a_prone_head_is_hit_out_in_front_where_it_is_drawn() {
    use crate::game::Stance;
    let (mut w, shooter, target, now) = duel();
    // Lying across the line of fire, facing +y: the head is 0.22 m to the
    // side of the spot the player occupies.
    {
        let p = w.players.get_mut(&target).unwrap();
        p.stance = Stance::Prone;
        p.yaw = std::f32::consts::FRAC_PI_2;
    }
    let (x, y) = (w.players[&target].x, w.players[&target].y);
    let head = (x, y + Stance::Prone.head_forward());
    let (yaw, pitch) = aim(&w, shooter, head, Stance::Prone.head_center());
    let from = address_of(&w, shooter);
    w.handle(
        from,
        ClientMessage::Fire {
            yaw,
            pitch,
            view_ms: 0,
        },
        now,
    );
    assert_eq!(
        hits(&events(&mut w, now)),
        [(
            shooter,
            target,
            {
                let spec = Weapon::Pistol.spec();
                (spec.damage as f32 * spec.headshot_multiplier).round() as i32
            },
            true
        )]
    );
}
