//! Game server: a thin UDP shell around `mfps::server::World`.
//!
//! Single-threaded on purpose: one loop drains the socket, steps the world at
//! a fixed 60 Hz and sends what it produces (snapshots go out at 30 Hz). All
//! the rules live in the library, where they are unit tested without a socket.
//!
//! Run `server --help` for the options.

use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use mfps::game::arena::{arena_map, ArenaSize};
use mfps::game::{GameMode, Map, Theme};
use mfps::protocol::{ClientMessage, ServerMessage, DEFAULT_PORT, MAX_PLAYERS};
use mfps::server::{default_frag_limit, BotSkill, Config, Outgoing, World, TICK_RATE};

/// After a stall longer than this (a suspended laptop, a debugger), the
/// simulation jumps ahead instead of replaying every missed step at once.
const MAX_CATCH_UP: f64 = 0.5;

struct Options {
    level: u32,
    /// A map made in the editor, played instead of a generated level.
    maze_file: Option<String>,
    /// A symmetric arena generated on the spot, and its seed.
    arena: Option<ArenaSize>,
    seed: Option<u64>,
    theme: Option<Theme>,
    port: u16,
    bots: usize,
    config: Config,
}

fn main() {
    let options = parse_args();
    // Without --seed each arena is a new one.
    let seed = options.seed.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64)
    });
    let (mut map, level) = match (&options.maze_file, options.arena) {
        (Some(path), _) => match Map::load_from_file(path) {
            // Level 0: not one of the generated levels.
            Ok(map) => (map, 0),
            Err(error) => fail(&format!("cannot use that map: {error}")),
        },
        (None, Some(size)) => (
            arena_map(size, seed, options.theme.unwrap_or(Theme::Facility)),
            0,
        ),
        (None, None) => (Map::generated(options.level), options.level),
    };
    if let Some(theme) = options.theme {
        if theme != map.theme {
            map.theme = theme;
            // Re-dress it: the old theme's props may have no model in the new one.
            map.decorate(seed);
        }
    }

    let socket = UdpSocket::bind(("0.0.0.0", options.port))
        .unwrap_or_else(|error| fail(&format!("cannot bind UDP port {}: {error}", options.port)));
    socket
        .set_nonblocking(true)
        .unwrap_or_else(|error| fail(&format!("cannot make the socket non-blocking: {error}")));
    // The real port: `--port 0` lets the OS pick one, which the tests use to
    // run servers side by side without racing for a free port.
    let port = socket.local_addr().map_or(options.port, |a| a.port());

    let config = options.config;
    // The first line, and "listening on" with the port, are what the test
    // harness waits for.
    println!(
        "maze-wars server: {} on '{}' (level {level}, {} theme, frag limit {}, {} min), listening on 0.0.0.0:{port}",
        config.mode.title(),
        map.name,
        map.theme.code(),
        config.frag_limit,
        config.time_limit / 60.0,
    );

    let mut world = World::new(map, config);
    world.add_bots(options.bots, 0.0);
    run(&socket, &mut world);
}

fn run(socket: &UdpSocket, world: &mut World) -> ! {
    let start = Instant::now();
    let step = 1.0 / TICK_RATE;
    let mut simulated = 0.0;
    let mut buffer = [0u8; 4096];

    loop {
        let now = start.elapsed().as_secs_f64();
        loop {
            match socket.recv_from(&mut buffer) {
                Ok((length, from)) => {
                    let message = std::str::from_utf8(&buffer[..length])
                        .ok()
                        .and_then(ClientMessage::decode);
                    if let Some(message) = message {
                        let out = world.handle(from, message, now);
                        send(socket, world, out);
                    }
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                // Windows reports an earlier send to a closed port as an error
                // on the next receive; it says nothing about this datagram.
                Err(_) => continue,
            }
        }

        if now - simulated > MAX_CATCH_UP {
            simulated = now - step;
        }
        while simulated + step <= now {
            simulated += step;
            let out = world.tick(simulated);
            send(socket, world, out);
        }

        for line in world.take_log() {
            println!("{line}");
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn send(socket: &UdpSocket, world: &World, out: Vec<Outgoing>) {
    for outgoing in out {
        match outgoing {
            Outgoing::To(address, message) => send_one(socket, address, &message),
            Outgoing::Broadcast(message) => {
                // Encoded once, whatever the number of clients.
                let text = message.encode();
                for address in world.client_addresses() {
                    let _ = socket.send_to(text.as_bytes(), address);
                }
            }
        }
    }
}

fn send_one(socket: &UdpSocket, address: SocketAddr, message: &ServerMessage) {
    // A failed send is a lost datagram, which the protocol already survives.
    let _ = socket.send_to(message.encode().as_bytes(), address);
}

fn usage() -> String {
    format!(
        "usage: server [options]

  --mode, -M MODE         dm (deathmatch, default), tdm (team deathmatch)
                          or lms (last man standing)
  --level, -l N           generated maze, 1 (small, open) to 3 (large, twisty);
                          default 1
  --maze, -m FILE         play a map made in the editor instead
  --arena, -a SIZE        play a generated symmetric arena: small, medium
                          or large
  --seed N                the arena's seed (default: a new one each run)
  --theme, -t THEME       classic, facility, dungeon or neon; overrides the
                          map's own look
  --bots, -b N            AI opponents to seat, 0 to {max_bots} (one seat always
                          stays free for a human); default 0
  --bot-skill, -s SKILL   easy, normal (default) or hard
  --frag-limit, -f N      frags to win (rounds in lms); default 25, lms 5;
                          0 for none
  --time-limit, -T MIN    minutes a match lasts at most; default 10
  --warmup, -w SECONDS    warmup before the match (free play, kills don't
                          count, quick protected respawns), 5 to 120;
                          default 30
  --port, -p PORT         UDP port to listen on (0: any free one);
                          default {DEFAULT_PORT}
  --help, -h              show this message",
        max_bots = MAX_PLAYERS - 1
    )
}

fn parse_args() -> Options {
    let mut options = Options {
        level: 1,
        maze_file: None,
        arena: None,
        seed: None,
        theme: None,
        port: DEFAULT_PORT,
        bots: 0,
        config: Config::default(),
    };
    let mut frag_limit = None;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let mut value = |what: &str| {
            args.next()
                .unwrap_or_else(|| fail(&format!("{flag} expects {what}")))
        };
        match flag.as_str() {
            "--mode" | "-M" => {
                options.config.mode = GameMode::from_code(&value("dm, tdm or lms"))
                    .unwrap_or_else(|| fail("--mode expects dm, tdm or lms"));
            }
            "--level" | "-l" => {
                options.level = value("1, 2 or 3")
                    .parse()
                    .ok()
                    .filter(|l| (1..=3).contains(l))
                    .unwrap_or_else(|| fail("--level expects 1, 2 or 3"));
            }
            "--maze" | "-m" => options.maze_file = Some(value("a file path")),
            "--arena" | "-a" => {
                options.arena = Some(
                    ArenaSize::from_code(&value("small, medium or large"))
                        .unwrap_or_else(|| fail("--arena expects small, medium or large")),
                );
            }
            "--seed" => {
                options.seed = Some(
                    value("a number")
                        .parse()
                        .unwrap_or_else(|_| fail("--seed expects a whole number")),
                );
            }
            "--theme" | "-t" => {
                options.theme =
                    Some(Theme::from_code(&value("a theme")).unwrap_or_else(|| {
                        fail("--theme expects classic, facility, dungeon or neon")
                    }));
            }
            "--bots" | "-b" => {
                let asked: usize = value("a number")
                    .parse()
                    .unwrap_or_else(|_| fail("--bots expects a number"));
                // Clamp rather than refuse: one seat stays free for a human.
                options.bots = asked.min(MAX_PLAYERS - 1);
                if asked > options.bots {
                    eprintln!("--bots capped at {}", options.bots);
                }
            }
            "--bot-skill" | "-s" => {
                options.config.bot_skill = BotSkill::from_code(&value("a skill"))
                    .unwrap_or_else(|| fail("--bot-skill expects easy, normal or hard"));
            }
            "--frag-limit" | "-f" => {
                frag_limit = Some(
                    value("a number")
                        .parse::<i32>()
                        .ok()
                        .filter(|&n| n >= 0)
                        .unwrap_or_else(|| fail("--frag-limit expects a number, 0 or more")),
                );
            }
            "--time-limit" | "-T" => {
                let minutes: f32 = value("minutes")
                    .parse()
                    .ok()
                    .filter(|&m: &f32| m.is_finite() && m > 0.0)
                    .unwrap_or_else(|| fail("--time-limit expects a number of minutes above 0"));
                options.config.time_limit = minutes * 60.0;
            }
            "--warmup" | "-w" => {
                let (low, high) = mfps::game::WARMUP_RANGE;
                options.config.warmup = value("seconds")
                    .parse()
                    .ok()
                    .filter(|s: &f32| (low..=high).contains(s))
                    .unwrap_or_else(|| fail(&format!("--warmup expects {low} to {high} seconds")));
            }
            "--port" | "-p" => {
                options.port = value("a port number")
                    .parse()
                    .unwrap_or_else(|_| fail("--port expects a number from 0 to 65535"));
            }
            "--help" | "-h" => {
                println!("{}", usage());
                std::process::exit(0);
            }
            other => fail(&format!("unknown argument '{other}'\n\n{}", usage())),
        }
    }
    options.config.frag_limit =
        frag_limit.unwrap_or_else(|| default_frag_limit(options.config.mode));
    options
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}
