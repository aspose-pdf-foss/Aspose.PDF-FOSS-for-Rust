//! Document compaction — `Feedstock/PDF/Spec/document_compact.yaml`
//! merged with `Feedstock/PDF/Spec/targets/rust/document_compact.yaml`.
//! Strategy lock: from_scratch, std-only.
//!
//! Rewrites a document keeping EXACTLY the objects reachable from the
//! trailer. After a removal the removed object is unreachable, so it is
//! not written, so its bytes are gone.
//!
//! # Why reachability, and not the cross-reference table
//!
//! An object that has lost its last reference is still IN USE in the
//! table. A rewrite that copies the table's in-use objects therefore
//! carries it over — measured on the canonical, whose rewrite of a
//! document after an annotation deletion still held the annotation as
//! an object nothing referred to. A table copy handles exactly one
//! kind of removal — a REPLACEMENT under the same id, as redaction
//! does — and no other.
//!
//! # Two refusals
//!
//! * A SIGNED document — every byte moves, so the signature would stop
//!   verifying. The canonical does that silently on any save, measured;
//!   this refuses and names the field. A declared divergence.
//! * Objects inside OBJECT STREAMS, which the graph builder does not
//!   unpack: writing the part it can see would drop live objects.

use std::collections::{HashMap, HashSet};

use super::objects::Value;
use super::page_structure::{dict_get, objects_by_id};
use super::{pdf_writer_full, trailer, xref};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Error {
    /// A signature field carries a signature that a rewrite would
    /// invalidate. Names the field, so a caller who means to drop the
    /// signature can remove it deliberately first.
    Signed(String),
    /// This many objects live inside object streams and cannot be
    /// traversed.
    CompressedObjects(usize),
    /// The trailer could not be read, or the writer refused.
    Rewrite(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Signed(name) => write!(
                f,
                "document_compact: the document is signed (field {name:?}); removing \
                 content requires a rewrite, which would invalidate the signature — \
                 refusing. Remove the signature first if that is intended"
            ),
            Error::CompressedObjects(n) => write!(
                f,
                "document_compact: {n} object(s) live inside object streams and cannot \
                 be traversed; refusing rather than dropping them"
            ),
            Error::Rewrite(why) => write!(f, "document_compact: {why}"),
        }
    }
}

/// The ids reachable from `roots`, following references through
/// dictionaries, arrays and stream DICTIONARIES.
///
/// A stream's BODY is opaque bytes and is not traversed; its
/// dictionary is a value like any other, and it is where an image
/// keeps its soft mask and a form its resources. Treating a stream as a
/// leaf drops those silently — valid PDF, broken rendering.
///
/// A visited set, because cycles are normal: a page's `/Parent` points
/// at the node whose `/Kids` points back. A reference to an object
/// that does not exist is the null object (§7.3.10) and is skipped.
pub(crate) fn reachable(objects: &HashMap<u32, Value>, roots: &[u32]) -> HashSet<u32> {
    let mut seen: HashSet<u32> = HashSet::new();
    let mut work: Vec<u32> = roots.to_vec();
    while let Some(id) = work.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(value) = objects.get(&id) else {
            // Dangling: legal, and resolved to null by every reader.
            seen.remove(&id);
            continue;
        };
        collect_refs(value, &mut work);
    }
    seen
}

fn collect_refs(value: &Value, out: &mut Vec<u32>) {
    match value {
        Value::Ref { id, .. } => out.push(*id),
        Value::Array(items) => items.iter().for_each(|v| collect_refs(v, out)),
        Value::Dict(entries) => entries.iter().for_each(|(_, v)| collect_refs(v, out)),
        // The dictionary, never the body.
        Value::Stream { dict, .. } => dict.iter().for_each(|(_, v)| collect_refs(v, out)),
        _ => {}
    }
}

/// The fully qualified names of the signature fields that CARRY a
/// signature: effective `/FT /Sig` with a `/V` whose dictionary has
/// `/ByteRange`. A blank signature field signs nothing and does not
/// block. Found wherever the form puts them — under `/Kids`, under an
/// indirect `/Fields`, with `/FT` inherited (`signature_embed` trap 13):
/// a signature this walk missed is one a rewrite would destroy silently.
pub(crate) fn signed_fields(objects: &HashMap<u32, Value>, root: u32) -> Vec<String> {
    super::document_sign::form_fields(objects, root)
        .into_iter()
        .filter(|n| n.ft.as_deref() == Some(b"Sig".as_slice()))
        .filter(|n| {
            let v = match objects.get(&n.id) {
                Some(Value::Dict(f)) => dict_get(f, b"V"),
                _ => None,
            };
            let sig = match v {
                Some(Value::Ref { id, .. }) => objects.get(&id).cloned(),
                other => other,
            };
            matches!(sig, Some(Value::Dict(d)) if dict_get(&d, b"ByteRange").is_some())
        })
        .map(|n| n.name)
        .collect()
}

/// The fully qualified name of the first signature field that CARRIES a
/// signature — see [`signed_fields`].
pub(crate) fn signed_field(objects: &HashMap<u32, Value>, root: u32) -> Option<String> {
    signed_fields(objects, root).into_iter().next()
}

/// Rewrite `bytes` keeping only what is reachable from `/Root` and
/// `/Info`.
#[allow(dead_code)] // the save path always passes a set; kept as the plain form
pub(crate) fn compact(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    compact_severing(bytes, &HashSet::new())
}

/// As [`compact`], after first SEVERING every reference to `removed`.
///
/// Compaction alone cannot decide what should be unreachable: a page
/// deleted from the page tree stays reachable through a bookmark that
/// still targets it — measured. The removal knows which objects it
/// took away; severing nulls every remaining reference to them, and
/// then reachability drops them. See `reference_sever`.
pub(crate) fn compact_severing(bytes: &[u8], removed: &HashSet<u32>) -> Result<Vec<u8>, Error> {
    if let Ok(table) = xref::parse(bytes) {
        let compressed = table
            .entries
            .iter()
            .filter(|e| matches!(e, xref::Entry::Compressed { .. }))
            .count();
        if compressed > 0 {
            return Err(Error::CompressedObjects(compressed));
        }
    }
    let tr = trailer::parse(bytes).map_err(|e| Error::Rewrite(format!("trailer: {e:?}")))?;
    let mut objects = objects_by_id(bytes);

    if let Some(name) = signed_field(&objects, tr.root_id) {
        return Err(Error::Signed(name));
    }
    // An encrypted document's objects are parsed as stored — still
    // encrypted — and the writer refuses an `/Encrypt` trailer, so
    // writing them out without it would produce garbage strings under
    // a trailer that no longer says how to read them.
    if tr.encrypt_id != 0 {
        return Err(Error::Rewrite("the document is encrypted".into()));
    }

    super::reference_sever::sever(&mut objects, removed);

    let info = (tr.info_id != 0).then_some(tr.info_id);
    let mut roots = vec![tr.root_id];
    roots.extend(info);
    let live = reachable(&objects, &roots);
    let kept: HashMap<u32, Value> =
        objects.into_iter().filter(|(id, _)| live.contains(id)).collect();

    let version = bytes
        .get(5..8)
        .and_then(|v| std::str::from_utf8(v).ok())
        .filter(|v| v.starts_with('1') || v.starts_with('2'))
        .unwrap_or("1.7")
        .to_string();

    pdf_writer_full::write(
        &kept,
        &pdf_writer_full::Trailer {
            root: tr.root_id,
            info,
            version,
            // The file identifier travels: it names the document, and
            // a removal does not make it a different one.
            id: tr.id_original.clone().zip(tr.id_modified.clone()),
            encrypt: None,
        },
    )
    .map_err(|e| Error::Rewrite(e.to_string()))
}

// =====================================================================
// Hand-authored gate driver — parse_serialize_roundtrip gate.
// Primitive: document_compact
//
// The case that matters most is a DEREFERENCE: an object that lost its
// last reference but is still in-use in the cross-reference table. A
// rewrite that copies the table passes every REPLACEMENT case and fails
// only this one — which is exactly how the canonical leaks, and how
// this crate's first flatten would have.
//
// Every absence assertion is paired with a control that the string IS
// in the source, because an absence check passes vacuously when the
// string was never there.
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

    /// Catalog 1 -> Pages 2 -> Page 3, which lists annotation 4.
    fn base() -> HashMap<u32, Value> {
        let mut g = HashMap::new();
        g.insert(1, d(&[(b"Type", name(b"Catalog")), (b"Pages", r(2))]));
        g.insert(2, d(&[(b"Type", name(b"Pages")), (b"Kids", Value::Array(vec![r(3)])), (b"Count", Value::Integer(1))]));
        g.insert(
            3,
            d(&[(b"Type", name(b"Page")), (b"Parent", r(2)), (b"Annots", Value::Array(vec![r(4)]))]),
        );
        g.insert(
            4,
            d(&[(b"Type", name(b"Annot")), (b"Contents", Value::String(b"SECRET-4".to_vec())), (b"P", r(3))]),
        );
        g
    }

    /// Write a graph as a file the way the crate's save path leaves
    /// one: every object in-use in the table.
    fn file(g: &HashMap<u32, Value>) -> Vec<u8> {
        pdf_writer_full::write(
            g,
            &pdf_writer_full::Trailer { root: 1, info: None, version: "1.7".into(), id: None, encrypt: None },
        )
        .unwrap()
    }

    fn has(bytes: &[u8], s: &str) -> bool {
        String::from_utf8_lossy(bytes).contains(s)
    }

    /// TRAP 1 — the dereference case, and the negative control for a
    /// table-copying rewrite.
    #[test]
    fn a_dereferenced_object_is_dropped_though_still_in_use() {
        let mut g = base();
        // Dereference: the page no longer lists 4, but 4 is still an
        // in-use object in the file's table.
        g.insert(3, d(&[(b"Type", name(b"Page")), (b"Parent", r(2)), (b"Annots", Value::Array(vec![]))]));
        let src = file(&g);
        assert!(has(&src, "SECRET-4"), "CONTROL: the orphan IS in the source");
        assert!(objects_by_id(&src).contains_key(&4), "CONTROL: and in-use in its table");

        let out = compact(&src).expect("compact");
        assert!(!has(&out, "SECRET-4"), "the orphan's content must be gone");
        assert!(!objects_by_id(&out).contains_key(&4), "and the object itself");
    }

    #[test]
    fn a_referenced_object_is_kept() {
        let src = file(&base());
        let out = compact(&src).expect("compact");
        assert!(has(&out, "SECRET-4"), "annotation 4 is still listed, so it stays");
    }

    /// TRAP 2 — a reference whose ONLY holder is a stream's dictionary.
    #[test]
    fn a_reference_held_only_by_a_stream_dictionary_is_followed() {
        let mut g = base();
        g.insert(
            3,
            d(&[(b"Type", name(b"Page")), (b"Parent", r(2)), (b"Contents", r(5))]),
        );
        g.insert(
            5,
            Value::Stream {
                dict: vec![(b"Resources".to_vec(), r(6))],
                body: b"q Q".to_vec(),
            },
        );
        g.insert(6, d(&[(b"Marker", Value::String(b"ONLY-VIA-STREAM-DICT".to_vec()))]));
        g.remove(&4);
        let out = compact(&file(&g)).expect("compact");
        assert!(
            has(&out, "ONLY-VIA-STREAM-DICT"),
            "object 6 is reachable only through stream 5's dictionary and must survive"
        );
    }

    /// TRAP 3 — cycles are normal; the page tree is one.
    #[test]
    fn cycles_terminate() {
        let g = base(); // 2 -> 3 -> 2 via /Kids and /Parent
        let live = reachable(&g, &[1]);
        assert_eq!(live, [1, 2, 3, 4].into_iter().collect());
    }

    /// TRAP 4 — a dangling reference is null: skipped, and the entry
    /// holding it is written as it stands rather than dropped.
    #[test]
    fn a_dangling_reference_is_skipped_and_its_holder_kept() {
        let mut g = base();
        g.insert(
            3,
            d(&[(b"Type", name(b"Page")), (b"Parent", r(2)), (b"Dangling", r(99))]),
        );
        g.remove(&4);
        let out = compact(&file(&g)).expect("a dangling reference is legal");
        assert!(has(&out, "/Dangling 99 0 R"), "the referring entry is still present");
    }

    /// TRAP 6 — a carried signature refuses; a blank field does not.
    #[test]
    fn a_signed_document_is_refused_and_a_blank_field_is_not() {
        let mut g = base();
        g.insert(1, d(&[(b"Type", name(b"Catalog")), (b"Pages", r(2)), (b"AcroForm", r(7))]));
        g.insert(7, d(&[(b"Fields", Value::Array(vec![r(8)]))]));
        // a blank signature field: /FT /Sig, no /V
        g.insert(8, d(&[(b"FT", name(b"Sig")), (b"T", Value::String(b"Blank".to_vec()))]));
        assert!(compact(&file(&g)).is_ok(), "a blank signature field signs nothing");

        // the same field, carrying a signature
        g.insert(
            8,
            d(&[(b"FT", name(b"Sig")), (b"T", Value::String(b"Sig1".to_vec())), (b"V", r(9))]),
        );
        g.insert(
            9,
            d(&[(b"Type", name(b"Sig")), (b"ByteRange", Value::Array(vec![Value::Integer(0); 4]))]),
        );
        assert_eq!(compact(&file(&g)), Err(Error::Signed("Sig1".into())));
    }

    /// The signer of a field inside a /Kids family is found too.
    #[test]
    fn a_signature_inside_a_kids_family_is_found() {
        let mut g = base();
        g.insert(1, d(&[(b"Type", name(b"Catalog")), (b"Pages", r(2)), (b"AcroForm", r(7))]));
        g.insert(7, d(&[(b"Fields", Value::Array(vec![r(10)]))]));
        g.insert(10, d(&[(b"T", Value::String(b"Parent".to_vec())), (b"Kids", Value::Array(vec![r(8)]))]));
        g.insert(
            8,
            d(&[(b"FT", name(b"Sig")), (b"T", Value::String(b"Kid".to_vec())), (b"V", r(9))]),
        );
        g.insert(9, d(&[(b"ByteRange", Value::Array(vec![]))]));
        assert_eq!(signed_field(&g, 1), Some("Parent.Kid".into()));
    }

    #[test]
    fn info_is_a_root() {
        let mut g = base();
        g.insert(20, d(&[(b"Title", Value::String(b"KEEP-INFO".to_vec()))]));
        let src = pdf_writer_full::write(
            &g,
            &pdf_writer_full::Trailer { root: 1, info: Some(20), version: "1.7".into(), id: None, encrypt: None },
        )
        .unwrap();
        let out = compact(&src).expect("compact");
        assert!(has(&out, "KEEP-INFO"), "/Info is reachable from the trailer");
    }

    #[test]
    fn the_output_is_one_revision_and_still_parses() {
        let mut g = base();
        g.insert(3, d(&[(b"Type", name(b"Page")), (b"Parent", r(2))]));
        let out = compact(&file(&g)).expect("compact");
        let t = String::from_utf8_lossy(&out);
        assert_eq!(t.matches("%%EOF").count(), 1);
        assert_eq!(objects_by_id(&out).len(), 3, "catalog, pages, page");
    }
}
