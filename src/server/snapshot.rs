//! The snapshot: the whole visible world, as every client receives it.

use crate::protocol::Snapshot;

use super::world::World;

impl World {
    /// Build the next snapshot. Each call is a new one, with a new `seq`.
    pub fn snapshot(&mut self, now: f64) -> Snapshot {
        self.snapshot_seq += 1;
        Snapshot {
            seq: self.snapshot_seq,
            server_ms: (now * 1000.0) as u32,
            phase: self.phase,
            time_left: self.time_left(now),
            team_score: self.team_score(),
            players: self.players.values().map(|p| p.snap(now)).collect(),
            pickups: self.pickups_available(),
            rockets: self
                .rockets
                .iter()
                .map(|r| r.snap())
                .chain(self.grenades.iter().map(|g| g.snap()))
                .collect(),
            events: self.events.recent(now),
        }
    }
}
