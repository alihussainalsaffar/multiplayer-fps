//! Steady frame pacing and a readable frame-rate number.
//!
//! Uncapped, the renderer runs at thousands of frames per second: the number
//! on screen jumps around, the machine runs hot, and nothing looks smoother
//! for it. So the loop is capped (120 fps by default, well above the 50 the
//! subject requires, on any monitor) and the counter shows an average instead
//! of every frame's instant value.

use std::time::{Duration, Instant};

/// Sleep until this close to the deadline, then spin: OS sleeps overshoot by
/// up to a millisecond or more, which at 144 fps is a visible hitch.
const SPIN_MARGIN: Duration = Duration::from_micros(1500);
/// How often the displayed number changes.
const DISPLAY_EVERY: f64 = 0.25;

pub struct FramePacer {
    target: Option<Duration>,
    frame_start: Instant,
    window_start: Instant,
    window_frames: u32,
    shown: f32,
    worst: f32,
}

impl FramePacer {
    /// `cap` 0 means uncapped (and vsync, if on, paces instead).
    pub fn new(cap: u32) -> FramePacer {
        let now = Instant::now();
        FramePacer {
            target: (cap > 0).then(|| Duration::from_secs_f64(1.0 / cap as f64)),
            frame_start: now,
            window_start: now,
            window_frames: 0,
            shown: 0.0,
            worst: 0.0,
        }
    }

    pub fn set_cap(&mut self, cap: u32) {
        self.target = (cap > 0).then(|| Duration::from_secs_f64(1.0 / cap as f64));
    }

    /// Call at the very end of a frame, just before `next_frame().await`.
    /// Waits out the rest of the frame's time slice, then starts the next.
    pub fn end_frame(&mut self) {
        if let Some(target) = self.target {
            let deadline = self.frame_start + target;
            let now = Instant::now();
            if deadline > now + SPIN_MARGIN {
                std::thread::sleep(deadline - now - SPIN_MARGIN);
            }
            while Instant::now() < deadline {
                std::hint::spin_loop();
            }
        }
        let now = Instant::now();
        let frame_seconds = (now - self.frame_start).as_secs_f32();
        self.frame_start = now;

        self.window_frames += 1;
        self.worst = self.worst.max(frame_seconds);
        let elapsed = (now - self.window_start).as_secs_f64();
        if elapsed >= DISPLAY_EVERY {
            self.shown = (self.window_frames as f64 / elapsed) as f32;
            self.window_frames = 0;
            self.window_start = now;
            self.worst = 0.0;
        }
    }

    /// Average frames per second over the last quarter second.
    pub fn fps(&self) -> f32 {
        self.shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capped_loop_holds_its_rate() {
        let mut pacer = FramePacer::new(200);
        let start = Instant::now();
        for _ in 0..60 {
            pacer.end_frame();
        }
        let rate = 60.0 / start.elapsed().as_secs_f64();
        // The cap is a ceiling the loop must never beat. How far below it a
        // loop lands depends on how busy the machine is (the whole test suite
        // runs in parallel), so the floor is only a sanity check.
        assert!(rate < 210.0, "ran past the cap: {rate} fps");
        assert!(rate > 50.0, "crawled: {rate} fps");
    }

    #[test]
    fn uncapped_does_not_wait() {
        let mut pacer = FramePacer::new(0);
        let start = Instant::now();
        for _ in 0..1000 {
            pacer.end_frame();
        }
        assert!(start.elapsed() < Duration::from_millis(100));
    }
}
