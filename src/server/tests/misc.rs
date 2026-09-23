//! Events, chat, ping, timeouts and the snapshot rate.

use super::*;
use crate::server::{CHAT_MAX_CHARS, CLIENT_TIMEOUT, EVENT_CAP, EVENT_WINDOW, SNAPSHOT_INTERVAL};

fn chat(w: &mut World, n: u16, text: &str, now: f64) {
    w.handle(
        addr(n),
        ClientMessage::Chat {
            team: false,
            text: text.into(),
        },
        now,
    );
}

fn chats(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Chat { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn events_ride_in_every_snapshot_for_half_a_second_then_drop_out() {
    let mut w = world(GameMode::Deathmatch);
    join(&mut w, 1, "alice", 0.0);
    chat(&mut w, 1, "hello", 10.0);
    let first = w.snapshot(10.0).events;
    let again = w.snapshot(10.0 + EVENT_WINDOW - 0.05).events;
    let id = first
        .iter()
        .find(|e| matches!(e.event, Event::Chat { .. }))
        .unwrap()
        .id;
    assert!(again.iter().any(|e| e.id == id), "resent with the same id");
    let gone = w.snapshot(10.0 + EVENT_WINDOW + 0.05).events;
    assert!(gone.iter().all(|e| e.id != id));
}

#[test]
fn event_ids_increase_and_a_snapshot_carries_at_most_the_newest_few() {
    let mut w = world(GameMode::Deathmatch);
    for n in 0..16 {
        join(&mut w, n, &format!("p{n}"), 0.0);
        w.handle(addr(n), ClientMessage::Bye, 0.0);
    }
    let events = w.snapshot(0.1).events;
    assert_eq!(events.len(), EVENT_CAP);
    assert!(events.windows(2).all(|pair| pair[0].id < pair[1].id));
    assert!(
        matches!(&events.last().unwrap().event, Event::Announce { text } if text == "p15 left")
    );
}

#[test]
fn chat_is_trimmed_capped_and_rate_limited() {
    let mut w = world(GameMode::Deathmatch);
    let id = join(&mut w, 1, "alice", 0.0);
    chat(&mut w, 1, "   gg  ", 1.0);
    chat(&mut w, 1, "spam", 1.2);
    let seen = events(&mut w, 1.2);
    assert_eq!(chats(&seen), ["gg"], "trimmed, and the spam was dropped");
    assert!(seen
        .iter()
        .all(|e| !matches!(e, Event::Chat { player, .. } if *player != id)));

    // Blank lines say nothing; long ones are cut.
    chat(&mut w, 1, "   ", 1.6);
    chat(&mut w, 1, &"x".repeat(300), 1.7);
    assert_eq!(chats(&events(&mut w, 1.7)), ["x".repeat(CHAT_MAX_CHARS)]);
}

#[test]
fn a_ping_is_answered_at_once_and_its_rtt_is_shown() {
    let mut w = world(GameMode::Deathmatch);
    let id = join(&mut w, 1, "alice", 0.0);
    let out = w.handle(
        addr(1),
        ClientMessage::Ping {
            stamp: 777,
            rtt: 42,
        },
        0.5,
    );
    assert!(
        matches!(out.as_slice(), [Outgoing::To(to, ServerMessage::Pong { stamp: 777 })] if *to == addr(1))
    );
    let snap = w.snapshot(0.5);
    assert_eq!(snap.players.iter().find(|p| p.id == id).unwrap().ping, 42);
}

#[test]
fn a_silent_client_times_out_and_bots_never_do() {
    let mut w = world(GameMode::Deathmatch);
    join(&mut w, 1, "quiet", 0.0);
    let talker = join(&mut w, 2, "talker", 0.0);
    w.add_bots(1, 0.0);
    let mut t = 0.0;
    while t < CLIENT_TIMEOUT + 0.5 {
        t += STEP;
        // Only the talker keeps sending.
        w.handle(addr(2), ClientMessage::Ping { stamp: 1, rtt: 0 }, t);
        w.tick(t);
    }
    let names: Vec<&str> = w.players.values().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["talker", "BOT-Hunter"]);
    assert!(w.players.contains_key(&talker));
    assert!(announced(&events(&mut w, t), "quiet timed out"));
}

#[test]
fn snapshots_go_out_thirty_times_a_second() {
    let mut w = world(GameMode::Deathmatch);
    join(&mut w, 1, "alice", 0.0);
    let out = run(&mut w, 0.0, 2.0);
    let count = out
        .iter()
        .filter(|o| matches!(o, Outgoing::Broadcast(ServerMessage::Snapshot(_))))
        .count();
    let expected = (2.0 / SNAPSHOT_INTERVAL) as usize;
    assert!(
        (expected - 1..=expected + 1).contains(&count),
        "{count} snapshots in 2 s"
    );
}

#[test]
fn nothing_is_broadcast_to_an_empty_server() {
    let mut w = world(GameMode::Deathmatch);
    w.add_bots(3, 0.0);
    let out = run(&mut w, 0.0, 1.0);
    assert!(out
        .iter()
        .all(|o| !matches!(o, Outgoing::Broadcast(ServerMessage::Snapshot(_)))));
}

#[test]
fn team_chat_is_team_only_in_team_modes_and_logged_by_channel() {
    let say = |mode: GameMode| {
        let mut w = world(mode);
        join(&mut w, 1, "alice", 0.0);
        w.take_log();
        w.handle(
            addr(1),
            ClientMessage::Chat {
                team: true,
                text: "push mid".into(),
            },
            1.0,
        );
        let team = events(&mut w, 1.0).iter().find_map(|e| match e {
            Event::Chat { team, .. } => Some(*team),
            _ => None,
        });
        (team, w.take_log())
    };
    let (team, log) = say(GameMode::Deathmatch);
    assert_eq!(team, Some(false), "no teams, so everyone hears it");
    assert!(log.iter().any(|l| l == "chat: alice: push mid"), "{log:?}");

    let (team, log) = say(GameMode::TeamDeathmatch);
    assert_eq!(team, Some(true));
    assert!(
        log.iter().any(|l| l == "chat (team red): alice: push mid"),
        "{log:?}"
    );
}
