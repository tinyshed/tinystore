//! A program's source cut into words, strings and marks, in TypeScript,
//! Python, Go or Rust: enough to find the calls that carry SQL and the types
//! their rows read into, and no grammar of any of them. Comments go, strings
//! are read to what they say, and a template keeps what its holes hold.

use super::Language;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Word,
    /// A string, whatever its quotes; its text is in its pieces.
    Text,
    Number,
    Mark,
}

#[derive(Clone, Debug)]
pub(super) struct Token {
    pub(super) kind: Kind,
    /// As written, and empty for a string.
    pub(super) text: String,
    pub(super) pieces: Vec<Piece>,
    /// What stands before a string's quotes, as Python's `f`, in small letters.
    pub(super) prefix: String,
    /// A string in backquotes.
    pub(super) ticked: bool,
    pub(super) line: usize,
    /// The characters before it on its line.
    pub(super) column: usize,
    /// The bytes it takes of the source, from `at`.
    pub(super) at: usize,
    pub(super) length: usize,
    /// It is the first of its line.
    pub(super) leads: bool,
}

/// What a string holds: text, and what is written into it where it runs.
#[derive(Clone, Debug)]
pub(super) enum Piece {
    Text(String),
    Hole(Vec<Token>),
}

impl Token {
    pub(super) fn is(&self, text: &str) -> bool {
        self.kind != Kind::Text && self.text == text
    }

    /// What a string says, one with holes giving none.
    pub(super) fn said(&self) -> Option<String> {
        if self.kind != Kind::Text {
            return None;
        }
        let mut said = String::new();
        for piece in &self.pieces {
            let Piece::Text(text) = piece else { return None };
            said.push_str(text);
        }
        Some(said)
    }
}

/// How deep strings may lie in each other's holes: past it the source is read
/// no further. A string nothing closes on its line is read again as marks,
/// twice the work at each depth, and no person writes five.
const DEEPEST: usize = 12;

pub(super) fn tokens(source: &str, language: Language) -> Vec<Token> {
    Lexer { source, at: 0, line: 1, begins: 0, leads: true, language, deep: 0 }.until(None)
}

struct Lexer<'a> {
    source: &'a str,
    at: usize,
    line: usize,
    /// Where the line begins.
    begins: usize,
    leads: bool,
    language: Language,
    deep: usize,
}

impl Lexer<'_> {
    fn rest(&self) -> &str {
        &self.source[self.at..]
    }

    /// Goes past `bytes` more, counting the lines in them.
    fn pass(&mut self, bytes: usize) {
        let passed = &self.source[self.at..self.at + bytes];
        if let Some(last) = passed.rfind('\n') {
            self.line += passed.matches('\n').count();
            self.begins = self.at + last + 1;
            self.leads = true;
        }
        self.at += bytes;
    }

    /// Every token to the source's end, or to the `}` that closes a hole.
    fn until(&mut self, closing: Option<char>) -> Vec<Token> {
        let mut found: Vec<Token> = Vec::new();
        let mut open = 0;
        loop {
            self.pass_blank();
            let Some(first) = self.rest().chars().next() else { return found };
            if closing == Some(first) && open == 0 {
                return found;
            }
            open += i32::from(first == '{') - i32::from(first == '}');
            let (line, column, at, leads) = (self.line, self.column(), self.at, self.leads);
            let token = Token { line, column, at, leads, ..self.blank() };
            self.leads = false;
            let token = match self.string(&token) {
                Some(string) => string,
                None => self.plain(token, first, found.last()),
            };
            found.push(Token { length: self.at - at, ..token });
        }
    }

    fn column(&self) -> usize {
        self.source[self.begins..self.at].chars().count()
    }

    fn blank(&self) -> Token {
        Token {
            kind: Kind::Mark,
            text: String::new(),
            pieces: Vec::new(),
            prefix: String::new(),
            ticked: false,
            line: 0,
            column: 0,
            at: 0,
            length: 0,
            leads: false,
        }
    }

    /// Goes past spaces and comments.
    fn pass_blank(&mut self) {
        loop {
            let rest = self.rest();
            let spaces = rest.find(|each: char| !each.is_whitespace()).unwrap_or(rest.len());
            let after = &rest[spaces..];
            let to_line_end = after.find('\n').unwrap_or(after.len());
            let comment = match self.language {
                Language::Python if after.starts_with('#') => to_line_end,
                Language::Python => 0,
                _ if after.starts_with("//") => to_line_end,
                Language::Rust if after.starts_with("/*") => nested_comment(after),
                _ if after.starts_with("/*") => after[2..].find("*/").map_or(after.len(), |end| end + 4),
                _ => 0,
            };
            if spaces + comment == 0 {
                return;
            }
            self.pass(spaces + comment);
        }
    }

    /// A word, a number or a mark.
    fn plain(&mut self, token: Token, first: char, before: Option<&Token>) -> Token {
        let rest = self.rest();
        let in_word = |each: char| each.is_alphanumeric() || each == '_' || each == '$';
        let (kind, length) = if in_word(first) {
            let length = rest.find(|each| !in_word(each)).unwrap_or(rest.len());
            (if first.is_ascii_digit() { Kind::Number } else { Kind::Word }, length)
        } else {
            let marks = ["...", "=>", "?.", "::", "->", ":="];
            let several = marks.iter().find(|mark| rest.starts_with(**mark)).map(|mark| mark.len());
            (Kind::Mark, several.or_else(|| self.pattern(before)).unwrap_or(first.len_utf8()))
        };
        // `a?.b` reads a member as `a.b` does
        let text = if &rest[..length] == "?." { ".".to_owned() } else { rest[..length].to_owned() };
        self.pass(length);
        Token { kind, text, ..token }
    }

    /// The length of the regular expression that begins here, whose quotes
    /// are no string's: where a value cannot end, a `/` divides nothing.
    fn pattern(&self, before: Option<&Token>) -> Option<usize> {
        let rest = self.rest();
        if self.language != Language::TypeScript || !rest.starts_with('/') {
            return None;
        }
        let ends_a_value = before.is_some_and(|token| match token.kind {
            Kind::Word => !["return", "typeof", "case", "in", "of", "await", "yield"].contains(&token.text.as_str()),
            Kind::Text | Kind::Number => true,
            Kind::Mark => [")", "]", "}"].contains(&token.text.as_str()),
        });
        if ends_a_value {
            return None;
        }
        let (mut in_class, mut escaped) = (false, false);
        for (at, each) in rest.char_indices().skip(1) {
            match each {
                '\n' => return None,
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '[' => in_class = true,
                ']' => in_class = false,
                '/' if !in_class => return Some(at + 1),
                _ => {}
            }
        }
        None
    }

    /// The string that begins here, if one does and ends.
    fn string(&mut self, token: &Token) -> Option<Token> {
        let opening = self.opening()?;
        let (at, line, begins) = (self.at, self.line, self.begins);
        self.pass(opening.length);
        let Some(pieces) = self.pieces(&opening) else {
            // an apostrophe in a page's text, or a quote nothing closes on its line
            (self.at, self.line, self.begins) = (at, line, begins);
            return None;
        };
        self.leads = false;
        let prefix = opening.prefix;
        Some(Token { kind: Kind::Text, pieces, prefix, ticked: opening.quote == "`", ..token.clone() })
    }

    /// The quotes that begin here, with what stands before them.
    fn opening(&self) -> Option<Opening> {
        let rest = self.rest();
        let letters = rest.find(|each: char| !each.is_ascii_alphabetic()).unwrap_or(rest.len());
        let (prefix, quoted) = rest.split_at(letters);
        let prefix = prefix.to_ascii_lowercase();
        let plain = |quote: &str, lines: bool, raw: bool, holes: Holes| {
            let length = letters + quote.len();
            Some(Opening { length, prefix: prefix.clone(), quote: quote.to_owned(), lines, raw, holes })
        };
        match self.language {
            Language::TypeScript if letters > 0 => None,
            Language::TypeScript if quoted.starts_with('`') => plain("`", true, false, Holes::Dollar),
            Language::TypeScript => plain(one_of(quoted, &["'", "\""])?, false, false, Holes::None),
            Language::Go if letters > 0 => None,
            Language::Go if quoted.starts_with('`') => plain("`", true, true, Holes::None),
            Language::Go => plain(one_of(quoted, &["'", "\""])?, false, false, Holes::None),
            Language::Python => {
                let known = letters <= 2 && prefix.chars().all(|each| "rbuft".contains(each));
                let quote = one_of(quoted, &["\"\"\"", "'''", "\"", "'"]).filter(|_| known)?;
                let holes = if prefix.contains(['f', 't']) { Holes::Braces } else { Holes::None };
                plain(quote, quote.len() == 3, prefix.contains('r'), holes)
            }
            Language::Rust => self.opening_in_rust(&prefix, letters),
        }
    }

    fn opening_in_rust(&self, prefix: &str, letters: usize) -> Option<Opening> {
        let quoted = &self.rest()[letters..];
        let opening = |length: usize, quote: String, raw: bool| {
            Some(Opening { length, prefix: prefix.to_owned(), quote, lines: true, raw, holes: Holes::None })
        };
        if ["r", "br", "cr"].contains(&prefix) {
            let hashes = quoted.find(|each| each != '#').unwrap_or(quoted.len());
            if !quoted[hashes..].starts_with('"') {
                return None;
            }
            return opening(letters + hashes + 1, format!("\"{}", "#".repeat(hashes)), true);
        }
        if !["", "b", "c"].contains(&prefix) {
            return None;
        }
        if quoted.starts_with('"') {
            return opening(letters + 1, "\"".to_owned(), false);
        }
        // 'a' is a character, and 'a a lifetime
        let mut inside = quoted.strip_prefix('\'')?.chars();
        let character = inside.next()? == '\\' || inside.next() == Some('\'');
        if character { opening(letters + 1, "'".to_owned(), false) } else { None }
    }

    /// What a string holds, to the quotes that close it and past them, or to
    /// the source's end; none for one its line ends first.
    fn pieces(&mut self, opening: &Opening) -> Option<Vec<Piece>> {
        let mut pieces = Vec::new();
        let mut text = String::new();
        loop {
            let rest = self.rest();
            let closes = rest.starts_with(&opening.quote);
            let Some(first) = rest.chars().next().filter(|_| !closes) else {
                self.pass(if closes { opening.quote.len() } else { 0 });
                pieces.push(Piece::Text(text));
                return Some(pieces);
            };
            if first == '\n' && !opening.lines {
                return None;
            }
            if first == '\\' && !opening.raw {
                let (said, length) = escape(rest);
                text.push_str(&said);
                self.pass(length);
            } else if let Some(length) = opening.holes.begins(rest) {
                pieces.push(Piece::Text(std::mem::take(&mut text)));
                self.pass(length);
                pieces.push(Piece::Hole(self.hole()));
            } else {
                let twice = opening.holes == Holes::Braces && (rest.starts_with("{{") || rest.starts_with("}}"));
                text.push(first);
                self.pass(if twice { 2 } else { first.len_utf8() });
            }
        }
    }

    /// What a hole holds, its `}` passed.
    fn hole(&mut self) -> Vec<Token> {
        if self.deep >= DEEPEST {
            self.pass(self.rest().len());
            return Vec::new();
        }
        self.deep += 1;
        let inside = self.until(Some('}'));
        self.deep -= 1;
        self.pass(usize::from(self.rest().starts_with('}')));
        inside
    }
}

/// The quotes a string opens with, and how it reads.
struct Opening {
    /// The bytes of what opens it: its prefix, a raw string's hashes, its quotes.
    length: usize,
    prefix: String,
    /// What closes it.
    quote: String,
    /// It may run over lines.
    lines: bool,
    /// Its backslashes are its own.
    raw: bool,
    holes: Holes,
}

/// How a string marks a hole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holes {
    None,
    /// `${…}`
    Dollar,
    /// `{…}`, `{{` being a brace.
    Braces,
}

impl Holes {
    fn begins(self, rest: &str) -> Option<usize> {
        match self {
            Holes::Dollar if rest.starts_with("${") => Some(2),
            Holes::Braces if rest.starts_with('{') && !rest.starts_with("{{") => Some(1),
            _ => None,
        }
    }
}

fn one_of<'q>(rest: &str, quotes: &[&'q str]) -> Option<&'q str> {
    quotes.iter().find(|quote| rest.starts_with(**quote)).copied()
}

/// What an escape says, and its length: a letter's own meaning, a code
/// point, nothing for a line's end, and the character itself otherwise.
fn escape(rest: &str) -> (String, usize) {
    let Some(next) = rest[1..].chars().next() else { return (String::new(), 1) };
    let code = |digits: &str, length: usize| {
        let read = u32::from_str_radix(digits, 16).ok().and_then(char::from_u32);
        (read.map(String::from).unwrap_or_default(), length)
    };
    match next {
        'n' => ("\n".to_owned(), 2),
        't' => ("\t".to_owned(), 2),
        'r' => ("\r".to_owned(), 2),
        '0' => ("\0".to_owned(), 2),
        // a string goes on past a line's end, the spaces that begin the next one left out
        '\n' => {
            let after = &rest[2..];
            (String::new(), 2 + after.find(|each: char| !each.is_whitespace()).unwrap_or(after.len()))
        }
        'x' => rest.get(2..4).map_or((String::new(), 2), |digits| code(digits, 4)),
        'u' if rest[2..].starts_with('{') => match rest.find('}') {
            Some(end) => code(&rest[3..end], end + 1),
            None => (String::new(), 2),
        },
        'u' => rest.get(2..6).map_or((String::new(), 2), |digits| code(digits, 6)),
        other => (other.to_string(), 1 + other.len_utf8()),
    }
}

/// The length of a comment that may hold others.
fn nested_comment(rest: &str) -> usize {
    let (mut at, mut open) = (0, 0);
    while at < rest.len() {
        let here = &rest[at..];
        if here.starts_with("/*") {
            (at, open) = (at + 2, open + 1);
        } else if here.starts_with("*/") {
            (at, open) = (at + 2, open - 1);
            if open == 0 {
                return at;
            }
        } else {
            at += here.chars().next().map_or(1, char::len_utf8);
        }
    }
    rest.len()
}
