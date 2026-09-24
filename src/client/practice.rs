//! Games this machine runs itself: "Play vs bots" and "Host a game".
//!
//! Either way the server is the ordinary server binary, run as a child
//! process with the options picked on the setup screen, so a local match
//! plays by exactly the same rules as an online one. A practice server gets
//! a free port of its own; a hosted one takes the standard port so friends
//! (and the LAN browser) find it. The server stops when the match is left.

use std::net::{Ipv4Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::game::arena::{arena_map, ArenaSize, ALL_ARENA_SIZES};
use crate::game::{GameMode, Map, Theme};
use crate::protocol::DEFAULT_PORT;
use crate::server::BotSkill;

/// Which map to play.
#[derive(Debug, Clone, PartialEq)]
pub enum MapChoice {
    /// A symmetric arena, generated from a seed.
    Arena(ArenaSize),
    /// One of the three graded maze levels.
    Level(u32),
    /// A map file (the hand-made ones in `mazes/`, or the editor's).
    File(PathBuf),
}

impl MapChoice {
    pub fn label(&self) -> String {
        match self {
            MapChoice::Arena(size) => format!("Arena - {}", capitalised(size.code())),
            MapChoice::Level(level) => format!("Maze level {level}"),
            MapChoice::File(path) => map_title(path),
        }
    }

    /// Build the map for a preview; the server builds its own the same way.
    pub fn build(&self, seed: u64) -> Result<Map, String> {
        match self {
            MapChoice::Arena(size) => Ok(arena_map(*size, seed, Theme::Facility)),
            MapChoice::Level(level) => Ok(Map::generated(*level)),
            MapChoice::File(path) => Map::load_from_file(&path.to_string_lossy()),
        }
    }

    pub fn is_arena(&self) -> bool {
        matches!(self, MapChoice::Arena(_))
    }
}

/// Every map on offer: the arenas, the graded levels, then every map file
/// in `mazes/` (sorted, so the list is stable).
pub fn map_catalogue() -> Vec<MapChoice> {
    let mut maps: Vec<MapChoice> = ALL_ARENA_SIZES.iter().map(|s| MapChoice::Arena(*s)).collect();
    maps.extend((1..=3).map(MapChoice::Level));
    maps.extend(map_files(Path::new("mazes")).into_iter().map(MapChoice::File));
    maps
}

fn map_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("map" | "maze")))
        .collect();
    files.sort();
    files
}

/// "reactor.map" -> "Reactor".
fn map_title(path: &Path) -> String {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("map");
    capitalised(&stem.replace(['_', '-'], " "))
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// Everything the setup screen decides about a match.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchSetup {
    pub map: MapChoice,
    /// The arena seed (ignored for other maps).
    pub seed: u64,
    /// None keeps the map's own look.
    pub theme: Option<Theme>,
    pub mode: GameMode,
    pub bots: u32,
    pub skill: BotSkill,
    /// None: the mode's default.
    pub frag_limit: Option<u32>,
    pub time_limit_minutes: u32,
    /// Seconds of warmup before the match goes live.
    pub warmup_seconds: u32,
}

impl Default for MatchSetup {
    fn default() -> Self {
        MatchSetup {
            map: MapChoice::Arena(ArenaSize::Medium),
            seed: 1,
            theme: None,
            mode: GameMode::Deathmatch,
            bots: 5,
            skill: BotSkill::Normal,
            frag_limit: None,
            time_limit_minutes: 10,
            warmup_seconds: 30,
        }
    }
}

impl MatchSetup {
    /// The server's command line for this match.
    pub fn server_args(&self, port: u16) -> Vec<String> {
        let mut args = vec!["--port".to_string(), port.to_string()];
        match &self.map {
            MapChoice::Arena(size) => {
                args.extend(["--arena".into(), size.code().into(), "--seed".into(), self.seed.to_string()]);
            }
            MapChoice::Level(level) => args.extend(["--level".into(), level.to_string()]),
            MapChoice::File(path) => args.extend(["--maze".into(), path.to_string_lossy().into_owned()]),
        }
        if let Some(theme) = self.theme {
            args.extend(["--theme".into(), theme.code().into()]);
        }
        args.extend([
            "--mode".into(),
            self.mode.code().into(),
            "--bots".into(),
            self.bots.to_string(),
            "--bot-skill".into(),
            self.skill.code().into(),
            "--time-limit".into(),
            self.time_limit_minutes.to_string(),
            "--warmup".into(),
            self.warmup_seconds.to_string(),
        ]);
        if let Some(frags) = self.frag_limit {
            args.extend(["--frag-limit".into(), frags.to_string()]);
        }
        args
    }
}

impl MatchSetup {
    /// Read one `match.*` line of the settings file; false if it is not one.
    /// A bad value keeps the current choice.
    pub fn parse_line(&mut self, key: &str, value: &str) -> bool {
        let Some(key) = key.strip_prefix("match.") else {
            return false;
        };
        match key {
            "map" => {
                let choice = match value.split_once(':') {
                    Some(("arena", size)) => ArenaSize::from_code(size).map(MapChoice::Arena),
                    Some(("level", n)) => n.parse().ok().filter(|l| (1..=3).contains(l)).map(MapChoice::Level),
                    Some(("file", path)) if Path::new(path).exists() => Some(MapChoice::File(PathBuf::from(path))),
                    _ => None,
                };
                if let Some(choice) = choice {
                    self.map = choice;
                }
            }
            "seed" => self.seed = value.parse().unwrap_or(self.seed),
            "theme" => self.theme = if value == "map" { None } else { Theme::from_code(value).or(self.theme) },
            "mode" => self.mode = GameMode::from_code(value).unwrap_or(self.mode),
            "bots" => self.bots = value.parse().ok().filter(|b| *b <= 15).unwrap_or(self.bots),
            "skill" => self.skill = BotSkill::from_code(value).unwrap_or(self.skill),
            "frags" => self.frag_limit = if value == "default" { None } else { value.parse().ok().or(self.frag_limit) },
            "warmup" => {
                self.warmup_seconds = value.parse().ok().filter(|s| (5..=120).contains(s)).unwrap_or(self.warmup_seconds)
            }
            "minutes" => {
                self.time_limit_minutes = value.parse().ok().filter(|m| (1..=60).contains(m)).unwrap_or(self.time_limit_minutes)
            }
            _ => {}
        }
        true
    }

    pub fn write_text(&self, text: &mut String) {
        let map = match &self.map {
            MapChoice::Arena(size) => format!("arena:{}", size.code()),
            MapChoice::Level(level) => format!("level:{level}"),
            MapChoice::File(path) => format!("file:{}", path.to_string_lossy()),
        };
        text.push_str(&format!(
            "\n# the last match set up from the menu\nmatch.map = {map}\nmatch.seed = {}\nmatch.theme = {}\n\
             match.mode = {}\nmatch.bots = {}\nmatch.skill = {}\nmatch.frags = {}\nmatch.minutes = {}\n\
             match.warmup = {}\n",
            self.seed,
            self.theme.map_or("map", Theme::code),
            self.mode.code(),
            self.bots,
            self.skill.code(),
            self.frag_limit.map_or("default".to_string(), |f| f.to_string()),
            self.time_limit_minutes,
            self.warmup_seconds,
        ));
    }
}

/// Private practice, or a game others can join.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hosting {
    Private,
    Public,
}

/// A running local server. Dropping it stops the server.
pub struct LocalServer {
    child: Child,
    /// Where this client connects.
    pub address: String,
    /// Where other players connect, when hosting.
    pub public_address: Option<String>,
}

impl LocalServer {
    pub fn start(setup: &MatchSetup, hosting: Hosting) -> Result<LocalServer, String> {
        let exe = server_executable()?;
        let port = match hosting {
            Hosting::Public => DEFAULT_PORT,
            // Let the OS pick a free port, then hand it to the server. There
            // is a tiny window where something else could take it; the
            // start-up check below catches that.
            Hosting::Private => UdpSocket::bind("127.0.0.1:0")
                .and_then(|s| s.local_addr())
                .map_err(|e| format!("no free port: {e}"))?
                .port(),
        };
        let mut child = Command::new(&exe)
            .args(setup.server_args(port))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", exe.display()))?;

        // A server that cannot bind its port (another game is already hosted
        // here) or cannot load its map exits at once: report that instead of
        // a vague "no answer" later.
        let deadline = Instant::now() + Duration::from_millis(400);
        while Instant::now() < deadline {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(match hosting {
                    Hosting::Public => format!(
                        "the server stopped at once ({status}): is a game already hosted on port {DEFAULT_PORT}?"
                    ),
                    Hosting::Private => format!("the server stopped at once ({status})"),
                });
            }
            std::thread::sleep(Duration::from_millis(40));
        }

        Ok(LocalServer {
            child,
            address: format!("127.0.0.1:{port}"),
            public_address: (hosting == Hosting::Public)
                .then(|| lan_address().map(|ip| format!("{ip}:{port}")))
                .flatten(),
        })
    }

    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// This machine's address on the local network, as others would dial it.
/// "Connecting" a UDP socket sends nothing; it only makes the OS choose the
/// outgoing interface, whose address is the answer.
pub fn lan_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect(("192.0.2.1", 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_unspecified() && !ip.is_loopback() => Some(ip),
        _ => None,
    }
}

/// The server binary built alongside this client.
fn server_executable() -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = me.parent().ok_or("the client has no folder")?;
    let name = if cfg!(windows) { "server.exe" } else { "server" };
    let path = dir.join(name);
    if path.exists() {
        Ok(path)
    } else {
        Err(format!(
            "{} not found - build it with `cargo build --release --bin server`",
            path.display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_offers_arenas_levels_and_the_shipped_maps() {
        let maps = map_catalogue();
        assert!(maps.contains(&MapChoice::Arena(ArenaSize::Small)));
        assert!(maps.contains(&MapChoice::Level(3)));
        let files: Vec<String> = maps
            .iter()
            .filter(|m| matches!(m, MapChoice::File(_)))
            .map(MapChoice::label)
            .collect();
        for name in ["Reactor", "Crypt", "Grid"] {
            assert!(files.iter().any(|f| f == name), "{name} missing from {files:?}");
        }
    }

    #[test]
    fn every_catalogue_map_builds() {
        for map in map_catalogue() {
            let built = map.build(7).unwrap_or_else(|e| panic!("{}: {e}", map.label()));
            assert!(!built.spawns.is_empty(), "{} has no spawns", map.label());
        }
    }

    #[test]
    fn the_server_command_line_carries_every_choice() {
        let setup = MatchSetup {
            map: MapChoice::Arena(ArenaSize::Large),
            seed: 42,
            theme: Some(Theme::Neon),
            mode: GameMode::TeamDeathmatch,
            bots: 7,
            skill: BotSkill::Hard,
            frag_limit: Some(30),
            time_limit_minutes: 15,
            warmup_seconds: 45,
        };
        let args = setup.server_args(5000).join(" ");
        assert_eq!(
            args,
            "--port 5000 --arena large --seed 42 --theme neon --mode tdm --bots 7 --bot-skill hard \
             --time-limit 15 --warmup 45 --frag-limit 30"
        );
        let file = MatchSetup {
            map: MapChoice::File(PathBuf::from("mazes/crypt.map")),
            ..MatchSetup::default()
        };
        assert!(file.server_args(1).join(" ").contains("--maze mazes/crypt.map"));
        assert!(!file.server_args(1).join(" ").contains("--frag-limit"));
    }

    #[test]
    fn a_setup_survives_the_settings_file() {
        let setup = MatchSetup {
            map: MapChoice::Level(3),
            seed: 99,
            theme: Some(Theme::Dungeon),
            mode: GameMode::LastManStanding,
            bots: 3,
            skill: BotSkill::Easy,
            frag_limit: Some(7),
            time_limit_minutes: 20,
            warmup_seconds: 60,
        };
        let mut text = String::new();
        setup.write_text(&mut text);
        let mut back = MatchSetup::default();
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            if let Some((k, v)) = line.split_once('=') {
                assert!(back.parse_line(k.trim(), v.trim()), "{line}");
            }
        }
        assert_eq!(back, setup);
        assert!(!back.parse_line("fov", "90"));
        back.parse_line("match.bots", "99");
        assert_eq!(back.bots, 3, "out of range is ignored");
    }

    #[test]
    fn map_titles_read_well() {
        assert_eq!(map_title(Path::new("mazes/reactor.map")), "Reactor");
        assert_eq!(map_title(Path::new("mazes/my_cool-map.maze")), "My cool map");
        assert_eq!(MapChoice::Arena(ArenaSize::Medium).label(), "Arena - Medium");
    }
}
