//! A statement's text read as a query, once SQLite itself compiled it: what
//! this reader does not know of SQLite's grammar gives none, and nothing is
//! said of the statement's nulls.

use super::super::super::tokens::{Kind, Token, tokens};
use super::expr::{Answer, Call, Common, Expr, Over, Part, Query, Select, Source, What};

/// How deep expressions and queries may lie in each other, so that no text
/// takes the stack: past it nothing is said of the statement.
const DEEPEST: usize = 96;

/// What of a statement answers rows.
#[derive(Debug)]
pub(super) enum Read {
    Query(Query),
    /// An insert, an update or a delete, and the table whose rows its
    /// `returning` lists.
    Returning(Select),
}

/// The query `text` is, or what its `returning` answers.
pub(super) fn read(text: &str) -> Option<Read> {
    let mut parser = Parser::new(text);
    let read = match parser.returning() {
        Some(select) => Read::Returning(select?),
        None => Read::Query(parser.query()?),
    };
    parser.take(";");
    parser.peek().is_none().then_some(read)
}

/// The columns a `create view` names, none when it takes its query's, and
/// the query.
pub(super) fn read_view(create: &str) -> Option<(Vec<String>, Query)> {
    let mut parser = Parser::new(create);
    parser.at = parser.tokens.iter().position(|token| token.is("view"))? + 1;
    if parser.take("if") {
        parser.at += 2;
    }
    parser.name()?;
    if parser.take(".") {
        parser.name()?;
    }
    let columns = parser.names_in_parentheses()?;
    parser.expect("as")?;
    Some((columns, parser.query()?))
}

struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    at: usize,
    depth: usize,
}

/// The words that end an expression or a source, and so are no alias of it.
const ENDS: [&str; 25] = [
    "from",
    "where",
    "group",
    "having",
    "order",
    "limit",
    "offset",
    "union",
    "except",
    "intersect",
    "window",
    "on",
    "using",
    "join",
    "left",
    "right",
    "full",
    "inner",
    "cross",
    "natural",
    "outer",
    "as",
    "indexed",
    "not",
    "returning",
];

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Parser<'a> {
        let tokens = tokens(text).into_iter().filter(|token| token.kind != Kind::Comment).collect();
        Parser { tokens, at: 0, depth: 0 }
    }

    fn peek(&self) -> Option<Token<'a>> {
        self.tokens.get(self.at).copied()
    }

    fn next_is(&self, word: &str) -> bool {
        self.peek().is_some_and(|token| token.is(word))
    }

    /// Whether the token `ahead` of the next one is `word`.
    fn ahead_is(&self, ahead: usize, word: &str) -> bool {
        self.tokens.get(self.at + ahead).is_some_and(|token| token.is(word))
    }

    fn take(&mut self, word: &str) -> bool {
        let taken = self.next_is(word);
        self.at += usize::from(taken);
        taken
    }

    fn take_any(&mut self, words: &[&str]) -> bool {
        words.iter().any(|word| self.take(word))
    }

    fn expect(&mut self, word: &str) -> Option<()> {
        self.take(word).then_some(())
    }

    fn name(&mut self) -> Option<String> {
        let name = self.peek()?.name()?.into_owned();
        self.at += 1;
        Some(name)
    }

    /// `(a, b)`, or no names where no parenthesis opens.
    fn names_in_parentheses(&mut self) -> Option<Vec<String>> {
        let mut names = Vec::new();
        if !self.take("(") {
            return Some(names);
        }
        loop {
            names.push(self.name()?);
            if !self.take(",") {
                self.expect(")")?;
                return Some(names);
            }
        }
    }

    /// An alias, with its `as` or without.
    fn alias(&mut self) -> Option<Option<String>> {
        if self.take("as") {
            return Some(Some(self.name()?));
        }
        let named = self.peek().is_some_and(|token| token.name().is_some() && !token.is_any(&ENDS));
        Some(if named { self.name() } else { None })
    }

    /// Passes what a `(` opens, to its `)`.
    fn pass_parentheses(&mut self) -> Option<()> {
        self.expect("(")?;
        let mut open = 1;
        while open > 0 {
            let token = self.peek()?;
            open += i32::from(token.is("(")) - i32::from(token.is(")"));
            self.at += 1;
        }
        Some(())
    }

    /// Runs `read` one level deeper.
    fn deeper<T>(&mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        if self.depth >= DEEPEST {
            return None;
        }
        self.depth += 1;
        let done = read(self);
        self.depth -= 1;
        done
    }

    /// What the `returning` of an insert, an update or a delete answers; the
    /// outer none for a statement that is none of them.
    fn returning(&mut self) -> Option<Option<Select>> {
        let mut depth = 0;
        let mut outside = Vec::new();
        for (at, token) in self.tokens.iter().enumerate() {
            depth -= i32::from(token.is(")"));
            if depth == 0 {
                outside.push((at, *token));
            }
            depth += i32::from(token.is("("));
        }
        // after a `with`, the verb is the first of these outside its queries
        let verb = outside.iter().find(|(_, token)| {
            token.is_any(&["select", "values", "insert", "replace", "update", "delete", "pragma", "explain"])
        });
        let (verb_at, verb) = verb.copied()?;
        if !verb.is_any(&["insert", "replace", "update", "delete"]) {
            return None;
        }
        let returning = outside.iter().find(|(_, token)| token.is("returning")).map(|(at, _)| *at);
        Some(returning.and_then(|returning| self.returned(verb_at, returning)))
    }

    /// The table the statement whose verb is at `verb` writes, and what the
    /// `returning` at `returning` lists of its rows.
    fn returned(&mut self, verb: usize, returning: usize) -> Option<Select> {
        self.at = verb + 1;
        if self.take("or") {
            self.at += 1;
        }
        self.take_any(&["into", "from"]);
        let name = self.name()?;
        let (schema, name) = if self.take(".") { (Some(name), self.name()?) } else { (None, name) };
        let alias = if self.take("as") { Some(self.name()?) } else { None };
        let what = What::Table { schema, name };
        let source = Source { what, alias, outer: false, using: Vec::new(), natural: false };
        self.at = returning + 1;
        Some(Select { columns: self.answers()?, from: vec![source], ..Select::default() })
    }

    fn query(&mut self) -> Option<Query> {
        self.deeper(Self::whole_query)
    }

    fn whole_query(&mut self) -> Option<Query> {
        let with = if self.take("with") { self.commons()? } else { Vec::new() };
        let mut parts = vec![self.part()?];
        while self.take_any(&["union", "except", "intersect"]) {
            self.take("all");
            parts.push(self.part()?);
        }
        if self.take("order") {
            self.pass_ordering()?;
        }
        let limited = self.take("limit");
        if limited {
            self.expression()?;
            if self.take_any(&["offset", ","]) {
                self.expression()?;
            }
        }
        Some(Query { with, parts, limited })
    }

    fn commons(&mut self) -> Option<Vec<Common>> {
        self.take("recursive");
        let mut commons = Vec::new();
        loop {
            let name = self.name()?;
            let columns = self.names_in_parentheses()?;
            self.expect("as")?;
            self.take("not");
            self.take("materialized");
            self.expect("(")?;
            let query = self.query()?;
            self.expect(")")?;
            commons.push(Common { name, columns, query });
            if !self.take(",") {
                return Some(commons);
            }
        }
    }

    fn part(&mut self) -> Option<Part> {
        if self.take("values") {
            return self.values().map(Part::Values);
        }
        self.expect("select")?;
        self.take_any(&["distinct", "all"]);
        let mut select = Select { columns: self.answers()?, ..Select::default() };
        if self.take("from") {
            (select.from, select.keeps) = self.sources()?;
        }
        if self.take("where") {
            select.keeps.push(self.expression()?);
        }
        if self.take("group") {
            self.expect("by")?;
            self.list()?;
            select.grouped = true;
        }
        if self.take("having") {
            select.having = Some(self.expression()?);
        }
        if self.take("window") {
            self.windows()?;
        }
        Some(Part::Select(select))
    }

    fn windows(&mut self) -> Option<()> {
        loop {
            self.name()?;
            self.expect("as")?;
            self.pass_parentheses()?;
            if !self.take(",") {
                return Some(());
            }
        }
    }

    fn values(&mut self) -> Option<Vec<Vec<Expr>>> {
        let mut rows = Vec::new();
        loop {
            self.expect("(")?;
            rows.push(self.list()?);
            self.expect(")")?;
            if !self.take(",") {
                return Some(rows);
            }
        }
    }

    fn answers(&mut self) -> Option<Vec<Answer>> {
        let mut answers = Vec::new();
        loop {
            answers.push(self.answer()?);
            if !self.take(",") {
                return Some(answers);
            }
        }
    }

    fn answer(&mut self) -> Option<Answer> {
        if self.take("*") {
            return Some(Answer::All);
        }
        if self.ahead_is(1, ".") && self.ahead_is(2, "*") {
            let table = self.name()?;
            self.at += 2;
            return Some(Answer::AllOf(table));
        }
        let expr = self.expression()?;
        Some(Answer::One { expr, alias: self.alias()? })
    }

    /// Passes an `order by`, whose `order` is taken: it makes no null.
    fn pass_ordering(&mut self) -> Option<()> {
        self.expect("by")?;
        loop {
            self.expression()?;
            self.take_any(&["asc", "desc"]);
            if self.take("nulls") {
                self.at += 1;
            }
            if !self.take(",") {
                return Some(());
            }
        }
    }

    /// What a `from` reads, and the conditions of its joins that every row
    /// of it meets.
    fn sources(&mut self) -> Option<(Vec<Source>, Vec<Expr>)> {
        let (mut sources, mut keeps) = self.source()?;
        loop {
            let natural = self.take("natural");
            let left = self.take("left");
            let right = !left && self.take("right");
            let full = !left && !right && self.take("full");
            self.take_any(&["outer", "inner", "cross"]);
            if !self.take("join") && !self.take(",") {
                return (!natural && !left && !right && !full).then_some((sources, keeps));
            }
            let (mut joined, mut joined_keeps) = self.source()?;
            let on = if self.take("on") { Some(self.expression()?) } else { None };
            let using = if self.take("using") { self.names_in_parentheses()? } else { Vec::new() };
            if left || full {
                joined.iter_mut().for_each(|source| source.outer = true);
                joined_keeps.clear();
            }
            if right || full {
                sources.iter_mut().for_each(|source| source.outer = true);
                keeps.clear();
            }
            if let [first, ..] = &mut joined[..] {
                (first.natural, first.using) = (natural, using);
            }
            sources.append(&mut joined);
            keeps.append(&mut joined_keeps);
            keeps.extend(on.filter(|_| !left && !right && !full));
        }
    }

    /// One source, or the several of a join in parentheses.
    fn source(&mut self) -> Option<(Vec<Source>, Vec<Expr>)> {
        if self.next_is("(") && !self.ahead_is(1, "select") && !self.ahead_is(1, "with") && !self.ahead_is(1, "values")
        {
            self.at += 1;
            let joined = self.deeper(Self::sources)?;
            self.expect(")")?;
            return Some(joined);
        }
        let what = if self.take("(") {
            let query = self.query()?;
            self.expect(")")?;
            What::Query(Box::new(query))
        } else {
            self.table()?
        };
        let alias = self.alias()?;
        if self.take("indexed") {
            self.expect("by")?;
            self.name()?;
        } else if self.take("not") {
            self.expect("indexed")?;
        }
        Some((vec![Source { what, alias, outer: false, using: Vec::new(), natural: false }], Vec::new()))
    }

    fn table(&mut self) -> Option<What> {
        let name = self.name()?;
        let (schema, name) = if self.take(".") { (Some(name), self.name()?) } else { (None, name) };
        if !self.take("(") {
            return Some(What::Table { schema, name });
        }
        let arguments = if self.next_is(")") { 0 } else { self.list()?.len() };
        self.expect(")")?;
        Some(What::Function { name, arguments })
    }

    fn list(&mut self) -> Option<Vec<Expr>> {
        let mut found = vec![self.expression()?];
        while self.take(",") {
            found.push(self.expression()?);
        }
        Some(found)
    }

    fn expression(&mut self) -> Option<Expr> {
        self.deeper(|parser| parser.binding(Binding::Or))
    }

    /// An expression whose operators bind as `least` does, or closer.
    fn binding(&mut self, least: Binding) -> Option<Expr> {
        let mut left = self.operand()?;
        let mut stacked = self.depth;
        while let Some((operator, binding)) = self.operator().filter(|(_, binding)| *binding >= least) {
            self.at += 1;
            let (joined, in_line) = self.joined(left, operator, binding.closer())?;
            // a chain of one operator is one list, and any other lies deeper
            stacked += usize::from(!in_line);
            if stacked > DEEPEST {
                return None;
            }
            left = joined;
        }
        Some(left)
    }

    /// The operator that comes next, if one does, and how closely it binds.
    fn operator(&self) -> Option<(Operator, Binding)> {
        let token = self.peek()?;
        let (_, operator, binding) = OPERATORS.iter().find(|(words, ..)| token.is_any(words))?;
        let negated = ["in", "like", "glob", "match", "regexp", "between", "null"];
        let begins_another = *operator == Operator::Not && !self.tokens.get(self.at + 1)?.is_any(&negated);
        (!begins_another).then_some((*operator, *binding))
    }

    /// `left` and what `operator`, taken, joins to it, its right side bound
    /// as `closer` says; and whether the two are one list with what `left` was.
    fn joined(&mut self, left: Expr, operator: Operator, closer: Binding) -> Option<(Expr, bool)> {
        let by = self.tokens[self.at - 1];
        let joined = match operator {
            Operator::Chained(chain) => {
                let right = self.deeper(|parser| parser.binding(closer))?;
                return Some(added(left, right, chain));
            }
            Operator::Path => Expr::Other(vec![left, self.deeper(|parser| parser.binding(closer))?]),
            Operator::Collate => {
                self.name()?;
                Expr::Strict(vec![left])
            }
            Operator::IsNull => Expr::IsNull { of: Box::new(left), not: false },
            Operator::NotNull => Expr::IsNull { of: Box::new(left), not: true },
            Operator::Is => self.is(left)?,
            Operator::Matches => self.matched(left, by)?,
            Operator::Not if self.take("null") => Expr::IsNull { of: Box::new(left), not: true },
            Operator::Not => {
                let by = self.peek()?;
                self.at += 1;
                Expr::Not(Box::new(self.matched(left, by)?))
            }
        };
        Some((joined, false))
    }

    /// What follows `is`.
    fn is(&mut self, left: Expr) -> Option<Expr> {
        let mut not = self.take("not");
        if self.take("distinct") {
            self.expect("from")?;
            not = !not;
        }
        let right = self.deeper(|parser| parser.binding(Binding::Equal.closer()))?;
        Some(match right {
            Expr::Null => Expr::IsNull { of: Box::new(left), not },
            right => Expr::Is { left: Box::new(left), right: Box::new(right), not },
        })
    }

    /// What follows `in`, `like`, `between` and the others that `not` may
    /// stand before.
    fn matched(&mut self, left: Expr, by: Token<'a>) -> Option<Expr> {
        let closer = Binding::Equal.closer();
        if by.is("in") {
            return self.contained(left);
        }
        let right = self.deeper(|parser| parser.binding(closer))?;
        if by.is("between") {
            self.expect("and")?;
            let most = self.deeper(|parser| parser.binding(closer))?;
            return Some(Expr::Strict(vec![left, right, most]));
        }
        if by.is_any(&["like", "glob"]) {
            let mut parts = vec![left, right];
            if self.take("escape") {
                parts.push(self.deeper(|parser| parser.binding(closer))?);
            }
            return Some(Expr::Strict(parts));
        }
        Some(Expr::Other(vec![left, right]))
    }

    fn contained(&mut self, left: Expr) -> Option<Expr> {
        let left = Box::new(left);
        if !self.take("(") {
            // `in tags`, a table, or a function that answers rows
            self.table()?;
            return Some(Expr::Other(vec![*left]));
        }
        if self.next_is("select") || self.next_is("with") || self.next_is("values") {
            let query = Some(Box::new(self.query()?));
            self.expect(")")?;
            return Some(Expr::In { left, list: Vec::new(), query });
        }
        let list = if self.next_is(")") { Vec::new() } else { self.list()? };
        self.expect(")")?;
        Some(Expr::In { left, list, query: None })
    }

    /// An operand, with the signs or the `not` before it.
    fn operand(&mut self) -> Option<Expr> {
        if self.next_is("not") && !self.ahead_is(1, "exists") {
            self.at += 1;
            let inner = self.deeper(|parser| parser.binding(Binding::Not))?;
            return Some(Expr::Not(Box::new(inner)));
        }
        if self.take_any(&["-", "+", "~"]) {
            let inner = self.deeper(Self::operand)?;
            return Some(Expr::Strict(vec![inner]));
        }
        self.single()
    }

    fn single(&mut self) -> Option<Expr> {
        let token = self.peek()?;
        match token.kind {
            Kind::Text | Kind::Blob => self.literal(Expr::Literal { finite: false, zero: false }),
            Kind::Number => self.literal(number(token.text)),
            Kind::Value => self.literal(Expr::Value),
            Kind::Mark if token.is("(") => self.parenthesized(),
            Kind::Quoted => self.column(),
            Kind::Word => self.worded(token),
            Kind::Mark | Kind::Comment => None,
        }
    }

    fn literal(&mut self, literal: Expr) -> Option<Expr> {
        self.at += 1;
        Some(literal)
    }

    fn parenthesized(&mut self) -> Option<Expr> {
        self.at += 1;
        if self.next_is("select") || self.next_is("with") || self.next_is("values") {
            let query = self.query()?;
            self.expect(")")?;
            return Some(Expr::Subquery(Box::new(query)));
        }
        let mut inner = self.list()?;
        self.expect(")")?;
        if inner.len() == 1 { inner.pop() } else { Some(Expr::Other(inner)) }
    }

    /// What a word begins: a keyword's expression, a call or a column.
    fn worded(&mut self, word: Token<'a>) -> Option<Expr> {
        if word.is("null") {
            return self.literal(Expr::Null);
        }
        if word.is_any(&["current_time", "current_date", "current_timestamp"]) {
            return self.literal(Expr::Literal { finite: false, zero: false });
        }
        if word.is("case") {
            self.at += 1;
            return self.case();
        }
        if word.is("not") || word.is("exists") {
            let not = self.take("not");
            self.expect("exists")?;
            self.expect("(")?;
            let exists = Expr::Exists(Box::new(self.query()?));
            self.expect(")")?;
            return Some(if not { Expr::Not(Box::new(exists)) } else { exists });
        }
        if word.is_any(&ENDS) && !self.ahead_is(1, "(") {
            return None;
        }
        if self.ahead_is(1, "(") {
            self.at += 2;
            return if word.is("cast") { self.cast() } else { self.call(word) };
        }
        self.column()
    }

    fn column(&mut self) -> Option<Expr> {
        let mut names = vec![self.name()?];
        while names.len() < 3 && self.take(".") {
            names.push(self.name()?);
        }
        let name = names.pop()?;
        Some(Expr::Column { table: names.pop(), name })
    }

    fn cast(&mut self) -> Option<Expr> {
        let of = Box::new(self.expression()?);
        self.expect("as")?;
        let mut integer = false;
        while !self.next_is(")") {
            integer |= self.peek()?.text.to_ascii_uppercase().contains("INT");
            if self.next_is("(") {
                self.pass_parentheses()?;
            } else {
                self.at += 1;
            }
        }
        self.expect(")")?;
        Some(Expr::Cast { of, integer })
    }

    fn case(&mut self) -> Option<Expr> {
        let of = if self.next_is("when") { None } else { Some(Box::new(self.expression()?)) };
        let mut whens = Vec::new();
        while self.take("when") {
            let when = self.expression()?;
            self.expect("then")?;
            whens.push((when, self.expression()?));
        }
        let otherwise = if self.take("else") { Some(Box::new(self.expression()?)) } else { None };
        self.expect("end")?;
        Some(Expr::Case { of, whens, otherwise })
    }

    /// A call of `name`, whose parenthesis is taken.
    fn call(&mut self, name: Token<'a>) -> Option<Expr> {
        let name = name.text.to_ascii_lowercase();
        let star = self.take("*");
        self.take("distinct");
        let arguments = if star || self.next_is(")") { Vec::new() } else { self.list()? };
        if self.take("order") {
            self.pass_ordering()?;
        }
        self.expect(")")?;
        let mut filter = None;
        if self.next_is("filter") && self.ahead_is(1, "(") {
            self.at += 2;
            self.expect("where")?;
            filter = Some(Box::new(self.expression()?));
            self.expect(")")?;
        }
        let over = if self.take("over") { Some(self.over()?) } else { None };
        Some(Expr::Call(Call { name, arguments, filter, over }))
    }

    fn over(&mut self) -> Option<Over> {
        if !self.next_is("(") {
            self.name()?;
            return Some(Over::Framed);
        }
        let from = self.at;
        self.pass_parentheses()?;
        let inside = &self.tokens[from + 1..self.at - 1];
        let named = inside.first().is_some_and(|first| !first.is_any(&["partition", "order"]));
        let framed = named || inside.iter().any(|token| token.is_any(&["rows", "range", "groups"]));
        Some(if framed { Over::Framed } else { Over::Itself })
    }
}

/// A number as written: one past what a float holds is an infinity.
fn number(text: &str) -> Expr {
    let plain = text.replace('_', "");
    let hex = plain.starts_with("0x") || plain.starts_with("0X");
    let value = if hex { Some(1.0) } else { plain.parse::<f64>().ok() };
    Expr::Literal { finite: value.is_some_and(f64::is_finite), zero: hex || value.is_none_or(|value| value == 0.0) }
}

/// How closely an operator binds, loosest first, as SQLite's grammar has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Binding {
    Or,
    And,
    Not,
    Equal,
    Compare,
    Bits,
    Add,
    Multiply,
    Concat,
    Collate,
    Closest,
}

impl Binding {
    /// The next closer one: what an operator's right side binds with, so that
    /// two of a kind join from the left.
    fn closer(self) -> Binding {
        use Binding::{Add, And, Bits, Closest, Collate, Compare, Concat, Equal, Multiply, Not, Or};
        match self {
            Or => And,
            And => Not,
            Not => Equal,
            Equal => Compare,
            Compare => Bits,
            Bits => Add,
            Add => Multiply,
            Multiply => Concat,
            Concat => Collate,
            Collate | Closest => Closest,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operator {
    /// Several of one in a row are one list.
    Chained(Chain),
    Is,
    IsNull,
    NotNull,
    /// The `not` of `not in`, `not like`, `not null`.
    Not,
    /// `in`, `like`, `between` and the others `not` may stand before.
    Matches,
    /// `->` and `->>`, null where the path finds nothing.
    Path,
    Collate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chain {
    Or,
    And,
    Strict,
    Sum,
    Divided,
}

/// `left` and `right` joined by `chain`, and whether `left` was a list of it
/// that took one more.
fn added(left: Expr, right: Expr, chain: Chain) -> (Expr, bool) {
    let (mut parts, in_line) = match (chain, left) {
        (Chain::Or, Expr::Or(parts))
        | (Chain::And, Expr::And(parts))
        | (Chain::Strict, Expr::Strict(parts))
        | (Chain::Sum, Expr::Sum(parts))
        | (Chain::Divided, Expr::Divided(parts)) => (parts, true),
        (_, left) => (vec![left], false),
    };
    parts.push(right);
    let joined = match chain {
        Chain::Or => Expr::Or(parts),
        Chain::And => Expr::And(parts),
        Chain::Strict => Expr::Strict(parts),
        Chain::Sum => Expr::Sum(parts),
        Chain::Divided => Expr::Divided(parts),
    };
    (joined, in_line)
}

const OPERATORS: [(&[&str], Operator, Binding); 16] = [
    (&["or"], Operator::Chained(Chain::Or), Binding::Or),
    (&["and"], Operator::Chained(Chain::And), Binding::And),
    (&["is"], Operator::Is, Binding::Equal),
    (&["isnull"], Operator::IsNull, Binding::Equal),
    (&["notnull"], Operator::NotNull, Binding::Equal),
    (&["not"], Operator::Not, Binding::Equal),
    (&["in", "like", "glob", "match", "regexp", "between"], Operator::Matches, Binding::Equal),
    (&["=", "==", "<>", "!="], Operator::Chained(Chain::Strict), Binding::Equal),
    (&["<", "<=", ">", ">="], Operator::Chained(Chain::Strict), Binding::Compare),
    (&["&", "|", "<<", ">>"], Operator::Chained(Chain::Strict), Binding::Bits),
    (&["+", "-"], Operator::Chained(Chain::Sum), Binding::Add),
    (&["*"], Operator::Chained(Chain::Sum), Binding::Multiply),
    (&["/", "%"], Operator::Chained(Chain::Divided), Binding::Multiply),
    (&["||"], Operator::Chained(Chain::Strict), Binding::Concat),
    (&["->", "->>"], Operator::Path, Binding::Concat),
    (&["collate"], Operator::Collate, Binding::Collate),
];
