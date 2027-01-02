//! Python's statements: the SDK's calls with text, `db.all(Note, "select …")`,
//! and the pieces a batch is given, `sql("…")`; and the dataclasses and
//! TypedDicts their rows read into.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::lex::{Kind, Piece, Token};
use super::{CALLS, Field, Files, Found, Reads, Sql, after_brackets, constant, on_a_database, split_at, written};

pub(super) fn statements(files: &mut Files, path: &Path) -> Found {
    let mut found = Found::default();
    let Some(tokens) = files.tokens(path) else { return found };
    let mut source = Source { files, path: path.to_owned(), tokens: Rc::clone(&tokens) };
    for at in 1..tokens.len().saturating_sub(1) {
        let called = tokens[at - 1].is(".") && tokens[at].kind == Kind::Word && tokens[at + 1].is("(");
        if called && tokens[at].is("batch") {
            source.batch(at + 1, &mut found);
        } else if called && CALLS.contains(&tokens[at].text.as_str()) {
            source.call(at, &mut found);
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
    /// The call whose name is at `at`, given a statement, or a type and then
    /// a statement.
    fn call(&mut self, at: usize, found: &mut Found) {
        let tokens = Rc::clone(&self.tokens);
        let Some(end) = after_brackets(&tokens, at + 1) else { return };
        let given: Vec<&[Token]> = split_at(&tokens[at + 2..end - 1], ",").into_iter().map(unwrapped).collect();
        let text = |argument: &&[Token]| argument.first().is_some_and(|first| first.kind == Kind::Text);
        let (of, statement) = match given[..] {
            [first, ..] if text(&first) => (None, first),
            [of, second, ..] if text(&second) => (Some(of), second),
            [of, [name], ..] | [of @ [name], ..] if constant(&tokens, &name.text).is_some() => {
                (Some(of).filter(|of| !std::ptr::eq(*of, std::slice::from_ref(name))), std::slice::from_ref(name))
            }
            _ => return,
        };
        let doubt = of.is_none() && !on_a_database(&tokens, at);
        let sql = self.text(statement).map(|sql| sql.doubted(doubt));
        let scalar = tokens[at].is("scalar");
        found.take(&statement[0], sql, || match of {
            Some(of) if scalar => self.value(of),
            Some(of) => self.row(of),
            None => Reads::Unsaid,
        });
    }

    fn batch(&mut self, open: usize, found: &mut Found) {
        let tokens = Rc::clone(&self.tokens);
        let Some(end) = after_brackets(&tokens, open) else { return };
        for at in open..end.saturating_sub(2) {
            if !tokens[at].is("sql") || !tokens[at + 1].is("(") || tokens[at + 2].kind != Kind::Text {
                continue;
            }
            let statement = unwrapped(&tokens[at..end]);
            found.take(&statement[0], self.text(statement), || Reads::Unsaid);
        }
    }

    /// The SQL of an argument: one string, or several side by side, which
    /// are one. An f-string's holes write text, and a t-string's are values.
    fn text(&self, argument: &[Token]) -> Option<Sql> {
        if let [name] = argument
            && name.kind == Kind::Word
        {
            let text = constant(&self.tokens, &name.text)?.said()?;
            return Some(Sql { text, unsure: false });
        }
        let mut sql = Sql::default();
        for string in argument {
            if string.kind != Kind::Text {
                return None;
            }
            for piece in &string.pieces {
                match piece {
                    Piece::Text(text) => sql.text.push_str(text),
                    Piece::Hole(_) if string.prefix.contains('t') => {
                        sql.text.push('?');
                        sql.unsure = true;
                    }
                    Piece::Hole(_) => return None,
                }
            }
        }
        Some(sql)
    }

    fn value(&self, of: &[Token]) -> Reads {
        let Some(first) = of.first() else { return Reads::Unsaid };
        let refuses_null = refuses_null(of) && !self.declares(&first.text);
        let (file, line) = (self.path.clone(), first.line);
        Reads::Value(Field {
            column: String::new(),
            written: written(of),
            file,
            line,
            refuses_null,
            refuses_text: refuses_text(of),
            optional: false,
        })
    }

    /// The fields of the class `of` names, of this file or of the one it
    /// imports it from.
    fn row(&mut self, of: &[Token]) -> Reads {
        let [name] = of else { return Reads::Unsaid };
        let here = fields(&self.tokens, &name.text, &self.path);
        let fields = here.or_else(|| {
            let (path, name) = self.imported(&name.text)?;
            fields(&self.files.tokens(&path)?, &name, &path)
        });
        fields.map_or(Reads::Unsaid, Reads::Row)
    }

    /// Whether the file gives `name` a meaning of its own, as
    /// `Title = str | None`.
    fn declares(&self, name: &str) -> bool {
        let named = |two: &[Token]| (two[0].is("type") || two[0].is("class")) && two[1].is(name);
        self.tokens.windows(2).any(|two| named(two) || two[0].is(name) && two[0].leads && two[1].is("="))
    }

    /// The file a `from .models import Note` takes `name` from, and its name
    /// there.
    fn imported(&self, name: &str) -> Option<(PathBuf, String)> {
        let tokens = &self.tokens;
        for at in (0..tokens.len()).filter(|at| tokens[*at].is("from") && tokens[*at].leads) {
            let Some(length) = tokens[at..].iter().position(|token| token.is("import")) else { break };
            let (module, listed) = (&tokens[at + 1..at + length], at + length + 1);
            let bracketed = tokens.get(listed).is_some_and(|open| open.is("("));
            let end = if bracketed {
                after_brackets(tokens, listed)? - 1
            } else {
                tokens[listed..].iter().position(|token| token.leads).map_or(tokens.len(), |next| listed + next)
            };
            for item in split_at(&tokens[listed + usize::from(bracketed)..end], ",") {
                let (there, here) = match item {
                    [one] => (one, one),
                    [there, as_, here] if as_.is("as") => (there, here),
                    _ => continue,
                };
                if here.is(name) {
                    return Some((self.module(module)?, there.text.clone()));
                }
            }
        }
        None
    }

    /// The file a module's name leads to: a relative one from this file's
    /// folder, any other from a folder above it that holds it.
    fn module(&self, module: &[Token]) -> Option<PathBuf> {
        let dots: usize =
            module.iter().map(|token| if token.text.starts_with('.') { token.text.len() } else { 0 }).sum();
        let relative = module.first().is_some_and(|first| first.text.starts_with('.'));
        let names = module.iter().filter(|token| token.kind == Kind::Word).map(|token| token.text.as_str());
        let within: PathBuf = names.clone().collect();
        let inner_dots = names.count().saturating_sub(1);
        let source = |folder: &Path| {
            let found = [folder.join(&within).with_extension("py"), folder.join(&within).join("__init__.py")];
            found.into_iter().find(|path| path.is_file())
        };
        let folder = self.path.parent()?;
        if relative {
            return source(folder.ancestors().nth(dots - inner_dots - 1)?);
        }
        folder.ancestors().take(8).find_map(source)
    }
}

/// The text a piece of SQL is given, `sql("select …", id)`; any other
/// argument as it is.
fn unwrapped(argument: &[Token]) -> &[Token] {
    match argument {
        [tag, open, text, ..] if tag.is("sql") && open.is("(") && text.kind == Kind::Text => {
            let closing = after_brackets(argument, 1).map_or(argument.len(), |after| after - 1);
            split_at(&argument[2..closing], ",")[0]
        }
        _ => argument,
    }
}

/// The annotated fields of the class `name`, in the file at `path`; none for
/// one that takes more from a class of the program's.
fn fields(tokens: &[Token], name: &str, path: &Path) -> Option<Vec<Field>> {
    let at = tokens.windows(2).position(|two| two[0].is("class") && two[1].is(name))?;
    let class = &tokens[at];
    let mut next = at + 2;
    if tokens.get(next)?.is("(") {
        let end = after_brackets(tokens, next)?;
        let bases = &tokens[next + 1..end - 1];
        let known = ["TypedDict", "typing", "NamedTuple", "BaseModel", "pydantic", ".", ",", "total", "=", "True"];
        if !bases.iter().all(|base| known.contains(&base.text.as_str())) {
            return None;
        }
        next = end;
    }
    let body = tokens.get(next..).filter(|rest| rest.first().is_some_and(|colon| colon.is(":")))?;
    let inside = body[1..].iter().position(|token| token.leads && token.column <= class.column);
    let body = &body[1..inside.map_or(body.len(), |inside| inside + 1)];
    Some(lines(body).into_iter().filter_map(|line| field(line, path)).collect())
}

/// The field a line of a class annotates, `name: str = ""`; none for a
/// method, a text or a `ClassVar`.
fn field(line: &[Token], path: &Path) -> Option<Field> {
    let [name, colon, of @ ..] = line else { return None };
    let parts = split_at(of, "=");
    let of = parts[0];
    let first = of.first()?;
    if name.kind != Kind::Word || !colon.is(":") || first.is("ClassVar") {
        return None;
    }
    Some(Field {
        column: name.text.clone(),
        written: format!("{}: {}", name.text, written(of)),
        file: path.to_owned(),
        line: name.line,
        refuses_null: refuses_null(of),
        refuses_text: refuses_text(of),
        optional: parts.len() > 1 || first.is("NotRequired"),
    })
}

/// A class's body by its own lines, a bracket's lines in one, and a method's
/// body left out.
fn lines(body: &[Token]) -> Vec<&[Token]> {
    let Some(indent) = body.iter().find(|token| token.leads).map(|token| token.column) else { return vec![body] };
    let begins: Vec<usize> =
        (0..body.len()).filter(|at| body[*at].leads && body[*at].column == indent).chain([body.len()]).collect();
    begins.windows(2).map(|two| &body[two[0]..two[1]]).collect()
}

/// Whether an annotation takes no `None`, for sure: types of Python's own,
/// and none of them `Any`.
fn refuses_null(of: &[Token]) -> bool {
    const KNOWN: [&str; 12] =
        ["str", "int", "float", "bool", "bytes", "datetime", "UUID", "uuid", "list", "dict", "set", "tuple"];
    split_at(of, "|").into_iter().all(|part| match part {
        [one] => KNOWN.contains(&one.text.as_str()),
        [first, open, .., close] if open.is("[") && close.is("]") => KNOWN.contains(&first.text.as_str()),
        [module, dot, one] if dot.is(".") => module.is("uuid") && one.is("UUID") || module.is("datetime"),
        _ => false,
    })
}

/// Whether an annotation takes no text, for sure: a number or a `bool`, a
/// `None` beside it or not. A list, a `dict` or a class reads the text as JSON.
fn refuses_text(of: &[Token]) -> bool {
    let parts = split_at(of, "|").into_iter().filter(|part| !matches!(part, [none] if none.is("None")));
    let mut parts = parts.peekable();
    let number = |part: &[Token]| matches!(part, [one] if ["int", "float", "bool"].iter().any(|known| one.is(known)));
    parts.peek().is_some() && parts.all(number)
}
