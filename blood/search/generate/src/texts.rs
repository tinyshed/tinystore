//! Random texts of awkward letters, and the words the Rust analyzer finds.
//!
//! A line is a text, then its normal form, then each word as `text` or
//! `text>stem`, all in hex and with spaces between, so any character survives.

use crate::analyzer::{normalize, words};

/// Letters that change length, join their neighbours or end a word.
const PIECES: &[&str] = &[
    "a", "Z", "e", "и", "к", "ω", " ", " ", " ", ",", "'", "-", "\n", "\r", "4", "\u{301}", "\u{306}", "\u{307}",
    "\u{308}", "\u{200d}", "ﬁ", "ﬃ", "İ", "ё", "Ё", "Ａ", "ｂ", "é", "Å", "\u{212b}", "ǅ", "ẞ", "ß", "ά", "\u{2126}",
    "ŉ", "ǰ", "½", "㎏", "Ⅻ", "\u{1100}", "\u{1161}", "\u{11a8}", "가", "世", "界", "タ", "ส", "\u{e31}", "क",
    "\u{94d}", "ष", "\u{b47}", "\u{b3e}", "👍", "🏽", "🇷", "🇺", "Я", "й", "ї", "Ґ", "ة", "ـ", "\u{5d0}", "\u{5b8}",
    "\u{651}", "x", "Q", "7", ".", ":", "_", "\"", "«", "—", "\u{5d1}", "\u{323}", "\u{1ea5}", "\u{e33}", "\u{1000}",
    "\u{1039}", "\u{17d2}", "\u{1780}", "カ", "ｶ", "ﾞ", "\u{3099}", "は",
];

/// Russian beginnings and endings, so that the stemmer meets each of its rules.
const STARTS: &[&str] = &["", "к", "ко", "работ", "красив", "дела", "сме", "учи", "длин", "постро", "ненадежн", "ю", "ст", "прост"];
const ENDS: &[&str] = &[
    "", "а", "я", "ившись", "вшись", "ывшись", "ив", "ыв", "в", "вши", "ему", "ыми", "ий", "ого", "ющ", "ем", "нн",
    "ующ", "ся", "сь", "ла", "ете", "йте", "ейте", "нно", "ено", "ешь", "ю", "ую", "ость", "ост", "ейш", "ейше", "ь",
    "иями", "ией", "ов", "и", "н", "е", "ый", "ая", "щ", "ли", "ть", "ить", "ет", "ует",
];

pub fn print(count: usize) {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for round in 0..count {
        let text = match round % 3 {
            0 => (0..random.below(24)).map(|_| random.pick(PIECES)).collect::<String>(),
            1 => (0..1 + random.below(4)).map(|_| word(&mut random)).collect::<Vec<_>>().join(" "),
            _ => (0..1 + random.below(8)).filter_map(|_| any_char(&mut random)).collect::<String>(),
        };
        let found: Vec<String> = words(&text)
            .into_iter()
            .map(|word| match word.stem {
                Some(stem) => format!("{}>{}", hex(&word.text), hex(&stem)),
                None => hex(&word.text),
            })
            .collect();
        println!("{} {} {}", hex(&text), hex(&normalize(&text)), found.join(" "));
    }
}

fn word(random: &mut Random) -> String {
    let endings: String = (0..1 + random.below(3)).map(|_| random.pick(ENDS)).collect();
    format!("{}{endings}", random.pick(STARTS))
}

/// Any character at all, those of the scripts below U+3000 more often, and a
/// letter beside it now and then.
fn any_char(random: &mut Random) -> Option<String> {
    let most = if random.below(3) == 0 { 0x32000 } else { 0x3000 };
    let c = char::from_u32(random.below(most) as u32)?;
    Some(if random.below(3) == 0 { format!("a{c}я") } else { c.to_string() })
}

/// The bytes in hex, `-` for none.
fn hex(text: &str) -> String {
    if text.is_empty() { "-".to_owned() } else { text.bytes().map(|byte| format!("{byte:02x}")).collect() }
}

/// SplitMix64, so that a run gives the same texts again.
struct Random(u64);

impl Random {
    fn below(&mut self, most: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (mixed ^ (mixed >> 31)) % most
    }

    fn pick(&mut self, of: &'static [&'static str]) -> &'static str {
        of[self.below(of.len() as u64) as usize]
    }
}
