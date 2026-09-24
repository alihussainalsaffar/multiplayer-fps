//! Bots as a team: spread over the map, roles, no dogpiling, gaits.

use super::*;
use crate::bot::Bot;
use crate::game::arena::{arena_map, ArenaSize};
use crate::game::{PickupKind, Team, Theme};
use crate::server::player::Player;

/// What a stretch of bot-only play looked like.
#[derive(Debug, Default)]
struct Stats {
    /// Mean distance between two living teammates (any two bots in DM),
    /// over every sample.
    mean_pair: f32,
    /// The lowest per-sample mean.
    worst_pair: f32,
    /// Share of samples where a whole team (3+ alive) stood within
    /// `HUDDLE` tiles of its centroid.
    huddled: f32,
    kills_per_minute: f32,
    /// Bot ticks spent at each gait: walk, run, sprint, slide.
    gaits: [usize; 4],
    /// Slides begun, and ones begun other than straight out of a sprint.
    slides: usize,
    bad_slides: usize,
    /// Bot moves longer than their gait and stance allow, with none of the
    /// server's slack for bunched packets.
    too_fast: usize,
    /// Bot ticks spent sprinting while fighting someone.
    sprint_in_fight: usize,
    refused_moves: u32,
    refused_gaits: u32,
}

const HUDDLE: f32 = 3.0;

fn simulate(map: Map, mode: GameMode, bots: usize, seconds: f64, seed: u64) -> Stats {
    simulate_from(map, mode, bots, 1.0, seconds, seed)
}

/// Bot-only play for `seconds` of a live match; spacing is sampled from
/// `settle` seconds in, kills and moves counted throughout.
fn simulate_from(
    map: Map,
    mode: GameMode,
    bots: usize,
    settle: f64,
    seconds: f64,
    seed: u64,
) -> Stats {
    let mut cfg = config(mode);
    cfg.frag_limit = 0;
    cfg.time_limit = 3600.0;
    cfg.seed = seed;
    let mut w = World::new(map, cfg);
    w.add_bots(bots, 0.0);
    let (mut sum, mut samples, mut worst, mut huddles, mut team_samples) =
        (0.0, 0usize, f32::MAX, 0usize, 0usize);
    let mut kills = 0;
    let (mut gaits, mut slides, mut bad_slides, mut too_fast) = ([0; 4], 0, 0, 0);
    let mut sprint_in_fight = 0;
    let mut before: Vec<(u32, f32, f32, crate::game::Gait)> = Vec::new();
    let mut t = 0.0;
    let mut next_sample = COUNTDOWN + settle;
    let end = COUNTDOWN + seconds;
    while t < end {
        t += STEP;
        before.clear();
        before.extend(
            w.players
                .values()
                .filter(|p| p.alive && p.is_bot())
                .map(|p| (p.id, p.x, p.y, p.gait)),
        );
        let phase = w.phase;
        w.tick(t);
        for &(id, x, y, gait) in &before {
            let p = &w.players[&id];
            // A new phase puts everyone back on a spawn point.
            if !p.alive || w.phase != phase {
                continue;
            }
            gaits[p.gait.code() as usize] += 1;
            let fighting = p.bot.as_ref().is_some_and(|b| b.engaged().is_some());
            sprint_in_fight += (fighting && p.gait == crate::game::Gait::Sprint) as usize;
            if p.gait == crate::game::Gait::Slide && gait != crate::game::Gait::Slide {
                slides += 1;
                bad_slides += (gait != crate::game::Gait::Sprint) as usize;
            }
            let moved = (p.x - x).hypot(p.y - y);
            let limit = crate::game::MOVE_SPEED * p.speed_allowance(t) * STEP as f32;
            if moved < 1.0 && moved > limit + 1e-3 {
                too_fast += 1;
            }
        }
        kills += w
            .take_log()
            .iter()
            .filter(|l| l.starts_with("kill:") && t > COUNTDOWN)
            .count();
        if t < next_sample {
            continue;
        }
        next_sample += 0.25;
        let teams: &[Team] = if mode.has_teams() {
            &[Team::Red, Team::Blue]
        } else {
            &[Team::None]
        };
        let (mut tick_sum, mut tick_pairs) = (0.0, 0);
        for &team in teams {
            let at: Vec<(f32, f32)> = w
                .players
                .values()
                .filter(|p| p.alive && p.team == team)
                .map(|p| (p.x, p.y))
                .collect();
            for i in 0..at.len() {
                for j in i + 1..at.len() {
                    tick_sum += (at[i].0 - at[j].0).hypot(at[i].1 - at[j].1);
                    tick_pairs += 1;
                }
            }
            if at.len() >= 3 {
                team_samples += 1;
                let n = at.len() as f32;
                let c = (
                    at.iter().map(|a| a.0).sum::<f32>() / n,
                    at.iter().map(|a| a.1).sum::<f32>() / n,
                );
                if at.iter().all(|a| (a.0 - c.0).hypot(a.1 - c.1) <= HUDDLE) {
                    huddles += 1;
                }
            }
        }
        if tick_pairs > 0 {
            let mean = tick_sum / tick_pairs as f32;
            sum += mean;
            samples += 1;
            worst = worst.min(mean);
        }
    }
    Stats {
        mean_pair: sum / samples.max(1) as f32,
        worst_pair: if samples == 0 { 0.0 } else { worst },
        huddled: huddles as f32 / team_samples.max(1) as f32,
        kills_per_minute: kills as f32 / (seconds as f32 / 60.0),
        gaits,
        slides,
        bad_slides,
        too_fast,
        sprint_in_fight,
        refused_moves: w.bot_scratch.refused_moves(),
        refused_gaits: w.bot_scratch.refused_gaits(),
    }
}

fn medium_arena() -> Map {
    arena_map(ArenaSize::Medium, 1, Theme::Facility)
}

/// A report line: name, map, mode, bots.
type Case = (&'static str, fn() -> Map, GameMode, usize);

/// Averages over seeds, for comparing versions.
/// `cargo test --lib bot_team::report_seeds -- --ignored --nocapture`
#[test]
#[ignore]
fn report_seeds() {
    let cases: [Case; 5] = [
        ("medium arena", medium_arena, GameMode::TeamDeathmatch, 6),
        ("medium arena", medium_arena, GameMode::TeamDeathmatch, 15),
        ("level 2", || Map::generated(2), GameMode::TeamDeathmatch, 6),
        (
            "large arena",
            || arena_map(ArenaSize::Large, 3, Theme::Neon),
            GameMode::TeamDeathmatch,
            10,
        ),
        ("medium arena", medium_arena, GameMode::Deathmatch, 8),
    ];
    for (name, map, mode, bots) in cases {
        let seeds = 7..13u64;
        let n = seeds.clone().count() as f32;
        let (mut mean, mut worst, mut huddled, mut kpm) = (0.0, 0.0, 0.0, 0.0);
        for seed in seeds {
            let s = simulate(map(), mode, bots, 120.0, seed);
            mean += s.mean_pair / n;
            worst += s.worst_pair / n;
            huddled += s.huddled / n;
            kpm += s.kills_per_minute / n;
        }
        println!(
            "{name} {} {bots} bots, 6 seeds x 120 s: mean pair {mean:.2}, worst {worst:.2}, huddled {:.1}%, kills/min {kpm:.1}",
            mode.code(),
            huddled * 100.0
        );
    }
}

const WALK: usize = 0;
const SPRINT: usize = 2;

fn tdm_world(map: Map, bots: usize, seed: u64) -> World {
    let mut cfg = config(GameMode::TeamDeathmatch);
    cfg.frag_limit = 0;
    cfg.seed = seed;
    let mut w = World::new(map, cfg);
    w.add_bots(bots, 0.0);
    w
}

/// Every living bot of `team`, with its brain.
fn team_bots(w: &World, team: Team) -> Vec<(&Player, &Bot)> {
    w.players
        .values()
        .filter(|p| p.alive && p.team == team)
        .filter_map(|p| Some((p, p.bot.as_deref()?)))
        .collect()
}

/// Three a side, sampled for 40 s after 20 s of play. Before the teamwork
/// the same runs averaged 8.1 tiles on the arena and 6.5 on level 2, and
/// jammed now and then: down to 1.3 tiles, a team huddled 85% of the time.
#[test]
fn teammates_spread_over_the_map_in_team_deathmatch() {
    for (name, map, floor, most_huddled) in [
        ("medium arena", medium_arena(), 9.0, 0.03),
        ("level 2", Map::generated(2), 6.0, 0.15),
    ] {
        let seeds = [7, 8, 9, 10, 11];
        let runs = seeds.len() as f32;
        let mut huddled = 0.0;
        for seed in seeds {
            let s = simulate_from(map.clone(), GameMode::TeamDeathmatch, 6, 20.0, 40.0, seed);
            assert!(
                s.mean_pair >= floor,
                "{name}, seed {seed}: teammates {} tiles apart on average",
                s.mean_pair
            );
            assert!(s.worst_pair >= 2.5, "{name}, seed {seed}: {s:?}");
            huddled += s.huddled / runs;
        }
        assert!(
            huddled < most_huddled,
            "{name}: a whole team within {HUDDLE} tiles {:.1}% of the time",
            huddled * 100.0
        );
    }
}

#[test]
fn friends_never_head_for_the_same_place() {
    let mut w = tdm_world(medium_arena(), 8, 7);
    let (mut t, mut checked) = (0.0, 0);
    while t < 60.0 {
        run(&mut w, t, t + 0.5);
        t += 0.5;
        for team in [Team::Red, Team::Blue] {
            let goals: Vec<(u32, (usize, usize))> = team_bots(&w, team)
                .into_iter()
                .filter_map(|(p, b)| Some((p.id, b.goal()?)))
                .collect();
            for (i, &(a, ga)) in goals.iter().enumerate() {
                for &(b, gb) in &goals[i + 1..] {
                    checked += 1;
                    assert!(
                        ga.0.abs_diff(gb.0) > 1 || ga.1.abs_diff(gb.1) > 1,
                        "t {t}: bots {a} and {b} both heading for {ga:?} / {gb:?}"
                    );
                }
            }
        }
    }
    assert!(checked > 100, "only {checked} pairs of destinations seen");
}

#[test]
fn holders_keep_to_power_items() {
    use crate::bot::Role;
    let map = medium_arena();
    let power: Vec<(usize, usize)> = map
        .pickups
        .iter()
        .filter(|p| {
            matches!(
                p.kind,
                PickupKind::MegaHealth
                    | PickupKind::Weapon(Weapon::Rocket)
                    | PickupKind::Weapon(Weapon::Railgun)
            )
        })
        .map(|p| (p.cell.0 as usize, p.cell.1 as usize))
        .collect();
    assert!(!power.is_empty(), "the arena has power items");
    let mut w = tdm_world(map, 6, 7);
    run(&mut w, 0.0, 10.0);
    let (mut t, mut near, mut samples) = (10.0, 0, 0);
    let mut roles = [0usize; 3];
    for p in w.players.values() {
        let role = p.bot.as_ref().unwrap().role();
        roles[match role {
            Role::Roamer => 0,
            Role::Flanker => 1,
            Role::Holder { .. } => 2,
        }] += 1;
    }
    assert_eq!(roles, [2, 2, 2], "per team of three: one of each");
    while t < 50.0 {
        run(&mut w, t, t + 0.25);
        t += 0.25;
        for p in w.players.values().filter(|p| p.alive) {
            let bot = p.bot.as_ref().unwrap();
            if let Role::Holder { post } = bot.role() {
                assert!(power.contains(&post), "{post:?} is no power item");
                samples += 1;
                let (px, py) = (post.0 as f32 + 0.5, post.1 as f32 + 0.5);
                near += ((p.x - px).hypot(p.y - py) <= 4.0) as usize;
            }
        }
    }
    let share = near as f32 / samples.max(1) as f32;
    assert!(
        share > 0.6,
        "holders near their post {:.0}% of the time",
        share * 100.0
    );
}

#[test]
fn bots_sprint_to_far_goals_slide_only_out_of_a_sprint_and_walk_on_guard() {
    for (map, mode, bots) in [
        (medium_arena(), GameMode::TeamDeathmatch, 15),
        (Map::generated(2), GameMode::Deathmatch, 8),
    ] {
        let s = simulate(map, mode, bots, 60.0, 7);
        let ticks: usize = s.gaits.iter().sum();
        assert!(
            s.gaits[SPRINT] > ticks / 20,
            "{} sprinted little: {s:?}",
            mode.code()
        );
        assert!(s.slides > 0, "nobody slid: {s:?}");
        assert_eq!(s.bad_slides, 0, "a slide not out of a sprint: {s:?}");
        assert_eq!(s.sprint_in_fight, 0, "sprinting in a fight: {s:?}");
        if mode.has_teams() {
            assert!(s.gaits[WALK] > 0, "no holder ever walked: {s:?}");
        }
    }
}

#[test]
fn no_bot_move_or_gait_is_ever_refused() {
    for (map, mode, bots) in [
        (medium_arena(), GameMode::TeamDeathmatch, 15),
        (arena_with(Vec::new()), GameMode::TeamDeathmatch, 6),
        (Map::generated(3), GameMode::Deathmatch, 10),
    ] {
        let s = simulate(map, mode, bots, 90.0, 11);
        assert_eq!(s.refused_moves, 0, "{s:?}");
        assert_eq!(s.refused_gaits, 0, "{s:?}");
        assert_eq!(s.too_fast, 0, "faster than the gait allows: {s:?}");
    }
}

#[test]
fn spread_out_bots_still_fight_and_score() {
    // Before the teamwork, 15 bots on this arena jammed into knots: about
    // 9 kills a minute over six seeds, 2 on this one. 8 in deathmatch: 21.
    let s = simulate(medium_arena(), GameMode::TeamDeathmatch, 15, 120.0, 7);
    assert!(s.kills_per_minute >= 15.0, "{s:?}");
    let s = simulate(medium_arena(), GameMode::Deathmatch, 8, 120.0, 7);
    assert!(s.kills_per_minute >= 15.0, "{s:?}");
}

#[test]
fn fifteen_bots_think_quickly() {
    let mut w = tdm_world(medium_arena(), 15, 7);
    run(&mut w, 0.0, 10.0);
    let started = std::time::Instant::now();
    run(&mut w, 10.0, 70.0);
    let per_tick = started.elapsed().as_secs_f64() / (60.0 * 60.0);
    println!("15 bots: {:.3} ms a tick", per_tick * 1000.0);
    // Generous for a debug build on a slow machine; a tick is 16.7 ms.
    assert!(per_tick < 0.002, "{:.3} ms a tick", per_tick * 1000.0);
}

#[test]
#[ignore]
fn report_spread() {
    for (name, map) in [
        ("medium arena", medium_arena()),
        ("level 2", Map::generated(2)),
    ] {
        for seed in [7, 8, 9, 10, 11] {
            let s = simulate_from(map.clone(), GameMode::TeamDeathmatch, 6, 20.0, 40.0, seed);
            println!(
                "spread {name} seed {seed}: mean {:.2} worst {:.2} huddled {:.1}%",
                s.mean_pair,
                s.worst_pair,
                s.huddled * 100.0
            );
        }
    }
}
