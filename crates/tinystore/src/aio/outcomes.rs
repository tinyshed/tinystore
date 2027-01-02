//! How an awaited call of `once` or of `getOrCreate` comes to its outcome:
//! the shared decisions of [`crate::outcomes`], its waits on no thread. And
//! where its builds in the background run.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use super::oneshot::pending;
use super::run;
use crate::Result;
use crate::cancel::Captured;
use crate::outcomes::{self, Asking, End, Shelf, Step, Waiter};
use crate::pool::Pool;

/// A build in the background of what a caller was served an old answer of, as
/// the program's runtime runs it: `tokio::spawn(build)`.
pub type Build = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

/// What a program gives its builds in the background to: the library runs no
/// async runtime of its own, and a build's future may need the program's.
pub(super) type Spawn = Arc<dyn Fn(Build) + Send + Sync>;

/// One awaited call: what it asks, and what runs its steps.
pub(super) struct Call<S> {
    pub(super) shelf: S,
    pub(super) asking: Asking,
    pub(super) pool: Arc<Pool>,
    /// The tokens around the call that made it, which reach its reads.
    pub(super) tokens: Captured,
}

impl<S> Call<S>
where
    S: Shelf + Clone + Send + Sync + 'static,
    S::Answer: Send + 'static,
{
    /// What is kept for the call, as a point read finds it: none when it is
    /// to run or wait.
    pub(super) async fn kept(&self) -> Result<Option<Step<S>>> {
        let (shelf, asking) = (self.shelf.clone(), self.asking.clone());
        let read = move || outcomes::kept(&shelf, &asking);
        self.tokens.run(None, || run::point(&self.pool, self.what("a kept answer"), read)).await
    }

    /// What the call came to, never [`Step::Wait`], and whether it waited:
    /// its claim and its reads in the poll where a reader is idle, else on the
    /// pool, and a wait for another's run, or for its turn, on no thread.
    /// Dropped while it waits, the call leaves; a run it claimed lets its key
    /// go as it drops.
    pub(super) async fn settle(&self) -> Result<(Step<S>, bool)> {
        // polled inside the function of the key's own run, it is refused rather than wait for itself
        let asking = self.asking.here_now();
        let mut waited = false;
        loop {
            if let Some(step) = self.kept().await? {
                return Ok((step, waited));
            }
            let (asked, what) = (asking.clone(), self.what("a run under way"));
            let claim = move |shelf: &S| {
                // made here, since a claim refused a read where it is polled is made again on the pool
                let (answer, ended) = pending(what.clone());
                let waiter: Waiter<S::Path, S::Told> = Box::new(move |end| answer.send(Ok(end)));
                outcomes::claim(shelf, &asked, waiter).map(|step| (step, ended))
            };
            let shelf = self.shelf.clone();
            let (step, ended) = run::point(&self.pool, self.what("a claim"), move || claim(&shelf)).await?;
            let Step::Wait(_queued) = step else { return Ok((step, waited)) };
            waited = true;
            // a waiter the store dropped as it closed answers Closed
            let step = match ended.await? {
                End::Yours(mine) => {
                    let shelf = self.shelf.clone();
                    let confirm = move || outcomes::confirm(&shelf, mine);
                    run::blocking(&self.pool, None, self.what("a run whose turn came"), confirm).await?
                }
                End::Told(told) => Step::Told(told),
                End::Again => continue,
            };
            return Ok((step, waited));
        }
    }

    fn what(&self, verb: &str) -> String {
        format!("{}: {verb}", self.shelf.shown())
    }
}
