def edit(path, pairs):
    s = open(path, encoding='utf-8').read()
    for old, new in pairs:
        assert old in s, (path, old[:70])
        s = s.replace(old, new, 1)
    open(path, 'w', encoding='utf-8', newline='\n').write(s)

edit('crates/tinystore/Cargo.toml', [
("""# a search's words and a document's: text in NFKC and its words by Unicode's
# rules, and Russian's Snowball stems, the one language search-plan measured
# a stem to help. Pinned, as search-plan measured them: a release that reads
# text otherwise reads every index again
unicode-normalization = { version = "=0.1.25", optional = true, default-features = false, features = ["std"] }
unicode-segmentation = { version = "=1.12.0", optional = true }
rust-stemmers = { version = "=1.2.0", optional = true }
""",
"""# a search's words and a document's: text in NFKC and its words by Unicode's
# rules. Neither is pinned, since an exact version here binds the graph of
# every program that links search: an index keeps the Unicode its words were
# read by, and reads itself again when another is linked
unicode-normalization = { version = "0.1.25", optional = true, default-features = false, features = ["std"] }
unicode-segmentation = { version = "1.12", optional = true }
# Russian's Snowball stems, the one language search-plan measured a stem to
# help. Pinned, since the crate says no version of its stems: one that stems
# otherwise raises the analysis' version with it
rust-stemmers = { version = "=1.2.0", optional = true }
"""),
])

edit('crates/tinystore/src/search/analyzer.rs', [
("""/// The analysis an index's words were read with. A release that reads text
/// otherwise raises it, and an index of an older one is read again.
pub(crate) const VERSION: u32 = 1;
""",
"""/// The analysis an index's words were read with. A release that reads text
/// otherwise raises it, and an index of an older one is read again.
pub(crate) const VERSION: u32 = 1;

/// The Unicode an index's words were read by, each a version as
/// `[major, minor, patch]`. A later one reads the text of an earlier alike
/// but for the letters it added and the few it moved, so an index of
/// another is whole, and reads itself again to find those too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Unicode {
    /// Of the rules that cut text into words, unicode-segmentation's.
    pub(crate) words: [u32; 3],
    /// Of NFKC and the marks, unicode-normalization's.
    pub(crate) nfkc: [u32; 3],
    /// Of the letters, the digits and their lower case, the compiler's.
    pub(crate) letters: [u32; 3],
}

impl Unicode {
    /// What every release up to v0.11.0 was built with, which an index that
    /// names none was read by.
    pub(crate) const RELEASED: Unicode = Unicode { words: [16, 0, 0], nfkc: [17, 0, 0], letters: [17, 0, 0] };

    /// What this build reads text by.
    pub(crate) fn linked() -> Unicode {
        let (words, nfkc, letters) =
            (unicode_segmentation::UNICODE_VERSION, unicode_normalization::UNICODE_VERSION, char::UNICODE_VERSION);
        Unicode {
            words: [words.0 as u32, words.1 as u32, words.2 as u32],
            nfkc: [nfkc.0.into(), nfkc.1.into(), nfkc.2.into()],
            letters: [letters.0.into(), letters.1.into(), letters.2.into()],
        }
    }
}
"""),
])

edit('crates/tinystore/src/search/settings.rs', [
("""//! changes them. An index without layouts keeps no `layouts`, and a
//! release before them reads past the key.
//!
//! ```text
//! {"fields":[{"path":"title","weight":2.0,"number":0}],"next_field":1,"typo_tolerance":true,"analysis":1,
""",
"""//! changes them. An index without layouts keeps no `layouts`, and a
//! release before them reads past the key, as one before `unicode` does past
//! it: an index without it was read by what those releases were built with.
//!
//! ```text
//! {"fields":[{"path":"title","weight":2.0,"number":0}],"next_field":1,"typo_tolerance":true,"analysis":1,
//!  "unicode":{"words":[16,0,0],"nfkc":[17,0,0],"letters":[17,0,0]},
"""),
("""    pub(crate) analysis: u32,
    pub(crate) vectors: Option<Vectors>,
    pub(crate) hybrid: Hybrid,
    pub(crate) table: Option<Table>,
}
""",
"""    pub(crate) analysis: u32,
    pub(crate) unicode: Unicode,
    pub(crate) vectors: Option<Vectors>,
    pub(crate) hybrid: Hybrid,
    pub(crate) table: Option<Table>,
}
"""),
("""            analysis: analyzer::VERSION,
            vectors: wanted.dimensions.map(""",
"""            analysis: analyzer::VERSION,
            unicode: Unicode::linked(),
            vectors: wanted.dimensions.map("""),
("""    /// read again, as do words read by another release. Other vectors than""",
"""    /// read again, as do words read by another release; words read by
    /// another Unicode are read again too, but an index rebuilt by hand
    /// goes on serving them until its `reindex`. Other vectors than"""),
("""        if self.analysis != analyzer::VERSION {
            rebuild.needs("words read by another release".to_owned());
        }
""",
"""        if self.analysis != analyzer::VERSION {
            rebuild.needs("words read by another release".to_owned());
        }
        if self.unicode != Unicode::linked() {
            rebuild.cleans("words read by another Unicode".to_owned(), documents);
            if documents == 0 {
                changed.unicode = Unicode::linked();
            }
        }
"""),
("""            && self.analysis == other.analysis
            && self.table == other.table""",
"""            && self.analysis == other.analysis
            && self.unicode == other.unicode
            && self.table == other.table"""),
("""            "analysis": self.analysis,
""",
"""            "analysis": self.analysis,
            "unicode": { "words": self.unicode.words, "nfkc": self.unicode.nfkc, "letters": self.unicode.letters },
"""),
("""            analysis: number(&settings["analysis"])?,
            vectors,""",
"""            analysis: number(&settings["analysis"])?,
            unicode: unicode_of(&settings["unicode"]).ok_or_else(broken)?,
            vectors,"""),
("""impl Hybrid {
    fn of(wanted: &Wanted) -> Hybrid {""",
"""/// The Unicode an index's settings name; what the releases before the key
/// were built with when they name none.
fn unicode_of(kept: &Value) -> Option<Unicode> {
    if kept.is_null() {
        return Some(Unicode::RELEASED);
    }
    let version = |key: &str| -> Option<[u32; 3]> {
        let parts: Vec<u32> = kept[key].as_array()?.iter().map(|part| part.as_u64()?.try_into().ok()).collect::<Option<_>>()?;
        parts.try_into().ok()
    };
    Some(Unicode { words: version("words")?, nfkc: version("nfkc")?, letters: version("letters")? })
}

impl Hybrid {
    fn of(wanted: &Wanted) -> Hybrid {"""),
("""use super::analyzer;
""",
"""use super::analyzer::{self, Unicode};
"""),
])
print('ok')
