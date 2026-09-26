//! The client's end of the UDP link.
//!
//! UDP delivers datagrams late, twice, out of order or not at all, and this is
//! where that gets absorbed: stale snapshots are dropped by sequence number,
//! repeated events by id, and the handshake is retried until it lands.
//!
//! `LinkSim` makes a good network bad on purpose (`--sim-lag`, `--sim-loss`):
//! every datagram in both directions is delayed and some are dropped, so
//! prediction, interpolation and lag compensation can be tried on a LAN.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::net::UdpSocket;
use std::time::{Duration, Instant};

use super::state::LocalPlayer;
use crate::game::rng::Rng;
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

/// A simulated bad link: extra one-way delay with jitter, and random loss.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LinkSim {
    /// Added to each direction, so the round trip grows by twice this.
    pub lag_ms: u32,
    /// Each datagram's delay varies by up to this much either way.
    pub jitter_ms: u32,
    /// 0..1: the share of datagrams dropped in each direction.
    pub loss: f32,
}

impl LinkSim {
    pub fn is_active(&self) -> bool {
        self.lag_ms > 0 || self.jitter_ms > 0 || self.loss > 0.0
    }
}

/// Datagrams held back by the simulator until they are due.
struct Delayed {
    sim: LinkSim,
    rng: Rng,
    outgoing: VecDeque<(Instant, Vec<u8>)>,
    incoming: VecDeque<(Instant, Vec<u8>)>,
}

impl Delayed {
    /// When a datagram sent now should arrive, or None if it is lost.
    fn schedule(&mut self, now: Instant) -> Option<Instant> {
        if self.rng.next_f32() < self.sim.loss {
            return None;
        }
        let jitter = self.sim.jitter_ms as f32 * (self.rng.next_f32() * 2.0 - 1.0);
        let delay = (self.sim.lag_ms as f32 + jitter).max(0.0);
        Some(now + Duration::from_micros((delay * 1000.0) as u64))
    }
}

/// Snapshots expected against snapshots received, over a sliding window of
/// sequence numbers: the loss the player is actually seeing.
#[derive(Debug, Default)]
struct LossMeter {
    window: VecDeque<u32>,
}

/// Sequence numbers remembered for the loss figure (about 2 s of snapshots).
const LOSS_WINDOW: usize = 60;

impl LossMeter {
    fn record(&mut self, seq: u32) {
        self.window.push_back(seq);
        while self.window.len() > LOSS_WINDOW {
            self.window.pop_front();
        }
    }

    fn percent(&self) -> f32 {
        let (Some(first), Some(last)) = (self.window.front(), self.window.back()) else {
            return 0.0;
        };
        let expected = last.wrapping_sub(*first) as f32 + 1.0;
        (100.0 * (1.0 - self.window.len() as f32 / expected)).clamp(0.0, 100.0)
    }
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
    sim: Option<RefCell<Delayed>>,
    loss: LossMeter,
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
            sim: None,
            loss: LossMeter::default(),
        }
    }

    /// Degrade the link on purpose (see `LinkSim`). Inactive settings turn
    /// the simulator off.
    pub fn simulate(&mut self, sim: LinkSim) {
        self.sim = sim.is_active().then(|| {
            RefCell::new(Delayed {
                sim,
                rng: Rng::new(0x5114_D1A6),
                outgoing: VecDeque::new(),
                incoming: VecDeque::new(),
            })
        });
    }

    pub fn send(&self, message: &ClientMessage) {
        let bytes = message.encode().into_bytes();
        match &self.sim {
            Some(sim) => {
                let mut sim = sim.borrow_mut();
                if let Some(due) = sim.schedule(Instant::now()) {
                    sim.outgoing.push_back((due, bytes));
                }
            }
            // A send can only fail locally (e.g. the network went away); the
            // stalled indicator covers that, so there is nothing useful to do.
            None => {
                let _ = self.socket.send(&bytes);
            }
        }
    }

    /// Put through whatever the simulator is holding that is now due. Held
    /// datagrams keep their order only if their delays happen to: jitter
    /// reorders them, as a real network does.
    fn pump_simulator(&mut self) -> Vec<Vec<u8>> {
        let Some(sim) = &self.sim else {
            return Vec::new();
        };
        let mut sim = sim.borrow_mut();
        let now = Instant::now();
        while let Ok(length) = self.socket.recv(&mut self.buffer) {
            if let Some(due) = sim.schedule(now) {
                sim.incoming.push_back((due, self.buffer[..length].to_vec()));
            }
        }
        let (due_out, held_out): (Vec<_>, Vec<_>) = sim.outgoing.drain(..).partition(|(due, _)| *due <= now);
        sim.outgoing = held_out.into();
        for (_, bytes) in due_out {
            let _ = self.socket.send(&bytes);
        }
        let (due_in, held_in): (Vec<_>, Vec<_>) = sim.incoming.drain(..).partition(|(due, _)| *due <= now);
        sim.incoming = held_in.into();
        due_in.into_iter().map(|(_, bytes)| bytes).collect()
    }

    /// Drain every datagram that has arrived, answering pings and dropping
    /// snapshots that were overtaken by a newer one.
    pub fn poll(&mut self) -> Vec<Incoming> {
        let datagrams: Vec<Vec<u8>> = if self.sim.is_some() {
            self.pump_simulator()
        } else {
            let mut all = Vec::new();
            while let Ok(length) = self.socket.recv(&mut self.buffer) {
                all.push(self.buffer[..length].to_vec());
            }
            all
        };
        let mut out = Vec::new();
        for datagram in datagrams {
            let text = String::from_utf8_lossy(&datagram);
            match ServerMessage::decode(&text) {
                Some(ServerMessage::Snapshot(snapshot)) => {
                    if self.last_snapshot.is_some_and(|last| snapshot.seq <= last) {
                        continue; // late or duplicated: a newer one is already applied
                    }
                    self.last_snapshot = Some(snapshot.seq);
                    self.last_snapshot_at = Instant::now();
                    self.loss.record(snapshot.seq);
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
    pub fn tick(&mut self, me: &LocalPlayer) {
        if self.last_input.elapsed() >= INPUT_RATE {
            self.last_input = Instant::now();
            self.input_seq = self.input_seq.wrapping_add(1);
            self.send(&ClientMessage::Input {
                seq: self.input_seq,
                x: me.x,
                y: me.y,
                yaw: me.yaw,
                pitch: me.pitch,
                stance: me.stance,
                lift: me.lift,
                aim: me.aiming,
                gait: me.gait,
                mount: me.mounted.is_some(),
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

    /// Share of recent snapshots that never arrived, 0..100.
    pub fn loss_percent(&self) -> f32 {
        self.loss.percent()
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

    #[test]
    fn the_loss_meter_counts_gaps_in_the_sequence() {
        let mut meter = LossMeter::default();
        assert_eq!(meter.percent(), 0.0);
        for seq in (1..=20).filter(|s| s % 4 != 0) {
            meter.record(seq);
        }
        // 1..=19 expected (19), 15 received.
        let loss = meter.percent();
        assert!((loss - 100.0 * 4.0 / 19.0).abs() < 0.01, "{loss}");
    }

    /// A loopback pair: our `Net` and a plain socket standing in for the server.
    fn linked() -> (Net, UdpSocket) {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        client.connect(server.local_addr().unwrap()).unwrap();
        client.set_nonblocking(true).unwrap();
        server.connect(client.local_addr().unwrap()).unwrap();
        server.set_nonblocking(true).unwrap();
        (Net::new(client), server)
    }

    fn drain(socket: &UdpSocket) -> usize {
        let mut buffer = [0u8; 2048];
        let mut count = 0;
        while socket.recv(&mut buffer).is_ok() {
            count += 1;
        }
        count
    }

    #[test]
    fn a_simulated_lag_holds_datagrams_until_they_are_due() {
        let (mut net, server) = linked();
        net.simulate(LinkSim {
            lag_ms: 80,
            ..LinkSim::default()
        });
        net.send(&ClientMessage::Reload);
        net.poll();
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(drain(&server), 0, "arrived before its delay");
        std::thread::sleep(Duration::from_millis(80));
        net.poll();
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(drain(&server), 1);

        // And the other way: a pong comes out only after the delay.
        server.send(b"PONG 0").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        assert!(net.poll().is_empty());
        std::thread::sleep(Duration::from_millis(80));
        net.poll();
        assert!(net.rtt_ms() > 0);
    }

    #[test]
    fn total_simulated_loss_drops_everything_and_none_drops_nothing() {
        let (mut net, server) = linked();
        net.simulate(LinkSim {
            loss: 1.0,
            ..LinkSim::default()
        });
        for _ in 0..20 {
            net.send(&ClientMessage::Reload);
        }
        net.poll();
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(drain(&server), 0);

        net.simulate(LinkSim::default());
        for _ in 0..20 {
            net.send(&ClientMessage::Reload);
        }
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(drain(&server), 20);
    }
}
