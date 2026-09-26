//! The world: who is here, and how client messages and time drive it.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;

use crate::game::movement::{collides, plausible_step_scaled};
use crate::game::rng::Rng;
use crate::game::trace::Target;
use crate::game::mount::mount_side;
use crate::game::{Gait, GameMode, Map, MatchPhase, Stance, Team, MAX_JUMP_HEIGHT, PLAYER_RADIUS};
use crate::protocol::{
    ClientMessage, Event, ServerInfo, ServerMessage, MAX_PLAYERS, PROTOCOL_VERSION,
};

use super::bots::BotScratch;
use super::events::EventLog;
use super::grenades::LiveGrenade;
use super::history::History;
use super::player::Player;
use super::rockets::Rocket;
use super::{
    Config, Outgoing, CHAT_INTERVAL, CHAT_MAX_CHARS, CLIENT_TIMEOUT, MAX_DT, MAX_PITCH,
    NAME_MAX_CHARS, SNAPSHOT_INTERVAL,
};

/// Two players closer than this overlap: two body radii.
pub(crate) const PERSONAL_SPACE: f32 = 2.0 * PLAYER_RADIUS;

pub struct World {
    pub(super) map: Map,
    pub(super) config: Config,
    /// Ordered by id, so snapshots and every "first player who..." rule are
    /// deterministic.
    pub(super) players: BTreeMap<u32, Player>,
    pub(super) by_address: HashMap<SocketAddr, u32>,
    /// Ids are never reused: a late packet about a departed player can never
    /// be mistaken for a newcomer.
    pub(super) next_id: u32,
    pub(super) rng: Rng,
    pub(super) rockets: Vec<Rocket>,
    pub(super) grenades: Vec<LiveGrenade>,
    /// Next projectile id, rockets and grenades alike.
    pub(super) next_rocket: u32,
    /// Everyone's pose over the last second, for lag compensation.
    pub(super) history: History,
    /// Reused for every shot, so tracing one does not allocate.
    pub(super) targets: Vec<Target>,
    pub(super) bot_scratch: BotScratch,
    /// Per map pickup spot: None while it is there, Some(time) it comes back.
    pub(super) pickup_back: Vec<Option<f64>>,
    pub(super) events: EventLog,
    pub(super) phase: MatchPhase,
    /// When the current phase ends (the warmup countdown, the match clock,
    /// the results screen). None while warming up without enough players.
    pub(super) phase_end: Option<f64>,
    /// Last Man Standing: when the next round starts, between rounds.
    pub(super) round_restart: Option<f64>,
    pub(super) round: u32,
    /// The warmup's "10 seconds to go" has been announced.
    pub(super) warned: bool,
    pub(super) snapshot_seq: u32,
    pub(super) next_snapshot: f64,
    pub(super) last_tick: Option<f64>,
    /// Messages produced while handling or ticking, handed out at the end.
    pub(super) outbox: Vec<Outgoing>,
    /// One line per join, leave, kill and phase change, for the operator.
    pub(super) log: Vec<String>,
}

impl World {
    pub fn new(map: Map, config: Config) -> World {
        let pickups = map.pickups.len();
        let seed = config.seed;
        World {
            map,
            config,
            players: BTreeMap::new(),
            by_address: HashMap::new(),
            next_id: 1,
            rng: Rng::new(seed),
            rockets: Vec::new(),
            grenades: Vec::new(),
            next_rocket: 1,
            history: History::new(),
            targets: Vec::with_capacity(MAX_PLAYERS),
            bot_scratch: BotScratch::default(),
            pickup_back: vec![None; pickups],
            events: EventLog::new(),
            phase: MatchPhase::Warmup,
            phase_end: None,
            round_restart: None,
            round: 0,
            warned: false,
            snapshot_seq: 0,
            next_snapshot: 0.0,
            last_tick: None,
            outbox: Vec::new(),
            log: Vec::new(),
        }
    }

    pub fn map(&self) -> &Map {
        &self.map
    }

    pub fn mode(&self) -> GameMode {
        self.config.mode
    }

    pub fn phase(&self) -> MatchPhase {
        self.phase
    }

    pub fn player_count(&self) -> usize {
        self.players.len()
    }

    /// Where a broadcast goes: every connected human.
    pub fn client_addresses(&self) -> impl Iterator<Item = SocketAddr> + '_ {
        self.by_address.keys().copied()
    }

    /// Log lines accumulated since the last call.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// React to one decoded datagram from `from`.
    pub fn handle(&mut self, from: SocketAddr, message: ClientMessage, now: f64) -> Vec<Outgoing> {
        let known = self.by_address.get(&from).copied();
        if let Some(player) = known.and_then(|id| self.players.get_mut(&id)) {
            player.last_seen = now;
        }
        match (message, known) {
            (ClientMessage::Join { name, skin }, _) => self.join(from, &name, skin, now),
            // Answered for anyone, so a server list can measure latency before
            // joining; one datagram out per datagram in amplifies nothing.
            (ClientMessage::Ping { stamp, rtt }, known) => {
                if let Some(player) = known.and_then(|id| self.players.get_mut(&id)) {
                    player.ping = rtt.min(9999);
                }
                self.outbox
                    .push(Outgoing::To(from, ServerMessage::Pong { stamp }));
            }
            // A LAN browser asking who is out there: one small datagram back.
            (ClientMessage::Discover, _) => {
                let info = self.info();
                self.outbox
                    .push(Outgoing::To(from, ServerMessage::Info(info)));
            }
            // Strangers only ever get to say JOIN.
            (_, None) => {}
            (
                ClientMessage::Input {
                    seq,
                    x,
                    y,
                    yaw,
                    pitch,
                    stance,
                    lift,
                    aim,
                    gait,
                    mount,
                },
                Some(id),
            ) => {
                if let Some(player) = self.players.get_mut(&id) {
                    if player.alive {
                        player.set_aim(aim, now);
                        // After the stance, which the gait depends on.
                        player.set_stance(stance, now);
                        player.set_gait(gait, now);
                    }
                }
                self.moved(id, seq, (x, y), (yaw, pitch), (stance, lift), now);
                // A mount only counts where the map really has an edge to
                // brace on, aimed and not on the run.
                let maze = &self.map.maze;
                if let Some(player) = self.players.get_mut(&id) {
                    player.mounted = mount
                        && player.alive
                        && player.aiming
                        && player.stance != Stance::Prone
                        && matches!(player.gait, Gait::Run | Gait::Walk)
                        && mount_side(maze, (player.x, player.y), player.yaw).is_some();
                }
            }
            (ClientMessage::Melee { yaw, pitch }, Some(id)) => {
                self.melee(id, yaw, pitch, now);
            }
            (ClientMessage::Throw { yaw, pitch }, Some(id)) => {
                self.throw(id, yaw, pitch, now);
            }
            (
                ClientMessage::Fire {
                    yaw,
                    pitch,
                    view_ms,
                },
                Some(id),
            ) => {
                // 0: the client has no snapshot yet, so no idea of our clock.
                let view = (view_ms != 0).then_some(view_ms as f64 / 1000.0);
                self.fire(id, yaw, pitch, view, now);
            }
            (ClientMessage::Switch { weapon }, Some(id)) => self.switch_weapon(id, weapon, now),
            (ClientMessage::Reload, Some(id)) => {
                self.start_reload(id, now);
            }
            (ClientMessage::Chat { team, text }, Some(id)) => self.chat(id, team, &text, now),
            (ClientMessage::Bye, Some(id)) => self.remove_player(id, "left", now),
        }
        std::mem::take(&mut self.outbox)
    }

    /// Advance the simulation to `now`: one fixed step of the server loop.
    pub fn tick(&mut self, now: f64) -> Vec<Outgoing> {
        let dt = self
            .last_tick
            .map_or(0.0, |last| (now - last).clamp(0.0, MAX_DT));
        self.last_tick = Some(now);

        self.drop_silent_clients(now);
        self.update_timers(now, dt);
        self.update_bots(now, dt);
        self.update_rockets(now, dt);
        self.update_grenades(now, dt);
        self.update_pickups(now);
        self.update_respawns(now);
        self.update_match(now);
        // Where everyone is as this tick's snapshot shows them: the timeline
        // a FIRE's view time refers to.
        self.history.record(
            now,
            self.players
                .values()
                .filter(|p| p.alive)
                .map(|p| p.target()),
        );

        // The epsilon keeps a 60 Hz tick landing on every other step despite
        // float drift in the sums.
        if now + 1e-6 >= self.next_snapshot {
            self.next_snapshot += SNAPSHOT_INTERVAL;
            if self.next_snapshot < now {
                self.next_snapshot = now + SNAPSHOT_INTERVAL;
            }
            if !self.by_address.is_empty() {
                let snapshot = self.snapshot(now);
                self.outbox
                    .push(Outgoing::Broadcast(ServerMessage::Snapshot(Box::new(
                        snapshot,
                    ))));
            }
        }
        std::mem::take(&mut self.outbox)
    }

    pub(super) fn announce(&mut self, text: String, now: f64) {
        self.events.push(Event::Announce { text }, now);
    }

    pub(super) fn name_of(&self, id: u32) -> String {
        self.players
            .get(&id)
            .map_or_else(|| format!("#{id}"), |p| p.name.clone())
    }

    fn join(&mut self, from: SocketAddr, name: &str, skin: u8, now: f64) {
        if let Some(&id) = self.by_address.get(&from) {
            // A retry: our WELCOME was lost. Same seat, same answer. The
            // sequence restarts in case the client itself restarted.
            if let Some(player) = self.players.get_mut(&id) {
                player.last_seq = None;
            }
            self.send_welcome(from, id);
            return;
        }
        if self.players.len() >= MAX_PLAYERS {
            self.outbox.push(Outgoing::To(from, ServerMessage::Full));
            return;
        }
        let id = self.seat(name, skin, Some(from), now);
        self.send_welcome(from, id);
    }

    fn send_welcome(&mut self, to: SocketAddr, id: u32) {
        let welcome = ServerMessage::Welcome {
            protocol: PROTOCOL_VERSION,
            id,
            mode: self.config.mode,
            map: Box::new(self.map.clone()),
        };
        self.outbox.push(Outgoing::To(to, welcome));
    }

    /// Add a player, human or bot, and bring them into the match.
    pub(super) fn seat(
        &mut self,
        name: &str,
        skin: u8,
        address: Option<SocketAddr>,
        now: f64,
    ) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        let name = self.unique_name(name);
        let team = self.team_for_joiner();
        self.players
            .insert(id, Player::new(id, name.clone(), skin, team, address, now));
        if let Some(address) = address {
            self.by_address.insert(address, id);
        }

        if self.one_life() {
            // One life per round: a latecomer watches until the next one.
            let (x, y) = self.spawn_point(id);
            if let Some(player) = self.players.get_mut(&id) {
                (player.x, player.y) = (x, y);
            }
        } else {
            self.respawn(id, now);
        }

        let joined = match team {
            Team::Red => format!("{name} joined the red team"),
            Team::Blue => format!("{name} joined the blue team"),
            Team::None => format!("{name} joined"),
        };
        let from = address.map_or_else(|| "the bot pool".to_string(), |a| a.to_string());
        self.log.push(format!("join: {name} (id {id}) from {from}"));
        self.announce(joined, now);
        id
    }

    pub(super) fn remove_player(&mut self, id: u32, why: &str, now: f64) {
        let Some(player) = self.players.remove(&id) else {
            return;
        };
        if let Some(address) = player.address {
            self.by_address.remove(&address);
        }
        self.log
            .push(format!("leave: {} (id {id}) {why}", player.name));
        self.announce(format!("{} {why}", player.name), now);
    }

    fn drop_silent_clients(&mut self, now: f64) {
        let silent: Vec<u32> = self
            .players
            .values()
            .filter(|p| p.address.is_some() && now - p.last_seen > CLIENT_TIMEOUT)
            .map(|p| p.id)
            .collect();
        for id in silent {
            self.remove_player(id, "timed out", now);
        }
    }

    /// Trimmed, printable, short, and never a copy of someone else's name.
    fn unique_name(&self, wanted: &str) -> String {
        let base: String = wanted
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(NAME_MAX_CHARS)
            .collect();
        let base = if base.trim().is_empty() {
            "player".to_string()
        } else {
            base.trim().to_string()
        };
        let taken = |name: &str| {
            self.players
                .values()
                .any(|p| p.name.eq_ignore_ascii_case(name))
        };
        if !taken(&base) {
            return base;
        }
        (2..)
            .map(|n| format!("{base}{n}"))
            .find(|name| !taken(name))
            .expect("some suffix is free")
    }

    /// The smaller team, red on a tie; no team outside team modes.
    fn team_for_joiner(&self) -> Team {
        if !self.config.mode.has_teams() {
            return Team::None;
        }
        let count = |team| self.players.values().filter(|p| p.team == team).count();
        if count(Team::Red) <= count(Team::Blue) {
            Team::Red
        } else {
            Team::Blue
        }
    }

    /// A POS from a client: accepted only if it is newer than the last one,
    /// the player is alive, and it is somewhere a player could have walked to
    /// in their stance, without walking into someone.
    fn moved(
        &mut self,
        id: u32,
        seq: u32,
        (x, y): (f32, f32),
        (yaw, pitch): (f32, f32),
        (stance, lift): (Stance, f32),
        now: f64,
    ) {
        let blocked = self.blocked_by_player(id, (x, y));
        let maze = &self.map.maze;
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        if !player.alive || player.last_seq.is_some_and(|last| seq <= last) {
            return;
        }
        // The aim is harmless to accept even when the position is not.
        player.yaw = yaw;
        player.pitch = pitch.clamp(-MAX_PITCH, MAX_PITCH);
        player.set_stance(stance, now);
        // Nobody jumps higher than the jump allows, or from prone.
        player.lift = if stance.can_jump() {
            lift.clamp(0.0, MAX_JUMP_HEIGHT)
        } else {
            0.0
        };
        if maze.is_wall(x.floor() as i32, y.floor() as i32) || collides(maze, x, y) || blocked {
            return;
        }
        // Stance and gait, with a moment's grace after either changes.
        let speed = player.speed_allowance(now);
        let elapsed = (now - player.moved_at) as f32;
        if !plausible_step_scaled((player.x, player.y), (x, y), elapsed, speed) {
            return;
        }
        (player.x, player.y) = (x, y);
        player.last_seq = Some(seq);
        player.moved_at = now;
    }

    /// Would moving `id` to `to` walk them into another living player?
    /// Soft: someone already overlapping another (spawned on them, or pushed
    /// there by lag) may move freely until they are apart, so nobody sticks.
    pub(super) fn blocked_by_player(&self, id: u32, to: (f32, f32)) -> bool {
        let Some(me) = self.players.get(&id) else {
            return false;
        };
        let reach = PERSONAL_SPACE * PERSONAL_SPACE;
        let apart = |a: (f32, f32), b: (f32, f32)| {
            let (dx, dy) = (a.0 - b.0, a.1 - b.1);
            dx * dx + dy * dy >= reach
        };
        self.players.values().any(|other| {
            other.id != id
                && other.alive
                && !apart(to, (other.x, other.y))
                && apart((me.x, me.y), (other.x, other.y))
        })
    }

    /// What a LAN browser shows for this server.
    pub fn info(&self) -> ServerInfo {
        ServerInfo {
            protocol: PROTOCOL_VERSION,
            mode: self.config.mode,
            players: self.players.values().filter(|p| !p.is_bot()).count() as u32,
            max_players: MAX_PLAYERS as u32,
            map_name: self.map.name.clone(),
        }
    }

    fn chat(&mut self, id: u32, team: bool, text: &str, now: f64) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        if now - player.last_chat < CHAT_INTERVAL {
            return;
        }
        let text: String = text
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(CHAT_MAX_CHARS)
            .collect();
        let text = text.trim_end().to_string();
        if text.is_empty() {
            return;
        }
        player.last_chat = now;
        // Team chat only means something with teams; everywhere else it is
        // everyone's. Snapshots go to all alike: clients hide other teams'.
        let team = team && self.config.mode.has_teams();
        let channel = match (team, player.team) {
            (true, Team::Red) => " (team red)",
            (true, Team::Blue) => " (team blue)",
            (true, Team::None) => " (team)",
            (false, _) => "",
        };
        self.log
            .push(format!("chat{channel}: {}: {text}", player.name));
        self.events.push(
            Event::Chat {
                player: id,
                team,
                text,
            },
            now,
        );
    }
}
