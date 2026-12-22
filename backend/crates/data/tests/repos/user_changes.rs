//! The `axon_user_changed` notifications and their listener.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use axon_core::{SystemIdGenerator, UserId, UserRole, UserStatus};
use axon_data::user_changes::{CHANNEL, UserChange, UserChanges};
use axon_data::users::{self, Profile};
use axon_data::{DataError, TOMBSTONE_USER_ID};
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgSslMode};
use time::OffsetDateTime;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{Instant, timeout};

use crate::support::{self, set_status};

async fn receive(changes: &mut UserChanges) -> Result<UserChange, DataError> {
    timeout(Duration::from_secs(5), changes.next())
        .await
        .expect("no change within 5 s")
}

async fn expect_nothing(changes: &mut UserChanges) {
    let received = timeout(Duration::from_millis(500), changes.next()).await;
    assert!(received.is_err(), "received {received:?}");
}

/// Ends the backend of the listener of this test's database.
async fn terminate_listener(pool: &PgPool) {
    let terminated: Vec<bool> = sqlx::query_scalar(
        "SELECT pg_terminate_backend(pid) FROM pg_stat_activity
         WHERE datname = current_database() AND query LIKE 'LISTEN%'",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(terminated, [true]);
}

/// Maps only the host `localhost` to `127.0.0.1`; the compose overlay publishes
/// Postgres on IPv4 loopback only, so `::1` would waste the short listener timeouts.
fn listener_options(options: &PgConnectOptions) -> PgConnectOptions {
    if options.get_host() == "localhost" {
        options.clone().host("127.0.0.1")
    } else {
        options.clone()
    }
}

/// A pool of its own for a listener, so that changing where it connects touches nothing else.
async fn pool_for_the_listener(pool: &PgPool) -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .connect_with(listener_options(&pool.connect_options()))
        .await
        .unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn committed_changes_are_delivered(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let mut changes = UserChanges::listen(&pool).await.unwrap();

    set_status(&pool, ada.id, UserStatus::Disabled).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(ada.id)
    );

    let mut tx = pool.begin().await.unwrap();
    users::set_role(&mut tx, ada.id, UserRole::Admin)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(ada.id)
    );

    let mut tx = pool.begin().await.unwrap();
    let deleted = users::delete(&mut tx, ada.id, OffsetDateTime::now_utc()).await;
    assert!(deleted.unwrap().is_some());
    tx.commit().await.unwrap();
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(ada.id)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn ensure_local_admin_notifies_only_on_a_change(pool: PgPool) {
    let mut changes = UserChanges::listen(&pool).await.unwrap();

    let local = support::local_admin(&pool).await;
    support::local_admin(&pool).await;
    expect_nothing(&mut changes).await;

    set_status(&pool, local.id, UserStatus::Disabled).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(local.id)
    );
    support::local_admin(&pool).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(local.id)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn rolled_back_changes_are_not(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let mut changes = UserChanges::listen(&pool).await.unwrap();

    let mut tx = pool.begin().await.unwrap();
    users::set_status(&mut tx, ada.id, UserStatus::Disabled)
        .await
        .unwrap();
    tx.rollback().await.unwrap();

    expect_nothing(&mut changes).await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn profile_updates_are_not_notified(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let mut changes = UserChanges::listen(&pool).await.unwrap();
    let profile = Profile {
        email: None,
        email_verified: false,
        display_name: "Ada".to_owned(),
    };

    let mut connection = pool.acquire().await.unwrap();
    users::update_profile(&mut connection, ada.id, &profile, OffsetDateTime::now_utc())
        .await
        .unwrap()
        .unwrap();

    expect_nothing(&mut changes).await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_payload_that_is_not_an_id_is_skipped(pool: PgPool) {
    let mut changes = UserChanges::listen(&pool).await.unwrap();

    for payload in ["not-a-uuid".to_owned(), TOMBSTONE_USER_ID.to_string()] {
        sqlx::query("SELECT pg_notify($1, $2)")
            .bind(CHANNEL)
            .bind(payload)
            .execute(&pool)
            .await
            .unwrap();
    }

    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(TOMBSTONE_USER_ID)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_dropped_connection_reports_reconnected(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let mut changes = UserChanges::listen(&pool).await.unwrap();

    terminate_listener(&pool).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Reconnected
    );

    set_status(&pool, ada.id, UserStatus::Disabled).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(ada.id)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_failed_reconnection_is_retried(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let options = pool.connect_options();
    let listening = pool_for_the_listener(&pool).await;
    let mut changes = UserChanges::listen(&listening).await.unwrap();

    listening.set_connect_options(listener_options(&options).database("axon_no_such_database"));
    terminate_listener(&pool).await;
    let error = receive(&mut changes).await.unwrap_err();
    assert!(matches!(error, DataError::Query(_)), "{error:?}");

    listening.set_connect_options(listener_options(&options));
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Reconnected
    );
    set_status(&pool, ada.id, UserStatus::Disabled).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(ada.id)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_abandoned_reconnection_is_still_reported(pool: PgPool) {
    let options = pool.connect_options();
    let listening = pool_for_the_listener(&pool).await;
    let mut changes = UserChanges::listen(&listening).await.unwrap();
    // A server that never answers, so that the reconnection is under way when `next` is dropped.
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = silent.local_addr().unwrap().port();

    listening.set_connect_options(listener_options(&options).host("127.0.0.1").port(port));
    terminate_listener(&pool).await;
    expect_nothing(&mut changes).await;

    listening.set_connect_options(listener_options(&options));
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Reconnected
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn closing_the_pool_ends_the_wait(pool: PgPool) {
    let listening = pool_for_the_listener(&pool).await;
    let mut changes = UserChanges::listen(&listening).await.unwrap();

    // `join!` polls `next` first, so it is waiting when the pool closes.
    let (received, closed) = tokio::join!(
        receive(&mut changes),
        timeout(Duration::from_secs(5), listening.close())
    );

    let error = received.unwrap_err();
    assert!(matches!(error, DataError::Query(_)), "{error:?}");
    closed.expect("the listener kept its connection");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn failed_reconnections_back_off_even_when_abandoned(pool: PgPool) {
    let listening = pool_for_the_listener(&pool).await;
    let mut changes = UserChanges::listen(&listening).await.unwrap();
    listening.set_connect_options(
        listener_options(&pool.connect_options()).database("axon_no_such_database"),
    );
    terminate_listener(&pool).await;
    receive(&mut changes).await.unwrap_err();

    // Each pause is twice the one before: 100 ms, 200 ms, 400 ms.
    for pause in [80, 160, 320] {
        let started = Instant::now();
        receive(&mut changes).await.unwrap_err();
        let waited = started.elapsed();
        assert!(waited >= Duration::from_millis(pause), "{waited:?}");
    }

    // A caller that keeps abandoning the wait still gets through the next pause, of 800 ms. Each
    // wait is shorter than the pause and long enough for a connection attempt.
    let retried = timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(outcome) = timeout(Duration::from_millis(500), changes.next()).await {
                break outcome;
            }
        }
    })
    .await
    .expect("an abandoned pause starts over");
    retried.unwrap_err();
}

/// A TCP proxy to the test server that can stop forwarding what its open connections carry
/// without closing them, which is how a half-open connection looks from this end. Connections
/// opened afterwards are forwarded again.
struct Proxy {
    port: u16,
    opened: Arc<AtomicUsize>,
    /// The connections numbered up to this one forward nothing.
    frozen: Arc<AtomicUsize>,
    /// While set, a connection that sends `LISTEN` forwards nothing from that statement on.
    deaf_to_listen: Arc<AtomicBool>,
    /// Accepts connections, and owns the tasks that forward them.
    accepting: JoinHandle<()>,
}

impl Proxy {
    async fn to(server: &PgConnectOptions) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = listener_options(server);
        let server = (server.get_host().to_owned(), server.get_port());
        let opened = Arc::new(AtomicUsize::new(0));
        let frozen = Arc::new(AtomicUsize::new(0));
        let deaf_to_listen = Arc::new(AtomicBool::new(false));
        let (count, stop) = (Arc::clone(&opened), Arc::clone(&frozen));
        let deaf = Arc::clone(&deaf_to_listen);
        let accepting = tokio::spawn(async move {
            let mut forwarding = JoinSet::new();
            while let Ok((client, _)) = listener.accept().await {
                let number = count.fetch_add(1, Ordering::SeqCst) + 1;
                let target = TcpStream::connect((server.0.as_str(), server.1))
                    .await
                    .unwrap();
                let (from_client, to_client) = client.into_split();
                let (from_server, to_server) = target.into_split();
                let (stop_up, stop_down) = (Arc::clone(&stop), Arc::clone(&stop));
                let deaf = Arc::clone(&deaf);
                forwarding.spawn(forward(from_client, to_server, number, stop_up, deaf));
                // The server sends no statement.
                let hearing = Arc::default();
                forwarding.spawn(forward(from_server, to_client, number, stop_down, hearing));
            }
        });
        Self {
            port,
            opened,
            frozen,
            deaf_to_listen,
            accepting,
        }
    }

    /// Closes every connection. The server holds the database of the test open for those that
    /// forward nothing, so it could not be dropped.
    async fn close(self) {
        self.accepting.abort();
        // Canceled, as asked.
        drop(self.accepting.await);
    }

    /// The options of a connection to `server` through this proxy. Without TLS, so that the proxy
    /// can read the statements.
    fn through(&self, server: &PgConnectOptions) -> PgConnectOptions {
        server
            .clone()
            .host("127.0.0.1")
            .port(self.port)
            .ssl_mode(PgSslMode::Disable)
    }

    fn freeze_open_connections(&self) {
        self.frozen
            .store(self.opened.load(Ordering::SeqCst), Ordering::SeqCst);
    }
}

async fn forward(
    mut from: OwnedReadHalf,
    mut to: OwnedWriteHalf,
    number: usize,
    frozen: Arc<AtomicUsize>,
    deaf_to_listen: Arc<AtomicBool>,
) {
    const LISTEN: &[u8] = b"LISTEN \"";
    let mut bytes = [0; 8192];
    while let Ok(read @ 1..) = from.read(&mut bytes).await {
        let listens = || {
            bytes[..read]
                .windows(LISTEN.len())
                .any(|part| part == LISTEN)
        };
        if number <= frozen.load(Ordering::SeqCst)
            || (deaf_to_listen.load(Ordering::SeqCst) && listens())
        {
            // Both halves stay open, and nothing more passes.
            std::future::pending::<()>().await;
        }
        if to.write_all(&bytes[..read]).await.is_err() {
            break;
        }
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_connection_that_stops_answering_is_replaced(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let options = pool.connect_options();
    let proxy = Proxy::to(&options).await;
    let listening = PgPoolOptions::new()
        .max_connections(2)
        .connect_with((*options).clone().host("127.0.0.1").port(proxy.port))
        .await
        .unwrap();
    let mut changes = UserChanges::listen(&listening)
        .await
        .unwrap()
        .with_probe(Duration::from_millis(200), Duration::from_secs(2));
    set_status(&pool, ada.id, UserStatus::Disabled).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(ada.id)
    );

    proxy.freeze_open_connections();
    // Lost with the connection.
    set_status(&pool, ada.id, UserStatus::Active).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Reconnected
    );
    set_status(&pool, ada.id, UserStatus::Disabled).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(ada.id)
    );

    // The connection that stopped answering keeps no slot of the pool.
    drop(changes);
    timeout(Duration::from_secs(5), listening.close())
        .await
        .expect("the pool cannot close");
    proxy.close().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_reconnection_whose_listen_goes_unanswered_is_retried(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let options = pool.connect_options();
    let proxy = Proxy::to(&options).await;
    let listening = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(proxy.through(&options))
        .await
        .unwrap();
    let mut changes = UserChanges::listen(&listening)
        .await
        .unwrap()
        .with_probe(Duration::from_secs(60), Duration::from_secs(1));

    // The connection passes the pool's ping, and then nothing answers `LISTEN`.
    proxy.deaf_to_listen.store(true, Ordering::SeqCst);
    terminate_listener(&pool).await;
    // Abandoned while `LISTEN` is under way, which must not cost the pool a slot.
    expect_nothing(&mut changes).await;
    let error = receive(&mut changes).await.unwrap_err();
    assert!(matches!(error, DataError::ListenTimeout), "{error:?}");

    proxy.deaf_to_listen.store(false, Ordering::SeqCst);
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Reconnected
    );
    set_status(&pool, ada.id, UserStatus::Disabled).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(ada.id)
    );

    drop(changes);
    timeout(Duration::from_secs(5), listening.close())
        .await
        .expect("the pool cannot close");
    proxy.close().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_replacement_abandoned_while_its_spare_opens_is_not_asked_again(pool: PgPool) {
    let options = pool.connect_options();
    let proxy = Proxy::to(&options).await;
    let through_proxy = proxy.through(&options);
    let listening = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(through_proxy.clone())
        .await
        .unwrap();
    let mut changes = UserChanges::listen(&listening)
        .await
        .unwrap()
        .with_probe(Duration::from_secs(60), Duration::from_secs(1));
    let no_database = through_proxy.clone().database("axon_no_such_database");
    // Three failures in a row, so that the pause after a fourth is far longer than a connection
    // attempt takes.
    listening.set_connect_options(no_database.clone());
    terminate_listener(&pool).await;
    for _ in 0..3 {
        receive(&mut changes).await.unwrap_err();
    }
    listening.set_connect_options(through_proxy.clone());
    // An idle connection for the replacement to take, while anything opened from here on goes to a
    // server that never answers: the spare.
    drop(listening.acquire().await.unwrap());
    while listening.num_idle() == 0 {
        tokio::task::yield_now().await;
    }
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = silent.local_addr().unwrap().port();
    listening.set_connect_options(through_proxy.clone().port(port));
    proxy.deaf_to_listen.store(true, Ordering::SeqCst);

    // `LISTEN` goes unanswered, and `next` is dropped once the spare is being opened.
    let spare = async {
        tokio::select! {
            outcome = changes.next() => panic!("no spare was opened: {outcome:?}"),
            accepted = silent.accept() => accepted.unwrap(),
        }
    };
    timeout(Duration::from_secs(10), spare)
        .await
        .expect("no spare was opened");

    // The next call discards the connection, without sending `LISTEN` on it again. No spare can
    // open yet.
    listening.set_connect_options(no_database);
    let started = Instant::now();
    let error = receive(&mut changes).await.unwrap_err();
    let waited = started.elapsed();
    assert!(matches!(error, DataError::Connect(_)), "{error:?}");
    // The abandoned call counted its failure, the fourth, so a pause of 800 ms came first.
    assert!(waited >= Duration::from_millis(600), "{waited:?}");

    proxy.deaf_to_listen.store(false, Ordering::SeqCst);
    listening.set_connect_options(through_proxy);
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Reconnected
    );
    drop(changes);
    timeout(Duration::from_secs(5), listening.close())
        .await
        .expect("the pool cannot close");
    proxy.close().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn listening_gives_up_when_listen_goes_unanswered(pool: PgPool) {
    let options = pool.connect_options();
    let proxy = Proxy::to(&options).await;
    let listening = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(proxy.through(&options))
        .await
        .unwrap();
    proxy.deaf_to_listen.store(true, Ordering::SeqCst);

    // `listen` allows the answer 10 s.
    let refused = timeout(Duration::from_secs(20), UserChanges::listen(&listening))
        .await
        .expect("`listen` did not give up");
    assert!(matches!(refused, Err(DataError::ListenTimeout)));

    // The connection that stopped answering keeps no slot of the pool.
    timeout(Duration::from_secs(5), listening.close())
        .await
        .expect("the pool cannot close");
    proxy.close().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_silent_listener_is_probed_and_stays(pool: PgPool) {
    let mut changes = UserChanges::listen(&pool)
        .await
        .unwrap()
        .with_probe(Duration::from_millis(100), Duration::from_secs(5));

    expect_nothing(&mut changes).await;

    let probed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_stat_activity
         WHERE datname = current_database() AND query LIKE 'SELECT 1 AS%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(probed, 1, "the listener sent no probe");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn changes_that_arrive_during_probes_are_not_lost(pool: PgPool) {
    // Probes without pause, so that notifications arrive while one is under way.
    let mut changes = UserChanges::listen(&pool)
        .await
        .unwrap()
        .with_probe(Duration::ZERO, Duration::from_secs(5));
    let sent: Vec<UserId> = (0..200)
        .map(|_| UserId::generate(&SystemIdGenerator))
        .collect();

    let send = async {
        for id in &sent {
            sqlx::query("SELECT pg_notify($1, $2)")
                .bind(CHANNEL)
                .bind(id.to_string())
                .execute(&pool)
                .await
                .unwrap();
        }
    };
    let hear = async {
        let mut heard = Vec::new();
        while heard.len() < sent.len() {
            heard.push(receive(&mut changes).await.unwrap());
        }
        heard
    };
    let ((), heard) = tokio::join!(send, hear);

    let expected: Vec<UserChange> = sent.iter().copied().map(UserChange::Changed).collect();
    assert_eq!(heard, expected);
}

/// Ready after `turns` polls, so that the other branch of a `select!` is dropped wherever it got to.
async fn after(turns: u32) {
    for _ in 0..turns {
        tokio::task::yield_now().await;
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_probe_abandoned_at_any_point_loses_nothing(pool: PgPool) {
    let listening = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(listener_options(&pool.connect_options()))
        .await
        .unwrap();
    let mut changes = UserChanges::listen(&listening)
        .await
        .unwrap()
        .with_probe(Duration::ZERO, Duration::from_secs(5));
    let sent: Vec<UserId> = (0..100)
        .map(|_| UserId::generate(&SystemIdGenerator))
        .collect();

    let send = async {
        for id in &sent {
            sqlx::query("SELECT pg_notify($1, $2)")
                .bind(CHANNEL)
                .bind(id.to_string())
                .execute(&pool)
                .await
                .unwrap();
        }
    };
    let hear = async {
        let mut heard = Vec::new();
        let mut turns = 0;
        while heard.len() < sent.len() {
            turns = turns % 40 + 1;
            tokio::select! {
                biased;
                change = changes.next() => heard.push(change.unwrap()),
                () = after(turns) => {}
            }
        }
        heard
    };
    let ((), heard) = timeout(Duration::from_secs(60), async { tokio::join!(send, hear) })
        .await
        .expect("not every change arrived");

    let expected: Vec<UserChange> = sent.iter().copied().map(UserChange::Changed).collect();
    assert_eq!(heard, expected);
}

#[test]
fn listener_options_map_only_localhost() {
    let mapped = listener_options(
        &PgConnectOptions::new()
            .host("localhost")
            .port(5433)
            .database("axon"),
    );
    assert_eq!(mapped.get_host(), "127.0.0.1");
    assert_eq!(mapped.get_port(), 5433);
    assert_eq!(mapped.get_database(), Some("axon"));

    let other = listener_options(&PgConnectOptions::new().host("db.example.com"));
    assert_eq!(other.get_host(), "db.example.com");
}
