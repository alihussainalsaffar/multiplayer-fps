//! The UDP wire protocol: one plain-text message per datagram.
//!
//! Client -> server: `JOIN name`, `POS x y angle`, `SHOOT victim`, `BYE`
//! Server -> client: `WELCOME id level maze`, `STATE players`, `FIRE shooter`,
//! `FULL`
//!
//! `SHOOT 0` means "fired at nothing": ids start at 1, so 0 is free and a miss
//! still reaches the server, which is what lets everyone see the tracer.

pub const DEFAULT_PORT: u16 = 34254;
pub const MAX_PLAYERS: usize = 16;

#[derive(Debug, Clone, PartialEq)]
pub enum ClientMessage {
    Join { name: String },
    Position { x: f32, y: f32, angle: f32 },
    Shoot { victim: u32 },
    Bye,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerState {
    pub id: u32,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub angle: f32,
    pub health: i32,
    pub score: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ServerMessage {
    Welcome { id: u32, level: u32, maze: String },
    State { players: Vec<PlayerState> },
    /// Someone pulled the trigger; the client draws a tracer from their muzzle.
    /// Sent on every accepted shot, hit or miss, so a miss is visible too.
    Fire { shooter: u32 },
    Full,
}

impl ClientMessage {
    pub fn encode(&self) -> String {
        match self {
            ClientMessage::Join { name } => format!("JOIN {name}"),
            ClientMessage::Position { x, y, angle } => format!("POS {x} {y} {angle}"),
            ClientMessage::Shoot { victim } => format!("SHOOT {victim}"),
            ClientMessage::Bye => "BYE".to_string(),
        }
    }

    pub fn decode(data: &str) -> Option<Self> {
        let mut parts = data.trim().splitn(2, ' ');
        match parts.next()? {
            "JOIN" => {
                let name = parts.next()?.trim();
                if name.is_empty() {
                    return None;
                }
                Some(ClientMessage::Join {
                    name: name.to_string(),
                })
            }
            "POS" => {
                let rest = parts.next()?;
                let mut numbers = rest.split(' ');
                Some(ClientMessage::Position {
                    x: numbers.next()?.parse().ok()?,
                    y: numbers.next()?.parse().ok()?,
                    angle: numbers.next()?.parse().ok()?,
                })
            }
            "SHOOT" => Some(ClientMessage::Shoot {
                victim: parts.next()?.trim().parse().ok()?,
            }),
            "BYE" => Some(ClientMessage::Bye),
            _ => None,
        }
    }
}

impl ServerMessage {
    pub fn encode(&self) -> String {
        match self {
            ServerMessage::Welcome { id, level, maze } => {
                format!("WELCOME {id} {level} {maze}")
            }
            ServerMessage::State { players } => {
                let body: Vec<String> = players
                    .iter()
                    .map(|p| {
                        format!(
                            "{}:{}:{}:{}:{}:{}:{}",
                            p.id, p.name, p.x, p.y, p.angle, p.health, p.score
                        )
                    })
                    .collect();
                format!("STATE {}", body.join(";"))
            }
            ServerMessage::Fire { shooter } => format!("FIRE {shooter}"),
            ServerMessage::Full => "FULL".to_string(),
        }
    }

    pub fn decode(data: &str) -> Option<Self> {
        let mut parts = data.trim().splitn(2, ' ');
        match parts.next()? {
            "WELCOME" => {
                let rest = parts.next()?;
                let mut fields = rest.splitn(3, ' ');
                Some(ServerMessage::Welcome {
                    id: fields.next()?.parse().ok()?,
                    level: fields.next()?.parse().ok()?,
                    maze: fields.next()?.to_string(),
                })
            }
            "STATE" => {
                let rest = parts.next().unwrap_or("");
                let mut players = Vec::new();
                for entry in rest.split(';').filter(|e| !e.is_empty()) {
                    let fields: Vec<&str> = entry.split(':').collect();
                    if fields.len() != 7 {
                        return None;
                    }
                    players.push(PlayerState {
                        id: fields[0].parse().ok()?,
                        name: fields[1].to_string(),
                        x: fields[2].parse().ok()?,
                        y: fields[3].parse().ok()?,
                        angle: fields[4].parse().ok()?,
                        health: fields[5].parse().ok()?,
                        score: fields[6].parse().ok()?,
                    });
                }
                Some(ServerMessage::State { players })
            }
            "FIRE" => Some(ServerMessage::Fire {
                shooter: parts.next()?.trim().parse().ok()?,
            }),
            "FULL" => Some(ServerMessage::Full),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_messages_roundtrip() {
        let messages = [
            ClientMessage::Join {
                name: "alice".to_string(),
            },
            ClientMessage::Position {
                x: 1.5,
                y: 2.25,
                angle: -0.75,
            },
            ClientMessage::Shoot { victim: 7 },
            ClientMessage::Bye,
        ];
        for message in messages {
            let decoded = ClientMessage::decode(&message.encode()).unwrap();
            assert_eq!(decoded, message);
        }
    }

    #[test]
    fn server_messages_roundtrip() {
        let messages = [
            ServerMessage::Welcome {
                id: 3,
                level: 2,
                maze: "###|#.#|###".to_string(),
            },
            ServerMessage::State {
                players: vec![PlayerState {
                    id: 1,
                    name: "bob".to_string(),
                    x: 3.5,
                    y: 4.5,
                    angle: 1.25,
                    health: 66,
                    score: 4,
                }],
            },
            ServerMessage::State { players: vec![] },
            ServerMessage::Fire { shooter: 5 },
            ServerMessage::Full,
        ];
        for message in messages {
            let decoded = ServerMessage::decode(&message.encode()).unwrap();
            assert_eq!(decoded, message);
        }
    }

    #[test]
    fn junk_is_rejected() {
        assert!(ClientMessage::decode("HACK the planet").is_none());
        assert!(ClientMessage::decode("JOIN ").is_none());
        assert!(ServerMessage::decode("STATE 1:only:three").is_none());
    }

    #[test]
    fn fire_roundtrips_on_the_wire() {
        let message = ServerMessage::Fire { shooter: 12 };
        assert_eq!(message.encode(), "FIRE 12");
        assert_eq!(ServerMessage::decode("FIRE 12"), Some(message));
    }

    #[test]
    fn shoot_at_nothing_decodes_as_victim_zero() {
        // The client sends SHOOT 0 on a miss so the server still broadcasts it.
        assert_eq!(
            ClientMessage::decode("SHOOT 0"),
            Some(ClientMessage::Shoot { victim: 0 })
        );
    }

    #[test]
    fn a_broken_fire_is_rejected_without_panicking() {
        assert!(ServerMessage::decode("FIRE").is_none());
        assert!(ServerMessage::decode("FIRE ").is_none());
        assert!(ServerMessage::decode("FIRE nobody").is_none());
        assert!(ServerMessage::decode("FIRE -1").is_none());
    }
}
