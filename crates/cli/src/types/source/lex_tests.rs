//! Each language's strings, comments and templates, where a wrong turn
//! would read a program's text as its code.

use super::Language;
use super::lex::{Kind, Piece, Token, tokens};

fn texts(source: &str, language: Language) -> Vec<String> {
    tokens(source, language).iter().filter_map(Token::said).collect()
}

#[test]
fn typescripts_strings_templates_and_patterns_end_where_they_end() {
    let source = "const a = 'it\\'s' // 'not this'\n/* `nor` */ b = a / 2 / 3; \
        c = x.match(/['\"`/]/g) ?? \"\\u{41}\\x42\"\nd = it's\ne = 'end'";
    assert_eq!(texts(source, Language::TypeScript), ["it's", "AB", "end"]);
    let nested = tokens("sql`a ${b ? `c ${d}` : { e: '}' }} f`", Language::TypeScript);
    assert_eq!(nested.len(), 2);
    let pieces: Vec<String> = nested[1]
        .pieces
        .iter()
        .map(|piece| match piece {
            Piece::Text(text) => text.clone(),
            Piece::Hole(inside) => format!("<{}>", inside.len()),
        })
        .collect();
    assert_eq!(pieces, ["a ", "<9>", " f"]);
}

#[test]
fn pythons_strings_keep_their_prefix_and_their_lines() {
    let source = "a = r'\\d' # 'no'\nb = \"\"\"two\n\"lines\" \"\"\"\nc = f'{x!r:>{w}} {{y}}'\nd = b'z'\nprint'e'";
    let found = tokens(source, Language::Python);
    let strings: Vec<&Token> = found.iter().filter(|token| token.kind == Kind::Text).collect();
    assert_eq!(strings[0].said().as_deref(), Some("\\d"));
    assert_eq!(strings[1].said().as_deref(), Some("two\n\"lines\" "));
    assert_eq!((strings[2].said(), strings[2].prefix.as_str(), strings[2].pieces.len()), (None, "f", 3));
    assert!(matches!(&strings[2].pieces[2], Piece::Text(text) if text == " {y}"), "{:?}", strings[2].pieces);
    assert_eq!((strings[3].line, strings[3].column), (5, 4));
}

#[test]
fn gos_and_rusts_raw_strings_comments_and_lifetimes_are_their_own() {
    assert_eq!(texts("a := `it's \\n` + \"b\\n\" // `\nc := '\"'", Language::Go), ["it's \\n", "b\n", "\""]);
    let source = "/* a /* \"b\" */ c */ fn f<'a>(x: &'a str) { \
        r#\"say \"hi\"\"#; '\"'; '\\''; b\"c\"; \"d \\\n   e\"; br\"\\f\" }";
    assert_eq!(texts(source, Language::Rust), ["say \"hi\"", "\"", "'", "c", "d e", "\\f"]);
}

#[test]
fn a_source_cut_anywhere_is_read_to_its_end() {
    let source =
        "x = sql`é ${a(`b ${'c'}`)} d`; r#\"e\"#; '''f'''; f'{g}'; /h[/]\\/i/; \"\\u{1F600}\\x\" /* j /* k */ <l>'";
    for language in [Language::TypeScript, Language::Python, Language::Go, Language::Rust] {
        for (at, _) in source.char_indices() {
            tokens(&source[..at], language);
            tokens(&source[at..], language);
        }
    }
    let deep = "`${".repeat(5000);
    tokens(&deep, Language::TypeScript);
}
