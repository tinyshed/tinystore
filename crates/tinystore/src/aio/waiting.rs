//! What comes as commits make it, as a [`Stream`] that waits on no thread: a
//! live query's changes, a log's entries and a table's changes. Each is read
//! and decoded on the store's pool, once the one before it was taken.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, ready};

use futures_core::Stream;

use super::run;
use crate::pool::Pool;
use crate::sql::{Source, Waker};
use crate::sync::lock;
use crate::{ErrorKind, Result};

/// How what a source gives becomes what the stream gives, several of them
/// where a page came.
type Decode<S, T> = Arc<dyn Fn(<S as Source>::Item) -> Result<Vec<T>> + Send + Sync>;

/// What was taken on the pool: the source back, and what it gave.
type Taking<S, T> = Pin<Box<dyn Future<Output = Result<(S, Option<Result<Vec<T>>>)>> + Send>>;

/// A source as a stream, which ends when the store closes.
pub(crate) struct Awaited<S: Source, T> {
    /// The source between two looks; none while one is under way on the pool,
    /// and once the stream ended.
    source: Option<S>,
    taking: Option<Taking<S, T>>,
    ready: VecDeque<T>,
    decode: Decode<S, T>,
    woken: Arc<Woken>,
    pool: Arc<Pool>,
    /// What an error calls it.
    what: &'static str,
}

/// What a commit wakes: the task that polled last.
struct Woken {
    /// There may be something to take.
    rung: AtomicBool,
    task: Mutex<Option<std::task::Waker>>,
}

impl Woken {
    fn ring(&self) {
        self.rung.store(true, Ordering::SeqCst);
        let task = lock(&self.task).clone();
        if let Some(task) = task {
            task.wake();
        }
    }
}

impl<S: Source + 'static, T: Send + 'static> Awaited<S, T> {
    pub(crate) fn on(
        pool: &Arc<Pool>,
        (source, what): (S, &'static str),
        decode: impl Fn(S::Item) -> Result<Vec<T>> + Send + Sync + 'static,
    ) -> Awaited<S, T> {
        Awaited {
            source: Some(source),
            taking: None,
            ready: VecDeque::new(),
            decode: Arc::new(decode),
            woken: Arc::new(Woken { rung: AtomicBool::new(true), task: Mutex::default() }),
            pool: Arc::clone(pool),
            what,
        }
    }

    fn take(&self, mut source: S) -> Taking<S, T> {
        let (decode, woken) = (Arc::clone(&self.decode), Arc::clone(&self.woken));
        let waker: Waker = Arc::new(move || woken.ring());
        Box::pin(run::read(&self.pool, self.what.to_owned(), move || {
            let taken = source.take(&waker).map(|taken| taken.and_then(|item| decode(item)));
            Ok((source, taken))
        }))
    }
}

// nothing in it is pinned in place: a source is moved to the pool and back
impl<S: Source, T> Unpin for Awaited<S, T> {}

impl<S: Source + 'static, T: Send + 'static> Stream for Awaited<S, T> {
    type Item = Result<T>;

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let stream = self.get_mut();
        // kept before anything is looked for: a commit between the two wakes this task
        *lock(&stream.woken.task) = Some(context.waker().clone());
        loop {
            if let Some(ready) = stream.ready.pop_front() {
                return Poll::Ready(Some(Ok(ready)));
            }
            if let Some(taking) = &mut stream.taking {
                let taken = ready!(taking.as_mut().poll(context));
                stream.taking = None;
                let failed = match taken {
                    Ok((source, None)) => {
                        stream.source = Some(source);
                        continue;
                    }
                    Ok((source, Some(Ok(items)))) => {
                        stream.source = Some(source);
                        stream.ready = items.into();
                        stream.woken.rung.store(true, Ordering::SeqCst);
                        continue;
                    }
                    Ok((_, Some(Err(error)))) | Err(error) => error,
                };
                let ended = failed.kind() == ErrorKind::Closed;
                return Poll::Ready((!ended).then_some(Err(failed)));
            }
            if stream.source.is_some() && !stream.woken.rung.swap(false, Ordering::SeqCst) {
                return Poll::Pending;
            }
            let Some(source) = stream.source.take() else { return Poll::Ready(None) };
            stream.taking = Some(stream.take(source));
        }
    }
}
