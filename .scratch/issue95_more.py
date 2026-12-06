def edit(path, pairs):
    s = open(path, encoding='utf-8').read()
    for old, new in pairs:
        assert old in s, (path, old[:70])
        s = s.replace(old, new, 1)
    open(path, 'w', encoding='utf-8', newline='\n').write(s)

edit('crates/tinystore/src/search/settings.rs', [
("""    fn with_vectors(dimensions: usize, vector_weight: Option<f64>, rerank: bool) -> Wanted {""",
"""    #[test]
    fn words_read_by_another_unicode_are_read_again_and_no_index_rebuilt_by_hand_is_refused_for_them() {
        let asked = wanted(&[("title", 1.0)]);
        let settings = Settings::new(&asked);
        assert_eq!(settings.unicode, Unicode::linked());
        let other = Settings { unicode: Unicode { words: [15, 1, 0], ..Unicode::linked() }, ..settings.clone() };
        assert_eq!(Settings::from_json(&other.to_json()).unwrap(), other, "an index keeps what read its words");
        let changed = other.change(&asked, 3).unwrap();
        let read_again = Asked { why: "words read by another Unicode".to_owned(), needed: false };
        assert_eq!((changed.rebuild, changed.settings.unicode), (Some(read_again), other.unicode));
        assert!(!other.reads_as(&settings), "rows read beside by this build are not the index's own");
        let empty = other.change(&asked, 0).unwrap();
        assert_eq!((empty.rebuild, empty.settings.unicode), (None, Unicode::linked()), "no words to read again");
    }

    #[test]
    fn an_index_that_names_no_unicode_was_read_by_what_the_releases_before_the_key_were_built_with() {
        let settings = Settings::new(&wanted(&[("title", 1.0)]));
        let mut kept: Value = serde_json::from_str(&settings.to_json()).unwrap();
        kept.as_object_mut().unwrap().remove("unicode");
        assert_eq!(Settings::from_json(&kept.to_string()).unwrap().unicode, Unicode::RELEASED);
        kept["unicode"] = json!({ "words": [16, 0], "nfkc": [17, 0, 0], "letters": [17, 0, 0] });
        assert!(Settings::from_json(&kept.to_string()).is_err(), "a version of two parts is no version");
    }

    /// The workspace's lockfile decides what a release reads text by. This
    /// fails when it moves: every index a release wrote then reads itself
    /// again at its first open, which the release's notes say before the
    /// versions here follow.
    #[test]
    fn a_release_reads_text_by_the_unicode_the_release_before_it_did() {
        let (words, nfkc) = (Unicode::linked().words, Unicode::linked().nfkc);
        assert_eq!((words, nfkc), ([16, 0, 0], [17, 0, 0]));
    }

    fn with_vectors(dimensions: usize, vector_weight: Option<f64>, rerank: bool) -> Wanted {"""),
])

edit('docs/guides/search/rebuilds.md', [
("""| a table's index's table or key                         | the new table read beside, then switched in                      |
""",
"""| a table's index's table or key                         | the new table read beside, then switched in                      |
| a build that reads text by another Unicode version     | read again in the background, then switched in                   |
"""),
("""New vector dimensions mean a new model,""",
"""An index keeps the Unicode version its words were cut by. TinyStore's own
packages change it only with a release whose notes say so. A Rust program
that links the crate chooses the versions of `unicode-segmentation` and
`unicode-normalization` itself, and its compiler brings its own tables: when
one of them moves to another Unicode version, each index reads itself again
at its next open. Until it has, a search may miss a word with a letter the
new version reads differently, and nothing else changes. An index opened
with `rebuild: 'manual'` keeps serving and waits for `reindex`.

New vector dimensions mean a new model,"""),
])

edit('AGENTS.md', [
("""  unicode-normalization, unicode-segmentation and rust-stemmers, pinned, for
  a search's words,""",
"""  unicode-normalization and unicode-segmentation, whose Unicode an index keeps, and rust-stemmers, pinned, for
  a search's words,"""),
])
print('ok')
