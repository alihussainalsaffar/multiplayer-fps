//! Smooth motion for everyone who is not us.
//!
//! Snapshots arrive 30 times a second, so drawing other players at their
//! latest reported position makes them step rather than move, and a late
//! datagram makes them stutter. Instead they are drawn a little in the past -
//! `DELAY_MS` behind the server's clock - blended between the two snapshots
//! either side of that moment. By then both snapshots have almost always
//! arrived, so the motion is smooth even over a jittery network.

use std::collections::{HashMap, VecDeque};

use macroquad::math::vec3;

use super::state::{ClientState, FxEvent, RemotePlayer, RocketView};
use crate::game::weapons::{aim_dir, Weapon};
use crate::game::{Stance, MOVE_SPEED};
use crate::protocol::{PlayerSnap, ProjectileKind, Snapshot, FLAG_AIMING, FLAG_SLIDING, FLAG_SPRINTING, FLAG_WALKING};
use crate::rig::AnimState;

/// How far in the past other players are drawn. Two snapshot intervals plus
/// headroom for jitter: enough to nearly always have a snapshot on each side.
pub const DELAY_MS: f64 = 100.0;
/// How far a player may be pushed past the newest snapshot when one is late,
/// before they simply hold still.
const MAX_EXTRAPOLATE_MS: f64 = 150.0;
/// Metres walked per footstep sound.
const STRIDE: f32 = 0.62;
/// How fast a remote player's pose follows a stance change, per second.
const STANCE_EASE: f32 = 12.0;

/// Per-player animation that lives across frames.
#[derive(Debug, Clone, Default)]
struct Track {
    walk_phase: f32,
    speed: f32,
    recoil: f32,
    death: f32,
    crouch: f32,
    prone: f32,
    aim: f32,
    sprint: f32,
    slide: f32,
    melee: f32,
    last: Option<(f32, f32)>,
    step_distance: f32,
}

pub struct Interp {
    /// Recent snapshots, oldest first, with the server time they were taken.
    buffer: VecDeque<Box<Snapshot>>,
    /// Estimated `server_ms - local_ms`.
    offset: Option<f64>,
    tracks: HashMap<u32, Track>,
}

impl Default for Interp {
    fn default() -> Self {
        Interp::new()
    }
}

impl Interp {
    pub fn new() -> Interp {
        Interp {
            buffer: VecDeque::new(),
            offset: None,
            tracks: HashMap::new(),
        }
    }

    /// Add a snapshot that has just arrived at local time `local_ms`.
    pub fn push(&mut self, snapshot: Box<Snapshot>, local_ms: f64) {
        // The offset sample is smallest when the datagram was delayed most, so
        // the least-delayed arrival is the truest: follow increases at once and
        // decreases slowly, which also tracks slow clock drift.
        let sample = snapshot.server_ms as f64 - local_ms;
        self.offset = Some(match self.offset {
            None => sample,
            Some(offset) if sample > offset => sample,
            Some(offset) => offset + (sample - offset) * 0.02,
        });
        self.buffer.push_back(snapshot);
        // A second of history is far more than the delay ever needs.
        while self.buffer.len() > 32 {
            self.buffer.pop_front();
        }
    }

    /// A player fired: kick their arms for the animation.
    pub fn recoil(&mut self, id: u32) {
        self.tracks.entry(id).or_default().recoil = 1.0;
    }

    /// A player swung a melee strike: play it on their body.
    pub fn melee(&mut self, id: u32) {
        self.tracks.entry(id).or_default().melee = 1.0;
    }

    /// The server time at which to draw other players.
    fn render_time(&self, local_ms: f64) -> Option<f64> {
        Some(local_ms + self.offset? - DELAY_MS)
    }

    /// Rebuild `state.remotes` and `state.rockets` for this frame.
    pub fn update(&mut self, state: &mut ClientState, local_ms: f64, dt: f32, fx: &mut Vec<FxEvent>) {
        let Some(time) = self.render_time(local_ms) else {
            return;
        };
        state.view_ms = time.max(0.0) as u32;
        let buffer = &self.buffer;
        let tracks = &mut self.tracks;
        let Some((a, b, t)) = bracket(buffer, time) else {
            return;
        };
        let newest_ms = buffer.back().map_or(0.0, |s| s.server_ms as f64);
        // Past the newest snapshot (a late datagram): carry on a little along
        // the last known motion rather than freezing, then hold.
        let ahead_ms = (time - newest_ms).clamp(0.0, MAX_EXTRAPOLATE_MS);

        let mut remotes = Vec::with_capacity(b.players.len());
        for newer in b.players.iter().filter(|p| p.id != state.my_id) {
            let older = a.players.iter().find(|p| p.id == newer.id).unwrap_or(newer);
            let (mut x, mut y) = (lerp(older.x, newer.x, t), lerp(older.y, newer.y, t));
            if ahead_ms > 0.0 {
                if let Some(before) = previous_of(buffer, newer.id) {
                    let span = (b.server_ms as f64 - before.1).max(1.0);
                    let k = (ahead_ms / span) as f32;
                    x += (newer.x - before.0 .0) * k;
                    y += (newer.y - before.0 .1) * k;
                }
            }
            // A respawn is a teleport, not a very fast walk: do not blend it.
            let teleported = (newer.x - older.x).hypot(newer.y - older.y) > 2.0;
            if teleported {
                x = newer.x;
                y = newer.y;
            }
            let yaw = lerp_angle(older.yaw, newer.yaw, t);
            let pitch = lerp(older.pitch, newer.pitch, t);

            let track = tracks.entry(newer.id).or_default();
            let moved = track
                .last
                .filter(|_| !teleported)
                .map_or(0.0, |(lx, ly)| (x - lx).hypot(y - ly));
            track.last = Some((x, y));
            let target_speed = if dt > 0.0 {
                (moved / dt / MOVE_SPEED).clamp(0.0, 1.0)
            } else {
                track.speed
            };
            track.speed += (target_speed - track.speed) * (dt * 10.0).min(1.0);
            // Stride length sets the leg swing rate, so feet do not skate.
            track.walk_phase += moved * 7.0;
            track.recoil = (track.recoil - dt * 5.0).max(0.0);
            track.melee = (track.melee - dt / crate::game::mount::MELEE_TIME).max(0.0);
            // Ease between stances over about a sixth of a second.
            let ease = (dt * STANCE_EASE).min(1.0);
            let (want_crouch, want_prone) = match newer.stance {
                Stance::Stand => (0.0, 0.0),
                Stance::Crouch => (1.0, 0.0),
                Stance::Prone => (0.0, 1.0),
            };
            track.crouch += (want_crouch - track.crouch) * ease;
            track.prone += (want_prone - track.prone) * ease;
            // Remote sights come up over the weapon's own aim-in time.
            let aiming = newer.alive() && newer.flags & FLAG_AIMING != 0;
            let aim_step = dt / newer.weapon.spec().ads_time.max(0.05);
            track.aim = if aiming { (track.aim + aim_step).min(1.0) } else { (track.aim - aim_step).max(0.0) };
            // Into and out of a sprint or a slide over about a tenth of a second.
            let gait_ease = (dt * 9.0).min(1.0);
            let flag = |bit: u8| if newer.alive() && newer.flags & bit != 0 { 1.0 } else { 0.0 };
            track.sprint += (flag(FLAG_SPRINTING) - track.sprint) * gait_ease;
            track.slide += (flag(FLAG_SLIDING) - track.slide) * gait_ease;
            let lift = lerp(older.lift, newer.lift, t).max(0.0);
            track.death = if newer.alive() {
                0.0
            } else {
                (track.death + dt * 2.2).min(1.0)
            };
            // Walking is silent, and a slide is a scrape, not steps.
            if newer.alive() && newer.flags & (FLAG_WALKING | FLAG_SLIDING) == 0 {
                track.step_distance += moved;
                if track.step_distance >= STRIDE {
                    track.step_distance = 0.0;
                    fx.push(FxEvent::Footstep {
                        pos: vec3(x, 0.0, y),
                        mine: false,
                    });
                }
            }

            remotes.push(RemotePlayer {
                snap: newer.clone(),
                x,
                y,
                yaw,
                pitch,
                anim: AnimState {
                    walk_phase: track.walk_phase,
                    speed: track.speed,
                    aim_pitch: pitch,
                    recoil: track.recoil,
                    death: track.death,
                    // Offset per player so a crowd does not breathe in unison.
                    time: state.time + newer.id as f32 * 0.37,
                    crouch: track.crouch,
                    prone: track.prone,
                    lift,
                    aim: track.aim,
                    sprint: track.sprint,
                    slide: track.slide,
                    melee: track.melee,
                },
            });
        }
        // Forget the animation of anyone who left.
        tracks.retain(|id, _| b.players.iter().any(|p| p.id == *id));
        state.remotes = remotes;

        state.rockets = b
            .rockets
            .iter()
            .map(|newer| {
                let dir = aim_dir(newer.yaw, newer.pitch);
                let pos = match a.rockets.iter().find(|r| r.id == newer.id) {
                    Some(older) => vec3(
                        lerp(older.x, newer.x, t),
                        lerp(older.y, newer.y, t),
                        lerp(older.z, newer.z, t),
                    ),
                    // A grenade arcs and bounces: show it where it is.
                    None if newer.kind == ProjectileKind::Grenade => vec3(newer.x, newer.y, newer.z),
                    // Launched after the older snapshot: it flies straight, so
                    // step back along its path to the render time.
                    None => {
                        let back = ((b.server_ms as f64 - time) / 1000.0) as f32
                            * Weapon::Rocket.spec().projectile_speed;
                        vec3(newer.x, newer.y, newer.z) - dir * back.max(0.0)
                    }
                };
                RocketView {
                    kind: newer.kind,
                    id: newer.id,
                    pos,
                    dir,
                    owner: newer.owner,
                }
            })
            .collect();
    }

}

/// The two snapshots either side of `time` and how far between them it is.
/// A free function over the buffer (not a method) so the caller can keep it
/// borrowed while updating the per-player tracks.
fn bracket(buffer: &VecDeque<Box<Snapshot>>, time: f64) -> Option<(&Snapshot, &Snapshot, f32)> {
    let newest = buffer.back()?;
    if buffer.len() == 1 || time >= newest.server_ms as f64 {
        return Some((newest, newest, 0.0));
    }
    let oldest = buffer.front()?;
    if time <= oldest.server_ms as f64 {
        return Some((oldest, oldest, 0.0));
    }
    let later = buffer.iter().position(|s| s.server_ms as f64 >= time)?;
    let (a, b) = (&buffer[later - 1], &buffer[later]);
    let span = (b.server_ms as f64 - a.server_ms as f64).max(1.0);
    let t = ((time - a.server_ms as f64) / span) as f32;
    Some((a, b, t.clamp(0.0, 1.0)))
}

/// Where `id` was in the snapshot before the newest, and that snapshot's time.
fn previous_of(buffer: &VecDeque<Box<Snapshot>>, id: u32) -> Option<((f32, f32), f64)> {
    let before = buffer.iter().rev().nth(1)?;
    let p: &PlayerSnap = before.players.iter().find(|p| p.id == id)?;
    Some(((p.x, p.y), before.server_ms as f64))
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Blend two angles the short way round: from 350 degrees to 10 goes up
/// through 0, not back down through 180.
pub fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    let mut delta = (b - a) % tau;
    if delta > std::f32::consts::PI {
        delta -= tau;
    } else if delta < -std::f32::consts::PI {
        delta += tau;
    }
    a + delta * t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{GameMode, Map, MatchPhase, Team};
    use crate::protocol::{PlayerSnap, FLAG_ALIVE};

    fn player(id: u32, x: f32, y: f32, yaw: f32) -> PlayerSnap {
        PlayerSnap {
            id,
            name: format!("p{id}"),
            x,
            y,
            yaw,
            pitch: 0.0,
            health: 100,
            armor: 0,
            frags: 0,
            deaths: 0,
            weapon: Weapon::Pistol,
            mag: 12,
            reserve: 0,
            owned: 1,
            skin: 1,
            team: Team::None,
            flags: FLAG_ALIVE,
            ping: 0,
            stance: crate::game::Stance::Stand,
            lift: 0.0,
            grenades: 2,
        }
    }

    fn snap(seq: u32, ms: u32, players: Vec<PlayerSnap>) -> Box<Snapshot> {
        Box::new(Snapshot {
            seq,
            server_ms: ms,
            phase: MatchPhase::Live,
            time_left: 0.0,
            team_score: (0, 0),
            players,
            pickups: vec![],
            rockets: vec![],
            events: vec![],
        })
    }

    fn state() -> ClientState {
        ClientState::new(1, GameMode::Deathmatch, Map::generated(1))
    }

    #[test]
    fn a_player_is_drawn_between_the_two_snapshots_around_the_render_time() {
        let mut interp = Interp::new();
        // Server times 1000 and 1100; they arrive at local 0 and 100, so the
        // offset settles at +1000.
        interp.push(snap(1, 1000, vec![player(2, 1.0, 1.0, 0.0)]), 0.0);
        interp.push(snap(2, 1100, vec![player(2, 2.0, 1.0, 0.0)]), 100.0);
        let mut s = state();
        let mut fx = Vec::new();
        // Local 150 -> server 1150, minus the 100 ms delay -> 1050: halfway.
        interp.update(&mut s, 150.0, 0.016, &mut fx);
        assert_eq!(s.remotes.len(), 1);
        assert!((s.remotes[0].x - 1.5).abs() < 1e-4, "{}", s.remotes[0].x);
    }

    #[test]
    fn we_are_never_in_our_own_remote_list() {
        let mut interp = Interp::new();
        interp.push(snap(1, 1000, vec![player(1, 1.0, 1.0, 0.0), player(2, 3.0, 3.0, 0.0)]), 0.0);
        let mut s = state();
        interp.update(&mut s, 200.0, 0.016, &mut Vec::new());
        assert!(s.remotes.iter().all(|r| r.snap.id != 1));
        assert_eq!(s.remotes.len(), 1);
    }

    #[test]
    fn a_respawn_teleport_is_not_smeared_across_the_map() {
        let mut interp = Interp::new();
        interp.push(snap(1, 1000, vec![player(2, 1.0, 1.0, 0.0)]), 0.0);
        interp.push(snap(2, 1100, vec![player(2, 9.0, 9.0, 0.0)]), 100.0);
        let mut s = state();
        interp.update(&mut s, 150.0, 0.016, &mut Vec::new());
        assert_eq!((s.remotes[0].x, s.remotes[0].y), (9.0, 9.0));
    }

    #[test]
    fn angles_blend_the_short_way_round() {
        let tau = std::f32::consts::TAU;
        let a = 0.1;
        let b = tau - 0.1;
        let mid = lerp_angle(a, b, 0.5).rem_euclid(tau);
        assert!(mid < 0.01 || mid > tau - 0.01, "went the long way: {mid}");
    }

    #[test]
    fn late_datagrams_barely_move_the_clock_estimate() {
        let mut interp = Interp::new();
        interp.push(snap(1, 1000, vec![]), 0.0);
        // Arrives 80 ms late relative to the first.
        interp.push(snap(2, 1033, vec![]), 113.0);
        let offset = interp.offset.unwrap();
        assert!((offset - 1000.0).abs() < 2.0, "{offset}");
    }

    #[test]
    fn a_walking_player_makes_footsteps_and_a_standing_one_does_not() {
        let mut interp = Interp::new();
        let mut s = state();
        let mut steps = 0;
        for i in 0..60u32 {
            let x = 1.0 + i as f32 * 0.1;
            interp.push(snap(i + 1, 1000 + i * 33, vec![player(2, x, 1.0, 0.0)]), (i * 33) as f64);
            let mut fx = Vec::new();
            interp.update(&mut s, (i * 33) as f64 + 33.0, 0.033, &mut fx);
            steps += fx.len();
        }
        assert!(steps >= 5, "{steps} footsteps over 6 tiles");

        let mut still = Interp::new();
        let mut s = state();
        let mut fx = Vec::new();
        for i in 0..60u32 {
            still.push(snap(i + 1, 1000 + i * 33, vec![player(2, 1.0, 1.0, 0.0)]), (i * 33) as f64);
            still.update(&mut s, (i * 33) as f64 + 33.0, 0.033, &mut fx);
        }
        assert!(fx.is_empty());
    }
}
