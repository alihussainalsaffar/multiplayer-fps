//! Lag compensation: hitscan against where the shooter saw everyone.

use super::*;
use crate::game::{Stance, MAX_HEALTH};
use crate::server::history::{History, MAX_REWIND};

/// Where the target was when the shooter's screen showed it, and where it
/// has gone since: out of that line of fire.
const SEEN: (f32, f32) = (6.5, 1.5);
const GONE: (f32, f32) = (6.5, 5.5);

fn ms(t: f64) -> u32 {
    (t * 1000.0) as u32
}

/// The shooter at (2.5, 1.5) with a pistol. The target stands at SEEN for
/// half a second of ticks, then moves to GONE for another `after` seconds.
/// Returns the world, both ids, when the target left SEEN, and the time now.
fn chase(after: f64) -> (World, u32, u32, f64, f64) {
    let (mut w, ids, start) = live_world(GameMode::Deathmatch, 2);
    let (shooter, target) = (ids[0], ids[1]);
    place(&mut w, shooter, 2.5, 1.5);
    place(&mut w, target, SEEN.0, SEEN.1);
    arm(&mut w, shooter, Weapon::Pistol);
    let left = start + 0.5;
    run(&mut w, start, left);
    place(&mut w, target, GONE.0, GONE.1);
    let now = left + after;
    run(&mut w, left, now);
    (w, shooter, target, left, now)
}

fn fire_at(w: &mut World, shooter: u32, at: (f32, f32), view_ms: u32, now: f64) {
    let (yaw, pitch) = aim(w, shooter, at, BODY);
    let from = address_of(w, shooter);
    w.handle(
        from,
        ClientMessage::Fire {
            yaw,
            pitch,
            view_ms,
        },
        now,
    );
}

#[test]
fn a_target_that_moved_away_is_still_hit_where_the_shooter_saw_it() {
    // The shooter's screen still showed the target at SEEN: 100 ms of lag.
    let (mut w, shooter, target, left, now) = chase(0.1);
    fire_at(&mut w, shooter, SEEN, ms(left - 0.02), now);
    assert_eq!(
        health(&w, target),
        MAX_HEALTH - Weapon::Pistol.spec().damage,
        "rewound to where it was on screen"
    );

    // Without a view time the shot is traced against the present: a miss.
    let (mut w, shooter, target, _, now) = chase(0.1);
    fire_at(&mut w, shooter, SEEN, 0, now);
    assert_eq!(health(&w, target), MAX_HEALTH);
    // And a view time after the move sees it gone too.
    let (mut w, shooter, target, _, now) = chase(0.1);
    fire_at(&mut w, shooter, SEEN, ms(now - 0.02), now);
    assert_eq!(health(&w, target), MAX_HEALTH);
}

#[test]
fn a_stale_view_is_clamped_to_the_longest_rewind() {
    // The target left SEEN 300 ms ago; the client claims a view from 400 ms
    // ago. Rewound only MAX_REWIND, the target is already at GONE.
    let (mut w, shooter, target, left, now) = chase(0.3);
    assert!(now - (left - 0.1) > MAX_REWIND);
    fire_at(&mut w, shooter, SEEN, ms(left - 0.1), now);
    assert_eq!(
        health(&w, target),
        MAX_HEALTH,
        "no rewind past {MAX_REWIND} s"
    );
    let (mut w, shooter, target, left, now) = chase(0.3);
    fire_at(&mut w, shooter, GONE, ms(left - 0.1), now);
    assert_eq!(
        health(&w, target),
        MAX_HEALTH - Weapon::Pistol.spec().damage,
        "hit where it was MAX_REWIND ago"
    );
}

#[test]
fn a_clamped_rewind_still_finds_where_the_target_was_then() {
    // Left SEEN 150 ms ago, the client claims a view a whole second old:
    // clamped to 200 ms back, when the target still stood at SEEN.
    let (mut w, shooter, target, left, now) = chase(0.15);
    fire_at(&mut w, shooter, SEEN, ms(left - 1.0).max(1), now);
    assert_eq!(
        health(&w, target),
        MAX_HEALTH - Weapon::Pistol.spec().damage
    );
}

#[test]
fn a_view_from_the_future_is_the_present() {
    let (mut w, shooter, target, _, now) = chase(0.1);
    // Moved again, just now, with no tick since: only the live world knows.
    place(&mut w, target, 9.5, 1.5);
    fire_at(&mut w, shooter, (9.5, 1.5), ms(now + 5.0), now);
    assert_eq!(
        health(&w, target),
        MAX_HEALTH - Weapon::Pistol.spec().damage
    );
}

#[test]
fn rockets_are_never_rewound() {
    let (mut w, shooter, target, left, now) = chase(0.1);
    arm(&mut w, shooter, Weapon::Rocket);
    fire_at(&mut w, shooter, SEEN, ms(left - 0.02), now);
    run(&mut w, now, now + 1.0);
    // It flew down the empty lane where the target used to be.
    assert_eq!(health(&w, target), MAX_HEALTH);
}

#[test]
fn history_interpolates_between_ticks_and_keeps_the_pose() {
    let mut history = History::new();
    let pose = |x: f32, stance| crate::game::trace::Target {
        stance,
        lift: 0.0,
        ..crate::game::trace::Target::standing(7, x, 1.5)
    };
    history.record(1.0, [pose(2.0, Stance::Stand)].into_iter());
    history.record(1.1, [pose(3.0, Stance::Prone)].into_iter());
    history.record(1.2, [pose(4.0, Stance::Prone)].into_iter());

    let mut targets = vec![pose(9.0, Stance::Stand)];
    history.rewind(1.025, &mut targets);
    assert!((targets[0].x - 2.25).abs() < 1e-4, "{}", targets[0].x);
    assert_eq!(targets[0].stance, Stance::Stand);

    let mut targets = vec![pose(9.0, Stance::Stand)];
    history.rewind(1.09, &mut targets);
    assert_eq!(targets[0].stance, Stance::Prone, "the nearer tick's stance");

    // Not in the history at that time (dead, or not yet joined): not there
    // to be hit.
    let mut targets = vec![crate::game::trace::Target::standing(8, 5.0, 1.5)];
    history.rewind(1.05, &mut targets);
    assert!(targets.is_empty());

    // At or after the newest tick: the present stands.
    let mut targets = vec![pose(9.0, Stance::Stand)];
    history.rewind(1.2, &mut targets);
    assert_eq!(targets[0].x, 9.0);
}

#[test]
fn history_keeps_about_a_second() {
    let mut history = History::new();
    let mut t = 0.0;
    for n in 0..200 {
        t = n as f64 * STEP;
        let x = n as f32;
        history.record(
            t,
            [crate::game::trace::Target::standing(1, x, 1.5)].into_iter(),
        );
    }
    // A second back is still there...
    let mut targets = vec![crate::game::trace::Target::standing(1, 0.0, 1.5)];
    history.rewind(t - 1.0, &mut targets);
    assert!((targets[0].x - 139.0).abs() < 0.01, "{}", targets[0].x);
    // ...and older than the ring holds is its oldest tick.
    let mut targets = vec![crate::game::trace::Target::standing(1, 0.0, 1.5)];
    history.rewind(0.0, &mut targets);
    let frames = crate::server::history::HISTORY_FRAMES as f32;
    assert!(
        (targets[0].x - (200.0 - frames)).abs() < 0.01,
        "{}",
        targets[0].x
    );
}

#[test]
fn history_turns_the_short_way_round() {
    let mut history = History::new();
    let facing = |yaw: f32| crate::game::trace::Target {
        yaw,
        ..crate::game::trace::Target::standing(7, 2.0, 1.5)
    };
    history.record(1.0, [facing(3.0)].into_iter());
    history.record(1.1, [facing(-3.0)].into_iter());
    history.record(1.2, [facing(-3.0)].into_iter());
    let mut targets = vec![facing(0.0)];
    history.rewind(1.05, &mut targets);
    // Half way from 3.0 to -3.0 across PI, not back through 0.
    let yaw = targets[0].yaw.rem_euclid(std::f32::consts::TAU);
    assert!((yaw - std::f32::consts::PI).abs() < 1e-3, "{yaw}");
}
