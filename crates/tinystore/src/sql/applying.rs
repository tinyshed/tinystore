//! A database's migrations as they are applied: each timed, one that says it
//! is additive held to it, and one that takes long saying so in the log, so
//! that a slow migration does not look like a program that hangs.

use std::sync::{Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::additive;
use crate::Result;
use crate::sqlite::{Migration, Tx, run_whole};
use crate::sync::lock;

/// How long what holds a database's writer runs before the log says so, and
/// how often after.
const SAID_EVERY: Duration = Duration::from_secs(5);

/// A migration an open applied, and how long its statements ran, the commit
/// it shares with the others left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    pub name: String,
    pub took: Duration,
}

/// The migrations of one open as they are applied.
pub(crate) struct Applying {
    /// The database as the log names it: `sql app`.
    database: String,
    said_every: Duration,
    applied: Mutex<Vec<Applied>>,
}

impl Applying {
    pub(crate) fn of(database: &str) -> Applying {
        Applying { database: database.to_owned(), said_every: SAID_EVERY, applied: Mutex::default() }
    }

    /// Runs a step's statements, and says whether it is marked additive and
    /// is.
    pub(crate) fn run(&self, tx: &Tx<'_>, step: &Migration) -> Result<bool> {
        let began = Instant::now();
        let additive = self.telling(&format!("applying {}", step.name), || {
            if additive::is_marked(&step.sql) { additive::apply(tx, step).map(|()| true) } else { run_whole(tx, step) }
        })?;
        lock(&self.applied).push(Applied { name: step.name.to_string(), took: began.elapsed() });
        Ok(additive)
    }

    pub(crate) fn into_applied(self) -> Vec<Applied> {
        self.applied.into_inner().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `work`, which holds the database's writer, and says in the log
    /// now and then that it does still, on a thread that ends with it.
    pub(crate) fn telling<T>(&self, doing: &str, work: impl FnOnce() -> T) -> T {
        let (over, began) = (Over::default(), Instant::now());
        // a subscriber of this thread alone hears it too
        let heard_by = tracing::dispatcher::get_default(Clone::clone);
        thread::scope(|scope| {
            let _ends = Ends(&over);
            let say = || {
                tracing::dispatcher::with_default(&heard_by, || {
                    while !over.within(self.said_every) {
                        let (database, so_far) = (&self.database, began.elapsed().as_secs_f64());
                        tracing::warn!(
                            target: "tinystore",
                            "{database}: {doing}, {so_far:.0} s so far: nothing else writes the database meanwhile"
                        );
                    }
                });
            };
            // without the thread the work goes on, and only says nothing
            let _ = thread::Builder::new().name("tinystore-migration".to_owned()).spawn_scoped(scope, say);
            work()
        })
    }
}

/// Whether the work ended, for the thread that tells of it.
#[derive(Default)]
struct Over(Mutex<bool>, Condvar);

impl Over {
    /// Waits for the end up to `most`; says whether it came.
    fn within(&self, most: Duration) -> bool {
        let over = lock(&self.0);
        let (over, _) = self.1.wait_timeout_while(over, most, |over| !*over).unwrap_or_else(PoisonError::into_inner);
        *over
    }
}

/// Ends the telling as the work does, a panic's unwinding included.
struct Ends<'o>(&'o Over);

impl Drop for Ends<'_> {
    fn drop(&mut self) {
        *lock(&self.0.0) = true;
        self.0.1.notify_all();
    }
}

#[cfg(all(test, feature = "console"))]
mod tests {
    use super::super::heard::hearing;
    use super::*;

    // contract: SQL-97
    #[test]
    fn what_takes_long_says_so_now_and_then_and_what_does_not_says_nothing() {
        let applying = Applying { said_every: Duration::from_millis(40), ..Applying::of("sql app") };
        let ((), heard) = hearing(|heard| {
            assert_eq!(Applying::of("sql app").telling("applying 0001_quick.sql", || 7), 7);
            applying.telling("applying 0002_slow.sql", || {
                let began = Instant::now();
                while heard.so_far().len() < 2 && began.elapsed() < Duration::from_secs(10) {
                    thread::sleep(Duration::from_millis(5));
                }
            });
        });
        assert!(heard.iter().all(|said| said.starts_with("sql app: applying 0002_slow.sql, ")), "{heard:?}");
        assert!(heard.len() >= 2, "{heard:?}");
    }
}
