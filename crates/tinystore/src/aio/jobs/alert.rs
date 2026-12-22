use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use super::queue::Queue;
use super::run::Run;
use super::worker::Worker;
use crate::Result;
use crate::jobs::{self, AlertStatus, Notice, Outcome, Watched};
use crate::pool::Pool;

/// An alert being opened, as [`jobs::AlertBuilder`]: its name, when it is
/// checked, how long its condition holds before it fires and the queue it
/// tells.
#[must_use = "an alert opens with work() or open()"]
pub struct AlertBuilder {
    builder: jobs::AlertBuilder,
    pool: Arc<Pool>,
}

impl fmt::Debug for AlertBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.builder, f)
    }
}

impl AlertBuilder {
    pub(super) fn new(builder: jobs::AlertBuilder, pool: Arc<Pool>) -> Self {
        AlertBuilder { builder, pool }
    }

    fn with(self, option: impl FnOnce(jobs::AlertBuilder) -> jobs::AlertBuilder) -> Self {
        AlertBuilder { builder: option(self.builder), pool: self.pool }
    }

    /// Checks every `span`.
    pub fn every(self, span: Duration) -> Self {
        self.with(|builder| builder.every(span))
    }

    /// Checks by a five-field cron expression on the wall clock of `zone`.
    pub fn cron(self, expr: &str, zone: &str) -> Self {
        self.with(|builder| builder.cron(expr, zone))
    }

    /// How long the condition holds before the alert fires, as
    /// [`jobs::AlertBuilder::held_for`] says.
    pub fn held_for(self, lasting: Duration) -> Self {
        self.with(|builder| builder.held_for(lasting))
    }

    /// The queue its notices go to, as [`jobs::AlertBuilder::notify`] says.
    pub fn notify(self, queue: &Queue<Notice>) -> Self {
        self.with(|builder| builder.notify(&queue.queue))
    }

    /// Tries a check gets before it is left for the next, the first counted: 10.
    pub fn attempts(self, attempts: u32) -> Self {
        self.with(|builder| builder.attempts(attempts))
    }

    pub fn backoff(self, initial: Duration, max: Duration) -> Self {
        self.with(|builder| builder.backoff(initial, max))
    }

    pub fn timeout(self, timeout: Duration) -> Self {
        self.with(|builder| builder.timeout(timeout))
    }

    /// Opens the alert without checking it, a plain call made once at start,
    /// as [`jobs::AlertBuilder::open`].
    pub fn open(self) -> Result<Alert> {
        Ok(Alert::of(self.builder.open()?, self.pool))
    }

    /// Opens the alert and gives the worker that runs `check` at each of its
    /// times, which the program spawns, as [`Alert::work`]'s.
    pub fn work<F, W, E>(self, check: F) -> Result<Worker>
    where
        F: Fn(Run) -> W + Send + Sync + 'static,
        W: Future<Output = std::result::Result<bool, E>> + Send + 'static,
        E: fmt::Display + 'static,
    {
        Ok(self.open()?.work(check))
    }
}

/// A condition the program checks, as [`jobs::Alert`]. It holds no worker:
/// the program spawns the one [`Alert::work`] gives.
pub struct Alert {
    alert: jobs::Alert,
    queue: Queue<Watched>,
}

impl From<jobs::Alert> for Alert {
    /// The same alert, its calls awaited, with the worker it was opened with,
    /// if any, still running.
    fn from(alert: jobs::Alert) -> Alert {
        let pool = super::pool_of(alert.queue());
        Alert::of(alert, pool)
    }
}

impl Alert {
    fn of(alert: jobs::Alert, pool: Arc<Pool>) -> Alert {
        let queue = Queue { queue: alert.queue().clone(), pool };
        Alert { alert, queue }
    }

    /// The same alert, for its blocking calls.
    pub fn blocking(&self) -> &jobs::Alert {
        &self.alert
    }

    fn name(&self) -> &str {
        &self.queue.queue.state.name
    }

    /// Where the alert stands, read on the store's pool; none once a cancel
    /// took it.
    pub fn get(&self) -> impl Future<Output = Result<Option<AlertStatus>>> + Send + 'static {
        let queue = self.queue.queue.clone();
        crate::aio::run::read(&self.queue.pool, format!("{queue:?}: a get"), move || jobs::status_of(&queue))
    }

    /// The worker that runs `check` at each time, whether the condition holds
    /// now: it starts at its first poll, as a schedule's does.
    pub fn work<F, W, E>(&self, check: F) -> Worker
    where
        F: Fn(Run) -> W + Send + Sync + 'static,
        W: Future<Output = std::result::Result<bool, E>> + Send + 'static,
        E: fmt::Display + 'static,
    {
        self.queue.work(answering(check))
    }

    /// Checks the condition if a check is due, as [`Queue::run_due`] runs
    /// what is due.
    pub fn run_due<F, W, E>(&self, check: F) -> impl Future<Output = Result<usize>> + Send + 'static
    where
        F: Fn(Run) -> W + Send + Sync + 'static,
        W: Future<Output = std::result::Result<bool, E>> + Send + 'static,
        E: fmt::Display + 'static,
    {
        self.queue.run_due(answering(check))
    }

    /// Checks once as soon as a worker is free, its later times as they were.
    pub fn run_now(&self) -> impl Future<Output = Result<()>> + Send + 'static {
        super::schedule::run_now(&self.queue)
    }

    /// Forgets the alert and where it stood, until the program opens it again.
    pub fn cancel(&self) -> impl Future<Output = Result<bool>> + Send + 'static {
        self.queue.cancel(self.name())
    }
}

/// A check as the handler of an alert's runs.
fn answering<F, W, E>(
    check: F,
) -> impl Fn(Watched, Run) -> std::pin::Pin<Box<dyn Future<Output = std::result::Result<Outcome, E>> + Send>>
+ Send
+ Sync
+ 'static
where
    F: Fn(Run) -> W + Send + Sync + 'static,
    W: Future<Output = std::result::Result<bool, E>> + Send + 'static,
    E: fmt::Display + 'static,
{
    move |_, run| {
        let checking = check(run);
        Box::pin(async move { checking.await.map(Outcome::checked) })
    }
}

impl fmt::Debug for Alert {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.alert, f)
    }
}
