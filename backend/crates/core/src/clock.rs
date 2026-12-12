//! Time source: the real clock and a manual one for tests.

use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, TimeDelta, Utc};

/// A source of the current time, so code under test never reads the system clock directly.
pub trait Clock: Send + Sync {
    /// The current time in UTC.
    fn now(&self) -> DateTime<Utc>;
}

/// The real clock: reads the operating system time.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// A clock that only moves when told to; clones share one time.
#[derive(Clone, Debug)]
pub struct ManualClock {
    now: Arc<Mutex<DateTime<Utc>>>,
}

impl ManualClock {
    /// Creates a clock that reads `start` until it is set or advanced.
    #[must_use]
    pub fn new(start: DateTime<Utc>) -> Self {
        Self {
            now: Arc::new(Mutex::new(start)),
        }
    }

    /// Sets the time every clone of this clock reads.
    pub fn set(&self, now: DateTime<Utc>) {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = now;
    }

    /// Moves the time every clone of this clock reads forward by `by`.
    pub fn advance(&self, by: TimeDelta) {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) += by;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> DateTime<Utc> {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, TimeDelta, TimeZone, Utc};

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 12, 10, 0, 0).unwrap()
    }

    #[test]
    fn system_clock_returns_current_time() {
        let skew = (SystemClock.now() - Utc::now()).abs();
        assert!(skew < TimeDelta::seconds(5));
    }

    #[test]
    fn manual_clock_starts_at_given_time_and_advances() {
        let clock = ManualClock::new(t0());
        assert_eq!(clock.now(), t0());
        clock.advance(TimeDelta::seconds(90));
        assert_eq!(clock.now(), t0() + TimeDelta::seconds(90));
        let u = t0() + TimeDelta::days(3);
        clock.set(u);
        assert_eq!(clock.now(), u);
    }

    #[test]
    fn manual_clock_clones_share_time() {
        let a = ManualClock::new(t0());
        let b = a.clone();
        a.advance(TimeDelta::minutes(5));
        assert_eq!(b.now(), t0() + TimeDelta::minutes(5));
    }
}
