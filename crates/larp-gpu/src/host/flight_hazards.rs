//! Published resource hazards for recording threads and submission planners.
//! The relay publishes the same immutable address and ownership view while
//! holding the flight-line lock. Readers use that view after releasing it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, OnceLock, RwLock};

#[derive(Default)]
pub(super) struct Snapshot {
    pub(super) written: Vec<(usize, usize)>,
    pub(super) by_copy: Vec<(usize, usize, usize)>,
    owner_index: OnceLock<OwnerRangeIndex>,
    owner_index_started: AtomicBool,
}

impl Snapshot {
    fn new(written: &[(usize, usize)], by_copy: &[(usize, usize, usize)]) -> Self {
        Self {
            written: written.to_vec(),
            by_copy: by_copy.to_vec(),
            ..Self::default()
        }
    }

    fn claim_owner_index_build(&self) -> bool {
        self.owner_index.get().is_none() && !self.owner_index_started.swap(true, Ordering::Relaxed)
    }

    fn build_owner_index(&self) {
        self.owner_index
            .get_or_init(|| OwnerRangeIndex::new(&self.by_copy));
    }

    fn other_writer(&self, owner: usize, from: usize, to: usize) -> bool {
        // Keep recording workers moving while one worker builds this generation's index.
        match self.owner_index.get() {
            Some(index) => index.has_other_writer(owner, from, to),
            None => self.linear_other_writer(owner, from, to),
        }
    }

    fn linear_other_writer(&self, owner: usize, from: usize, to: usize) -> bool {
        self.by_copy
            .iter()
            .any(|&(writer, start, end)| writer != owner && start < to && from < end)
    }
}

static IN_AIR: LazyLock<RwLock<Arc<Snapshot>>> =
    LazyLock::new(|| RwLock::new(Arc::new(Snapshot::default())));
static INDEX_RECORDING_OWNERS: AtomicBool = AtomicBool::new(false);

pub(super) fn configure_recording_owner_index(rdna2: bool) {
    if rdna2 && std::env::var("RDNA2_HAZARD_INDEX").is_ok_and(|value| value.trim() == "1") {
        INDEX_RECORDING_OWNERS.store(true, Ordering::Relaxed);
        tracing::info!("RDNA2 in-flight recording owner index active (RDNA2_HAZARD_INDEX)");
    }
}

/// For each prefix of writes ordered by start address, keep the farthest end
/// and the farthest end from a different owner. A query excludes one owner,
/// so one of these two ends decides whether a different writer overlaps it.
/// Entries hold numeric identities only. Owner zero is a title-memory readback.
struct OwnerRangeIndex(Vec<OwnerPrefix>);

struct OwnerPrefix {
    start: usize,
    owner: usize,
    end: usize,
    other_end: usize,
}

impl OwnerRangeIndex {
    fn new(writes: &[(usize, usize, usize)]) -> Self {
        let mut writes = writes.to_vec();
        writes.sort_unstable_by_key(|&(_, start, _)| start);
        let mut prefixes: Vec<OwnerPrefix> = Vec::new();
        let mut owner = 0;
        let mut end = 0;
        let mut other_end = 0;
        for (writer, start, write_end) in writes {
            if writer == owner {
                end = end.max(write_end);
            } else if write_end > end {
                owner = writer;
                other_end = end;
                end = write_end;
            } else {
                other_end = other_end.max(write_end);
            }
            if let Some(last) = prefixes.last_mut() {
                if last.start == start {
                    *last = OwnerPrefix {
                        start,
                        owner,
                        end,
                        other_end,
                    };
                    continue;
                }
                if (last.owner, last.end, last.other_end) == (owner, end, other_end) {
                    continue;
                }
            }
            prefixes.push(OwnerPrefix {
                start,
                owner,
                end,
                other_end,
            });
        }
        Self(prefixes)
    }

    fn has_other_writer(&self, owner: usize, from: usize, to: usize) -> bool {
        let end = self.0.partition_point(|entry| entry.start < to);
        self.0[..end].last().is_some_and(|entry| {
            let farthest = if entry.owner == owner {
                entry.other_end
            } else {
                entry.end
            };
            farthest > from
        })
    }
}

pub(super) fn shared() -> bool {
    static SHARED: OnceLock<bool> = OnceLock::new();
    *SHARED.get_or_init(|| {
        let enabled = std::env::var("RDNA_SHARED_FLIGHT_HAZARDS").is_ok_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "on" | "true" | "yes"
            )
        });
        tracing::info!(enabled, "shared flight hazard snapshots");
        enabled
    })
}

/// The caller holds the relay's flight-line lock. Build the new snapshot
/// before locking the publication, so recordings can still read the old one.
pub(super) fn publish(written: &[(usize, usize)], by_copy: &[(usize, usize, usize)]) {
    let next = Arc::new(Snapshot::new(written, by_copy));
    let mut slot = IN_AIR.write().unwrap_or_else(|e| e.into_inner());
    *slot = next;
}

/// The caller acquired the address and owner ranges under the flight-line
/// lock. The copied fallback uses precisely the same generation.
pub(super) fn for_submission(
    written: &[(usize, usize)],
    by_copy: &[(usize, usize, usize)],
) -> Arc<Snapshot> {
    if shared() {
        let published = IN_AIR.read().unwrap_or_else(|e| e.into_inner());
        debug_assert_eq!(&published.written, written);
        debug_assert_eq!(&published.by_copy, by_copy);
        Arc::clone(&published)
    } else {
        Arc::new(Snapshot::new(written, by_copy))
    }
}

/// Whether an in-flight shader or readback may write this range.
pub(crate) fn flights_write(from: usize, to: usize) -> bool {
    let view = IN_AIR.read().unwrap_or_else(|e| e.into_inner());
    super::touches(&view.written, from, to)
}

/// Whether all in-flight writers to this range use the specified backing
/// buffer. Owner zero is a readback into title memory.
pub(crate) fn flights_write_only(copy: &crate::shadow::Shadow, from: usize, to: usize) -> bool {
    let owner = std::ptr::from_ref(copy) as usize;
    let mut view = IN_AIR.read().unwrap_or_else(|e| e.into_inner());
    if !INDEX_RECORDING_OWNERS.load(Ordering::Relaxed) {
        return !view.linear_other_writer(owner, from, to);
    }
    if view.claim_owner_index_build() {
        let snapshot = Arc::clone(&view);
        drop(view);
        snapshot.build_owner_index();
        // Publication may have advanced during the sort. Decide under the read
        // lock from the current generation, just like the linear path.
        view = IN_AIR.read().unwrap_or_else(|e| e.into_inner());
    }
    !view.other_writer(owner, from, to)
}

#[cfg(test)]
mod tests {
    use super::{Arc, OwnerRangeIndex, Snapshot};

    #[test]
    fn retained_generation_keeps_write_ranges_and_owners_together() {
        let mut current = Arc::new(Snapshot::new(&[(32, 96)], &[(1, 32, 64), (2, 64, 96)]));
        let planning = Arc::clone(&current);
        current = Arc::new(Snapshot::new(&[(64, 96)], &[(2, 64, 96)]));
        assert_eq!(planning.written, [(32, 96)]);
        assert_eq!(planning.by_copy, [(1, 32, 64), (2, 64, 96)]);
        assert!(planning.claim_owner_index_build());
        planning.build_owner_index();
        assert!(planning.other_writer(2, 32, 64));
        assert_eq!(current.written, [(64, 96)]);
        assert_eq!(current.by_copy, [(2, 64, 96)]);
        assert!(!current.other_writer(2, 32, 64));
    }

    #[test]
    fn indexed_owner_queries_match_the_linear_queries() {
        let writes = [
            (0, 5, 14),
            (0, 21, 22),
            (1, 0, 14),
            (1, 19, 25),
            (2, 2, 5),
            (2, 5, 20),
            (3, 5, 18),
            (3, 21, 29),
            (4, 9, 14),
            (4, 15, 20),
            (5, 28, 33),
        ];
        for end in 0..=writes.len() {
            let writes = &writes[..end];
            let index = OwnerRangeIndex::new(writes);
            for owner in 0..=6 {
                for from in 0..=35 {
                    for to in 0..=35 {
                        let expected = writes.iter().any(|&(writer, start, end)| {
                            writer != owner && start < to && from < end
                        });
                        assert_eq!(
                            index.has_other_writer(owner, from, to),
                            expected,
                            "{writes:?}, {owner}, {from}..{to}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn queries_can_proceed_while_the_index_is_being_built() {
        let snapshot = Snapshot::new(&[(32, 96)], &[(1, 32, 64), (2, 64, 96)]);
        assert!(snapshot.claim_owner_index_build());
        assert!(!snapshot.claim_owner_index_build());
        assert!(snapshot.other_writer(2, 32, 64));
        assert!(!snapshot.other_writer(2, 64, 96));
        assert!(snapshot.owner_index.get().is_none());
    }
}
