//! The melee strike and the weapon mount, as the server judges them.

use super::*;
use crate::game::mount::{MELEE_COOLDOWN, MELEE_DAMAGE};
use crate::game::{Gait, Stance, Team, MAX_HEALTH};

fn strike(w: &mut World, id: u32, yaw: f32, now: f64) -> Vec<Outgoing> {
    let from = address_of(w, id);
    w.handle(from, ClientMessage::Melee { yaw, pitch: 0.0 }, now)
}

/// Two players a step apart in the open, the second facing `victim_yaw`.
fn close_pair(victim_yaw: f32) -> (World, u32, u32, f64) {
    let (mut w, ids, now) = live_world(GameMode::Deathmatch, 2);
    place(&mut w, ids[0], 3.5, 2.5);
    place(&mut w, ids[1], 4.5, 2.5);
    w.players.get_mut(&ids[1]).unwrap().yaw = victim_yaw;
    (w, ids[0], ids[1], now)
}

#[test]
fn a_strike_from_the_front_hurts_and_one_from_behind_kills() {
    // Facing the attacker: a front strike.
    let (mut w, a, b, now) = close_pair(std::f32::consts::PI);
    strike(&mut w, a, 0.0, now);
    assert_eq!(health(&w, b), MAX_HEALTH - MELEE_DAMAGE);
    assert!(events(&mut w, now).iter().any(|e| matches!(e, Event::Swing { player } if *player == a)));

    // Facing away: over at once, and it is a melee kill.
    let (mut w, a, b, now) = close_pair(0.0);
    strike(&mut w, a, 0.0, now);
    assert!(!w.players[&b].alive);
    assert!(events(&mut w, now)
        .iter()
        .any(|e| matches!(e, Event::Kill { killer, melee: true, .. } if *killer == a)));
}

#[test]
fn strikes_have_a_cooldown_and_a_short_reach() {
    let (mut w, a, b, now) = close_pair(std::f32::consts::PI);
    strike(&mut w, a, 0.0, now);
    strike(&mut w, a, 0.0, now + 0.1);
    assert_eq!(health(&w, b), MAX_HEALTH - MELEE_DAMAGE, "struck twice inside the cooldown");
    strike(&mut w, a, 0.0, now + MELEE_COOLDOWN as f64 + 0.05);
    assert!(!w.players[&b].alive, "two front strikes put a player down");

    // Out of reach.
    let (mut w, a, b, now) = close_pair(0.0);
    place(&mut w, b, 6.5, 2.5);
    strike(&mut w, a, 0.0, now);
    assert_eq!(health(&w, b), MAX_HEALTH);
    // Swinging the wrong way.
    let (mut w, a, b, now) = close_pair(0.0);
    strike(&mut w, a, std::f32::consts::PI, now);
    assert_eq!(health(&w, b), MAX_HEALTH);
    // (Through a wall cannot happen at all: a wall is a whole tile thick, so
    // two bodies either side of one are always out of reach.)
}

#[test]
fn teammates_are_never_struck() {
    let (mut w, ids, now) = live_world(GameMode::TeamDeathmatch, 4);
    let a = ids[0];
    let mate = *ids.iter().skip(1).find(|id| w.players[id].team == w.players[&a].team).unwrap();
    assert_ne!(w.players[&a].team, Team::None);
    place(&mut w, a, 3.5, 2.5);
    place(&mut w, mate, 4.5, 2.5);
    strike(&mut w, a, 0.0, now);
    assert_eq!(health(&w, mate), MAX_HEALTH);
}

fn pos(w: &World, id: u32, seq: u32, mount: bool) -> ClientMessage {
    let p = &w.players[&id];
    ClientMessage::Input {
        seq,
        x: p.x,
        y: p.y,
        yaw: p.yaw,
        pitch: 0.0,
        stance: Stance::Stand,
        lift: 0.0,
        aim: true,
        gait: Gait::Run,
        mount,
    }
}

#[test]
fn a_mount_counts_only_at_a_real_edge_and_tightens_the_shot() {
    // A doorway: the wall column at x = 5 has a gap at y = 2.
    let maze = crate::maze::Maze::decode("##########|#....#...#|#........#|#....#...#|##########").unwrap();
    let map = Map::from_maze("doorway", maze, Theme::Classic);
    let (mut w, ids, now) = live_world_with(World::new(map, config(GameMode::Deathmatch)), 2);
    let (a, b) = (ids[0], ids[1]);
    let from = address_of(&w, a);
    arm(&mut w, a, Weapon::Smg);
    place(&mut w, b, 8.5, 2.5);

    // In the doorway, against the column's edge, looking down the corridor.
    place(&mut w, a, 5.5, 2.4);
    w.players.get_mut(&a).unwrap().yaw = 0.0;
    let msg = pos(&w, a, 1, true);
    w.handle(from, msg, now);
    assert!(w.players[&a].mounted, "a real edge");
    // Sights fully up, braced: the shot says so.
    let later = now + 1.0;
    let msg = pos(&w, a, 2, true);
    w.handle(from, msg, later);
    let shot = shots(&shoot_at(&mut w, a, b, BODY, later + 0.01));
    assert!(shot[0].aimed && shot[0].mounted, "{:?}", shot[0]);

    // In the open room, the same claim is refused.
    place(&mut w, a, 2.5, 2.0);
    let msg = pos(&w, a, 3, true);
    w.handle(from, msg, later + 0.5);
    assert!(!w.players[&a].mounted, "mounted on thin air");
}
