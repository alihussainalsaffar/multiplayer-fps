//! The event log: everything clients must not miss, resent for a while.
//!
//! Snapshots are unreliable datagrams, so instead of acknowledging events the
//! server repeats each one in every snapshot for EVENT_WINDOW seconds. Losing
//! a whole burst of snapshots in a row still delivers it; clients drop the
//! repeats by id.

use std::collections::VecDeque;

use crate::protocol::{Event, EventEntry};

use super::{EVENT_CAP, EVENT_WINDOW};

pub(crate) struct EventLog {
    next_id: u32,
    /// (time it happened, entry), oldest first.
    entries: VecDeque<(f64, EventEntry)>,
}

impl EventLog {
    pub fn new() -> EventLog {
        EventLog {
            next_id: 1,
            entries: VecDeque::new(),
        }
    }

    pub fn push(&mut self, event: Event, now: f64) {
        let id = self.next_id;
        self.next_id += 1;
        self.entries.push_back((now, EventEntry { id, event }));
    }

    /// Everything from the last EVENT_WINDOW seconds, newest EVENT_CAP kept.
    pub fn recent(&mut self, now: f64) -> Vec<EventEntry> {
        while self
            .entries
            .front()
            .is_some_and(|(at, _)| now - at > EVENT_WINDOW)
        {
            self.entries.pop_front();
        }
        let skip = self.entries.len().saturating_sub(EVENT_CAP);
        self.entries
            .iter()
            .skip(skip)
            .map(|(_, e)| e.clone())
            .collect()
    }
}
