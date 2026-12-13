//! The principals of recent requests, so that not every request reads the database.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axon_core::{Clock, UserId};
use time::OffsetDateTime;

use crate::Principal;

/// How many entries the cache holds before an insert looks for expired ones to remove.
const SWEEP_AT: usize = 1_024;

/// When a load started, taken before it reads the database: see [`PrincipalCache::insert`].
#[derive(Clone, Copy)]
pub struct LoadTicket(u64);

/// Principals by user id and by `(issuer, subject)`, each kept for at most the TTL.
///
/// Every method reads the clock after it holds the lock, so that the readings of the calls that
/// change the cache are in the order of the changes: an entry stored by one call is never newer than
/// the time another call, which got the lock later, reads.
///
/// [`spawn_listener`](crate::spawn_listener) evicts a user that any process changes. A load that was
/// under way during an eviction may hold what the user was before it, so it is not cached.
pub struct PrincipalCache {
    ttl: Duration,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    entries: HashMap<UserId, Entry>,
    /// The id of the entry of each `(issuer, subject)`: one for each entry, and none without.
    by_subject: HashMap<(String, String), UserId>,
    /// How many evictions and clears there have been.
    epoch: u64,
    /// When the expired entries were last removed.
    swept_at: Option<OffsetDateTime>,
}

struct Entry {
    principal: Principal,
    stored_at: OffsetDateTime,
}

impl PrincipalCache {
    /// An empty cache whose entries live for `ttl`, as `clock` tells the time.
    #[must_use]
    pub fn new(ttl: Duration, clock: Arc<dyn Clock>) -> Self {
        Self {
            ttl,
            clock,
            state: Mutex::default(),
        }
    }

    /// The principal of the user `id`, unless it is not cached or has expired.
    #[must_use]
    pub fn get(&self, id: UserId) -> Option<Principal> {
        let mut state = self.lock();
        let now = self.clock.now();
        state.read(id, now, self.ttl)
    }

    /// The principal of the user the identity provider `issuer` knows as `subject`, unless it is not
    /// cached or has expired.
    #[must_use]
    pub fn get_by_subject(&self, issuer: &str, subject: &str) -> Option<Principal> {
        let mut state = self.lock();
        let now = self.clock.now();
        let id = *state
            .by_subject
            .get(&(issuer.to_owned(), subject.to_owned()))?;
        state.read(id, now, self.ttl)
    }

    /// What [`PrincipalCache::insert`] needs to know of a load. Take it before the load reads the
    /// database.
    #[must_use]
    pub fn ticket(&self) -> LoadTicket {
        LoadTicket(self.lock().epoch)
    }

    /// Caches what a load found. `false`, and nothing is stored, when an eviction or a clear happened
    /// since `ticket` was taken, whichever user it named.
    pub fn insert(&self, ticket: LoadTicket, principal: Principal) -> bool {
        let mut state = self.lock();
        let now = self.clock.now();
        if ticket.0 != state.epoch {
            return false;
        }
        state.sweep(now, self.ttl);
        state.store(principal, now);
        true
    }

    /// Forgets the user `id`.
    pub fn evict(&self, id: UserId) {
        let mut state = self.lock();
        state.epoch += 1;
        state.remove(id);
    }

    /// Forgets every user.
    pub fn clear(&self) {
        let mut state = self.lock();
        state.epoch += 1;
        state.entries.clear();
        state.by_subject.clear();
    }

    /// How many principals are held, expired ones that are not yet removed among them.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lock().entries.len()
    }

    /// Whether no principal is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The state holds no invariant that a panic could break, so a poisoned one is used as it is.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    /// The principal of `id`, whose entry is removed instead when it is older than `ttl` or stored
    /// in the future of `now` (the clock went back).
    fn read(&mut self, id: UserId, now: OffsetDateTime, ttl: Duration) -> Option<Principal> {
        let entry = self.entries.get(&id)?;
        if !is_live(entry.stored_at, now, ttl) {
            self.remove(id);
            return None;
        }
        Some(entry.principal.clone())
    }

    /// Removes the expired entries of a large cache, at most once per `ttl`, so that a cache of many
    /// live users is not scanned on every insert.
    fn sweep(&mut self, now: OffsetDateTime, ttl: Duration) {
        let due = self
            .swept_at
            .is_none_or(|swept_at| elapsed(swept_at, now).is_none_or(|age| age >= ttl));
        if self.entries.len() < SWEEP_AT || !due {
            return;
        }
        self.swept_at = Some(now);
        let by_subject = &mut self.by_subject;
        self.entries.retain(|_, entry| {
            let live = is_live(entry.stored_at, now, ttl);
            if !live {
                by_subject.remove(&subject_key(&entry.principal));
            }
            live
        });
    }

    /// Puts `principal` in place of what is held for its id and for its subject.
    fn store(&mut self, principal: Principal, now: OffsetDateTime) {
        let id = principal.user_id;
        let key = subject_key(&principal);
        self.remove(id);
        // A user deleted and provisioned again keeps the subject under a new id.
        if let Some(previous) = self.by_subject.insert(key, id) {
            self.entries.remove(&previous);
        }
        self.entries.insert(
            id,
            Entry {
                principal,
                stored_at: now,
            },
        );
    }

    fn remove(&mut self, id: UserId) {
        if let Some(entry) = self.entries.remove(&id) {
            self.by_subject.remove(&subject_key(&entry.principal));
        }
    }
}

fn subject_key(principal: &Principal) -> (String, String) {
    (principal.issuer.clone(), principal.subject.clone())
}

/// How long `since` is before `now`; `None` when the clock has gone back past it.
fn elapsed(since: OffsetDateTime, now: OffsetDateTime) -> Option<Duration> {
    Duration::try_from(now - since).ok()
}

/// Whether something stored at `stored_at` is still within `ttl` at `now`. An age below zero (the
/// clock went back) is not known to be within it, so it counts as expired: an entry must not
/// outlive its TTL because the time moved.
fn is_live(stored_at: OffsetDateTime, now: OffsetDateTime, ttl: Duration) -> bool {
    elapsed(stored_at, now).is_some_and(|age| age <= ttl)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use axon_core::{IdGenerator, ManualClock, SequentialIdGenerator, UserRole, UserStatus};

    use super::*;
    use crate::testkit::t0;

    const ISSUER: &str = "https://issuer.test";
    const TTL: Duration = Duration::from_mins(1);
    const SECOND: time::Duration = time::Duration::SECOND;

    /// An empty cache, its clock and the ids of the users of one test.
    struct Setup {
        cache: PrincipalCache,
        clock: ManualClock,
        ids: SequentialIdGenerator,
    }

    impl Setup {
        fn new() -> Self {
            let clock = ManualClock::new(t0());
            Self {
                cache: PrincipalCache::new(TTL, Arc::new(clock.clone())),
                clock,
                ids: SequentialIdGenerator::new(),
            }
        }

        fn principal(&self, subject: &str) -> Principal {
            Principal {
                user_id: UserId::generate(&self.ids),
                issuer: ISSUER.to_owned(),
                subject: subject.to_owned(),
                role: UserRole::Member,
                status: UserStatus::Active,
                email: None,
                email_verified: false,
                display_name: subject.to_owned(),
            }
        }

        fn insert(&self, principal: &Principal) -> bool {
            self.cache.insert(self.cache.ticket(), principal.clone())
        }

        /// Caches `count` new users.
        fn fill(&self, count: usize) {
            for _ in 0..count {
                let subject = self.ids.next_uuid().to_string();
                assert!(self.insert(&self.principal(&subject)));
            }
        }

        /// How many entries each view holds.
        fn sizes(&self) -> (usize, usize) {
            let state = self.cache.lock();
            (state.entries.len(), state.by_subject.len())
        }
    }

    /// A clock that notes whether the lock of the cache is held when it is read.
    struct ProbeClock {
        cache: Mutex<std::sync::Weak<PrincipalCache>>,
        reads: AtomicUsize,
        reads_under_lock: AtomicUsize,
    }

    impl Clock for ProbeClock {
        fn now(&self) -> OffsetDateTime {
            use std::sync::atomic::Ordering::SeqCst;
            self.reads.fetch_add(1, SeqCst);
            let cache = self.cache.lock().unwrap().upgrade();
            if cache.is_some_and(|cache| cache.state.try_lock().is_err()) {
                self.reads_under_lock.fetch_add(1, SeqCst);
            }
            t0()
        }
    }

    #[test]
    fn the_clock_is_read_under_the_lock() {
        use std::sync::atomic::Ordering::SeqCst;
        let clock = Arc::new(ProbeClock {
            cache: Mutex::new(std::sync::Weak::new()),
            reads: AtomicUsize::default(),
            reads_under_lock: AtomicUsize::default(),
        });
        let cache = Arc::new(PrincipalCache::new(TTL, clock.clone()));
        *clock.cache.lock().unwrap() = Arc::downgrade(&cache);
        let ids = SequentialIdGenerator::new();
        let alice = Principal {
            user_id: UserId::generate(&ids),
            issuer: ISSUER.to_owned(),
            subject: "alice".to_owned(),
            role: UserRole::Member,
            status: UserStatus::Active,
            email: None,
            email_verified: false,
            display_name: "alice".to_owned(),
        };

        assert!(cache.insert(cache.ticket(), alice.clone()));
        assert!(cache.get(alice.user_id).is_some());
        assert!(cache.get_by_subject(ISSUER, "alice").is_some());

        // Each of the three calls read the clock once, and with the lock held.
        assert_eq!(clock.reads.load(SeqCst), 3);
        assert_eq!(clock.reads_under_lock.load(SeqCst), 3);
    }

    #[test]
    fn entries_expire_after_the_ttl() {
        let setup = Setup::new();
        let alice = setup.principal("alice");
        let bob = setup.principal("bob");
        assert!(setup.insert(&alice));
        assert!(setup.insert(&bob));

        setup.clock.advance(SECOND * 59);
        assert_eq!(setup.cache.get(alice.user_id), Some(alice.clone()));
        assert_eq!(setup.cache.get_by_subject(ISSUER, "bob"), Some(bob.clone()));

        setup.clock.advance(SECOND * 2);
        assert_eq!(setup.cache.get(alice.user_id), None);
        assert_eq!(setup.sizes(), (1, 1));
        assert_eq!(setup.cache.get_by_subject(ISSUER, "bob"), None);
        assert_eq!(setup.sizes(), (0, 0));
    }

    #[test]
    fn a_clock_step_back_expires_entries() {
        let setup = Setup::new();
        let alice = setup.principal("alice");
        let bob = setup.principal("bob");
        assert!(setup.insert(&alice));
        assert!(setup.insert(&bob));

        // Stored at t0, read at t0 - 1 s: the age is below zero, so the entry is not trusted.
        setup.clock.set(t0() - SECOND);
        assert_eq!(setup.cache.get(alice.user_id), None);
        assert_eq!(setup.cache.get_by_subject(ISSUER, "bob"), None);
        assert_eq!(setup.sizes(), (0, 0));
    }

    #[test]
    fn a_sweep_after_a_clock_step_back_removes_what_was_stored_ahead() {
        let setup = Setup::new();
        setup.fill(1_024);
        // The clock goes back; the next insert sweeps, because the last sweep lies ahead of the time
        // now, and the entries stored ahead of it go too.
        setup.cache.lock().swept_at = Some(t0());
        setup.clock.set(t0() - SECOND);
        setup.fill(1);
        assert_eq!(setup.sizes(), (1, 1));
    }

    #[test]
    fn subject_and_id_reach_the_same_entry() {
        let setup = Setup::new();
        let alice = setup.principal("alice");
        assert!(setup.insert(&alice));

        assert_eq!(setup.cache.get(alice.user_id), Some(alice.clone()));
        assert_eq!(
            setup.cache.get_by_subject(ISSUER, "alice"),
            Some(alice.clone())
        );
        assert_eq!(
            setup.cache.get_by_subject("https://other.test", "alice"),
            None
        );

        setup.cache.evict(alice.user_id);
        assert_eq!(setup.cache.get(alice.user_id), None);
        assert_eq!(setup.cache.get_by_subject(ISSUER, "alice"), None);
        assert_eq!(setup.sizes(), (0, 0));
    }

    #[test]
    fn a_subject_belongs_to_one_user() {
        let setup = Setup::new();
        let before = setup.principal("alice");
        let after = setup.principal("alice");
        assert!(setup.insert(&before));
        assert!(setup.insert(&after));

        assert_eq!(setup.cache.get(before.user_id), None);
        assert_eq!(
            setup.cache.get_by_subject(ISSUER, "alice"),
            Some(after.clone())
        );
        assert_eq!(setup.sizes(), (1, 1));

        let renamed = Principal {
            subject: "alicia".to_owned(),
            ..after
        };
        assert!(setup.insert(&renamed));
        assert_eq!(setup.cache.get_by_subject(ISSUER, "alice"), None);
        assert_eq!(setup.sizes(), (1, 1));
    }

    #[test]
    fn a_load_started_before_an_eviction_is_not_cached() {
        let setup = Setup::new();
        let alice = setup.principal("alice");
        let other = setup.principal("other");

        let ticket = setup.cache.ticket();
        setup.cache.evict(other.user_id);

        assert!(!setup.cache.insert(ticket, alice.clone()));
        assert_eq!(setup.cache.get(alice.user_id), None);
        assert_eq!(setup.cache.get_by_subject(ISSUER, "alice"), None);
        assert!(setup.insert(&alice));
        assert_eq!(setup.cache.get(alice.user_id), Some(alice));
    }

    #[test]
    fn clear_empties_both_views() {
        let setup = Setup::new();
        let alice = setup.principal("alice");
        assert!(setup.insert(&alice));
        let ticket = setup.cache.ticket();

        setup.cache.clear();

        assert!(setup.cache.is_empty());
        assert_eq!(setup.sizes(), (0, 0));
        assert_eq!(setup.cache.get_by_subject(ISSUER, "alice"), None);
        // A load started before the clear is not cached either.
        assert!(!setup.cache.insert(ticket, alice));
        assert_eq!(setup.cache.len(), 0);
    }

    #[test]
    fn sweeps_at_most_once_per_ttl() {
        let setup = Setup::new();
        // At 0 s, and at 30 s: 1 024 entries.
        setup.fill(600);
        setup.clock.advance(SECOND * 30);
        setup.fill(424);

        // At 61 s the first 600 have expired, and the next insert sweeps them.
        setup.clock.advance(SECOND * 31);
        setup.fill(1);
        assert_eq!(setup.sizes(), (425, 425));
        setup.fill(600);
        assert_eq!(setup.cache.len(), 1_025);

        // At 100 s the 424 have expired too, but the last sweep was 39 s ago.
        setup.clock.advance(SECOND * 39);
        setup.fill(1);
        setup.fill(1);
        assert_eq!(setup.cache.len(), 1_027);

        // At 121 s it was 60 s ago.
        setup.clock.advance(SECOND * 21);
        setup.fill(1);
        assert_eq!(setup.sizes(), (604, 604));
    }

    #[test]
    fn a_small_cache_is_not_swept() {
        let setup = Setup::new();
        setup.fill(1_023);
        setup.clock.advance(SECOND * 61);

        setup.fill(1);
        assert_eq!(setup.cache.len(), 1_024);
        setup.fill(1);
        assert_eq!(setup.cache.len(), 2);
    }
}
