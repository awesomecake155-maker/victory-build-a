//! Mouse aiming for the stand-in pad, ported from Project Neptune VI v1.0.2
//! (`crates/victory-hle/src/modules/gameinput.rs`, "The mouse for the
//! stand-in pad"; GPL-3.0, as this fork). The right button is the left
//! trigger (aim), the left button the right trigger, and movement the right
//! stick (-1 to 1, up positive).
//!
//! What differs from Neptune is how movement becomes a stick. Neptune smooths
//! each 8 ms poll's movement (`x = 0.8 x + dx * gain`), so a reading says what
//! the mouse did over the last ~40 ms. A title that reads the pad once a
//! frame and turns by stick x frame time then misses most of the movement
//! once a frame takes longer than that (under ~25 fps: here 5-20). Here a
//! reading's stick is the mouse's mean speed over a window as long as the
//! time between the title's own reads, so stick x frame time is the
//! movement of that frame at any frame rate. Reads never consume movement:
//! readings are snapshots, and only the poll thread drains the raw counts,
//! into the window, where they stay until they are older than its longest
//! span.

// The poll thread's half is in the Windows host.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The mouse as the stand-in pad reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Mouse {
    /// The left button: the right trigger.
    pub(super) left: bool,
    /// The right button: the left trigger (aim).
    pub(super) right: bool,
    pub(super) x: f32,
    pub(super) y: f32,
}

/// Neptune's calibration: 40 counts per 8 ms (5,000 a second) is the stick at its end.
pub(super) const GAIN: f32 = 0.025;
const UNIT: Duration = Duration::from_millis(8);
/// The window's bounds and its length before the title has read twice.
pub(super) const MIN_WINDOW: Duration = Duration::from_millis(16);
pub(super) const MAX_WINDOW: Duration = Duration::from_millis(500);
const FIRST_WINDOW: Duration = Duration::from_millis(50);
/// Reads closer together than this are one frame's (a title may read twice a frame).
const SAME_FRAME: Duration = Duration::from_millis(4);

/// Raw mouse counts by the time the poll thread took them.
#[derive(Default)]
pub(super) struct Motion {
    samples: VecDeque<(Instant, i32, i32)>,
}

impl Motion {
    pub(super) fn add(&mut self, at: Instant, dx: i32, dy: i32) {
        if dx != 0 || dy != 0 {
            self.samples.push_back((at, dx, dy));
        }
        self.prune(at);
    }

    pub(super) fn clear(&mut self) {
        self.samples.clear();
    }

    fn prune(&mut self, now: Instant) {
        while self.samples.front().is_some_and(|&(at, _, _)| now.saturating_duration_since(at) > MAX_WINDOW) {
            self.samples.pop_front();
        }
    }

    /// Counts in the `window` up to `now`.
    pub(super) fn counts(&mut self, now: Instant, window: Duration) -> (i64, i64) {
        self.prune(now);
        let window = window.clamp(MIN_WINDOW, MAX_WINDOW);
        self.samples
            .iter()
            .filter(|&&(at, _, _)| now.saturating_duration_since(at) < window)
            .fold((0, 0), |(x, y), &(_, dx, dy)| (x + i64::from(dx), y + i64::from(dy)))
    }

    /// The right stick: mean speed over `window`, Neptune's gain, scaled by
    /// `scale`, with movement lifted past `dead` (0: none); down is negative.
    pub(super) fn stick(&mut self, now: Instant, window: Duration, scale: f32, dead: f32) -> (f32, f32) {
        let (dx, dy) = self.counts(now, window);
        let per_unit = UNIT.as_secs_f32() / window.clamp(MIN_WINDOW, MAX_WINDOW).as_secs_f32();
        let x = dx as f32 * per_unit * GAIN * scale;
        let y = -(dy as f32) * per_unit * GAIN * scale;
        lift(x, y, dead)
    }
}

/// Past the title's dead zone: a stick moved at all is at least `dead` long.
fn lift(x: f32, y: f32, dead: f32) -> (f32, f32) {
    let length = x.hypot(y);
    if dead <= 0.0 || length == 0.0 {
        return (x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0));
    }
    let to = (dead + (1.0 - dead) * length.min(1.0)) / length;
    ((x * to).clamp(-1.0, 1.0), (y * to).clamp(-1.0, 1.0))
}

/// The time between the title's pad reads, the window's length.
pub(super) struct ReadClock {
    last: Option<Instant>,
    gap: Option<Duration>,
}

impl ReadClock {
    pub(super) const fn new() -> ReadClock {
        ReadClock { last: None, gap: None }
    }

    /// The title read the pad at `now`.
    pub(super) fn read(&mut self, now: Instant) {
        let Some(last) = self.last else {
            self.last = Some(now);
            return;
        };
        let gap = now.saturating_duration_since(last);
        if gap < SAME_FRAME {
            return;
        }
        self.last = Some(now);
        // Halfway to the newest gap: a hitch stretches the window for a frame or two.
        self.gap = Some(match self.gap {
            Some(was) => (was + gap.min(MAX_WINDOW)) / 2,
            None => gap.min(MAX_WINDOW),
        });
    }

    /// One frame's time and one poll's (a reading can be a poll old).
    pub(super) fn window(&self) -> Duration {
        self.gap.map_or(FIRST_WINDOW, |gap| gap + UNIT).clamp(MIN_WINDOW, MAX_WINDOW)
    }
}

#[cfg(test)]
mod aim_tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Steady movement at frame times seen on the laptop: the title, reading once
    /// a frame and turning by stick x frame time, turns the same total at 60, 20,
    /// 10 and 5 frames a second, without readings draining it.
    #[test]
    fn turn_does_not_depend_on_frame_rate() {
        let mut totals = Vec::new();
        for frame in [16u64, 48, 96, 200] {
            let start = Instant::now();
            let (mut motion, mut clock) = (Motion::default(), ReadClock::new());
            let mut turned = 0.0f64;
            let mut stick = 0.0f32;
            // 2.4 seconds; the mouse moves 10 counts every 8 ms poll (1,250 a second).
            for t in (0..2400u64).step_by(8) {
                let now = start + ms(t);
                motion.add(now, 10, 0);
                stick = motion.stick(now, clock.window(), 1.0, 0.0).0;
                if t % frame == 0 {
                    // The title reads the newest reading, several times this frame.
                    clock.read(now);
                    clock.read(now + ms(1));
                    turned += f64::from(stick) * frame as f64 / 8.0;
                }
            }
            let _ = stick;
            totals.push(turned);
        }
        let first = totals[0];
        for t in &totals {
            assert!((t - first).abs() / first < 0.08, "{totals:?}");
        }
    }

    /// A flick that stops before the title's next read still reaches it at 5 fps
    /// (Neptune's smoothing had let it decay to nothing by then).
    #[test]
    fn a_flick_between_slow_frames_is_seen() {
        let start = Instant::now();
        let (mut motion, mut clock) = (Motion::default(), ReadClock::new());
        for f in 0..5 {
            clock.read(start + ms(200 * f));
        }
        let read_at = start + ms(1000);
        // 40 ms of movement, 184 to 144 ms before the read (early in the frame).
        for t in (816..856u64).step_by(8) {
            motion.add(start + ms(t), 20, -5);
        }
        let (x, y) = motion.stick(read_at, clock.window(), 1.0, 0.0);
        assert!(x > 0.0 && y > 0.0, "{x} {y}");
        // 100 counts over a 208 ms window: 100 * 8/208 * 0.025.
        assert!((x - 0.0962).abs() < 0.002, "{x}");
        // Neptune's smoothing (x = 0.8 x + dx * gain a poll) over the same polls.
        let mut neptune = 0.0f32;
        for t in (808..=1000u64).step_by(8) {
            let dx = if (816..856).contains(&t) { 20.0 } else { 0.0 };
            neptune = neptune * 0.8 + dx * GAIN;
        }
        // What each makes of the frame: stick x 200 ms, against the 100 counts' 2.5.
        assert!((x * 25.0 - 2.5).abs() < 0.15, "{x}");
        assert!(neptune * 25.0 < 1.0, "neptune {neptune} vs {x}");
    }

    #[test]
    fn repeated_reads_in_one_frame_keep_the_frame_window() {
        let start = Instant::now();
        let mut clock = ReadClock::new();
        for f in 0..10 {
            for extra in [0, 1, 2] {
                clock.read(start + ms(100 * f + extra));
            }
        }
        assert_eq!(clock.window(), ms(108));
    }

    #[test]
    fn no_movement_is_a_resting_stick_and_old_movement_goes() {
        let start = Instant::now();
        let mut motion = Motion::default();
        motion.add(start, 30, 30);
        assert_eq!(motion.stick(start + ms(600), ms(100), 1.0, 0.2), (0.0, 0.0));
        assert_eq!(motion.samples.len(), 0);
    }

    #[test]
    fn lift_keeps_direction_and_bounds() {
        let (x, y) = lift(0.01, 0.0, 0.2);
        assert!((x - 0.208).abs() < 1e-4 && y == 0.0);
        assert_eq!(lift(5.0, 0.0, 0.2), (1.0, 0.0));
        assert_eq!(lift(0.3, -0.4, 0.0), (0.3, -0.4));
    }
}
