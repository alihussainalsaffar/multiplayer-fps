use super::*;
use crate::game::movement::collides;
use crate::protocol::{FLAG_BOT, MAX_PLAYERS};

#[test]
fn bots_are_players_flagged_as_bots_and_leave_a_seat_for_a_human() {
    let mut w = world(GameMode::TeamDeathmatch);
    assert_eq!(w.add_bots(40, 0.0), MAX_PLAYERS - 1);
    join(&mut w, 1, "human", 0.0);
    let snap = w.snapshot(0.0);
    assert_eq!(snap.players.len(), MAX_PLAYERS);
    let bots = snap
        .players
        .iter()
        .filter(|p| p.flags & FLAG_BOT != 0)
        .count();
    assert_eq!(bots, MAX_PLAYERS - 1);
    // Balanced like humans: 8 against 8.
    let red = snap
        .players
        .iter()
        .filter(|p| p.team == crate::game::Team::Red)
        .count();
    assert_eq!(red, MAX_PLAYERS / 2);
}

#[test]
fn a_bot_hunts_a_human_and_shoots_through_the_same_door() {
    let mut cfg = config(GameMode::Deathmatch);
    cfg.bot_skill = BotSkill::Hard;
    let mut w = World::new(arena_with(Vec::new()), cfg);
    let human = join(&mut w, 1, "human", 0.0);
    w.add_bots(1, 0.0);
    let bot = w.players.values().find(|p| p.is_bot()).unwrap().id;

    let mut out = Vec::new();
    let mut t = 0.0;
    while t < 20.0 {
        // The human stands in the middle of the room and never shoots back.
        if w.players[&human].alive {
            place(&mut w, human, 4.5, 2.5);
        }
        out.extend(run(&mut w, t, t + 0.5));
        t += 0.5;
        // A bot never walks into a wall.
        let p = &w.players[&bot];
        assert!(!collides(&w.map.maze, p.x, p.y), "bot at {} {}", p.x, p.y);
    }
    let fired = shots(&out).into_iter().filter(|s| s.shooter == bot).count();
    assert!(fired > 0, "the bot never fired");
    let landed = events_in(&out)
        .into_iter()
        .filter(|e| matches!(e, Event::Hit { shooter, victim, .. } if *shooter == bot && *victim == human))
        .count();
    assert!(landed > 0, "the bot never hit a standing target");
}

#[test]
fn bots_fight_each_other_and_the_match_goes_live() {
    let mut w = World::new(Map::generated(1), config(GameMode::Deathmatch));
    w.add_bots(4, 0.0);
    run(&mut w, 0.0, 60.0);
    assert_eq!(w.phase, MatchPhase::Live);
    let kills = w
        .take_log()
        .iter()
        .filter(|l| l.starts_with("kill:"))
        .count();
    assert!(kills > 0, "four bots in a minute and nobody died");
}
