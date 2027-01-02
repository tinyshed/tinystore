//! Go's statements: the SDK's generic calls, `sqldb.All[Note](ctx, db, "…")`,
//! a database's `Exec`, and the pieces a batch is given, `sqldb.SQL("…")`;
//! and the structs their rows read into.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::lex::{Kind, Token};
use super::{Field, Files, Found, Reads, Sql, after_brackets, constant, on_a_database, split_at, written};

/// The package's functions that take a runner and a statement after the
/// context.
const OF_THE_PACKAGE: [&str; 6] = ["All", "One", "Scalar", "Each", "Columns", "Describe"];

pub(super) fn statements(files: &mut Files, path: &Path) -> Found {
    let mut found = Found::default();
    let Some(tokens) = files.tokens(path) else { return found };
    let mut source = Source { files, path: path.to_owned(), tokens: Rc::clone(&tokens) };
    for at in 2..tokens.len() {
        if !tokens[at - 1].is(".") || tokens[at].kind != Kind::Word {
            continue;
        }
        let of_the_package = tokens[at - 2].is("sqldb");
        if of_the_package && OF_THE_PACKAGE.contains(&tokens[at].text.as_str()) {
            source.call(at, 2, &mut found);
        } else if tokens[at].is("Exec") && !of_the_package {
            source.call(at, 1, &mut found);
        } else if tokens[at].is("Batch") {
            source.batch(at + 1, &mut found);
        }
    }
    found
}

struct Source<'f> {
    files: &'f mut Files,
    path: PathBuf,
    tokens: Rc<Vec<Token>>,
}

impl Source<'_> {
    /// The call whose name is at `at`, its statement its argument `place`.
    fn call(&mut self, at: usize, place: usize, found: &mut Found) {
        let tokens = Rc::clone(&self.tokens);
        let mut open = at + 1;
        let mut of = None;
        if tokens.get(open).is_some_and(|next| next.is("[")) {
            let Some(after) = after_brackets(&tokens, open) else { return };
            of = Some(&tokens[open + 1..after - 1]);
            open = after;
        }
        let Some(end) = tokens.get(open).filter(|next| next.is("(")).and_then(|_| after_brackets(&tokens, open)) else {
            return;
        };
        let given = split_at(&tokens[open + 1..end - 1], ",");
        let Some(statement @ [first, ..]) = given.get(place).copied() else { return };
        let scalar = tokens[at].is("Scalar");
        let doubt = place == 1 && !on_a_database(&tokens, at);
        found.take(first, self.text(statement).map(|sql| sql.doubted(doubt)), || match of {
            Some(of) if !scalar => self.row(of),
            _ => Reads::Unsaid,
        });
    }

    fn batch(&mut self, open: usize, found: &mut Found) {
        let tokens = Rc::clone(&self.tokens);
        let Some(end) = tokens.get(open).filter(|next| next.is("(")).and_then(|_| after_brackets(&tokens, open)) else {
            return;
        };
        for at in open..end.saturating_sub(2) {
            if tokens[at].is("SQL") && tokens[at + 1].is("(") && tokens[at + 2].kind == Kind::Text {
                let Some(closing) = after_brackets(&tokens, at + 1) else { continue };
                let statement = split_at(&tokens[at + 2..closing - 1], ",")[0];
                found.take(&statement[0], self.text(statement), || Reads::Unsaid);
            }
        }
    }

    /// The SQL of an argument: a string, strings joined with `+`, or a
    /// constant of this file.
    fn text(&self, argument: &[Token]) -> Option<Sql> {
        let mut text = String::new();
        for part in split_at(argument, "+") {
            let [one] = part else { return None };
            let string = if one.kind == Kind::Word { constant(&self.tokens, &one.text)? } else { one };
            text.push_str(&string.said()?);
        }
        Some(Sql { text, unsure: false })
    }

    /// The fields of the struct `of` names, of this file or of another of its
    /// package.
    fn row(&mut self, of: &[Token]) -> Reads {
        let [name] = of else { return Reads::Unsaid };
        if let Some(fields) = fields(&self.tokens, &name.text, &self.path) {
            return Reads::Row(fields);
        }
        for path in beside(&self.path) {
            if let Some(tokens) = self.files.tokens(&path)
                && let Some(fields) = fields(&tokens, &name.text, &path)
            {
                return Reads::Row(fields);
            }
        }
        Reads::Unsaid
    }
}

/// The other files of the package the file at `path` is of.
fn beside(path: &Path) -> Vec<PathBuf> {
    let folder = path.parent().map(std::fs::read_dir).and_then(Result::ok);
    let mut found: Vec<PathBuf> = folder.into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    found.retain(|each| each != path && each.extension().is_some_and(|extension| extension == "go"));
    found.sort();
    found
}

/// The fields of the struct `name`, by the columns they read: a `db` tag's
/// name, a `json` tag's, or the field's in snake case. None for one that
/// holds another struct's fields. Null reads as a field's zero value, so no
/// field refuses it.
fn fields(tokens: &[Token], name: &str, path: &Path) -> Option<Vec<Field>> {
    let at = tokens
        .windows(4)
        .position(|four| four[0].is("type") && four[1].is(name) && four[2].is("struct") && four[3].is("{"))?;
    let end = after_brackets(tokens, at + 3)?;
    let mut found = Vec::new();
    for line in lines(&tokens[at + 4..end - 1]) {
        let tag = line.last().and_then(Token::said).unwrap_or_default();
        let names = line.iter().take_while(|token| token.kind == Kind::Word || token.is(","));
        let names: Vec<&Token> = names.filter(|token| token.kind == Kind::Word).collect();
        let typed = if line.iter().any(|token| token.is(",")) { names.len() - 1 } else { 1 };
        if line.len() < 2 || line[1].is(".") || names.is_empty() {
            return None;
        }
        let type_at = line.iter().rposition(|token| token.is(",")).map_or(1, |comma| comma + 2);
        for field in &names[..typed.min(names.len())] {
            let exported = field.text.starts_with(char::is_uppercase);
            let tagged = ["db", "json"].iter().find_map(|key| tag_of(&tag, key));
            let column = tagged.unwrap_or_else(|| snake(&field.text));
            if exported && column != "-" {
                let of =
                    if line.last().is_some_and(|last| last.kind == Kind::Text) { line.len() - 1 } else { line.len() };
                found.push(Field {
                    column,
                    written: written(&line[..of]),
                    file: path.to_owned(),
                    line: field.line,
                    refuses_null: false,
                    refuses_text: refuses_text(&line[type_at.min(of)..of]),
                    optional: false,
                });
            }
        }
    }
    Some(found)
}

fn lines(body: &[Token]) -> Vec<&[Token]> {
    let mut begins: Vec<usize> = Vec::new();
    let mut depth = 0;
    for (at, token) in body.iter().enumerate() {
        if depth == 0 && (token.leads || at == 0) {
            begins.push(at);
        }
        depth += i32::from(token.is("{") || token.is("(")) - i32::from(token.is("}") || token.is(")"));
    }
    begins.push(body.len());
    begins.windows(2).map(|two| &body[two[0]..two[1]]).filter(|line| !line.is_empty()).collect()
}

/// Whether a field's type takes no text, for sure: a number or a `bool`, or
/// a pointer to one. A struct, a map or a slice reads the text as JSON.
fn refuses_text(of: &[Token]) -> bool {
    const KNOWN: [&str; 13] = [
        "bool", "int", "int8", "int16", "int32", "int64", "uint", "uint8", "uint16", "uint32", "uint64", "float32",
        "float64",
    ];
    match of {
        [one] => KNOWN.contains(&one.text.as_str()),
        [pointer, one] => pointer.is("*") && KNOWN.contains(&one.text.as_str()),
        _ => false,
    }
}

/// The name a struct's tag gives under `key`: `db:"user_id"`.
fn tag_of(tag: &str, key: &str) -> Option<String> {
    let after = tag.split(&format!("{key}:\"")).nth(1)?;
    let name = after.split(['"', ',']).next()?;
    (!name.is_empty()).then(|| name.to_owned())
}

/// A field's name as a column names it, as the SDK reads one: `AuthorID` is
/// `author_id`, and `TS` is `ts`.
pub(in super::super) fn snake(name: &str) -> String {
    let letters: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (at, letter) in letters.iter().enumerate() {
        if at > 0 && letter.is_uppercase() {
            let before = letters[at - 1];
            let lower_after = letters.get(at + 1).is_some_and(|next| next.is_lowercase());
            if before.is_lowercase() || before.is_ascii_digit() || before.is_uppercase() && lower_after {
                out.push('_');
            }
        }
        out.extend(letter.to_lowercase());
    }
    out
}
