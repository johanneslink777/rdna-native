//! Published resource hazards for recording threads and submission planners.
//! The relay publishes the same immutable address and ownership view while
//! holding the flight-line lock. Readers use that view after releasing it.

use std::sync::{Arc, LazyLock, OnceLock, RwLock};

#[derive(Default)]
pub(super) struct Snapshot {
    pub(super) written: Vec<(usize, usize)>,
    pub(super) by_copy: Vec<(usize, usize, usize)>,
}

impl Snapshot {
    fn new(written: &[(usize, usize)], by_copy: &[(usize, usize, usize)]) -> Self {
        Self { written: written.to_vec(), by_copy: by_copy.to_vec() }
    }
}

static IN_AIR: LazyLock<RwLock<Arc<Snapshot>>> =
    LazyLock::new(|| RwLock::new(Arc::new(Snapshot::default())));

pub(super) fn shared() -> bool {
    static SHARED: OnceLock<bool> = OnceLock::new();
    *SHARED.get_or_init(|| {
        let enabled = !std::env::var("RDNA_SHARED_FLIGHT_HAZARDS")
            .is_ok_and(|value| matches!(value.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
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
pub(super) fn for_submission(written: &[(usize, usize)], by_copy: &[(usize, usize, usize)]) -> Arc<Snapshot> {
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
    let view = IN_AIR.read().unwrap_or_else(|e| e.into_inner());
    view.by_copy.iter().filter(|&&(_, a, b)| a < to && from < b).all(|&(key, _, _)| key == owner)
}

#[cfg(test)]
mod tests {
    use super::{Arc, Snapshot};

    #[test]
    fn retained_generation_keeps_write_ranges_and_owners_together() {
        let mut current = Arc::new(Snapshot::new(&[(32, 96)], &[(1, 32, 64), (2, 64, 96)]));
        let planning = Arc::clone(&current);
        current = Arc::new(Snapshot::new(&[(64, 96)], &[(2, 64, 96)]));
        assert_eq!(planning.written, [(32, 96)]);
        assert_eq!(planning.by_copy, [(1, 32, 64), (2, 64, 96)]);
        assert_eq!(current.written, [(64, 96)]);
        assert_eq!(current.by_copy, [(2, 64, 96)]);
    }
}
