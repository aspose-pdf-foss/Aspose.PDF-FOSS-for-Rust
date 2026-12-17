//! Target-side helper: read an FDF file's annotations (§12.7.7).
//! Non-anchored (composes the lexer / objects parsers).
//!
//! An FDF file is PDF OBJECT SYNTAX, not XML — which is what makes this
//! a small helper rather than a primitive of its own:
//!
//! ```text
//! %FDF-1.2
//! 1 0 obj
//! << /Version /1.2 /FDF << /Annots [2 0 R] >> >>
//! endobj
//! 2 0 obj
//! << /Type /Annot /Subtype /Square /Page 0 /Rect [10 10 60 60] … >>
//! endobj
//! trailer
//! << /Root 1 0 R >>
//! %%EOF
//! ```
//!
//! THERE IS NO CROSS-REFERENCE TABLE. Measured on a file the canonical
//! itself wrote: `xref` and `startxref` both occur zero times, and the
//! trailer follows the last `endobj` directly. So `xref` and `trailer`
//! are not reusable here and the objects are found by scanning for
//! `N G obj`. Only `lexer` and `objects` carry over.
//!
//! Each annotation names its page with `/Page`, a ZERO-BASED index, so
//! no page tree is consulted. A missing `/Page` means page zero —
//! measured: an annotation with no `/Page` at all landed on page one of
//! the target.

use std::collections::HashMap;

use super::annotation_io::{annot_data_from_dict, AnnotData};
use super::objects::{self, Value};

/// One annotation read out of an FDF, with the zero-based page index it
/// asked for.
pub(crate) struct FdfAnnotation {
    pub page_index: i32,
    pub data: AnnotData,
}

/// The annotations an FDF file carries, in document order.
///
/// `None` when the file is not a readable FDF: no object carries an
/// `/FDF` dictionary, or the bytes cannot be parsed far enough to find
/// one. An FDF whose `/Annots` is empty is NOT an error — it returns an
/// empty list, which is what the canonical does with it.
///
/// `/Fields` is ignored. An FDF may carry form data and annotations in
/// the same `/FDF` dictionary; this reads only the annotations, which
/// is what the canonical's annotation import does — measured on a file
/// holding both.
pub(crate) fn parse(bytes: &[u8]) -> Option<Vec<FdfAnnotation>> {
    let objs = scan_objects(bytes);
    let fdf = fdf_dictionary(bytes, &objs)?;

    let annots = match dict_get(&fdf, b"Annots") {
        Some(Value::Array(items)) => items,
        // An /FDF with no /Annots at all carries no annotations, which
        // is a readable file rather than a broken one.
        _ => return Some(Vec::new()),
    };

    let mut out = Vec::new();
    for item in &annots {
        // Either an indirect reference or the dictionary inline —
        // measured: the canonical accepts both.
        let Some(dict) = resolve(&objs, item) else { continue };
        let Some(data) = annot_data_from_dict(&dict) else { continue };
        let page_index = match dict_get(&dict, b"Page") {
            Some(Value::Integer(n)) => n as i32,
            Some(Value::Real(r)) => r as i32,
            _ => 0,
        };
        out.push(FdfAnnotation { page_index, data });
    }
    Some(out)
}

/// The `/FDF` dictionary, found through the trailer's `/Root` when the
/// trailer is readable and by looking for the key otherwise.
///
/// The fallback is not laziness: an FDF has no cross-reference table to
/// cross-check the trailer against, so a trailer that does not parse
/// leaves nothing to repair it with — and the `/FDF` key appears on
/// exactly one object in every FDF the format allows.
fn fdf_dictionary(bytes: &[u8], objs: &HashMap<u32, Value>) -> Option<Value> {
    if let Some(root) = root_id(bytes) {
        if let Some(root_obj) = objs.get(&root) {
            if let Some(fdf) = dict_get(root_obj, b"FDF") {
                return resolve(objs, &fdf);
            }
        }
    }
    for value in objs.values() {
        if let Some(fdf) = dict_get(value, b"FDF") {
            return resolve(objs, &fdf);
        }
    }
    None
}

/// The object id in the LAST `trailer << … /Root N G R … >>`.
fn root_id(bytes: &[u8]) -> Option<u32> {
    let at = find_last(bytes, b"trailer")?;
    let tail = &bytes[at..];
    let key = find_first(tail, b"/Root")?;
    let mut cursor = key + b"/Root".len();
    let digits = take_number(tail, &mut cursor)?;
    digits.parse().ok()
}

/// Objects found by scanning for `N G obj`, since there is no
/// cross-reference table to drive the parse.
///
/// A candidate is accepted only when `obj` is preceded by two runs of
/// digits separated by whitespace, which is what keeps the word `obj`
/// inside a string from being mistaken for an object header.
fn scan_objects(bytes: &[u8]) -> HashMap<u32, Value> {
    let mut objs = HashMap::new();
    let mut i = 0;
    while i + 3 <= bytes.len() {
        if &bytes[i..i + 3] != b"obj" {
            i += 1;
            continue;
        }
        if let Some(start) = header_start(bytes, i) {
            if let Ok(parsed) = objects::parse_object(bytes, start) {
                objs.insert(parsed.id, parsed.value);
            }
        }
        i += 3;
    }
    objs
}

/// Walk backwards from an `obj` keyword over `<digits><ws><digits><ws>`
/// and return where the object header begins.
fn header_start(bytes: &[u8], obj_at: usize) -> Option<usize> {
    let mut i = obj_at;
    i = skip_back_while(bytes, i, |b| b.is_ascii_whitespace())?;
    i = skip_back_while(bytes, i, |b| b.is_ascii_digit())?;
    let after_gen = i;
    if after_gen == obj_at {
        return None; // no generation number
    }
    i = skip_back_while(bytes, i, |b| b.is_ascii_whitespace())?;
    if i == after_gen {
        return None; // no whitespace between the two numbers
    }
    let before_id = i;
    i = skip_back_while(bytes, i, |b| b.is_ascii_digit())?;
    if i == before_id {
        return None; // no object id
    }
    Some(i)
}

/// Move `i` back past every byte the predicate accepts, stopping at the
/// start of the buffer. `None` only when already at the start.
fn skip_back_while(bytes: &[u8], mut i: usize, accept: impl Fn(u8) -> bool) -> Option<usize> {
    if i == 0 {
        return None;
    }
    while i > 0 && accept(bytes[i - 1]) {
        i -= 1;
    }
    Some(i)
}

fn take_number(bytes: &[u8], cursor: &mut usize) -> Option<String> {
    while *cursor < bytes.len() && bytes[*cursor].is_ascii_whitespace() {
        *cursor += 1;
    }
    let start = *cursor;
    while *cursor < bytes.len() && bytes[*cursor].is_ascii_digit() {
        *cursor += 1;
    }
    if start == *cursor {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes[start..*cursor]).into_owned())
}

fn find_first(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn find_last(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

fn dict_get(value: &Value, key: &[u8]) -> Option<Value> {
    let entries = match value {
        Value::Dict(e) => e,
        Value::Stream { dict, .. } => dict,
        _ => return None,
    };
    entries.iter().find(|(k, _)| k.as_slice() == key).map(|(_, v)| v.clone())
}

fn resolve(objs: &HashMap<u32, Value>, value: &Value) -> Option<Value> {
    match value {
        Value::Ref { id, .. } => objs.get(id).cloned(),
        other => Some(other.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build an FDF from object bodies, numbered from one.
    fn fdf(objects: &[&str], root: u32) -> Vec<u8> {
        let mut out = b"%FDF-1.2\n%\xe2\xe3\xcf\xd3\n".to_vec();
        for (index, body) in objects.iter().enumerate() {
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Root {root} 0 R >>\n%%EOF\n").as_bytes());
        out
    }

    const SQUARE: &str = "<< /Type /Annot /Subtype /Square /Page 0 /Rect [10 10 60 60] \
                          /T (Auth) /Contents (hello) /NM (sq-1) /C [1 0 0] /F 4 >>";

    #[test]
    fn an_indirect_annots_array_is_read() {
        let bytes = fdf(&["<< /Version /1.2 /FDF << /Annots [2 0 R] >> >>", SQUARE], 1);
        let got = parse(&bytes).expect("readable");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].page_index, 0);
        assert_eq!(got[0].data.subtype, "Square");
        assert_eq!(got[0].data.name, "sq-1");
        assert_eq!(got[0].data.contents, "hello");
        assert_eq!(got[0].data.rect, [10.0, 10.0, 60.0, 60.0]);
    }

    /// Measured: the canonical accepts the dictionary inline too, so a
    /// reader that only follows references misses half the files it
    /// will meet.
    #[test]
    fn a_direct_annots_array_is_read_too() {
        let bytes = fdf(&[&format!("<< /FDF << /Annots [{SQUARE}] >> >>")], 1);
        let got = parse(&bytes).expect("readable");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].data.name, "sq-1");
    }

    #[test]
    fn the_page_index_is_zero_based_and_defaults_to_zero() {
        let on_third = SQUARE.replace("/Page 0", "/Page 2");
        let no_page = SQUARE.replace("/Page 0 ", "");
        let bytes = fdf(
            &["<< /FDF << /Annots [2 0 R 3 0 R] >> >>", &on_third, &no_page],
            1,
        );
        let got = parse(&bytes).expect("readable");
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].page_index, 2, "/Page 2 is the third page");
        assert_eq!(got[1].page_index, 0, "a missing /Page means the first");
    }

    #[test]
    fn entries_the_model_does_not_name_travel_in_carried() {
        let bytes = fdf(&["<< /FDF << /Annots [2 0 R] >> >>", SQUARE], 1);
        let got = parse(&bytes).expect("readable");
        let keys: Vec<String> = got[0]
            .data
            .carried
            .iter()
            .map(|(k, _)| String::from_utf8_lossy(k).into_owned())
            .collect();
        assert!(keys.contains(&"C".to_string()), "the colour must survive: {keys:?}");
        assert!(keys.contains(&"F".to_string()), "the flags must survive: {keys:?}");
        assert!(keys.contains(&"T".to_string()), "the author must survive: {keys:?}");
        assert!(!keys.contains(&"Rect".to_string()), "a modelled key is not carried twice");
    }

    #[test]
    fn form_fields_beside_the_annotations_are_ignored() {
        let bytes = fdf(
            &["<< /FDF << /Fields [<< /T (f1) /V (v1) >>] /Annots [2 0 R] >> >>", SQUARE],
            1,
        );
        let got = parse(&bytes).expect("readable");
        assert_eq!(got.len(), 1, "the field must not be read as an annotation");
        assert_eq!(got[0].data.subtype, "Square");
    }

    #[test]
    fn an_empty_annots_array_is_a_readable_file_with_nothing_in_it() {
        let bytes = fdf(&["<< /FDF << /Annots [] >> >>"], 1);
        assert_eq!(parse(&bytes).expect("readable").len(), 0);
    }

    #[test]
    fn an_fdf_dictionary_with_no_annots_key_is_still_readable() {
        let bytes = fdf(&["<< /FDF << /Fields [] >> >>"], 1);
        assert_eq!(parse(&bytes).expect("readable").len(), 0);
    }

    #[test]
    fn a_file_with_no_fdf_dictionary_is_refused() {
        let bytes = fdf(&["<< /Version /1.2 >>"], 1);
        assert!(parse(&bytes).is_none());
    }

    #[test]
    fn junk_is_refused() {
        assert!(parse(b"this is not an FDF").is_none());
        assert!(parse(b"").is_none());
        assert!(parse(b"%FDF-1.2\n1 0 obj\n<< /FDF << /Annots [2 0").is_none());
    }

    /// The trailer is the documented route to the root, but an FDF has
    /// no cross-reference table to repair a broken one with — so a file
    /// whose trailer names a missing object still reads through the
    /// `/FDF` key.
    #[test]
    fn a_trailer_pointing_at_nothing_falls_back_to_the_fdf_key() {
        let bytes = fdf(&["<< /FDF << /Annots [2 0 R] >> >>", SQUARE], 99);
        let got = parse(&bytes).expect("readable through the fallback");
        assert_eq!(got.len(), 1);
    }

    /// The object scan must not take the word `obj` inside a string for
    /// an object header.
    #[test]
    fn the_word_obj_inside_a_string_is_not_an_object_header() {
        let tricky = "<< /Type /Annot /Subtype /Square /Page 0 /Rect [0 0 1 1] \
                      /Contents (see 7 0 obj for details) /NM (tricky) >>";
        let bytes = fdf(&["<< /FDF << /Annots [2 0 R] >> >>", tricky], 1);
        let got = parse(&bytes).expect("readable");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].data.contents, "see 7 0 obj for details");
    }
}
