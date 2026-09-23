//! The client's end of the UDP link.
//!
//! UDP delivers datagrams late, twice, out of order or not at all, and this is
//! where that gets absorbed: stale snapshots are dropped by sequence number,
//! repeated events by id, and the handshake is retried until it lands.

use std::net::UdpSocket;
use std::time::{Duration, Instant};

use crate::game::{GameMode, Map};
use crate::protocol::{ClientMessage, Event, ServerMessage, Shot, Snapshot, PROTOCOL_VERSION};

/// Position updates per second. Matches the server's snapshot rate, so the
/// server always has a fresh position to trace shots from.
const INPUT_RATE: Duration = Duration::from_micros(33_333);
const PING_EVERY: Duration = Duration::from_secs(1);
/// No snapshot for this long and the connection is shown as stalled.
const STALL_AFTER: Duration = Duration::from_secs(2);

/// A successful handshake: the socket plus everything the WELCOME said.
pub struct Connection {
    pub socket: UdpSocket,
    pub my_id: u32,
    pub mode: GameMode,
    pub map: Map,
}

/// Send JOIN and wait for WELCOME, retrying: the JOIN or the WELCOME may be
/// lost, and the server answers a repeated JOIN with the same id.
pub fn connect(address: &str, name: &str, skin: u8) -> Result<Connection, String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    socket.connect(address).map_err(|e| format!("{address}: {e}"))?;
    socket
        .set_read_timeout(Some(Duration::from_millis(400)))
        .map_err(|e| e.to_string())?;

    let join = ClientMessage::Join {
        name: name.to_string(),
        skin,
    }
    .encode();
    let mut buffer = vec![0u8; 65536];

    for _attempt in 0..12 {
        socket.send(join.as_bytes()).map_err(|e| e.to_string())?;
        let deadline = Instant::now() + Duration::from_millis(400);
        // Snapshots for other players may arrive first; keep reading until
        // this attempt's window closes.
        while Instant::now() < deadline {
            let Ok(length) = socket.recv(&mut buffer) else {
                break;
            };
            let text = String::from_utf8_lossy(&buffer[..length]);
            match ServerMessage::decode(&text) {
                Some(ServerMessage::Welcome {
                    protocol,
                    id,
                    mode,
                    map,
                }) => {
                    if protocol != PROTOCOL_VERSION {
                        return Err(format!(
                            "the server speaks protocol {protocol}, this client {PROTOCOL_VERSION}"
                        ));
                    }
                    socket.set_nonblocking(true).map_err(|e| e.to_string())?;
                    return Ok(Connection {
                        socket,
                        my_id: id,
                        mode,
                        map: *map,
                    });
                }
                Some(ServerMessage::Full) => return Err("the server is full".into()),
                Some(ServerMessage::Refused { reason }) => return Err(reason),
                _ => {}
            }
        }
    }
    Err("no answer from the server".into())
}

/// What arrived from the server this frame.
pub enum Incoming {
    Snapshot(Box<Snapshot>),
    Shot(Shot),
}

pub struct Net {
    socket: UdpSocket,
    buffer: Vec<u8>,
    input_seq: u32,
    last_snapshot: Option<u32>,
    last_event: Option<u32>,
    last_input: Instant,
    last_ping: Instant,
    last_snapshot_at: Instant,
    start: Instant,
    rtt_ms: u32,
}

impl Net {
    pub fn new(socket: UdpSocket) -> Net {
        let now = Instant::now();
        Net {
            socket,
            buffer: vec![0u8; 65536],
            input_seq: 0,
            last_snapshot: None,
            last_event: None,
            last_input: now - INPUT_RATE,
            last_ping: now - PING_EVERY,
            last_snapshot_at: now,
            start: now,
            rtt_ms: 0,
        }
    }

    pub fn send(&self, message: &ClientMessage) {
        // A send can only fail locally (e.g. the network went away); the
        // stalled indicator covers that, so there is nothing useful to do here.
        let _ = self.socket.send(message.encode().as_bytes());
    }

    /// Drain every datagram that has arrived, answering pings and dropping
    /// snapshots that were overtaken by a newer one.
    pub fn poll(&mut self) -> Vec<Incoming> {
        let mut out = Vec::new();
        while let Ok(length) = self.socket.recv(&mut self.buffer) {
            let text = String::from_utf8_lossy(&self.buffer[..length]);
            match ServerMessage::decode(&text) {
                Some(ServerMessage::Snapshot(snapshot)) => {
                    if self.last_snapshot.is_some_and(|last| snapshot.seq <= last) {
                        continue; // late or duplicated: a newer one is already applied
                    }
                    self.last_snapshot = Some(snapshot.seq);
                    self.last_snapshot_at = Instant::now();
                    out.push(Incoming::Snapshot(snapshot));
                }
                Some(ServerMessage::Shot(shot)) => out.push(Incoming::Shot(shot)),
                Some(ServerMessage::Pong { stamp }) => {
                    let now = self.millis();
                    self.rtt_ms = now.wrapping_sub(stamp).min(9999);
                }
                _ => {}
            }
        }
        out
    }

    /// The events in `snapshot` that have not been seen before. Every snapshot
    /// repeats the last half second of events so that losing a few datagrams
    /// loses nothing; this is where the repeats are thrown away.
    pub fn fresh_events(&mut self, snapshot: &Snapshot) -> Vec<Event> {
        let mut fresh = Vec::new();
        for entry in &snapshot.events {
            let new = match self.last_event {
                None => true,
                Some(last) => {
                    // A server restart starts ids from 1 again: a big step
                    // backwards is a new sequence, not an old event.
                    entry.id > last || last - entry.id > 100_000
                }
            };
            if new {
                self.last_event = Some(entry.id);
                fresh.push(entry.event.clone());
            }
        }
        fresh
    }

    /// Send our position at the input rate, and a ping once a second.
    pub fn tick(&mut self, x: f32, y: f32, yaw: f32, pitch: f32) {
        if self.last_input.elapsed() >= INPUT_RATE {
            self.last_input = Instant::now();
            self.input_seq = self.input_seq.wrapping_add(1);
            self.send(&ClientMessage::Input {
                seq: self.input_seq,
                x,
                y,
                yaw,
                pitch,
            });
        }
        if self.last_ping.elapsed() >= PING_EVERY {
            self.last_ping = Instant::now();
            self.send(&ClientMessage::Ping {
                stamp: self.millis(),
                rtt: self.rtt_ms,
            });
        }
    }

    pub fn rtt_ms(&self) -> u32 {
        self.rtt_ms
    }

    pub fn stalled(&self) -> bool {
        self.last_snapshot_at.elapsed() > STALL_AFTER
    }

    /// Milliseconds since this connection started: the stamp for pings.
    fn millis(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::MatchPhase;
    use crate::protocol::EventEntry;

    fn snapshot(seq: u32, event_ids: &[u32]) -> Snapshot {
        Snapshot {
            seq,
            server_ms: seq * 33,
            phase: MatchPhase::Live,
            time_left: 60.0,
            team_score: (0, 0),
            players: vec![],
            pickups: vec![],
            rockets: vec![],
            events: event_ids
                .iter()
                .map(|&id| EventEntry {
                    id,
                    event: Event::Announce {
                        text: format!("e{id}"),
                    },
                })
                .collect(),
        }
    }

    fn net() -> Net {
        Net::new(UdpSocket::bind("127.0.0.1:0").unwrap())
    }

    #[test]
    fn repeated_events_are_delivered_once() {
        let mut net = net();
        assert_eq!(net.fresh_events(&snapshot(1, &[1, 2])).len(), 2);
        // The next snapshot repeats 1 and 2 and adds 3: only 3 is new.
        let fresh = net.fresh_events(&snapshot(2, &[1, 2, 3]));
        assert_eq!(fresh, vec![Event::Announce { text: "e3".into() }]);
        assert!(net.fresh_events(&snapshot(3, &[2, 3])).is_empty());
    }

    #[test]
    fn a_server_restart_is_not_mistaken_for_old_events() {
        let mut net = net();
        net.fresh_events(&snapshot(1, &[200_000]));
        assert_eq!(net.fresh_events(&snapshot(2, &[1])).len(), 1);
    }

    #[test]
    fn late_snapshots_are_dropped_by_sequence_number() {
        // A real socket pair: the "server" sends 5, then a late 3, then 6.
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        client.connect(server.local_addr().unwrap()).unwrap();
        client.set_nonblocking(true).unwrap();
        let to = client.local_addr().unwrap();
        for seq in [5, 3, 6] {
            let wire = ServerMessage::Snapshot(Box::new(snapshot(seq, &[]))).encode();
            server.send_to(wire.as_bytes(), to).unwrap();
        }
        std::thread::sleep(Duration::from_millis(50));

        let mut net = Net::new(client);
        let seqs: Vec<u32> = net
            .poll()
            .into_iter()
            .filter_map(|m| match m {
                Incoming::Snapshot(s) => Some(s.seq),
                Incoming::Shot(_) => None,
            })
            .collect();
        assert_eq!(seqs, vec![5, 6], "the late 3 must not roll the world back");
    }
}
