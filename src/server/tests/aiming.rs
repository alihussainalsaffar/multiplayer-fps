//! Aiming down the sights: the server times the aim-in and only then grants
//! the tighter spread, and says so in the shot so every client draws it.

use super::*;
use crate::protocol::FLAG_AIMING;

fn aim_msg(w: &World, id: u32, seq: u32, aim: bool) -> ClientMessage {
    let p = &w.players[&id];
    ClientMessage::Input {
        seq,
        x: p.x,
        y: p.y,
        yaw: p.yaw,
        pitch: p.pitch,
        stance: crate::game::Stance::Stand,
        lift: 0.0,
        aim,
        gait: crate::game::Gait::Run,
        mount: false,
    }
}

/// Two players across the room, the first holding an SMG.
fn duel() -> (World, u32, u32, f64) {
    let (mut w, ids, now) = live_world(GameMode::Deathmatch, 2);
    place(&mut w, ids[0], 2.5, 1.5);
    place(&mut w, ids[1], 11.5, 1.5);
    arm(&mut w, ids[0], Weapon::Smg);
    (w, ids[0], ids[1], now)
}

#[test]
fn the_sights_count_only_once_the_aim_in_time_has_passed() {
    let (mut w, shooter, victim, now) = duel();
    let from = address_of(&w, shooter);
    let msg = aim_msg(&w, shooter, 1, true);
    w.handle(from, msg, now);
    // Straight away: still hip fire.
    let early = shots(&shoot_at(&mut w, shooter, victim, BODY, now + 0.01));
    assert_eq!(early.len(), 1);
    assert!(!early[0].aimed, "aimed before the sights were up");
    // After the SMG's aim-in time: aimed.
    let later = now + Weapon::Smg.spec().ads_time as f64 + 0.05;
    let aimed = shots(&shoot_at(&mut w, shooter, victim, BODY, later));
    assert_eq!(aimed.len(), 1);
    assert!(aimed[0].aimed);
}

#[test]
fn letting_go_or_reloading_drops_the_sights() {
    let (mut w, shooter, victim, now) = duel();
    let from = address_of(&w, shooter);
    let msg = aim_msg(&w, shooter, 1, true);
    w.handle(from, msg, now);
    let t = now + 1.0;
    assert!(w.players[&shooter].aimed(t));
    let msg = aim_msg(&w, shooter, 2, false);
    w.handle(from, msg, t);
    let out = shoot_at(&mut w, shooter, victim, BODY, t + 0.2);
    assert!(!shots(&out)[0].aimed, "no longer aiming");

    let msg = aim_msg(&w, shooter, 3, true);
    w.handle(from, msg, t + 0.3);
    w.players.get_mut(&shooter).unwrap().reload_done = Some(t + 5.0);
    assert!(!w.players[&shooter].aimed(t + 2.0), "reloading");
}

#[test]
fn a_new_weapon_has_to_be_brought_up_before_it_counts_as_aimed() {
    let (mut w, shooter, _, now) = duel();
    let from = address_of(&w, shooter);
    let msg = aim_msg(&w, shooter, 1, true);
    w.handle(from, msg, now);
    // The weapon came up just now: the aim-in is timed from there.
    let raised = now + 2.0;
    w.players.get_mut(&shooter).unwrap().raised_at = raised;
    assert!(!w.players[&shooter].aimed(raised + 0.05));
    assert!(w.players[&shooter].aimed(raised + 0.3));
}

#[test]
fn everyone_sees_who_is_aiming_and_death_clears_it() {
    let (mut w, shooter, _, now) = duel();
    let from = address_of(&w, shooter);
    let msg = aim_msg(&w, shooter, 1, true);
    w.handle(from, msg, now);
    let snap = w.snapshot(now);
    let me = snap.players.iter().find(|p| p.id == shooter).unwrap();
    assert!(me.flags & FLAG_AIMING != 0);
    w.respawn(shooter, now + 1.0);
    let snap = w.snapshot(now + 1.0);
    let me = snap.players.iter().find(|p| p.id == shooter).unwrap();
    assert_eq!(me.flags & FLAG_AIMING, 0, "a new life starts at the hip");
}

#[test]
fn bots_raise_their_sights_for_a_fight_at_range() {
    let mut w = world(GameMode::Deathmatch);
    w.add_bots(1, 0.0);
    let human = join(&mut w, 1, "far", 0.0);
    run(&mut w, 0.0, COUNTDOWN + 0.1);
    unprotect(&mut w);
    let bot = *w.players.keys().find(|id| **id != human).unwrap();
    place(&mut w, bot, 1.5, 1.5);
    place(&mut w, human, 12.5, 1.5);
    arm(&mut w, bot, Weapon::Railgun);
    let start = COUNTDOWN + 0.1;
    let mut aimed = false;
    let mut t = start;
    while t < start + 3.0 && !aimed {
        t += STEP;
        place(&mut w, human, 12.5, 1.5);
        w.tick(t);
        aimed |= w.players[&bot].aiming;
    }
    assert!(aimed, "a bot fighting across the room never aimed");
}
