//! Game server: single-threaded UDP, accepts up to MAX_PLAYERS clients
//! (bots included) and broadcasts the world state 20 times per second.
//!
//! Usage: cargo run --bin server [-- --level 1|2|3] [--port 34254] [--bots N]

use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use mfps::bot::{line_of_sight, Bot};
use mfps::maze::{generate, Maze};
use mfps::protocol::*;

const TICK: Duration = Duration::from_millis(50); // 20 broadcasts per second
const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);
const SHOT_DAMAGE: i32 = 34;
const SHOT_RANGE: f32 = 25.0;
/// The weapon's rate of fire, and the floor between two accepted shots from
/// one player. Every shot is broadcast to everyone, so an unlimited `SHOOT`
/// spammer would be an amplifier: one datagram in, one per client out.
const SHOT_INTERVAL: Duration = Duration::from_millis(150);
/// One human seat is always kept free, whatever `--bots` asks for.
const MAX_BOTS: usize = MAX_PLAYERS - 1;

/// Recognisable bot names; no space, `:` or `;`, those separate protocol fields.
const BOT_NAMES: [&str; MAX_BOTS] = [
    "BOT-Hunter",
    "BOT-Nomad",
    "BOT-Stalker",
    "BOT-Ranger",
    "BOT-Ghost",
    "BOT-Reaper",
    "BOT-Drifter",
    "BOT-Prowler",
    "BOT-Sentry",
    "BOT-Raider",
    "BOT-Wraith",
    "BOT-Scout",
    "BOT-Vulture",
    "BOT-Rogue",
    "BOT-Shade",
];

struct Player {
    state: PlayerState,
    /// None for bots: they have no socket, never time out and are not sent to.
    address: Option<SocketAddr>,
    last_seen: Instant,
    bot: Option<Bot>,
}

/// Per-player rate limiter for shots. Kept free of any socket so the policy
/// can be tested on its own with a made-up clock.
#[derive(Default)]
struct ShotClock {
    last_shot: HashMap<u32, Instant>,
}

impl ShotClock {
    /// True if this player may fire now, in which case the shot is recorded.
    fn allow(&mut self, player: u32, now: Instant) -> bool {
        if let Some(&last) = self.last_shot.get(&player) {
            if now.duration_since(last) < SHOT_INTERVAL {
                return false;
            }
        }
        self.last_shot.insert(player, now);
        true
    }

    /// Ids are never reused, so a departed player's entry is pure leak.
    fn forget(&mut self, player: u32) {
        self.last_shot.remove(&player);
    }
}

/// Everything the game owns. Players are keyed by id so bots and humans live
/// in the same table; humans are found back from their socket address.
struct World {
    players: HashMap<u32, Player>,
    by_address: HashMap<SocketAddr, u32>,
    next_id: u32,
    spawn_seed: u64,
    shot_clock: ShotClock,
}

struct Options {
    level: u32,
    port: u16,
    bots: usize,
    /// A maze painted in the editor, used instead of the generated level.
    maze_file: Option<String>,
}

fn main() {
    let options = parse_args();
    // Level 0 means "not one of the generated levels": the client shows the
    // HUD label "custom maze" instead of a level number that would be a lie.
    let level = if options.maze_file.is_some() { 0 } else { options.level };
    let port = options.port;
    let maze = match &options.maze_file {
        Some(path) => Maze::load_from_file(path).unwrap_or_else(|error| {
            eprintln!("cannot use that maze: {error}");
            std::process::exit(1);
        }),
        None => generate(level),
    };
    let encoded_maze = maze.encode();

    let socket = UdpSocket::bind(("0.0.0.0", port)).expect("cannot bind the server port");
    socket
        .set_nonblocking(true)
        .expect("cannot switch the socket to non-blocking");

    match &options.maze_file {
        Some(path) => println!("maze-wars server: maze {path}, listening on 0.0.0.0:{port}"),
        None => println!("maze-wars server: level {level}, listening on 0.0.0.0:{port}"),
    }

    let mut world = World {
        players: HashMap::new(),
        by_address: HashMap::new(),
        next_id: 1,
        spawn_seed: 0x1234_5678,
        shot_clock: ShotClock::default(),
    };
    spawn_bots(&mut world, &maze, options.bots);

    let mut last_broadcast = Instant::now();
    let mut buffer = [0u8; 65536];

    loop {
        // Drain every pending datagram.
        while let Ok((length, from)) = socket.recv_from(&mut buffer) {
            let Ok(text) = std::str::from_utf8(&buffer[..length]) else {
                continue;
            };
            let Some(message) = ClientMessage::decode(text) else {
                continue;
            };
            handle_message(
                message,
                from,
                &socket,
                &mut world,
                &maze,
                &encoded_maze,
                level,
            );
        }

        // Drop silent clients; bots have no address and stay forever.
        let now = Instant::now();
        let by_address = &mut world.by_address;
        let shot_clock = &mut world.shot_clock;
        world.players.retain(|id, player| {
            let Some(address) = player.address else {
                return true;
            };
            let alive = now.duration_since(player.last_seen) < CLIENT_TIMEOUT;
            if !alive {
                println!("timeout: {} ({address})", player.state.name);
                by_address.remove(&address);
                shot_clock.forget(*id);
            }
            alive
        });

        // One tick: let the bots act, then tell everyone about the world.
        let elapsed = now.duration_since(last_broadcast);
        if elapsed >= TICK {
            last_broadcast = now;
            tick_bots(&mut world, &maze, elapsed.as_secs_f32(), &socket);
            let state = ServerMessage::State {
                players: world.players.values().map(|p| p.state.clone()).collect(),
            }
            .encode();
            broadcast(&socket, &world, &state);
        }

        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Seat the AI opponents before the match opens, logged like human joins.
fn spawn_bots(world: &mut World, maze: &Maze, count: usize) {
    for index in 0..count.min(MAX_BOTS) {
        let id = world.next_id;
        world.next_id += 1;
        let name = BOT_NAMES[index % BOT_NAMES.len()].to_string();
        let (x, y) = spawn_point(maze, &mut world.spawn_seed);
        world.players.insert(
            id,
            Player {
                state: PlayerState {
                    id,
                    name: name.clone(),
                    x,
                    y,
                    angle: 0.0,
                    health: 100,
                    score: 0,
                },
                address: None,
                last_seen: Instant::now(),
                // The id seeds the brain, so a bot always plays the same way.
                bot: Some(Bot::new(id, name.clone(), x, y, 0xB07 ^ id as u64)),
            },
        );
        println!("join: {name} (id {id}) from the AI pool");
    }
}

/// Run every bot brain for one tick and feed the results through the same
/// validation a human client's `POS` and `SHOOT` would go through.
fn tick_bots(world: &mut World, maze: &Maze, dt: f32, socket: &UdpSocket) {
    if !world.players.values().any(|p| p.bot.is_some()) {
        return;
    }
    // Snapshot first: a bot must see the world as it was at the tick start.
    let snapshot: Vec<PlayerState> = world.players.values().map(|p| p.state.clone()).collect();
    let mut shots: Vec<(u32, u32)> = Vec::new();
    for player in world.players.values_mut() {
        let Some(bot) = player.bot.as_mut() else {
            continue;
        };
        let action = bot.think(maze, &snapshot, dt);
        // Same rule as a client POS: a position inside a wall is refused.
        if !maze.is_wall(action.x as i32, action.y as i32) {
            player.state.x = action.x;
            player.state.y = action.y;
        } else {
            // Should not happen; resync the brain instead of letting it drift.
            bot.respawn(player.state.x, player.state.y);
        }
        player.state.angle = action.angle;
        if let Some(victim) = action.shoot_at {
            shots.push((player.state.id, victim));
        }
    }
    // Resolved after the loop: scoring needs the whole table mutably. A bot
    // goes through fire_shot like a human, so its tracer is broadcast too.
    let now = Instant::now();
    for (shooter, victim) in shots {
        fire_shot(world, socket, shooter, victim, maze, now);
    }
}

/// Send one already-encoded message to every connected client. Bots have no
/// address, so they are skipped.
fn broadcast(socket: &UdpSocket, world: &World, message: &str) {
    for player in world.players.values() {
        if let Some(address) = player.address {
            let _ = socket.send_to(message.as_bytes(), address);
        }
    }
}

/// A trigger pull from anyone: rate limit it, show it to everybody, then let
/// the damage rules decide whether it hit. `victim == 0` is a declared miss.
///
/// The FIRE goes out here rather than on the next tick: a tracer that lags the
/// bang by up to 50ms is a tracer that starts behind the muzzle.
fn fire_shot(
    world: &mut World,
    socket: &UdpSocket,
    shooter_id: u32,
    victim_id: u32,
    maze: &Maze,
    now: Instant,
) {
    if !world.players.contains_key(&shooter_id) {
        return;
    }
    if !world.shot_clock.allow(shooter_id, now) {
        return; // faster than the weapon fires: dropped, silently
    }
    // Everyone sees the shot, the shooter included, hit or miss.
    let fire = ServerMessage::Fire {
        shooter: shooter_id,
    }
    .encode();
    broadcast(socket, world, &fire);
    if victim_id != 0 {
        resolve_shot(world, shooter_id, victim_id, maze);
    }
}

fn handle_message(
    message: ClientMessage,
    from: SocketAddr,
    socket: &UdpSocket,
    world: &mut World,
    maze: &Maze,
    encoded_maze: &str,
    level: u32,
) {
    let known = world.by_address.get(&from).copied();
    match message {
        ClientMessage::Join { name } => {
            if let Some(player) = known.and_then(|id| world.players.get_mut(&id)) {
                // Duplicate JOIN (lost WELCOME): answer again.
                player.last_seen = Instant::now();
                let welcome = ServerMessage::Welcome {
                    id: player.state.id,
                    level,
                    maze: encoded_maze.to_string(),
                };
                let _ = socket.send_to(welcome.encode().as_bytes(), from);
                return;
            }
            if world.players.len() >= MAX_PLAYERS {
                let _ = socket.send_to(ServerMessage::Full.encode().as_bytes(), from);
                return;
            }
            let id = world.next_id;
            world.next_id += 1;
            let (x, y) = spawn_point(maze, &mut world.spawn_seed);
            world.players.insert(
                id,
                Player {
                    state: PlayerState {
                        id,
                        name: name.clone(),
                        x,
                        y,
                        angle: 0.0,
                        health: 100,
                        score: 0,
                    },
                    address: Some(from),
                    last_seen: Instant::now(),
                    bot: None,
                },
            );
            world.by_address.insert(from, id);
            println!("join: {name} (id {id}) from {from}");
            let welcome = ServerMessage::Welcome {
                id,
                level,
                maze: encoded_maze.to_string(),
            };
            let _ = socket.send_to(welcome.encode().as_bytes(), from);
        }
        ClientMessage::Position { x, y, angle } => {
            if let Some(player) = known.and_then(|id| world.players.get_mut(&id)) {
                player.last_seen = Instant::now();
                // Reject teleports into walls; the client also collides.
                if !maze.is_wall(x as i32, y as i32) {
                    player.state.x = x;
                    player.state.y = y;
                }
                player.state.angle = angle;
            }
        }
        ClientMessage::Shoot { victim } => {
            let Some(shooter_id) = known else {
                return;
            };
            let now = Instant::now();
            if let Some(shooter) = world.players.get_mut(&shooter_id) {
                shooter.last_seen = now;
            }
            fire_shot(world, socket, shooter_id, victim, maze, now);
        }
        ClientMessage::Bye => {
            if let Some(id) = known {
                world.by_address.remove(&from);
                world.shot_clock.forget(id);
                if let Some(player) = world.players.remove(&id) {
                    println!("bye: {}", player.state.name);
                }
            }
        }
    }
}

/// The damage half of a shot: range check, line of sight, respawn and scoring.
/// Only ever called with a real victim id; a miss stops at `fire_shot`.
fn resolve_shot(world: &mut World, shooter_id: u32, victim_id: u32, maze: &Maze) {
    if shooter_id == victim_id {
        return; // no self-frags
    }
    let Some(shooter) = world.players.get(&shooter_id) else {
        return;
    };
    let (sx, sy) = (shooter.state.x, shooter.state.y);

    let Some(target) = world.players.get_mut(&victim_id) else {
        return;
    };
    let distance = ((target.state.x - sx).powi(2) + (target.state.y - sy).powi(2)).sqrt();
    if distance > SHOT_RANGE {
        return;
    }
    // A shot through a wall is either a bug or a cheat, so the server checks
    // the sight line itself rather than trusting the client that claimed it.
    let (tx, ty) = (target.state.x, target.state.y);
    if !line_of_sight(maze, (sx, sy), (tx, ty)) {
        return;
    }
    target.state.health -= SHOT_DAMAGE;
    if target.state.health > 0 {
        return;
    }

    // Killed: respawn the victim somewhere else and credit the shooter.
    let (x, y) = spawn_point(maze, &mut world.spawn_seed);
    let Some(target) = world.players.get_mut(&victim_id) else {
        return;
    };
    target.state.x = x;
    target.state.y = y;
    target.state.health = 100;
    // A bot has to be told, otherwise it keeps walking its old route.
    if let Some(bot) = target.bot.as_mut() {
        bot.respawn(x, y);
    }
    let victim_name = target.state.name.clone();
    if let Some(shooter) = world.players.get_mut(&shooter_id) {
        shooter.state.score += 1;
        println!("frag: {} eliminated {victim_name}", shooter.state.name);
    }
}

/// Center of a pseudo-random open cell.
fn spawn_point(maze: &Maze, seed: &mut u64) -> (f32, f32) {
    let open = maze.open_cells();
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    let (x, y) = open[(*seed % open.len() as u64) as usize];
    (x as f32 + 0.5, y as f32 + 0.5)
}

fn usage() -> String {
    format!(
        "usage: server [--level 1|2|3] [--maze FILE] [--port {DEFAULT_PORT}] [--bots 0..={MAX_BOTS}]

  --level, -l  which generated maze to play, 1 (easy) to 3 (hard)
  --maze,  -m  play a maze saved by the editor instead of a generated level
  --port,  -p  the UDP port to listen on
  --bots,  -b  how many AI opponents to seat
  --help,  -h  show this message"
    )
}

fn parse_args() -> Options {
    let mut options = Options {
        level: 1,
        port: DEFAULT_PORT,
        bots: 0,
        maze_file: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--level" | "-l" => {
                options.level = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|&v| (1..=3).contains(&v))
                    .unwrap_or_else(|| {
                        eprintln!("--level expects 1, 2 or 3");
                        std::process::exit(1);
                    });
            }
            "--port" | "-p" => {
                options.port = args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| {
                    eprintln!("--port expects a number");
                    std::process::exit(1);
                });
            }
            "--bots" | "-b" => {
                let asked: usize = args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| {
                    eprintln!("--bots expects a number");
                    std::process::exit(1);
                });
                // Clamp rather than refuse: one seat stays free for a human.
                options.bots = asked.min(MAX_BOTS);
                if asked > MAX_BOTS {
                    eprintln!("--bots capped at {MAX_BOTS}");
                }
            }
            "--maze" | "-m" => {
                options.maze_file = Some(args.next().unwrap_or_else(|| {
                    eprintln!("--maze expects a file path");
                    std::process::exit(1);
                }));
            }
            "--help" | "-h" => {
                println!("{}", usage());
                std::process::exit(0);
            }
            other => {
                eprintln!("unknown argument '{other}'");
                eprintln!("{}", usage());
                std::process::exit(1);
            }
        }
    }
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_shot_inside_the_interval_is_refused() {
        let mut clock = ShotClock::default();
        let start = Instant::now();
        assert!(clock.allow(1, start));
        assert!(!clock.allow(1, start));
        assert!(!clock.allow(1, start + SHOT_INTERVAL / 2));
        assert!(!clock.allow(1, start + SHOT_INTERVAL - Duration::from_millis(1)));
    }

    #[test]
    fn a_shot_after_the_interval_is_accepted() {
        let mut clock = ShotClock::default();
        let start = Instant::now();
        assert!(clock.allow(1, start));
        assert!(clock.allow(1, start + SHOT_INTERVAL));
        // And the accepted shot restarts the window, it does not slide back.
        assert!(!clock.allow(1, start + SHOT_INTERVAL + Duration::from_millis(10)));
        assert!(clock.allow(1, start + SHOT_INTERVAL * 2));
    }

    #[test]
    fn each_player_has_their_own_window() {
        let mut clock = ShotClock::default();
        let start = Instant::now();
        assert!(clock.allow(1, start));
        assert!(clock.allow(2, start), "one spammer must not mute the others");
        assert!(!clock.allow(1, start));
        assert!(!clock.allow(2, start));
    }

    #[test]
    fn a_forgotten_player_starts_fresh() {
        let mut clock = ShotClock::default();
        let start = Instant::now();
        assert!(clock.allow(7, start));
        clock.forget(7);
        assert!(clock.allow(7, start));
    }
}
