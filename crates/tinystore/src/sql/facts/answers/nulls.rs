//! Whether an expression of a query may be null, and which table's column it
//! is, from the query as read and what its tables declare.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use super::declared::{Found, Schema};
use super::expr::{Answer, Call, Common, Expr, Over, Part, Query, Select, Source, What};
use super::functions::{self, Gives};
use super::parse;
use super::scope::{Beliefs, Column, Key, Nulls, Scope, Seen, Why, names_match, read_through};

/// The expressions read of one statement, its views' among them, past which
/// nothing is said of it: a view of views of views doubles at each.
const MOST_WORK: usize = 100_000;

/// How deep queries may lie in each other, each view opened up, so that no
/// statement takes the stack.
const DEEPEST: usize = 32;

/// The columns `select` answers for an insert, an update or a delete.
pub(super) fn returned(schema: &Schema<'_>, select: &Select) -> Option<Vec<Column>> {
    let reading = Reading { schema, scopes: Cell::new(0), left: Cell::new(MOST_WORK), deep: Cell::new(0) };
    reading.select(select, Around::default())
}

/// The columns `query` answers, or none when this cannot follow it.
pub(super) fn answered(schema: &Schema<'_>, query: &Query) -> Option<Vec<Column>> {
    let reading = Reading { schema, scopes: Cell::new(0), left: Cell::new(MOST_WORK), deep: Cell::new(0) };
    reading.query(query, Around::default())
}

/// What stands around a query: the selects it lies in, the queries that
/// `with` names, and what is known there.
#[derive(Clone, Copy, Default)]
struct Around<'a> {
    scope: Option<&'a Scope<'a>>,
    named: Option<&'a Named<'a>>,
    beliefs: Option<&'a Beliefs>,
}

/// A query of a `with`, and those named before it.
struct Named<'a> {
    name: &'a str,
    columns: Vec<Column>,
    before: Option<&'a Named<'a>>,
}

struct Reading<'s> {
    schema: &'s Schema<'s>,
    scopes: Cell<usize>,
    left: Cell<usize>,
    /// How many queries lie around the one being read.
    deep: Cell<usize>,
}

/// What a name in an expression is.
enum Meant<'a> {
    Column(Key),
    Alias(&'a Expr),
    /// `true` or `false`.
    Literal,
}

impl Reading<'_> {
    /// Counts one more piece of work, none left giving none.
    fn step(&self) -> Option<()> {
        self.left.set(self.left.get().checked_sub(1)?);
        Some(())
    }

    fn query(&self, query: &Query, around: Around<'_>) -> Option<Vec<Column>> {
        self.step()?;
        let deep = self.deep.get();
        if deep >= DEEPEST {
            return None;
        }
        self.deep.set(deep + 1);
        let columns = self.with(&query.with, query, around);
        self.deep.set(deep);
        columns
    }

    /// Reads `query` once each of `rest`, its `with`, has its columns.
    fn with(&self, rest: &[Common], query: &Query, around: Around<'_>) -> Option<Vec<Column>> {
        let Some((common, rest)) = rest.split_first() else {
            return self.parts(query, around);
        };
        let columns = if common.query.reads(&common.name) {
            self.recursive(common, around)?
        } else {
            renamed(self.query(&common.query, around)?, &common.columns)?
        };
        let named = Named { name: &common.name, columns, before: around.named };
        self.with(rest, query, Around { named: Some(&named), ..around })
    }

    /// The columns of a query that reads itself: its first part's, and then
    /// what the others make of them, until nothing changes.
    fn recursive(&self, common: &Common, around: Around<'_>) -> Option<Vec<Column>> {
        let first = self.part(common.query.parts.first()?, around)?;
        let mut columns = renamed(first, &common.columns)?;
        loop {
            self.step()?;
            let named = Named { name: &common.name, columns: columns.clone(), before: around.named };
            let again = self.query(&common.query, Around { named: Some(&named), ..around })?;
            let again = renamed(again, &common.columns)?;
            let joined: Vec<Column> =
                columns.iter().cloned().zip(&again).map(|(column, again)| column.either(again)).collect();
            if joined == columns {
                return Some(joined);
            }
            columns = joined;
        }
    }

    fn parts(&self, query: &Query, around: Around<'_>) -> Option<Vec<Column>> {
        let mut columns: Option<Vec<Column>> = None;
        for part in &query.parts {
            let more = self.part(part, around)?;
            columns = Some(match columns {
                None => more,
                Some(columns) if columns.len() == more.len() => {
                    columns.into_iter().zip(&more).map(|(column, other)| column.either(other)).collect()
                }
                Some(_) => return None,
            });
        }
        columns
    }

    fn part(&self, part: &Part, around: Around<'_>) -> Option<Vec<Column>> {
        match part {
            Part::Select(select) => self.select(select, around),
            Part::Values(rows) => {
                let scope = self.scope(Vec::new(), around);
                let none = Beliefs::default();
                let row = |row: &Vec<Expr>| {
                    row.iter().map(|expr| self.column(expr, &scope, around, &none)).collect::<Option<Vec<Column>>>()
                };
                let mut rows = rows.iter().map(row);
                let first = rows.next()??;
                rows.try_fold(first, |columns, row| {
                    let row = row?;
                    Some(columns.into_iter().zip(&row).map(|(column, other)| column.either(other)).collect())
                })
            }
        }
    }

    fn select(&self, select: &Select, around: Around<'_>) -> Option<Vec<Column>> {
        let sources = self.sources(&select.from, around)?;
        let mut scope = self.scope(sources, around);
        for answer in &select.columns {
            if let Answer::One { expr, alias: Some(alias) } = answer {
                scope.aliases.entry(alias.to_ascii_lowercase()).or_insert(expr);
            }
        }
        if self.makes_one(select, &scope)? {
            let kept = if select.having.is_some() { Nulls::Unknown } else { Nulls::May(Why::NoRows) };
            scope.makes_one = Some(kept);
        }
        let beliefs = self.beliefs(select, &scope, around)?;
        let mut columns = Vec::new();
        for answer in &select.columns {
            match answer {
                Answer::All => scope.sources.iter().enumerate().try_for_each(|(at, _)| {
                    columns.extend(self.every_column(&scope, at, &beliefs, true)?);
                    Some(())
                })?,
                Answer::AllOf(table) => {
                    let named = |seen: &Seen| seen.name.as_ref().is_some_and(|name| name.eq_ignore_ascii_case(table));
                    let at = scope.sources.iter().position(named)?;
                    columns.extend(self.every_column(&scope, at, &beliefs, false)?);
                }
                Answer::One { expr, alias } => {
                    let column = self.column(expr, &scope, around, &beliefs)?;
                    columns.push(Column { name: alias.clone().or(column.name), ..column });
                }
            }
        }
        Some(columns)
    }

    /// Whether `select` makes one row of all it reads: it has an aggregate,
    /// and no `group by`.
    fn makes_one(&self, select: &Select, scope: &Scope<'_>) -> Option<bool> {
        let listed = select.columns.iter().filter_map(|answer| match answer {
            Answer::One { expr, .. } => Some(expr),
            Answer::All | Answer::AllOf(_) => None,
        });
        let mut aggregated = false;
        for expr in listed.chain(&select.having) {
            aggregated |= self.aggregates(expr, scope)?;
        }
        Some(aggregated && !select.grouped)
    }

    fn scope<'a>(&self, sources: Vec<Seen>, around: Around<'a>) -> Scope<'a> {
        let number = self.scopes.get();
        self.scopes.set(number + 1);
        Scope { number, sources, aliases: BTreeMap::new(), makes_one: None, parent: around.scope }
    }

    /// The columns `*` gives of the source at `at`; one shared with another
    /// source is listed once, where `*` names every source.
    fn every_column(&self, scope: &Scope<'_>, at: usize, beliefs: &Beliefs, once: bool) -> Option<Vec<Column>> {
        let seen = &scope.sources[at];
        let listed =
            seen.columns.iter().filter(|column| !(once && column.name.as_ref().is_some_and(|name| seen.shares(name))));
        listed
            .map(|column| {
                self.step()?;
                let key = (scope.number, at, column.name.as_deref().unwrap_or_default().to_ascii_lowercase());
                Some(read_through(scope, &key, column.clone(), beliefs))
            })
            .collect()
    }

    fn sources(&self, from: &[Source], around: Around<'_>) -> Option<Vec<Seen>> {
        let mut sources: Vec<Seen> = Vec::new();
        for source in from {
            let mut seen = self.source(source, around)?;
            seen.shared.clone_from(&source.using);
            if source.natural {
                let before = |column: &Column| {
                    let held = |seen: &Seen| seen.columns.iter().any(|other| names_match(other, column));
                    sources.iter().any(held)
                };
                seen.shared = seen.columns.iter().filter(|c| before(c)).filter_map(|c| c.name.clone()).collect();
            }
            sources.push(seen);
        }
        Some(sources)
    }

    fn source(&self, source: &Source, around: Around<'_>) -> Option<Seen> {
        self.step()?;
        let mut seen = Seen {
            name: source.alias.clone(),
            columns: Vec::new(),
            rowid: None,
            hides: false,
            outer: source.outer,
            shared: Vec::new(),
        };
        match &source.what {
            // a query of a `from` sees the queries around it, and no source beside it
            What::Query(query) => seen.columns = self.query(query, around)?,
            What::Function { name, arguments } => {
                seen.name = seen.name.or_else(|| Some(name.clone()));
                seen.columns = unknowns(self.schema.function(name, *arguments)?);
                seen.hides = true;
            }
            What::Table { schema, name } => {
                seen.name = seen.name.or_else(|| Some(name.clone()));
                let named = if schema.is_none() { named(around.named, name) } else { None };
                match named {
                    Some(columns) => seen.columns = columns,
                    None => self.table(schema.as_deref(), name, &mut seen)?,
                }
            }
        }
        Some(seen)
    }

    /// Fills `seen` with the columns of a table of the schema.
    fn table(&self, schema: Option<&str>, name: &str, seen: &mut Seen) -> Option<()> {
        match self.schema.find(schema, name)? {
            Found::Table { name, columns, rowid } => {
                seen.columns = columns.iter().map(|declared| Column::of_a_table(&name, declared)).collect();
                // the rowid is the key where the table names one so
                seen.rowid = rowid.then(|| {
                    let key = columns.iter().find(|declared| declared.is_rowid);
                    let unnamed = || Column::unknown(Some("rowid".to_owned()));
                    let column = key.map_or_else(unnamed, |key| Column::of_a_table(&name, key));
                    Column { nulls: Nulls::Never, finite: true, ..column }
                });
            }
            Found::View { create } => {
                let (names, query) = parse::read_view(&create)?;
                seen.columns = renamed(self.query(&query, Around::default())?, &names)?;
            }
            Found::Other { columns } => {
                seen.columns = unknowns(columns);
                seen.hides = true;
            }
        }
        Some(())
    }

    /// What the conditions of `select` say of its columns, beside what is
    /// known around it.
    fn beliefs(&self, select: &Select, scope: &Scope<'_>, around: Around<'_>) -> Option<Beliefs> {
        let mut beliefs = around.beliefs.cloned().unwrap_or_default();
        for condition in &select.keeps {
            self.believe(condition, true, scope, &mut beliefs)?;
        }
        if let Some(having) = &select.having {
            self.doubt(having, scope, &mut beliefs)?;
        }
        Some(beliefs)
    }

    /// Takes in that `condition` is true, or false where `holds` says so.
    fn believe(&self, condition: &Expr, holds: bool, scope: &Scope<'_>, beliefs: &mut Beliefs) -> Option<()> {
        if let Expr::IsNull { of, not } = condition
            && *not != holds
            && matches!(**of, Expr::Column { .. })
        {
            // the column is null, and that is no reason to doubt it may be
            return Some(());
        }
        beliefs.known.extend(self.when(condition, holds, scope)?);
        self.doubt(condition, scope, beliefs)
    }

    /// Notes every column of this select that `condition` names, the queries
    /// inside it read too.
    fn doubt(&self, condition: &Expr, scope: &Scope<'_>, beliefs: &mut Beliefs) -> Option<()> {
        self.step()?;
        if let Expr::Column { table, name } = condition {
            match self.meant(table.as_deref(), name, scope) {
                Some(Meant::Column(key)) => beliefs.murky.extend([key]),
                Some(Meant::Alias(expr)) => self.doubt(expr, scope, beliefs)?,
                // a column of a query inside the condition
                Some(Meant::Literal) | None => {}
            }
        }
        for part in condition.parts() {
            self.doubt(part, scope, beliefs)?;
        }
        for expr in condition.query().map(Query::expressions).unwrap_or_default() {
            self.doubt(expr, scope, beliefs)?;
        }
        Some(())
    }

    /// The columns that are not null where `condition` is true, or false.
    fn when(&self, condition: &Expr, holds: bool, scope: &Scope<'_>) -> Option<BTreeSet<Key>> {
        self.step()?;
        let each = |parts: &[Expr]| parts.iter().map(|part| self.when(part, holds, scope)).collect::<Option<Vec<_>>>();
        match condition {
            Expr::And(parts) if holds => Some(each(parts)?.into_iter().flatten().collect()),
            Expr::Or(parts) if !holds => Some(each(parts)?.into_iter().flatten().collect()),
            Expr::And(parts) | Expr::Or(parts) => {
                let all = each(parts)?.into_iter();
                Some(all.reduce(|one, other| one.intersection(&other).cloned().collect()).unwrap_or_default())
            }
            Expr::Not(inner) => self.when(inner, !holds, scope),
            Expr::IsNull { of, not } if *not == holds => self.needs(of, scope),
            Expr::Is { left, right, not } if *not != holds => {
                let mut known = BTreeSet::new();
                for (one, other) in [(left, right), (right, left)] {
                    if matches!(**other, Expr::Literal { .. }) {
                        known.extend(self.needs(one, scope)?);
                    }
                }
                Some(known)
            }
            Expr::IsNull { .. } | Expr::Is { .. } | Expr::Exists(_) => Some(BTreeSet::new()),
            // where no row is there to find, null is in none of them
            Expr::In { left, .. } if holds => self.needs(left, scope),
            Expr::In { .. } => Some(BTreeSet::new()),
            other => self.needs(other, scope),
        }
    }

    /// The columns that are not null where `expr` is not.
    fn needs(&self, expr: &Expr, scope: &Scope<'_>) -> Option<BTreeSet<Key>> {
        self.step()?;
        let all = |parts: &[Expr]| -> Option<BTreeSet<Key>> {
            let needs = parts.iter().map(|part| self.needs(part, scope)).collect::<Option<Vec<_>>>()?;
            Some(needs.into_iter().flatten().collect())
        };
        match expr {
            Expr::Column { table, name } => Some(match self.meant(table.as_deref(), name, scope)? {
                Meant::Column(key) => BTreeSet::from([key]),
                Meant::Alias(expr) => self.needs(expr, scope)?,
                Meant::Literal => BTreeSet::new(),
            }),
            Expr::Strict(parts) | Expr::Sum(parts) | Expr::Divided(parts) => all(parts),
            Expr::Cast { of, .. } | Expr::Not(of) => self.needs(of, scope),
            Expr::Call(call) if call.over.is_none() => match functions::gives(&call.name, call.arguments.len()) {
                Gives::Strict | Gives::StrictOrMore => all(&call.arguments),
                _ => Some(BTreeSet::new()),
            },
            _ => Some(BTreeSet::new()),
        }
    }

    /// What `name` is in an expression of `scope`: a column of the nearest
    /// select that has it, or an alias of the scope's own.
    fn meant<'a>(&self, table: Option<&str>, name: &str, scope: &Scope<'a>) -> Option<Meant<'a>> {
        let mut next = Some(scope);
        while let Some(here) = next {
            if let Some((key, _)) = here.column(table, name) {
                return Some(Meant::Column(key));
            }
            let alias = here.aliases.get(&name.to_ascii_lowercase()).filter(|_| table.is_none());
            if let Some(expr) = alias {
                return Some(Meant::Alias(expr));
            }
            next = here.parent;
        }
        let literal = table.is_none() && ["true", "false"].iter().any(|word| name.eq_ignore_ascii_case(word));
        literal.then_some(Meant::Literal)
    }

    /// Whether `expr` has an aggregate of its select's; none for one inside
    /// a query that counts an outer select's rows, which this does not follow.
    fn aggregates(&self, expr: &Expr, scope: &Scope<'_>) -> Option<bool> {
        self.step()?;
        let mut found = false;
        if let Expr::Call(call) = expr {
            found = call.over.is_none() && functions::aggregates(&call.name, call.arguments.len());
        }
        let named: Vec<&Expr> = if found { columns_of(expr) } else { Vec::new() };
        let is_here = |expr: &&Expr| match expr {
            Expr::Column { table, name } => scope.column(table.as_deref(), name).is_some(),
            _ => false,
        };
        if scope.parent.is_some() && !named.is_empty() && !named.iter().any(is_here) {
            return None;
        }
        for part in expr.parts() {
            found |= self.aggregates(part, scope)?;
        }
        Some(found)
    }

    fn column(&self, expr: &Expr, scope: &Scope<'_>, around: Around<'_>, beliefs: &Beliefs) -> Option<Column> {
        self.step()?;
        let see = Seeing { reading: self, scope, around };
        match expr {
            Expr::Column { table, name } => match scope.find(table.as_deref(), name) {
                Some((held_by, key, column)) => Some(read_through(held_by, &key, column, beliefs)),
                None => match self.meant(table.as_deref(), name, scope)? {
                    Meant::Literal => Some(Column { nulls: Nulls::Never, ..Column::unknown(Some(name.clone())) }),
                    Meant::Column(_) | Meant::Alias(_) => None,
                },
            },
            Expr::Subquery(query) => see.value_of(query, beliefs),
            other => {
                let (nulls, finite) = (see.nulls(other, beliefs)?, see.finite(other, beliefs)?);
                Some(Column { nulls, finite, ..Column::unknown(None) })
            }
        }
    }
}

/// Where an expression stands, for what it reads.
#[derive(Clone, Copy)]
struct Seeing<'r, 'a> {
    reading: &'r Reading<'r>,
    scope: &'r Scope<'a>,
    around: Around<'r>,
}

impl Seeing<'_, '_> {
    fn column(&self, expr: &Expr, beliefs: &Beliefs) -> Option<Column> {
        self.reading.column(expr, self.scope, self.around, beliefs)
    }

    /// What is around a query inside the expression.
    fn inside<'b>(&'b self, beliefs: &'b Beliefs) -> Around<'b> {
        Around { scope: Some(self.scope), named: self.around.named, beliefs: Some(beliefs) }
    }

    /// The one value a query gives: null where it finds no row.
    fn value_of(&self, query: &Query, beliefs: &Beliefs) -> Option<Column> {
        let column = self.reading.query(query, self.inside(beliefs))?.into_iter().next()?;
        let found = match &query.parts[..] {
            [Part::Values(_)] => Nulls::Never,
            [Part::Select(select)] => self.finds_a_row(select, beliefs)?,
            _ => Nulls::Unknown,
        };
        // whether a `limit` leaves the one row is not read
        let found = if query.limited { found.or(Nulls::Unknown) } else { found };
        Some(Column { name: None, nulls: column.nulls.or(found), ..column })
    }

    /// Whether `select` gives a row whatever its tables hold.
    fn finds_a_row(&self, select: &Select, beliefs: &Beliefs) -> Option<Nulls> {
        let around = self.inside(beliefs);
        let scope = self.reading.scope(self.reading.sources(&select.from, around)?, around);
        let always = self.reading.makes_one(select, &scope)? || select.from.is_empty() && select.keeps.is_empty();
        Some(match (always, select.having.is_some()) {
            (true, false) => Nulls::Never,
            (true, true) => Nulls::Unknown,
            (false, _) => Nulls::May(Why::Subquery),
        })
    }

    fn worst<'e>(&self, parts: impl IntoIterator<Item = &'e Expr>, beliefs: &Beliefs) -> Option<Nulls> {
        parts.into_iter().try_fold(Nulls::Never, |nulls, part| Some(nulls.or(self.nulls(part, beliefs)?)))
    }

    fn nulls(&self, expr: &Expr, beliefs: &Beliefs) -> Option<Nulls> {
        self.reading.step()?;
        Some(match expr {
            Expr::Null => Nulls::May(Why::Written),
            Expr::Literal { .. } | Expr::IsNull { .. } | Expr::Is { .. } | Expr::Exists(_) => Nulls::Never,
            Expr::Value => Nulls::Unknown,
            Expr::Column { .. } | Expr::Subquery(_) => self.column(expr, beliefs)?.nulls,
            Expr::Strict(parts) | Expr::And(parts) | Expr::Or(parts) => self.worst(parts, beliefs)?,
            Expr::Cast { of, .. } | Expr::Not(of) => self.nulls(of, beliefs)?,
            Expr::Sum(parts) => {
                let nulls = self.worst(parts, beliefs)?;
                if self.finite(expr, beliefs)? { nulls } else { nulls.or(Nulls::Unknown) }
            }
            Expr::Divided(parts) => self.divided(parts, beliefs)?,
            Expr::In { left, list, query } => {
                let nulls = self.worst([&**left].into_iter().chain(list), beliefs)?;
                let Some(query) = query else { return Some(nulls) };
                let listed = self.reading.query(query, self.inside(beliefs))?.into_iter().next()?.nulls;
                // null only where no row matches, which this does not weigh
                nulls.or(listed.softened())
            }
            Expr::Call(call) => self.call(call, beliefs)?,
            Expr::Case { of, whens, otherwise } => self.case((of.as_deref(), whens, otherwise.as_deref()), beliefs)?,
            Expr::Other(parts) => self.worst(parts, beliefs)?.or(Nulls::Unknown),
        })
    }

    fn divided(&self, parts: &[Expr], beliefs: &Beliefs) -> Option<Nulls> {
        let nulls = self.worst(parts, beliefs)?;
        let divisors = parts.get(1..).unwrap_or_default();
        let sure = |part: &Expr| matches!(part, Expr::Literal { finite: true, zero: false });
        let finite = parts.first().map_or(Some(false), |first| self.finite(first, beliefs))?;
        Some(if finite && divisors.iter().all(sure) { nulls } else { nulls.or(Nulls::Unknown) })
    }

    fn case(&self, (of, whens, otherwise): Cases<'_>, beliefs: &Beliefs) -> Option<Nulls> {
        let mut nulls = Nulls::Never;
        // what holds once every `when` before was not true
        let mut so_far = beliefs.clone();
        for (when, then) in whens {
            let mut here = so_far.clone();
            match of {
                None => self.reading.believe(when, true, self.scope, &mut here)?,
                Some(of) => self.reading.doubt(of, self.scope, &mut here)?,
            }
            nulls = nulls.or(self.nulls(then, &here)?);
            if of.is_none() {
                so_far.known.extend(self.when_passed(when)?);
            }
            self.reading.doubt(when, self.scope, &mut so_far)?;
        }
        let last = match otherwise {
            Some(otherwise) => self.nulls(otherwise, &so_far)?,
            None => Nulls::May(Why::Case),
        };
        Some(nulls.or(last))
    }

    /// The columns that are not null where `when` was passed by: false, or
    /// null itself, so only an `is null` says anything.
    fn when_passed(&self, when: &Expr) -> Option<BTreeSet<Key>> {
        match when {
            Expr::IsNull { .. } => self.reading.when(when, false, self.scope),
            Expr::Or(parts) => {
                let all = parts.iter().map(|part| self.when_passed(part)).collect::<Option<Vec<_>>>()?;
                Some(all.into_iter().flatten().collect())
            }
            _ => Some(BTreeSet::new()),
        }
    }

    fn call(&self, call: &Call, beliefs: &Beliefs) -> Option<Nulls> {
        let arguments = &call.arguments;
        let worst = self.worst(arguments, beliefs)?;
        if call.over.is_some() {
            return self.over_a_window(call, beliefs);
        }
        if functions::aggregates(&call.name, arguments.len()) {
            return self.aggregate(call, beliefs);
        }
        Some(match functions::gives(&call.name, arguments.len()) {
            Gives::Never => Nulls::Never,
            Gives::Strict => worst,
            Gives::StrictOrMore => worst.or(Nulls::Unknown),
            Gives::Unknown => Nulls::Unknown,
            Gives::Coalesce => {
                let each = arguments.iter().map(|argument| self.nulls(argument, beliefs));
                let each = each.collect::<Option<Vec<Nulls>>>()?;
                let all_may = each.iter().all(|nulls| matches!(nulls, Nulls::May(_)));
                match each.last() {
                    _ if each.contains(&Nulls::Never) => Nulls::Never,
                    Some(last) if all_may => *last,
                    _ => Nulls::Unknown,
                }
            }
            Gives::NullIf => Nulls::May(Why::Equal),
            Gives::Case => {
                let (whens, otherwise) = arguments.as_chunks::<2>();
                self.iif(whens, otherwise.first(), beliefs)?
            }
        })
    }

    fn iif(&self, whens: &[[Expr; 2]], otherwise: Option<&Expr>, beliefs: &Beliefs) -> Option<Nulls> {
        let Some(([when, then], rest)) = whens.split_first() else {
            return otherwise.map_or(Some(Nulls::May(Why::Case)), |otherwise| self.nulls(otherwise, beliefs));
        };
        let (mut here, mut passed) = (beliefs.clone(), beliefs.clone());
        self.reading.believe(when, true, self.scope, &mut here)?;
        passed.known.extend(self.when_passed(when)?);
        self.reading.doubt(when, self.scope, &mut passed)?;
        Some(self.nulls(then, &here)?.or(self.iif(rest, otherwise, &passed)?))
    }

    fn aggregate(&self, call: &Call, beliefs: &Beliefs) -> Option<Nulls> {
        if functions::gives(&call.name, call.arguments.len()) == Gives::Never {
            return Some(Nulls::Never);
        }
        let Some(first) = call.arguments.first() else { return Some(Nulls::Unknown) };
        // infinities of two signs make a sum null, whatever the function
        let sums = matches!(call.name.as_str(), "sum" | "avg" | "total");
        let sum = if sums && !self.finite(first, beliefs)? { Nulls::Unknown } else { Nulls::Never };
        if call.name == "total" {
            return Some(sum);
        }
        let of_a_row = self.nulls(first, beliefs)?.or(sum);
        let filtered = if call.filter.is_some() { Nulls::May(Why::Filter) } else { Nulls::Never };
        Some(self.scope.makes_one.unwrap_or(Nulls::Never).or(filtered).or(of_a_row))
    }

    /// What a function gives over a window, whose rows may be none only
    /// where a frame says which they are.
    fn over_a_window(&self, call: &Call, beliefs: &Beliefs) -> Option<Nulls> {
        if functions::gives(&call.name, call.arguments.len()) == Gives::Never {
            return Some(Nulls::Never);
        }
        let itself = call.over == Some(Over::Itself) && call.filter.is_none();
        let of_a_row = ["min", "max", "first_value", "last_value", "sum", "avg", "group_concat", "string_agg"];
        if !itself || !of_a_row.contains(&call.name.as_str()) {
            return Some(Nulls::Unknown);
        }
        let first = call.arguments.first()?;
        let sums = matches!(call.name.as_str(), "sum" | "avg") && !self.finite(first, beliefs)?;
        let of_a_row = self.nulls(first, beliefs)?;
        Some(if sums { of_a_row.or(Nulls::Unknown) } else { of_a_row }.softened())
    }

    /// Whether `expr`, where it is not null, is an integer or a real that is
    /// no infinity.
    fn finite(&self, expr: &Expr, beliefs: &Beliefs) -> Option<bool> {
        self.reading.step()?;
        let all =
            |parts: &[Expr]| parts.iter().try_fold(true, |finite, part| Some(finite && self.finite(part, beliefs)?));
        Some(match expr {
            Expr::Null | Expr::IsNull { .. } | Expr::Is { .. } | Expr::Exists(_) | Expr::In { .. } => true,
            Expr::And(_) | Expr::Or(_) | Expr::Not(_) => true,
            Expr::Literal { finite, .. } => *finite,
            Expr::Cast { integer, .. } => *integer,
            Expr::Column { .. } | Expr::Subquery(_) => self.column(expr, beliefs)?.finite,
            Expr::Sum(parts) => all(parts)?,
            Expr::Call(call) => match call.name.as_str() {
                name if functions::is_finite(name) => true,
                "abs" | "coalesce" | "ifnull" | "max" | "min" | "nullif" | "sum" => all(&call.arguments)?,
                _ => false,
            },
            Expr::Case { whens, otherwise, .. } => {
                let thens = whens.iter().map(|(_, then)| then).chain(otherwise.as_deref());
                thens.into_iter().try_fold(true, |finite, then| Some(finite && self.finite(then, beliefs)?))?
            }
            Expr::Value | Expr::Strict(_) | Expr::Divided(_) | Expr::Other(_) => false,
        })
    }
}

/// A `case`: what it compares, its whens and its else.
type Cases<'e> = (Option<&'e Expr>, &'e [(Expr, Expr)], Option<&'e Expr>);

fn unknowns(names: Vec<String>) -> Vec<Column> {
    names.into_iter().map(|name| Column::unknown(Some(name))).collect()
}

/// `columns` under the names a view or a `with` gives them, if it does.
fn renamed(columns: Vec<Column>, names: &[String]) -> Option<Vec<Column>> {
    if names.is_empty() {
        return Some(columns);
    }
    let named = |(column, name): (Column, &String)| Column { name: Some(name.clone()), ..column };
    (columns.len() == names.len()).then(|| columns.into_iter().zip(names).map(named).collect())
}

/// The columns of the query `name` stands for, in a `with` around.
fn named(mut around: Option<&Named<'_>>, name: &str) -> Option<Vec<Column>> {
    while let Some(here) = around {
        if here.name.eq_ignore_ascii_case(name) {
            return Some(here.columns.clone());
        }
        around = here.before;
    }
    None
}

/// The columns `expr` names, those of the queries inside it left out.
fn columns_of(expr: &Expr) -> Vec<&Expr> {
    let mut found = Vec::new();
    let mut left = vec![expr];
    while let Some(next) = left.pop() {
        if matches!(next, Expr::Column { .. }) {
            found.push(next);
        }
        left.extend(next.parts());
    }
    found
}
