//! The game server: one UDP socket, one loop, and the truth about every player.
//!
//! Run it with `cargo run --release --bin server -- --level 2` (level 1, 2 or 3).

use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant, SystemTime};

use maze_wars::maze::Maze;
use maze_wars::protocol::{ClientMsg, PlayerState, ServerMsg, MAX_PLAYERS, PORT};

/// How often everyone gets the state of the game (about 30 times a second).
const SEND_EVERY: Duration = Duration::from_millis(33);
/// A player we have not heard from for this long has left.
const TIMEOUT: Duration = Duration::from_secs(5);
/// Time between two shots of the same player.
const RELOAD: Duration = Duration::from_millis(500);
/// A shot hits a player whose centre passes this close to the shot.
const HIT_RADIUS: f32 = 0.3;

struct Player {
    id: u32,
    name: String,
    x: f32,
    y: f32,
    yaw: f32,
    score: u32,
    life: u32,
    last_seen: Instant,
    last_shot: Option<Instant>,
}

struct Server {
    socket: UdpSocket,
    maze: Maze,
    level: u32,
    /// Players are found by the address their messages come from.
    players: HashMap<SocketAddr, Player>,
    next_id: u32,
    seed: u64,
}

fn main() {
    let level = level_from_args();
    let socket = UdpSocket::bind(("0.0.0.0", PORT)).expect("cannot open UDP port 34254 (is a server already running?)");
    socket.set_nonblocking(true).expect("cannot make the socket non-blocking");
    println!("Maze Wars server: level {level}, listening on 0.0.0.0:{PORT}");

    let seed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
    let mut server = Server { socket, maze: Maze::level(level), level, players: HashMap::new(), next_id: 1, seed };
    let mut last_send = Instant::now();
    let mut buffer = [0u8; 2048];

    loop {
        // 1. Read every message that is waiting.
        while let Ok((length, from)) = server.socket.recv_from(&mut buffer) {
            let text = String::from_utf8_lossy(&buffer[..length]);
            if let Some(msg) = ClientMsg::decode(&text) {
                server.handle(from, msg);
            }
        }
        // 2. Forget players that went quiet.
        server.players.retain(|_, p| {
            let alive = p.last_seen.elapsed() < TIMEOUT;
            if !alive {
                println!("leave: {} (timed out)", p.name);
            }
            alive
        });
        // 3. Tell everyone where everyone is.
        if last_send.elapsed() >= SEND_EVERY {
            last_send = Instant::now();
            server.broadcast(&ServerMsg::State(server.state()));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// `--level N` from the command line, 1 by default.
fn level_from_args() -> u32 {
    let args: Vec<String> = std::env::args().collect();
    match args.iter().position(|a| a == "--level") {
        Some(i) => args.get(i + 1).and_then(|n| n.parse().ok()).filter(|n| (1..=3).contains(n)).unwrap_or_else(|| {
            eprintln!("--level must be 1, 2 or 3");
            std::process::exit(1);
        }),
        None => 1,
    }
}

impl Server {
    fn handle(&mut self, from: SocketAddr, msg: ClientMsg) {
        if let Some(player) = self.players.get_mut(&from) {
            player.last_seen = Instant::now();
        }
        match msg {
            ClientMsg::Join { name } => self.join(from, name),
            ClientMsg::Pos { x, y, yaw, life } => {
                let maze = &self.maze;
                if let Some(p) = self.players.get_mut(&from) {
                    // Only positions from the current life, and never inside a wall.
                    if life == p.life && maze.is_free(x, y) {
                        (p.x, p.y, p.yaw) = (x, y, yaw);
                    }
                }
            }
            ClientMsg::Shoot => self.shoot(from),
        }
    }

    fn join(&mut self, from: SocketAddr, name: String) {
        // Already here: our WELCOME was lost, so send it again.
        if let Some(p) = self.players.get(&from) {
            let welcome = ServerMsg::Welcome { id: p.id, level: self.level };
            self.send(from, &welcome);
            return;
        }
        if self.players.len() >= MAX_PLAYERS {
            self.send(from, &ServerMsg::Full);
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let (x, y, yaw) = self.random_spot();
        println!("join: {name} (id {id}) from {from}");
        self.players.insert(from, Player { id, name, x, y, yaw, score: 0, life: 1, last_seen: Instant::now(), last_shot: None });
        self.send(from, &ServerMsg::Welcome { id, level: self.level });
    }

    /// The server decides who was hit: the client only says "I fired".
    fn shoot(&mut self, from: SocketAddr) {
        let Some(shooter) = self.players.get(&from) else { return };
        if shooter.last_shot.is_some_and(|t| t.elapsed() < RELOAD) {
            return;
        }
        let (sx, sy, dir) = (shooter.x, shooter.y, (shooter.yaw.cos(), shooter.yaw.sin()));
        let wall = self.distance_to_wall(sx, sy, dir);

        // The closest player in front of the shooter, near the line, before the wall.
        let mut victim: Option<(SocketAddr, f32)> = None;
        for (addr, p) in &self.players {
            if *addr == from {
                continue;
            }
            let (dx, dy) = (p.x - sx, p.y - sy);
            let along = dx * dir.0 + dy * dir.1;
            let aside = (dx * dir.1 - dy * dir.0).abs();
            if along > 0.0 && along < wall && aside < HIT_RADIUS && victim.is_none_or(|(_, best)| along < best) {
                victim = Some((*addr, along));
            }
        }

        let shooter = self.players.get_mut(&from).expect("shooter exists");
        shooter.last_shot = Some(Instant::now());
        let Some((victim_addr, _)) = victim else { return };
        shooter.score += 1;
        let (shooter_id, shooter_name) = (shooter.id, shooter.name.clone());

        let (x, y, yaw) = self.random_spot();
        let victim = self.players.get_mut(&victim_addr).expect("victim exists");
        (victim.x, victim.y, victim.yaw) = (x, y, yaw);
        victim.life += 1;
        println!("kill: {shooter_name} shot {}", victim.name);
        let kill = ServerMsg::Kill { shooter: shooter_id, victim: victim.id };
        self.broadcast(&kill);
    }

    /// Walk along the shot in small steps until it reaches a wall.
    fn distance_to_wall(&self, x: f32, y: f32, dir: (f32, f32)) -> f32 {
        let mut distance = 0.0;
        while distance < 50.0 {
            distance += 0.05;
            let (px, py) = (x + dir.0 * distance, y + dir.1 * distance);
            if self.maze.is_wall(px.floor() as i32, py.floor() as i32) {
                break;
            }
        }
        distance
    }

    /// A random floor cell (a simple xorshift random number generator),
    /// facing the longest open corridor so you don't start nose to a wall.
    fn random_spot(&mut self) -> (f32, f32, f32) {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        let cells = self.maze.open_cells();
        let (x, y) = cells[(self.seed % cells.len() as u64) as usize];
        let yaw = [0.0, 0.5, 1.0, 1.5]
            .map(|turn: f32| turn * std::f32::consts::PI)
            .into_iter()
            .max_by(|a, b| self.distance_to_wall(x, y, (a.cos(), a.sin())).total_cmp(&self.distance_to_wall(x, y, (b.cos(), b.sin()))))
            .unwrap_or(0.0);
        (x, y, yaw)
    }

    fn state(&self) -> Vec<PlayerState> {
        let mut list: Vec<PlayerState> = self
            .players
            .values()
            .map(|p| PlayerState { id: p.id, name: p.name.clone(), x: p.x, y: p.y, yaw: p.yaw, score: p.score, life: p.life })
            .collect();
        list.sort_by_key(|p| p.id);
        list
    }

    fn send(&self, to: SocketAddr, msg: &ServerMsg) {
        let _ = self.socket.send_to(msg.encode().as_bytes(), to);
    }

    fn broadcast(&self, msg: &ServerMsg) {
        let text = msg.encode();
        for addr in self.players.keys() {
            let _ = self.socket.send_to(text.as_bytes(), addr);
        }
    }
}
