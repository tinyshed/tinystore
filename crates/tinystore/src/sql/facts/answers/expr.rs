//! A query as far as its nulls go: where its rows come from, what it keeps
//! of them, and each expression as what makes it null.

/// A `select`, several of them in a union, or a list of values.
#[derive(Debug)]
pub(super) struct Query {
    pub(super) with: Vec<Common>,
    /// Each part of a union, an except or an intersect; one alone otherwise.
    pub(super) parts: Vec<Part>,
    pub(super) limited: bool,
}

/// A query of a `with`, by its name.
#[derive(Debug)]
pub(super) struct Common {
    pub(super) name: String,
    pub(super) columns: Vec<String>,
    pub(super) query: Query,
}

#[derive(Debug)]
pub(super) enum Part {
    Select(Select),
    Values(Vec<Vec<Expr>>),
}

#[derive(Debug, Default)]
pub(super) struct Select {
    pub(super) columns: Vec<Answer>,
    pub(super) from: Vec<Source>,
    /// What every row it reads meets: its `where`, and the `on` of each join
    /// that no outer join undoes.
    pub(super) keeps: Vec<Expr>,
    pub(super) grouped: bool,
    pub(super) having: Option<Expr>,
}

/// What a select lists.
#[derive(Debug)]
pub(super) enum Answer {
    /// `*`
    All,
    /// `f.*`
    AllOf(String),
    One {
        expr: Expr,
        alias: Option<String>,
    },
}

/// What a select reads from.
#[derive(Debug)]
pub(super) struct Source {
    pub(super) what: What,
    pub(super) alias: Option<String>,
    /// A join may give a row without one of its own: it is on the right of a
    /// left join, or the left of a right one.
    pub(super) outer: bool,
    /// The columns it shares with what stands before it: its `using`.
    pub(super) using: Vec<String>,
    pub(super) natural: bool,
}

#[derive(Debug)]
pub(super) enum What {
    Table {
        schema: Option<String>,
        name: String,
    },
    /// `json_each(?)`, with how many arguments it is given.
    Function {
        name: String,
        arguments: usize,
    },
    Query(Box<Query>),
}

/// An expression, by what makes it null.
#[derive(Debug)]
pub(super) enum Expr {
    Null,
    /// A literal; a number that is no infinity may be added up.
    Literal {
        finite: bool,
        zero: bool,
    },
    /// A `?`, whose value is its caller's.
    Value,
    Column {
        table: Option<String>,
        name: String,
    },
    /// Null where one of its parts is, and only there: a comparison, `||`.
    Strict(Vec<Expr>),
    /// `+`, `-` and `*`: null where a part is, or where infinities cancel.
    Sum(Vec<Expr>),
    /// `/` and `%`, whose divisors follow: null also where one is zero.
    Divided(Vec<Expr>),
    Cast {
        of: Box<Expr>,
        integer: bool,
    },
    And(Vec<Expr>),
    Or(Vec<Expr>),
    Not(Box<Expr>),
    /// `x is null`, or its contrary.
    IsNull {
        of: Box<Expr>,
        not: bool,
    },
    /// `a is b`, or `a is not b`: never null.
    Is {
        left: Box<Expr>,
        right: Box<Expr>,
        not: bool,
    },
    In {
        left: Box<Expr>,
        list: Vec<Expr>,
        query: Option<Box<Query>>,
    },
    Call(Call),
    Case {
        of: Option<Box<Expr>>,
        whens: Vec<(Expr, Expr)>,
        otherwise: Option<Box<Expr>>,
    },
    Subquery(Box<Query>),
    Exists(Box<Query>),
    /// What this reads no more of than its parts: a JSON path, a row of values.
    Other(Vec<Expr>),
}

#[derive(Debug)]
pub(super) struct Call {
    /// In small letters, as its name folds.
    pub(super) name: String,
    /// None for a `*`.
    pub(super) arguments: Vec<Expr>,
    pub(super) filter: Option<Box<Expr>>,
    pub(super) over: Option<Over>,
}

/// A window a call runs over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Over {
    /// Its rows always hold the row itself: no frame is given.
    Itself,
    /// A frame, or a window named elsewhere, that may hold no row.
    Framed,
}

impl Expr {
    /// The expressions directly inside it, its queries' left out.
    pub(super) fn parts(&self) -> Vec<&Expr> {
        match self {
            Expr::Null | Expr::Literal { .. } | Expr::Value | Expr::Column { .. } => Vec::new(),
            Expr::Subquery(_) | Expr::Exists(_) => Vec::new(),
            Expr::Strict(parts) | Expr::Sum(parts) | Expr::Divided(parts) => parts.iter().collect(),
            Expr::And(parts) | Expr::Or(parts) | Expr::Other(parts) => parts.iter().collect(),
            Expr::Cast { of, .. } | Expr::Not(of) | Expr::IsNull { of, .. } => vec![of],
            Expr::Is { left, right, .. } => vec![left, right],
            Expr::In { left, list, .. } => [&**left].into_iter().chain(list).collect(),
            Expr::Call(call) => call.arguments.iter().chain(call.filter.as_deref()).collect(),
            Expr::Case { of, whens, otherwise } => {
                let whens = whens.iter().flat_map(|(when, then)| [when, then]);
                of.as_deref().into_iter().chain(whens).chain(otherwise.as_deref()).collect()
            }
        }
    }

    /// The query it holds, of an `in`, an `exists` or one that gives a value.
    pub(super) fn query(&self) -> Option<&Query> {
        match self {
            Expr::Subquery(query) | Expr::Exists(query) => Some(query),
            Expr::In { query, .. } => query.as_deref(),
            _ => None,
        }
    }
}

impl Query {
    /// Every expression of it, those of the queries it reads from among them.
    pub(super) fn expressions(&self) -> Vec<&Expr> {
        let mut found: Vec<&Expr> = self.with.iter().flat_map(|common| common.query.expressions()).collect();
        for part in &self.parts {
            match part {
                Part::Values(rows) => found.extend(rows.iter().flatten()),
                Part::Select(select) => select.add_expressions(&mut found),
            }
        }
        found
    }

    /// Whether it reads from `name`, itself or in a query it reads from: what
    /// makes a query of a `with` a recursive one.
    pub(super) fn reads(&self, name: &str) -> bool {
        let selects = self.parts.iter().filter_map(|part| match part {
            Part::Select(select) => Some(select),
            Part::Values(_) => None,
        });
        let reads = |source: &Source| match &source.what {
            What::Table { schema: None, name: table } => table.eq_ignore_ascii_case(name),
            What::Query(query) => query.reads(name),
            What::Table { .. } | What::Function { .. } => false,
        };
        selects.flat_map(|select| &select.from).any(reads)
    }
}

impl Select {
    fn add_expressions<'a>(&'a self, found: &mut Vec<&'a Expr>) {
        found.extend(self.columns.iter().filter_map(|column| match column {
            Answer::One { expr, .. } => Some(expr),
            Answer::All | Answer::AllOf(_) => None,
        }));
        found.extend(self.keeps.iter().chain(&self.having));
        for source in &self.from {
            if let What::Query(query) = &source.what {
                found.extend(query.expressions());
            }
        }
    }
}
