//! Id sources: random `UUIDv7` in production, a counter in tests.

use std::sync::atomic::{AtomicU64, Ordering};

use uuid::{Builder, Uuid};

/// A source of new `UUIDv7` values, so tests can make ids predictable.
pub trait IdGenerator: Send + Sync {
    /// Returns the next id.
    fn next_uuid(&self) -> Uuid;
}

/// The real generator: `Uuid::now_v7()`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemIdGenerator;

impl IdGenerator for SystemIdGenerator {
    fn next_uuid(&self) -> Uuid {
        Uuid::now_v7()
    }
}

/// A generator for tests: the n-th call (n from 1) returns a valid `UUIDv7` with timestamp 0 and `n`
/// in its random bits, so ids sort in call order. Safe to share between threads.
#[derive(Debug, Default)]
pub struct SequentialIdGenerator {
    counter: AtomicU64,
}

impl SequentialIdGenerator {
    /// Creates a generator whose first id carries the number 1.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl IdGenerator for SequentialIdGenerator {
    fn next_uuid(&self) -> Uuid {
        let n = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        let mut bytes = [0_u8; 10];
        bytes[2..].copy_from_slice(&n.to_be_bytes());
        Builder::from_unix_timestamp_millis(0, &bytes).into_uuid()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::sync::Arc;
    use std::thread;
    use uuid::Builder;

    #[test]
    fn system_id_generator_yields_v7() {
        let g = SystemIdGenerator;
        let (a, b) = (g.next_uuid(), g.next_uuid());
        assert_eq!(a.get_version_num(), 7);
        assert_eq!(b.get_version_num(), 7);
        assert_ne!(a, b);
        assert!(b > a);
    }

    #[test]
    fn sequential_id_generator_yields_increasing_v7_ids() {
        let g = SequentialIdGenerator::new();
        let ids = [g.next_uuid(), g.next_uuid(), g.next_uuid()];
        for id in ids {
            assert_eq!(id.get_version_num(), 7);
        }
        assert!(ids[0] < ids[1] && ids[1] < ids[2]);
        assert_eq!(
            ids[0],
            Builder::from_unix_timestamp_millis(0, &[0, 0, 0, 0, 0, 0, 0, 0, 0, 1]).into_uuid()
        );
    }

    #[test]
    fn sequential_id_generator_is_unique_across_threads() {
        let g = Arc::new(SequentialIdGenerator::new());
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let g = Arc::clone(&g);
                thread::spawn(move || (0..1000).map(|_| g.next_uuid()).collect::<Vec<_>>())
            })
            .collect();
        let all: HashSet<_> = handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect();
        assert_eq!(all.len(), 8000);
    }
}
