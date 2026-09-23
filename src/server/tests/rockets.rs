use super::*;
use crate::game::MAX_HEALTH;

fn explosions(events: &[Event]) -> Vec<(f32, f32, f32)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Explosion { x, y, z } => Some((*x, *y, *z)),
            _ => None,
        })
        .collect()
}

/// A live match of `players`, the first holding a rocket launcher at (2.5, 3.5).
fn rocketeer(players: u16) -> (World, Vec<u32>, f64) {
    let (mut w, ids, now) = live_world(GameMode::Deathmatch, players);
    place(&mut w, ids[0], 2.5, 3.5);
    arm(&mut w, ids[0], Weapon::Rocket);
    // Everyone else out of the way in the far corner until placed.
    for (n, &id) in ids.iter().enumerate().skip(1) {
        place(&mut w, id, 12.5, 1.5 + n as f32);
    }
    (w, ids, now)
}

/// Fire the rocket straight along +x, level, into the pillar at x = 7.
fn fire_at_pillar(w: &mut World, shooter: u32, now: f64) -> Vec<Outgoing> {
    let from = address_of(w, shooter);
    w.handle(
        from,
        ClientMessage::Fire {
            view_ms: 0,
            yaw: 0.0,
            pitch: 0.0,
        },
        now,
    )
}

#[test]
fn a_rocket_flies_then_explodes_on_the_wall_it_meets() {
    let (mut w, ids, now) = rocketeer(2);
    let out = fire_at_pillar(&mut w, ids[0], now);
    assert_eq!(
        shots(&out).len(),
        1,
        "the launch is broadcast like any shot"
    );
    let snap = w.snapshot(now);
    assert_eq!(snap.rockets.len(), 1);
    assert!(snap.rockets[0].x > 2.5 && snap.rockets[0].owner == ids[0]);
    assert!(explosions(&events(&mut w, now)).is_empty(), "not there yet");

    // 4.5 tiles at projectile speed.
    run(&mut w, now, now + 0.6);
    let blasts = explosions(&events(&mut w, now + 0.6));
    assert_eq!(blasts.len(), 1);
    let (x, height, y) = blasts[0];
    assert!((x - 7.0).abs() < 0.05 && (y - 3.5).abs() < 1e-3, "{x} {y}");
    assert!((height - EYE_HEIGHT).abs() < 1e-3);
    assert!(w.rockets.is_empty());
}

#[test]
fn splash_reaches_a_player_in_the_open_but_not_one_behind_the_wall() {
    let (mut w, ids, now) = rocketeer(3);
    let (open, hidden) = (ids[1], ids[2]);
    // Both about 1.35 tiles from where the rocket lands; one has the pillar
    // between them and the blast.
    place(&mut w, open, 6.2, 2.4);
    place(&mut w, hidden, 8.3, 3.5);
    fire_at_pillar(&mut w, ids[0], now);
    run(&mut w, now, now + 0.6);
    assert!(health(&w, open) < MAX_HEALTH, "splash through open air");
    assert_eq!(health(&w, hidden), MAX_HEALTH, "no splash through a wall");
    assert_eq!(health(&w, ids[0]), MAX_HEALTH, "the shooter was far away");
}

#[test]
fn the_owner_takes_their_share_of_their_own_splash() {
    let (mut w, ids, now) = rocketeer(2);
    // One tile from the pillar.
    place(&mut w, ids[0], 6.0, 3.5);
    fire_at_pillar(&mut w, ids[0], now);
    run(&mut w, now, now + 0.3);
    let spec = Weapon::Rocket.spec();
    let lost = MAX_HEALTH - health(&w, ids[0]);
    let most = (spec.splash_damage as f32 * spec.self_damage).round() as i32;
    assert!(lost > 0 && lost <= most, "lost {lost}, at most {most}");
}

#[test]
fn a_direct_hit_deals_the_rocket_damage() {
    let (mut w, ids, now) = rocketeer(2);
    let victim = ids[1];
    place(&mut w, victim, 5.5, 3.5);
    shoot_at(&mut w, ids[0], victim, BODY, now);
    run(&mut w, now, now + 0.5);
    assert_eq!(
        health(&w, victim),
        MAX_HEALTH - Weapon::Rocket.spec().damage
    );
    let blasts = explosions(&events(&mut w, now + 0.5));
    assert_eq!(blasts.len(), 1);
    assert!(
        (blasts[0].0 - 5.5).abs() < 0.3,
        "went off on the body, not the wall"
    );
}

#[test]
fn a_rocket_that_runs_out_of_range_explodes_in_the_air() {
    let (mut w, ids, now) = rocketeer(2);
    let spec = Weapon::Rocket.spec();
    w.rockets.push(crate::server::rockets::Rocket {
        id: 99,
        owner: ids[0],
        pos: macroquad::math::vec3(1.5, 0.5, 1.5),
        dir: macroquad::math::vec3(1.0, 0.0, 0.0),
        yaw: 0.0,
        pitch: 0.0,
        travelled: spec.range - 0.1,
        launched: now,
    });
    run(&mut w, now, now + STEP * 2.0);
    let blasts = explosions(&events(&mut w, now + 0.1));
    assert_eq!(blasts.len(), 1);
    assert!((blasts[0].0 - 1.6).abs() < 1e-3, "{blasts:?}");
}

#[test]
fn blowing_yourself_up_costs_a_frag() {
    let (mut w, ids, now) = rocketeer(2);
    place(&mut w, ids[0], 6.0, 3.5);
    w.players.get_mut(&ids[0]).unwrap().health = 5;
    fire_at_pillar(&mut w, ids[0], now);
    run(&mut w, now, now + 0.3);
    assert!(!w.players[&ids[0]].alive);
    assert_eq!(w.players[&ids[0]].frags, -1);
    assert!(events(&mut w, now + 0.3).iter().any(|e| matches!(e,
        Event::Kill { killer, victim, weapon: Weapon::Rocket, .. } if *killer == ids[0] && *victim == ids[0])));
}

#[test]
fn a_rocket_flies_over_a_prone_player_and_on_into_the_wall() {
    let (mut w, ids, now) = rocketeer(2);
    let victim = ids[1];
    place(&mut w, victim, 5.0, 3.5);
    w.players.get_mut(&victim).unwrap().stance = crate::game::Stance::Prone;
    fire_at_pillar(&mut w, ids[0], now);
    run(&mut w, now, now + 0.6);
    let blasts = explosions(&events(&mut w, now + 0.6));
    assert_eq!(blasts.len(), 1);
    assert!(
        (blasts[0].0 - 7.0).abs() < 0.05,
        "went off on the wall: {blasts:?}"
    );
    let lost = MAX_HEALTH - health(&w, victim);
    assert!(
        lost < Weapon::Rocket.spec().damage,
        "only splash, no direct hit: lost {lost}"
    );
}

#[test]
fn a_crouching_rocketeer_launches_from_the_crouching_eye() {
    let (mut w, ids, now) = rocketeer(2);
    w.players.get_mut(&ids[0]).unwrap().stance = crate::game::Stance::Crouch;
    fire_at_pillar(&mut w, ids[0], now);
    let snap = w.snapshot(now);
    assert_eq!(snap.rockets.len(), 1);
    assert!((snap.rockets[0].y - crate::game::Stance::Crouch.eye_height()).abs() < 1e-4);
}
