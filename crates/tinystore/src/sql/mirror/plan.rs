//! What a mirror's call writes: the list beside what the table holds made
//! into a plan, the plan told as the call's answer, and its statements run.

use std::collections::{HashMap, HashSet};

use super::list::{Compared, Found, Guard, Listed, Mode, Part, Shape, by_key, quoted, same};
use super::tag::{self, Fate, Tagger};
use crate::sql::run::{self, Writer};
use crate::sql::statement::Sql;
use crate::sql::values::Value;
use crate::{Error, Result};

/// A given row whose key is held: its place in the list, its held row's, and
/// the given columns that differ.
pub(super) struct Apart {
    at: usize,
    kept_at: usize,
    columns: Vec<usize>,
}

/// What a call writes, each row by its place in the list or among the held.
#[derive(Default)]
pub(crate) struct Plan {
    /// A given row not held.
    added: Vec<usize>,
    /// A given row held as gone.
    returned: Vec<Apart>,
    /// A given row held otherwise.
    changed: Vec<Apart>,
    /// A held row live that the list left out, or that is to be marked gone.
    gone: Vec<usize>,
    same: u64,
    /// The held rows live, which the min_kept guard counts.
    live: usize,
}

impl Plan {
    /// What to write of each given row, compared as the table keeps it with
    /// the held row of its key, and of each held row no given row names: a
    /// replace's read holds its whole scope, an upsert's what it names alone.
    pub(super) fn of(shape: &Shape, compared: &Compared<'_>) -> Result<Plan> {
        let (given, held) = (&compared.given, &compared.held);
        let mut plan = Plan::default();
        let mut seen = vec![false; held.rows.len()];
        let by_key: HashMap<Vec<Part>, usize> =
            held.rows.iter().enumerate().map(|(at, row)| (held.key_of(row, &given.collations), at)).collect();
        let differs = |at: usize, kept: &[Value], columns: &[usize]| -> Vec<usize> {
            let apart = |column: &usize| !same(given.value(at, *column), &kept[held.given[*column]]);
            columns.iter().copied().filter(apart).collect()
        };
        let mut keys = HashSet::with_capacity(given.rows().len());
        for (at, row) in given.rows().iter().enumerate() {
            let key = given.key_of(at);
            let Some(&kept_at) = by_key.get(&key) else {
                plan.added.push(at);
                given.refuse_twice(shape, &mut keys, (key, row))?;
                continue;
            };
            if std::mem::replace(&mut seen[kept_at], true) {
                return Err(given.twice(shape, row));
            }
            let kept = &held.rows[kept_at];
            let apart = || Apart { at, kept_at, columns: differs(at, kept, &given.given.settable) };
            if held.is_marked(kept) {
                plan.returned.push(apart());
            } else if differs(at, kept, &given.given.compared).is_empty() {
                plan.same += 1;
            } else {
                plan.changed.push(apart());
            }
        }
        for (kept_at, _) in held.rows.iter().enumerate().filter(|(_, kept)| !held.is_marked(kept)) {
            plan.live += 1;
            if !seen[kept_at] {
                plan.gone.push(kept_at);
            }
        }
        Ok(plan)
    }

    /// The answer, each row by the answer's columns, and whether the mode's
    /// guard holds it back; a conflict when the guard expects another
    /// difference than this one.
    pub(super) fn found(&self, compared: &Compared<'_>, mode: &Mode) -> Result<Found> {
        let (listed, held) = (&compared.given.given.listed, &compared.held);
        let guard = match mode {
            Mode::Replace { guard, .. } => guard,
            Mode::Upsert { .. } => &Guard::default(),
        };
        let suspect = self.suspect(guard)?;
        let columns = if listed.columns.is_empty() { held.columns.clone() } else { listed.columns.clone() };
        let tag = self.tag(compared, &columns);
        if guard.if_same.as_ref().is_some_and(|expected| *expected != tag) {
            let why = "its difference is another now than the one expected";
            return Err(crate::reasons::SQL_STALE_DIFF.error(why));
        }
        let given = |at: usize| listed.rows[at].clone();
        let added = self.added.iter().copied().chain(self.returned.iter().map(|row| row.at));
        Ok(Found {
            columns,
            added: added.map(given).collect(),
            returned: self.returned.iter().map(|row| held.answered(row.kept_at)).collect(),
            changed: self.changed.iter().map(|row| (held.answered(row.kept_at), given(row.at))).collect(),
            gone: self.gone.iter().map(|kept_at| held.answered(*kept_at)).collect(),
            same: self.same,
            suspect,
            tag,
        })
    }

    /// Whether a scope that held live rows would keep fewer of them live than
    /// the guard's fraction.
    fn suspect(&self, guard: &Guard) -> Result<bool> {
        let Some(min_kept) = guard.min_kept else { return Ok(false) };
        if !(min_kept > 0.0 && min_kept <= 1.0) {
            return Err(Error::invalid(format!("a min_kept of {min_kept}: a fraction above 0, and 1 at most")));
        }
        let left = self.live - self.gone.len();
        Ok(self.live > 0 && (left as f64) < min_kept * self.live as f64)
    }

    fn tag(&self, compared: &Compared<'_>, columns: &[String]) -> String {
        let places = tag::by_name(columns);
        let given = |at: usize| places.iter().map(move |column| compared.given.value(at, *column));
        let held = |kept_at: usize| places.iter().map(move |column| compared.held.answer(kept_at, *column));
        let mut tagger = Tagger::default();
        self.added.iter().for_each(|at| tagger.row(Fate::Added, given(*at)));
        for (fate, rows) in [(Fate::Returned, &self.returned), (Fate::Changed, &self.changed)] {
            rows.iter().for_each(|row| tagger.row(fate, held(row.kept_at).chain(given(row.at))));
        }
        self.gone.iter().for_each(|kept_at| tagger.row(Fate::Gone, held(*kept_at)));
        tagger.tag(columns, &places)
    }

    pub(super) fn write(&self, writer: &Writer<'_>, shape: &Shape, compared: &Compared<'_>, now: i64) -> Result<()> {
        let (given, held) = (compared.given.given, &compared.held);
        let listed = &given.listed;
        let writing = Writing { writer, shape, listed, key: &given.key };
        for at in &self.added {
            writing.insert(&listed.rows[*at])?;
        }
        for row in &self.returned {
            writing.update(&listed.rows[row.at], &row.columns, true)?;
        }
        for row in &self.changed {
            writing.update(&listed.rows[row.at], &row.columns, false)?;
        }
        for kept_at in &self.gone {
            let kept = &held.rows[*kept_at];
            writing.remove(held.key.iter().map(|at| kept[*at].clone()).collect(), now)?;
        }
        Ok(())
    }
}

/// The statements a plan runs, a row's each, on the writer in its savepoint.
struct Writing<'a> {
    writer: &'a Writer<'a>,
    shape: &'a Shape,
    listed: &'a Listed,
    key: &'a [usize],
}

impl Writing<'_> {
    fn insert(&self, row: &[Value]) -> Result<()> {
        let table = quoted(&self.shape.table)?;
        let columns = self.listed.columns.iter().map(|column| quoted(column)).collect::<Result<Vec<_>>>()?;
        let marks = vec!["?"; row.len()].join(", ");
        self.run(format!("insert into {table} ({}) values ({marks})", columns.join(", ")), row.to_vec())
    }

    /// Sets the given `columns` of a held row to the list's values, and its
    /// mark back to null when it came back.
    fn update(&self, row: &[Value], columns: &[usize], came_back: bool) -> Result<()> {
        let mut sets = Vec::new();
        let mut values = Vec::new();
        for at in columns {
            sets.push(format!("{} = ?", quoted(&self.listed.columns[*at])?));
            values.push(row[*at].clone());
        }
        if let (true, Some(gone)) = (came_back, &self.shape.gone) {
            sets.push(format!("{} = null", quoted(gone)?));
        }
        if sets.is_empty() {
            return Ok(());
        }
        values.extend(self.key.iter().map(|at| row[*at].clone()));
        let table = quoted(&self.shape.table)?;
        self.run(format!("update {table} set {} where {}", sets.join(", "), by_key(self.shape)?), values)
    }

    /// Marks a row the list left out as gone at `now`, or deletes it.
    fn remove(&self, key: Vec<Value>, now: i64) -> Result<()> {
        let table = quoted(&self.shape.table)?;
        let Some(gone) = &self.shape.gone else {
            return self.run(format!("delete from {table} where {}", by_key(self.shape)?), key);
        };
        let gone = quoted(gone)?;
        let text = format!("update {table} set {gone} = ? where {} and {gone} is null", by_key(self.shape)?);
        self.run(text, std::iter::once(Value::Integer(now)).chain(key).collect())
    }

    fn run(&self, text: String, values: Vec<Value>) -> Result<()> {
        run::exec(self.writer, &Sql::piece(text, values, false)).map(|_| ())
    }
}
