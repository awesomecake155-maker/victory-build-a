//! Bounded summaries of buffer allocation failures under memory pressure.

use std::fmt;
use std::panic::Location;
use std::sync::{Mutex, OnceLock};

const INTERVAL_MS: u64 = 1000;
const GROUPS: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Failure {
    kind: &'static str,
    stage: &'static str,
    caller: &'static Location<'static>,
}

#[derive(Clone, Copy, Default)]
struct Requests {
    count: u64,
    bytes: u64,
    largest: u64,
}

impl Requests {
    fn add(&mut self, size: u64) {
        self.count += 1;
        self.bytes = self.bytes.saturating_add(size);
        self.largest = self.largest.max(size);
    }
}

#[derive(Default)]
struct Batch {
    since: u64,
    total: Requests,
    groups: [Option<(Failure, Requests)>; GROUPS],
    other: Requests,
}

impl Batch {
    fn record(&mut self, now: u64, failure: Failure, size: u64) -> bool {
        let first = self.total.count == 0;
        if first {
            self.since = now;
        }
        self.total.add(size);
        for slot in &mut self.groups {
            match slot {
                Some((key, requests)) if *key == failure => {
                    requests.add(size);
                    return first;
                }
                None => {
                    let mut requests = Requests::default();
                    requests.add(size);
                    *slot = Some((failure, requests));
                    return first;
                }
                _ => {}
            }
        }
        self.other.add(size);
        first
    }

    fn take(&mut self, now: u64, force: bool) -> Option<Self> {
        (self.total.count != 0 && (force || now.saturating_sub(self.since) >= INTERVAL_MS))
            .then(|| std::mem::take(self))
    }
}

impl fmt::Display for Batch {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (key, requests) in self.groups.iter().flatten() {
            write!(
                out,
                " [{} {} {}: {} calls, {} requested bytes, max {} bytes]",
                key.kind, key.stage, key.caller, requests.count, requests.bytes, requests.largest
            )?;
        }
        if self.other.count != 0 {
            write!(out, " [other: {} calls, {} requested bytes]", self.other.count, self.other.bytes)?;
        }
        Ok(())
    }
}

static PENDING: OnceLock<Mutex<Batch>> = OnceLock::new();

fn report(batch: Batch) {
    tracing::warn!(
        hresult = "0x8007000E",
        failed_calls = batch.total.count,
        requested_bytes = batch.total.bytes,
        available_ram_mib = ?super::available_physical_ram().map(|bytes| bytes >> 20),
        groups = %batch,
        "buffer allocation failures"
    );
}

pub(super) fn warn(
    kind: &'static str,
    stage: &'static str,
    caller: &'static Location<'static>,
    size: u64,
    error: &windows::core::Error,
) {
    static ON: OnceLock<bool> = OnceLock::new();
    let enabled = *ON.get_or_init(|| crate::switch::on("VICTORY_ALLOC_FAILURES"));
    if !enabled || error.code().0 != crate::object::E_OUTOFMEMORY {
        tracing::warn!(target: "victory_gpu::host", error = %error, size, "no {kind} buffer");
        return;
    }

    let pending = PENDING.get_or_init(|| Mutex::new(Batch::default()));
    let (ready, first) = {
        let mut batch = pending.lock().unwrap_or_else(|err| err.into_inner());
        let now = super::coarse_ms();
        let ready = batch.take(now, false);
        let first = batch.record(now, Failure { kind, stage, caller }, size);
        (ready, first)
    };
    if let Some(ready) = ready {
        report(ready);
    }
    if first {
        tracing::warn!(kind, stage, caller = %caller, size, error = %error, "buffer allocation ran out of memory");
    }
}

pub(super) fn flush(force: bool) {
    if let Some(pending) = PENDING.get() {
        let ready = pending.lock().unwrap_or_else(|err| err.into_inner()).take(super::coarse_ms(), force);
        if let Some(ready) = ready {
            report(ready);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_calls_and_retains_the_final_partial_second() {
        let mut batch = Batch::default();
        let request = Failure { kind: "shared", stage: "create", caller: Location::caller() };
        assert!(batch.record(100, request, 4 << 20));
        assert!(!batch.record(110, request, 1 << 20));
        batch.record(120, Failure { stage: "map", ..request }, 4 << 20);
        assert!(batch.take(1099, false).is_none());
        let flushed = batch.take(1100, false).unwrap();
        assert_eq!(flushed.total.count, 3);
        assert_eq!(flushed.total.bytes, 9 << 20);
        let (_, create) = flushed.groups[0].unwrap();
        assert_eq!((create.count, create.bytes, create.largest), (2, 5 << 20, 4 << 20));
        assert_eq!(flushed.groups[1].unwrap().0.stage, "map");

        batch.record(1110, request, 256);
        assert_eq!(batch.take(1111, true).unwrap().total.count, 1);
        assert!(batch.take(1112, true).is_none());
    }

    #[test]
    fn counts_failures_after_the_table_fills() {
        let mut batch = Batch::default();
        let request = Failure { kind: "shared", stage: "create", caller: Location::caller() };
        batch.groups.fill(Some((request, Requests::default())));
        batch.record(1, Failure { kind: "upload", ..request }, 4096);
        assert_eq!((batch.total.count, batch.other.count, batch.other.bytes), (1, 1, 4096));
    }
}
