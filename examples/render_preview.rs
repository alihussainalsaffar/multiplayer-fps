//! A stand-alone look at the renderer and effects, with no server.
//!
//! Builds a `ClientState` by hand - a generated level, the local player in a
//! corridor, a crowd of fake opponents wandering the maze and shooting,
//! rockets, deaths and respawns - and feeds it to `Renderer` and `Effects`
//! exactly as the client does.
//!
//! ```text
//! cargo run --release --example render_preview -- [options]
//!   --level N          generated level 1..3 (default 1)
//!   --theme NAME       classic | facility | dungeon | neon (default: the level's)
//!   --classic          the 1974 wireframe view
//!   --players N        opponents (default 6)
//!   --skin N           give every opponent this skin (0 = eyeball)
//!   --weapon NAME      your weapon: pistol smg shotgun railgun rocket
//!   --view NAME        corridor (default) | fight (everyone right in front)
//!                      | wall (pepper the wall ahead with every weapon)
//!   --quiet            no scripted explosions, rockets or deaths
//!   --pos X Y          stand here instead (maze coordinates)
//!   --yaw DEG          and face this way (0 = +x, 90 = +y)
//!   --list             print where the pickups are
//!   --teams            team deathmatch tints
//!   --fov DEG          vertical field of view
//!   --still            do not cycle weapons or auto-fire
//!   --ads              aim down the sights (as if the aim button were held)
//!   --aim F            pin the sights at F (0 hip .. 1 fully up)
//!   --fire             keep firing, even with --still
//!   --sniper           the first opponent holds a rail gun and aims it at
//!                      you from down the corridor (the scope glint)
//!   --gait NAME        walk | sprint | slide: move that way (you and the
//!                      opponents; slide repeats a slide every 1.6 s)
//!   --treadmill        stride in place: bob, stride and dust without moving
//!   --protect          every opponent has spawn protection
//!   --land             jump every 1.2 s (the landing dip)
//!   --spin             turn the camera slowly (for benchmarks)
//!   --bench SECS       log min/avg fps over SECS and exit
//!   --shot FILE --at T save a screenshot at T seconds and exit
//! ```
//! Controls: WASD move, arrows turn, hold the right mouse button to look,
//! space to fire, hold Q to aim down the sights (V toggles it), G to throw a
//! grenade, J to jump, hold Ctrl to crouch, Z to go prone, 1-5 weapons, R
//! reload, C toggles the classic view, hold Shift to sprint (Ctrl while
//! sprinting slides), hold Alt to walk, P toggles protection on everyone.

use std::f32::consts::{PI, TAU};

use macroquad::prelude::*;

use mfps::client::effects::Effects;
use mfps::client::hud::Hud;
use mfps::client::render::Renderer;
use mfps::client::settings::Settings;
use mfps::client::state::{ClientState, FxEvent, LocalPlayer, RemotePlayer, RocketView};
use mfps::game::mount::MountSide;
use mfps::game::projectile::{blast_center, Grenade};
use mfps::game::trace::{clear_line, wall_distance};
use mfps::game::weapons::{aim_dir, ALL_WEAPONS};
use mfps::game::{
    GameMode, Gait, Map, Prop, Stance, Team, Theme, Weapon, EYE_HEIGHT, GRAVITY, JUMP_VELOCITY,
    PLAYER_RADIUS, SLIDE_SPEED, SLIDE_TIME, SPRINT_SPEED, WALK_SPEED,
};
use mfps::protocol::{PlayerSnap, ProjectileKind, Shot, FLAG_AIMING, FLAG_ALIVE, FLAG_PROTECTED};
use mfps::rig::AnimState;

struct Args {
    level: u32,
    theme: Option<Theme>,
    classic: bool,
    players: usize,
    skin: Option<u8>,
    weapon: Weapon,
    fight: bool,
    wall: bool,
    quiet: bool,
    pos: Option<(f32, f32)>,
    yaw: Option<f32>,
    list: bool,
    teams: bool,
    fov: f32,
    still: bool,
    ads: bool,
    aim: Option<f32>,
    fire: bool,
    sniper: bool,
    gait: Option<Gait>,
    treadmill: bool,
    protect: bool,
    land: bool,
    spin: bool,
    bench: Option<f32>,
    shot: Option<String>,
    /// Braced on a mount (`--mount left|right`), or frozen mid-strike (`--melee F`).
    mount: Option<MountSide>,
    melee: Option<f32>,
    at: f32,
}

fn parse_args() -> Args {
    let mut args = Args {
        level: 1,
        theme: None,
        classic: false,
        players: 6,
        skin: None,
        weapon: Weapon::Shotgun,
        fight: false,
        wall: false,
        quiet: false,
        pos: None,
        yaw: None,
        list: false,
        teams: false,
        fov: 70.0,
        still: false,
        ads: false,
        aim: None,
        fire: false,
        sniper: false,
        gait: None,
        treadmill: false,
        protect: false,
        land: false,
        spin: false,
        bench: None,
        shot: None,
        at: 3.0,
        mount: None,
        melee: None,
    };
    let list: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    let value = |i: &mut usize| {
        *i += 1;
        list.get(*i).cloned().unwrap_or_default()
    };
    while i < list.len() {
        match list[i].as_str() {
            "--level" => args.level = value(&mut i).parse().unwrap_or(1).clamp(1, 3),
            "--theme" => args.theme = Theme::from_code(&value(&mut i)),
            "--classic" => args.classic = true,
            "--players" => args.players = value(&mut i).parse().unwrap_or(6).min(31),
            "--skin" => args.skin = value(&mut i).parse().ok(),
            "--weapon" => {
                args.weapon = Weapon::from_code(&value(&mut i)).unwrap_or(Weapon::Shotgun)
            }
            "--view" => {
                let view = value(&mut i);
                args.fight = view == "fight";
                args.wall = view == "wall";
            }
            "--quiet" => args.quiet = true,
            "--pos" => {
                let x = value(&mut i).parse().unwrap_or(1.5);
                let y = value(&mut i).parse().unwrap_or(1.5);
                args.pos = Some((x, y));
            }
            "--yaw" => args.yaw = value(&mut i).parse::<f32>().ok().map(f32::to_radians),
            "--list" => args.list = true,
            "--teams" => args.teams = true,
            "--fov" => args.fov = value(&mut i).parse().unwrap_or(70.0),
            "--still" => args.still = true,
            "--ads" => args.ads = true,
            "--aim" => args.aim = value(&mut i).parse::<f32>().ok().map(|a| a.clamp(0.0, 1.0)),
            "--fire" => args.fire = true,
            "--sniper" => args.sniper = true,
            "--gait" => {
                args.gait = match value(&mut i).as_str() {
                    "walk" => Some(Gait::Walk),
                    "sprint" => Some(Gait::Sprint),
                    "slide" => Some(Gait::Slide),
                    _ => None,
                }
            }
            "--treadmill" => args.treadmill = true,
            "--protect" => args.protect = true,
            "--land" => args.land = true,
            "--spin" => args.spin = true,
            "--bench" => args.bench = value(&mut i).parse().ok(),
            "--shot" => args.shot = Some(value(&mut i)),
            "--at" => args.at = value(&mut i).parse().unwrap_or(3.0),
            "--mount" => {
                args.mount = match value(&mut i).as_str() {
                    "left" => Some(MountSide::Left),
                    _ => Some(MountSide::Right),
                }
            }
            "--melee" => args.melee = value(&mut i).parse::<f32>().ok().map(|m| m.clamp(0.0, 1.0)),
            other => eprintln!("render_preview: ignoring unknown argument {other}"),
        }
        i += 1;
    }
    args
}

fn main() {
    let args = parse_args();
    let conf = Conf {
        window_title: "render_preview".to_string(),
        window_width: 1024,
        window_height: 768,
        window_resizable: false,
        platform: macroquad::miniquad::conf::Platform {
            swap_interval: Some(0),
            ..Default::default()
        },
        ..Default::default()
    };
    macroquad::Window::from_config(conf, run(args));
}

/// Tiny deterministic random numbers for the fake players.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    fn below(&mut self, n: usize) -> usize {
        ((self.next() * n as f32) as usize).min(n.saturating_sub(1))
    }
}

/// A fake opponent: wanders cell to cell, stops to shoot, dies, respawns.
struct Bot {
    cell: (i32, i32),
    target: (i32, i32),
    previous: (i32, i32),
    pause: f32,
    dead_for: f32,
    protect: f32,
}

const NEIGHBOURS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

fn open(map: &Map, cell: (i32, i32)) -> bool {
    !map.maze.is_wall(cell.0, cell.1)
}

/// The open cell and direction with the longest straight view: where the
/// camera starts.
fn best_corridor(map: &Map) -> ((i32, i32), (i32, i32), i32) {
    let mut best = ((1, 1), (1, 0), 0);
    for (x, y) in map.maze.open_cells() {
        for dir in NEIGHBOURS {
            let mut run = 0;
            let mut at = (x as i32 + dir.0, y as i32 + dir.1);
            while open(map, at) {
                run += 1;
                at = (at.0 + dir.0, at.1 + dir.1);
            }
            if run > best.2 {
                best = ((x as i32, y as i32), dir, run);
            }
        }
    }
    best
}

/// Dress a generated level with its theme's props: dead ends get the big
/// pieces, some corridor sides the small ones.
fn add_props(map: &mut Map, rng: &mut Rng) {
    let kinds: &[&str] = match map.theme {
        Theme::Facility | Theme::Classic => {
            &["barrel", "tank", "crate", "terminal", "generator", "pipe"]
        }
        Theme::Dungeon => &["brazier", "barrel", "crate", "pillar", "rubble", "lantern"],
        Theme::Neon => &["pylon", "cube", "antenna", "beacon", "pillar"],
    };
    let pickups: Vec<(u32, u32)> = map.pickups.iter().map(|p| p.cell).collect();
    let mut n = 0;
    for (x, y) in map.maze.open_cells() {
        if pickups.contains(&(x as u32, y as u32)) {
            continue;
        }
        let (cx, cy) = (x as i32, y as i32);
        let walls: Vec<(i32, i32)> = NEIGHBOURS
            .iter()
            .copied()
            .filter(|d| !open(map, (cx + d.0, cy + d.1)))
            .collect();
        let dead_end = walls.len() == 3;
        if !(dead_end || rng.next() < 0.12) {
            continue;
        }
        let Some(&(dx, dy)) = walls.first() else {
            continue;
        };
        // Tucked against a wall, facing into the room.
        let push = if dead_end { 0.18 } else { 0.3 };
        let kind = kinds[n % kinds.len()];
        n += 1;
        map.props.push(Prop {
            kind: kind.to_string(),
            x: cx as f32 + 0.5 + dx as f32 * push,
            y: cy as f32 + 0.5 + dy as f32 * push,
            yaw: (-dy as f32).atan2(-dx as f32),
        });
    }
}

fn snap(id: u32, skin: u8, weapon: Weapon, team: Team) -> PlayerSnap {
    PlayerSnap {
        id,
        name: format!("bot{id}"),
        x: 0.0,
        y: 0.0,
        yaw: 0.0,
        pitch: 0.0,
        health: 100,
        armor: 0,
        frags: 0,
        deaths: 0,
        weapon,
        mag: 10,
        reserve: 10,
        owned: 0x1f,
        skin,
        team,
        flags: FLAG_ALIVE,
        ping: 30,
        stance: Stance::Stand,
        lift: 0.0,
        grenades: 2,
    }
}

async fn run(args: Args) {
    // A mesh over macroquad's default draw-call size would be truncated; the
    // client reserves this much at start-up too.
    gl_set_drawcall_buffer_capacity(65536, 98304);

    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut map = Map::generated(args.level);
    if let Some(theme) = args.theme {
        map.theme = theme;
    }
    add_props(&mut map, &mut rng);

    let mut settings = Settings {
        classic_render: args.classic,
        fov: args.fov,
        ..Settings::default()
    };

    let mode = if args.teams {
        GameMode::TeamDeathmatch
    } else {
        GameMode::Deathmatch
    };
    let mut state = ClientState::new(1, mode, map.clone());
    let (mut start, dir, run) = best_corridor(&map);
    if args.wall {
        // Stand two cells short of the corridor's end, facing its wall.
        let back = (run - 2).max(0);
        start = (start.0 + dir.0 * back, start.1 + dir.1 * back);
    }
    state.me = LocalPlayer::new(start.0 as f32 + 0.5, start.1 as f32 + 0.5);
    state.me.alive = true;
    state.me.weapon = args.weapon;
    state.me.yaw = (dir.1 as f32).atan2(dir.0 as f32);
    if let Some((x, y)) = args.pos {
        state.me.x = x;
        state.me.y = y;
    }
    if let Some(yaw) = args.yaw {
        state.me.yaw = yaw;
    }
    if args.list {
        for p in &map.pickups {
            println!("pickup {} at {} {}", p.kind.code(), p.cell.0, p.cell.1);
        }
        println!("start {} {} facing {:?}", start.0, start.1, dir);
        for y in 0..map.maze.height as i32 {
            let row: String = (0..map.maze.width as i32)
                .map(|x| if map.maze.is_wall(x, y) { '#' } else { '.' })
                .collect();
            println!("{y:>3} {row}");
        }
    }

    // Opponents: in front of the camera for a fight, else spread nearby.
    let open_cells: Vec<(i32, i32)> = map
        .maze
        .open_cells()
        .into_iter()
        .map(|(x, y)| (x as i32, y as i32))
        .collect();
    let near: Vec<(i32, i32)> = open_cells
        .iter()
        .copied()
        .filter(|&(x, y)| {
            let d = ((x - start.0).abs() + (y - start.1).abs()) as f32;
            d > 1.0 && d < 9.0
        })
        .collect();
    let mut bots = Vec::new();
    for i in 0..args.players {
        let cell = if args.fight {
            // Staggered down the corridor, two abreast.
            let step = (2 + i as i32 / 2).min(run.max(1));
            (start.0 + dir.0 * step, start.1 + dir.1 * step)
        } else if !near.is_empty() {
            near[rng.below(near.len())]
        } else {
            open_cells[rng.below(open_cells.len())]
        };
        let skin = args.skin.unwrap_or((i % 19) as u8);
        let weapon = if args.sniper && i == 0 {
            Weapon::Railgun
        } else {
            ALL_WEAPONS[i % ALL_WEAPONS.len()]
        };
        let team = if args.teams {
            if i % 2 == 0 {
                Team::Red
            } else {
                Team::Blue
            }
        } else {
            Team::None
        };
        let mut remote = RemotePlayer {
            snap: snap(10 + i as u32, skin, weapon, team),
            x: cell.0 as f32 + 0.5 + side_offset(args.fight, i, dir).0 + (rng.next() - 0.5) * 0.1,
            y: cell.1 as f32 + 0.5 + side_offset(args.fight, i, dir).1 + (rng.next() - 0.5) * 0.1,
            yaw: rng.next() * TAU,
            pitch: 0.0,
            anim: AnimState::default(),
        };
        remote.snap.x = remote.x;
        remote.snap.y = remote.y;
        state.remotes.push(remote);
        bots.push(Bot {
            cell,
            target: cell,
            previous: cell,
            pause: if args.fight { 1e9 } else { rng.next() * 2.0 },
            dead_for: 0.0,
            protect: 0.0,
        });
    }
    state.scoreboard = state.remotes.iter().map(|r| r.snap.clone()).collect();

    let mut renderer = Renderer::load(&state.map, &settings).await;
    // Only for the scope overlay a scoped gun shows once it is up, and the
    // sprint's speed wash.
    let hud = Hud::load().await;
    let mut ads_toggle = args.ads;
    let mut effects = Effects::new();
    let mut events: Vec<FxEvent> = Vec::new();

    let mut next_shot = 0.3;
    let mut next_rocket = 1.0;
    let mut next_blast = 2.0;
    let mut next_mine = 0.8;
    let mut next_death = 3.0;
    let mut next_switch = 6.0;
    let mut rocket_id = 0;
    // Frag grenades in flight, simulated with the game's own physics; they
    // are shown to the renderer as `RocketView`s of the grenade kind.
    let mut grenades: Vec<(u32, Grenade)> = Vec::new();
    let mut next_grenade = 2.8;
    let mut next_stance = 3.5;
    let mut prone = false;
    let mut seed = 1u64;
    // Seconds of slide left, and the crouch key last frame.
    let mut slide_left = 0.0f32;
    let mut crouched_before = false;
    let mut protect_all = args.protect;

    let mut frame_times: Vec<f32> = Vec::new();
    let bench_start = 1.5;
    let mut shown_fps = 0.0;

    loop {
        let dt = get_frame_time().min(0.1);
        state.time += dt;
        let t = state.time;
        events.clear();

        // ---- the local player
        let me = &mut state.me;
        let turn = 2.2 * dt;
        if is_key_down(KeyCode::Left) {
            me.yaw -= turn;
        }
        if is_key_down(KeyCode::Right) {
            me.yaw += turn;
        }
        if is_key_down(KeyCode::Up) {
            me.pitch = (me.pitch + turn * 0.6).min(1.2);
        }
        if is_key_down(KeyCode::Down) {
            me.pitch = (me.pitch - turn * 0.6).max(-1.2);
        }
        if is_mouse_button_down(MouseButton::Right) {
            let d = mouse_delta_position();
            me.yaw -= d.x * 1.6;
            me.pitch = (me.pitch + d.y * 1.2).clamp(-1.2, 1.2);
        } else {
            let _ = mouse_delta_position();
        }
        if args.spin {
            me.yaw += dt * 0.5;
        }
        let forward = vec2(me.yaw.cos(), me.yaw.sin());
        let side = vec2(-forward.y, forward.x);
        let mut wish = Vec2::ZERO;
        if is_key_down(KeyCode::W) {
            wish += forward;
        }
        if is_key_down(KeyCode::S) {
            wish -= forward;
        }
        if is_key_down(KeyCode::D) {
            wish += side;
        }
        if is_key_down(KeyCode::A) {
            wish -= side;
        }
        // The gait, as the client core picks it: Alt walks, Shift sprints
        // (standing, moving), crouching mid-sprint slides.
        let crouch_key = is_key_down(KeyCode::LeftControl);
        let wants_sprint = is_key_down(KeyCode::LeftShift)
            || matches!(args.gait, Some(Gait::Sprint | Gait::Slide));
        let wants_walk = is_key_down(KeyCode::LeftAlt) || args.gait == Some(Gait::Walk);
        let auto_slide = args.gait == Some(Gait::Slide) && t % 1.6 < dt;
        if slide_left <= 0.0
            && me.gait == Gait::Sprint
            && me.sprint > 0.5
            && (auto_slide || (crouch_key && !crouched_before))
        {
            slide_left = SLIDE_TIME;
        }
        crouched_before = crouch_key;
        slide_left = (slide_left - dt).max(0.0);
        me.slide = slide_left / SLIDE_TIME;
        let walking = wish.length() > 0.0;
        let moving = walking || args.treadmill;
        me.gait = if slide_left > 0.0 {
            Gait::Slide
        } else if wants_sprint && moving && !prone && !crouch_key {
            Gait::Sprint
        } else if wants_walk {
            Gait::Walk
        } else {
            Gait::Run
        };
        let sprint_target = if me.gait == Gait::Sprint { 1.0 } else { 0.0 };
        me.sprint += (sprint_target - me.sprint) * (1.0 - (-dt * 9.0).exp());
        let pace = match me.gait {
            Gait::Walk => WALK_SPEED,
            Gait::Run => 1.0,
            Gait::Sprint => SPRINT_SPEED,
            // From the burst down to crouch speed.
            Gait::Slide => {
                Stance::Crouch.speed() + (SLIDE_SPEED - Stance::Crouch.speed()) * me.slide
            }
        };
        if args.treadmill && !walking {
            me.walk_phase += 3.2 * pace * dt * 5.5;
        }
        if walking {
            let step = wish.normalize() * 3.2 * pace * dt;
            let blocked = |x: f32, y: f32| {
                let r = PLAYER_RADIUS;
                [(-r, -r), (r, -r), (-r, r), (r, r)].iter().any(|(ox, oy)| {
                    state
                        .map
                        .maze
                        .is_wall((x + ox).floor() as i32, (y + oy).floor() as i32)
                })
            };
            if !blocked(me.x + step.x, me.y) {
                me.x += step.x;
            }
            if !blocked(me.x, me.y + step.y) {
                me.y += step.y;
            }
            me.walk_phase += step.length() * 5.5;
        }
        let target_speed = if moving { pace.min(1.0) } else { 0.0 };
        me.speed += (target_speed - me.speed) * (1.0 - (-dt * 8.0).exp());
        me.recoil = (me.recoil - dt * 4.0).max(0.0);
        me.since_fire += dt;
        me.since_throw += dt;
        // Stance and jumping, eased the way the client core does it.
        if is_key_pressed(KeyCode::Z) {
            prone = !prone;
        }
        me.stance = if prone {
            Stance::Prone
        } else if crouch_key || me.gait == Gait::Slide {
            Stance::Crouch
        } else {
            Stance::Stand
        };
        me.eye_height += (me.stance.eye_height() - me.eye_height) * (1.0 - (-dt * 12.0).exp());
        let hop = args.land && t % 1.2 < dt;
        if (is_key_pressed(KeyCode::J) || hop) && me.lift <= 0.0 && me.stance == Stance::Stand {
            me.vertical_speed = JUMP_VELOCITY;
        }
        if me.lift > 0.0 || me.vertical_speed > 0.0 {
            me.lift += me.vertical_speed * dt;
            me.vertical_speed -= GRAVITY * dt;
            if me.lift <= 0.0 {
                me.lift = 0.0;
                me.vertical_speed = 0.0;
            }
        }
        if is_key_pressed(KeyCode::G) || (!args.still && !args.wall && t > next_grenade + 4.0) {
            if !is_key_pressed(KeyCode::G) {
                next_grenade += 7.0;
            }
            me.since_throw = 0.0;
            rocket_id += 1;
            grenades.push((rocket_id, Grenade::thrown(me.eye(), me.yaw, me.pitch)));
        }
        if let Some(p) = me.reload {
            let p = p + dt / me.weapon.spec().reload_time;
            me.reload = (p < 1.0).then_some(p);
        }
        if let Some(p) = me.raise {
            let p = p + dt / 0.45;
            me.raise = (p < 1.0).then_some(p);
        }
        let mut switch_to = None;
        for (key, weapon) in [
            KeyCode::Key1,
            KeyCode::Key2,
            KeyCode::Key3,
            KeyCode::Key4,
            KeyCode::Key5,
        ]
        .into_iter()
        .zip(ALL_WEAPONS)
        {
            if is_key_pressed(key) {
                switch_to = Some(weapon);
            }
        }
        if !args.still && !args.wall && t > next_switch {
            next_switch += 6.0;
            switch_to = Some(ALL_WEAPONS[(me.weapon.index() as usize + 1) % 5]);
        }
        if let Some(weapon) = switch_to {
            me.weapon = weapon;
            me.raise = Some(0.0);
            me.reload = None;
        }
        if is_key_pressed(KeyCode::R) && me.reload.is_none() {
            me.reload = Some(0.0);
        }
        if is_key_pressed(KeyCode::C) {
            settings.classic_render = !settings.classic_render;
        }
        if is_key_pressed(KeyCode::P) {
            protect_all = !protect_all;
        }
        // Aiming down the sights, eased the way the client core does it: up
        // over the weapon's aim-in time, down a little quicker, and dropped
        // for a reload or a raise.
        if is_key_pressed(KeyCode::V) {
            ads_toggle = !ads_toggle;
        }
        let busy = me.reload.is_some() || me.raise.is_some();
        me.aiming = (ads_toggle || is_key_down(KeyCode::Q)) && !busy;
        let step = dt / me.weapon.spec().ads_time.max(0.05);
        me.aim = if me.aiming {
            (me.aim + step).min(1.0)
        } else {
            (me.aim - step * 1.5).max(0.0)
        };
        if let Some(aim) = args.aim {
            me.aim = aim;
        }
        if let Some(side) = args.mount {
            me.mounted = Some(side);
            me.mount = 1.0;
        }
        if let Some(melee) = args.melee {
            me.melee = melee;
        }
        if args.wall && t > next_mine {
            // Spray the wall ahead: every weapon in turn, scattered aim.
            next_mine = t + 0.1;
            seed += 1;
            let weapon = [
                Weapon::Pistol,
                Weapon::Smg,
                Weapon::Shotgun,
                Weapon::Smg,
                Weapon::Railgun,
            ][seed as usize % 5];
            me.weapon = weapon;
            me.since_fire = 0.0;
            me.recoil = 1.0;
            let jitter = |r: &mut Rng, k: f32| (r.next() - 0.5) * k;
            let shot = Shot {
                shooter: state.my_id,
                weapon,
                seed,
                origin: (me.x, EYE_HEIGHT, me.y),
                yaw: me.yaw + jitter(&mut rng, 0.55),
                pitch: me.pitch + jitter(&mut rng, 0.5),
                aimed: false,
                mounted: false,
            };
            events.push(FxEvent::Shot { shot, mine: true });
            if seed.is_multiple_of(13) && t < 6.0 {
                let ahead = wall_distance(&state.map.maze, me.eye(), aim_dir(me.yaw, 0.0), 12.0);
                let at = me.eye() + aim_dir(me.yaw + jitter(&mut rng, 0.4), 0.0) * (ahead - 0.2);
                events.push(FxEvent::Explosion {
                    pos: vec3(at.x, 0.2 + rng.next() * 0.5, at.z),
                });
            }
        }
        let trigger = is_key_down(KeyCode::Space)
            || (args.fire && t > 0.5)
            || (!args.still && !args.wall && t > next_mine);
        if trigger
            && me.since_fire > me.weapon.spec().interval
            && me.reload.is_none()
            && me.raise.is_none()
        {
            next_mine = t + 1.1;
            me.since_fire = 0.0;
            me.recoil = 1.0;
            seed += 1;
            let shot = Shot {
                shooter: state.my_id,
                weapon: me.weapon,
                seed,
                origin: (me.x, EYE_HEIGHT, me.y),
                yaw: me.yaw,
                pitch: me.pitch,
                aimed: me.aimed(),
                mounted: false,
            };
            if me.weapon == Weapon::Rocket {
                rocket_id += 1;
                state.rockets.push(RocketView {
                    kind: ProjectileKind::Rocket,
                    id: rocket_id,
                    pos: vec3(me.x, EYE_HEIGHT - 0.1, me.y) + aim_dir(me.yaw, me.pitch) * 0.3,
                    dir: aim_dir(me.yaw, me.pitch),
                    owner: state.my_id,
                });
            }
            events.push(FxEvent::Shot { shot, mine: true });
            if !args.still && seed.is_multiple_of(5) {
                me.reload = Some(0.0);
            }
        }
        let eye = state.me.eye();

        // ---- opponents
        let alive_ids: Vec<usize> = (0..bots.len())
            .filter(|&i| bots[i].dead_for <= 0.0)
            .collect();
        if !alive_ids.is_empty() && t > next_death && !args.quiet {
            next_death += 4.0;
            let i = alive_ids[rng.below(alive_ids.len())];
            bots[i].dead_for = 0.001;
            let r = &mut state.remotes[i];
            r.snap.flags &= !FLAG_ALIVE;
            events.push(FxEvent::Kill {
                killer: 1,
                victim: r.snap.id,
                weapon: Weapon::Pistol,
                headshot: false,
                grenade: false,
                melee: false,
            });
        }
        for (i, bot) in bots.iter_mut().enumerate() {
            let r = &mut state.remotes[i];
            if bot.dead_for > 0.0 {
                bot.dead_for += dt;
                r.anim.death = (bot.dead_for / 0.7).min(1.0);
                r.anim.speed = 0.0;
                if bot.dead_for > 3.6 {
                    let cell = if near.is_empty() || args.fight {
                        bot.cell
                    } else {
                        near[rng.below(near.len())]
                    };
                    bot.cell = cell;
                    bot.target = cell;
                    bot.dead_for = 0.0;
                    bot.protect = 1.5;
                    if !args.fight {
                        r.x = cell.0 as f32 + 0.5;
                        r.y = cell.1 as f32 + 0.5;
                    }
                    r.anim.death = 0.0;
                    r.snap.flags |= FLAG_ALIVE | FLAG_PROTECTED;
                    events.push(FxEvent::Spawn {
                        player: r.snap.id,
                        x: r.x,
                        y: r.y,
                    });
                }
                continue;
            }
            bot.protect -= dt;
            if bot.protect <= 0.0 {
                r.snap.flags &= !FLAG_PROTECTED;
            }
            let sees_me = clear_line(&state.map.maze, vec2(r.x, r.y), vec2(eye.x, eye.z));
            let mut speed = 0.0;
            // Standing and seeing the camera, a bot brings its sights up (a
            // sniper always does); on the move it drops them.
            // Nobody aims at a sprint.
            let aiming = bot.pause > 0.0
                && (sees_me || (args.sniper && i == 0))
                && args.gait != Some(Gait::Sprint);
            let step = dt / r.snap.weapon.spec().ads_time.max(0.05);
            r.anim.aim = if aiming {
                (r.anim.aim + step).min(1.0)
            } else {
                (r.anim.aim - step).max(0.0)
            };
            if aiming {
                r.snap.flags |= FLAG_AIMING;
            } else {
                r.snap.flags &= !FLAG_AIMING;
            }
            if bot.pause > 0.0 {
                bot.pause -= dt;
                if sees_me {
                    let want = (eye.z - r.y).atan2(eye.x - r.x);
                    // A sniper holds dead on; the rest settle roughly.
                    let rate = if args.sniper && i == 0 { 30.0 } else { 6.0 };
                    r.yaw += angle_to(want, r.yaw) * (1.0 - (-dt * rate).exp());
                    let flat = vec2(eye.x - r.x, eye.z - r.y).length();
                    r.pitch = (eye.y - EYE_HEIGHT).atan2(flat);
                }
            } else {
                let goal = vec2(bot.target.0 as f32 + 0.5, bot.target.1 as f32 + 0.5);
                let to = goal - vec2(r.x, r.y);
                if to.length() < 0.05 {
                    bot.previous = bot.cell;
                    bot.cell = bot.target;
                    let options: Vec<(i32, i32)> = NEIGHBOURS
                        .iter()
                        .map(|d| (bot.cell.0 + d.0, bot.cell.1 + d.1))
                        .filter(|&c| open(&state.map, c) && c != bot.previous)
                        .collect();
                    bot.target = if options.is_empty() {
                        bot.previous
                    } else {
                        options[rng.below(options.len())]
                    };
                    if rng.next() < 0.2 {
                        bot.pause = 0.8 + rng.next() * 1.5;
                    }
                } else {
                    let step = to.normalize() * (1.8 * dt).min(to.length());
                    r.x += step.x;
                    r.y += step.y;
                    speed = 1.0;
                    let want = to.y.atan2(to.x);
                    r.yaw += angle_to(want, r.yaw) * (1.0 - (-dt * 8.0).exp());
                    r.pitch *= 0.9;
                }
            }
            if args.treadmill {
                speed = 1.0;
            }
            // The opponents move the way you do: sprinting while they move,
            // sliding one at a time (staggered, every 1.6 s each).
            let gait_speed = match args.gait {
                Some(Gait::Walk) => WALK_SPEED,
                Some(Gait::Sprint) => SPRINT_SPEED,
                _ => 1.0,
            };
            let k = 1.0 - (-dt * 9.0).exp();
            let sprinting = args.gait == Some(Gait::Sprint) && speed > 0.0;
            r.anim.sprint += (f32::from(u8::from(sprinting)) - r.anim.sprint) * k;
            let sliding =
                args.gait == Some(Gait::Slide) && ((t + i as f32 * 0.4) % 1.6) < SLIDE_TIME;
            r.anim.slide += (f32::from(u8::from(sliding)) - r.anim.slide) * k;
            if args.gait == Some(Gait::Slide) {
                r.snap.stance = if sliding { Stance::Crouch } else { Stance::Stand };
            }
            if protect_all {
                r.snap.flags |= FLAG_PROTECTED;
            }
            let pace = if args.gait == Some(Gait::Walk) { WALK_SPEED } else { 0.7 };
            r.anim.speed += (speed * pace - r.anim.speed) * (1.0 - (-dt * 6.0).exp());
            r.anim.walk_phase += 1.8 * gait_speed * dt * speed * 5.5;
            r.anim.aim_pitch = r.pitch;
            r.anim.recoil = (r.anim.recoil - dt * 5.0).max(0.0);
            r.anim.time = t;
            // Ease the rig toward the stance the snapshot says.
            let (want_crouch, want_prone) = match r.snap.stance {
                Stance::Stand => (0.0, 0.0),
                Stance::Crouch => (1.0, 0.0),
                Stance::Prone => (0.0, 1.0),
            };
            let k = 1.0 - (-dt * 8.0).exp();
            r.anim.crouch += (want_crouch - r.anim.crouch) * k;
            r.anim.prone += (want_prone - r.anim.prone) * k;
            r.snap.x = r.x;
            r.snap.y = r.y;
            r.snap.yaw = r.yaw;
        }

        // Someone shoots every ~0.3 s: whoever can see the camera, preferably.
        if t > next_shot && !alive_ids.is_empty() {
            next_shot = t + 0.3;
            let i = alive_ids[rng.below(alive_ids.len())];
            let r = &mut state.remotes[i];
            let weapon = if r.snap.weapon == Weapon::Rocket {
                Weapon::Smg
            } else {
                r.snap.weapon
            };
            r.anim.recoil = 1.0;
            seed += 1;
            events.push(FxEvent::Shot {
                shot: Shot {
                    shooter: r.snap.id,
                    weapon,
                    seed,
                    origin: (r.x, EYE_HEIGHT, r.y),
                    yaw: r.yaw + (rng.next() - 0.5) * 0.2,
                    pitch: r.pitch,
                    aimed: false,
                    mounted: false,
                },
                mine: false,
            });
        }
        // A rocket every couple of seconds from someone in view.
        if t > next_rocket && !alive_ids.is_empty() && !args.quiet {
            next_rocket = t + 2.3;
            let i = alive_ids[rng.below(alive_ids.len())];
            let r = &mut state.remotes[i];
            r.anim.recoil = 1.0;
            let dir = aim_dir(r.yaw, r.pitch * 0.5 - 0.05);
            rocket_id += 1;
            state.rockets.push(RocketView {
                kind: ProjectileKind::Rocket,
                id: rocket_id,
                pos: vec3(r.x, EYE_HEIGHT - 0.1, r.y) + dir * 0.3,
                dir,
                owner: r.snap.id,
            });
            seed += 1;
            events.push(FxEvent::Shot {
                shot: Shot {
                    shooter: r.snap.id,
                    weapon: Weapon::Rocket,
                    seed,
                    origin: (r.x, EYE_HEIGHT, r.y),
                    yaw: r.yaw,
                    pitch: r.pitch,
                    aimed: false,
                    mounted: false,
                },
                mine: false,
            });
        }
        // Rockets fly until they meet a wall.
        let maze = &state.map.maze;
        state.rockets.retain_mut(|rocket| {
            if rocket.kind == ProjectileKind::Grenade {
                return true; // stepped with the other grenades below
            }
            let step = 11.0 * dt;
            let hit = wall_distance(maze, rocket.pos, rocket.dir, step + 0.05);
            if hit < step + 0.05 {
                events.push(FxEvent::Explosion {
                    pos: rocket.pos + rocket.dir * (hit - 0.1).max(0.0),
                });
                false
            } else {
                rocket.pos += rocket.dir * step;
                true
            }
        });
        // And a guaranteed blast in view every 2 s, for the screenshots.
        if t > next_blast && !args.quiet && !args.wall {
            next_blast += 2.0;
            let ahead = wall_distance(maze, eye, aim_dir(state.me.yaw, 0.0), 12.0);
            let at = eye
                + aim_dir(state.me.yaw, 0.0) * (ahead - 0.3).clamp(0.5, 4.0).max(ahead.min(2.0));
            events.push(FxEvent::Explosion {
                pos: vec3(at.x, 0.25, at.z),
            });
        }
        // Now and then somebody crouches or drops prone for a few seconds.
        if t > next_stance && !alive_ids.is_empty() && !args.quiet && args.gait.is_none() {
            next_stance = t + 2.5;
            let i = alive_ids[rng.below(alive_ids.len())];
            let r = &mut state.remotes[i];
            r.snap.stance = match r.snap.stance {
                Stance::Stand if rng.next() < 0.5 => Stance::Crouch,
                Stance::Stand => Stance::Prone,
                _ => Stance::Stand,
            };
        }
        // Grenades: a bot lobs one every few seconds; all of them bounce
        // along with the game's physics and go off when the fuse runs out.
        if t > next_grenade && !alive_ids.is_empty() && !args.quiet {
            next_grenade = t + 3.0;
            let i = alive_ids[rng.below(alive_ids.len())];
            let r = &state.remotes[i];
            rocket_id += 1;
            let eye = vec3(r.x, EYE_HEIGHT, r.y);
            grenades.push((rocket_id, Grenade::thrown(eye, r.yaw, r.pitch)));
        }
        grenades.retain_mut(|(_, g)| {
            g.step(&state.map.maze, dt);
            if g.exploded() {
                events.push(FxEvent::Explosion {
                    pos: blast_center(g),
                });
                false
            } else {
                true
            }
        });
        state.rockets.retain(|r| r.kind == ProjectileKind::Rocket);
        for (id, g) in &grenades {
            state.rockets.push(RocketView {
                kind: ProjectileKind::Grenade,
                id: *id,
                pos: g.pos,
                dir: g.vel.normalize_or(Vec3::X),
                owner: 0,
            });
        }

        // Pickups come and go.
        let n = state.pickups.len();
        if n > 0 && rng.next() < dt * 0.5 {
            let spot = rng.below(n);
            state.pickups[spot] = !state.pickups[spot];
        }

        for event in &events {
            effects.handle(event, &state);
        }
        effects.update(dt, &state);
        renderer.draw(&state, &effects, &settings);
        hud.draw_scope(&state);
        hud.draw_speed(&state);

        // ---- overlay and measurement
        let fps = 1.0 / get_frame_time().max(1e-5);
        shown_fps += (fps - shown_fps) * 0.05;
        draw_text(format!("{shown_fps:.0} fps"), 12.0, 24.0, 24.0, WHITE);
        draw_text(
            format!(
                "{} players  {} particles  {} verts",
                state.remotes.len(),
                effects.particle_count(),
                renderer.vertex_count()
            ),
            12.0,
            44.0,
            18.0,
            Color::new(1.0, 1.0, 1.0, 0.7),
        );

        if let Some(secs) = args.bench {
            if t > bench_start {
                frame_times.push(get_frame_time());
            }
            if t > bench_start + secs {
                report(&frame_times, &args, &state);
                return;
            }
        }
        if let Some(path) = &args.shot {
            if t >= args.at {
                get_screen_data().export_png(path);
                println!("saved {path}");
                return;
            }
        }
        next_frame().await;
    }
}

/// In the fight view, alternate players to either side of the corridor.
fn side_offset(fight: bool, i: usize, dir: (i32, i32)) -> (f32, f32) {
    if !fight {
        return (0.0, 0.0);
    }
    let side = if i.is_multiple_of(2) { 0.24 } else { -0.24 };
    (-dir.1 as f32 * side, dir.0 as f32 * side)
}

fn angle_to(want: f32, from: f32) -> f32 {
    let mut d = (want - from) % TAU;
    if d > PI {
        d -= TAU;
    } else if d < -PI {
        d += TAU;
    }
    d
}

fn report(frame_times: &[f32], args: &Args, state: &ClientState) {
    if frame_times.is_empty() {
        return;
    }
    let total: f32 = frame_times.iter().sum();
    let avg = frame_times.len() as f32 / total;
    let worst = frame_times.iter().copied().fold(0.0, f32::max);
    let mut sorted = frame_times.to_vec();
    sorted.sort_by(|a, b| b.total_cmp(a));
    let one_percent = &sorted[..(sorted.len() / 100).max(1)];
    let low = one_percent.len() as f32 / one_percent.iter().sum::<f32>();
    println!(
        "bench: level {} theme {} classic {} players {} over {:.1}s: avg {:.0} fps, 1% low {:.0} fps, min {:.0} fps ({} frames)",
        args.level,
        state.map.theme.code(),
        args.classic,
        state.remotes.len(),
        total,
        avg,
        low,
        1.0 / worst,
        frame_times.len()
    );
}
