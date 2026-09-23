//! The UDP wire protocol, version 2: one plain-text message per datagram.
//!
//! Text rather than binary on purpose: every packet can be read by eye in a
//! capture, which made the protocol easy to build and is easy to audit. Fields
//! are separated by spaces, list entries by `;`, and an entry's fields by `:`.
//! Free text (names, chat) is percent-escaped so it can never contain those.
//!
//! Client -> server
//!   JOIN name skin              ask to join
//!   POS seq x y yaw pitch       where I am; seq lets the server drop stale ones
//!   FIRE yaw pitch              I pulled the trigger aiming here
//!   SWITCH weapon               change weapon (0..=4)
//!   RELOAD
//!   CHAT text
//!   PING stamp rtt              echoed back as PONG; rtt is my last measured
//!                               round trip, for everyone's scoreboard
//!   BYE
//!
//! Server -> client
//!   WELCOME protocol id mode <map>          accepted; the whole map follows
//!   SNAP seq ms phase time teams players pickups rockets events
//!   SHOT shooter weapon seed x y z yaw pitch
//!   PONG stamp
//!   FULL | REFUSED reason
//!
//! Only the server decides anything: FIRE carries an aim, never a victim, and
//! the server traces the shot itself. SHOT is fire-and-forget (a lost tracer
//! is only cosmetic). Events that matter - kills, hits, pickups, chat - ride
//! inside every snapshot for half a second, so losing a few datagrams in a row
//! still delivers them; the client drops repeats by event id.

use crate::game::map::{escape, unescape};
use crate::game::{GameMode, Map, MatchPhase, Team, Weapon};

pub const DEFAULT_PORT: u16 = 34254;
pub const MAX_PLAYERS: usize = 16;
pub const PROTOCOL_VERSION: u32 = 2;

/// `PlayerSnap::flags` bits.
pub const FLAG_ALIVE: u8 = 1;
pub const FLAG_RELOADING: u8 = 2;
pub const FLAG_PROTECTED: u8 = 4;
pub const FLAG_BOT: u8 = 8;

#[derive(Debug, Clone, PartialEq)]
pub enum ClientMessage {
    Join { name: String, skin: u8 },
    Input { seq: u32, x: f32, y: f32, yaw: f32, pitch: f32 },
    Fire { yaw: f32, pitch: f32 },
    Switch { weapon: Weapon },
    Reload,
    Chat { text: String },
    /// `rtt` is the client's last measured round trip in ms (0 until known):
    /// only the client can time it, and the scoreboard shows everyone's.
    Ping { stamp: u32, rtt: u32 },
    Bye,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerSnap {
    pub id: u32,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub health: i32,
    pub armor: i32,
    /// Can go negative: a suicide costs a frag.
    pub frags: i32,
    pub deaths: u32,
    pub weapon: Weapon,
    /// Rounds in the magazine of the current weapon.
    pub mag: u32,
    /// Spare rounds for the current weapon.
    pub reserve: u32,
    /// Bit per weapon index: which weapons this player carries.
    pub owned: u8,
    pub skin: u8,
    pub team: Team,
    pub flags: u8,
    /// Round-trip latency in milliseconds, for the scoreboard.
    pub ping: u32,
}

impl PlayerSnap {
    pub fn alive(&self) -> bool {
        self.flags & FLAG_ALIVE != 0
    }

    pub fn has(&self, weapon: Weapon) -> bool {
        self.owned & weapon.bit() != 0
    }
}

/// A rocket in flight.
#[derive(Debug, Clone, PartialEq)]
pub struct RocketSnap {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub owner: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// `killer == victim` is a suicide (your own rocket); `killer == 0` is the world.
    Kill {
        killer: u32,
        victim: u32,
        weapon: Weapon,
        headshot: bool,
    },
    /// Damage dealt: drives hit markers for the shooter and the damage-direction
    /// arrow for the victim.
    Hit {
        shooter: u32,
        victim: u32,
        damage: i32,
        headshot: bool,
    },
    /// Someone took the pickup at this index of the map's pickup list.
    Pickup { player: u32, spot: u16 },
    /// A player (re)appeared here; their client snaps to it.
    Spawn { player: u32, x: f32, y: f32 },
    Explosion { x: f32, y: f32, z: f32 },
    Chat { player: u32, text: String },
    /// Server text for everyone: joins, leaves, match start and end.
    Announce { text: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct EventEntry {
    pub id: u32,
    pub event: Event,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// Increases by one per snapshot. A snapshot older than the newest one
    /// already applied arrived late and is thrown away.
    pub seq: u32,
    /// Server clock in milliseconds, the timeline clients interpolate along.
    pub server_ms: u32,
    pub phase: MatchPhase,
    /// Seconds left in the current phase.
    pub time_left: f32,
    /// Red and blue scores in team modes.
    pub team_score: (i32, i32),
    pub players: Vec<PlayerSnap>,
    /// One entry per map pickup spot: is it there to be taken right now?
    pub pickups: Vec<bool>,
    pub rockets: Vec<RocketSnap>,
    pub events: Vec<EventEntry>,
}

/// A shot, for drawing: every client rebuilds the same pellets from `seed`.
#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    pub shooter: u32,
    pub weapon: Weapon,
    pub seed: u64,
    pub origin: (f32, f32, f32),
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Debug, Clone)]
pub enum ServerMessage {
    Welcome {
        protocol: u32,
        id: u32,
        mode: GameMode,
        map: Box<Map>,
    },
    Snapshot(Box<Snapshot>),
    Shot(Shot),
    Pong { stamp: u32 },
    Full,
    Refused { reason: String },
}

// ------------------------------------------------------------- formatting

/// Three decimals is a millimetre of position and a twentieth of a degree of
/// aim - more than enough - and trimming the zeros keeps snapshots short.
fn num(value: f32) -> String {
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    match text {
        "" | "-" | "-0" => "0".to_string(),
        other => other.to_string(),
    }
}

fn list<T>(items: &[T], encode: impl Fn(&T) -> String) -> String {
    if items.is_empty() {
        "-".to_string()
    } else {
        items.iter().map(encode).collect::<Vec<_>>().join(";")
    }
}

fn parse_list<T>(field: &str, decode: impl Fn(&str) -> Option<T>) -> Option<Vec<T>> {
    if field == "-" {
        return Some(Vec::new());
    }
    field.split(';').map(decode).collect()
}

fn flag(value: bool) -> &'static str {
    if value {
        "1"
    } else {
        "0"
    }
}

fn parse_flag(text: &str) -> Option<bool> {
    match text {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

/// Accept only finite numbers: a NaN position sent by a broken or hostile
/// client would poison every calculation it touched on the server.
fn parse_f32(text: &str) -> Option<f32> {
    text.parse::<f32>().ok().filter(|v| v.is_finite())
}

// ---------------------------------------------------------- client -> server

impl ClientMessage {
    pub fn encode(&self) -> String {
        match self {
            ClientMessage::Join { name, skin } => format!("JOIN {} {skin}", escape(name)),
            ClientMessage::Input {
                seq,
                x,
                y,
                yaw,
                pitch,
            } => format!("POS {seq} {} {} {} {}", num(*x), num(*y), num(*yaw), num(*pitch)),
            ClientMessage::Fire { yaw, pitch } => format!("FIRE {} {}", num(*yaw), num(*pitch)),
            ClientMessage::Switch { weapon } => format!("SWITCH {}", weapon.index()),
            ClientMessage::Reload => "RELOAD".to_string(),
            ClientMessage::Chat { text } => format!("CHAT {}", escape(text)),
            ClientMessage::Ping { stamp, rtt } => format!("PING {stamp} {rtt}"),
            ClientMessage::Bye => "BYE".to_string(),
        }
    }

    pub fn decode(data: &str) -> Option<Self> {
        let mut words = data.split_whitespace();
        let command = words.next()?;
        let message = match command {
            "JOIN" => {
                let name = unescape(words.next()?)?;
                if name.trim().is_empty() {
                    return None;
                }
                let skin = match words.next() {
                    Some(word) => word.parse().ok()?,
                    None => 0,
                };
                ClientMessage::Join { name, skin }
            }
            "POS" => ClientMessage::Input {
                seq: words.next()?.parse().ok()?,
                x: parse_f32(words.next()?)?,
                y: parse_f32(words.next()?)?,
                yaw: parse_f32(words.next()?)?,
                pitch: parse_f32(words.next()?)?,
            },
            "FIRE" => ClientMessage::Fire {
                yaw: parse_f32(words.next()?)?,
                pitch: parse_f32(words.next()?)?,
            },
            "SWITCH" => ClientMessage::Switch {
                weapon: Weapon::from_index(words.next()?.parse().ok()?)?,
            },
            "RELOAD" => ClientMessage::Reload,
            "CHAT" => ClientMessage::Chat {
                text: unescape(words.next()?)?,
            },
            "PING" => ClientMessage::Ping {
                stamp: words.next()?.parse().ok()?,
                rtt: words.next()?.parse().ok()?,
            },
            "BYE" => ClientMessage::Bye,
            _ => return None,
        };
        // Trailing junk means a malformed or foreign datagram: refuse it
        // rather than guess.
        if words.next().is_some() {
            return None;
        }
        Some(message)
    }
}

// ---------------------------------------------------------- server -> client

impl PlayerSnap {
    fn encode(&self) -> String {
        format!(
            "{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
            self.id,
            escape(&self.name),
            num(self.x),
            num(self.y),
            num(self.yaw),
            num(self.pitch),
            self.health,
            self.armor,
            self.frags,
            self.deaths,
            self.weapon.index(),
            self.mag,
            self.reserve,
            self.owned,
            self.skin,
            self.team.code(),
            self.flags,
            self.ping
        )
    }

    fn decode(entry: &str) -> Option<PlayerSnap> {
        let f: Vec<&str> = entry.split(':').collect();
        if f.len() != 18 {
            return None;
        }
        Some(PlayerSnap {
            id: f[0].parse().ok()?,
            name: unescape(f[1])?,
            x: parse_f32(f[2])?,
            y: parse_f32(f[3])?,
            yaw: parse_f32(f[4])?,
            pitch: parse_f32(f[5])?,
            health: f[6].parse().ok()?,
            armor: f[7].parse().ok()?,
            frags: f[8].parse().ok()?,
            deaths: f[9].parse().ok()?,
            weapon: Weapon::from_index(f[10].parse().ok()?)?,
            mag: f[11].parse().ok()?,
            reserve: f[12].parse().ok()?,
            owned: f[13].parse().ok()?,
            skin: f[14].parse().ok()?,
            team: Team::from_code(f[15].parse().ok()?)?,
            flags: f[16].parse().ok()?,
            ping: f[17].parse().ok()?,
        })
    }
}

impl RocketSnap {
    fn encode(&self) -> String {
        format!(
            "{}:{}:{}:{}:{}:{}:{}",
            self.id,
            num(self.x),
            num(self.y),
            num(self.z),
            num(self.yaw),
            num(self.pitch),
            self.owner
        )
    }

    fn decode(entry: &str) -> Option<RocketSnap> {
        let f: Vec<&str> = entry.split(':').collect();
        if f.len() != 7 {
            return None;
        }
        Some(RocketSnap {
            id: f[0].parse().ok()?,
            x: parse_f32(f[1])?,
            y: parse_f32(f[2])?,
            z: parse_f32(f[3])?,
            yaw: parse_f32(f[4])?,
            pitch: parse_f32(f[5])?,
            owner: f[6].parse().ok()?,
        })
    }
}

impl EventEntry {
    fn encode(&self) -> String {
        let id = self.id;
        match &self.event {
            Event::Kill {
                killer,
                victim,
                weapon,
                headshot,
            } => format!("{id}:K:{killer}:{victim}:{}:{}", weapon.index(), flag(*headshot)),
            Event::Hit {
                shooter,
                victim,
                damage,
                headshot,
            } => format!("{id}:H:{shooter}:{victim}:{damage}:{}", flag(*headshot)),
            Event::Pickup { player, spot } => format!("{id}:P:{player}:{spot}"),
            Event::Spawn { player, x, y } => format!("{id}:S:{player}:{}:{}", num(*x), num(*y)),
            Event::Explosion { x, y, z } => format!("{id}:X:{}:{}:{}", num(*x), num(*y), num(*z)),
            Event::Chat { player, text } => format!("{id}:C:{player}:{}", escape(text)),
            Event::Announce { text } => format!("{id}:A:{}", escape(text)),
        }
    }

    fn decode(entry: &str) -> Option<EventEntry> {
        let f: Vec<&str> = entry.split(':').collect();
        let id = f.first()?.parse().ok()?;
        let arity = |n: usize| (f.len() == n).then_some(());
        let event = match *f.get(1)? {
            "K" => {
                arity(6)?;
                Event::Kill {
                    killer: f[2].parse().ok()?,
                    victim: f[3].parse().ok()?,
                    weapon: Weapon::from_index(f[4].parse().ok()?)?,
                    headshot: parse_flag(f[5])?,
                }
            }
            "H" => {
                arity(6)?;
                Event::Hit {
                    shooter: f[2].parse().ok()?,
                    victim: f[3].parse().ok()?,
                    damage: f[4].parse().ok()?,
                    headshot: parse_flag(f[5])?,
                }
            }
            "P" => {
                arity(4)?;
                Event::Pickup {
                    player: f[2].parse().ok()?,
                    spot: f[3].parse().ok()?,
                }
            }
            "S" => {
                arity(5)?;
                Event::Spawn {
                    player: f[2].parse().ok()?,
                    x: parse_f32(f[3])?,
                    y: parse_f32(f[4])?,
                }
            }
            "X" => {
                arity(5)?;
                Event::Explosion {
                    x: parse_f32(f[2])?,
                    y: parse_f32(f[3])?,
                    z: parse_f32(f[4])?,
                }
            }
            "C" => {
                arity(4)?;
                Event::Chat {
                    player: f[2].parse().ok()?,
                    text: unescape(f[3])?,
                }
            }
            "A" => {
                arity(3)?;
                Event::Announce {
                    text: unescape(f[2])?,
                }
            }
            _ => return None,
        };
        Some(EventEntry { id, event })
    }
}

impl Snapshot {
    fn encode(&self) -> String {
        let pickups = if self.pickups.is_empty() {
            "-".to_string()
        } else {
            self.pickups.iter().map(|&up| flag(up)).collect()
        };
        format!(
            "SNAP {} {} {} {} {}:{} {} {} {} {}",
            self.seq,
            self.server_ms,
            self.phase.code(),
            (self.time_left.max(0.0) * 10.0).round() as u32,
            self.team_score.0,
            self.team_score.1,
            list(&self.players, PlayerSnap::encode),
            pickups,
            list(&self.rockets, RocketSnap::encode),
            list(&self.events, EventEntry::encode),
        )
    }

    fn decode(fields: &[&str]) -> Option<Snapshot> {
        if fields.len() != 9 {
            return None;
        }
        let (red, blue) = fields[4].split_once(':')?;
        let pickups = if fields[6] == "-" {
            Vec::new()
        } else {
            fields[6]
                .chars()
                .map(|c| match c {
                    '1' => Some(true),
                    '0' => Some(false),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?
        };
        Some(Snapshot {
            seq: fields[0].parse().ok()?,
            server_ms: fields[1].parse().ok()?,
            phase: MatchPhase::from_code(fields[2])?,
            time_left: fields[3].parse::<u32>().ok()? as f32 / 10.0,
            team_score: (red.parse().ok()?, blue.parse().ok()?),
            players: parse_list(fields[5], PlayerSnap::decode)?,
            pickups,
            rockets: parse_list(fields[7], RocketSnap::decode)?,
            events: parse_list(fields[8], EventEntry::decode)?,
        })
    }
}

impl ServerMessage {
    pub fn encode(&self) -> String {
        match self {
            ServerMessage::Welcome {
                protocol,
                id,
                mode,
                map,
            } => format!("WELCOME {protocol} {id} {} {}", mode.code(), map.encode()),
            ServerMessage::Snapshot(snapshot) => snapshot.encode(),
            ServerMessage::Shot(shot) => format!(
                "SHOT {} {} {} {} {} {} {} {}",
                shot.shooter,
                shot.weapon.index(),
                shot.seed,
                num(shot.origin.0),
                num(shot.origin.1),
                num(shot.origin.2),
                num(shot.yaw),
                num(shot.pitch)
            ),
            ServerMessage::Pong { stamp } => format!("PONG {stamp}"),
            ServerMessage::Full => "FULL".to_string(),
            ServerMessage::Refused { reason } => format!("REFUSED {}", escape(reason)),
        }
    }

    pub fn decode(data: &str) -> Option<Self> {
        let words: Vec<&str> = data.split_whitespace().collect();
        let (&command, rest) = words.split_first()?;
        match command {
            "WELCOME" => {
                if rest.len() < 3 {
                    return None;
                }
                Some(ServerMessage::Welcome {
                    protocol: rest[0].parse().ok()?,
                    id: rest[1].parse().ok()?,
                    mode: GameMode::from_code(rest[2])?,
                    map: Box::new(Map::decode(&rest[3..].join(" "))?),
                })
            }
            "SNAP" => Some(ServerMessage::Snapshot(Box::new(Snapshot::decode(rest)?))),
            "SHOT" => {
                if rest.len() != 8 {
                    return None;
                }
                Some(ServerMessage::Shot(Shot {
                    shooter: rest[0].parse().ok()?,
                    weapon: Weapon::from_index(rest[1].parse().ok()?)?,
                    seed: rest[2].parse().ok()?,
                    origin: (parse_f32(rest[3])?, parse_f32(rest[4])?, parse_f32(rest[5])?),
                    yaw: parse_f32(rest[6])?,
                    pitch: parse_f32(rest[7])?,
                }))
            }
            "PONG" if rest.len() == 1 => Some(ServerMessage::Pong {
                stamp: rest[0].parse().ok()?,
            }),
            "FULL" if rest.is_empty() => Some(ServerMessage::Full),
            "REFUSED" if rest.len() == 1 => Some(ServerMessage::Refused {
                reason: unescape(rest[0])?,
            }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(id: u32, name: &str) -> PlayerSnap {
        PlayerSnap {
            id,
            name: name.to_string(),
            x: 3.5,
            y: 4.25,
            yaw: -1.5,
            pitch: 0.125,
            health: 87,
            armor: 40,
            frags: -2,
            deaths: 5,
            weapon: Weapon::Shotgun,
            mag: 4,
            reserve: 12,
            owned: Weapon::Pistol.bit() | Weapon::Shotgun.bit(),
            skin: 3,
            team: Team::Blue,
            flags: FLAG_ALIVE | FLAG_RELOADING,
            ping: 23,
        }
    }

    fn snapshot() -> Snapshot {
        Snapshot {
            seq: 1234,
            server_ms: 987_654,
            phase: MatchPhase::Live,
            time_left: 312.5,
            team_score: (7, -1),
            players: vec![player(1, "alice"), player(2, "bob the builder")],
            pickups: vec![true, false, true],
            rockets: vec![RocketSnap {
                id: 9,
                x: 1.5,
                y: 0.5,
                z: 2.25,
                yaw: 0.5,
                pitch: -0.25,
                owner: 2,
            }],
            events: vec![
                EventEntry {
                    id: 40,
                    event: Event::Kill {
                        killer: 1,
                        victim: 2,
                        weapon: Weapon::Railgun,
                        headshot: true,
                    },
                },
                EventEntry {
                    id: 41,
                    event: Event::Hit {
                        shooter: 2,
                        victim: 1,
                        damage: 22,
                        headshot: false,
                    },
                },
                EventEntry {
                    id: 42,
                    event: Event::Pickup { player: 1, spot: 3 },
                },
                EventEntry {
                    id: 43,
                    event: Event::Spawn {
                        player: 2,
                        x: 7.5,
                        y: 1.5,
                    },
                },
                EventEntry {
                    id: 44,
                    event: Event::Explosion {
                        x: 2.0,
                        y: 0.5,
                        z: 3.0,
                    },
                },
                EventEntry {
                    id: 45,
                    event: Event::Chat {
                        player: 1,
                        text: "gg: nice; shot | 100%".to_string(),
                    },
                },
                EventEntry {
                    id: 46,
                    event: Event::Announce {
                        text: "Red team wins!".to_string(),
                    },
                },
            ],
        }
    }

    #[test]
    fn every_client_message_round_trips() {
        let messages = [
            ClientMessage::Join {
                name: "alice".into(),
                skin: 4,
            },
            ClientMessage::Input {
                seq: 77,
                x: 1.5,
                y: 2.25,
                yaw: -0.75,
                pitch: 0.125,
            },
            ClientMessage::Fire {
                yaw: 3.125,
                pitch: -0.5,
            },
            ClientMessage::Switch {
                weapon: Weapon::Rocket,
            },
            ClientMessage::Reload,
            ClientMessage::Chat {
                text: "hello: world; 50%".into(),
            },
            ClientMessage::Ping {
                stamp: 123_456,
                rtt: 31,
            },
            ClientMessage::Bye,
        ];
        for message in messages {
            let wire = message.encode();
            assert_eq!(ClientMessage::decode(&wire), Some(message), "{wire}");
        }
    }

    #[test]
    fn join_without_a_skin_defaults_to_the_first_one() {
        assert_eq!(
            ClientMessage::decode("JOIN bob"),
            Some(ClientMessage::Join {
                name: "bob".into(),
                skin: 0
            })
        );
    }

    #[test]
    fn a_snapshot_round_trips_with_every_event_kind() {
        let snap = snapshot();
        let wire = ServerMessage::Snapshot(Box::new(snap.clone())).encode();
        let Some(ServerMessage::Snapshot(back)) = ServerMessage::decode(&wire) else {
            panic!("did not decode: {wire}");
        };
        assert_eq!(*back, snap);
    }

    #[test]
    fn an_empty_snapshot_round_trips() {
        let snap = Snapshot {
            seq: 0,
            server_ms: 0,
            phase: MatchPhase::Warmup,
            time_left: 0.0,
            team_score: (0, 0),
            players: vec![],
            pickups: vec![],
            rockets: vec![],
            events: vec![],
        };
        let wire = ServerMessage::Snapshot(Box::new(snap.clone())).encode();
        let Some(ServerMessage::Snapshot(back)) = ServerMessage::decode(&wire) else {
            panic!("{wire}");
        };
        assert_eq!(*back, snap);
    }

    #[test]
    fn welcome_carries_the_whole_map() {
        let map = Map::generated(2);
        let wire = ServerMessage::Welcome {
            protocol: PROTOCOL_VERSION,
            id: 5,
            mode: GameMode::TeamDeathmatch,
            map: Box::new(map.clone()),
        }
        .encode();
        let Some(ServerMessage::Welcome {
            protocol,
            id,
            mode,
            map: back,
        }) = ServerMessage::decode(&wire)
        else {
            panic!("{wire}");
        };
        assert_eq!((protocol, id, mode), (PROTOCOL_VERSION, 5, GameMode::TeamDeathmatch));
        assert_eq!(back.maze.encode(), map.maze.encode());
        assert_eq!(back.pickups, map.pickups);
        assert_eq!(back.theme, map.theme);
    }

    #[test]
    fn shot_pong_full_and_refused_round_trip() {
        let shot = Shot {
            shooter: 3,
            weapon: Weapon::Shotgun,
            seed: 18_446_744_073_709_551_615,
            origin: (1.5, 0.64, 2.5),
            yaw: 1.25,
            pitch: -0.125,
        };
        let Some(ServerMessage::Shot(back)) = ServerMessage::decode(&ServerMessage::Shot(shot.clone()).encode())
        else {
            panic!();
        };
        assert_eq!(back, shot);
        assert!(matches!(
            ServerMessage::decode("PONG 42"),
            Some(ServerMessage::Pong { stamp: 42 })
        ));
        assert!(matches!(ServerMessage::decode("FULL"), Some(ServerMessage::Full)));
        let refused = ServerMessage::Refused {
            reason: "wrong protocol: need v2".into(),
        };
        assert!(matches!(
            ServerMessage::decode(&refused.encode()),
            Some(ServerMessage::Refused { reason }) if reason == "wrong protocol: need v2"
        ));
    }

    #[test]
    fn numbers_are_short_on_the_wire() {
        assert_eq!(num(1.5), "1.5");
        assert_eq!(num(2.0), "2");
        assert_eq!(num(-0.0001), "0");
        assert_eq!(num(0.125), "0.125");
        assert_eq!(num(-1.23456), "-1.235");
    }

    #[test]
    fn junk_and_hostile_input_is_rejected_without_panicking() {
        for junk in [
            "",
            "HACK the planet",
            "JOIN",
            "JOIN %zz",
            "POS 1 NaN 2 0 0",
            "POS 1 inf 2 0 0",
            "POS 1 2 3",
            "FIRE 0.5",
            "FIRE 0.5 0.1 extra",
            "SWITCH 9",
            "PING -1 0",
            "PING 5",
        ] {
            assert_eq!(ClientMessage::decode(junk), None, "{junk:?} should be refused");
        }
        for junk in [
            "SNAP 1 2 l 0 0:0 - - -",
            "SNAP 1 2 q 0 0:0 - - - -",
            "SNAP 1 2 l 0 0:0 1:bob - - -",
            "SNAP 1 2 l 0 0:0 - 10x1 - -",
            "SNAP 1 2 l 0 0:0 - - - 1:Z:3",
            "SHOT 1 2",
            "WELCOME 2 1",
            "PONG",
            "FULL now",
        ] {
            assert!(ServerMessage::decode(junk).is_none(), "{junk:?} should be refused");
        }
    }
}
