//! Release telemetry for the spare upload chunks shared by scratch and movie planes.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

// Plane footprints vary. Keep exact sizes for the first 24 and aggregate the rest.
const PLANE_SIZE_LIMIT: usize = 24;

#[derive(Clone, Copy)]
pub(super) enum Source {
    List,
    Plane,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Plane => "plane",
        }
    }
}

pub(super) enum Take {
    Reused,
    Allocated,
    Failed,
}

#[derive(Clone, Copy, Default)]
struct Sample {
    reused: u64,
    allocated: u64,
    failed: u64,
    returned: u64,
    cap_rejected: u64,
    active_bytes: u64,
    peak_active_bytes: u64,
}

impl Sample {
    fn finish_interval(&mut self) -> Self {
        let active_bytes = self.active_bytes;
        std::mem::replace(
            self,
            Self {
                active_bytes,
                peak_active_bytes: active_bytes,
                ..Self::default()
            },
        )
    }
}

#[derive(Default)]
pub(super) struct Stats {
    since_ms: u64,
    list: BTreeMap<u64, Sample>,
    plane: BTreeMap<u64, Sample>,
    other_planes: Sample,
}

impl Stats {
    fn sample(&mut self, source: Source, size: u64) -> &mut Sample {
        match source {
            Source::List => self.list.entry(size).or_default(),
            Source::Plane
                if self.plane.len() < PLANE_SIZE_LIMIT || self.plane.contains_key(&size) =>
            {
                self.plane.entry(size).or_default()
            }
            Source::Plane => &mut self.other_planes,
        }
    }

    fn record_take(&mut self, source: Source, size: u64, result: Take) {
        let sample = self.sample(source, size);
        match result {
            Take::Reused => sample.reused += 1,
            Take::Allocated => sample.allocated += 1,
            Take::Failed => {
                sample.failed += 1;
                return;
            }
        }
        sample.active_bytes += size;
        sample.peak_active_bytes = sample.peak_active_bytes.max(sample.active_bytes);
    }

    pub(super) fn record_return(&mut self, source: Source, size: u64, cap_rejected: bool) {
        let sample = self.sample(source, size);
        sample.returned += 1;
        sample.cap_rejected += u64::from(cap_rejected);
        sample.active_bytes -= size;
    }

    fn finish_interval(&mut self, now_ms: u64) -> (u64, Vec<(Source, Option<u64>, Sample)>) {
        let elapsed = now_ms.saturating_sub(self.since_ms);
        self.since_ms = now_ms;
        let mut samples = Vec::with_capacity(self.list.len() + self.plane.len() + 1);
        for (source, sizes) in [
            (Source::List, &mut self.list),
            (Source::Plane, &mut self.plane),
        ] {
            samples.extend(
                sizes
                    .iter_mut()
                    .map(|(&size, sample)| (source, Some(size), sample.finish_interval())),
            );
        }
        samples.push((Source::Plane, None, self.other_planes.finish_interval()));
        (elapsed, samples)
    }
}

pub(super) fn lock() -> Option<MutexGuard<'static, Stats>> {
    static STATS: OnceLock<Option<Mutex<Stats>>> = OnceLock::new();
    STATS
        .get_or_init(|| {
            crate::switch::on("VICTORY_SCRATCH_POOL_STATS").then(|| Mutex::new(Stats::default()))
        })
        .as_ref()
        .map(|stats| stats.lock().unwrap_or_else(|err| err.into_inner()))
}

pub(super) fn record_take(source: Source, size: u64, result: Take) {
    if let Some(mut stats) = lock() {
        stats.record_take(source, size, result);
    }
}

pub(super) fn report(now_ms: u64) {
    let Some(mut stats) = lock() else { return };
    let (elapsed_ms, samples) = stats.finish_interval(now_ms);
    drop(stats);

    // Spare chunks can be reused by either caller. Report their sizes once.
    let mut inventory: BTreeMap<_, _> = samples
        .iter()
        .filter_map(|(_, size, _)| size.map(|size| (size, (0u64, 0u64))))
        .collect();
    let mut other = (0u64, 0u64);
    let spare_bytes = {
        let spare = super::SPARE.lock().unwrap_or_else(|err| err.into_inner());
        for &(_, size, _) in &spare.kept {
            let entry = inventory.get_mut(&size).unwrap_or(&mut other);
            entry.0 += 1;
            entry.1 += size;
        }
        spare.bytes
    };

    // A contended sample can be skipped without delaying rendering.
    let counts = super::LINE.try_lock().ok().map(|line| {
        let lists: usize = line.landed.iter().map(|(lists, _)| lists.len()).sum();
        (line.landed.len(), lists)
    });
    tracing::info!(
        elapsed_ms, spare_bytes,
        completed_submissions_waiting_for_recycle = ?counts.map(|counts| counts.0),
        host_lists_waiting_for_recycle = ?counts.map(|counts| counts.1),
        "scratch pool interval"
    );
    for (source, size, sample) in samples {
        if sample.reused
            + sample.allocated
            + sample.failed
            + sample.returned
            + sample.peak_active_bytes
            == 0
        {
            continue;
        }
        tracing::info!(
            source = source.name(),
            size_bytes = ?size,
            hits = sample.reused,
            misses = sample.allocated + sample.failed,
            new_allocations = sample.allocated,
            failed = sample.failed,
            returned = sample.returned,
            cap_rejected = sample.cap_rejected,
            active_bytes = sample.active_bytes,
            peak_active_bytes = sample.peak_active_bytes,
            "scratch pool allocation interval"
        );
    }
    for (size, (chunks, bytes)) in inventory
        .into_iter()
        .map(|(size, counts)| (Some(size), counts))
        .chain(std::iter::once((None, other)))
    {
        if chunks != 0 {
            tracing::info!(size_bytes = ?size, chunks, bytes, "scratch pool spare inventory");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_results_by_caller_and_keeps_live_bytes_across_reports() {
        let mut stats = Stats::default();
        stats.record_take(Source::List, 256, Take::Allocated);
        stats.record_take(Source::List, 256, Take::Reused);
        stats.record_take(Source::List, 256, Take::Failed);
        stats.record_take(Source::Plane, 256, Take::Failed);
        stats.record_return(Source::List, 256, true);

        let (elapsed, samples) = stats.finish_interval(10_000);
        assert_eq!(elapsed, 10_000);
        let list = samples[0].2;
        assert_eq!(
            (list.reused, list.allocated, list.failed, list.cap_rejected),
            (1, 1, 1, 1)
        );
        assert_eq!((list.active_bytes, list.peak_active_bytes), (256, 512));
        assert_eq!(samples[1].2.failed, 1);

        stats.record_return(Source::List, 256, false);
        let (elapsed, samples) = stats.finish_interval(20_000);
        let list = samples[0].2;
        assert_eq!(elapsed, 10_000);
        assert_eq!(
            (
                list.returned,
                list.cap_rejected,
                list.active_bytes,
                list.peak_active_bytes
            ),
            (1, 0, 0, 256)
        );
    }

    #[test]
    fn bounds_plane_sizes_and_accounts_for_chunks_in_the_overflow_bucket() {
        let mut stats = Stats::default();
        for size in 1..=PLANE_SIZE_LIMIT as u64 {
            stats.record_take(Source::Plane, size, Take::Failed);
        }
        let size = PLANE_SIZE_LIMIT as u64 + 1;
        stats.record_take(Source::Plane, size, Take::Allocated);
        stats.record_take(Source::Plane, size + 1, Take::Failed);
        stats.record_return(Source::Plane, size, false);
        assert_eq!(stats.plane.len(), PLANE_SIZE_LIMIT);
        assert_eq!(stats.other_planes.allocated, 1);
        assert_eq!(stats.other_planes.failed, 1);
        assert_eq!(stats.other_planes.active_bytes, 0);
    }
}
