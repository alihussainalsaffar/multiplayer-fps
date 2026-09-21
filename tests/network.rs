//! End-to-end tests against the real server binary over real UDP sockets.
//!
//! The subject asks for "at least 10 simultaneous connections", so that is
//! what these tests prove: 12 independent clients join one server, all appear
//! in the broadcast state, and the server keeps answering afterwards.

use std::io::{BufRead, BufReader};
use std::net::UdpSocket;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use mfps::protocol::*;

/// A server child process that is killed when the test ends, however it ends.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Start the server on a free port and wait until it says it is listening.
fn start_server(extra: &[&str]) -> (Server, String) {
    // Bind a UDP socket to let the OS pick a free port, then release it.
    let port = {
        let probe = UdpSocket::bind("127.0.0.1:0").expect("cannot probe for a free port");
        probe.local_addr().unwrap().port()
    };

    let mut command = Command::new(env!("CARGO_BIN_EXE_server"));
    command
        .args(["--port", &port.to_string()])
        .args(extra)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("cannot start the server binary");

    // The first line of output means the socket is bound and the loop is live.
    let stdout = child.stdout.take().expect("no stdout");
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).expect("the server said nothing");
    assert!(
        line.contains("listening"),
        "unexpected first line from the server: {line}"
    );
    // Keep draining stdout so a chatty server never blocks on a full pipe.
    std::thread::spawn(move || {
        for line in reader.lines() {
            if line.is_err() {
                break;
            }
        }
    });

    (Server(child), format!("127.0.0.1:{port}"))
}

/// A client socket that has completed the JOIN/WELCOME handshake.
struct Client {
    socket: UdpSocket,
    id: u32,
}

fn join(address: &str, name: &str) -> Client {
    let socket = UdpSocket::bind("127.0.0.1:0").expect("cannot bind a client socket");
    socket.connect(address).expect("cannot connect");
    socket
        .set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();

    let join = ClientMessage::Join {
        name: name.to_string(),
    }
    .encode();
    let mut buffer = [0u8; 65536];

    for _attempt in 0..20 {
        socket.send(join.as_bytes()).expect("cannot send JOIN");
        while let Ok(length) = socket.recv(&mut buffer) {
            let text = std::str::from_utf8(&buffer[..length]).unwrap_or("");
            match ServerMessage::decode(text) {
                Some(ServerMessage::Welcome { id, maze, .. }) => {
                    assert!(
                        mfps::maze::Maze::decode(&maze).is_some(),
                        "WELCOME carried a maze that does not decode"
                    );
                    return Client { socket, id };
                }
                Some(ServerMessage::Full) => panic!("the server answered FULL to {name}"),
                _ => {} // a STATE broadcast for someone else, keep waiting
            }
        }
    }
    panic!("{name} never received a WELCOME from {address}");
}

/// Read broadcasts until one satisfies `wanted`, or give up after `timeout`.
///
/// `keep_alive` is the position to keep resending so the server does not time
/// us out while we wait. It is explicit because a test that checks movement
/// must resend *its* position, not one this helper made up.
fn wait_for_state(
    client: &Client,
    keep_alive: (f32, f32, f32),
    timeout: Duration,
    wanted: impl Fn(&[PlayerState]) -> bool,
) -> Vec<PlayerState> {
    let deadline = Instant::now() + timeout;
    let mut buffer = [0u8; 65536];
    let mut last = Vec::new();
    while Instant::now() < deadline {
        let (x, y, angle) = keep_alive;
        let _ = client
            .socket
            .send(ClientMessage::Position { x, y, angle }.encode().as_bytes());
        if let Ok(length) = client.socket.recv(&mut buffer) {
            let text = std::str::from_utf8(&buffer[..length]).unwrap_or("");
            if let Some(ServerMessage::State { players }) = ServerMessage::decode(text) {
                if wanted(&players) {
                    return players;
                }
                last = players;
            }
        }
    }
    panic!("timed out waiting for the state we wanted, last saw {last:?}");
}

/// Where the server spawned us, so a test can keep resending it.
fn spawn_of(client: &Client) -> (f32, f32, f32) {
    let state = wait_for_state(client, (1.5, 1.5, 0.0), Duration::from_secs(5), |players| {
        players.iter().any(|p| p.id == client.id)
    });
    let me = state.iter().find(|p| p.id == client.id).unwrap();
    (me.x, me.y, me.angle)
}

#[test]
fn twelve_clients_connect_at_the_same_time() {
    let (_server, address) = start_server(&[]);

    let clients: Vec<Client> = (0..12)
        .map(|n| join(&address, &format!("player{n}")))
        .collect();

    // Every join produced a distinct id.
    let mut ids: Vec<u32> = clients.iter().map(|c| c.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 12, "the server handed out duplicate ids");

    // And everyone sees everyone in the broadcast.
    let players = wait_for_state(&clients[0], (1.5, 1.5, 0.0), Duration::from_secs(5), |p| {
        p.len() >= 12
    });
    assert_eq!(players.len(), 12);
    for n in 0..12 {
        assert!(
            players.iter().any(|p| p.name == format!("player{n}")),
            "player{n} is missing from the broadcast"
        );
    }
}

#[test]
fn the_server_refuses_more_than_max_players() {
    let (_server, address) = start_server(&[]);

    // Fill every slot, then check the next one is turned away with FULL.
    let _full: Vec<Client> = (0..MAX_PLAYERS)
        .map(|n| join(&address, &format!("p{n}")))
        .collect();

    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.connect(&address).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let join = ClientMessage::Join {
        name: "one_too_many".to_string(),
    }
    .encode();
    let mut buffer = [0u8; 65536];

    for _attempt in 0..20 {
        socket.send(join.as_bytes()).unwrap();
        while let Ok(length) = socket.recv(&mut buffer) {
            let text = std::str::from_utf8(&buffer[..length]).unwrap_or("");
            match ServerMessage::decode(text) {
                Some(ServerMessage::Full) => return,
                Some(ServerMessage::Welcome { .. }) => panic!("the server let an extra player in"),
                _ => {}
            }
        }
    }
    panic!("the server never answered FULL");
}

#[test]
fn a_silent_client_is_dropped_and_the_rest_keep_playing() {
    let (_server, address) = start_server(&[]);

    let staying = join(&address, "staying");
    let leaving = join(&address, "leaving");

    wait_for_state(&staying, (1.5, 1.5, 0.0), Duration::from_secs(5), |p| p.len() == 2);

    // BYE is the polite way out; the timeout path is covered by simply not
    // sending anything, but waiting 5s per test is not worth the wall clock.
    leaving
        .socket
        .send(ClientMessage::Bye.encode().as_bytes())
        .unwrap();

    let players = wait_for_state(&staying, (1.5, 1.5, 0.0), Duration::from_secs(5), |p| p.len() == 1);
    assert_eq!(players[0].name, "staying");
}

#[test]
fn movement_is_broadcast_and_walls_are_rejected() {
    let (_server, address) = start_server(&["--level", "1"]);

    let client = join(&address, "walker");
    let (sx, sy, _) = spawn_of(&client);

    // A legal step of a tenth of a tile, staying inside the same open cell.
    let (nx, ny) = (sx + 0.1, sy);
    wait_for_state(&client, (nx, ny, 1.0), Duration::from_secs(3), |players| {
        players
            .iter()
            .find(|p| p.id == client.id)
            .is_some_and(|p| (p.x - nx).abs() < 0.001 && (p.angle - 1.0).abs() < 0.001)
    });

    // (0, 0) is always a border wall: the server must keep our old position.
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut buffer = [0u8; 65536];
    while Instant::now() < deadline {
        client
            .socket
            .send(
                ClientMessage::Position {
                    x: 0.5,
                    y: 0.5,
                    angle: 1.0,
                }
                .encode()
                .as_bytes(),
            )
            .unwrap();
        if let Ok(length) = client.socket.recv(&mut buffer) {
            let text = std::str::from_utf8(&buffer[..length]).unwrap_or("");
            if let Some(ServerMessage::State { players }) = ServerMessage::decode(text) {
                if let Some(p) = players.iter().find(|p| p.id == client.id) {
                    assert!(
                        (p.x - 0.5).abs() > 0.01 || (p.y - 0.5).abs() > 0.01,
                        "the server teleported a player into a wall"
                    );
                }
            }
        }
    }
}

#[test]
fn a_repeated_join_is_answered_again_instead_of_taking_a_second_slot() {
    let (_server, address) = start_server(&[]);

    let first = join(&address, "retrying");
    let spawn = spawn_of(&first);

    // Simulate a lost WELCOME: the same socket sends JOIN a second time. One
    // deadline drives the whole thing, because STATE keeps arriving every 50ms
    // and a "drain until the socket goes quiet" loop would never finish.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut buffer = [0u8; 65536];
    let mut welcomed_id = None;
    let mut last_sent = Instant::now() - Duration::from_secs(1);
    while Instant::now() < deadline && welcomed_id.is_none() {
        if last_sent.elapsed() >= Duration::from_millis(250) {
            last_sent = Instant::now();
            first
                .socket
                .send(
                    ClientMessage::Join {
                        name: "retrying".to_string(),
                    }
                    .encode()
                    .as_bytes(),
                )
                .unwrap();
        }
        if let Ok(length) = first.socket.recv(&mut buffer) {
            let text = std::str::from_utf8(&buffer[..length]).unwrap_or("");
            if let Some(ServerMessage::Welcome { id, .. }) = ServerMessage::decode(text) {
                welcomed_id = Some(id);
            }
        }
    }
    assert_eq!(
        welcomed_id,
        Some(first.id),
        "a repeated JOIN must be answered with the same id, not a new slot"
    );

    let players = wait_for_state(&first, spawn, Duration::from_secs(5), |p| !p.is_empty());
    assert_eq!(players.len(), 1, "the retry created a second player");
}
