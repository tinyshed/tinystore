//! An awaited `get_or_create`: the blocking one's decisions, its function a
//! future polled inside the call's, and every step that writes or waits on no
//! thread of the program's.

use std::fmt;
use std::future::{Future, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Instant;

use super::StoredFile;
use crate::aio::oneshot::{Pending, pending};
use crate::aio::outcomes::{Call, Spawn};
use crate::aio::run;
use crate::blobs::{Asked, Fill, Filling, Outcome, failure_of, panicked};
use crate::cancel::{self, Given};
use crate::outcomes::{Shelf, Step};
use crate::pool::Pool;
use crate::sync::lock;
use crate::timer::Set;
use crate::{Error, ErrorKind, Result};

type Answered<E> = std::result::Result<StoredFile, E>;

/// A call as it is made: what function it is made in, and the tokens around
/// it, are this thread's.
pub(super) fn called(asked: Asked, pool: &Arc<Pool>) -> Call<Asked> {
    let asking = asked.asking();
    Call { shelf: asked, asking, pool: Arc::clone(pool), tokens: cancel::captured() }
}

/// The file at the call's path, or the one `work` makes: its wait on no
/// thread, `work`'s future polled here, and its write on the pool. An old file
/// served with a run `behind` it hands that run and `work` on.
pub(super) async fn get_or_create<T, E, W, F>(
    call: Call<Asked>,
    mut work: W,
    behind: impl FnOnce(Filling, W) + Send,
) -> Answered<E>
where
    T: Into<Fill> + Send,
    E: From<Error> + fmt::Display + Send + 'static,
    W: FnMut() -> F + Send,
    F: Future<Output = std::result::Result<T, E>> + Send,
{
    let of_ours = |file| StoredFile::new(file, Arc::clone(&call.pool));
    let mut outcome = Outcome::Hit;
    let answered = loop {
        let mine = match call.settle().await {
            Err(error) => break Err(E::from(error)),
            Ok((step, waited)) => {
                outcome = outcome.max(if waited { Outcome::Wait } else { Outcome::Hit });
                match step {
                    Step::Kept(file) => break Ok(of_ours(file)),
                    Step::Told(ending) => break call.shelf.told(&ending).map(of_ours).map_err(E::from),
                    Step::Yours(mine) => mine,
                    Step::Old(file, mine) => {
                        outcome = Outcome::Stale;
                        if let Some(mine) = mine {
                            behind(call.shelf.filling(mine), work);
                        }
                        break Ok(of_ours(file));
                    }
                    Step::Wait(_) => continue,
                }
            }
        };
        outcome = Outcome::Run;
        let filling = call.shelf.filling(mine);
        let fill = match polled(&filling, work()).await {
            Some(Ok(fill)) => fill.into(),
            // the run goes back unfinished, and the calls that wait look again
            None => break Err(E::from(stopped(&filling))),
            Some(Err(error)) => {
                let failure = failure_of(&error);
                let _ = fail(&call.pool, filling, failure).await;
                break Err(error);
            }
        };
        match finish(&call.pool, filling, fill).await {
            Ok(Some(given)) => break Ok(of_ours(given)),
            Ok(None) => {}
            Err(error) => break Err(E::from(error)),
        }
    };
    if answered.is_err() {
        outcome = Outcome::Failed;
    }
    outcome.count(&call.shelf.files);
    answered
}

/// The function's future, polled as the run's own; none when it was told to
/// stop, its time over or its store closing, and is dropped where it stood.
async fn polled<F: Future>(filling: &Filling, function: F) -> Option<F::Output> {
    let mut function = pin!(function);
    let mut told = pin!(Told::of(filling));
    poll_fn(|context| match filling.inside(|| function.as_mut().poll(context)) {
        Poll::Ready(output) => Poll::Ready(Some(output)),
        Poll::Pending => told.as_mut().poll(context).map(|()| None),
    })
    .await
}

/// What a caller is answered whose function was told to stop.
fn stopped(filling: &Filling) -> Error {
    let why = "the function that makes the file was stopped: its timeout passed, or the store closed";
    Error::new(ErrorKind::Cancelled, why).within(filling.asked().shown())
}

/// Wakes a build's task as its function is told to stop.
struct Told {
    stopped: Pending<()>,
    alarm: Option<Set>,
    _given: Given,
}

impl Told {
    fn of(filling: &Filling) -> Told {
        let (tell, stopped) = pending("a build's stop");
        let tell = Mutex::new(Some(tell));
        let stop = filling.stop();
        let given = stop.when_cancelled(move || {
            if let Some(tell) = lock(&tell).take() {
                tell.send(Ok(()));
            }
        });
        // the token's own timeout wakes nobody, so the store's timer cancels it
        let alarm = filling.asked().files.blobs.store().ok().map(|store| {
            let (at, token) = (Instant::now() + filling.asked().timeout(), stop.clone());
            store.timer().at(at, move |_| token.cancel())
        });
        Told { stopped, alarm, _given: given }
    }
}

impl Future for Told {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        Pin::new(&mut self.stopped).poll(context).map(drop)
    }
}

impl Drop for Told {
    fn drop(&mut self) {
        if let Some(alarm) = self.alarm.take() {
            alarm.cancel();
        }
    }
}

/// Writes what the run's function gave on the pool, where a reader's bytes
/// and a file's are read; a failure is every waiting call's too. Once polled
/// the write runs to its end, and the run ends after it.
async fn finish(pool: &Arc<Pool>, filling: Filling, fill: Fill) -> Result<Option<crate::blobs::StoredFile>> {
    let what = format!("{}: a getOrCreate's write", filling.asked().shown());
    run::blocking(pool, None, what, move || filling.finish(fill)).await
}

/// Ends the run with its failure on the pool, which may keep it.
async fn fail(pool: &Arc<Pool>, mut filling: Filling, failure: Error) -> Result<()> {
    let shown = filling.asked().shown();
    let failure = failure.within(&shown);
    run::blocking(pool, None, format!("{shown}: a getOrCreate's failure"), move || {
        filling.fail(failure);
        Ok(())
    })
    .await
}

/// Gives `spawn` the build that makes the file after an old one served: its
/// failure is no caller's, and keeps the old file. Dropped before its end, it
/// writes nothing and lets the path go.
pub(super) fn make_behind<T, E, W, F>(pool: &Arc<Pool>, spawn: &Spawn, filling: Filling, mut work: W)
where
    T: Into<Fill> + Send + 'static,
    E: fmt::Display + Send + 'static,
    W: FnMut() -> F + Send + 'static,
    F: Future<Output = std::result::Result<T, E>> + Send + 'static,
{
    let pool = Arc::clone(pool);
    spawn(Box::pin(async move {
        let files = filling.asked().files.clone();
        let made = {
            let mut function = pin!(polled(&filling, async { work().await }));
            poll_fn(|context| {
                let polled = catch_unwind(AssertUnwindSafe(|| function.as_mut().poll(context)));
                polled.map_or_else(|panic| Poll::Ready(Err(panic)), |polled| polled.map(Ok))
            })
            .await
        };
        let ended = match made {
            Ok(Some(Ok(fill))) => finish(&pool, filling, fill.into()).await.map(drop).is_ok(),
            Ok(None) => false,
            Ok(Some(Err(error))) => {
                let _ = fail(&pool, filling, failure_of(&error)).await;
                false
            }
            // it failed as a blocking build's panic does, before it goes on to the runtime that polls it
            Err(panic) => {
                let _ = fail(&pool, filling, panicked()).await;
                Outcome::Failed.count(&files);
                resume_unwind(panic)
            }
        };
        (if ended { Outcome::Run } else { Outcome::Failed }).count(&files);
    }));
}

#[cfg(test)]
#[path = "filling_tests.rs"]
mod tests;
