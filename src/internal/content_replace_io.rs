//! Text replacement applied to a document — the target-layer glue
//! between [`content_text_replace`](super::content_text_replace) and a
//! PDF file.
//!
//! Not an anchored primitive: it composes frozen ones. The anchored
//! part is the splice; this finds the page, resolves its fonts, decodes
//! its content stream, hands both to the primitive and writes the
//! result back as an incremental update.
//!
//! IT WRITES THE SPLICED BYTES, NOT A RE-EMITTED OPERATION LIST.
//! [`redaction_io`](super::redaction_io) rewrites a content stream too
//! and finishes with `content_stream::to_canonical`, which is right
//! there: it removes whole operators, so reformatting what remains
//! costs nothing it cares about. A text replacement cannot do that —
//! `to_canonical` would re-spell every string in the stream and
//! reformat every operator, which the `content_text_replace` anchor
//! makes trap 3. The primitive returns spliced BYTES and those are what
//! lands in the object.

use std::collections::HashMap;

use super::page_structure;
use super::content_text_replace::{self, Restyle, TextServices};
use super::encoding_tables::{self, Encoding};
use super::font_encode::Encoder;
use super::objects::Value;
use super::pdf_writer_incremental::{self, DirtyObject};
use super::text_extractor::{self, FontFacts};
use super::{agl, standard14_metrics, trailer};

/// A page's fonts, as the splice primitive wants them.
struct PageServices {
    by_resource: HashMap<Vec<u8>, (FontFacts, Encoder)>,
}

impl PageServices {
    fn build(facts: Vec<FontFacts>) -> Self {
        let mut by_resource = HashMap::new();
        for f in facts {
            let base = f.encoding.unwrap_or(Encoding::Standard);
            let encoder = Encoder::build(base, &f.differences);
            by_resource.insert(f.resource.clone(), (f, encoder));
        }
        PageServices { by_resource }
    }

    fn get(&self, font: &[u8]) -> Option<&(FontFacts, Encoder)> {
        self.by_resource.get(font)
    }
}

impl TextServices for PageServices {
    fn decode_one(&self, font: &[u8], bytes: &[u8], at: usize) -> Option<(String, usize)> {
        let (facts, _) = self.get(font)?;
        let code = *bytes.get(at)?;
        // The `/Differences` name for this code wins, then the base
        // table. Same order the extractor reads them in.
        let name = facts
            .differences
            .iter()
            .find(|(c, _)| *c == u32::from(code))
            .map(|(_, n)| String::from_utf8_lossy(n).into_owned())
            .unwrap_or_else(|| {
                encoding_tables::byte_to_glyph_name(
                    facts.encoding.unwrap_or(Encoding::Standard),
                    code,
                )
                .to_string()
            });
        let text: String = agl::lookup(&name).iter().filter_map(|p| char::from_u32(*p)).collect();
        Some((text, 1))
    }

    fn encode(&self, font: &[u8], text: &str) -> Option<Vec<u8>> {
        let (facts, encoder) = self.get(font)?;
        // A `/ToUnicode`-only font can be read and not written: a CMap
        // maps codes to characters and does not invert. Refusing is the
        // honest answer; guessing a code writes a wrong glyph.
        if facts.to_unicode_only && facts.encoding.is_none() {
            return None;
        }
        // An unrepresentable character is a legitimate refusal, not a
        // defect: `can_encode` is consulted so the empty map case and
        // the single-bad-character case are distinguishable to a
        // reader of this code, and neither asserts.
        if text.chars().any(|c| !encoder.can_encode(c)) {
            return None;
        }
        encoder.encode(text)
    }

    fn advance(&self, font: &[u8], size: f64, text: &str) -> Option<f64> {
        let (facts, encoder) = self.get(font)?;
        let codes = encoder.encode(text)?;
        let mut total = 0f64;
        for code in codes {
            total += f64::from(glyph_width(facts, code)?);
        }
        Some(total * size / 1000.0)
    }
}

/// A glyph's advance, or `None` when nothing knows it.
///
/// THE EXTRACTOR'S 500-UNIT FALLBACK IS DELIBERATELY ABSENT. A middling
/// advance keeps an extracted run's width non-degenerate, which is all
/// the read side needs. Here the number becomes an absolute `Tm`, so a
/// guess would anchor the trailing text plausibly and wrongly — the
/// same reason the font-encoding failure refuses instead of
/// approximating.
fn glyph_width(facts: &FontFacts, code: u8) -> Option<u16> {
    let c = i64::from(code);
    if c >= facts.first_char {
        if let Ok(index) = usize::try_from(c - facts.first_char) {
            if let Some(w) = facts.widths.get(index) {
                if *w != 0 {
                    return Some(*w);
                }
            }
        }
    }
    standard14_metrics::width(&facts.base_font, code).filter(|w| *w != 0)
}

/// Replace the first occurrence of `search` with `replacement`.
///
/// `page` is 1-based; `None` sweeps the pages in order and stops at the
/// first page that yields a replacement, which is what the canonical's
/// page-less overloads do. Returns the new document bytes, or `None`
/// when nothing was replaced.
pub(crate) fn replace(
    bytes: &[u8],
    page: Option<usize>,
    search: &str,
    replacement: &str,
    restyle: &Restyle,
) -> Option<Vec<u8>> {
    let tr = trailer::parse(bytes).ok()?;
    let objs = page_structure::objects_by_id(bytes);
    let page_ids = page_structure::page_leaf_ids(&objs, tr.root_id)?;

    let candidates: Vec<usize> = match page {
        // Measured: page 0 behaves exactly as page 1, and a page beyond
        // the document replaces nothing.
        Some(n) => vec![n.max(1)],
        None => (1..=page_ids.len()).collect(),
    };

    for number in candidates {
        let Some(leaf) = number.checked_sub(1).and_then(|i| page_ids.get(i)) else {
            continue;
        };
        let Ok(facts) = text_extractor::page_font_facts(bytes, number) else {
            continue;
        };
        let services = PageServices::build(facts);

        let Some(Value::Dict(page_dict)) = objs.get(leaf) else { continue };
        for (sid, sgen) in page_structure::content_stream_ids(page_dict.as_slice()) {
            let Some(Value::Stream { dict, body }) = objs.get(&sid) else { continue };
            let Some(decoded) = page_structure::decode_stream(dict.as_slice(), body) else { continue };
            let replaced = content_text_replace::replace_first(
                &decoded, search, replacement, restyle, &services,
            );
            let Ok(Some(new_body)) = replaced else { continue };

            // The spliced body is uncompressed, so the filter keys that
            // described the old one must go; the writer re-injects
            // /Length.
            let new_dict: Vec<(Vec<u8>, Value)> = dict
                .iter()
                .filter(|(k, _)| {
                    !matches!(k.as_slice(), b"Filter" | b"Length" | b"DecodeParms" | b"DP")
                })
                .cloned()
                .collect();
            let dirty = DirtyObject {
                id: sid,
                generation: sgen,
                value: Value::Stream { dict: new_dict, body: new_body },
            };
            return pdf_writer_incremental::append_incremental(bytes, &[dirty]).ok();
        }
    }
    None
}

// ---- structural helpers ----------------------------------------------
//
// `redaction_io` carries equivalents of these two. They are a dozen
// lines of dictionary reading each and duplicating them is the lesser
// evil against making one module's privates another's API, but the pair
// is worth consolidating the next time a third caller appears.






