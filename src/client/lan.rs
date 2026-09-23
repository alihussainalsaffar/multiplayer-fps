//! Finding games on the local network without typing an address.
//!
//! The scanner broadcasts `DISCOVER` to the default port every so often and
//! lists every server that answers with `INFO`, along with how long the
//! answer took. Servers that stop answering drop off the list after a few
//! seconds. It never blocks: `poll` is called once per launcher frame.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use crate::protocol::{ClientMessage, ServerInfo, ServerMessage, DEFAULT_PORT, PROTOCOL_VERSION};

/// How often to ask again.
const ASK_EVERY: Duration = Duration::from_millis(1500);
/// A server silent for this long is gone.
const FORGET_AFTER: Duration = Duration::from_secs(5);

/// One server that answered.
#[derive(Debug, Clone, PartialEq)]
pub struct LanServer {
    pub address: SocketAddr,
    pub info: ServerInfo,
    /// Round trip of the latest answer, in milliseconds.
    pub ping_ms: u32,
    /// Speaks our protocol: joinable.
    pub compatible: bool,
}

pub struct LanScanner {
    socket: Option<UdpSocket>,
    targets: Vec<SocketAddr>,
    last_ask: Option<Instant>,
    found: HashMap<SocketAddr, (LanServer, Instant)>,
}

impl LanScanner {
    /// Scan the LAN (and this machine) on the default port.
    pub fn new() -> LanScanner {
        LanScanner::with_targets(vec![
            SocketAddr::from((Ipv4Addr::BROADCAST, DEFAULT_PORT)),
            // Broadcasts do not always loop back: ask this machine directly.
            SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_PORT)),
        ])
    }

    /// Scan exactly these addresses (tests use a server on a spare port).
    pub fn with_targets(targets: Vec<SocketAddr>) -> LanScanner {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok().filter(|s| {
            s.set_nonblocking(true).is_ok() && s.set_broadcast(true).is_ok()
        });
        LanScanner {
            socket,
            targets,
            last_ask: None,
            found: HashMap::new(),
        }
    }

    /// Send a query if one is due, read the answers, and return the servers
    /// found so far, best first: joinable, then fullest, then nearest.
    pub fn poll(&mut self) -> Vec<LanServer> {
        let Some(socket) = &self.socket else {
            return Vec::new();
        };
        let now = Instant::now();
        if self.last_ask.is_none_or(|at| now - at >= ASK_EVERY) {
            self.last_ask = Some(now);
            let query = ClientMessage::Discover.encode();
            for target in &self.targets {
                // A network without broadcast just finds nothing.
                let _ = socket.send_to(query.as_bytes(), target);
            }
        }

        let mut buffer = [0u8; 1024];
        while let Ok((length, from)) = socket.recv_from(&mut buffer) {
            let Some(ServerMessage::Info(info)) = std::str::from_utf8(&buffer[..length])
                .ok()
                .and_then(ServerMessage::decode)
            else {
                continue;
            };
            let asked = self.last_ask.unwrap_or(now);
            let ping_ms = (Instant::now() - asked).as_millis().min(9999) as u32;
            let compatible = info.protocol == PROTOCOL_VERSION;
            self.found.insert(
                from,
                (
                    LanServer {
                        address: from,
                        info,
                        ping_ms,
                        compatible,
                    },
                    Instant::now(),
                ),
            );
        }
        self.found.retain(|_, (_, seen)| now - *seen < FORGET_AFTER);

        let mut servers: Vec<LanServer> = dedupe(self.found.values().map(|(s, _)| s.clone()).collect());
        servers.sort_by(|a, b| {
            b.compatible
                .cmp(&a.compatible)
                .then(b.info.players.cmp(&a.info.players))
                .then(a.ping_ms.cmp(&b.ping_ms))
                .then(a.address.cmp(&b.address))
        });
        servers
    }
}

impl Default for LanScanner {
    fn default() -> Self {
        LanScanner::new()
    }
}

/// A server on this machine answers both the loopback query and the
/// broadcast (from its LAN address). Keep the loopback entry of such a pair,
/// since it always works from here.
fn dedupe(servers: Vec<LanServer>) -> Vec<LanServer> {
    let has_loopback = |port: u16, info: &ServerInfo| {
        servers
            .iter()
            .any(|s| s.address.ip().is_loopback() && s.address.port() == port && s.info == *info)
    };
    servers
        .iter()
        .filter(|s| s.address.ip().is_loopback() || !has_loopback(s.address.port(), &s.info))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::GameMode;

    fn info(players: u32) -> ServerInfo {
        ServerInfo {
            protocol: PROTOCOL_VERSION,
            mode: GameMode::Deathmatch,
            players,
            max_players: 16,
            map_name: "Crypt".into(),
        }
    }

    /// A stand-in server: answers DISCOVER with INFO on a spare port.
    fn fake_server() -> (UdpSocket, SocketAddr) {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
        let address = socket.local_addr().unwrap();
        (socket, address)
    }

    fn answer(server: &UdpSocket, players: u32) {
        let mut buffer = [0u8; 256];
        let (length, from) = server.recv_from(&mut buffer).expect("no DISCOVER arrived");
        assert_eq!(
            ClientMessage::decode(std::str::from_utf8(&buffer[..length]).unwrap()),
            Some(ClientMessage::Discover)
        );
        let reply = ServerMessage::Info(info(players)).encode();
        server.send_to(reply.as_bytes(), from).unwrap();
    }

    #[test]
    fn a_server_that_answers_is_listed_with_its_details() {
        let (server, address) = fake_server();
        let mut scanner = LanScanner::with_targets(vec![address]);
        assert!(scanner.poll().is_empty());
        answer(&server, 3);
        let deadline = Instant::now() + Duration::from_secs(2);
        let found = loop {
            let found = scanner.poll();
            if !found.is_empty() || Instant::now() > deadline {
                break found;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].address, address);
        assert_eq!(found[0].info, info(3));
        assert!(found[0].compatible);
    }

    #[test]
    fn junk_replies_are_ignored() {
        let (server, address) = fake_server();
        let mut scanner = LanScanner::with_targets(vec![address]);
        scanner.poll();
        let mut buffer = [0u8; 256];
        let (_, from) = server.recv_from(&mut buffer).unwrap();
        server.send_to(b"HELLO there", from).unwrap();
        server.send_to(b"PONG 5", from).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(scanner.poll().is_empty());
    }

    #[test]
    fn a_local_server_found_twice_is_listed_once_under_loopback() {
        let loopback = LanServer {
            address: "127.0.0.1:34254".parse().unwrap(),
            info: info(2),
            ping_ms: 1,
            compatible: true,
        };
        let lan = LanServer {
            address: "192.168.1.20:34254".parse().unwrap(),
            ..loopback.clone()
        };
        let other = LanServer {
            address: "192.168.1.30:34254".parse().unwrap(),
            info: info(5),
            ..loopback.clone()
        };
        let kept = dedupe(vec![lan, loopback.clone(), other.clone()]);
        assert_eq!(kept.len(), 2);
        assert!(kept.contains(&loopback));
        assert!(kept.contains(&other));
    }
}
