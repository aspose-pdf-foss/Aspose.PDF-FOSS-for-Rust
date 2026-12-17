//! An annotation's text survives a save — `text_string` anchor, assertion
//! `an_annotations_text_survives_a_save`.
//!
//! The writer put UTF-8 bytes in /Contents, /T, /Subj and /NM and the
//! reader, correctly, took them as PDFDocEncoding: "Grüße" came back from
//! one save as "GrÃ¼ÃŸe". Measured on the canonical: text that fits
//! PDFDocEncoding is written in it, anything else as UTF-16BE behind
//! FE FF.

#[path = "../common/mod.rs"]
mod common;

use aspose_pdf_foss::*;
use std::path::PathBuf;

fn single_page() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pages_tree/single.pdf")
}

#[test]
fn an_annotations_text_survives_a_save() {
    let doc = Document::open(single_page()).unwrap();
    {
        let page = doc.pages().get(1).unwrap();
        let mut a = TextAnnotation::on_page(&page, Rectangle::new(10.0, 10.0, 30.0, 30.0, false));
        a.set_contents("Grüße".into());
        a.set_title("Jörg".into());
        a.set_subject("Café".into());
        page.annotations().add(Box::new(a));
        let mut b = TextAnnotation::on_page(&page, Rectangle::new(40.0, 10.0, 60.0, 30.0, false));
        b.set_contents("plain".into());
        b.set_title("Кир".into());
        page.annotations().add(Box::new(b));
    }
    let out = common::unique_temp("text_string_annotation.pdf");
    doc.save_to(&out).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    for written in [r"/Contents (Gr\374\337e)", r"/T (J\366rg)", r"/Subj (Caf\351)", r"/T (\376\377\004\032\0048\004@)"] {
        assert!(text.contains(written), "{written} is not in the file");
    }

    let back = Document::open(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    let page = back.pages().get(1).unwrap();
    let annotations = page.annotations();
    // The model reads back the contents; the author and subject have no
    // public reader on a loaded annotation, and their bytes are checked
    // above.
    let contents: Vec<String> =
        (0..annotations.count()).filter_map(|i| annotations.get(i).ok()).map(|a| a.contents().to_string()).collect();
    assert_eq!(contents, ["Grüße", "plain"]);
}
