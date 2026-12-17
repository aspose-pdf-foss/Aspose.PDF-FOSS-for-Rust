//! Public-API smoke driver — `RedactionAnnotation::redact`.
//!
//! A redaction must genuinely REMOVE the underlying text, not merely
//! cover it. After `redact` + save the redacted text is neither
//! extractable NOR PRESENT IN THE BYTES; text outside the region
//! survives; a `Document`-bound annotation (no page) is a safe no-op.
//!
//! THE BYTE ASSERTION IS THE POINT, and until 2026-12-02 this file
//! made the claim above in prose while asserting only
//! non-extractability. It was false: the save appended an incremental
//! update to the untouched original, so the output CONTAINED ITS OWN
//! SOURCE verbatim — 789 bytes against a 592-byte source, two
//! `startxref`, two `%%EOF`, and both redacted words plainly there.
//! Extraction follows the live cross-reference table, so no
//! extraction-based test could ever have seen it.

use aspose_pdf_foss::{Document, Rectangle, RedactionAnnotation, TextAbsorber, TextFragmentAbsorber};
use std::path::{Path, PathBuf};

fn hello_world() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/text_extractor/hello_world.pdf")
}

/// The rectangle of the first text fragment on page 1 (match-all).
fn first_text_box(doc: &Document) -> Rectangle {
    let mut finder = TextFragmentAbsorber::new(); // match-all
    let page = doc.pages().get(1).unwrap();
    finder.visit_page(&page).expect("visit page");
    finder.text_fragments().get(1).unwrap().rectangle()
}

/// Extracted text of a saved PDF (reopened from bytes).
fn extracted_text(bytes: Vec<u8>) -> String {
    let doc = Document::from_bytes(bytes).expect("reopen");
    let mut a = TextAbsorber::new();
    a.visit_document(&doc).expect("visit");
    a.text().to_string()
}

#[test]
fn removes_text_in_region() {
    let mut out = Vec::new();
    {
        let doc = Document::open(hello_world()).unwrap();
        let box_ = first_text_box(&doc);
        let page = doc.pages().get(1).unwrap();
        let mut r = RedactionAnnotation::on_page(&page, box_);
        r.set_overlay_text("REDACTED".into());
        r.redact();
        doc.save_to_writer(&mut out).unwrap();
    }
    // The redacted text is no longer extractable.
    assert!(!extracted_text(out).contains("Hello"));
}

#[test]
fn keeps_text_outside_region() {
    let mut out = Vec::new();
    {
        let doc = Document::open(hello_world()).unwrap();
        let box_ = first_text_box(&doc);
        let page = doc.pages().get(1).unwrap();
        // A region well to the right of the text — no overlap.
        let away = Rectangle::new(box_.urx() + 100.0, box_.lly(), box_.urx() + 150.0, box_.ury(), true);
        let mut r = RedactionAnnotation::on_page(&page, away);
        r.redact();
        doc.save_to_writer(&mut out).unwrap();
    }
    assert!(extracted_text(out).contains("Hello"));
}

#[test]
fn document_bound_no_op() {
    let doc = Document::open(hello_world()).unwrap();
    let mut r = RedactionAnnotation::new(&doc);
    // No page binding — redact must not panic and must not change bytes.
    r.redact();
    let mut out = Vec::new();
    doc.save_to_writer(&mut out).unwrap();
    let src = std::fs::read(hello_world()).unwrap();
    assert_eq!(out, src);
}


/// The redacted text is gone FROM THE BYTES, not merely from what an
/// extractor returns.
///
/// This is the assertion the suite could not make while the save
/// appended rather than rewrote, and it is the one that fails if the
/// compaction at the end of the save is ever removed — it is what
/// takes the superseded content stream out of the file.
#[test]
fn the_redacted_text_is_absent_from_the_saved_bytes() {
    let mut out = Vec::new();
    {
        let doc = Document::open(hello_world()).unwrap();
        let box_ = first_text_box(&doc);
        let page = doc.pages().get(1).unwrap();
        let mut r = RedactionAnnotation::on_page(&page, box_);
        r.set_overlay_text("REDACTED".into());
        r.redact();
        doc.save_to_writer(&mut out).unwrap();
    }
    let text = String::from_utf8_lossy(&out);
    assert!(
        !text.contains("Hello"),
        "the redacted word must not survive anywhere in the file"
    );

    // And the file is ONE revision: an appended update would carry the
    // superseded content with it.
    assert_eq!(text.matches("startxref").count(), 1, "one cross-reference section");
    assert_eq!(text.matches("%%EOF").count(), 1, "one revision");

    // The source must not be embedded whole.
    let src = std::fs::read(hello_world()).unwrap();
    assert!(
        !out.windows(src.len().min(out.len())).any(|w| w == &src[..]),
        "the output must not contain its own source"
    );
}
