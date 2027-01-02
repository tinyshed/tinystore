//! Writes the catalogue of reasons and of gone names as each language's
//! table: a reason's code and its fix in that language, which an error looks
//! up by the reason it carries.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::catalogue::{Gone, Language, Reason};

const FROM: &str = "Written by crates/protocol from protocol/errors.catalogue; `just protocol` writes it again.";
const GONE_FROM: &str = "Written by crates/protocol from protocol/gone.catalogue; `just protocol` writes it again.";

pub(crate) fn rust(reasons: &[Reason]) -> String {
    let mut out = format!("// {FROM}\n\nuse crate::ErrorKind;\nuse crate::reason::Reason;\n");
    for reason in reasons {
        let (kind, code) = (rust_kind(&reason.code), &reason.code);
        let _ = write!(
            out,
            "\n/// {}.\npub const {}: Reason = Reason {{\n    name: {:?},\n    kind: {kind},\n    code: {code:?},\n    \
             bound: {},\n    fix: {},\n    command: {},\n}};\n",
            capital(&reason.why),
            constant(&reason.name),
            reason.name,
            rust_option(reason.bound.as_ref()),
            rust_option(reason.fixes.get(&Language::Rust)),
            rust_option(reason.command.as_ref()),
        );
    }
    out.push_str("\n/// Every reason of the catalogue, in its order.\npub const ALL: &[Reason] = &[\n");
    for reason in reasons {
        let _ = writeln!(out, "    {},", constant(&reason.name));
    }
    out.push_str("];\n");
    out
}

fn rust_option(text: Option<&String>) -> String {
    text.map_or_else(|| "None".to_owned(), |text| format!("Some({text:?})"))
}

/// The kind a code is in Rust; the two codes only a connection gives are an
/// internal error there, as the client reads them.
fn rust_kind(code: &str) -> String {
    match code {
        "unimplemented" | "permission" => "ErrorKind::Internal".to_owned(),
        code => format!("ErrorKind::{}", pascal(code)),
    }
}

pub(crate) fn typescript(reasons: &[Reason]) -> String {
    let met: Vec<&Reason> = met_in(reasons, Language::TypeScript);
    let mut out = format!("// {FROM}\n\nimport type {{ Code }} from '../errors.ts'\n\n");
    out.push_str("/** What a reason says of its error: its class, by its code, and what to write instead. */\n");
    out.push_str("export interface Remedy {\n\treadonly code: Code\n\treadonly fix: string\n}\n\n");
    out.push_str("/** Every reason an error may carry, and its fix. */\nexport const reasons = {\n");
    for reason in &met {
        let fix = &reason.fixes[&Language::TypeScript];
        let _ = writeln!(out, "\t/** {}. */", capital(&reason.why));
        let _ = writeln!(out, "\t{}: {{", typescript_text(&reason.name));
        let _ = writeln!(out, "\t\tcode: {},", typescript_text(&reason.code));
        if fix.contains("${") {
            out.push_str("\t\t// biome-ignore lint/suspicious/noTemplateCurlyInString: the fix shows a template\n");
        }
        let _ = writeln!(out, "\t\tfix: {},", typescript_text(fix));
        out.push_str("\t},\n");
    }
    out.push_str("} as const satisfies Record<string, Remedy>\n\n");
    out.push_str("/** The name of a mistake a program's author can act on: `tx/bypassed`. */\n");
    out.push_str("export type Reason = keyof typeof reasons\n");
    out
}

/// A text in the quotes biome gives it: single ones, unless it holds more
/// single than double.
fn typescript_text(text: &str) -> String {
    let (single, double) = (text.matches('\'').count(), text.matches('"').count());
    let quote = if single > double { '"' } else { '\'' };
    let escaped = text.replace('\\', "\\\\").replace(quote, &format!("\\{quote}"));
    format!("{quote}{escaped}{quote}")
}

pub(crate) fn python(reasons: &[Reason]) -> String {
    let met: Vec<&Reason> = met_in(reasons, Language::Python);
    let mut out = format!("\"\"\"Every reason an error may carry, and its fix.\n\n{FROM}\n\"\"\"\n\n");
    out.push_str("# ruff: noqa: E501\n# fmt: off\nfrom __future__ import annotations\n\n");
    out.push_str("from typing import Literal, NamedTuple\n\nReason = Literal[\n");
    for reason in &met {
        let _ = writeln!(out, "    {:?},", reason.name);
    }
    out.push_str("]\n\"\"\"The name of a mistake a program's author can act on: ``tx/bypassed``.\"\"\"\n\n\n");
    out.push_str("class Remedy(NamedTuple):\n    \"\"\"What a reason says of its error: its class, by its code, and what to write instead.\"\"\"\n\n");
    out.push_str("    code: str\n    fix: str\n\n\nreasons: dict[str, Remedy] = {\n");
    for reason in &met {
        let fix = &reason.fixes[&Language::Python];
        let _ = writeln!(out, "    # {}.", capital(&reason.why));
        let _ = writeln!(out, "    {:?}: Remedy({:?}, {}),", reason.name, reason.code, python_text(fix));
    }
    out.push_str("}\n");
    out
}

/// A text in double quotes, or in single ones where it holds double alone, as
/// the SDK's lint asks.
fn python_text(text: &str) -> String {
    match text.contains('"') && !text.contains('\'') {
        true => format!("'{}'", text.replace('\\', "\\\\")),
        false => format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")),
    }
}

pub(crate) fn go(reasons: &[Reason]) -> String {
    let met: Vec<&Reason> = met_in(reasons, Language::Go);
    let mut out = format!("// Code generated by crates/protocol; DO NOT EDIT.\n// {FROM}\n\npackage core\n");
    for reason in &met {
        let name = go_name(&reason.name);
        let _ = write!(out, "\n// {name}: {}.\nconst {name} = {:?}\n", reason.why, reason.name);
    }
    out.push_str("\n// remedies says of each reason its error's kind and what to write instead.\n");
    out.push_str("var remedies = map[string]remedy{\n");
    for reason in &met {
        let (name, kind) = (go_name(&reason.name), go_kind(&reason.code));
        let fix = go_text(&reason.fixes[&Language::Go]);
        let _ = write!(out, "\t{name}: {{\n\t\tkind: {kind},\n\t\tfix:  {fix},\n\t}},\n");
    }
    out.push_str("}\n");
    out
}

fn go_text(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn go_kind(code: &str) -> String {
    match code {
        "permission" => "PermissionDenied".to_owned(),
        code => pascal(code),
    }
}

pub(crate) fn go_name(reason: &str) -> String {
    format!("Reason{}", pascal(reason))
}

/// The gone names of one language as its SDK answers them, by who had them.
fn answered(gone: &[Gone], language: Language) -> BTreeMap<&str, Vec<(&str, &Gone)>> {
    let mut owners: BTreeMap<&str, Vec<(&str, &Gone)>> = BTreeMap::new();
    for each in gone.iter().filter(|each| !each.changed) {
        if let Some((owner, name)) = each.names.get(&language).and_then(|name| name.rsplit_once('.')) {
            owners.entry(owner).or_default().push((name, each));
        }
    }
    owners
}

pub(crate) fn gone_typescript(gone: &[Gone]) -> String {
    let owners = answered(gone, Language::TypeScript);
    let mut out = format!("// {GONE_FROM}\n\n");
    out.push_str("/** A public name that left: the release that no longer has it, and what to write now. */\n");
    out.push_str("export interface Gone {\n\treadonly since: string\n\treadonly fix: string\n}\n\n");
    out.push_str("/** The names that left, by who had them: `gone.limits.querySeries`. */\nexport const gone = {\n");
    for (owner, names) in &owners {
        let _ = writeln!(out, "\t{owner}: {{");
        for (name, each) in names {
            let _ = writeln!(out, "\t\t{name}: {{\n\t\t\tsince: {},", typescript_text(&each.since));
            let _ = writeln!(out, "\t\t\tfix: {},\n\t\t}},", typescript_text(&each.fix));
        }
        out.push_str("\t},\n");
    }
    out.push_str("} as const satisfies Record<string, Record<string, Gone>>\n");
    for (owner, names) in &owners {
        let _ = write!(out, "\n/** What an editor says of the names `{owner}` no longer has. */\n");
        let _ = writeln!(out, "export interface Gone{} {{", pascal(owner));
        for (name, each) in names {
            let _ =
                writeln!(out, "\t/** @deprecated gone since {}. {} */\n\treadonly {name}: never", each.since, each.fix);
        }
        out.push_str("}\n");
    }
    out
}

pub(crate) fn gone_python(gone: &[Gone]) -> String {
    let mut out = format!("\"\"\"The public names that left, by who had them.\n\n{GONE_FROM}\n\"\"\"\n\n");
    out.push_str(
        "# ruff: noqa: E501\n# fmt: off\nfrom __future__ import annotations\n\nfrom typing import NamedTuple\n\n\n",
    );
    out.push_str(
        "class Gone(NamedTuple):\n    \"\"\"The release that no longer has a name, and what to write now.\"\"\"\n\n",
    );
    out.push_str("    since: str\n    fix: str\n\n\ngone: dict[str, dict[str, Gone]] = {\n");
    for (owner, names) in answered(gone, Language::Python) {
        let _ = writeln!(out, "    {owner:?}: {{");
        for (name, each) in names {
            let _ = writeln!(out, "        {name:?}: Gone({:?}, {}),", each.since, python_text(&each.fix));
        }
        out.push_str("    },\n");
    }
    out.push_str("}\n");
    out
}

fn met_in(reasons: &[Reason], language: Language) -> Vec<&Reason> {
    reasons.iter().filter(|reason| reason.fixes.contains_key(&language)).collect()
}

/// `tx/new-handle` as `TxNewHandle`.
fn pascal(name: &str) -> String {
    let words = name.split(|char: char| !char.is_ascii_alphanumeric());
    words.map(capital).collect()
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_ascii_uppercase().to_string() + chars.as_str()).unwrap_or_default()
}

/// `tx/new-handle` as `TX_NEW_HANDLE`.
pub(crate) fn constant(name: &str) -> String {
    name.replace(|char: char| !char.is_ascii_alphanumeric(), "_").to_ascii_uppercase()
}
