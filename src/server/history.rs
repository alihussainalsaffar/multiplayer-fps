//! Lag compensation: where everyone was, tick by tick, for about a second.
//!
//! A client draws the others where the snapshots it interpolates between put
//! them, a little in the past. When it fires it says which server time its
//! screen showed, and hitscan is traced against everyone as they stood then,
//! so what was under the crosshair is what gets hit. Rockets and grenades are
//! real objects in the present and are never rewound.
//!
//! The ring is allocated once: recording a tick copies a few hundred bytes
//! and allocates nothing.

use crate::game::trace::Target;
use crate::game::Stance;
use crate::protocol::MAX_PLAYERS;

/// Ticks kept: a little over a second at 60 Hz.
pub(crate) const HISTORY_FRAMES: usize = 64;
/// The furthest back a shot is ever rewound, in seconds. More would let a
/// laggy (or lying) client hit people who have long since reached cover.
pub(crate) const MAX_REWIND: f64 = 0.2;

const NOBODY: Target = Target {
    id: 0,
    x: 0.0,
    y: 0.0,
    stance: Stance::Stand,
    lift: 0.0,
    yaw: 0.0,
};

/// Every living player's pose at the end of one tick.
#[derive(Clone, Copy)]
struct Frame {
    time: f64,
    len: usize,
    poses: [Target; MAX_PLAYERS],
}

impl Frame {
    fn pose(&self, id: u32) -> Option<&Target> {
        self.poses[..self.len].iter().find(|p| p.id == id)
    }
}

/// An angle brought into -PI..PI.
fn wrap_angle(angle: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (angle + PI).rem_euclid(TAU) - PI
}

pub(crate) struct History {
    frames: Box<[Frame]>,
    /// The slot the next frame goes in.
    next: usize,
    /// How many slots hold a frame.
    filled: usize,
}

impl History {
    pub fn new() -> History {
        let empty = Frame {
            time: f64::NEG_INFINITY,
            len: 0,
            poses: [NOBODY; MAX_PLAYERS],
        };
        History {
            frames: vec![empty; HISTORY_FRAMES].into_boxed_slice(),
            next: 0,
            filled: 0,
        }
    }

    /// Store the poses of the living at `time`, overwriting the oldest frame.
    pub fn record(&mut self, time: f64, living: impl Iterator<Item = Target>) {
        let frame = &mut self.frames[self.next];
        frame.time = time;
        frame.len = 0;
        for pose in living.take(MAX_PLAYERS) {
            frame.poses[frame.len] = pose;
            frame.len += 1;
        }
        self.next = (self.next + 1) % HISTORY_FRAMES;
        self.filled = (self.filled + 1).min(HISTORY_FRAMES);
    }

    /// Forget everything: after a match or round restart, old poses are
    /// from a world that no longer exists.
    pub fn clear(&mut self) {
        self.filled = 0;
    }

    /// The `index`-th frame, oldest first.
    fn frame(&self, index: usize) -> &Frame {
        let oldest = (self.next + HISTORY_FRAMES - self.filled) % HISTORY_FRAMES;
        &self.frames[(oldest + index) % HISTORY_FRAMES]
    }

    /// Move each target back to where it was at `time`, interpolating
    /// between the two ticks around it the way clients interpolate
    /// snapshots. Anyone not alive at that time is dropped: the shooter
    /// cannot have seen them. A `time` at or after the newest frame leaves
    /// everyone where they are now.
    pub fn rewind(&self, time: f64, targets: &mut Vec<Target>) {
        if self.filled == 0 || time >= self.frame(self.filled - 1).time {
            return;
        }
        // The first frame after `time` (there is one: the newest is later).
        let after = (0..self.filled)
            .find(|&i| self.frame(i).time > time)
            .unwrap_or(self.filled - 1);
        let later = self.frame(after);
        // Older than the whole history: as far back as it goes.
        let (earlier, share) = if after == 0 {
            (later, 1.0)
        } else {
            let earlier = self.frame(after - 1);
            let span = later.time - earlier.time;
            let share = if span > 1e-9 {
                ((time - earlier.time) / span) as f32
            } else {
                1.0
            };
            (earlier, share)
        };
        targets.retain_mut(|target| {
            let pose = match (earlier.pose(target.id), later.pose(target.id)) {
                (Some(a), Some(b)) => Target {
                    id: target.id,
                    x: a.x + (b.x - a.x) * share,
                    y: a.y + (b.y - a.y) * share,
                    lift: a.lift + (b.lift - a.lift) * share,
                    // The short way round: from 3.1 to -3.1 is a small turn.
                    yaw: a.yaw + wrap_angle(b.yaw - a.yaw) * share,
                    stance: if share < 0.5 { a.stance } else { b.stance },
                },
                (Some(only), None) | (None, Some(only)) => *only,
                (None, None) => return false,
            };
            *target = pose;
            true
        });
    }
}
