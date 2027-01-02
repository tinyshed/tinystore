//! SQL's text cut into its tokens, its comments among them: what the store
//! reads of a statement or a migration that SQLite does not say of it.

use std::borrow::Cow;

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A keyword or a name as written: `select`, `files`.
    Word,
    /// A name in `"…"`, `` `…` `` or `[…]`.
    Quoted,
    /// A string, `'…'`.
    Text,
    /// A blob, `x'…'`.
    Blob,
    Number,
    /// A value a call gives: `?`, `?2`, `:id`, `@id` or `$id`.
    Value,
    /// An operator or punctuation, `->>` and `||` as one.
    Mark,
    /// `-- …` to its line's end, or `/* … */`.
    Comment,
}

/// A token, and the byte of the text it begins at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Token<'a> {
    pub(crate) kind: Kind,
    pub(crate) text: &'a str,
    pub(crate) at: usize,
}

impl<'a> Token<'a> {
    /// Whether it is the keyword `word`, or the mark.
    pub(crate) fn is(&self, word: &str) -> bool {
        matches!(self.kind, Kind::Word | Kind::Mark) && self.text.eq_ignore_ascii_case(word)
    }

    pub(crate) fn is_any(&self, words: &[&str]) -> bool {
        words.iter().any(|word| self.is(word))
    }

    /// The name it stands for, without its quotes; none for a token that
    /// names nothing. SQLite takes a string for a name too, as an alias.
    pub(crate) fn name(&self) -> Option<Cow<'a, str>> {
        match self.kind {
            Kind::Word => Some(Cow::Borrowed(self.text)),
            Kind::Quoted | Kind::Text => {
                let (quote, rest) = self.text.split_at(1);
                let closing = if quote == "[" { "]" } else { quote };
                let inner = rest.strip_suffix(closing).unwrap_or(rest);
                Some(if quote == "[" { Cow::Borrowed(inner) } else { undoubled(inner, quote) })
            }
            _ => None,
        }
    }

    pub(crate) fn ends(&self) -> usize {
        self.at + self.text.len()
    }
}

fn undoubled<'a>(inner: &'a str, quote: &str) -> Cow<'a, str> {
    let twice = quote.repeat(2);
    if inner.contains(&twice) { Cow::Owned(inner.replace(&twice, quote)) } else { Cow::Borrowed(inner) }
}

/// Every token of `text`, in its order.
pub(crate) fn tokens(text: &str) -> Vec<Token<'_>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(first) = text[at..].chars().next() {
        if first.is_whitespace() {
            at += first.len_utf8();
            continue;
        }
        let (kind, length) = token_at(&text[at..]);
        found.push(Token { kind, text: &text[at..at + length], at });
        at += length;
    }
    found
}

/// The marks of more than one character, a longer one before its beginning.
const MARKS: [&str; 10] = ["->>", "->", "||", "<=", ">=", "<>", "!=", "==", "<<", ">>"];

/// The kind and the length of the token `rest` begins with.
fn token_at(rest: &str) -> (Kind, usize) {
    let bytes = rest.as_bytes();
    let second = bytes.get(1).copied().unwrap_or(0);
    match bytes[0] {
        b'-' if second == b'-' => (Kind::Comment, rest.find('\n').unwrap_or(rest.len())),
        b'/' if second == b'*' => (Kind::Comment, rest[2..].find("*/").map_or(rest.len(), |end| end + 4)),
        b'\'' => (Kind::Text, quoted(bytes, b'\'')),
        quote @ (b'"' | b'`') => (Kind::Quoted, quoted(bytes, quote)),
        b'[' => (Kind::Quoted, rest.find(']').map_or(rest.len(), |end| end + 1)),
        b'x' | b'X' if second == b'\'' => (Kind::Blob, 1 + quoted(&bytes[1..], b'\'')),
        b'0'..=b'9' => (Kind::Number, number(bytes)),
        b'.' if second.is_ascii_digit() => (Kind::Number, number(bytes)),
        b'?' => (Kind::Value, 1 + run(&bytes[1..], |byte| byte.is_ascii_digit())),
        b':' | b'@' | b'$' if in_a_word(second) => (Kind::Value, 1 + run(&bytes[1..], in_a_word)),
        first if in_a_word(first) => (Kind::Word, run(bytes, in_a_word)),
        _ => (Kind::Mark, MARKS.iter().find(|mark| rest.starts_with(**mark)).map_or(1, |mark| mark.len())),
    }
}

/// Whether SQLite takes a byte inside a name: every byte of a character past
/// ASCII is one.
fn in_a_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80
}

fn run(bytes: &[u8], takes: impl Fn(u8) -> bool) -> usize {
    bytes.iter().position(|byte| !takes(*byte)).unwrap_or(bytes.len())
}

/// The length of a quoted run, a doubled quote inside it kept.
fn quoted(bytes: &[u8], quote: u8) -> usize {
    let mut at = 1;
    while at < bytes.len() {
        if bytes[at] != quote {
            at += 1;
        } else if bytes.get(at + 1) == Some(&quote) {
            at += 2;
        } else {
            return at + 1;
        }
    }
    bytes.len()
}

/// The length of a number: `12`, `0x1F`, `1.5e-3`.
fn number(bytes: &[u8]) -> usize {
    let mut at = run(bytes, |byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'_');
    let signed = matches!(bytes.get(at), Some(b'+' | b'-')) && matches!(bytes[at - 1], b'e' | b'E');
    if signed && !bytes.starts_with(b"0x") && !bytes.starts_with(b"0X") {
        at += 1 + run(&bytes[at + 1..], |byte| byte.is_ascii_digit());
    }
    at
}

/// A script's statements in their order, each from its first word to the `;`
/// that ends it, as SQLite runs them one after another: a trigger's own end
/// with it, and a comment that stands alone is none.
pub(crate) fn statements(script: &str) -> Vec<&str> {
    let all: Vec<Token<'_>> = tokens(script).into_iter().filter(|token| token.kind != Kind::Comment).collect();
    let mut found = Vec::new();
    let mut from = 0;
    for (at, token) in all.iter().enumerate() {
        if !token.is(";") {
            continue;
        }
        let statement = &all[from..at];
        if statement.is_empty() {
            from = at + 1;
        } else if !makes_a_trigger(statement) || ends_a_trigger(statement) {
            found.push(&script[statement[0].at..token.ends()]);
            from = at + 1;
        }
    }
    if let Some(first) = all.get(from) {
        found.push(script[first.at..].trim_end());
    }
    found
}

fn makes_a_trigger(statement: &[Token<'_>]) -> bool {
    let words = statement.iter().skip(1).find(|token| !token.is_any(&["temp", "temporary"]));
    statement[0].is("create") && words.is_some_and(|word| word.is("trigger"))
}

/// Whether the trigger's body ended: its `end` follows the `;` of the body's
/// last statement, where a `case`'s follows a value.
fn ends_a_trigger(statement: &[Token<'_>]) -> bool {
    matches!(statement, [.., before, last] if before.is(";") && last.is("end"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_cut_as_sqlite_cuts_it() {
        let text = "select a->>'$.x', \"b \"\"c\", [d e], x'ff', 1.5e-3||?2 -- it's\n/* ; */ from é where id<>:id";
        let cut: Vec<(Kind, &str)> = tokens(text).iter().map(|token| (token.kind, token.text)).collect();
        use Kind::{Blob, Comment, Mark, Number, Quoted, Text, Value, Word};
        let expected = [
            (Word, "select"),
            (Word, "a"),
            (Mark, "->>"),
            (Text, "'$.x'"),
            (Mark, ","),
            (Quoted, "\"b \"\"c\""),
            (Mark, ","),
            (Quoted, "[d e]"),
            (Mark, ","),
            (Blob, "x'ff'"),
            (Mark, ","),
            (Number, "1.5e-3"),
            (Mark, "||"),
            (Value, "?2"),
            (Comment, "-- it's"),
            (Comment, "/* ; */"),
            (Word, "from"),
            (Word, "é"),
            (Word, "where"),
            (Word, "id"),
            (Mark, "<>"),
            (Value, ":id"),
        ];
        assert_eq!(cut, expected);
    }

    #[test]
    fn a_script_is_cut_at_the_ends_of_its_statements_and_a_triggers_body_stays_whole() {
        let trigger = "create trigger t after insert on a begin
            update a set b = case when new.b is null then 1 else new.b end; delete from c; end;";
        let script =
            format!("-- additive\n;create table a (b text default ';'); {trigger}\n -- the last\n drop table c -- ;");
        assert_eq!(statements(&script), ["create table a (b text default ';');", trigger, "drop table c -- ;"]);
        assert!(statements("-- nothing\n ; /* ; */").is_empty());
    }

    #[test]
    fn a_name_loses_its_quotes_and_a_text_cut_short_ends_the_run() {
        let names: Vec<_> = tokens("\"b \"\"c\" [d e] `f` g").iter().map(|token| token.name().unwrap()).collect();
        assert_eq!(names, ["b \"c", "d e", "f", "g"]);
        for short in ["'", "\"", "[", "x'", "/*", "--", "'it''s", "1e+", ":", "$"] {
            let all = tokens(short);
            assert_eq!(all.last().map(Token::ends), Some(short.len()), "{short}");
            assert!(all.iter().all(|token| token.name().is_none_or(|name| name.len() <= short.len())));
        }
    }
}
