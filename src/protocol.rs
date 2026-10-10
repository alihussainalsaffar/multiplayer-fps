//! The messages, written as plain text. One message per UDP datagram.
//!
//! client -> server
//!   JOIN <name>                  I want to play
//!   POS <x> <y> <yaw> <life>     where I am (about 30 times a second)
//!   SHOOT                        I pulled the trigger
//!
//! server -> client
//!   WELCOME <id> <level>         you are in
//!   FULL                         no room left
//!   STATE <players>              everyone, about 30 times a second
//!   KILL <shooter> <victim>      someone was shot

/// The port the server listens on.
pub const PORT: u16 = 34254;
/// How many players fit on one server.
pub const MAX_PLAYERS: usize = 16;

#[derive(Debug, Clone, PartialEq)]
pub enum ClientMsg {
    Join { name: String },
    /// `life` counts the times this player has (re)spawned, so the server can
    /// ignore positions that were sent before the last respawn.
    Pos { x: f32, y: f32, yaw: f32, life: u32 },
    Shoot,
}

/// One player, as the server sends it in STATE.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerState {
    pub id: u32,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub yaw: f32,
    pub score: u32,
    pub life: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ServerMsg {
    Welcome { id: u32, level: u32 },
    Full,
    State(Vec<PlayerState>),
    Kill { shooter: u32, victim: u32 },
}

/// A finite number, or nothing.
fn number(word: Option<&str>) -> Option<f32> {
    word?.parse::<f32>().ok().filter(|n| n.is_finite())
}

impl ClientMsg {
    pub fn encode(&self) -> String {
        match self {
            ClientMsg::Join { name } => format!("JOIN {name}"),
            ClientMsg::Pos { x, y, yaw, life } => format!("POS {x:.3} {y:.3} {yaw:.3} {life}"),
            ClientMsg::Shoot => "SHOOT".to_string(),
        }
    }

    /// The message, or None if the text is not a valid message.
    pub fn decode(text: &str) -> Option<ClientMsg> {
        let mut words = text.split_whitespace();
        match words.next()? {
            "JOIN" => Some(ClientMsg::Join { name: words.next()?.to_string() }),
            "POS" => Some(ClientMsg::Pos {
                x: number(words.next())?,
                y: number(words.next())?,
                yaw: number(words.next())?,
                life: words.next()?.parse().ok()?,
            }),
            "SHOOT" => Some(ClientMsg::Shoot),
            _ => None,
        }
    }
}

impl ServerMsg {
    pub fn encode(&self) -> String {
        match self {
            ServerMsg::Welcome { id, level } => format!("WELCOME {id} {level}"),
            ServerMsg::Full => "FULL".to_string(),
            ServerMsg::State(players) => {
                let list: Vec<String> = players
                    .iter()
                    .map(|p| format!("{},{},{:.3},{:.3},{:.3},{},{}", p.id, p.name, p.x, p.y, p.yaw, p.score, p.life))
                    .collect();
                format!("STATE {}", list.join(";"))
            }
            ServerMsg::Kill { shooter, victim } => format!("KILL {shooter} {victim}"),
        }
    }

    pub fn decode(text: &str) -> Option<ServerMsg> {
        let mut words = text.split_whitespace();
        match words.next()? {
            "WELCOME" => Some(ServerMsg::Welcome {
                id: words.next()?.parse().ok()?,
                level: words.next()?.parse().ok()?,
            }),
            "FULL" => Some(ServerMsg::Full),
            "STATE" => {
                let mut players = Vec::new();
                for entry in words.next().unwrap_or("").split(';').filter(|e| !e.is_empty()) {
                    let mut f = entry.split(',');
                    players.push(PlayerState {
                        id: f.next()?.parse().ok()?,
                        name: f.next()?.to_string(),
                        x: number(f.next())?,
                        y: number(f.next())?,
                        yaw: number(f.next())?,
                        score: f.next()?.parse().ok()?,
                        life: f.next()?.parse().ok()?,
                    });
                }
                Some(ServerMsg::State(players))
            }
            "KILL" => Some(ServerMsg::Kill {
                shooter: words.next()?.parse().ok()?,
                victim: words.next()?.parse().ok()?,
            }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_messages_survive_the_trip() {
        for msg in [
            ClientMsg::Join { name: "Ali".into() },
            ClientMsg::Pos { x: 1.5, y: 2.25, yaw: -0.5, life: 3 },
            ClientMsg::Shoot,
        ] {
            assert_eq!(ClientMsg::decode(&msg.encode()), Some(msg));
        }
    }

    #[test]
    fn server_messages_survive_the_trip() {
        let player = PlayerState { id: 1, name: "Sara".into(), x: 1.5, y: 9.5, yaw: 3.0, score: 2, life: 1 };
        for msg in [
            ServerMsg::Welcome { id: 7, level: 2 },
            ServerMsg::Full,
            ServerMsg::State(vec![player.clone(), PlayerState { id: 2, ..player }]),
            ServerMsg::State(vec![]),
            ServerMsg::Kill { shooter: 1, victim: 2 },
        ] {
            assert_eq!(ServerMsg::decode(&msg.encode()), Some(msg));
        }
    }

    #[test]
    fn junk_is_refused() {
        for junk in ["", "HELLO", "JOIN", "POS 1 2", "POS 1 2 NaN 0"] {
            assert_eq!(ClientMsg::decode(junk), None, "{junk}");
        }
        for junk in ["", "HELLO", "WELCOME x 1", "STATE 1,a,b", "KILL 1"] {
            assert_eq!(ServerMsg::decode(junk), None, "{junk}");
        }
    }
}
