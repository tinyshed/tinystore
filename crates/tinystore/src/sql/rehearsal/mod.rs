//! A database's migrations tried on a copy of it before a deploy tries them
//! on the database: how long they hold its writer, which rows lose a value,
//! what grows, and whether the program before them could open it after.
//!
//! ```text
//! a store, or a backup ─► a copy in the system's temporary folder
//!   first    a statement at a time, each row it changes seen, nothing of it kept in the file
//!   second   as a database's open runs them, and timed
//! ```
//!
//! The command line alone calls it, and it promises a program nothing.

mod losses;
mod trial;

use std::path::Path;
use std::time::{Duration, Instant};

pub use trial::TrialCopy;

use super::additive;
use super::migrations::Migrations;
use crate::Result;
use crate::sqlite::{Config, File, Migrating, Migration, Tx, compare_migrations, read_file};
use crate::sync::lock;

const HISTORY: &str = "migrations";

/// What a database's migrations did to a copy of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rehearsal {
    /// What the database weighs.
    pub bytes: u64,
    /// The migrations it has applied, by name.
    pub applied: Vec<String>,
    /// Those it had yet to apply, up to the one that failed.
    pub steps: Vec<Step>,
    /// How long they held the database's writer together, their commit in it.
    pub held: Duration,
    /// Why they would be refused, or fail; nothing is then applied.
    pub failed: Option<String>,
    /// Why the program before them could not open the database after; none
    /// when it could.
    pub shuts_out: Option<String>,
}

/// What one migration did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    pub name: String,
    pub took: Duration,
    pub statements: Vec<Statement>,
    /// Whether it is marked `-- additive`.
    pub additive: bool,
    /// Why a program without it could not go on; none when it could.
    pub breaks: Option<String>,
    /// The search indexes of tables it rebuilds, which read them again.
    pub rebuilds: Vec<String>,
}

/// What one statement of a migration did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Statement {
    pub sql: String,
    pub took: Duration,
    /// Rows that lost a value that is not null: deleted, updated to another,
    /// or their column or their table dropped.
    pub loses: u64,
    /// What the database grew by, or shrank when below zero.
    pub grows: i64,
}

impl Rehearsal {
    /// Runs on `copy` the migrations it has not applied, those that an open
    /// of the database would run.
    pub fn of(copy: &TrialCopy, migrations: impl Into<Migrations>) -> Result<Rehearsal> {
        let all = migrations.into().load()?;
        let file = &copy.file();
        let found = read_file(file, |connection| Ok(compare_migrations(connection, HISTORY, &all, None)))??;
        let pending = &all[found.applied..];
        let mut rehearsal = Rehearsal {
            bytes: crate::staging::bytes_of(file),
            applied: all[..found.applied].iter().map(|step| step.name.to_string()).collect(),
            ..Rehearsal::default()
        };
        let seen = losses::of(file, pending)?;
        (rehearsal.steps, rehearsal.failed) = (seen.steps, seen.failed);
        rehearsal.shuts_out = rehearsal.steps.iter().find_map(Step::shuts_out);
        if rehearsal.failed.is_none() {
            rehearsal.time(file, &all)?;
        }
        Ok(rehearsal)
    }

    /// Runs the migrations again as a database's open does, and keeps how
    /// long each statement took.
    fn time(&mut self, file: &Path, all: &[Migration]) -> Result<()> {
        let timed = std::sync::Mutex::new(Vec::new());
        let run = |tx: &Tx<'_>, step: &Migration| {
            let mut took = Vec::new();
            for statement in super::tokens::statements(&step.sql) {
                let began = Instant::now();
                additive::run(tx, statement)?;
                took.push(began.elapsed());
            }
            lock(&timed).push(took);
            Ok(false)
        };
        let opened = File::open(file, Config::default())?;
        let began = Instant::now();
        opened.migrate_checked(HISTORY, all, &Migrating { run: &run, ..Migrating::default() })?;
        self.held = if self.steps.is_empty() { Duration::ZERO } else { began.elapsed() };
        opened.close()?;
        for (step, took) in self.steps.iter_mut().zip(lock(&timed).iter()) {
            step.took = took.iter().sum();
            step.statements.iter_mut().zip(took).for_each(|(statement, took)| statement.took = *took);
        }
        Ok(())
    }

    /// The rows that lose a value, in every statement together.
    pub fn loses(&self) -> u64 {
        self.steps.iter().flat_map(|step| &step.statements).map(|statement| statement.loses).sum()
    }
}

impl Step {
    /// Why a program without the step does not open a file that has it.
    fn shuts_out(&self) -> Option<String> {
        match (&self.breaks, self.additive) {
            (Some(why), _) => Some(format!("{}: {why}", self.name)),
            (None, true) => None,
            (None, false) => Some(format!("{}: it could, were it marked `-- additive`", self.name)),
        }
    }
}

#[cfg(test)]
#[path = "rehearsal_tests.rs"]
mod tests;
