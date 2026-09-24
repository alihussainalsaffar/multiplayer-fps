//! Where players come back, and the warmup before a match.

use super::*;
use crate::game::{Team, SPAWN_PROTECTION, WARMUP_RESPAWN_DELAY};

/// The test room with a chosen set of spawn spots.
fn room_with_spawns(mode: GameMode, spawns: Vec<(f32, f32)>) -> World {
    let mut map = arena_with(Vec::new());
    map.spawns = spawns;
    World::new(map, config(mode))
}

fn spawn_of(w: &mut World, id: u32) -> (f32, f32) {
    w.players.get_mut(&id).unwrap().alive = false;
    w.respawn(id, 100.0);
    (w.players[&id].x, w.players[&id].y)
}

#[test]
fn nobody_comes_back_in_an_enemys_sight_when_a_hidden_spot_exists() {
    // The wall block at (7, 3) hides (2.5, 3.5) from an enemy at (10.5, 3.5);
    // the other spots are in plain view (or right next to them).
    let spots = vec![(2.5, 3.5), (1.5, 1.5), (12.5, 5.5), (1.5, 5.5)];
    let mut w = room_with_spawns(GameMode::Deathmatch, spots);
    let me = join(&mut w, 1, "me", 0.0);
    let enemy = join(&mut w, 2, "enemy", 0.0);
    for _ in 0..20 {
        place(&mut w, enemy, 10.5, 3.5);
        w.players.get_mut(&enemy).unwrap().alive = true;
        assert_eq!(spawn_of(&mut w, me), (2.5, 3.5));
    }
}

#[test]
fn nobody_comes_back_next_to_an_enemy() {
    let spots = vec![(1.5, 1.5), (12.5, 5.5)];
    let mut w = room_with_spawns(GameMode::Deathmatch, spots);
    let me = join(&mut w, 1, "me", 0.0);
    let enemy = join(&mut w, 2, "enemy", 0.0);
    for _ in 0..20 {
        place(&mut w, enemy, 2.5, 1.5);
        w.players.get_mut(&enemy).unwrap().alive = true;
        assert_eq!(spawn_of(&mut w, me), (12.5, 5.5));
    }
}

#[test]
fn team_players_come_back_on_their_own_side() {
    // Every spot is hidden from nobody (the room is open), so the side decides:
    // red holds the left, blue the right.
    let spots = vec![(1.5, 1.5), (1.5, 5.5), (12.5, 1.5), (12.5, 5.5)];
    let mut w = room_with_spawns(GameMode::TeamDeathmatch, spots);
    let ids: Vec<u32> = (0..4).map(|n| join(&mut w, n, &format!("p{n}"), 0.0)).collect();
    let red: Vec<u32> = ids.iter().copied().filter(|id| w.players[id].team == Team::Red).collect();
    let blue: Vec<u32> = ids.iter().copied().filter(|id| w.players[id].team == Team::Blue).collect();
    assert!(!red.is_empty() && !blue.is_empty());
    let (me, mate) = (red[0], red.get(1).copied());
    for _ in 0..20 {
        if let Some(mate) = mate {
            place(&mut w, mate, 3.5, 3.5);
        }
        for (k, &b) in blue.iter().enumerate() {
            place(&mut w, b, 10.5, 1.5 + 4.0 * k as f32);
            w.players.get_mut(&b).unwrap().alive = true;
        }
        let (x, _) = spawn_of(&mut w, me);
        assert!(x < 7.0, "red came back on blue's side at x = {x}");
    }
}

#[test]
fn with_nobody_around_the_spawn_is_not_predictable() {
    let spots = vec![(1.5, 1.5), (1.5, 5.5), (12.5, 1.5), (12.5, 5.5)];
    let mut w = room_with_spawns(GameMode::Deathmatch, spots);
    let me = join(&mut w, 1, "me", 0.0);
    let seen: std::collections::BTreeSet<(i32, i32)> = (0..40)
        .map(|_| {
            let (x, y) = spawn_of(&mut w, me);
            (x as i32, y as i32)
        })
        .collect();
    assert!(seen.len() >= 3, "only ever {seen:?}");
}

#[test]
fn spawn_protection_lasts_three_seconds_and_firing_ends_it() {
    let (mut w, ids, now) = live_world(GameMode::Deathmatch, 2);
    w.players.get_mut(&ids[0]).unwrap().alive = false;
    w.respawn(ids[0], now);
    assert!((SPAWN_PROTECTION - 3.0).abs() < 1e-6);
    assert!(w.players[&ids[0]].is_protected(now + 2.9));
    assert!(!w.players[&ids[0]].is_protected(now + 3.1));
    arm(&mut w, ids[0], Weapon::Pistol);
    shoot_at(&mut w, ids[0], ids[1], BODY, now + 0.5);
    assert!(!w.players[&ids[0]].is_protected(now + 0.6), "firing gives it up");
}

#[test]
fn the_warmup_lasts_as_configured_and_its_deaths_come_straight_back() {
    let mut cfg = config(GameMode::Deathmatch);
    cfg.warmup = 30.0;
    let mut w = World::new(arena_with(Vec::new()), cfg);
    let a = join(&mut w, 1, "a", 0.0);
    let b = join(&mut w, 2, "b", 0.0);
    run(&mut w, 0.0, 1.0);
    assert_eq!(w.phase, MatchPhase::Warmup);
    assert!((w.time_left(1.0) - 29.0).abs() < 0.2, "{}", w.time_left(1.0));

    // A warmup kill: no score, and back in a second rather than 2.5.
    unprotect(&mut w);
    place(&mut w, a, 2.5, 1.5);
    place(&mut w, b, 5.5, 1.5);
    arm(&mut w, a, Weapon::Railgun);
    let deaths_before = w.players[&b].deaths;
    // A railgun headshot kills outright.
    shoot_at(&mut w, a, b, HEAD, 2.0);
    assert!(!w.players[&b].alive);
    assert_eq!(w.players[&b].deaths, deaths_before, "a warmup death counted");
    assert_eq!(w.players[&a].frags, 0, "a warmup kill scored");
    let at = w.players[&b].respawn_at.unwrap();
    assert!((at - 2.0 - WARMUP_RESPAWN_DELAY as f64).abs() < 0.05, "{at}");

    // Still warming up at 25 s, live after 30.
    run(&mut w, 1.0, 25.0);
    assert_eq!(w.phase, MatchPhase::Warmup);
    run(&mut w, 25.0, 31.0);
    assert_eq!(w.phase, MatchPhase::Live);
}
