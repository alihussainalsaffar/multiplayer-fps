//! Game server: single-threaded UDP, accepts up to MAX_PLAYERS clients
//! and broadcasts the world state 20 times per second.
//!
//! Usage: cargo run --bin server [-- --level 1|2|3] [--port 34254]

use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use mfps::maze::{generate, Maze};
use mfps::protocol::*;

const TICK: Duration = Duration::from_millis(50); // 20 broadcasts per second
const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);
const SHOT_DAMAGE: i32 = 34;
const SHOT_RANGE: f32 = 25.0;

struct Player {
    state: PlayerState,
    last_seen: Instant,
}

fn main() {
    let (level, port) = parse_args();
    let maze = generate(level);
    let encoded_maze = maze.encode();

    let socket = UdpSocket::bind(("0.0.0.0", port)).expect("cannot bind the server port");
    socket
        .set_nonblocking(true)
        .expect("cannot switch the socket to non-blocking");

    println!("maze-wars server: level {level}, listening on 0.0.0.0:{port}");

    let mut players: HashMap<SocketAddr, Player> = HashMap::new();
    let mut next_id: u32 = 1;
    let mut spawn_seed: u64 = 0x1234_5678;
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
                &mut players,
                &mut next_id,
                &maze,
                &encoded_maze,
                level,
                &mut spawn_seed,
            );
        }

        // Drop silent clients.
        let now = Instant::now();
        players.retain(|address, player| {
            let alive = now.duration_since(player.last_seen) < CLIENT_TIMEOUT;
            if !alive {
                println!("timeout: {} ({address})", player.state.name);
            }
            alive
        });

        // Broadcast the state.
        if now.duration_since(last_broadcast) >= TICK {
            last_broadcast = now;
            let state = ServerMessage::State {
                players: players.values().map(|p| p.state.clone()).collect(),
            }
            .encode();
            for address in players.keys() {
                let _ = socket.send_to(state.as_bytes(), address);
            }
        }

        std::thread::sleep(Duration::from_millis(2));
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_message(
    message: ClientMessage,
    from: SocketAddr,
    socket: &UdpSocket,
    players: &mut HashMap<SocketAddr, Player>,
    next_id: &mut u32,
    maze: &Maze,
    encoded_maze: &str,
    level: u32,
    spawn_seed: &mut u64,
) {
    match message {
        ClientMessage::Join { name } => {
            if let Some(player) = players.get_mut(&from) {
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
            if players.len() >= MAX_PLAYERS {
                let _ = socket.send_to(ServerMessage::Full.encode().as_bytes(), from);
                return;
            }
            let id = *next_id;
            *next_id += 1;
            let (x, y) = spawn_point(maze, spawn_seed);
            let player = Player {
                state: PlayerState {
                    id,
                    name: name.clone(),
                    x,
                    y,
                    angle: 0.0,
                    health: 100,
                    score: 0,
                },
                last_seen: Instant::now(),
            };
            players.insert(from, player);
            println!("join: {name} (id {id}) from {from}");
            let welcome = ServerMessage::Welcome {
                id,
                level,
                maze: encoded_maze.to_string(),
            };
            let _ = socket.send_to(welcome.encode().as_bytes(), from);
        }
        ClientMessage::Position { x, y, angle } => {
            if let Some(player) = players.get_mut(&from) {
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
            let Some(shooter) = players.get(&from) else {
                return;
            };
            let shooter_id = shooter.state.id;
            let (sx, sy) = (shooter.state.x, shooter.state.y);

            let Some(target) = players.values_mut().find(|p| p.state.id == victim) else {
                return;
            };
            let distance =
                ((target.state.x - sx).powi(2) + (target.state.y - sy).powi(2)).sqrt();
            if target.state.id == shooter_id || distance > SHOT_RANGE {
                return;
            }
            target.state.health -= SHOT_DAMAGE;
            if target.state.health <= 0 {
                let (x, y) = spawn_point(maze, spawn_seed);
                target.state.x = x;
                target.state.y = y;
                target.state.health = 100;
                let victim_name = target.state.name.clone();
                if let Some(shooter) = players.values_mut().find(|p| p.state.id == shooter_id)
                {
                    shooter.state.score += 1;
                    println!("frag: {} eliminated {victim_name}", shooter.state.name);
                }
            }
        }
        ClientMessage::Bye => {
            if let Some(player) = players.remove(&from) {
                println!("bye: {}", player.state.name);
            }
        }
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

fn parse_args() -> (u32, u16) {
    let mut level = 1;
    let mut port = DEFAULT_PORT;
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--level" | "-l" => {
                level = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|&v| (1..=3).contains(&v))
                    .unwrap_or_else(|| {
                        eprintln!("--level expects 1, 2 or 3");
                        std::process::exit(1);
                    });
            }
            "--port" | "-p" => {
                port = args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| {
                    eprintln!("--port expects a number");
                    std::process::exit(1);
                });
            }
            other => {
                eprintln!("unknown argument '{other}'");
                eprintln!("usage: server [--level 1|2|3] [--port {DEFAULT_PORT}]");
                std::process::exit(1);
            }
        }
    }
    (level, port)
}
