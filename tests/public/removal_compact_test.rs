// Hand-authored gate driver — the facade half of `document_compact`.
//
// Each case deletes an item, saves, and asserts the item's content is
// GONE FROM THE BYTES — an append alone would leave it behind the new
// cross-reference table. Each pairs that with a CONTROL asserting the
// content was in the source, because an absence check passes
// vacuously when the string was never there — as it does for a
// document-info edit that never reached the file at all.

use aspose_pdf_foss::*;
use std::path::{Path, PathBuf};

#[path = "../common/mod.rs"]
mod common;

fn has(p: &PathBuf, m: &str) -> bool {
    String::from_utf8_lossy(&std::fs::read(p).unwrap()).contains(m)
}

fn revisions(p: &PathBuf) -> usize {
    String::from_utf8_lossy(&std::fs::read(p).unwrap()).matches("%%EOF").count()
}

fn annotated(label: &str, marker: &str, pages: usize, on: usize) -> PathBuf {
    let src = common::unique_temp(format!("rc_{label}_src.pdf"));
    let doc = Document::new();
    for _ in 0..pages {
        doc.pages().add();
    }
    let page = doc.pages().get(on).unwrap();
    let mut a = TextAnnotation::on_page(&page, Rectangle::new(10.0, 10.0, 50.0, 50.0, true));
    a.set_contents(marker.into());
    page.annotations().add(Box::new(a));
    doc.save_to(&src).unwrap();
    assert!(has(&src, marker), "CONTROL: the marker is in the source");
    src
}

#[test]
fn a_deleted_annotation_leaves_the_file() {
    let src = annotated("annot", "LEAK-ANNOT-7f3a", 1, 1);
    let out = common::unique_temp("rc_annot_out.pdf");
    let doc = Document::open(&src).unwrap();
    doc.pages().get(1).unwrap().annotations().delete_all();
    doc.save_to(&out).unwrap();
    assert!(!has(&out, "LEAK-ANNOT-7f3a"), "the deleted annotation's content is gone");
    assert_eq!(revisions(&out), 1, "and the file was rewritten, not appended to");
}

#[test]
fn a_deleted_page_leaves_the_file() {
    let src = annotated("page", "LEAK-PAGE-1c9e", 2, 2);
    let out = common::unique_temp("rc_page_out.pdf");
    let doc = Document::open(&src).unwrap();
    doc.pages().delete(2);
    doc.save_to(&out).unwrap();
    assert!(!has(&out, "LEAK-PAGE-1c9e"), "the deleted page's content is gone");
    assert_eq!(Document::open(&out).unwrap().pages().count(), 1, "and one page remains");
}

#[test]
fn a_deleted_embedded_file_leaves_the_file() {
    let payload = common::unique_temp("rc_payload.txt");
    std::fs::write(&payload, b"LEAK-EMBED-9d01").unwrap();
    let src = common::unique_temp("rc_embed_src.pdf");
    {
        let mut doc = Document::new();
        doc.pages().add();
        doc.embedded_files_mut()
            .add(FileSpecification::with_file(payload.to_string_lossy().into_owned()));
        doc.save_to(&src).unwrap();
    }
    assert!(has(&src, "LEAK-EMBED-9d01"), "CONTROL: the payload is in the source");
    let out = common::unique_temp("rc_embed_out.pdf");
    let mut doc = Document::open(&src).unwrap();
    doc.embedded_files_mut().delete_all();
    doc.save_to(&out).unwrap();
    assert!(!has(&out, "LEAK-EMBED-9d01"), "the deleted file's payload is gone");
}

#[test]
fn a_removed_form_field_leaves_the_file() {
    let src = common::unique_temp("rc_field_src.pdf");
    {
        let mut doc = Document::new();
        doc.pages().add();
        let page = doc.pages().get(1).unwrap();
        let mut f = TextBoxField::on_page(&page, Rectangle::new(10.0, 10.0, 200.0, 30.0, true));
        f.set_partial_name("secret_field".into());
        f.set_value("LEAK-FIELD-5e77".into());
        doc.form_mut().add(Box::new(f));
        doc.save_to(&src).unwrap();
    }
    assert!(has(&src, "LEAK-FIELD-5e77"), "CONTROL: the value is in the source");
    let out = common::unique_temp("rc_field_out.pdf");
    {
        let mut e = FormEditor::with_document_and_dest(
            Document::open(&src).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        e.remove_field("secret_field");
        e.save().unwrap();
    }
    assert!(!has(&out, "LEAK-FIELD-5e77"), "the removed field's value is gone");
}

/// An ADDITION does not trigger a rewrite: an append keeps a signature
/// valid, a rewrite does not, so only a removal pays that price.
#[test]
fn an_addition_still_appends() {
    let src = annotated("add", "KEEP-ME", 1, 1);
    let before = revisions(&src);
    let out = common::unique_temp("rc_add_out.pdf");
    let doc = Document::open(&src).unwrap();
    let page = doc.pages().get(1).unwrap();
    let mut a = TextAnnotation::on_page(&page, Rectangle::new(60.0, 60.0, 90.0, 90.0, true));
    a.set_contents("SECOND".into());
    page.annotations().add(Box::new(a));
    doc.save_to(&out).unwrap();
    assert!(
        revisions(&out) > before,
        "an addition appends a revision rather than rewriting"
    );
}

/// A SIGNED document is refused — a declared divergence. The canonical
/// was measured to turn a VALID signature INVALID on any save, with no
/// warning; this refuses and names the field, and the input is
/// untouched.
#[test]
fn removing_content_from_a_signed_document_is_refused() {
    let signed = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/signature_remove/one_signature.pdf");
    let reader = PdfFileSignature::with_document(Document::open(&signed).unwrap());
    assert!(reader.verify_signature("Signature1"), "CONTROL: the signature verifies");

    let before = std::fs::read(&signed).unwrap();
    let out = common::unique_temp("rc_signed_out.pdf");
    let doc = Document::open(&signed).unwrap();
    doc.pages().get(1).unwrap().annotations().delete_all();
    let err = doc.save_to(&out).expect_err("a removal from a signed document must refuse");
    let message = format!("{err}");
    assert!(
        message.contains("Signature1") && message.contains("signed"),
        "the refusal names the signature it protects: {message}"
    );
    assert_eq!(std::fs::read(&signed).unwrap(), before, "the input is untouched");
}

// ---- document information --------------------------------------
//
// Every edit through `Document::info_mut()` persists, and a document
// with no `/Info` can be given one — the canonical persists every key
// and creates `/Info`, measured.

/// Whether `text` appears in the file in ANY of the spellings a value
/// can take: plain, raw UTF-16BE, or the octal-escaped UTF-16BE literal
/// this crate's info writer emits — `(\376\377\000N\000E...)`.
///
/// A plain-text search reports a persisted author as missing: the
/// value is there, spelled in a way the search cannot see. An absence
/// check needs every spelling, or it passes for the wrong reason.
fn has_text(p: &PathBuf, text: &str) -> bool {
    let bytes = std::fs::read(p).unwrap();
    let utf16: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
    let escaped: String = utf16
        .iter()
        .map(|b| match *b {
            0x20..=0x7e if !matches!(*b, b'(' | b')' | b'\\') => (*b as char).to_string(),
            other => format!("\\{other:03o}"),
        })
        .collect();
    let lossy = String::from_utf8_lossy(&bytes);
    lossy.contains(text)
        || bytes.windows(utf16.len()).any(|w| w == utf16.as_slice())
        || lossy.contains(&escaped)
}

fn with_info() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/metadata/with_info.pdf")
}

#[test]
fn setting_the_author_alone_persists() {
    let out = common::unique_temp("rc_info_author.pdf");
    {
        let mut d = Document::open(with_info()).unwrap();
        d.info_mut().set_author("NEW-AUTHOR-x1");
        d.save_to(&out).unwrap();
    }
    // "Persists" means a reader gets it back, so the model is the
    // assertion; the byte check confirms the spelling question too.
    assert_eq!(Document::open(&out).unwrap().info().author(), "NEW-AUTHOR-x1");
    assert!(has_text(&out, "NEW-AUTHOR-x1"), "and it is in the file, in some spelling");
}

#[test]
fn removing_an_info_key_takes_its_value_out_of_the_file() {
    let marker = "libforge test smoke metadata";
    assert!(has(&with_info(), marker), "CONTROL: the keywords are in the source");
    let out = common::unique_temp("rc_info_remove.pdf");
    {
        let mut d = Document::open(with_info()).unwrap();
        d.info_mut().remove("Keywords");
        d.save_to(&out).unwrap();
    }
    assert_eq!(Document::open(&out).unwrap().info().keywords(), "", "the key is gone");
    assert!(!has_text(&out, marker), "and so is its value, in EVERY spelling");
}

#[test]
fn a_document_without_info_gets_one() {
    let src = common::unique_temp("rc_noinfo_src.pdf");
    {
        let doc = Document::new();
        doc.pages().add();
        doc.save_to(&src).unwrap();
    }
    let out = common::unique_temp("rc_noinfo_out.pdf");
    {
        let mut d = Document::open(&src).unwrap();
        d.info_mut().set_author("CREATED-AUTHOR");
        d.info_mut().add("Custom", "CUSTOM-VAL-9").unwrap();
        d.save_to(&out).unwrap();
    }
    let d = Document::open(&out).unwrap();
    assert_eq!(d.info().author(), "CREATED-AUTHOR", "a missing /Info is created");
    assert!(
        d.info().entries().iter().any(|(k, v)| k == "Custom" && v == "CUSTOM-VAL-9"),
        "a custom key persists too: {:?}",
        d.info().entries()
    );
}

#[test]
fn an_untouched_document_resaves_byte_identical() {
    let out = common::unique_temp("rc_untouched.pdf");
    Document::open(with_info()).unwrap().save_to(&out).unwrap();
    assert_eq!(
        std::fs::read(&out).unwrap(),
        std::fs::read(with_info()).unwrap(),
        "loaded info must start clean, or every open would rewrite it"
    );
}

// ---- form widgets ----------------------------------------------
//
// The form writer re-emits every field as a new object, so each
// page's /Annots must lose the old widgets, not gain the new ones
// beside them: adding one field to a two-field document leaves THREE
// widgets on the page, not five with every old one drawing twice.

fn widgets_on_last_page_object(p: &PathBuf) -> usize {
    let t = String::from_utf8_lossy(&std::fs::read(p).unwrap()).into_owned();
    let i = t.rfind("/Type /Page\n").or_else(|| t.rfind("/Type /Page ")).unwrap();
    let seg = &t[i..i + t[i..].find("endobj").unwrap()];
    seg.find("/Annots")
        .map(|j| {
            let s = &seg[j..];
            s[..s.find(']').unwrap() + 1].matches(" R").count()
        })
        .unwrap_or(0)
}

#[test]
fn rewriting_a_form_does_not_duplicate_its_widgets() {
    let src = common::unique_temp("rc_dup_src.pdf");
    {
        let mut doc = Document::new();
        doc.pages().add();
        let page = doc.pages().get(1).unwrap();
        for (n, y) in [("A", 10.0), ("B", 50.0)] {
            let mut f = TextBoxField::on_page(&page, Rectangle::new(10.0, y, 200.0, y + 20.0, true));
            f.set_partial_name(n.into());
            doc.form_mut().add(Box::new(f));
        }
        doc.save_to(&src).unwrap();
    }
    assert_eq!(widgets_on_last_page_object(&src), 2, "CONTROL: two widgets to start");

    let out = common::unique_temp("rc_dup_out.pdf");
    {
        let mut doc = Document::open(&src).unwrap();
        let page = doc.pages().get(1).unwrap();
        let mut f = TextBoxField::on_page(&page, Rectangle::new(10.0, 90.0, 200.0, 110.0, true));
        f.set_partial_name("C".into());
        doc.form_mut().add(Box::new(f));
        doc.save_to(&out).unwrap();
    }
    assert_eq!(widgets_on_last_page_object(&out), 3, "three fields, three widgets — not five");
}
