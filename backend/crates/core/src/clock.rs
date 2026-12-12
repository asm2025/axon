//! Time source: the real clock and a manual one for tests.

use std::sync::{Arc, Mutex, PoisonError};

use time::{Duration, OffsetDateTime, UtcOffset};

/// A source of the current time, so code under test never reads the system clock directly.
pub trait Clock: Send + Sync {
    /// The current time in UTC.
    fn now(&self) -> OffsetDateTime;
}

/// The real clock: reads the operating system time.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc()
    }
}

/// A clock that only moves when told to; clones share one time.
#[derive(Clone, Debug)]
pub struct ManualClock {
    now: Arc<Mutex<OffsetDateTime>>,
}

impl ManualClock {
    /// Creates a clock that reads `start` until it is set or advanced.
    #[must_use]
    pub fn new(start: OffsetDateTime) -> Self {
        Self {
            now: Arc::new(Mutex::new(start.to_offset(UtcOffset::UTC))),
        }
    }

    /// Sets the time every clone of this clock reads.
    pub fn set(&self, now: OffsetDateTime) {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = now.to_offset(UtcOffset::UTC);
    }

    /// Moves the time every clone of this clock reads forward by `by`.
    pub fn advance(&self, by: Duration) {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) += by;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> OffsetDateTime {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::{Duration, OffsetDateTime, UtcOffset};

    /// 2026-12-12T10:00:00Z.
    fn t0() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_797_069_600).unwrap()
    }

    #[test]
    fn system_clock_returns_current_time() {
        let now = SystemClock.now();
        assert_eq!(now.offset(), UtcOffset::UTC);
        let skew = (now - OffsetDateTime::now_utc()).abs();
        assert!(skew < Duration::seconds(5));
    }

    #[test]
    fn manual_clock_starts_at_given_time_and_advances() {
        let clock = ManualClock::new(t0());
        assert_eq!(clock.now(), t0());
        clock.advance(Duration::seconds(90));
        assert_eq!(clock.now(), t0() + Duration::seconds(90));
        let u = t0() + Duration::days(3);
        clock.set(u);
        assert_eq!(clock.now(), u);
    }

    #[test]
    fn manual_clock_clones_share_time() {
        let a = ManualClock::new(t0());
        let b = a.clone();
        a.advance(Duration::minutes(5));
        assert_eq!(b.now(), t0() + Duration::minutes(5));
    }

    #[test]
    fn manual_clock_reads_in_utc() {
        let elsewhere = t0().to_offset(UtcOffset::from_hms(2, 0, 0).unwrap());
        let clock = ManualClock::new(elsewhere);
        assert_eq!(clock.now(), t0());
        assert_eq!(clock.now().offset(), UtcOffset::UTC);
        clock.set(elsewhere);
        assert_eq!(clock.now().offset(), UtcOffset::UTC);
    }
}
