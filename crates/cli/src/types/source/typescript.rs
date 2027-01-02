//! TypeScript's and JavaScript's statements: the SDK's tagged templates,
//! ``db.all<Note>`select …` ``, its calls with text, and the pieces a batch is
//! given; and the interfaces and type literals their rows read into.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::lex::{Kind, Piece, Token};
use super::{
    CALLS, Field, Files, Found, Reads, Sql, after_brackets, after_generic, constant, on_a_database, split_at, written,
};

pub(super) fn statements(files: &mut Files, path: &Path) -> Found {
    let mut found = Found::default();
    let Some(tokens) = files.tokens(path) else { return found };
    let mut source = Source { files, path: path.to_owned(), tokens: Rc::clone(&tokens) };
    for at in 1..tokens.len() {
        let called = tokens[at - 1].is(".") && tokens[at].kind == Kind::Word;
        if called && tokens[at].is("batch") {
            source.batch(at, &mut found);
        } else if called && CALLS.contains(&tokens[at].text.as_str()) {
            source.call(at, &mut found);
        }
    }
    found
}

/// What a type may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Takes {
    Null,
    Text,
}

/// One file being read, and the others its types come from.
struct Source<'f> {
    files: &'f mut Files,
    path: PathBuf,
    tokens: Rc<Vec<Token>>,
}

impl Source<'_> {
    /// The call whose name is at `at`: what it is given, and its rows' type.
    fn call(&mut self, at: usize, found: &mut Found) {
        let tokens = Rc::clone(&self.tokens);
        let generic = tokens.get(at + 1).filter(|next| next.is("<")).and_then(|_| after_generic(&tokens, at + 1));
        let given = generic.unwrap_or(at + 1);
        let row = generic.map(|after| at + 2..after - 1);
        let Some(next) = tokens.get(given) else { return };
        let (token, sql) = if next.kind == Kind::Text && next.ticked {
            (next, self.template(next, given, 0))
        } else if next.is("(") {
            let Some(first) = tokens.get(given + 1) else { return };
            // another library's `all`, as Promise's, takes no text
            let known = first.kind == Kind::Text || generic.is_some() && !receiver_is(&tokens, at, "Promise");
            if !known || first.is(")") {
                return;
            }
            let doubt = generic.is_none() && !on_a_database(&tokens, at);
            (first, self.argument(given + 1).map(|sql| sql.doubted(doubt)))
        } else {
            return;
        };
        let scalar = tokens[at].is("scalar");
        found.take(token, sql, || match row {
            Some(row) if scalar => self.value(&tokens[row], at),
            Some(row) => self.row(&tokens[row], at),
            None => Reads::Unsaid,
        });
    }

    /// The pieces of SQL a batch lists; one built before is its own to check.
    fn batch(&mut self, at: usize, found: &mut Found) {
        let tokens = Rc::clone(&self.tokens);
        let Some(end) = tokens.get(at + 1).filter(|next| next.is("(")).and_then(|_| after_brackets(&tokens, at + 1))
        else {
            return;
        };
        for at in at + 1..end - 1 {
            if tokens[at].is("sql") && tokens[at + 1].kind == Kind::Text && tokens[at + 1].ticked {
                let sql = self.template(&tokens[at + 1], at + 1, 0);
                found.take(&tokens[at + 1], sql, || Reads::Unsaid);
            }
        }
    }

    /// The text a call is given as its first argument at `at`.
    fn argument(&self, at: usize) -> Option<Sql> {
        let first = &self.tokens[at];
        let after = self.tokens.get(at + 1)?;
        let text = if first.is("sql") && after.kind == Kind::Text && after.ticked {
            return self.template(after, at + 1, 0);
        } else if first.kind == Kind::Word && (after.is(",") || after.is(")")) {
            constant(&self.tokens, &first.text)?
        } else if first.kind == Kind::Text {
            first
        } else {
            return None;
        };
        // text and text again are one; text and anything else is built
        let mut said = text.said()?;
        let mut next = at + 1;
        while self.tokens.get(next)?.is("+") {
            said.push_str(&self.tokens.get(next + 1)?.said()?);
            next += 2;
        }
        let ends = self.tokens[next].is(",") || self.tokens[next].is(")");
        ends.then_some(Sql { text: said, unsure: false })
    }

    /// A tagged template's SQL: a value is a `?`, and a piece of SQL known
    /// beside it is its text. `at` is where the template stands.
    fn template(&self, template: &Token, at: usize, deep: usize) -> Option<Sql> {
        let mut sql = Sql::default();
        for piece in &template.pieces {
            match piece {
                Piece::Text(text) => sql.text.push_str(text),
                Piece::Hole(inside) => {
                    let hole = self.hole(inside, at, deep)?;
                    sql.text.push_str(&hole.text);
                    sql.unsure |= hole.unsure;
                }
            }
        }
        Some(sql)
    }

    /// What a template's hole writes into it.
    fn hole(&self, inside: &[Token], at: usize, deep: usize) -> Option<Sql> {
        let value = |unsure: bool| Some(Sql { text: "?".to_owned(), unsure });
        match inside {
            _ if deep > 8 => value(true),
            [tag, template] if tag.is("sql") && template.ticked => self.template(template, at, deep + 1),
            [tag, dot, helper, ..] if tag.is("sql") && dot.is(".") => match helper.text.as_str() {
                "list" => Some(Sql { text: "(select value from json_each(?))".to_owned(), unsure: false }),
                "json" => value(false),
                // a name or a condition chosen as the program runs
                _ => value(true),
            },
            [literal] if matches!(literal.kind, Kind::Text | Kind::Number) => value(false),
            [name] if name.kind == Kind::Word => match self.piece_named(&name.text, at) {
                Some((template, at)) => self.template(template, at, deep + 1),
                None => value(true),
            },
            _ => value(true),
        }
    }

    /// The template `const name = sql`…`` gives `name`, the nearest before
    /// `at`, and where it stands.
    fn piece_named(&self, name: &str, at: usize) -> Option<(&Token, usize)> {
        let from = (3..at.min(self.tokens.len())).rev().find(|from| {
            let before = &self.tokens[from - 3..*from];
            before[0].is("const") && before[1].is(name) && before[2].is("=")
        })?;
        let ended = self.tokens.get(from + 2).is_none_or(|next| next.leads || next.is(";") || next.is("}"));
        let (tag, template) = (self.tokens.get(from)?, self.tokens.get(from + 1)?);
        (tag.is("sql") && template.ticked && ended).then_some((template, from + 1))
    }

    /// The type a scalar reads into.
    fn value(&mut self, of: &[Token], at: usize) -> Reads {
        let Some(first) = of.first() else { return Reads::Unsaid };
        Reads::Value(Field {
            column: String::new(),
            written: written(of),
            file: self.path.clone(),
            line: first.line,
            refuses_null: self.refuses(Takes::Null, of, at, 0),
            refuses_text: self.refuses(Takes::Text, of, at, 0),
            optional: false,
        })
    }

    /// The fields of a row's type: a type literal's, or those of an
    /// interface or a type of this file or of one it imports from.
    fn row(&mut self, of: &[Token], at: usize) -> Reads {
        self.fields(of, at, 0).map_or(Reads::Unsaid, Reads::Row)
    }

    fn fields(&mut self, of: &[Token], at: usize, deep: usize) -> Option<Vec<Field>> {
        match of {
            _ if deep > 8 => None,
            [open, inside @ .., close] if open.is("{") && close.is("}") => self.members(inside, at),
            [name] if name.kind == Kind::Word => match self.declared(&name.text, at)? {
                Declared::Here { body, at, .. } => {
                    let tokens = Rc::clone(&self.tokens);
                    self.fields(&tokens[body], at, deep + 1)
                }
                Declared::There { path, name } => {
                    self.there(&path)?.exported(&name, deep + 1, |source, of, at| source.fields(of, at, deep + 1))
                }
            },
            _ => None,
        }
    }

    /// Each field of a type's body; none for one with a key of any name.
    fn members(&mut self, inside: &[Token], at: usize) -> Option<Vec<Field>> {
        let mut fields = Vec::new();
        for member in members(inside) {
            let member = if member.first()?.is("readonly") && member.len() > 2 { &member[1..] } else { member };
            let name = match &member[0] {
                quoted if quoted.kind == Kind::Text => quoted.said()?,
                word if word.kind == Kind::Word => word.text.clone(),
                _ => return None,
            };
            let optional = member.get(1).is_some_and(|mark| mark.is("?"));
            // anything but a colon is a method, which no row has
            member.get(1 + usize::from(optional)).filter(|mark| mark.is(":"))?;
            let of = &member[2 + usize::from(optional)..];
            fields.push(Field {
                column: name,
                written: written(member),
                file: self.path.clone(),
                line: member[0].line,
                refuses_null: self.refuses(Takes::Null, of, at, 0),
                refuses_text: self.refuses(Takes::Text, of, at, 0),
                optional,
            });
        }
        Some(fields)
    }

    /// Whether a type takes no `what`, for sure: every part of a union is a
    /// type that takes none. A null beside them takes no text.
    fn refuses(&mut self, what: Takes, of: &[Token], at: usize, deep: usize) -> bool {
        let of = if of.first().is_some_and(|first| first.is("|")) { &of[1..] } else { of };
        let none = |part: &[Token]| matches!(part, [one] if one.is("null") || one.is("undefined"));
        let mut parts = split_at(of, "|");
        if what == Takes::Text {
            parts.retain(|part| !none(part));
        }
        !of.is_empty() && !parts.is_empty() && parts.into_iter().all(|part| self.part_refuses(what, part, at, deep))
    }

    fn part_refuses(&mut self, what: Takes, part: &[Token], at: usize, deep: usize) -> bool {
        const NEITHER: [&str; 7] = ["number", "boolean", "bigint", "true", "false", "Date", "object"];
        // a text column may hold bytes all the same
        const NO_NULL: [&str; 3] = ["string", "Uint8Array", "Buffer"];
        let known = |name: &str| NEITHER.contains(&name) || what == Takes::Null && NO_NULL.contains(&name);
        match part {
            _ if deep > 8 => false,
            [one] if one.kind == Kind::Word => known(&one.text) || self.named_refuses(what, &one.text, at, deep),
            [one] => one.kind == Kind::Number || what == Takes::Null && one.kind == Kind::Text,
            [.., open, close] if open.is("[") && close.is("]") => true,
            [open, .., close] if open.is("{") && close.is("}") => true,
            [list, open, .., close] if open.is("<") && close.is(">") => list.is("Array") || list.is("Record"),
            _ => false,
        }
    }

    fn named_refuses(&mut self, what: Takes, name: &str, at: usize, deep: usize) -> bool {
        let refuses = match self.declared(name, at) {
            Some(Declared::Here { interface: true, .. }) => Some(true),
            Some(Declared::Here { body, at, .. }) => {
                let tokens = Rc::clone(&self.tokens);
                Some(self.refuses(what, &tokens[body], at, deep + 1))
            }
            Some(Declared::There { path, name }) => self.there(&path).and_then(|mut there| {
                there.exported(&name, deep + 1, |source, of, at| Some(source.refuses(what, of, at, deep + 1)))
            }),
            None => None,
        };
        refuses.unwrap_or(false)
    }

    fn there(&mut self, path: &Path) -> Option<Source<'_>> {
        let tokens = self.files.tokens(path)?;
        Some(Source { files: self.files, path: path.to_owned(), tokens })
    }

    /// What `read` makes of the type `name` this file declares at its top, or
    /// passes on from another.
    fn exported<T>(
        &mut self,
        name: &str,
        deep: usize,
        read: impl FnOnce(&mut Source<'_>, &[Token], usize) -> Option<T>,
    ) -> Option<T> {
        if deep > 8 {
            return None;
        }
        match self.declared(name, usize::MAX)? {
            Declared::Here { body, at, .. } => {
                let tokens = Rc::clone(&self.tokens);
                read(self, &tokens[body], at)
            }
            Declared::There { path, name } => {
                let mut there = self.there(&path)?;
                let tokens = Rc::clone(&there.tokens);
                match there.declared(&name, usize::MAX)? {
                    Declared::Here { body, at, .. } => read(&mut there, &tokens[body], at),
                    // a second file that passes it on again is not followed
                    Declared::There { .. } => None,
                }
            }
        }
    }

    /// Where the type `name`, as the place `at` sees it, is declared: the
    /// nearest block around that place, or the file it is imported from.
    fn declared(&self, name: &str, at: usize) -> Option<Declared> {
        let tokens = &self.tokens;
        let mut nearest: Option<(usize, Declared)> = None;
        for (place, two) in tokens.windows(2).enumerate() {
            let interface = two[0].is("interface");
            if !(interface || two[0].is("type")) || !two[1].is(name) {
                continue;
            }
            let (from, to) = block_around(tokens, place);
            let sees = at == usize::MAX && from == 0 || from <= at && at < to;
            if sees && nearest.as_ref().is_none_or(|(nearer, _)| *nearer <= from) {
                nearest = self.body(place, interface).map(|declared| (from, declared)).or(nearest);
            }
        }
        nearest.map(|(_, declared)| declared).or_else(|| self.imported(name))
    }

    /// The body of the type declared at `place`; one with parameters, or an
    /// interface that takes more from another, is not read.
    fn body(&self, place: usize, interface: bool) -> Option<Declared> {
        let tokens = &self.tokens;
        let next = tokens.get(place + 2)?;
        if interface {
            let end = next.is("{").then(|| after_brackets(tokens, place + 2)).flatten()?;
            return Some(Declared::Here { body: place + 2..end, at: place, interface });
        }
        if !next.is("=") {
            return None;
        }
        let mut end = place + 3;
        while let Some(token) = tokens.get(end) {
            let goes_on = end == place + 3
                || !token.leads
                || token.is("|")
                || ["|", "=", "&"].contains(&tokens[end - 1].text.as_str());
            if token.is(";") || !goes_on {
                break;
            }
            end = if token.is("{") || token.is("(") || token.is("[") { after_brackets(tokens, end)? } else { end + 1 };
        }
        Some(Declared::Here { body: place + 3..end, at: place, interface })
    }

    /// The file `name` is imported from, or passed on from, by a path, and
    /// its name there.
    fn imported(&self, name: &str) -> Option<Declared> {
        let tokens = &self.tokens;
        for at in (1..tokens.len()).filter(|at| tokens[*at].is("from")) {
            let Some(path) = tokens.get(at + 1).and_then(Token::said).filter(|path| path.starts_with('.')) else {
                continue;
            };
            let Some(open) = tokens[..at].iter().rposition(|before| before.is("{")) else { continue };
            if !tokens.get(at - 1).is_some_and(|before| before.is("}")) || !token_begins_a_list(tokens, open) {
                continue;
            }
            for item in split_at(&tokens[open + 1..at - 1], ",") {
                let item = if item.first().is_some_and(|first| first.is("type")) { &item[1..] } else { item };
                let (there, here) = match item {
                    [one] => (one, one),
                    [there, as_, here] if as_.is("as") => (there, here),
                    _ => continue,
                };
                if here.is(name) {
                    return Some(Declared::There { path: self.beside(&path)?, name: there.text.clone() });
                }
            }
        }
        None
    }

    /// The source a relative import names: as written, with an extension,
    /// or the `index.ts` of a folder.
    fn beside(&self, import: &str) -> Option<PathBuf> {
        let asked = joined(self.path.parent()?, import);
        let written = asked.extension().and_then(|extension| extension.to_str()).unwrap_or_default();
        let mut tried = vec![asked.clone()];
        if matches!(written, "js" | "mjs" | "jsx") {
            tried.extend([asked.with_extension("ts"), asked.with_extension("tsx"), asked.with_extension("mts")]);
        }
        let with = |ending: &str| PathBuf::from(format!("{}{ending}", asked.display()));
        tried.extend([with(".ts"), with(".tsx"), with(".mts"), asked.join("index.ts")]);
        tried.into_iter().find(|path| path.is_file())
    }
}

/// `import` from `folder`, each `.` and `..` of it followed, so that a file
/// is known by one path whoever imports it.
fn joined(folder: &Path, import: &str) -> PathBuf {
    let mut path = folder.to_owned();
    for part in import.split('/') {
        match part {
            "." | "" => {}
            ".." if path.file_name().is_some() => _ = path.pop(),
            part => path.push(part),
        }
    }
    path
}

/// Where a type is declared.
enum Declared {
    Here {
        /// The tokens of its body, an interface's braces among them.
        body: std::ops::Range<usize>,
        at: usize,
        interface: bool,
    },
    There {
        path: PathBuf,
        name: String,
    },
}

/// Whether the `{` at `open` begins what an import or an export names.
fn token_begins_a_list(tokens: &[Token], open: usize) -> bool {
    let before = tokens[..open].iter().rev().take(4);
    before.take_while(|token| !token.is(";")).any(|token| token.is("import") || token.is("export"))
}

/// The block the token at `place` stands in, from its `{` to its `}`; the
/// whole file for one in no block.
fn block_around(tokens: &[Token], place: usize) -> (usize, usize) {
    let mut depth = 0;
    for at in (0..place).rev() {
        depth += i32::from(tokens[at].is("}")) - i32::from(tokens[at].is("{"));
        if depth < 0 {
            return (at, after_brackets(tokens, at).unwrap_or(tokens.len()));
        }
    }
    (0, usize::MAX)
}

/// Whether the call at `at` is a member of `name`: `Promise.all`.
fn receiver_is(tokens: &[Token], at: usize, name: &str) -> bool {
    at >= 2 && tokens[at - 2].is(name)
}

/// A type's members: `;` and `,` end one, and so does a line's end that
/// leaves no type open.
fn members(inside: &[Token]) -> Vec<&[Token]> {
    let mut found = Vec::new();
    let mut from = 0;
    let mut at = 0;
    while at < inside.len() {
        let token = &inside[at];
        let goes_on = |mark: &Token| ["|", "&", ":", "=>"].contains(&mark.text.as_str());
        let ends = token.is(";") || token.is(",");
        let ended = at > from && token.leads && !goes_on(token) && !goes_on(&inside[at - 1]);
        if ends || ended {
            found.push(&inside[from..at]);
            from = at + usize::from(ends);
        }
        at = match token.text.as_str() {
            "{" | "(" | "[" => after_brackets(inside, at).unwrap_or(inside.len()),
            "<" => after_generic(inside, at).unwrap_or(inside.len()),
            _ => at + 1,
        };
    }
    found.push(&inside[from..]);
    found.retain(|member| !member.is_empty());
    found
}
