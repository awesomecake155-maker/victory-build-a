//! Opt-in frame telemetry in release builds (`VICTORY_RENDER_FPS_CSV`).

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const HEADER: &str = concat!(
    "frame,unix_ms,frame_time_us,draws,dispatches",
    ",heap_worker_calls,heap_worker_us",
    ",bitmap_selection_calls,bitmap_selection_us",
    ",heap_span_reduction_calls,heap_span_reduction_us",
    ",list_close_wait_calls,list_close_wait_us",
    ",table_setup_sample_calls,table_setup_sample_us",
    ",indirect_args_sample_calls,indirect_args_sample_us",
    ",mesh_prepare_sample_calls,mesh_prepare_sample_us",
);
const FLUSH_EVERY: Duration = Duration::from_secs(1);

#[derive(Clone, Copy)]
pub(crate) enum Stage {
    HeapWorker,
    BitmapSelection,
    HeapSpanReduction,
    ListCloseWait,
    TableSetup,
    IndirectArgs,
    MeshPrepare,
}

const STAGES: usize = Stage::MeshPrepare as usize + 1;

struct Counter {
    calls: AtomicU64,
    nanos: AtomicU64,
}

static COUNTERS: [Counter; STAGES] = [const {
    Counter {
        calls: AtomicU64::new(0),
        nanos: AtomicU64::new(0),
    }
}; STAGES];

fn output_path() -> Option<&'static Path> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| {
        let path = PathBuf::from(std::env::var_os("VICTORY_RENDER_FPS_CSV")?);
        if path.is_absolute() {
            Some(path)
        } else {
            tracing::warn!("VICTORY_RENDER_FPS_CSV requires an absolute path");
            None
        }
    })
    .as_deref()
}

pub(crate) struct Span(Option<(Stage, Instant)>);

impl Drop for Span {
    fn drop(&mut self) {
        if let Some((stage, start)) = self.0 {
            let counter = &COUNTERS[stage as usize];
            counter
                .nanos
                .fetch_add(start.elapsed().as_nanos() as u64, Relaxed);
            counter.calls.fetch_add(1, Relaxed);
        }
    }
}

pub(crate) fn span(stage: Stage) -> Span {
    Span(output_path().map(|_| (stage, Instant::now())))
}

/// Time about one in 32 hot-path calls, separately on each recording thread.
pub(crate) fn sampled(stage: Stage) -> Span {
    thread_local! {
        static STATE: std::cell::Cell<u32> = const { std::cell::Cell::new(0x73db_1d65) };
    }
    if output_path().is_none() {
        return Span(None);
    }
    let measured = STATE.with(|state| {
        let mut value = state.get();
        value ^= value << 13;
        value ^= value >> 17;
        value ^= value << 5;
        state.set(value);
        value & 31 == 0
    });
    Span(measured.then(|| (stage, Instant::now())))
}

struct Frame {
    number: u64,
    unix_ms: u64,
    interval_us: Option<u64>,
    draws: u64,
    dispatches: u64,
    timings: [(u64, u64); STAGES],
}

impl Frame {
    fn write(&self, writer: &mut impl Write) -> io::Result<()> {
        write!(writer, "{},{},", self.number, self.unix_ms)?;
        if let Some(interval_us) = self.interval_us {
            write!(writer, "{interval_us}")?;
        }
        write!(writer, ",{},{},", self.draws, self.dispatches)?;
        for (index, (calls, micros)) in self.timings.iter().enumerate() {
            if index != 0 {
                write!(writer, ",")?;
            }
            write!(writer, "{calls},{micros}")?;
        }
        writeln!(writer)
    }
}

enum CaptureState {
    NotStarted,
    Active(Capture),
    Finished,
}

static CAPTURE: Mutex<CaptureState> = Mutex::new(CaptureState::NotStarted);

struct Capture {
    frames: SyncSender<Frame>,
    done: Receiver<()>,
    number: u64,
    previous: Option<Instant>,
    draws: u64,
    dispatches: u64,
    lost: u64,
}

impl Capture {
    fn open(path: &Path) -> io::Result<Self> {
        let file = File::options().write(true).create_new(true).open(path)?;
        let (send, receive) = mpsc::sync_channel(512);
        let (finish, done) = mpsc::channel();
        let _writer = std::thread::Builder::new()
            .name("victory-fps-csv".to_owned())
            .spawn(move || {
                if let Err(error) = write_frames(file, receive) {
                    tracing::warn!(%error, "render FPS CSV stopped writing");
                }
                let _ = finish.send(());
            })?;
        Ok(Self {
            frames: send,
            done,
            number: 0,
            previous: None,
            draws: 0,
            dispatches: 0,
            lost: 0,
        })
    }

    fn record(&mut self, present: Instant, unix_ms: u64) {
        self.number += 1;
        let interval_us = self
            .previous
            .replace(present)
            .map(|last| present.duration_since(last).as_micros() as u64);
        let draws = crate::draw::drawn();
        let dispatches = crate::draw::dispatched();
        let frame = Frame {
            number: self.number,
            unix_ms,
            interval_us,
            draws: draws.saturating_sub(std::mem::replace(&mut self.draws, draws)),
            dispatches: dispatches
                .saturating_sub(std::mem::replace(&mut self.dispatches, dispatches)),
            timings: std::array::from_fn(|index| {
                let counter = &COUNTERS[index];
                (
                    counter.calls.swap(0, Relaxed),
                    counter.nanos.swap(0, Relaxed) / 1_000,
                )
            }),
        };
        if let Err(error) = self.frames.try_send(frame) {
            if self.lost == 0 {
                let reason = match error {
                    TrySendError::Full(_) => "buffer full",
                    TrySendError::Disconnected(_) => "writer stopped",
                };
                tracing::warn!(reason, "render FPS CSV lost a frame sample");
            }
            self.lost += 1;
        }
    }
}

fn write_frames(writer: impl Write, frames: Receiver<Frame>) -> io::Result<()> {
    let mut writer = BufWriter::new(writer);
    writeln!(writer, "{HEADER}")?;
    writer.flush()?;
    let mut flushed = Instant::now();
    loop {
        match frames.recv_timeout(FLUSH_EVERY.saturating_sub(flushed.elapsed())) {
            Ok(frame) => frame.write(&mut writer)?,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return writer.flush(),
        }
        if flushed.elapsed() >= FLUSH_EVERY {
            writer.flush()?;
            flushed = Instant::now();
        }
    }
}

/// Call immediately after a successful host Present. Wall time only joins player markers.
pub(crate) fn presented() {
    let Some(path) = output_path() else { return };
    let present = Instant::now();
    let unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let mut state = CAPTURE.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(*state, CaptureState::NotStarted) {
        *state = match Capture::open(path) {
            Ok(capture) => CaptureState::Active(capture),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "could not start render FPS CSV");
                CaptureState::Finished
            }
        };
    }
    if let CaptureState::Active(capture) = &mut *state {
        capture.record(present, unix_ms);
    }
}

/// Drain captured rows before the title process terminates. The wait is bounded.
pub fn finish() {
    if output_path().is_none() {
        return;
    }
    let state = {
        let mut state = CAPTURE.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::replace(&mut *state, CaptureState::Finished)
    };
    let CaptureState::Active(Capture {
        frames, done, lost, ..
    }) = state
    else {
        return;
    };
    drop(frames);
    if done.recv_timeout(Duration::from_secs(2)).is_err() {
        tracing::warn!("render FPS CSV writer did not finish within two seconds");
    }
    if lost > 0 {
        tracing::warn!(lost, "render FPS CSV has missing frame samples");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_frames_are_written_in_order_before_close() {
        let (send, receive) = mpsc::sync_channel(2);
        for (number, interval_us) in [(1, None), (2, Some(25_000))] {
            let mut timings = [(0, 0); STAGES];
            timings[Stage::BitmapSelection as usize] = (1, 42);
            send.try_send(Frame {
                number,
                unix_ms: 1000 + number,
                interval_us,
                draws: 5,
                dispatches: 2,
                timings,
            })
            .ok()
            .expect("queue has capacity");
        }
        drop(send);

        let mut csv = Vec::new();
        write_frames(&mut csv, receive).unwrap();
        let csv = String::from_utf8(csv).unwrap();
        let mut rows = csv.lines();
        let header: Vec<_> = rows.next().unwrap().split(',').collect();
        let first: Vec<_> = rows.next().unwrap().split(',').collect();
        let second: Vec<_> = rows.next().unwrap().split(',').collect();
        assert_eq!(header.len(), first.len());
        assert_eq!(header.len(), second.len());
        assert_eq!(&first[..5], &["1", "1001", "", "5", "2"]);
        assert_eq!(&second[..5], &["2", "1002", "25000", "5", "2"]);
        assert_eq!(
            second[header
                .iter()
                .position(|column| *column == "bitmap_selection_us")
                .unwrap()],
            "42"
        );
        assert!(rows.next().is_none());
    }
}
