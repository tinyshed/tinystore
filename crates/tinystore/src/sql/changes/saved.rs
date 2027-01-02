//! The steps of a transaction kept in its database's file, until they are
//! taken back or their time runs out.
//!
//! ```text
//! a part   a version byte, then steps: the layout's number, what happened, the cells
//! insert   0, every cell of the new row
//! update   1, how many cells, then each its place, old and new: those that changed, and the key's
//! delete   2, every cell of the old row
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value as Json, json};

use super::cell::{Bytes, corrupt, write_count};
use super::{Cell, Changes, Layout, Row, Step};
use crate::clock::millis;
use crate::sql::rows::Held;
use crate::sqlite::{Migration, Tx, migrate_within, sql_error};
use crate::{Error, Memory, Result};

const HISTORY: &str = "undo";
const MIGRATIONS: &[Migration] = &[Migration::of(1, "0001_undo.sql", include_str!("migrations/0001_undo.sql"))];

const ADD: &str = "insert into _tinystore_undos (name, kept_for, expires_at)
    values (lower(hex(randomblob(16))), ?1, ?2) returning id, name";
const KEEP_LONGER: &str = "update _tinystore_undos set kept_for = max(kept_for, ?2), expires_at = max(expires_at, ?3)
    where id = ?1";
const WRITE_TABLES: &str = "update _tinystore_undos set tables = ?2 where id = ?1";
const WRITE_PART: &str = "insert into _tinystore_undo_steps (undo, part, steps) values (?1, ?2, ?3)";
const MARK_UNDONE: &str = "update _tinystore_undos set undone = 1 where id = ?1";
const FIND: &str = "select id, kept_for, undone, tables from _tinystore_undos where name = ?1 and expires_at > ?2";
const READ_PARTS: &str = "select steps from _tinystore_undo_steps where undo = ?1 order by part";
const IS_KEPT: &str = "select exists (select 1 from sqlite_schema where name = '_tinystore_undos')";
const ANY_EXPIRED: &str = "select exists (select 1 from _tinystore_undos where expires_at <= ?1)";
const OLDEST_EXPIRED: &str = "select id from _tinystore_undos where expires_at <= ?1 order by expires_at limit 1";
const DROP_PARTS: &str = "delete from _tinystore_undo_steps where undo = ?1";
const DROP: &str = "delete from _tinystore_undos where id = ?1";

const VERSION: u8 = 1;
const INSERT: u8 = 0;
const UPDATE: u8 = 1;
const DELETE: u8 = 2;

/// A part is written once it weighs this much.
const PART: usize = 256 << 10;

/// The undo the transaction under way is kept for.
#[derive(Clone, Debug)]
pub(super) struct Saving {
    id: i64,
    pub(super) name: String,
    /// The last step copied before it began: a change before it stays.
    after: i64,
}

/// How a saved undo's rows lie, and which columns its handles count by.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Tables {
    pub(super) layouts: Vec<Layout>,
    /// The version columns of each table, by its name in lower case.
    pub(super) versions: BTreeMap<String, BTreeSet<String>>,
    /// The column that names who made an edit, of each table with a history.
    pub(super) authors: BTreeMap<String, String>,
}

impl Tables {
    /// The tables as an undo's row keeps them. Written by hand, as serde's
    /// derive is a cost every program that links the library would pay.
    pub(super) fn to_json(&self) -> Json {
        let layouts = self.layouts.iter().map(|layout| {
            let Layout { table, columns, key, by_rowid } = layout;
            json!({ "table": table, "columns": columns, "key": key, "by_rowid": by_rowid })
        });
        json!({ "layouts": layouts.collect::<Vec<_>>(), "versions": self.versions, "authors": self.authors })
    }

    /// What [`to_json`](Tables::to_json) wrote; none for anything else.
    pub(super) fn of_json(json: &Json) -> Option<Tables> {
        let layouts = json["layouts"].as_array()?.iter().map(|layout| {
            let key = layout["key"].as_array()?.iter().map(|at| usize::try_from(at.as_u64()?).ok());
            let columns: Vec<String> = texts(&layout["columns"])?;
            let key = key.collect::<Option<Vec<usize>>>()?;
            let fits = key.iter().all(|at| *at < columns.len());
            let (table, by_rowid) = (layout["table"].as_str()?.to_owned(), layout["by_rowid"].as_bool()?);
            fits.then_some(Layout { table, columns, key, by_rowid })
        });
        let versions = json["versions"].as_object()?.iter();
        let authors = json["authors"].as_object()?.iter();
        Some(Tables {
            layouts: layouts.collect::<Option<_>>()?,
            versions: versions.map(|(table, held)| Some((table.clone(), texts(held)?))).collect::<Option<_>>()?,
            authors: authors
                .map(|(table, by)| Some((table.clone(), by.as_str()?.to_owned())))
                .collect::<Option<_>>()?,
        })
    }
}

fn texts<C: FromIterator<String>>(list: &Json) -> Option<C> {
    list.as_array()?.iter().map(|text| text.as_str().map(str::to_owned)).collect()
}

/// An undo as its file holds it.
pub(super) struct Saved {
    pub(super) id: i64,
    pub(super) kept_for: Duration,
    pub(super) undone: bool,
    tables: String,
}

fn failed(error: rusqlite::Error) -> Error {
    sql_error("an undo", error)
}

fn run(connection: &Connection, text: &str, values: impl rusqlite::Params) -> Result<usize> {
    connection.prepare_cached(text).and_then(|mut statement| statement.execute(values)).map_err(failed)
}

/// Begins an undo of what the transaction changes from here on, kept for
/// `keep` from `now`, unix milliseconds; one that has an undo keeps it, for
/// the longer of the two.
pub(super) fn begin(tx: &Tx<'_>, changes: &Changes, (keep, now): (Duration, i64)) -> Result<String> {
    if keep.is_zero() {
        return Err(Error::invalid("an undo is kept for a time: undoable takes more than none"));
    }
    let (kept_for, expires_at) = (millis(keep), now.saturating_add(millis(keep)));
    if let Some(saving) = changes.saving() {
        run(tx, KEEP_LONGER, (saving.id, kept_for, expires_at))?;
        return Ok(saving.name);
    }
    migrate_within(tx, HISTORY, MIGRATIONS)?;
    changes.record(tx)?;
    let after = changes.last_step(tx)?;
    let (id, name): (i64, String) = tx
        .prepare_cached(ADD)
        .and_then(|mut add| add.query_row((kept_for, expires_at), |row| Ok((row.get(0)?, row.get(1)?))))
        .map_err(failed)?;
    changes.save_as(Saving { id, name: name.clone(), after });
    Ok(name)
}

/// Writes the steps of the transaction's undo, if it has one, before the
/// transaction commits.
pub(super) fn write(tx: &Tx<'_>, changes: &Changes) -> Result<()> {
    let Some(saving) = changes.saving() else { return Ok(()) };
    let layouts = changes.layouts();
    let (mut part, mut parts) = (vec![VERSION], 0i64);
    let mut flush = |part: &mut Vec<u8>| {
        parts += 1;
        let written = run(tx, WRITE_PART, (saving.id, parts, part.as_slice()));
        part.truncate(1);
        written.map(drop)
    };
    changes.each_step(tx, saving.after, |_, step| {
        write_step(&mut part, &layouts[step.layout], &step);
        if part.len() >= PART {
            flush(&mut part)?;
        }
        Ok(ControlFlow::Continue(()))
    })?;
    if part.len() > 1 {
        flush(&mut part)?;
    }
    if parts > 0 {
        run(tx, WRITE_TABLES, (saving.id, changes.tables().to_json().to_string()))?;
    }
    Ok(())
}

/// The undo `name`, `NotFound` once its time ran out at `now`, whether or not
/// upkeep took it out.
pub(super) fn find(connection: &Connection, name: &str, now: i64) -> Result<Saved> {
    let kept: bool = connection.query_row(IS_KEPT, [], |row| row.get(0)).map_err(failed)?;
    let found = || {
        let mut find = connection.prepare_cached(FIND)?;
        find.query_row((name, now), |row| {
            let kept_for = Duration::from_millis(row.get::<_, i64>(1)?.unsigned_abs());
            Ok(Saved { id: row.get(0)?, kept_for, undone: row.get(2)?, tables: row.get(3)? })
        })
        .optional()
    };
    let found = if kept { found().map_err(failed)? } else { None };
    found.ok_or_else(|| crate::reasons::SQL_UNDO_EXPIRED.error("no such undo, or its time ran out"))
}

pub(super) fn mark_undone(connection: &Connection, id: i64) -> Result<()> {
    run(connection, MARK_UNDONE, [id]).map(drop)
}

impl Saved {
    /// How its rows lie, and its steps in their order, held of the store's
    /// memory for as long as the answer's last part is.
    pub(super) fn read(&self, connection: &Connection, memory: &Arc<Memory>) -> Result<(Tables, Vec<Step>, Held)> {
        let mut held = Held::of(memory);
        if self.tables.is_empty() {
            return Ok((Tables::default(), Vec::new(), held));
        }
        let tables = serde_json::from_str(&self.tables).ok().as_ref().and_then(Tables::of_json);
        let tables = tables.ok_or_else(|| corrupt("tables that are not the JSON it writes"))?;
        let (mut steps, mut size) = (Vec::new(), 0);
        let mut select = connection.prepare_cached(READ_PARTS).map_err(failed)?;
        let mut parts = select.query([self.id]).map_err(failed)?;
        while let Some(part) = parts.next().map_err(failed)? {
            let part: Vec<u8> = part.get(0).map_err(failed)?;
            let mut bytes = Bytes(&part);
            if bytes.byte()? != VERSION {
                return Err(corrupt("steps of no version this release knows"));
            }
            while !bytes.is_empty() {
                let step = read_step(&mut bytes, &tables.layouts)?;
                size += step.size();
                held.reach(size as u64)?;
                steps.push(step);
            }
        }
        Ok((tables, steps, held))
    }
}

/// Takes out the undo whose time ran out first, if any did by `now`; says
/// whether one was there.
pub(super) fn expire_one(tx: &Tx<'_>, now: i64) -> Result<bool> {
    let oldest: Option<i64> = tx
        .prepare_cached(OLDEST_EXPIRED)
        .and_then(|mut oldest| oldest.query_row([now], |row| row.get(0)).optional())
        .map_err(failed)?;
    let Some(id) = oldest else { return Ok(false) };
    run(tx, DROP_PARTS, [id])?;
    run(tx, DROP, [id])?;
    Ok(true)
}

/// Whether the file holds an undo whose time ran out by `now`.
pub(super) fn any_expired(connection: &Connection, now: i64) -> Result<bool> {
    let kept: bool =
        connection.prepare_cached(IS_KEPT).and_then(|mut kept| kept.query_row([], |row| row.get(0))).map_err(failed)?;
    if !kept {
        return Ok(false);
    }
    connection.prepare_cached(ANY_EXPIRED).and_then(|mut any| any.query_row([now], |row| row.get(0))).map_err(failed)
}

pub(super) fn write_step(out: &mut Vec<u8>, layout: &Layout, step: &Step) {
    write_count(out, step.layout);
    let whole = |out: &mut Vec<u8>, op: u8, row: &Row| {
        out.push(op);
        row.iter().for_each(|cell| cell.as_ref().unwrap_or(&Cell::Null).write(out));
    };
    match (&step.old, &step.new) {
        (Some(old), Some(new)) => {
            let differs = |at: &usize| layout.key.contains(at) || old[*at] != new[*at];
            let places: Vec<usize> = (0..old.len()).filter(differs).collect();
            out.push(UPDATE);
            write_count(out, places.len());
            for at in places {
                write_count(out, at);
                old[at].as_ref().unwrap_or(&Cell::Null).write(out);
                new[at].as_ref().unwrap_or(&Cell::Null).write(out);
            }
        }
        (Some(old), None) => whole(out, DELETE, old),
        (None, new) => whole(out, INSERT, new.as_ref().unwrap_or(&Vec::new())),
    }
}

pub(super) fn read_step(from: &mut Bytes<'_>, layouts: &[Layout]) -> Result<Step> {
    let layout = from.count()?;
    let width = layouts.get(layout).ok_or_else(|| corrupt("a step of no table it names"))?.columns.len();
    let op = from.byte()?;
    if op == UPDATE {
        let (mut old, mut new) = (vec![None; width], vec![None; width]);
        for _ in 0..from.count()? {
            let at = from.count()?;
            let (Some(old), Some(new)) = (old.get_mut(at), new.get_mut(at)) else {
                return Err(corrupt("a cell past its table's columns"));
            };
            (*old, *new) = (Some(Cell::read(from)?), Some(Cell::read(from)?));
        }
        return Ok(Step { layout, old: Some(old), new: Some(new) });
    }
    let row: Row = (0..width).map(|_| Cell::read(from).map(Some)).collect::<Result<_>>()?;
    match op {
        INSERT => Ok(Step { layout, old: None, new: Some(row) }),
        DELETE => Ok(Step { layout, old: Some(row), new: None }),
        _ => Err(corrupt("a step that is no insert, update or delete")),
    }
}
