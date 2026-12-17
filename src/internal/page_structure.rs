//! Reading a document's page structure — the helpers every `*_io`
//! module that rewrites a page needs.
//!
//! Not an anchored primitive: it is four readers over
//! [`objects`](super::objects) and [`xref`](super::xref) that several
//! modules had each written for themselves.
//!
//! CONSOLIDATED FROM THREE COPIES, and the consolidation found a real
//! difference rather than just removing repetition.
//! [`redaction_io`](super::redaction_io),
//! [`content_replace_io`](super::content_replace_io) and
//! [`page_transform_io`](super::page_transform_io) each carried
//! `build_objs`, `dict_get`, `content_stream_ids` and `decode_stream`,
//! and two of them a page-leaf walk. Four of the six were identical
//! and `content_stream_ids` differed only in spelling — but
//! `decode_stream` did NOT: redaction's version applied a filter ARRAY
//! of any length, folding each Flate in turn, while the other two
//! accepted an array of exactly one element and refused anything
//! longer. A content stream filtered `[/FlateDecode /FlateDecode]` was
//! readable by one module and invisible to the others.
//!
//! This module keeps the capable version, so that limitation is gone
//! from both. That is the argument for consolidating a helper rather
//! than tolerating copies: the copies do not stay equal, and the one
//! that falls behind fails silently — a stream it cannot decode is
//! skipped, not reported.

use std::collections::HashMap;

use super::objects::{self, Value};
use super::{flate, xref};

/// Every in-use object in the file, by id.
///
/// Objects inside an object stream are not reached: this walks the
/// cross-reference table's in-use entries and parses at each offset.
/// A module that needs compressed objects has to say so.
pub(crate) fn objects_by_id(bytes: &[u8]) -> HashMap<u32, Value> {
    let mut objs = HashMap::new();
    if let Ok(table) = xref::parse(bytes) {
        for entry in &table.entries {
            if let xref::Entry::InUse { id, offset, .. } = *entry {
                if let Ok(parsed) = objects::parse_object(bytes, offset as usize) {
                    objs.insert(id, parsed.value);
                }
            }
        }
    }
    objs
}

/// One entry of a dictionary, cloned.
pub(crate) fn dict_get(dict: &[(Vec<u8>, Value)], key: &[u8]) -> Option<Value> {
    dict.iter().find(|(k, _)| k.as_slice() == key).map(|(_, v)| v.clone())
}

/// The object ids of a page's content stream(s), in order. `/Contents`
/// is one reference or an array of them (§7.7.3.3).
pub(crate) fn content_stream_ids(page_dict: &[(Vec<u8>, Value)]) -> Vec<(u32, u16)> {
    let mut out = Vec::new();
    match dict_get(page_dict, b"Contents") {
        Some(Value::Ref { id, gen }) => out.push((id, gen)),
        Some(Value::Array(items)) => {
            for item in items {
                if let Value::Ref { id, gen } = item {
                    out.push((id, gen));
                }
            }
        }
        _ => {}
    }
    out
}

/// A stream's bytes with its Flate filters undone.
///
/// `None` for a filter this does not implement, which a caller treats
/// as "leave that stream alone" rather than as an error — rewriting
/// bytes it could not read would corrupt the page.
///
/// A `/Filter` ARRAY is folded in order and may be any length. The
/// narrower reading, accepting only a one-element array, is what two
/// of the three former copies had.
pub(crate) fn decode_stream(dict: &[(Vec<u8>, Value)], body: &[u8]) -> Option<Vec<u8>> {
    match dict_get(dict, b"Filter") {
        None => Some(body.to_vec()),
        Some(Value::Name(name)) => {
            if name == b"FlateDecode" {
                flate::decode(body).ok()
            } else {
                None
            }
        }
        Some(Value::Array(items)) => {
            let mut raw = body.to_vec();
            for filter in &items {
                match filter {
                    Value::Name(name) if name == b"FlateDecode" => {
                        raw = flate::decode(&raw).ok()?;
                    }
                    _ => return None,
                }
            }
            Some(raw)
        }
        _ => None,
    }
}

/// The page leaf object ids in document order, walking `/Pages`.
pub(crate) fn page_leaf_ids(objs: &HashMap<u32, Value>, root_id: u32) -> Option<Vec<u32>> {
    let Some(Value::Dict(catalog)) = objs.get(&root_id) else {
        return None;
    };
    let Some(Value::Ref { id, .. }) = dict_get(catalog, b"Pages") else {
        return None;
    };
    let mut out = Vec::new();
    walk(objs, id, &mut out, 0);
    Some(out)
}

/// Depth is capped so a `/Kids` cycle cannot hang the walk — a
/// malformed tree is a thing a reader meets, not a thing it trusts.
fn walk(objs: &HashMap<u32, Value>, id: u32, out: &mut Vec<u32>, depth: usize) {
    if depth > 64 {
        return;
    }
    let Some(Value::Dict(node)) = objs.get(&id) else {
        return;
    };
    match dict_get(node, b"Type") {
        Some(Value::Name(t)) if t == b"Page" => out.push(id),
        _ => {
            if let Some(Value::Array(kids)) = dict_get(node, b"Kids") {
                for kid in kids {
                    if let Value::Ref { id: kid_id, .. } = kid {
                        walk(objs, kid_id, out, depth + 1);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict(pairs: &[(&[u8], Value)]) -> Vec<(Vec<u8>, Value)> {
        pairs.iter().map(|(k, v)| (k.to_vec(), v.clone())).collect()
    }

    #[test]
    fn dict_get_finds_a_key_and_misses_a_absent_one() {
        let d = dict(&[(b"A", Value::Integer(1)), (b"B", Value::Integer(2))]);
        assert_eq!(dict_get(&d, b"B"), Some(Value::Integer(2)));
        assert_eq!(dict_get(&d, b"C"), None);
    }

    #[test]
    fn content_stream_ids_takes_one_reference_or_an_array() {
        let single = dict(&[(b"Contents", Value::Ref { id: 7, gen: 0 })]);
        assert_eq!(content_stream_ids(&single), vec![(7, 0)]);

        let many = dict(&[(
            b"Contents",
            Value::Array(vec![
                Value::Ref { id: 7, gen: 0 },
                Value::Ref { id: 8, gen: 1 },
            ]),
        )]);
        assert_eq!(content_stream_ids(&many), vec![(7, 0), (8, 1)]);

        assert!(content_stream_ids(&dict(&[])).is_empty());
        // A direct stream rather than a reference is not addressable.
        let inline = dict(&[(b"Contents", Value::Integer(3))]);
        assert!(content_stream_ids(&inline).is_empty());
    }

    #[test]
    fn an_unfiltered_stream_comes_back_as_it_is() {
        assert_eq!(decode_stream(&dict(&[]), b"raw"), Some(b"raw".to_vec()));
    }

    /// The difference the consolidation found: a filter array longer
    /// than one element. Two of the three former copies refused it.
    #[test]
    fn a_filter_array_of_any_length_is_folded_in_order() {
        let once = crate::internal::flate::encode(b"hello");
        let twice = crate::internal::flate::encode(&once);

        let one = dict(&[(b"Filter", Value::Array(vec![Value::Name(b"FlateDecode".to_vec())]))]);
        assert_eq!(decode_stream(&one, &once), Some(b"hello".to_vec()));

        let two = dict(&[(
            b"Filter",
            Value::Array(vec![
                Value::Name(b"FlateDecode".to_vec()),
                Value::Name(b"FlateDecode".to_vec()),
            ]),
        )]);
        assert_eq!(
            decode_stream(&two, &twice),
            Some(b"hello".to_vec()),
            "a two-element array must fold both filters"
        );
    }

    #[test]
    fn a_filter_this_does_not_implement_refuses_rather_than_guesses() {
        let jpx = dict(&[(b"Filter", Value::Name(b"JPXDecode".to_vec()))]);
        assert_eq!(decode_stream(&jpx, b"whatever"), None);

        let mixed = dict(&[(
            b"Filter",
            Value::Array(vec![
                Value::Name(b"FlateDecode".to_vec()),
                Value::Name(b"DCTDecode".to_vec()),
            ]),
        )]);
        assert_eq!(
            decode_stream(&mixed, b"whatever"),
            None,
            "one unknown filter in the chain refuses the whole stream"
        );
    }

    #[test]
    fn the_page_walk_finds_leaves_in_order_and_survives_a_cycle() {
        let mut objs: HashMap<u32, Value> = HashMap::new();
        objs.insert(1, Value::Dict(dict(&[(b"Pages", Value::Ref { id: 2, gen: 0 })])));
        objs.insert(
            2,
            Value::Dict(dict(&[
                (b"Type", Value::Name(b"Pages".to_vec())),
                (
                    b"Kids",
                    Value::Array(vec![
                        Value::Ref { id: 3, gen: 0 },
                        Value::Ref { id: 4, gen: 0 },
                    ]),
                ),
            ])),
        );
        for id in [3u32, 4u32] {
            objs.insert(id, Value::Dict(dict(&[(b"Type", Value::Name(b"Page".to_vec()))])));
        }
        assert_eq!(page_leaf_ids(&objs, 1), Some(vec![3, 4]));

        // A node that is its own kid must not hang the walk.
        objs.insert(
            2,
            Value::Dict(dict(&[
                (b"Type", Value::Name(b"Pages".to_vec())),
                (b"Kids", Value::Array(vec![Value::Ref { id: 2, gen: 0 }])),
            ])),
        );
        assert_eq!(page_leaf_ids(&objs, 1), Some(Vec::new()));
    }

    #[test]
    fn a_catalog_without_pages_yields_nothing() {
        let mut objs: HashMap<u32, Value> = HashMap::new();
        objs.insert(1, Value::Dict(dict(&[])));
        assert_eq!(page_leaf_ids(&objs, 1), None);
        assert_eq!(page_leaf_ids(&HashMap::new(), 1), None);
    }
}
