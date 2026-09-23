use super::*;
use crate::game::Team;
use crate::protocol::{MAX_PLAYERS, PROTOCOL_VERSION};

#[test]
fn a_join_is_welcomed_with_the_protocol_the_mode_and_the_map() {
    let mut w = world(GameMode::TeamDeathmatch);
    let out = w.handle(
        addr(1),
        ClientMessage::Join {
            name: "alice".into(),
            skin: 3,
        },
        0.0,
    );
    let Some(Outgoing::To(
        to,
        ServerMessage::Welcome {
            protocol,
            id,
            mode,
            map,
        },
    )) = out.first()
    else {
        panic!("expected a WELCOME, got {out:?}");
    };
    assert_eq!(*to, addr(1));
    assert_eq!(
        (*protocol, *id, *mode),
        (PROTOCOL_VERSION, 1, GameMode::TeamDeathmatch)
    );
    assert_eq!(map.name, "arena");
    assert_eq!(w.players[&1].skin, 3);
    assert!(w.players[&1].alive, "a joiner spawns straight away");
}

#[test]
fn a_repeated_join_gets_the_same_id_instead_of_a_second_seat() {
    let mut w = world(GameMode::Deathmatch);
    let first = join(&mut w, 1, "alice", 0.0);
    let again = join(&mut w, 1, "alice", 0.3);
    assert_eq!(first, again);
    assert_eq!(w.player_count(), 1);
}

#[test]
fn ids_start_at_one_and_are_never_reused() {
    let mut w = world(GameMode::Deathmatch);
    assert_eq!(join(&mut w, 1, "a", 0.0), 1);
    assert_eq!(join(&mut w, 2, "b", 0.0), 2);
    w.handle(addr(2), ClientMessage::Bye, 0.1);
    assert_eq!(join(&mut w, 3, "c", 0.2), 3);
}

#[test]
fn the_seventeenth_player_is_told_the_server_is_full() {
    let mut w = world(GameMode::Deathmatch);
    for n in 0..MAX_PLAYERS as u16 {
        join(&mut w, n, &format!("p{n}"), 0.0);
    }
    let out = w.handle(
        addr(99),
        ClientMessage::Join {
            name: "late".into(),
            skin: 0,
        },
        0.0,
    );
    assert!(matches!(out.as_slice(), [Outgoing::To(to, ServerMessage::Full)] if *to == addr(99)));
    assert_eq!(w.player_count(), MAX_PLAYERS);
}

#[test]
fn a_taken_name_gets_a_number() {
    let mut w = world(GameMode::Deathmatch);
    let names: Vec<String> = (0..3)
        .map(|n| {
            let id = join(&mut w, n, "alice", 0.0);
            w.players[&id].name.clone()
        })
        .collect();
    assert_eq!(names, ["alice", "alice2", "alice3"]);
    // Case does not make a name different, and blank names get a default.
    let id = join(&mut w, 5, "ALICE", 0.0);
    assert_eq!(w.players[&id].name, "ALICE4");
    let id = join(&mut w, 6, "   ", 0.0);
    assert_eq!(w.players[&id].name, "player");
}

#[test]
fn joins_and_leaves_are_announced() {
    let mut w = world(GameMode::Deathmatch);
    join(&mut w, 1, "alice", 0.0);
    join(&mut w, 2, "bob", 0.0);
    w.handle(addr(2), ClientMessage::Bye, 0.1);
    let seen = events(&mut w, 0.2);
    assert!(announced(&seen, "alice joined"));
    assert!(announced(&seen, "bob left"));
    assert_eq!(w.player_count(), 1);
    let log = w.take_log();
    assert!(log.iter().any(|l| l.starts_with("join: alice")));
    assert!(log.iter().any(|l| l.starts_with("leave: bob")));
}

#[test]
fn team_mode_puts_each_joiner_on_the_smaller_team() {
    let mut w = world(GameMode::TeamDeathmatch);
    let teams: Vec<Team> = (0..4)
        .map(|n| {
            let id = join(&mut w, n, &format!("p{n}"), 0.0);
            w.players[&id].team
        })
        .collect();
    assert_eq!(teams, [Team::Red, Team::Blue, Team::Red, Team::Blue]);
    // Two reds leave: the next two joiners go red.
    w.handle(addr(0), ClientMessage::Bye, 0.1);
    w.handle(addr(2), ClientMessage::Bye, 0.1);
    let id = join(&mut w, 7, "late", 0.2);
    assert_eq!(w.players[&id].team, Team::Red);
    let id = join(&mut w, 8, "later", 0.2);
    assert_eq!(w.players[&id].team, Team::Red);

    let mut dm = world(GameMode::Deathmatch);
    let id = join(&mut dm, 1, "solo", 0.0);
    assert_eq!(dm.players[&id].team, Team::None);
}

#[test]
fn messages_from_strangers_are_ignored() {
    let mut w = world(GameMode::Deathmatch);
    join(&mut w, 1, "alice", 0.0);
    let out = w.handle(
        addr(9),
        ClientMessage::Fire {
            view_ms: 0,
            yaw: 0.0,
            pitch: 0.0,
        },
        0.1,
    );
    assert!(out.is_empty());
    let out = w.handle(addr(9), ClientMessage::Bye, 0.1);
    assert!(out.is_empty());
    assert_eq!(w.player_count(), 1);
}
