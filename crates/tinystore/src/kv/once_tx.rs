//! A run of once inside a transaction of its file: the answer commits with
//! the rows its function wrote, or neither does. The transaction holds the
//! file's writer, so another transaction that runs the key begins after this
//! one ended, and finds its answer. A run of the key outside a transaction
//! waits for this one to end: the key is held until the commit, not only while
//! the function runs.

use std::fmt;
use std::sync::Arc;

use super::asked::{Asked, Handed, Kept};
use super::bucket::{Core, Put, WriteOptions};
use super::engine::Kv;
use super::once::{Fetched, Once, OnceCall, made};
use super::path::Key;
use super::tx::call_on_key;
use super::value::{Raw, Value};
use crate::outcomes::{Asking, Shelf};
use crate::transaction::sealed::Sealed;
use crate::{Error, ErrorKind, Result, Transaction, TxHandle};

impl<V> Sealed for Once<V> {}

impl<V: Value> TxHandle for Once<V> {
    type InTx<'h>
        = TxOnce<'h, V>
    where
        Self: 'h;

    fn in_tx<'h>(&'h self, tx: &'h Transaction<'h>) -> TxOnce<'h, V> {
        TxOnce { once: self, tx }
    }
}

/// Once's calls inside a transaction of the file its answers are kept in.
pub struct TxOnce<'a, V> {
    once: &'a Once<V>,
    tx: &'a Transaction<'a>,
}

impl<'a, V: Value> TxOnce<'a, V> {
    /// The answer kept under `key`, or `work`'s, which commits with what the
    /// transaction writes or not at all. `work` writes through the same
    /// transaction. Its error keeps nothing, and is the transaction's unless
    /// the program catches it. An answer that cannot be kept fails the run,
    /// since its rows would commit without it.
    ///
    /// A run of the key under way outside a transaction is a `Conflict`: it
    /// may need the writer this transaction holds.
    pub fn run<E: From<Error>>(&self, key: impl Key, work: impl FnOnce() -> Result<V, E>) -> Result<V, E> {
        self.key(key).run(work)
    }

    /// A call on `key` with what it asks beside its function:
    /// `tx.with(&answers).key(&request).input(&body).run(|| …)`.
    pub fn key(&self, key: impl Key) -> OnceCall<'a, V> {
        OnceCall::new(self.once, Some(self.tx), key.text().into_owned())
    }

    /// The answer kept under `key`, as the transaction sees it.
    pub fn get(&self, key: impl Key) -> Result<Option<V>> {
        let asked = self.once.asked(&key.text(), None);
        let found = kept_in(self.tx, &asked)?;
        found.map(|kept| self.once.fetched(&asked, &kept)).transpose().map(|found| found.map(|found| found.value))
    }

    /// Forgets the answer kept under `key`, once the transaction commits; says
    /// whether there was one.
    pub fn delete(&self, key: impl Key) -> Result<bool> {
        delete_in(self.tx, &self.once.answers, &key.text())
    }
}

impl<V> fmt::Debug for TxOnce<'_, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TxOnce({:?})", self.once)
    }
}

pub(super) fn run<V: Value, E: From<Error>>(
    tx: &Transaction<'_>,
    once: &Once<V>,
    asked: &Asked,
    work: impl FnOnce() -> Result<V, E>,
) -> Result<Fetched<V>, E> {
    if let Some(kept) = claim_in(tx, asked)? {
        return Ok(once.fetched(asked, &kept)?);
    }
    let answer = match work() {
        Ok(answer) => answer,
        Err(error) => {
            keep_in(tx, asked, None)?;
            return Err(error);
        }
    };
    keep_in(tx, asked, Some(once.answers.encode(&asked.key, &answer)?))?;
    Ok(made(answer))
}

/// The answer the transaction sees under the call's key; none when the run is
/// the call's, which then holds the key until the transaction ends.
pub(crate) fn claim_in(tx: &Transaction<'_>, asked: &Asked) -> Result<Option<Kept>> {
    if let Some(kept) = kept_in(tx, asked)? {
        asked.refuse_another(kept.input)?;
        return Ok(Some(kept));
    }
    let (kv, key) = (&asked.answers.scope.kv, asked.key()?);
    let Some(mine) = asked.runs().claim_free(key.clone(), &Asking::here(asked.input), asked.now()) else {
        let refused = if kv.is_run_in_tx(&key) {
            crate::reasons::ONCE_NESTED_RUN.error("a run of a key inside its own run would wait for itself")
        } else {
            Error::new(
                ErrorKind::Conflict,
                "a run of the key under way outside this transaction, which cannot wait for it",
            )
        };
        return Err(refused.within(asked.shown()));
    };
    hold_until_end(tx, kv, asked.handed(mine, None));
    Ok(None)
}

/// Keeps what the call's run answered in the transaction, or nothing when its
/// function failed: then its key goes, so that the transaction may run it
/// again.
pub(crate) fn keep_in(tx: &Transaction<'_>, asked: &Asked, answer: Option<Raw>) -> Result<()> {
    let (kv, key) = (&asked.answers.scope.kv, asked.key()?);
    let Some(handed) = kv.take_run_in_tx(&key) else {
        return Err(Error::invalid("no run of the key this transaction claimed").within(asked.shown()));
    };
    let Some(raw) = answer else {
        handed.failed();
        return Ok(());
    };
    let (_, put) = asked.answers.put_work(&asked.key, handed.row(raw), WriteOptions::default(), Put::Always)?;
    call_on_key(tx, &asked.answers.scope, &asked.key, put)?;
    hold_until_end(tx, kv, handed);
    Ok(())
}

pub(crate) fn delete_in(tx: &Transaction<'_>, answers: &Core, key: &str) -> Result<bool> {
    call_on_key(tx, &answers.scope, key, answers.remove_work(key, WriteOptions::default())?)
}

pub(crate) fn kept_in(tx: &Transaction<'_>, asked: &Asked) -> Result<Option<Kept>> {
    let answers = &asked.answers;
    let cell = call_on_key(tx, &answers.scope, &asked.key, |sql, _| answers.read_cell_in(sql, &asked.key))?;
    cell.map(|cell| asked.kept_of(cell)).transpose()
}

/// Holds the run's key until the transaction ended, so that a run outside one
/// reads the answer once its commit is there to read.
fn hold_until_end(tx: &Transaction<'_>, kv: &Arc<Kv>, handed: Handed) {
    if kv.run_in_tx(handed) {
        let kv = Arc::clone(kv);
        tx.after(move |_| kv.end_runs_in_tx());
    }
}

#[cfg(test)]
#[path = "once_tx_tests.rs"]
mod tests;
