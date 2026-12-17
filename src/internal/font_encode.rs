//! Characters back to a simple font's codes — the inverse of the
//! `byte -> glyph name -> Unicode` chain §9.10.2 describes.
//!
//! TARGET-LAYER COMPOSITION, not an anchored primitive. It owns no
//! data: [`encoding_tables`](super::encoding_tables) holds the four
//! base encodings as code -> glyph name, [`agl`](super::agl) maps a
//! glyph name to its Unicode sequence, and this walks the 256 codes
//! once to build the map the other way round. Nothing here would be
//! worth a shared anchor, and nothing here is specific to replacing
//! text — it is simply the direction the crate never needed until a
//! writer appeared.
//!
//! WHAT IT REFUSES MATTERS MORE THAN WHAT IT ENCODES. A simple font
//! reaches 256 codes at most, and a replacement carrying anything
//! outside them cannot be written. Encoding what fits and dropping the
//! rest produces a page that renders as mojibake and reports success,
//! so [`Encoder::encode`] returns `None` for the whole string instead.
//! The caller then refuses the edit; `content_text_replace`'s anchor
//! makes that trap 6.

use std::collections::HashMap;

use super::agl;
use super::encoding_tables::{self, Encoding};

/// A simple font's characters-to-codes map, built once per font.
#[derive(Debug, Clone, Default)]
pub(crate) struct Encoder {
    code_for: HashMap<char, u8>,
}

impl Encoder {
    /// Build the inverse map for `base`, with `differences` applied —
    /// the `/Differences` array of §9.6.6.1, as (first code, glyph
    /// names) runs.
    ///
    /// THE FIRST CODE WINS when two codes carry the same character.
    /// Several encodings map one character twice (WinAnsi has `space`
    /// at 32 and at 160, `hyphen` at 45 and at 173), and the lower
    /// code is the one a writer should emit: 160 is a NO-BREAK SPACE
    /// in the font's own table and would change how the line breaks.
    /// A `/Differences` entry, by contrast, is an explicit instruction
    /// and overrides whatever the base table said for that code.
    pub(crate) fn build(base: Encoding, differences: &[(u32, Vec<u8>)]) -> Self {
        let table = encoding_tables::table(base);
        let mut names: Vec<&str> = table.to_vec();

        // `/Differences` first, because it decides what a code means.
        for (code, name) in expand(differences) {
            if let Some(slot) = names.get_mut(code as usize) {
                *slot = leak(name);
            }
        }

        let mut code_for: HashMap<char, u8> = HashMap::new();
        for code in 0u32..256 {
            let name = names[code as usize];
            if name.is_empty() || name == ".notdef" {
                continue;
            }
            let points = agl::lookup(name);
            // A name standing for several codepoints (`ffi`, `fi`) is
            // not something a single character can be encoded to, so
            // it is skipped rather than mapped to its first point.
            if points.len() != 1 {
                continue;
            }
            let Some(ch) = char::from_u32(points[0]) else {
                continue;
            };
            let code = code as u8;
            code_for.entry(ch).or_insert(code);
        }
        Encoder { code_for }
    }

    /// The bytes that show `text` in this font, or `None` if ANY
    /// character has no code. All or nothing, on purpose.
    pub(crate) fn encode(&self, text: &str) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(text.len());
        for ch in text.chars() {
            out.push(*self.code_for.get(&ch)?);
        }
        Some(out)
    }

    /// Whether `ch` can be written at all — for a caller that wants to
    /// report which character stopped it.
    pub(crate) fn can_encode(&self, ch: char) -> bool {
        self.code_for.contains_key(&ch)
    }

    /// How many characters this font can write. Zero means the font
    /// named an encoding nothing could be built from, which is worth
    /// telling apart from "this one character is missing".
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.code_for.len()
    }
}

/// `/Differences` runs into (code, glyph name) pairs.
fn expand(differences: &[(u32, Vec<u8>)]) -> Vec<(u32, String)> {
    differences
        .iter()
        .map(|(code, name)| (*code, String::from_utf8_lossy(name).into_owned()))
        .collect()
}

/// `encoding_tables::table` hands out `&'static str`, so an overridden
/// slot needs a name with the same lifetime. The set of distinct glyph
/// names a document uses is small and bounded by its fonts, and the map
/// is built once per font, so interning them for the process is
/// cheaper than making the whole table owned.
fn leak(name: String) -> &'static str {
    use std::collections::HashSet;
    use std::sync::Mutex;
    use std::sync::OnceLock;
    static POOL: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let pool = POOL.get_or_init(|| Mutex::new(HashSet::new()));
    let mut guard = pool.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = guard.get(name.as_str()) {
        return existing;
    }
    let leaked: &'static str = Box::leak(name.into_boxed_str());
    guard.insert(leaked);
    leaked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win() -> Encoder {
        Encoder::build(Encoding::WinAnsi, &[])
    }

    #[test]
    fn ascii_round_trips_through_winansi() {
        let e = win();
        assert_eq!(e.encode("Hello World"), Some(b"Hello World".to_vec()));
        assert_eq!(e.encode("Hi"), Some(b"Hi".to_vec()));
    }

    /// The inverse must agree with the forward table it was built from,
    /// for every code that names a single-codepoint glyph. This is the
    /// invariant; the spot checks above are just readable.
    #[test]
    fn the_inverse_agrees_with_the_forward_table_for_every_encoding() {
        for base in [Encoding::Standard, Encoding::WinAnsi, Encoding::MacRoman, Encoding::PdfDoc] {
            let table = encoding_tables::table(base);
            let e = Encoder::build(base, &[]);
            let mut checked = 0;
            for code in 0u32..256 {
                let name = table[code as usize];
                if name.is_empty() || name == ".notdef" {
                    continue;
                }
                let points = agl::lookup(name);
                if points.len() != 1 {
                    continue;
                }
                let Some(ch) = char::from_u32(points[0]) else { continue };
                let back = e.encode(&ch.to_string()).expect("a table glyph must encode");
                assert_eq!(back.len(), 1, "{base:?} {ch:?} encoded to {back:?}");
                // The lower code wins, so what comes back must be a
                // code the table maps to the SAME character.
                let round = agl::lookup(table[back[0] as usize]);
                assert_eq!(
                    round,
                    points,
                    "{base:?}: {ch:?} encoded to {} which is {:?}",
                    back[0],
                    table[back[0] as usize]
                );
                checked += 1;
            }
            assert!(checked > 100, "{base:?} only checked {checked} codes");
        }
    }

    #[test]
    fn the_lower_code_wins_for_a_character_the_table_carries_twice() {
        let e = win();
        // WinAnsi has `space` at 32 and again at 160 (no-break space
        // in the table's own naming). 32 is the one to emit.
        assert_eq!(e.encode(" "), Some(vec![32]));
        assert_eq!(e.encode("-"), Some(vec![45]));
    }

    #[test]
    fn a_character_outside_the_encoding_refuses_the_whole_string() {
        let e = win();
        assert_eq!(e.encode("Привет"), None, "Cyrillic is not in WinAnsi");
        assert_eq!(
            e.encode("ok Привет"),
            None,
            "one unencodable character refuses everything, not just itself"
        );
        assert!(!e.can_encode('П'));
        assert!(e.can_encode('o'));
    }

    #[test]
    fn winansi_carries_the_latin1_accents_standard_does_not() {
        let win = Encoder::build(Encoding::WinAnsi, &[]);
        let std = Encoder::build(Encoding::Standard, &[]);
        assert_eq!(win.encode("é"), Some(vec![0xE9]));
        assert_eq!(std.encode("é"), None, "StandardEncoding has no precomposed é");
    }

    #[test]
    fn differences_override_the_base_table() {
        // Put `Alpha` at code 65, where WinAnsi has `A`.
        let e = Encoder::build(Encoding::WinAnsi, &[(65, b"Alpha".to_vec())]);
        assert_eq!(e.encode("Α"), Some(vec![65]), "the Greek capital alpha, U+0391");
        assert_eq!(e.encode("A"), None, "code 65 no longer shows a latin A");
    }

    #[test]
    fn an_empty_string_encodes_to_no_bytes() {
        assert_eq!(win().encode(""), Some(Vec::new()));
    }

    #[test]
    fn a_multi_codepoint_glyph_name_is_not_encodable() {
        // `fi` is a ligature naming two codepoints, so no single
        // character maps to it and nothing should claim otherwise.
        let e = win();
        assert!(!e.can_encode('\u{FB01}'), "the fi ligature char has no code here");
        assert!(e.len() > 100, "the map is populated: {} entries", e.len());
    }
}
