//! The worker: one polling loop for each periodic task. The schedule is the `worker_tasks` table,
//! which every worker shares, so each interval runs once however many workers there are.

use std::error::Error;
use std::fmt::{self, Display};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axon_data::DataError;
use axon_data::worker_tasks::{self, TaskOutcome};
use sqlx::PgPool;
use tokio::task::JoinHandle;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

/// What a tick returns: the counts it reports, or why it failed.
pub type TaskFuture = Pin<Box<dyn Future<Output = anyhow::Result<TaskReport>> + Send>>;

/// A periodic task: a name, an interval and an async function.
#[derive(Clone)]
pub struct TaskSpec {
    /// The key of its `worker_tasks` row, and what its log lines say.
    pub name: &'static str,
    /// How long after a claim the next one can succeed.
    pub interval: Duration,
    /// Starts a tick. A tick must be async work, in practice database work: tokio aborts a task
    /// only at an `.await`, so a tick that never yields (a busy loop) cannot be aborted, and a
    /// shutdown past its deadline would leave it running.
    pub run: Arc<dyn Fn() -> TaskFuture + Send + Sync>,
}

/// What a tick did, for the log line: named counts, never content.
#[derive(Debug, Default)]
pub struct TaskReport {
    pub counts: Vec<(&'static str, u64)>,
}

/// The workers' loops: one for each task.
pub struct Worker {
    pool: PgPool,
    tasks: Vec<TaskSpec>,
    poll_every: Duration,
}

impl Worker {
    /// A worker that tries to claim each of `tasks` every `poll_every`.
    #[must_use]
    pub fn new(pool: PgPool, tasks: Vec<TaskSpec>, poll_every: Duration) -> Self {
        Self {
            pool,
            tasks,
            poll_every,
        }
    }

    /// Adds a row for each task that has none, due at once.
    ///
    /// # Errors
    ///
    /// [`DataError::Query`] when the database refuses.
    pub async fn register(&self) -> Result<(), DataError> {
        let mut connection = self.pool.acquire().await?;
        for task in &self.tasks {
            worker_tasks::register(&mut connection, task.name).await?;
        }
        Ok(())
    }

    /// Starts the loops. They run until `stop` is cancelled, and each finishes its running tick
    /// first. A loop's `claim` is not raced against `stop`: a database that is down can delay its
    /// exit by the pool's acquire timeout, so the caller bounds the wait with a deadline and then
    /// drops or aborts the handle.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the caller hands over the token that stops the loops, as it does to other tasks"
    )]
    pub fn spawn(self, stop: CancellationToken) -> WorkerHandle {
        let loops = self
            .tasks
            .into_iter()
            .map(|task| {
                LoopGuard(tokio::spawn(run_loop(
                    self.pool.clone(),
                    task,
                    self.poll_every,
                    stop.clone(),
                )))
            })
            .collect();
        WorkerHandle { loops }
    }
}

/// The running loops of a [`Worker`]. Dropping the handle, or a [`join`](Self::join) future that
/// has not finished, aborts the loops that still run and the ticks they are running, so a shutdown
/// that gives up at its deadline leaves nothing behind.
#[must_use]
pub struct WorkerHandle {
    loops: Vec<LoopGuard>,
}

impl WorkerHandle {
    /// Waits until every loop has ended, each after its running tick.
    ///
    /// A loop's `claim` is not raced against the stop token, so a database that is down can delay
    /// the loop's exit by the pool's acquire timeout. Bound the wait with a deadline: dropping this
    /// future (a timeout does) aborts what still runs.
    pub async fn join(self) {
        for mut guard in self.loops {
            if let Err(error) = (&mut guard.0).await {
                warn!(
                    panicked = error.is_panic(),
                    "a worker loop ended abnormally"
                );
            }
        }
    }

    /// Whether every loop still runs.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.loops.iter().all(|guard| !guard.0.is_finished())
    }

    /// Aborts the loops and the ticks they run, for a shutdown past its deadline.
    pub fn abort(self) {
        drop(self);
    }
}

/// Aborts its loop when dropped, which aborts the loop's running tick in turn ([`Tick`]). A loop
/// that has already ended is not affected.
struct LoopGuard(JoinHandle<()>);

impl Drop for LoopGuard {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Aborts the tick when dropped, so that aborting its loop does not leave it running alone.
struct Tick(JoinHandle<anyhow::Result<TaskReport>>);

impl Drop for Tick {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn run_loop(pool: PgPool, task: TaskSpec, poll_every: Duration, stop: CancellationToken) {
    while !stop.is_cancelled() {
        run_if_due(&pool, &task).await;
        tokio::select! {
            () = stop.cancelled() => {}
            () = sleep(poll_every) => {}
        }
    }
}

/// Claims the task and, when this worker got the claim, runs a tick and records how it ended. A
/// database that fails is logged and left for the next poll.
async fn run_if_due(pool: &PgPool, task: &TaskSpec) {
    match claim(pool, task).await {
        Ok(true) => {}
        Ok(false) => return,
        Err(error) => {
            warn!(task = task.name, error = %chain(&error), "cannot claim the task");
            return;
        }
    }

    info!(task = task.name, "task started");
    let started = Instant::now();
    let (outcome, counts) = tick(task).await;
    let duration = started.elapsed();

    if let Err(error) = finish(pool, task, outcome).await {
        warn!(task = task.name, error = %chain(&error), "cannot record how the task ended");
    }
    let outcome = match outcome {
        TaskOutcome::Succeeded => "succeeded",
        TaskOutcome::Failed => "failed",
    };
    info!(
        task = task.name,
        duration_ms = duration.as_millis(),
        outcome,
        counts = %Counts(&counts),
        "task ended"
    );
}

async fn claim(pool: &PgPool, task: &TaskSpec) -> Result<bool, DataError> {
    let mut connection = pool.acquire().await?;
    let row = worker_tasks::claim(&mut connection, task.name, task.interval).await?;
    Ok(row.is_some())
}

async fn finish(pool: &PgPool, task: &TaskSpec, outcome: TaskOutcome) -> Result<(), DataError> {
    let mut connection = pool.acquire().await?;
    worker_tasks::finish(&mut connection, task.name, outcome).await
}

/// Runs one tick in a task of its own, so that a panic ends it as a failure and nothing more.
async fn tick(task: &TaskSpec) -> (TaskOutcome, Vec<(&'static str, u64)>) {
    let run = Arc::clone(&task.run);
    let mut running = Tick(tokio::spawn(async move { run().await }));
    match (&mut running.0).await {
        Ok(Ok(report)) => (TaskOutcome::Succeeded, report.counts),
        Ok(Err(error)) => {
            warn!(task = task.name, error = %format!("{error:#}"), "the task failed");
            (TaskOutcome::Failed, Vec::new())
        }
        // The payload of a panic is not logged: it is free text.
        Err(error) => {
            warn!(
                task = task.name,
                panicked = error.is_panic(),
                "the task did not finish"
            );
            (TaskOutcome::Failed, Vec::new())
        }
    }
}

/// The counts of a tick as `name=count` pairs.
struct Counts<'a>(&'a [(&'static str, u64)]);

impl Display for Counts<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("none");
        }
        for (index, (name, count)) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(" ")?;
            }
            write!(f, "{name}={count}")?;
        }
        Ok(())
    }
}

/// An error and its sources, on one line.
fn chain(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}
