//! Rust's statements: the library's calls with text or `sql!("…", …)`, and the
//! pieces a batch is given; and the structs their rows read into, from a
//! turbofish or the type a `let` gives the answer.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::lex::{Kind, Token};
use super::{
    CALLS, Field, Files, Found, Reads, Sql, after_brackets, after_generic, constant, on_a_database, split_at, written,
};

pub(super) fn statements(files: &mut Files, path: &Path) -> Found {
    let mut found = Found::default();
    let Some(tokens) = files.tokens(path) else { return found };
    let source = Source { path: path.to_owned(), tokens: Rc::clone(&tokens) };
    for at in 1..tokens.len() {
        let called = tokens[at - 1].is(".") && tokens[at].kind == Kind::Word;
        if called && tokens[at].is("batch") {
            source.batch(at + 1, &mut found);
        } else if called && CALLS.contains(&tokens[at].text.as_str()) {
            source.call(at, &mut found);
        }
    }
    found
}

struct Source {
    path: PathBuf,
    tokens: Rc<Vec<Token>>,
}

impl Source {
    fn call(&self, at: usize, found: &mut Found) {
        let tokens = &self.tokens;
        let mut open = at + 1;
        let mut of = None;
        if tokens.get(open).is_some_and(|next| next.is("::")) {
            let Some(after) = after_generic(tokens, open + 1) else { return };
            of = Some(&tokens[open + 2..after - 1]);
            open = after;
        }
        let Some(end) = tokens.get(open).filter(|next| next.is("(")).and_then(|_| after_brackets(tokens, open)) else {
            return;
        };
        let given = &tokens[open + 1..end - 1];
        let Some((token, sql)) = self.text(given) else { return };
        let doubt = of.is_none() && !given.first().is_some_and(|first| first.is("sql")) && !on_a_database(tokens, at);
        let sql = sql.map(|sql| sql.doubted(doubt));
        let of = of.or_else(|| self.of_a_let(at)).filter(|of| !of.first().is_none_or(|first| first.is("_")));
        let scalar = tokens[at].is("scalar");
        found.take(token, sql, || match of {
            Some(of) if scalar => Reads::Value(self.field(String::new(), of, of, false)),
            Some(of) => self.row(of),
            None => Reads::Unsaid,
        });
    }

    fn batch(&self, open: usize, found: &mut Found) {
        let tokens = &self.tokens;
        let Some(end) = tokens.get(open).filter(|next| next.is("(")).and_then(|_| after_brackets(tokens, open)) else {
            return;
        };
        for at in open..end.saturating_sub(3) {
            if tokens[at].is("sql")
                && tokens[at + 1].is("!")
                && let Some((token, sql)) = self.text(&tokens[at..end])
            {
                found.take(token, sql, || Reads::Unsaid);
            }
        }
    }

    /// The string of an argument, and its SQL: a string, `sql!("…", …)` or a
    /// constant of this file. None for what is no statement at all, as the
    /// closure an iterator's `all` is given.
    fn text<'t>(&'t self, argument: &'t [Token]) -> Option<(&'t Token, Option<Sql>)> {
        let token = match argument {
            [tag, bang, open, string, ..] if tag.is("sql") && bang.is("!") && open.is("(") => string,
            [string] if matches!(string.kind, Kind::Text | Kind::Word) => string,
            _ => return None,
        };
        let string = if token.kind == Kind::Word { constant_of(&self.tokens, &token.text)? } else { token };
        Some((token, string.said().map(|text| Sql { text, unsure: false })))
    }

    /// The type a `let` gives the answer of the call at `at`:
    /// `let notes: Vec<Note> = db.all(…)?`. The rows of a list, or of the one
    /// an option holds.
    fn of_a_let(&self, at: usize) -> Option<&[Token]> {
        let tokens = &self.tokens;
        // `= db.` or `= self.db.`, and nothing between
        let equals = tokens[..at].iter().rposition(|token| !(token.kind == Kind::Word || token.is(".")))?;
        if !tokens[equals].is("=") {
            return None;
        }
        let begins = tokens[..equals].iter().rposition(|token| token.is("let"))?;
        let [name, colon, of @ ..] = &tokens[begins + 1..equals] else { return None };
        if name.kind != Kind::Word || !colon.is(":") {
            return None;
        }
        match of {
            _ if tokens[at].is("scalar") => Some(of),
            [list, open, inside @ .., close] if open.is("<") && close.is(">") => {
                let held = tokens[at].is("all") && list.is("Vec") || tokens[at].is("one") && list.is("Option");
                held.then_some(inside)
            }
            _ => None,
        }
    }

    fn row(&self, of: &[Token]) -> Reads {
        match of {
            [open, inside @ .., close] if open.is("(") && close.is(")") => {
                let places = split_at(inside, ",").into_iter().filter(|part| !part.is_empty());
                Reads::Places(places.map(|part| self.field(String::new(), part, part, false)).collect())
            }
            [name] => self.fields(&name.text).map_or(Reads::Unsaid, Reads::Row),
            _ => Reads::Unsaid,
        }
    }

    fn field(&self, column: String, whole: &[Token], of: &[Token], optional: bool) -> Field {
        Field {
            column,
            written: written(whole),
            file: self.path.clone(),
            line: whole.first().map_or(0, |first| first.line),
            refuses_null: refuses_null(of),
            refuses_text: refuses_text(of),
            optional,
        }
    }

    /// The fields of the struct `name` of this file, by the names serde
    /// reads; none for one whose attributes name them otherwise than this
    /// follows.
    fn fields(&self, name: &str) -> Option<Vec<Field>> {
        let tokens = &self.tokens;
        let at = tokens.windows(3).position(|three| three[0].is("struct") && three[1].is(name) && three[2].is("{"))?;
        let public = usize::from(at > 0 && tokens[at - 1].is("pub"));
        if attributes_before(tokens, at - public).iter().any(|token| token.is("rename_all") || token.is("default")) {
            return None;
        }
        let end = after_brackets(tokens, at + 2)?;
        let mut found = Vec::new();
        for field in split_at(&tokens[at + 3..end - 1], ",") {
            let mut rest = field;
            let mut attributes: Vec<&Token> = Vec::new();
            while rest.first().is_some_and(|first| first.is("#")) {
                let after = after_brackets(rest, 1)?;
                attributes.extend(&rest[..after]);
                rest = &rest[after..];
            }
            rest = if rest.first().is_some_and(|first| first.is("pub")) { &rest[1..] } else { rest };
            rest =
                if rest.first().is_some_and(|first| first.is("(")) { &rest[after_brackets(rest, 0)?..] } else { rest };
            let Some((colon, of)) = rest.iter().position(|token| token.is(":")).map(|at| (at, &rest[at + 1..])) else {
                continue;
            };
            let has = |word: &str| attributes.iter().any(|token| token.is(word));
            if has("flatten") {
                return None;
            }
            let renamed = attributes.windows(3).find(|three| three[0].is("rename") && three[1].is("="));
            let column = renamed.and_then(|three| three[2].said()).unwrap_or_else(|| rest[colon - 1].text.clone());
            let optional = has("default") || has("skip") || of.first().is_some_and(|first| first.is("Option"));
            found.push(self.field(column, rest, of, optional));
        }
        Some(found)
    }
}

/// The tokens of the attributes that stand before the item at `at`.
fn attributes_before(tokens: &[Token], at: usize) -> &[Token] {
    let from = tokens[..at].iter().rposition(|token| token.is("}") || token.is(";")).map_or(0, |before| before + 1);
    &tokens[from..at]
}

/// The string `const NAME: &str = "…"` gives `name`.
fn constant_of<'t>(tokens: &'t [Token], name: &str) -> Option<&'t Token> {
    let at = tokens.windows(2).position(|two| (two[0].is("const") || two[0].is("static")) && two[1].is(name));
    let Some(at) = at else { return constant(tokens, name) };
    let equals = tokens[at..].iter().take(8).position(|token| token.is("="))?;
    tokens.get(at + equals + 1).filter(|string| string.kind == Kind::Text)
}

/// Whether a type takes no text, for sure: a number or a `bool`, or an
/// `Option` of one.
fn refuses_text(of: &[Token]) -> bool {
    const KNOWN: [&str; 13] =
        ["bool", "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32", "f64", "usize", "isize"];
    match of {
        [one] => KNOWN.contains(&one.text.as_str()),
        [option, open, one, close] if option.is("Option") && open.is("<") && close.is(">") => {
            KNOWN.contains(&one.text.as_str())
        }
        _ => false,
    }
}

/// Whether a type takes no null, for sure: one of the language's own that is
/// no `Option`.
fn refuses_null(of: &[Token]) -> bool {
    const KNOWN: [&str; 19] = [
        "bool",
        "i8",
        "i16",
        "i32",
        "i64",
        "u8",
        "u16",
        "u32",
        "u64",
        "f32",
        "f64",
        "char",
        "String",
        "Vec",
        "SystemTime",
        "str",
        "usize",
        "isize",
        "HashMap",
    ];
    of.first().is_some_and(|first| KNOWN.contains(&first.text.as_str())) && !of.get(1).is_some_and(|next| next.is("::"))
}
