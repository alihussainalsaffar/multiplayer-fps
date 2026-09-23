use super::*;

fn pos(seq: u32, x: f32, y: f32) -> ClientMessage {
    ClientMessage::Input {
        stance: crate::game::Stance::Stand,
        lift: 0.0,
        aim: false,
        seq,
        x,
        y,
        yaw: 0.5,
        pitch: 0.1,
    }
}

/// One player standing at (3.5, 1.5), last moved at t = 1.
fn walker() -> (World, u32) {
    let mut w = world(GameMode::Deathmatch);
    let id = join(&mut w, 1, "walker", 0.0);
    place(&mut w, id, 3.5, 1.5);
    w.players.get_mut(&id).unwrap().moved_at = 1.0;
    (w, id)
}

fn at(w: &World, id: u32) -> (f32, f32) {
    (w.players[&id].x, w.players[&id].y)
}

#[test]
fn a_normal_step_is_accepted_with_its_aim() {
    let (mut w, id) = walker();
    w.handle(addr(1), pos(1, 3.6, 1.5), 1.05);
    assert_eq!(at(&w, id), (3.6, 1.5));
    assert_eq!((w.players[&id].yaw, w.players[&id].pitch), (0.5, 0.1));
}

#[test]
fn a_late_pos_with_an_old_sequence_number_is_ignored() {
    let (mut w, id) = walker();
    w.handle(addr(1), pos(5, 3.6, 1.5), 1.05);
    // Seq 4 was sent earlier and arrived late: it must not drag us back.
    w.handle(addr(1), pos(4, 3.5, 1.5), 1.10);
    assert_eq!(at(&w, id), (3.6, 1.5));
    // A duplicate of the newest is no newer either.
    w.handle(addr(1), pos(5, 3.7, 1.5), 1.15);
    assert_eq!(at(&w, id), (3.6, 1.5));
    w.handle(addr(1), pos(6, 3.7, 1.5), 1.15);
    assert_eq!(at(&w, id), (3.7, 1.5));
}

#[test]
fn a_teleport_is_refused_but_the_same_distance_over_time_is_fine() {
    let (mut w, id) = walker();
    w.handle(addr(1), pos(1, 10.5, 1.5), 1.05);
    assert_eq!(at(&w, id), (3.5, 1.5), "7 tiles in 50 ms is a teleport");
    w.handle(addr(1), pos(2, 10.5, 1.5), 3.5);
    assert_eq!(at(&w, id), (10.5, 1.5), "7 tiles in 2.5 s is a walk");
}

#[test]
fn a_position_in_or_against_a_wall_is_refused() {
    let (mut w, id) = walker();
    // (7, 3) is the pillar.
    place(&mut w, id, 6.5, 3.5);
    w.handle(addr(1), pos(1, 7.2, 3.5), 2.0);
    assert_eq!(at(&w, id), (6.5, 3.5));
    // Overlapping the border wall with the body is refused too.
    place(&mut w, id, 1.5, 1.5);
    w.handle(addr(1), pos(2, 1.1, 1.5), 3.0);
    assert_eq!(at(&w, id), (1.5, 1.5));
}

#[test]
fn the_dead_do_not_move() {
    let (mut w, id) = walker();
    w.players.get_mut(&id).unwrap().alive = false;
    w.handle(addr(1), pos(1, 3.6, 1.5), 1.05);
    assert_eq!(at(&w, id), (3.5, 1.5));
}

#[test]
fn pitch_is_clamped() {
    let (mut w, id) = walker();
    let message = ClientMessage::Input {
        stance: crate::game::Stance::Stand,
        lift: 0.0,
        aim: false,
        seq: 1,
        x: 3.5,
        y: 1.5,
        yaw: 0.0,
        pitch: 3.0,
    };
    w.handle(addr(1), message, 1.05);
    assert_eq!(w.players[&id].pitch, crate::server::MAX_PITCH);
}

fn pos_in(seq: u32, x: f32, y: f32, stance: crate::game::Stance) -> ClientMessage {
    ClientMessage::Input {
        stance,
        lift: 0.0,
        aim: false,
        seq,
        x,
        y,
        yaw: 0.0,
        pitch: 0.0,
    }
}

#[test]
fn a_prone_crawl_cannot_cover_ground_at_a_run() {
    use crate::game::Stance;
    // Prone for a good while already, then 1.5 tiles in half a second.
    let (mut w, id) = walker();
    w.handle(addr(1), pos_in(1, 3.5, 1.5, Stance::Prone), 0.5);
    w.handle(addr(1), pos_in(2, 3.5, 1.5, Stance::Prone), 1.0);
    w.handle(addr(1), pos_in(3, 5.0, 1.5, Stance::Prone), 1.5);
    assert_eq!(at(&w, id), (3.5, 1.5), "too fast for a crawl");
    // At a crawl's pace it is fine.
    w.handle(addr(1), pos_in(4, 3.9, 1.5, Stance::Prone), 2.0);
    assert_eq!(at(&w, id), (3.9, 1.5));

    // The same 1.5 tiles standing up is a walk.
    let (mut w, id) = walker();
    w.handle(addr(1), pos_in(1, 3.5, 1.5, Stance::Stand), 1.0);
    w.handle(addr(1), pos_in(2, 5.0, 1.5, Stance::Stand), 1.5);
    assert_eq!(at(&w, id), (5.0, 1.5));
}

#[test]
fn just_after_going_prone_the_old_speed_still_counts() {
    use crate::game::Stance;
    // Running, then down: the step that spans the change is allowed the
    // faster stance for a moment, so an honest player is not pulled back.
    let (mut w, id) = walker();
    w.handle(addr(1), pos_in(1, 3.5, 1.5, Stance::Stand), 1.0);
    w.handle(addr(1), pos_in(2, 3.5, 1.5, Stance::Prone), 1.05);
    w.handle(addr(1), pos_in(3, 4.7, 1.5, Stance::Prone), 1.3);
    assert_eq!(at(&w, id), (4.7, 1.5));

    // Long after the change it is a crawl again.
    let (mut w, id) = walker();
    w.handle(addr(1), pos_in(1, 3.5, 1.5, Stance::Prone), 0.5);
    w.handle(addr(1), pos_in(2, 3.5, 1.5, Stance::Prone), 1.05);
    w.handle(addr(1), pos_in(3, 4.7, 1.5, Stance::Prone), 1.3);
    assert_eq!(at(&w, id), (3.5, 1.5));
}

#[test]
fn nobody_walks_into_another_player_but_nobody_gets_stuck_either() {
    let (mut w, id) = walker();
    let other = join(&mut w, 2, "other", 0.0);
    place(&mut w, other, 4.5, 1.5);
    // Up to arm's length is fine...
    w.handle(addr(1), pos(1, 4.0, 1.5), 1.2);
    assert_eq!(at(&w, id), (4.0, 1.5));
    // ...into their body is not.
    w.handle(addr(1), pos(2, 4.2, 1.5), 1.3);
    assert_eq!(at(&w, id), (4.0, 1.5));
    // Around them is.
    w.handle(addr(1), pos(3, 4.1, 2.1), 1.5);
    assert_eq!(at(&w, id), (4.1, 2.1));

    // Already overlapping (spawned on top, say): free to move, apart or not.
    place(&mut w, id, 4.4, 1.5);
    w.handle(addr(1), pos(4, 4.3, 1.5), 1.7);
    assert_eq!(at(&w, id), (4.3, 1.5));
    w.handle(addr(1), pos(5, 3.8, 1.5), 1.9);
    assert_eq!(at(&w, id), (3.8, 1.5));

    // The dead are no obstacle.
    w.players.get_mut(&other).unwrap().alive = false;
    w.handle(addr(1), pos(6, 4.4, 1.5), 2.2);
    assert_eq!(at(&w, id), (4.4, 1.5));
}
