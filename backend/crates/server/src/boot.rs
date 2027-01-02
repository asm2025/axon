//! The composition root: builds the services the way `axon-auth`'s crate doc says, serves the roles
//! and shuts them down inside one deadline.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use axon_api::{ApiParts, RateLimiters, UsageWriterHandle};
use axon_auth::oidc::{OidcDiscovery, OidcVerifier, VerifierConfig};
use axon_auth::{AuthContext, ListenerHandle, PrincipalCache, spawn_listener, startup_admin_check};
use axon_config::{
    AuthMode, BuildProfile, Environment, GatewaySettings, HttpSettings, Settings, load,
};
use axon_core::{Clock, IdGenerator, SystemClock, SystemIdGenerator};
use axon_crypto::Keyring;
use axon_data::audit::AuditLog;
use axon_data::user_changes::UserChanges;
use axon_data::{connect, migrate};
use axon_http::HttpClient;
use axon_router::{AdminProviders, Catalog, ProviderRegistry};
use axum_server::tls_rustls::RustlsConfig;
use sqlx::PgPool;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::{Instant, MissedTickBehavior, interval, timeout_at};
use tracing::{info, warn};

use crate::audit_retention::audit_retention;
use crate::listen::{Lifecycle, Listener, tls_config};
use crate::logging::{init_tracing, install_panic_hook};
use crate::role::Role;
use crate::secrets_rewrap::secrets_rewrap;
use crate::task::Task;
use crate::worker::{TaskSpec, Worker, WorkerHandle};

/// How often a worker tries to claim each of its tasks.
const WORKER_POLL: Duration = Duration::from_secs(15);

/// How often the rate limiters forget the clients whose quota has replenished.
const PRUNE_EVERY: Duration = Duration::from_mins(1);

/// What `start` needs besides the pool.
pub struct ServerConfig {
    pub environment: Environment,
    pub settings: Settings,
    pub role: Role,
}

/// A running server. [`Running::shutdown`] stops it; dropping it aborts what runs.
#[must_use]
pub struct Running {
    api_addr: Option<SocketAddr>,
    worker_addr: Option<SocketAddr>,
    shutdown_timeout: Duration,
    /// Stops the HTTP listeners and the worker loops, and hears of a listener that ended early.
    lifecycle: Lifecycle,
    listeners: Vec<Listener>,
    worker: Option<WorkerHandle>,
    /// The JWKS refresh and the pruning of the limiters.
    background: Vec<Task<()>>,
    changes: Option<ListenerHandle>,
    /// Drains the queued usage events of the API listener before the pool closes.
    usage_writer: Option<UsageWriterHandle>,
    pool: PgPool,
    /// What the listeners report to the `failures` of `lifecycle` when they end before the
    /// shutdown.
    failures: UnboundedReceiver<anyhow::Error>,
}

impl Running {
    /// The address the API listens on, for a role that serves it.
    #[must_use]
    pub const fn api_addr(&self) -> Option<SocketAddr> {
        self.api_addr
    }

    /// The address the worker's health endpoints listen on, for a role that runs the worker.
    #[must_use]
    pub const fn worker_addr(&self) -> Option<SocketAddr> {
        self.worker_addr
    }

    /// Waits until an HTTP listener ends before [`Running::shutdown`], and returns why: an error,
    /// a panic of its task, or an end for no reason. A listener that is gone is gone for good, so
    /// the process should end rather than run on without it: [`serve`] shuts down and exits
    /// non-zero. It never returns while every listener serves.
    pub async fn failure(&mut self) -> anyhow::Error {
        match self.failures.recv().await {
            Some(error) => error,
            // The sender, in `lifecycle`, lives as long as `self`, so this is not reached.
            None => std::future::pending().await,
        }
    }

    /// Stops everything inside `server.shutdown_timeout`, which is one deadline for all of it, in
    /// this order: the HTTP listeners stop accepting and the worker loops stop claiming; the
    /// requests in flight and the running ticks finish, with a reserve at the end for what
    /// follows; the JWKS refresh and the pruning of the limiters are aborted; the queued usage
    /// events are drained; the user-change listener stops; the pool closes (it waits for every
    /// connection to come back, so the listener goes first). The reserve is `min(2 s, timeout /
    /// 4)`: the listeners get `timeout - reserve` as their grace period and are awaited until
    /// `timeout - reserve + reserve / 4`, so that a cut connection's stream task can record
    /// `canceled` while the queue is drained. A step that would pass the deadline is abandoned
    /// with a warning, and what it left running is aborted: a tick that never ends does not hold
    /// the process.
    pub async fn shutdown(self) {
        let Self {
            shutdown_timeout,
            lifecycle: Lifecycle { stop, control, .. },
            listeners,
            worker,
            background,
            changes,
            usage_writer,
            pool,
            ..
        } = self;
        let deadline = Instant::now() + shutdown_timeout;
        let reserve = (shutdown_timeout / 4).min(Duration::from_secs(2));
        let listener_deadline = deadline - reserve + reserve / 4;
        info!("shutting down");

        stop.cancel();
        control.graceful_shutdown(Some(shutdown_timeout.saturating_sub(reserve)));
        let listening = async {
            for mut listener in listeners {
                let ended =
                    within(listener_deadline, "an HTTP listener", &mut listener.task.0).await;
                if ended.is_none() {
                    // Connections that still run are cut; the task is aborted as it drops.
                    control.shutdown();
                }
            }
        };
        let working = async {
            if let Some(worker) = worker {
                // A join that is dropped at the deadline aborts the loops and their ticks.
                within(listener_deadline, "the worker", worker.join()).await;
            }
        };
        tokio::join!(listening, working);

        drop(background);
        if let Some(writer) = usage_writer {
            within(deadline, "draining usage events", writer.drain()).await;
        }
        if let Some(changes) = changes {
            within(deadline, "the user-change listener", changes.stop()).await;
        }
        within(deadline, "closing the database pool", pool.close()).await;
        info!("stopped");
    }
}

/// Waits for `step` until `deadline`. A step that is not done by then is dropped and logged.
async fn within<T>(
    deadline: Instant,
    what: &'static str,
    step: impl Future<Output = T>,
) -> Option<T> {
    if let Ok(done) = timeout_at(deadline, step).await {
        Some(done)
    } else {
        warn!(
            step = what,
            "not finished before server.shutdown_timeout; abandoned"
        );
        None
    }
}

/// What the parts of a role are built from.
struct Parts {
    settings: Arc<Settings>,
    environment: Environment,
    pool: PgPool,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
    audit: Arc<AuditLog>,
    keyring: Arc<Keyring>,
    registry: Arc<ProviderRegistry>,
    catalog: Arc<Catalog>,
    tls: Option<RustlsConfig>,
}

/// Builds the services and starts the role's listeners, worker and background tasks, as `axon-auth`'s
/// crate doc says ("What F6 wires at boot"). `pool` is migrated; `extra_tasks` join the worker's.
/// The providers are those this build compiled in: [`start`] passes [`default_registry`].
///
/// `crypto.keys` is parsed and the bootstrap check (`startup_admin_check`) runs for every role,
/// `worker` included: the spec asks for the check once at boot, with no role qualifier. Every
/// registered provider is then synced into the `providers` table, so the admin toggles and the
/// workers see the set this build carries.
///
/// # Errors
///
/// When `crypto.keys` is not valid, the bootstrap check refuses this deployment, the provider sync
/// fails, a TLS file or an address is unusable, or a service cannot start. What was started before
/// the failure is stopped. An identity provider that cannot be reached is not one of them: its
/// keys load in the background.
pub async fn start(
    config: ServerConfig,
    pool: PgPool,
    extra_tasks: Vec<TaskSpec>,
) -> anyhow::Result<Running> {
    let registry = default_registry(
        &config.settings.http,
        &config.settings.gateway,
        Arc::new(SystemClock),
    )?;
    start_with_registry(config, pool, Arc::new(registry), extra_tasks).await
}

/// The providers this build compiled in, registered over one HTTP client built from `http` and
/// `gateway`.
///
/// # Errors
///
/// When the provider HTTP client cannot be built or a provider cannot be registered.
pub(crate) fn default_registry(
    http: &HttpSettings,
    gateway: &GatewaySettings,
    clock: Arc<dyn Clock>,
) -> anyhow::Result<ProviderRegistry> {
    let mut registry = ProviderRegistry::new();
    #[cfg(any(feature = "provider-generic", feature = "provider-groq"))]
    let client = HttpClient::new(&http.to_provider_options(gateway))
        .context("cannot build the provider HTTP client")?;
    #[cfg(feature = "provider-generic")]
    axon_provider_generic::register_all(&mut registry, client.clone(), Arc::clone(&clock))
        .context("cannot register the generic providers")?;
    #[cfg(feature = "provider-groq")]
    registry
        .register(Arc::new(axon_provider_groq::GroqProvider::new(
            client, clock,
        )))
        .context("cannot register the groq provider")?;
    #[cfg(not(any(feature = "provider-generic", feature = "provider-groq")))]
    let _ = (http, gateway, clock);
    Ok(registry)
}

/// As [`start`], with `registry` as the providers this build compiled in: they are synced into
/// the `providers` table at startup and served by the admin provider routes.
///
/// # Errors
///
/// As [`start`].
pub async fn start_with_registry(
    config: ServerConfig,
    pool: PgPool,
    registry: Arc<ProviderRegistry>,
    extra_tasks: Vec<TaskSpec>,
) -> anyhow::Result<Running> {
    let ServerConfig {
        environment,
        settings,
        role,
    } = config;
    let keyring =
        Arc::new(Keyring::from_settings(&settings.crypto).context("crypto.keys is not valid")?);
    let settings = Arc::new(settings);
    startup_admin_check(&pool, &settings.auth, environment)
        .await
        .context("the bootstrap check refuses this deployment")?;
    let tls = settings
        .server
        .tls
        .enabled
        .then(|| tls_config(&settings.server.tls))
        .transpose()?;
    let ids: Arc<dyn IdGenerator> = Arc::new(SystemIdGenerator);
    let audit = Arc::new(AuditLog::new(Arc::clone(&ids)));
    let catalog = Arc::new(Catalog::compiled().context("the compiled model catalog is not valid")?);
    for id in settings.providers.keys() {
        if registry.get(id).is_none() {
            warn!(
                provider_id = %id,
                "providers.<id> names a provider this build does not register"
            );
        }
    }
    let parts = Parts {
        environment,
        pool: pool.clone(),
        clock: Arc::new(SystemClock),
        audit: Arc::clone(&audit),
        ids,
        keyring,
        registry,
        catalog,
        tls,
        settings: Arc::clone(&settings),
    };
    AdminProviders::new(pool.clone(), Arc::clone(&parts.registry), audit)
        .sync()
        .await
        .context("cannot sync the registered providers")?;
    parts
        .catalog
        .sync(&pool)
        .await
        .context("cannot sync the model catalog")?;
    // From here the guards of what is started drop with `running` when a step fails.
    let (lifecycle, failures) = Lifecycle::new();
    let mut running = Running {
        api_addr: None,
        worker_addr: None,
        shutdown_timeout: settings.server.shutdown_timeout,
        lifecycle,
        listeners: Vec::new(),
        worker: None,
        background: Vec::new(),
        changes: None,
        usage_writer: None,
        pool,
        failures,
    };
    if role.runs_api() {
        start_api(&mut running, &parts).await?;
    }
    if role.runs_worker() {
        start_worker(&mut running, &parts, extra_tasks).await?;
    }
    info!(
        role = %role,
        api = ?running.api_addr,
        worker = ?running.worker_addr,
        tls = settings.server.tls.enabled,
        "serving"
    );
    Ok(running)
}

/// The API role: authentication, the services, the router, the `LISTEN` task and the limiter pruning.
async fn start_api(running: &mut Running, parts: &Parts) -> anyhow::Result<()> {
    let settings = &parts.settings;
    let ctx = AuthContext {
        pool: parts.pool.clone(),
        clock: Arc::clone(&parts.clock),
        ids: Arc::clone(&parts.ids),
        audit: Arc::clone(&parts.audit),
        settings: Arc::new(settings.auth.clone()),
    };
    // One cache, for the authenticator and for the listener that evicts from it.
    let cache = Arc::new(PrincipalCache::new(
        settings.auth.principal_cache_ttl,
        Arc::clone(&parts.clock),
    ));

    let oidc = match settings.auth.mode {
        AuthMode::Oidc => {
            let config = VerifierConfig::from_settings(&settings.auth.oidc)
                .context("auth.oidc.issuer is not set")?;
            let http = HttpClient::new(&settings.http.to_options())
                .context("cannot build the HTTP client of the identity provider")?;
            let discovery = Arc::new(OidcDiscovery::new(http, &config.issuer));
            let verifier = Arc::new(OidcVerifier::new(
                config,
                discovery.clone(),
                Arc::clone(&parts.clock),
            ));
            // Nothing loads the keys on demand: until this task has, requests with an access
            // token answer 503 and `/ready` is not ready.
            let refresh = Arc::clone(&verifier);
            let every = settings.auth.oidc.jwks_refresh_interval;
            running
                .background
                .push(Task::spawn(async move { refresh.keep_fresh(every).await }));
            Some((verifier, discovery))
        }
        AuthMode::ApiKey => None,
    };

    let mut api_parts = ApiParts::start(
        Arc::clone(settings),
        parts.environment,
        ctx,
        Arc::clone(&cache),
        oidc,
        Arc::clone(&parts.keyring),
        Arc::clone(&parts.registry),
        Arc::clone(&parts.catalog),
    )
    .await
    .context("cannot start authentication")?;
    let changes = UserChanges::listen(&parts.pool)
        .await
        .context("cannot listen to user changes")?;
    let changes = spawn_listener(changes, cache);
    api_parts.listener = Some(changes.watch());
    running.changes = Some(changes);

    let api = axon_api::router(api_parts).context("cannot build the API router")?;
    running
        .background
        .push(Task::spawn(prune_limiters(api.limiters)));
    running.usage_writer = Some(api.usage_writer);

    let listener = Listener::serve(
        "API",
        api.router,
        settings.server.api_bind,
        parts.tls.clone(),
        &running.lifecycle,
    )?;
    running.api_addr = Some(listener.addr);
    running.listeners.push(listener);
    Ok(())
}

/// The worker role: its tasks, the loops and the health endpoints.
async fn start_worker(
    running: &mut Running,
    parts: &Parts,
    extra_tasks: Vec<TaskSpec>,
) -> anyhow::Result<()> {
    let settings = &parts.settings;
    let mut tasks = vec![
        audit_retention(
            parts.pool.clone(),
            Arc::clone(&parts.audit),
            Arc::clone(&parts.clock),
            settings.audit.retention,
            settings.worker.audit_retention,
        ),
        secrets_rewrap(
            parts.pool.clone(),
            Arc::clone(&parts.keyring),
            settings.worker.secrets_rewrap,
        ),
    ];
    tasks.extend(extra_tasks);

    let listener = Listener::serve(
        "worker",
        axon_api::worker_router(parts.pool.clone(), axon_api::READY_TTL),
        settings.server.worker_bind,
        parts.tls.clone(),
        &running.lifecycle,
    )?;
    running.worker_addr = Some(listener.addr);
    running.listeners.push(listener);

    let worker = Worker::new(parts.pool.clone(), tasks, WORKER_POLL);
    worker
        .register()
        .await
        .context("cannot register the periodic tasks")?;
    running.worker = Some(worker.spawn(running.lifecycle.stop.clone()));
    Ok(())
}

/// Once a minute, drops the clients the limiters no longer count.
async fn prune_limiters(limiters: RateLimiters) {
    let mut tick = interval(PRUNE_EVERY);
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    // The first tick is at once.
    tick.tick().await;
    loop {
        tick.tick().await;
        limiters.retain_recent();
    }
}

/// `axon serve`: loads the configuration from `vars`, starts logging, connects, migrates, runs the
/// role `AXON_ROLE` names until SIGTERM or Ctrl-C, and shuts down. A listener that fails ends it the
/// same way, with that error. A second signal during the shutdown stops waiting for it.
///
/// The warnings of the configuration and its settings, secrets redacted, are logged once.
///
/// # Errors
///
/// When the configuration or `AXON_ROLE` is invalid, logging cannot start, the database cannot be
/// reached or migrated, or the server cannot start, a listener fails, or a second signal cuts the
/// shutdown short.
pub async fn serve(vars: BTreeMap<String, String>) -> anyhow::Result<()> {
    let loaded = load(&vars, BuildProfile::current())?;
    let role = Role::from_vars(&vars)?;
    init_tracing(&loaded.settings.log)?;
    // After the subscriber, so that a panic is logged as an event and not printed with its payload.
    install_panic_hook();
    for warning in &loaded.warnings {
        warn!(%warning, "configuration warning");
    }
    info!(
        role = %role,
        environment = %loaded.environment,
        settings = %loaded.settings.redacted(),
        "starting"
    );

    let mut signals = Signals::install()?;
    let boot = async {
        let pool = connect(&loaded.settings.database)
            .await
            .context("cannot connect to the database")?;
        migrate(&pool)
            .await
            .context("cannot migrate the database")?;
        start(
            ServerConfig {
                environment: loaded.environment,
                settings: loaded.settings.clone(),
                role,
            },
            pool,
            Vec::new(),
        )
        .await
    };
    let mut running = tokio::select! {
        started = boot => started?,
        () = signals.recv() => {
            info!("stopped while starting");
            return Ok(());
        }
    };
    let failure = tokio::select! {
        () = signals.recv() => None,
        error = running.failure() => Some(error),
    };
    tokio::select! {
        () = running.shutdown() => {}
        () = signals.recv() => {
            warn!("a second signal; leaving without waiting for the shutdown");
            anyhow::bail!("the shutdown was cut short by a second signal");
        }
    }
    failure.map_or(Ok(()), Err)
}

/// The signals that stop the server, installed before the boot so that none is lost during it.
struct Signals {
    #[cfg(unix)]
    interrupt: tokio::signal::unix::Signal,
    #[cfg(unix)]
    terminate: tokio::signal::unix::Signal,
    #[cfg(windows)]
    ctrl_c: tokio::signal::windows::CtrlC,
}

impl Signals {
    #[cfg(unix)]
    fn install() -> anyhow::Result<Self> {
        use tokio::signal::unix::{SignalKind, signal};

        Ok(Self {
            interrupt: signal(SignalKind::interrupt()).context("cannot listen for SIGINT")?,
            terminate: signal(SignalKind::terminate()).context("cannot listen for SIGTERM")?,
        })
    }

    #[cfg(windows)]
    fn install() -> anyhow::Result<Self> {
        Ok(Self {
            ctrl_c: tokio::signal::windows::ctrl_c().context("cannot listen for Ctrl-C")?,
        })
    }

    /// Waits for SIGTERM or Ctrl-C.
    #[cfg(unix)]
    async fn recv(&mut self) {
        tokio::select! {
            _ = self.interrupt.recv() => {}
            _ = self.terminate.recv() => {}
        }
    }

    /// Waits for Ctrl-C.
    #[cfg(windows)]
    async fn recv(&mut self) {
        self.ctrl_c.recv().await;
    }
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::routing::get;
    use sqlx::postgres::PgPoolOptions;

    use super::*;

    /// A `Running` with nothing started and a pool that never connects.
    fn idle() -> Running {
        let (lifecycle, failures) = Lifecycle::new();
        Running {
            api_addr: None,
            worker_addr: None,
            shutdown_timeout: Duration::from_secs(1),
            lifecycle,
            listeners: Vec::new(),
            worker: None,
            background: Vec::new(),
            changes: None,
            usage_writer: None,
            pool: PgPoolOptions::new()
                .connect_lazy("postgres://nobody:none@127.0.0.1:1/none")
                .unwrap(),
            failures,
        }
    }

    /// A listener that ends on its own, before `shutdown`, is what `failure` returns: the process
    /// is not left serving with one of its ports gone.
    #[tokio::test]
    async fn failure_returns_a_listener_that_ended_before_the_shutdown() {
        let mut running = idle();
        let bind = SocketAddr::from(([127, 0, 0, 1], 0));
        let listener = Listener::serve(
            "API",
            Router::new().route("/", get(|| async { "ok" })),
            bind,
            None,
            &running.lifecycle,
        )
        .unwrap();
        running.listeners.push(listener);

        // Nothing has ended yet.
        let early = tokio::time::timeout(Duration::from_millis(100), running.failure()).await;
        assert!(early.is_err(), "a serving listener was reported");

        // The listener's task ends without the shutdown having been asked for.
        running.lifecycle.control.shutdown();
        let error = tokio::time::timeout(Duration::from_secs(5), running.failure())
            .await
            .unwrap();
        assert_eq!(
            error.to_string(),
            "the API listener ended before the shutdown"
        );

        // From here the shutdown is the plan, and it completes.
        running.shutdown().await;
    }
}
