//! End-to-end tests against the real server binary over real UDP sockets.
//!
//! The subject asks for "at least 10 simultaneous connections", so that is
//! what these prove first: 12 independent clients join one server and all
//! appear in the snapshots. The rest check the protocol from the outside:
//! the server is full at MAX_PLAYERS, BYE and retried JOINs behave, bad
//! movement is refused, a shot is broadcast and hits, and PING is answered.

use std::io::{BufRead, BufReader};
use std::net::UdpSocket;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use mfps::game::{Map, Weapon, EYE_HEIGHT};
use mfps::protocol::*;

/// A server child process that is killed when the test ends, however it ends.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Start the server on a port of the OS's choosing and wait until it says
/// it is listening, and where. (Probing for a free port and handing it over
/// races: tests run in parallel and the OS may hand the same one out twice.)
fn start_server(extra: &[&str]) -> (Server, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_server"))
        .args(["--port", "0"])
        .args(extra)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("cannot start the server binary");

    // The first line means the socket is bound and the loop is live.
    let stdout = child.stdout.take().expect("no stdout");
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .expect("the server said nothing");
    let port: u16 = line
        .trim_end()
        .split_once("listening on ")
        .and_then(|(_, at)| at.rsplit(':').next()?.parse().ok())
        .unwrap_or_else(|| {
            let mut errors = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                let _ = std::io::Read::read_to_string(&mut stderr, &mut errors);
            }
            panic!("unexpected first line from the server: {line:?} {errors}");
        });
    // Keep draining stdout so a chatty server never blocks on a full pipe.
    std::thread::spawn(move || for _ in reader.lines().map_while(Result::ok) {});

    (Server(child), format!("127.0.0.1:{port}"))
}

/// A client socket that has completed the JOIN/WELCOME handshake.
struct Client {
    socket: UdpSocket,
    id: u32,
    map: Map,
}

impl Client {
    fn send(&self, message: ClientMessage) {
        self.socket
            .send(message.encode().as_bytes())
            .expect("cannot send");
    }

    /// The next datagram that decodes, if one arrives before the read timeout.
    fn receive(&self) -> Option<ServerMessage> {
        let mut buffer = [0u8; 65536];
        let length = self.socket.recv(&mut buffer).ok()?;
        ServerMessage::decode(std::str::from_utf8(&buffer[..length]).ok()?)
    }

    /// Read until a snapshot satisfies `wanted`, pinging now and then so the
    /// server does not time us out (a PING moves nobody, unlike a POS).
    fn wait_for_snapshot(&self, timeout: Duration, wanted: impl Fn(&Snapshot) -> bool) -> Snapshot {
        let deadline = Instant::now() + timeout;
        let mut last_ping = Instant::now() - Duration::from_secs(1);
        let mut last = None;
        while Instant::now() < deadline {
            if last_ping.elapsed() > Duration::from_millis(250) {
                last_ping = Instant::now();
                self.send(ClientMessage::Ping { stamp: 1, rtt: 0 });
            }
            if let Some(ServerMessage::Snapshot(snap)) = self.receive() {
                if wanted(&snap) {
                    return *snap;
                }
                last = Some(snap);
            }
        }
        panic!("timed out waiting for the snapshot we wanted, last saw {last:?}");
    }

    fn me(&self, snap: &Snapshot) -> Option<PlayerSnap> {
        snap.players.iter().find(|p| p.id == self.id).cloned()
    }

    /// Where the server has us now.
    fn position(&self) -> (f32, f32) {
        let snap = self.wait_for_snapshot(Duration::from_secs(5), |s| self.me(s).is_some());
        let me = self.me(&snap).unwrap();
        (me.x, me.y)
    }
}

fn join(address: &str, name: &str) -> Client {
    let socket = UdpSocket::bind("127.0.0.1:0").expect("cannot bind a client socket");
    socket.connect(address).expect("cannot connect");
    socket
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let join = ClientMessage::Join {
        name: name.to_string(),
        skin: 1,
    }
    .encode();
    let mut buffer = [0u8; 65536];

    // Resend until answered, as a real client does: UDP may lose the JOIN
    // or the WELCOME. Other traffic (snapshots) is skipped over.
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        socket.send(join.as_bytes()).expect("cannot send JOIN");
        let wait = Instant::now() + Duration::from_millis(500);
        while Instant::now() < wait {
            let Ok(length) = socket.recv(&mut buffer) else {
                continue;
            };
            let text = std::str::from_utf8(&buffer[..length]).unwrap_or("");
            match ServerMessage::decode(text) {
                Some(ServerMessage::Welcome {
                    protocol, id, map, ..
                }) => {
                    assert_eq!(protocol, PROTOCOL_VERSION);
                    assert!(
                        !map.maze.open_cells().is_empty(),
                        "WELCOME carried an empty map"
                    );
                    return Client {
                        socket,
                        id,
                        map: *map,
                    };
                }
                Some(ServerMessage::Full) => panic!("the server answered FULL to {name}"),
                _ => {}
            }
        }
    }
    panic!("{name} never received a WELCOME from {address}");
}

#[test]
fn twelve_clients_connect_at_the_same_time() {
    let (_server, address) = start_server(&[]);
    let clients: Vec<Client> = (0..12)
        .map(|n| join(&address, &format!("player{n}")))
        .collect();

    let mut ids: Vec<u32> = clients.iter().map(|c| c.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 12, "the server handed out duplicate ids");

    // Everyone sees everyone. The other eleven must not time out meanwhile.
    for client in &clients[1..] {
        client.send(ClientMessage::Ping { stamp: 0, rtt: 0 });
    }
    let snap = clients[0].wait_for_snapshot(Duration::from_secs(5), |s| s.players.len() >= 12);
    assert_eq!(snap.players.len(), 12);
    for n in 0..12 {
        let name = format!("player{n}");
        let player = snap.players.iter().find(|p| p.name == name);
        let player = player.unwrap_or_else(|| panic!("{name} is missing from the snapshot"));
        assert!(player.alive() && player.flags & FLAG_BOT == 0);
    }
}

#[test]
fn the_server_refuses_more_than_max_players() {
    let (_server, address) = start_server(&[]);
    // Fill every seat, then check the next one is turned away with FULL.
    let _seated: Vec<Client> = (0..MAX_PLAYERS)
        .map(|n| join(&address, &format!("p{n}")))
        .collect();

    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.connect(&address).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let join = ClientMessage::Join {
        name: "one_too_many".into(),
        skin: 0,
    }
    .encode();
    let mut buffer = [0u8; 65536];
    for _attempt in 0..20 {
        socket.send(join.as_bytes()).unwrap();
        while let Ok(length) = socket.recv(&mut buffer) {
            match ServerMessage::decode(std::str::from_utf8(&buffer[..length]).unwrap_or("")) {
                Some(ServerMessage::Full) => return,
                Some(ServerMessage::Welcome { .. }) => panic!("the server let an extra player in"),
                _ => {}
            }
        }
    }
    panic!("the server never answered FULL");
}

#[test]
fn bye_removes_a_player_and_the_rest_keep_playing() {
    let (_server, address) = start_server(&[]);
    let staying = join(&address, "staying");
    let leaving = join(&address, "leaving");
    staying.wait_for_snapshot(Duration::from_secs(5), |s| s.players.len() == 2);

    leaving.send(ClientMessage::Bye);
    let snap = staying.wait_for_snapshot(Duration::from_secs(5), |s| s.players.len() == 1);
    assert_eq!(snap.players[0].name, "staying");
}

#[test]
fn a_repeated_join_is_answered_again_instead_of_taking_a_second_seat() {
    let (_server, address) = start_server(&[]);
    let first = join(&address, "retrying");

    // A lost WELCOME: the same socket sends JOIN again. One deadline drives
    // the whole thing, because snapshots keep arriving all the while.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut welcomed = None;
    let mut last_sent = Instant::now() - Duration::from_secs(1);
    while Instant::now() < deadline && welcomed.is_none() {
        if last_sent.elapsed() >= Duration::from_millis(250) {
            last_sent = Instant::now();
            first.send(ClientMessage::Join {
                name: "retrying".into(),
                skin: 1,
            });
        }
        if let Some(ServerMessage::Welcome { id, .. }) = first.receive() {
            welcomed = Some(id);
        }
    }
    assert_eq!(
        welcomed,
        Some(first.id),
        "a repeated JOIN must be answered with the same id"
    );

    let snap = first.wait_for_snapshot(Duration::from_secs(5), |s| !s.players.is_empty());
    assert_eq!(snap.players.len(), 1, "the retry created a second player");
}

#[test]
fn movement_is_broadcast_and_stale_or_impossible_moves_are_refused() {
    let (_server, address) = start_server(&["--level", "1"]);
    let client = join(&address, "walker");
    let (sx, sy) = client.position();
    let pos = |seq, x, y| ClientMessage::Input {
        stance: mfps::game::Stance::Stand,
        lift: 0.0,
        aim: false,
        gait: mfps::game::Gait::Run,
        mount: false,
        seq,
        x,
        y,
        yaw: 1.0,
        pitch: 0.0,
    };
    let at = |snap: &Snapshot, x: f32, y: f32| {
        client
            .me(snap)
            .is_some_and(|p| (p.x - x).abs() < 0.001 && (p.y - y).abs() < 0.001)
    };

    // A legal step of a tenth of a tile, inside the spawn cell.
    client.send(pos(10, sx + 0.1, sy));
    let snap = client.wait_for_snapshot(Duration::from_secs(3), |s| at(s, sx + 0.1, sy));
    assert!((client.me(&snap).unwrap().yaw - 1.0).abs() < 0.001);

    // A late datagram with an older sequence number must not drag us back.
    client.send(pos(9, sx, sy));
    // A teleport to the farthest open cell, right after a legal step.
    let far = client
        .map
        .maze
        .open_cells()
        .into_iter()
        .map(|(x, y)| (x as f32 + 0.5, y as f32 + 0.5))
        .max_by(|a, b| {
            let da = (a.0 - sx).hypot(a.1 - sy);
            let db = (b.0 - sx).hypot(b.1 - sy);
            da.total_cmp(&db)
        })
        .unwrap();
    client.send(pos(11, sx + 0.15, sy));
    client.send(pos(12, far.0, far.1));
    // (0, 0) is always a border wall.
    client.send(pos(13, 0.5, 0.5));

    let deadline = Instant::now() + Duration::from_millis(800);
    let mut checked = 0;
    while Instant::now() < deadline {
        if let Some(ServerMessage::Snapshot(snap)) = client.receive() {
            let me = client.me(&snap).unwrap();
            assert!(
                (me.x - sx).abs() > 0.01 || (me.y - sy).abs() > 0.01,
                "a stale POS was applied"
            );
            assert!(
                me.x.hypot(me.y) > 1.0,
                "the server moved a player into a wall"
            );
            assert!(
                (me.x - far.0).hypot(me.y - far.1) > 1.0,
                "the server accepted a teleport"
            );
            checked += 1;
        }
    }
    assert!(checked > 5, "too few snapshots to judge ({checked})");
}

/// A straight corridor: whoever spawns at one end sees whoever is at the other.
const CORRIDOR: &str =
    "#########\n#.......#\n#.......#\n#########\n@spawn 1 1\n@spawn 7 1\n@pickup armor 4 2\n";

#[test]
fn a_fire_is_broadcast_as_a_shot_and_a_hit_arrives_in_a_later_snapshot() {
    let path = std::env::temp_dir().join(format!("mfps-corridor-{}.map", std::process::id()));
    std::fs::write(&path, CORRIDOR).unwrap();
    let (_server, address) = start_server(&["--maze", path.to_str().unwrap()]);
    let shooter = join(&address, "shooter");
    let target = join(&address, "target");

    // Spawn protection must run out first; the match is still in warmup
    // then, where fights happen but do not score.
    std::thread::sleep(Duration::from_secs_f32(mfps::game::SPAWN_PROTECTION + 0.2));
    target.send(ClientMessage::Ping { stamp: 0, rtt: 0 });
    let snap = shooter.wait_for_snapshot(Duration::from_secs(3), |s| s.players.len() == 2);
    let me = shooter.me(&snap).unwrap();
    let them = target.me(&snap).unwrap();
    let (dx, dy) = (them.x - me.x, them.y - me.y);
    let yaw = dy.atan2(dx);
    let pitch = (0.3 - EYE_HEIGHT).atan2(dx.hypot(dy));

    // The pistol is the accurate one; give it a moment to come up.
    shooter.send(ClientMessage::Switch {
        weapon: Weapon::Pistol,
    });
    std::thread::sleep(Duration::from_millis(350));
    shooter.send(ClientMessage::Fire {
        yaw,
        pitch,
        view_ms: 0,
    });

    let deadline = Instant::now() + Duration::from_secs(3);
    let (mut shot, mut hit) = (None, None);
    while Instant::now() < deadline && (shot.is_none() || hit.is_none()) {
        match shooter.receive() {
            Some(ServerMessage::Shot(s)) => shot = Some(s),
            Some(ServerMessage::Snapshot(snap)) => {
                hit = hit.or(snap.events.iter().find_map(|e| match e.event {
                    Event::Hit {
                        shooter: from,
                        victim,
                        damage,
                        ..
                    } if from == shooter.id => Some((victim, damage)),
                    _ => None,
                }));
            }
            _ => {}
        }
    }
    let _ = std::fs::remove_file(&path);
    let shot = shot.expect("no SHOT was broadcast");
    assert_eq!((shot.shooter, shot.weapon), (shooter.id, Weapon::Pistol));
    assert!((shot.origin.0 - me.x).abs() < 0.01 && (shot.origin.2 - me.y).abs() < 0.01);
    let (victim, damage) = hit.expect("no Hit event arrived");
    assert_eq!(victim, target.id);
    assert!(damage >= Weapon::Pistol.spec().damage);
}

#[test]
fn a_ping_is_answered_with_a_pong_and_its_rtt_is_published() {
    let (_server, address) = start_server(&[]);
    let client = join(&address, "pinger");
    client.send(ClientMessage::Ping {
        stamp: 424_242,
        rtt: 57,
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut ponged = false;
    while Instant::now() < deadline && !ponged {
        ponged = matches!(
            client.receive(),
            Some(ServerMessage::Pong { stamp: 424_242 })
        );
    }
    assert!(ponged, "no PONG came back");
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut shown = false;
    while Instant::now() < deadline && !shown {
        if let Some(ServerMessage::Snapshot(snap)) = client.receive() {
            shown = client.me(&snap).is_some_and(|p| p.ping == 57);
        }
    }
    assert!(shown, "the rtt did not reach the scoreboard");
}

#[test]
fn a_thrown_grenade_flies_in_the_snapshots_then_explodes() {
    let (_server, address) = start_server(&["--level", "1"]);
    let client = join(&address, "grenadier");
    let snap = client.wait_for_snapshot(Duration::from_secs(5), |s| client.me(s).is_some());
    let before = client.me(&snap).unwrap().grenades;
    assert!(before > 0, "everyone spawns with grenades");

    // Lobbed straight up: it comes back down nearby, whatever the maze.
    client.send(ClientMessage::Throw {
        yaw: 0.0,
        pitch: 1.2,
    });
    let snap = client.wait_for_snapshot(Duration::from_secs(3), |s| {
        s.rockets
            .iter()
            .any(|r| r.kind == ProjectileKind::Grenade && r.owner == client.id)
    });
    assert_eq!(client.me(&snap).unwrap().grenades, before - 1);
    client.wait_for_snapshot(Duration::from_secs(5), |s| {
        s.events
            .iter()
            .any(|e| matches!(e.event, Event::Explosion { .. }))
    });
}
