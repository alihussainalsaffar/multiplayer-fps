//! Frag grenades: throwing, flying, the bang and who it hurts.

use macroquad::math::vec3;

use super::*;
use crate::game::projectile::{
    blocked, Grenade, GRENADES_START, GRENADE_FUSE, GRENADE_RADIUS, GRENADE_SELF_DAMAGE,
    GRENADE_SPLASH_DAMAGE, THROW_INTERVAL,
};
use crate::game::{Team, MAX_HEALTH};
use crate::protocol::ProjectileKind;
use crate::server::grenades::LiveGrenade;

fn throw(w: &mut World, id: u32, yaw: f32, pitch: f32, now: f64) {
    let from = address_of(w, id);
    w.handle(from, ClientMessage::Throw { yaw, pitch }, now);
}

fn explosions(events: &[Event]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, Event::Explosion { .. }))
        .count()
}

/// A grenade of `owner`'s resting on the floor at (x, y), about to go off.
fn drop_grenade(w: &mut World, owner: u32, (x, y): (f32, f32)) {
    w.grenades.push(LiveGrenade {
        id: 900,
        owner,
        in_hand: Weapon::Smg,
        grenade: Grenade {
            pos: vec3(x, GRENADE_RADIUS, y),
            vel: vec3(0.0, 0.0, 0.0),
            fuse: 0.01,
        },
    });
}

/// A live match of `players`, the first at (2.5, 3.5), the rest far off in
/// the corner until placed.
fn grenadier(mode: GameMode, players: u16) -> (World, Vec<u32>, f64) {
    let (mut w, ids, now) = live_world(mode, players);
    place(&mut w, ids[0], 2.5, 3.5);
    for (n, &id) in ids.iter().enumerate().skip(1) {
        place(&mut w, id, 12.5, 1.0 + n as f32);
    }
    (w, ids, now)
}

#[test]
fn a_thrown_grenade_flies_in_the_snapshot_then_goes_off_when_the_fuse_ends() {
    let (mut w, ids, now) = grenadier(GameMode::Deathmatch, 2);
    throw(&mut w, ids[0], 0.0, 0.0, now);
    assert_eq!(w.players[&ids[0]].grenades, GRENADES_START - 1);

    let snap = w.snapshot(now);
    assert_eq!(snap.rockets.len(), 1);
    let g = &snap.rockets[0];
    assert_eq!(
        (g.kind, g.owner, g.yaw, g.pitch),
        (ProjectileKind::Grenade, ids[0], 0.0, 0.0)
    );
    assert!(g.x > 2.5, "out in front of the thrower");

    let fuse = GRENADE_FUSE as f64;
    run(&mut w, now, now + fuse - 0.1);
    assert_eq!(
        explosions(&events(&mut w, now + fuse - 0.1)),
        0,
        "still ticking"
    );
    let rolled = w.snapshot(now + fuse - 0.1).rockets;
    assert_eq!(rolled.len(), 1);
    assert!(rolled[0].x > 4.0, "it flew and rolled: {:?}", rolled[0]);
    assert!(!blocked(
        &w.map.maze,
        vec3(rolled[0].x, rolled[0].y, rolled[0].z)
    ));

    run(&mut w, now + fuse - 0.1, now + fuse + 0.1);
    assert_eq!(explosions(&events(&mut w, now + fuse + 0.1)), 1);
    assert!(w.snapshot(now + fuse + 0.1).rockets.is_empty());
}

#[test]
fn throws_need_a_grenade_a_pulse_and_a_moment_between_them() {
    let (mut w, ids, now) = grenadier(GameMode::Deathmatch, 2);
    let me = ids[0];
    throw(&mut w, me, 0.0, 0.3, now);
    throw(&mut w, me, 0.0, 0.3, now + 0.2);
    assert_eq!(w.grenades.len(), 1, "too soon after the last throw");
    throw(&mut w, me, 0.0, 0.3, now + THROW_INTERVAL as f64 + 0.01);
    assert_eq!(w.grenades.len(), 2);
    assert_eq!(w.players[&me].grenades, 0);
    throw(&mut w, me, 0.0, 0.3, now + 3.0 * THROW_INTERVAL as f64);
    assert_eq!(w.grenades.len(), 2, "none left");

    w.players.get_mut(&me).unwrap().grenades = 1;
    w.players.get_mut(&me).unwrap().alive = false;
    throw(&mut w, me, 0.0, 0.3, now + 5.0);
    assert_eq!(w.players[&me].grenades, 1, "the dead throw nothing");
}

#[test]
fn a_grenade_thrown_into_a_wall_starts_in_the_open() {
    let (mut w, ids, now) = grenadier(GameMode::Deathmatch, 2);
    // Face pressed to the west wall.
    place(&mut w, ids[0], 1.25, 3.5);
    throw(&mut w, ids[0], std::f32::consts::PI, 0.0, now);
    let start = w.grenades[0].grenade.pos;
    assert!(
        !blocked(&w.map.maze, start),
        "born inside the wall at {start:?}"
    );
    run(&mut w, now, now + 1.0);
    let later = w.grenades[0].grenade.pos;
    assert!(later.x > 1.0 && !blocked(&w.map.maze, later), "{later:?}");
}

#[test]
fn the_blast_frags_with_the_grenade_flag_and_the_weapon_in_hand() {
    let (mut w, ids, now) = grenadier(GameMode::Deathmatch, 2);
    let (thrower, victim) = (ids[0], ids[1]);
    arm(&mut w, thrower, Weapon::Railgun);
    place(&mut w, victim, 5.5, 1.5);
    w.players.get_mut(&victim).unwrap().health = 10;
    drop_grenade(&mut w, thrower, (5.5, 1.9));
    w.take_log();
    run(&mut w, now, now + STEP);

    assert!(!w.players[&victim].alive);
    assert_eq!(w.players[&thrower].frags, 1);
    let seen = events(&mut w, now + STEP);
    assert_eq!(explosions(&seen), 1);
    assert!(seen.iter().any(|e| matches!(e,
        Event::Hit { shooter, victim: v, headshot: false, .. } if *shooter == thrower && *v == victim)));
    assert!(seen.iter().any(|e| matches!(e,
        Event::Kill { killer, victim: v, weapon: Weapon::Railgun, headshot: false, grenade: true, melee: false }
            if *killer == thrower && *v == victim)));
    assert!(
        w.take_log()
            .iter()
            .any(|l| l == "kill: p0 fragged p1 (grenade)"),
        "logged as a grenade kill"
    );
}

#[test]
fn the_splash_falls_off_stops_at_walls_and_spares_the_protected() {
    let (mut w, ids, now) = grenadier(GameMode::Deathmatch, 5);
    let (near, far, hidden, protected) = (ids[1], ids[2], ids[3], ids[4]);
    place(&mut w, near, 5.5, 3.2);
    place(&mut w, far, 4.2, 3.5);
    // In reach, but the pillar at (7, 3) stands between it and the blast.
    place(&mut w, hidden, 8.2, 3.5);
    place(&mut w, protected, 4.7, 2.5);
    w.players.get_mut(&protected).unwrap().protected_until = now + 10.0;
    drop_grenade(&mut w, ids[0], (6.0, 3.5));
    run(&mut w, now, now + STEP);

    let lost = |id| MAX_HEALTH - health(&w, id);
    assert!(
        lost(near) > lost(far) && lost(far) > 0,
        "{} {}",
        lost(near),
        lost(far)
    );
    assert!(lost(near) < GRENADE_SPLASH_DAMAGE);
    assert_eq!(lost(hidden), 0, "no splash through a wall");
    assert_eq!(lost(protected), 0, "spawn protection holds");
    assert_eq!(lost(ids[0]), 0, "the thrower was far away");
}

#[test]
fn the_thrower_takes_their_share_and_can_blow_themselves_up() {
    let (mut w, ids, now) = grenadier(GameMode::Deathmatch, 2);
    let me = ids[0];
    drop_grenade(&mut w, me, (2.5, 3.9));
    run(&mut w, now, now + STEP);
    let lost = MAX_HEALTH - health(&w, me);
    let most = (GRENADE_SPLASH_DAMAGE as f32 * GRENADE_SELF_DAMAGE).round() as i32;
    assert!(lost > 0 && lost <= most, "lost {lost}, at most {most}");

    w.players.get_mut(&me).unwrap().health = 5;
    w.take_log();
    drop_grenade(&mut w, me, (2.5, 3.9));
    run(&mut w, now + STEP, now + 2.0 * STEP);
    assert!(!w.players[&me].alive);
    assert_eq!(w.players[&me].frags, -1);
    assert!(w
        .take_log()
        .iter()
        .any(|l| l == "kill: p0 blew themselves up (grenade)"));
}

#[test]
fn teammates_are_spared_in_team_deathmatch() {
    let (mut w, ids, now) = grenadier(GameMode::TeamDeathmatch, 3);
    let thrower = ids[0];
    let team = w.players[&thrower].team;
    let mate = *ids[1..]
        .iter()
        .find(|&&id| w.players[&id].team == team)
        .expect("a teammate");
    let foe = *ids[1..]
        .iter()
        .find(|&&id| w.players[&id].team != team)
        .expect("an enemy");
    assert_ne!(w.players[&foe].team, Team::None);
    place(&mut w, mate, 5.5, 1.5);
    place(&mut w, foe, 5.5, 2.5);
    drop_grenade(&mut w, thrower, (5.5, 2.0));
    run(&mut w, now, now + STEP);
    assert_eq!(health(&w, mate), MAX_HEALTH);
    assert!(health(&w, foe) < MAX_HEALTH);
}

#[test]
fn a_real_throw_lands_near_an_enemy_down_the_room() {
    let (mut w, ids, now) = grenadier(GameMode::Deathmatch, 2);
    let enemy = ids[1];
    place(&mut w, ids[0], 1.5, 1.5);
    place(&mut w, enemy, 6.0, 1.5);
    throw(&mut w, ids[0], 0.0, 0.0, now);
    run(&mut w, now, now + GRENADE_FUSE as f64 + 0.1);
    assert!(
        health(&w, enemy) < MAX_HEALTH,
        "the blast should reach them"
    );
    assert_eq!(
        health(&w, ids[0]),
        MAX_HEALTH,
        "and not come back to the thrower"
    );
}

#[test]
fn nothing_in_flight_survives_a_restart() {
    let (mut w, ids, now) = grenadier(GameMode::Deathmatch, 2);
    throw(&mut w, ids[0], 0.0, 0.3, now);
    assert_eq!(w.grenades.len(), 1);
    w.clear_projectiles();
    assert!(w.grenades.is_empty() && w.snapshot(now).rockets.is_empty());
}
