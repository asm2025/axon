//! What the tests of several areas share.

use std::io;
use std::sync::{Arc, Mutex};

use axon_data::worker_tasks::{self, TaskOutcome};
use sqlx::PgPool;
use tracing::Level;

/// A `tracing` writer into memory.
#[derive(Clone, Default)]
pub struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Buffer {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl io::Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Installs a subscriber at `TRACE` for the current thread, until the guard drops. Spawned tasks
/// are seen only on a current-thread runtime.
pub fn capture() -> (Buffer, tracing::subscriber::DefaultGuard) {
    let buffer = Buffer::default();
    let writer = buffer.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    (buffer, tracing::subscriber::set_default(subscriber))
}

/// How the last run of the task `name` ended, when one has.
pub async fn last_outcome(pool: &PgPool, name: &str) -> Option<TaskOutcome> {
    let mut connection = pool.acquire().await.unwrap();
    worker_tasks::get(&mut connection, name)
        .await
        .unwrap()
        .and_then(|row| row.last_outcome)
}
