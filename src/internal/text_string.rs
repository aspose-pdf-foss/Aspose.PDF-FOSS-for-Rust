//! PDF text strings (ISO 32000-1 §7.9.2.2, the `text_string` anchor): the
//! strings a person reads — a field's value, a comment, an author's name.
//! Such a string is PDFDocEncoding, or UTF-16BE behind the bytes `FE FF`,
//! or (PDF 2.0) UTF-8 behind `EF BB BF`. It is never bare UTF-8, which
//! every other reader takes one byte per character (trap 1).
//!
//! Every reader of a text string in this crate decodes here.

use super::agl;
use super::encoding_tables::{self, Encoding};
use super::font_encode::Encoder;

/// UNICODE (trap 3): ASCII as it is, anything else as UTF-16BE behind
/// `FE FF` — what the canonical writes for a form field's value, even
/// one PDFDocEncoding could hold.
pub(crate) fn encode(text: &str) -> Vec<u8> {
    if text.is_ascii() {
        return text.as_bytes().to_vec();
    }
    utf16(text)
}

/// COMPACT (trap 3): PDFDocEncoding when every character has a code in
/// it, UTF-16BE behind `FE FF` otherwise — what the canonical writes for
/// an annotation's text. A character without a PDFDocEncoding code — a
/// no-break space, a soft hyphen — is never written as its Latin-1 byte
/// (trap 2).
pub(crate) fn encode_compact(text: &str) -> Vec<u8> {
    if text.is_ascii() {
        return text.as_bytes().to_vec();
    }
    Encoder::build(Encoding::PdfDoc, &[]).encode(text).unwrap_or_else(|| utf16(text))
}

fn utf16(text: &str) -> Vec<u8> {
    let mut out = vec![0xFE, 0xFF];
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_be_bytes());
    }
    out
}

/// The text a text string holds (trap 4): UTF-16BE behind `FE FF`,
/// UTF-8 behind `EF BB BF`, PDFDocEncoding through Table D.2 otherwise —
/// not Latin-1, which differs exactly where typographic quotes, dashes
/// and the euro sign live (trap 2).
pub(crate) fn decode(bytes: &[u8]) -> String {
    if let [0xFE, 0xFF, rest @ ..] = bytes {
        let units: Vec<u16> = rest.chunks_exact(2).map(|p| u16::from_be_bytes([p[0], p[1]])).collect();
        return char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect();
    }
    if let [0xEF, 0xBB, 0xBF, rest @ ..] = bytes {
        return String::from_utf8_lossy(rest).into_owned();
    }
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        let glyph = encoding_tables::byte_to_glyph_name(Encoding::PdfDoc, b);
        let chars: Vec<char> = if glyph.is_empty() {
            Vec::new()
        } else {
            agl::lookup(glyph).into_iter().filter_map(char::from_u32).collect()
        };
        if chars.is_empty() {
            // A code with no character: keep the byte, as U+00xx.
            out.push(b as char);
        } else {
            out.extend(chars);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Anchor assertion `unicode_policy_matches_the_canonicals_form_values`.
    #[test]
    fn unicode_policy_matches_the_canonicals_form_values() {
        assert_eq!(encode("hello (x)"), b"hello (x)");
        let grusse = [0xFE, 0xFF, 0, b'G', 0, b'r', 0, 0xFC, 0, 0xDF, 0, b'e'];
        assert_eq!(encode("Grüße"), grusse);
        assert_eq!(decode(&grusse), "Grüße");
    }

    /// Anchor assertion `compact_policy_matches_the_canonicals_annotations`.
    #[test]
    fn compact_policy_matches_the_canonicals_annotations() {
        for (text, bytes) in [
            ("Grüße", vec![0x47, 0x72, 0xFC, 0xDF, 0x65]),
            ("Café", vec![0x43, 0x61, 0x66, 0xE9]),
            ("Кир", vec![0xFE, 0xFF, 0x04, 0x1A, 0x04, 0x38, 0x04, 0x40]),
            ("€", vec![0xA0]),
            ("a\u{A0}b", vec![0xFE, 0xFF, 0, b'a', 0, 0xA0, 0, b'b']),
            ("a\u{AD}b", vec![0xFE, 0xFF, 0, b'a', 0, 0xAD, 0, b'b']),
        ] {
            assert_eq!(encode_compact(text), bytes, "{text:?}");
            assert_eq!(decode(&bytes), text, "{text:?}");
        }
    }

    /// Anchor assertion `every_form_a_writer_produces_decodes`.
    #[test]
    fn every_form_a_writer_produces_decodes() {
        assert_eq!(decode(&[0x84]), "—");
        assert_eq!(decode(&[0x8D]), "“");
        assert_eq!(decode(&[0xA0]), "€");
        // Valid UTF-8, but without the mark it is PDFDocEncoding.
        assert_eq!(decode(&[0xC3, 0xA9]), "Ã©");
        assert_eq!(decode(&[0xFE, 0xFF, 0xD8, 0x3D, 0xDE, 0x00]), "😀");
        assert_eq!(decode(&[0xEF, 0xBB, 0xBF, 0x47, 0x72, 0xC3, 0xBC, 0xC3, 0x9F, 0x65]), "Grüße");
        assert_eq!(decode(&[0xFE, 0xFF, 0x00, 0x41, 0x00]), "A");
    }
}
