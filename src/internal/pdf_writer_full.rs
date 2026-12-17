//! Full document rewrite — `Feedstock/PDF/Spec/pdf_writer_full.yaml`
//! merged with `Feedstock/PDF/Spec/targets/rust/pdf_writer_full.yaml`.
//! Strategy lock: from_scratch, std-only.
//!
//! Takes a complete object graph and emits a whole PDF file. Nothing
//! of any previous file is carried over, WHICH IS THE ENTIRE POINT: an
//! object absent from the graph does not appear in the output in any
//! form.
//!
//! # Why this exists
//!
//! [`super::pdf_writer_incremental`] was this crate's only writer, so
//! every removal was a removal in the cross-reference table only —
//! the superseded bytes stayed in the file, unreachable through the
//! table and recoverable with a text search.
//!
//! Measured on `RedactionAnnotation::redact` + save: the output
//! contained the ENTIRE source document verbatim, redacted words
//! included, 789 bytes against a 592-byte source, two `startxref` and
//! two `%%EOF`. The text was no longer EXTRACTABLE — which is what
//! the test asserted — and plainly there in the bytes. That test's
//! own header said a redaction "must genuinely REMOVE the underlying
//! text (not merely cover it)".
//!
//! So this is not a tidier save path. It is what makes `redact` true,
//! and the same hole sits under signature removal, annotation
//! deletion and field removal.
//!
//! # Choosing between the two writers
//!
//! Appending is right for an operation that only ADDS. If an
//! operation can REMOVE anything, it must rewrite — a one-line test a
//! reviewer can apply.

use std::collections::HashMap;

use super::objects::Value;
use super::pdf_writer_incremental::{serialize_dict, serialize_stream, serialize_value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Error {
    /// The graph does not contain the object the trailer names as
    /// `/Root`. Writing the file anyway would produce a document with
    /// no catalogue.
    MissingRoot(u32),
    /// The trailer carries `/Encrypt`.
    ///
    /// A document that was parsed through its decryption filter has
    /// its strings and streams in the clear in the graph. Writing them
    /// out under an `/Encrypt` dictionary claiming otherwise produces
    /// a file no reader can open, and in the worst reading a silent
    /// disclosure. Encryption composes AFTER this, over the complete
    /// bytes, which is how the save path already calls it.
    EncryptedTrailer,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::MissingRoot(id) => {
                write!(f, "pdf_writer_full: the graph has no /Root object {id}")
            }
            Error::EncryptedTrailer => write!(
                f,
                "pdf_writer_full: refusing to write a cleartext graph under an /Encrypt \
                 dictionary; encrypt the finished bytes instead"
            ),
        }
    }
}

/// What the file needs besides its objects.
pub(crate) struct Trailer {
    pub root: u32,
    pub info: Option<u32>,
    /// The version for the header line, e.g. `"1.7"`. A CALLER INPUT:
    /// never read back out of a source file, because a rewrite has no
    /// source to read.
    pub version: String,
    /// `/ID`, when the caller has one to carry.
    pub id: Option<(Vec<u8>, Vec<u8>)>,
    /// `/Encrypt`, which is REFUSED — see [`Error::EncryptedTrailer`].
    /// Carried on the struct so the refusal is reachable rather than
    /// decorative.
    pub encrypt: Option<u32>,
}

/// Write a complete PDF file.
///
/// Object numbers are PRESERVED, gaps included, and `/Size` is the
/// highest id plus one — not the number of objects written. Measured,
/// the canonical does the same; compacting would mean rewriting every
/// reference in step, and a single missed one points at a real but
/// wrong object, which is the worst failure available.
pub(crate) fn write(
    objects: &HashMap<u32, Value>,
    trailer: &Trailer,
) -> Result<Vec<u8>, Error> {
    if trailer.encrypt.is_some() {
        return Err(Error::EncryptedTrailer);
    }
    if !objects.contains_key(&trailer.root) {
        return Err(Error::MissingRoot(trailer.root));
    }

    let mut ids: Vec<u32> = objects.keys().copied().filter(|id| *id != 0).collect();
    ids.sort_unstable();

    let mut out: Vec<u8> = Vec::new();
    // §7.5.2: the header, then a comment line of four bytes above
    // 0x7F. Legal to omit, but it marks the file as text and a tool
    // that transfers it may mangle the binary streams.
    out.extend_from_slice(format!("%PDF-{}\n", trailer.version).as_bytes());
    out.extend_from_slice(&[b'%', 0xE2, 0xE3, 0xCF, 0xD3, b'\n']);

    let mut offsets: Vec<(u32, usize)> = Vec::with_capacity(ids.len());
    for id in &ids {
        let value = &objects[id];
        offsets.push((*id, out.len()));
        out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        // A STREAM IS NOT A VALUE HERE. The shared value serialiser
        // treats a stream as unreachable, because the incremental
        // writer frames one separately and rejects a nested one; this
        // writer therefore dispatches, and the gate caught the
        // omission on the first run.
        match value {
            Value::Stream { dict, body } => serialize_stream(&mut out, dict, body),
            other => serialize_value(&mut out, other),
        }
        out.extend_from_slice(b"\nendobj\n");
    }

    let size = ids.last().map(|m| m + 1).unwrap_or(1);
    let startxref = out.len();
    out.extend_from_slice(&xref_table(&offsets, size));

    let mut entries: Vec<(Vec<u8>, Value)> = vec![
        (b"Size".to_vec(), Value::Integer(size as i64)),
        (b"Root".to_vec(), Value::Ref { id: trailer.root, gen: 0 }),
    ];
    if let Some(info) = trailer.info {
        entries.push((b"Info".to_vec(), Value::Ref { id: info, gen: 0 }));
    }
    if let Some((a, b)) = trailer.id.as_ref() {
        entries.push((
            b"ID".to_vec(),
            Value::Array(vec![Value::String(a.clone()), Value::String(b.clone())]),
        ));
    }
    // NO `/Prev`: a rewrite has no previous cross-reference section,
    // and emitting one would name an offset into a file that no longer
    // exists.
    out.extend_from_slice(b"trailer\n");
    serialize_dict(&mut out, &entries);
    out.extend_from_slice(format!("\nstartxref\n{startxref}\n%%EOF\n").as_bytes());
    Ok(out)
}

/// The cross-reference table.
///
/// ONE SUBSECTION PER CONTIGUOUS RUN of object numbers — a table with
/// gaps is not one subsection with holes in it, and a reader that
/// trusts a subsection's count finds the wrong object if it is.
///
/// Object 0 heads the free list and always leads the first subsection.
///
/// EVERY ENTRY IS EXACTLY 20 BYTES: ten digits of offset, a space,
/// five of generation, a space, the type letter, and a TWO-BYTE line
/// ending (§7.5.4). A single newline makes 19-byte entries, which a
/// scanning reader forgives and a seeking one reads as garbage — the
/// most common way a hand-written table fails.
fn xref_table(offsets: &[(u32, usize)], size: u32) -> Vec<u8> {
    let mut runs: Vec<Vec<(u32, usize, bool)>> = Vec::new();
    // The free-list head, which is object 0 whether or not the graph
    // mentions it.
    let mut current: Vec<(u32, usize, bool)> = vec![(0, 0, true)];
    let mut expected = 1u32;
    for (id, offset) in offsets {
        if *id == expected {
            current.push((*id, *offset, false));
        } else {
            runs.push(std::mem::take(&mut current));
            current = vec![(*id, *offset, false)];
        }
        expected = id + 1;
    }
    if !current.is_empty() {
        runs.push(current);
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"xref\n");
    for run in &runs {
        let first = run[0].0;
        out.extend_from_slice(format!("{first} {}\n", run.len()).as_bytes());
        for (_, offset, free) in run {
            let (gen, kind) = if *free { (65535u32, b'f') } else { (0u32, b'n') };
            out.extend_from_slice(format!("{offset:010} {gen:05} ").as_bytes());
            out.push(kind);
            out.extend_from_slice(b"\r\n");
        }
    }
    let _ = size;
    out
}

// =====================================================================
// Hand-authored gate driver — parse_serialize_roundtrip gate.
// Primitive: pdf_writer_full
//
// In-crate because the primitive takes an object graph, which no
// integration test can build without the object model.
//
// THE CENTRAL ASSERTION IS A NEGATIVE ONE. Every structural rule below
// is also satisfied by a writer that appends to the original file, so
// what distinguishes a rewrite is that bytes belonging only to an
// object the caller did not pass DO NOT APPEAR. That is trap 4, it is
// the reason the primitive exists, and it is the only rule no amount
// of structural checking implies.
// =====================================================================
// This writer does not choose WHICH objects a rewrite keeps. Copying
// every object the cross-reference table calls in-use would carry each
// DEREFERENCED one straight over — a deleted annotation is still in-use
// in the table. Choosing is `document_compact::compact`'s job, which
// keeps only what the trailer reaches; this writer writes whatever graph
// it is handed.


#[cfg(test)]
mod freeze {
    use super::*;

    fn dict(entries: &[(&[u8], Value)]) -> Value {
        Value::Dict(entries.iter().map(|(k, v)| (k.to_vec(), v.clone())).collect())
    }

    /// A minimal three-object document: catalogue, page tree, one page.
    fn graph() -> HashMap<u32, Value> {
        let mut g = HashMap::new();
        g.insert(
            1,
            dict(&[
                (b"Type", Value::Name(b"Catalog".to_vec())),
                (b"Pages", Value::Ref { id: 2, gen: 0 }),
            ]),
        );
        g.insert(
            2,
            dict(&[
                (b"Type", Value::Name(b"Pages".to_vec())),
                (b"Kids", Value::Array(vec![Value::Ref { id: 3, gen: 0 }])),
                (b"Count", Value::Integer(1)),
            ]),
        );
        g.insert(
            3,
            dict(&[
                (b"Type", Value::Name(b"Page".to_vec())),
                (b"Parent", Value::Ref { id: 2, gen: 0 }),
            ]),
        );
        g
    }

    fn trailer() -> Trailer {
        Trailer {
            root: 1,
            info: None,
            version: "1.7".to_string(),
            id: None,
            encrypt: None,
        }
    }

    /// The cross-reference entries, read the way a SEEKING reader
    /// reads them: take the subsection header, then exactly that many
    /// 20-byte records.
    ///
    /// The first version of this helper scanned for things that looked
    /// like entries and silently skipped the free-list head, which is
    /// precisely the entry one of these tests is about. A parser that
    /// mirrors the format is both simpler and the better instrument.
    /// Byte-level search; see the note in `xref_entries`.
    fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack.windows(needle.len()).position(|w| w == needle)
    }

    /// The cross-reference table as bytes, from `xref` to `trailer`.
    fn table(bytes: &[u8]) -> Vec<u8> {
        let at = find(bytes, b"\nxref\n").expect("a table") + 1;
        let end = find(&bytes[at..], b"trailer").expect("a trailer") + at;
        bytes[at..end].to_vec()
    }

    pub(super) fn xref_entries(bytes: &[u8]) -> Vec<Vec<u8>> {
        // SEARCHED IN THE BYTES, not in a lossy string. The header's
        // binary comment line is four bytes above 0x7F, and
        // `from_utf8_lossy` turns each into a THREE-byte replacement
        // character — so a string index is eight bytes ahead of the
        // byte index it looks like, and the first version of this
        // helper read the table from the middle of an entry. The
        // marker that trap 1 requires is what breaks naive indexing.
        let at = find(bytes, b"\nxref\n").expect("a table") + 1;
        let mut i = at + 5; // past "xref\n"
        let mut out = Vec::new();
        while let Some(nl) = bytes[i..].iter().position(|b| *b == b'\n') {
            // A subsection header: "<first> <count>\n".
            let line_end = i + nl;
            let header = String::from_utf8_lossy(&bytes[i..line_end]).to_string();
            let mut parts = header.split_ascii_whitespace();
            let (Some(_first), Some(count)) = (parts.next(), parts.next()) else { break };
            let Ok(count) = count.parse::<usize>() else { break };
            i = line_end + 1;
            for _ in 0..count {
                if i + 20 > bytes.len() {
                    break;
                }
                out.push(bytes[i..i + 20].to_vec());
                i += 20;
            }
            if bytes[i..].starts_with(b"trailer") {
                break;
            }
        }
        out
    }

    #[test]
    fn the_output_parses_back_to_the_same_graph() {
        let g = graph();
        let bytes = write(&g, &trailer()).expect("write");
        let back = crate::internal::page_structure::objects_by_id(&bytes);
        assert_eq!(back.len(), g.len(), "every object comes back: {:?}", back.keys());
        for (id, value) in &g {
            assert_eq!(back.get(id), Some(value), "object {id} differs");
        }
    }

    /// TRAP 4, the rule the primitive exists for.
    #[test]
    fn an_object_left_out_does_not_appear_in_the_output() {
        let mut g = graph();
        g.insert(
            9,
            dict(&[
                (b"Type", Value::Name(b"Secret".to_vec())),
                (b"Note", Value::String(b"REDACT-ME-9f3a".to_vec())),
            ]),
        );
        let with = write(&g, &trailer()).expect("write");
        assert!(
            String::from_utf8_lossy(&with).contains("REDACT-ME-9f3a"),
            "the control: the string IS there when its object is passed"
        );

        g.remove(&9);
        let without = write(&g, &trailer()).expect("write");
        assert!(
            !String::from_utf8_lossy(&without).contains("REDACT-ME-9f3a"),
            "an object left out must not appear in ANY form — this is the whole point"
        );
        assert!(
            !String::from_utf8_lossy(&without).contains("Secret"),
            "nor its type name"
        );
    }

    /// TRAP 1. Caught only by a reader that SEEKS; a scanning one
    /// forgives a 19-byte entry, so the test measures the width.
    #[test]
    fn every_xref_entry_is_exactly_twenty_bytes() {
        let bytes = write(&graph(), &trailer()).expect("write");
        let entries = xref_entries(&bytes);
        assert!(!entries.is_empty(), "there are entries at all");
        for (n, e) in entries.iter().enumerate() {
            assert_eq!(e.len(), 20, "entry {n} is {} bytes: {e:?}", e.len());
            assert_eq!(e[18], b'\r', "entry {n} must end CR LF, not one newline");
            assert_eq!(e[19], b'\n');
        }
    }

    #[test]
    fn object_zero_heads_the_free_list() {
        let bytes = write(&graph(), &trailer()).expect("write");
        let entries = xref_entries(&bytes);
        let first = &entries[0];
        assert_eq!(&first[..10], b"0000000000", "object 0's offset");
        assert_eq!(&first[11..16], b"65535", "and its generation");
        assert_eq!(first[17], b'f', "and it is FREE");
        let t = table(&bytes);
        let head = String::from_utf8_lossy(&t);
        assert!(head.starts_with("xref\n0 "), "the first subsection starts at 0: {head:.24}");
    }

    /// TRAP 2: gaps are preserved, and `/Size` is the highest id plus
    /// one rather than the number of objects.
    #[test]
    fn gaps_are_preserved_and_split_the_table_into_subsections() {
        let mut g = graph();
        g.insert(7, dict(&[(b"Type", Value::Name(b"Far".to_vec()))]));
        let bytes = write(&g, &trailer()).expect("write");
        let t = table(&bytes);
        let head = String::from_utf8_lossy(&t).to_string();
        let whole = String::from_utf8_lossy(&bytes).to_string();

        // ids are 1,2,3 then 7 -> two subsections, the first including 0.
        assert!(head.contains("0 4\n"), "a run of 0..3: {head:.60}");
        assert!(head.contains("7 1\n"), "and a separate run for 7: {head:.60}");
        assert!(whole.contains("/Size 8"), "Size is the highest id plus one, not the count");

        // And it still parses, with the gap intact.
        let back = crate::internal::page_structure::objects_by_id(&bytes);
        assert_eq!(back.len(), 4);
        assert!(back.contains_key(&7) && !back.contains_key(&4));
    }

    /// TRAP 3: the length is the body's, whatever the dictionary said.
    #[test]
    fn a_streams_length_is_recomputed() {
        let mut g = graph();
        let body = b"BT /F1 12 Tf (hi) Tj ET".to_vec();
        g.insert(
            4,
            Value::Stream {
                dict: vec![(b"Length".to_vec(), Value::Integer(999_999))],
                body: body.clone(),
            },
        );
        let bytes = write(&g, &trailer()).expect("write");
        assert!(
            String::from_utf8_lossy(&bytes).contains(&format!("/Length {}", body.len())),
            "the body's real length, not the 999999 the dictionary claimed"
        );
        let back = crate::internal::page_structure::objects_by_id(&bytes);
        match back.get(&4) {
            Some(Value::Stream { body: got, .. }) => assert_eq!(got, &body),
            other => panic!("the stream did not come back: {other:?}"),
        }
    }

    #[test]
    fn no_prev_is_emitted() {
        let bytes = write(&graph(), &trailer()).expect("write");
        assert!(
            !String::from_utf8_lossy(&bytes).contains("/Prev"),
            "a rewrite has no previous cross-reference section"
        );
    }

    #[test]
    fn the_header_carries_the_callers_version_and_a_binary_comment() {
        let mut t = trailer();
        t.version = "1.4".to_string();
        let bytes = write(&graph(), &t).expect("write");
        assert!(bytes.starts_with(b"%PDF-1.4\n"), "the caller's version");
        assert_eq!(&bytes[9..15], &[b'%', 0xE2, 0xE3, 0xCF, 0xD3, b'\n'], "the binary marker");
    }

    #[test]
    fn a_missing_root_and_an_encrypted_trailer_are_both_refused() {
        let g = graph();
        let mut t = trailer();
        t.root = 42;
        assert_eq!(write(&g, &t), Err(Error::MissingRoot(42)));

        let mut t = trailer();
        t.encrypt = Some(5);
        assert_eq!(write(&g, &t), Err(Error::EncryptedTrailer));
    }

    #[test]
    fn the_id_and_info_entries_travel_when_given() {
        let mut g = graph();
        g.insert(6, dict(&[(b"Producer", Value::String(b"x".to_vec()))]));
        let mut t = trailer();
        t.info = Some(6);
        t.id = Some((b"\x01\x02".to_vec(), b"\x03\x04".to_vec()));
        let bytes = write(&g, &t).expect("write");
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Info 6 0 R"));
        assert!(text.contains("/ID"));
    }
}
