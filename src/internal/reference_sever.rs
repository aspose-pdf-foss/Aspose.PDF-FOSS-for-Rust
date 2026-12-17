//! Reference severing — `Feedstock/PDF/Spec/reference_sever.yaml`
//! merged with `Feedstock/PDF/Spec/targets/rust/reference_sever.yaml`.
//! Strategy lock: from_scratch, std-only.
//!
//! Replaces every reference to a set of removed objects with the null
//! object, so that nothing reaches them and compaction drops them.
//!
//! # Why compaction needs this
//!
//! Compaction keeps everything the trailer reaches; it cannot decide
//! what SHOULD be unreachable. Measured: delete a page that a bookmark
//! targets, compact, and the page survives — its content and
//! annotations with it — because the bookmark's `/Dest` still reaches
//! it. The canonical does the same, and reports the bookmark as going
//! to page 0 while its bytes still name the deleted page. This makes
//! the bytes agree with that answer: `[9 0 R /Fit]` becomes
//! `[null /Fit]`, the bookmark stays and goes nowhere.

use std::collections::{HashMap, HashSet};

use super::objects::Value;

/// Replace every reference to an id in `removed`, in every object that
/// is NOT itself removed, with the null object.
///
/// Scans dictionaries, arrays and stream DICTIONARIES. Stream bodies
/// are not scanned and need not be: a content stream names resources
/// (`/Im1 Do`), it never holds an object number.
///
/// The HOLDER is never dropped — nulling a destination's page leaves a
/// destination; removing the bookmark would be a second edit nobody
/// asked for.
///
/// Returns the number of references nulled, so a caller can tell that
/// a removal which should have severed something actually did.
pub(crate) fn sever(objects: &mut HashMap<u32, Value>, removed: &HashSet<u32>) -> usize {
    if removed.is_empty() {
        return 0;
    }
    let mut count = 0;
    for (id, value) in objects.iter_mut() {
        if removed.contains(id) {
            // About to be dropped; what it refers to does not matter.
            continue;
        }
        count += sever_value(value, removed);
    }
    count
}

fn sever_value(value: &mut Value, removed: &HashSet<u32>) -> usize {
    match value {
        Value::Ref { id, .. } if removed.contains(id) => {
            *value = Value::Null;
            1
        }
        Value::Array(items) => items.iter_mut().map(|v| sever_value(v, removed)).sum(),
        Value::Dict(entries) => entries.iter_mut().map(|(_, v)| sever_value(v, removed)).sum(),
        // The dictionary, never the body.
        Value::Stream { dict, .. } => dict.iter_mut().map(|(_, v)| sever_value(v, removed)).sum(),
        _ => 0,
    }
}

// =====================================================================
// Hand-authored gate driver — parse_serialize_roundtrip gate.
// Primitive: reference_sever
// =====================================================================
#[cfg(test)]
mod freeze {
    use super::*;

    fn d(entries: &[(&[u8], Value)]) -> Value {
        Value::Dict(entries.iter().map(|(k, v)| (k.to_vec(), v.clone())).collect())
    }
    fn r(id: u32) -> Value {
        Value::Ref { id, gen: 0 }
    }
    fn name(n: &[u8]) -> Value {
        Value::Name(n.to_vec())
    }
    fn set(ids: &[u32]) -> HashSet<u32> {
        ids.iter().copied().collect()
    }

    /// TRAP 2 — the reference is nulled and the destination stays a
    /// destination.
    #[test]
    fn a_destination_to_a_removed_page_becomes_a_null_page() {
        let mut g = HashMap::new();
        g.insert(9, d(&[(b"Type", name(b"Page"))]));
        g.insert(20, d(&[(b"Title", Value::String(b"to page 2".to_vec())), (b"Dest", Value::Array(vec![r(9), name(b"Fit")]))]));
        assert_eq!(sever(&mut g, &set(&[9])), 1);
        match &g[&20] {
            Value::Dict(e) => {
                let dest = e.iter().find(|(k, _)| k == b"Dest").map(|(_, v)| v).unwrap();
                assert_eq!(dest, &Value::Array(vec![Value::Null, name(b"Fit")]));
                assert!(e.iter().any(|(k, _)| k == b"Title"), "the bookmark keeps its title");
            }
            other => panic!("the holder survives as a dictionary: {other:?}"),
        }
    }

    /// TRAP 3 — a reference held only by a stream's dictionary.
    #[test]
    fn a_reference_in_a_stream_dictionary_is_severed_and_the_body_is_not_touched() {
        let mut g = HashMap::new();
        g.insert(9, d(&[(b"Type", name(b"Page"))]));
        g.insert(
            30,
            Value::Stream {
                dict: vec![(b"Target".to_vec(), r(9))],
                body: b"9 0 R is just bytes here".to_vec(),
            },
        );
        assert_eq!(sever(&mut g, &set(&[9])), 1);
        match &g[&30] {
            Value::Stream { dict, body } => {
                assert_eq!(dict[0].1, Value::Null);
                assert_eq!(body, b"9 0 R is just bytes here", "bodies are never rewritten");
            }
            other => panic!("{other:?}"),
        }
    }

    /// TRAP 4 — references inside the removed objects are left alone;
    /// references elsewhere, even in objects that also hold live ones,
    /// are all severed.
    #[test]
    fn every_outside_reference_is_severed_and_live_ones_are_kept() {
        let mut g = HashMap::new();
        g.insert(9, d(&[(b"Type", name(b"Page")), (b"Parent", r(2))]));
        g.insert(2, d(&[(b"Kids", Value::Array(vec![r(3)]))]));
        // a link on page 3 targeting both the removed page and a live one
        g.insert(
            40,
            d(&[(b"A", Value::Array(vec![r(9), r(3), d(&[(b"D", Value::Array(vec![r(9)]))])]))]),
        );
        assert_eq!(sever(&mut g, &set(&[9])), 2, "both references to 9, nested at two depths");
        let text = format!("{:?}", g[&40]);
        assert!(text.contains("Ref { id: 3"), "the live reference survives: {text}");
        assert!(!text.contains("Ref { id: 9"), "no reference to 9 remains: {text}");
        // the removed page's own /Parent was not touched — it is dropped anyway
        assert!(format!("{:?}", g[&9]).contains("Ref { id: 2"));
    }

    /// TRAP 5 — the set is exactly the operation's own. A reply that
    /// points at an annotation of the deleted page keeps its reference,
    /// because the annotation itself was not in the set.
    #[test]
    fn the_set_is_not_widened_to_what_the_removed_object_reached() {
        let mut g = HashMap::new();
        g.insert(9, d(&[(b"Type", name(b"Page")), (b"Annots", Value::Array(vec![r(50)]))]));
        g.insert(50, d(&[(b"Subtype", name(b"Text")), (b"P", r(9))]));
        g.insert(60, d(&[(b"Subtype", name(b"Text")), (b"IRT", r(50))]));
        sever(&mut g, &set(&[9]));
        assert!(
            format!("{:?}", g[&60]).contains("Ref { id: 50"),
            "the reply still names the annotation; severing it would be an edit nobody made"
        );
    }

    #[test]
    fn an_empty_set_severs_nothing() {
        let mut g = HashMap::new();
        g.insert(1, d(&[(b"X", r(2))]));
        assert_eq!(sever(&mut g, &HashSet::new()), 0);
    }
}
