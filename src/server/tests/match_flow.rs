use super::*;
use crate::game::{Team, MAX_HEALTH, RESPAWN_DELAY};
use crate::server::{END_SCREEN, ROUND_PAUSE};

/// Kill `victim` with one pistol shot from `killer`, both placed in the open.
fn frag(w: &mut World, killer: u32, victim: u32, now: f64) {
    place(w, killer, 2.5, 4.5);
    place(w, victim, 5.5, 4.5);
    arm(w, killer, Weapon::Pistol);
    w.players.get_mut(&killer).unwrap().next_fire = f64::NEG_INFINITY;
    let v = w.players.get_mut(&victim).unwrap();
    (v.health, v.armor, v.protected_until) = (1, 0, f64::NEG_INFINITY);
    shoot_at(w, killer, victim, BODY, now);
    assert!(!w.players[&victim].alive, "the shot should have killed");
}

#[test]
fn the_match_goes_warmup_countdown_live_ended_and_live_again() {
    let mut cfg = config(GameMode::Deathmatch);
    cfg.frag_limit = 2;
    let mut w = World::new(arena_with(Vec::new()), cfg);
    let a = join(&mut w, 1, "a", 0.0);
    run(&mut w, 0.0, 1.0);
    assert_eq!(w.phase, MatchPhase::Warmup, "alone: no countdown");
    assert_eq!(w.snapshot(1.0).time_left, 0.0);

    let b = join(&mut w, 2, "b", 1.0);
    run(&mut w, 1.0, 1.1);
    assert!(announced(&events(&mut w, 1.1), "starts in"));
    run(&mut w, 1.1, 2.0);
    assert_eq!(w.phase, MatchPhase::Warmup);
    let left = w.snapshot(2.0).time_left;
    assert!(
        (left - (COUNTDOWN as f32 - 1.0)).abs() < 0.05,
        "countdown shows {left}"
    );

    // Warmup kills do not score.
    unprotect(&mut w);
    frag(&mut w, a, b, 2.0);
    assert_eq!((w.players[&a].frags, w.players[&b].deaths), (0, 0));

    run(&mut w, 2.0, 6.2);
    assert_eq!(w.phase, MatchPhase::Live);
    assert!(w
        .players
        .values()
        .all(|p| p.alive && p.health == MAX_HEALTH));
    assert!((w.snapshot(6.2).time_left - 600.0).abs() < 1.5);

    unprotect(&mut w);
    frag(&mut w, a, b, 6.3);
    run(&mut w, 6.3, 9.0);
    assert_eq!(w.phase, MatchPhase::Live, "one frag of two");
    unprotect(&mut w);
    frag(&mut w, a, b, 9.0);
    run(&mut w, 9.0, 9.1);
    assert_eq!(w.phase, MatchPhase::Ended);
    assert!(announced(&events(&mut w, 9.1), "a wins with 2 frags"));
    assert!(w.take_log().iter().any(|l| l.starts_with("phase: ended")));

    run(&mut w, 9.1, 9.0 + END_SCREEN - 0.2);
    assert_eq!(w.phase, MatchPhase::Ended);
    assert!(
        !w.players[&b].alive,
        "nobody respawns on the results screen"
    );
    run(&mut w, 9.0 + END_SCREEN - 0.2, 9.0 + END_SCREEN + 0.2);
    assert_eq!(w.phase, MatchPhase::Live);
    assert!(w
        .players
        .values()
        .all(|p| p.alive && p.frags == 0 && p.deaths == 0));
}

#[test]
fn the_time_limit_ends_a_match() {
    let mut cfg = config(GameMode::Deathmatch);
    cfg.time_limit = 30.0;
    let (mut w, _, now) = live_world_with(World::new(arena_with(Vec::new()), cfg), 2);
    run(&mut w, now, now + 29.0);
    assert_eq!(w.phase, MatchPhase::Live);
    run(&mut w, now + 29.0, now + 30.2);
    assert_eq!(w.phase, MatchPhase::Ended);
    assert!(announced(&events(&mut w, now + 30.2), "Draw"));
}

#[test]
fn a_live_match_left_by_everyone_else_goes_back_to_warmup() {
    let (mut w, ids, now) = live_world(GameMode::Deathmatch, 2);
    w.handle(address_of(&w, ids[1]), ClientMessage::Bye, now);
    run(&mut w, now, now + 0.1);
    assert_eq!(w.phase, MatchPhase::Warmup);
}

#[test]
fn team_mode_has_no_friendly_fire_and_sums_team_scores() {
    let (mut w, ids, now) = live_world(GameMode::TeamDeathmatch, 3);
    let (red, blue, red2) = (ids[0], ids[1], ids[2]);
    assert_eq!(
        [red, blue, red2].map(|id| w.players[&id].team),
        [Team::Red, Team::Blue, Team::Red]
    );
    place(&mut w, red, 2.5, 4.5);
    place(&mut w, red2, 5.5, 4.5);
    arm(&mut w, red, Weapon::Pistol);
    shoot_at(&mut w, red, red2, BODY, now);
    assert_eq!(health(&w, red2), MAX_HEALTH, "a teammate is not hurt");
    assert!(events(&mut w, now)
        .iter()
        .all(|e| !matches!(e, Event::Hit { .. })));

    // Teammates out of the line of fire: they would stop the bullet.
    place(&mut w, red2, 10.5, 1.5);
    frag(&mut w, red, blue, now + 0.5);
    place(&mut w, red, 10.5, 1.5);
    let later = now + 0.5 + RESPAWN_DELAY as f64 + 0.2;
    run(&mut w, now + 0.5, later);
    frag(&mut w, red2, blue, later);
    let snap = w.snapshot(now + 4.0);
    assert_eq!(snap.team_score, (2, 0));
}

#[test]
fn team_rockets_do_not_splash_teammates_but_do_splash_their_owner() {
    let (mut w, ids, now) = live_world(GameMode::TeamDeathmatch, 3);
    let (red, red2) = (ids[0], ids[2]);
    place(&mut w, red, 6.0, 3.5);
    place(&mut w, red2, 6.2, 2.4);
    arm(&mut w, red, Weapon::Rocket);
    w.handle(
        address_of(&w, red),
        ClientMessage::Fire {
            view_ms: 0,
            yaw: 0.0,
            pitch: 0.0,
        },
        now,
    );
    run(&mut w, now, now + 0.3);
    assert_eq!(health(&w, red2), MAX_HEALTH);
    assert!(health(&w, red) < MAX_HEALTH);
}

#[test]
fn last_man_standing_ends_a_round_when_one_is_left() {
    let (mut w, ids, now) = live_world(GameMode::LastManStanding, 3);
    let (a, b, c) = (ids[0], ids[1], ids[2]);
    frag(&mut w, a, b, now);
    assert_eq!(w.players[&a].frags, 0, "kills are not the score here");
    run(&mut w, now, now + RESPAWN_DELAY as f64 + 0.5);
    assert!(!w.players[&b].alive, "one life per round");

    let t = now + RESPAWN_DELAY as f64 + 0.5;
    frag(&mut w, a, c, t);
    run(&mut w, t, t + 0.1);
    assert_eq!(w.players[&a].frags, 1, "a round won");
    assert!(announced(&events(&mut w, t + 0.1), "p0 wins round 1"));

    run(&mut w, t + 0.1, t + ROUND_PAUSE - 0.1);
    assert!(!w.players[&b].alive && !w.players[&c].alive);
    run(&mut w, t + ROUND_PAUSE - 0.1, t + ROUND_PAUSE + 0.2);
    assert!(
        w.players.values().all(|p| p.alive),
        "everyone back for round 2"
    );
    assert!(announced(&events(&mut w, t + ROUND_PAUSE + 0.2), "Round 2"));
}

#[test]
fn last_man_standing_ends_the_match_at_the_round_limit() {
    let mut cfg = config(GameMode::LastManStanding);
    cfg.frag_limit = 1;
    let (mut w, ids, now) = live_world_with(World::new(arena_with(Vec::new()), cfg), 2);
    frag(&mut w, ids[1], ids[0], now);
    run(&mut w, now, now + 0.1);
    assert_eq!(w.phase, MatchPhase::Ended);
    assert!(announced(
        &events(&mut w, now + 0.1),
        "p1 wins with 1 round"
    ));
}

#[test]
fn a_latecomer_waits_for_the_next_round() {
    let (mut w, _, now) = live_world(GameMode::LastManStanding, 2);
    let late = join(&mut w, 9, "late", now);
    assert!(!w.players[&late].alive);
    let (x, y) = (w.players[&late].x, w.players[&late].y);
    assert!(
        !w.map.maze.is_wall(x as i32, y as i32),
        "parked somewhere sensible"
    );
}
