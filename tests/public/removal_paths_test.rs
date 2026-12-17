// Gate for the removal paths beyond the first five.
//
// A check of the bytes alone cannot tell "removed but the bytes remain"
// from "never removed at all". Every case below therefore asserts on
// BOTH the model and the bytes, and pairs each absence with a control
// that the thing was there to begin with — on both sides: a loaded
// document's artifacts are never read into the model, so "zero after
// deleting" proves nothing there without one.

use aspose_pdf_foss::*;
use std::path::{Path, PathBuf};

#[path = "../common/mod.rs"]
mod common;

/// Plain, raw UTF-16BE, or octal-escaped UTF-16BE — every spelling a
/// value can take in this crate's output.
fn has_text(p: &PathBuf, text: &str) -> bool {
    let bytes = std::fs::read(p).unwrap();
    let utf16: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
    let escaped: String = utf16
        .iter()
        .map(|b| match *b {
            0x20..=0x7e if !matches!(*b, b'(' | b')' | b'\\') => (*b as char).to_string(),
            o => format!("\\{o:03o}"),
        })
        .collect();
    let lossy = String::from_utf8_lossy(&bytes);
    lossy.contains(text)
        || bytes.windows(utf16.len()).any(|w| w == utf16.as_slice())
        || lossy.contains(&escaped)
}

fn one_page() -> Document {
    let d = Document::new();
    d.pages().add();
    d
}

fn written(doc: &Document, label: &str) -> PathBuf {
    let p = common::unique_temp(format!("rpt_{label}_src.pdf"));
    doc.save_to(&p).unwrap();
    p
}

#[test]
fn deleting_outlines_removes_them_from_the_file() {
    let doc = one_page();
    let it = OutlineItemCollection::new(doc.outlines());
    it.set_title("LEAK-OUTLINE-a1".into());
    doc.outlines().add(&it);
    let src = written(&doc, "outline");
    assert!(has_text(&src, "LEAK-OUTLINE-a1"), "CONTROL: bytes");
    let d = Document::open(&src).unwrap();
    assert_eq!(d.outlines().count(), 1, "CONTROL: model");
    d.outlines().delete();
    let out = common::unique_temp("rpt_outline_out.pdf");
    d.save_to(&out).unwrap();
    assert_eq!(Document::open(&out).unwrap().outlines().count(), 0);
    assert!(!has_text(&out, "LEAK-OUTLINE-a1"), "the title left the bytes");
}

/// This one did not REMOVE at all: the editor cleared only its own
/// list and left the document's bookmarks in place.
#[test]
fn the_bookmark_editor_deletes_the_documents_bookmarks() {
    let doc = one_page();
    for t in ["KEEP-ME", "LEAK-BOOKMARK-b2"] {
        let it = OutlineItemCollection::new(doc.outlines());
        it.set_title(t.into());
        doc.outlines().add(&it);
    }
    let src = written(&doc, "bm");
    assert!(has_text(&src, "LEAK-BOOKMARK-b2"), "CONTROL");

    let out = common::unique_temp("rpt_bm_named_out.pdf");
    let mut e = PdfBookmarkEditor::with_document(Document::open(&src).unwrap());
    e.delete_bookmarks_named("LEAK-BOOKMARK-b2");
    e.save(&out).unwrap();
    let back = Document::open(&out).unwrap();
    assert_eq!(back.outlines().count(), 1, "only the named one went");
    assert_eq!(back.outlines().get(1).title(), "KEEP-ME");
    assert!(!has_text(&out, "LEAK-BOOKMARK-b2"));

    let all = common::unique_temp("rpt_bm_all_out.pdf");
    let mut e = PdfBookmarkEditor::with_document(Document::open(&src).unwrap());
    e.delete_bookmarks();
    e.save(&all).unwrap();
    assert_eq!(Document::open(&all).unwrap().outlines().count(), 0);
    assert!(!has_text(&all, "KEEP-ME") && !has_text(&all, "LEAK-BOOKMARK-b2"));
}

#[test]
fn removing_a_named_destination_removes_it_from_the_file() {
    let mut doc = one_page();
    doc.named_destinations_mut()
        .add("LEAK-NDEST-c3".into(), Box::new(FitExplicitDestination::new(1)));
    let src = written(&doc, "nd");
    assert!(has_text(&src, "LEAK-NDEST-c3"), "CONTROL");
    let mut d = Document::open(&src).unwrap();
    assert!(d.named_destinations().names().iter().any(|n| n == "LEAK-NDEST-c3"), "CONTROL: model");
    d.named_destinations_mut().remove("LEAK-NDEST-c3");
    let out = common::unique_temp("rpt_nd_out.pdf");
    d.save_to(&out).unwrap();
    assert!(!Document::open(&out).unwrap().named_destinations().names().iter().any(|n| n == "LEAK-NDEST-c3"));
    assert!(!has_text(&out, "LEAK-NDEST-c3"));
}

#[test]
fn removing_an_xmp_entry_removes_it_from_the_file() {
    let mut doc = one_page();
    doc.metadata_mut().add("xmp:Secret", XmpValue::from_string("LEAK-XMP-d4")).unwrap();
    let src = written(&doc, "xmp");
    assert!(has_text(&src, "LEAK-XMP-d4"), "CONTROL");
    let mut d = Document::open(&src).unwrap();
    assert!(d.metadata().contains_key("xmp:Secret"), "CONTROL: model");
    d.metadata_mut().remove("xmp:Secret");
    let out = common::unique_temp("rpt_xmp_out.pdf");
    d.save_to(&out).unwrap();
    assert!(!Document::open(&out).unwrap().metadata().contains_key("xmp:Secret"));
    assert!(!has_text(&out, "LEAK-XMP-d4"));
}

/// This one did not REMOVE at all: `remove_label` raised no flag, so
/// the save saw a clean collection — while returning `true`.
#[test]
fn removing_a_page_label_persists() {
    let mut doc = one_page();
    let mut l = PageLabel::new();
    l.set_prefix("LEAK-LABEL-e5".into());
    doc.page_labels_mut().update_label(1, l);
    let src = written(&doc, "label");
    assert!(has_text(&src, "LEAK-LABEL-e5"), "CONTROL");
    let mut d = Document::open(&src).unwrap();
    assert_eq!(d.page_labels().get_label(1).prefix(), "LEAK-LABEL-e5", "CONTROL: model");
    assert!(d.page_labels_mut().remove_label(1));
    let out = common::unique_temp("rpt_label_out.pdf");
    d.save_to(&out).unwrap();
    assert_ne!(Document::open(&out).unwrap().page_labels().get_label(1).prefix(), "LEAK-LABEL-e5");
    assert!(!has_text(&out, "LEAK-LABEL-e5"));
}

#[test]
fn deleting_images_removes_their_bytes() {
    let jpg = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/dctdecode/gradient_32.jpg")).unwrap();
    // DCT data is stored raw, so a slice of the JPEG is a slice of the file.
    let needle = jpg[jpg.len() / 2..jpg.len() / 2 + 24].to_vec();
    let doc = one_page();
    doc.pages()
        .get(1)
        .unwrap()
        .add_image(&jpg, Rectangle::new(10.0, 10.0, 60.0, 60.0, true), None, false)
        .unwrap();
    let src = written(&doc, "img");
    let in_file = |p: &PathBuf| std::fs::read(p).unwrap().windows(24).any(|w| w == needle.as_slice());
    assert!(in_file(&src), "CONTROL: the image data is in the source");
    let before = Document::open(&src).unwrap().pages().get(1).unwrap().resources().images().count();
    assert_eq!(before, 1, "CONTROL: model");

    let out = common::unique_temp("rpt_img_out.pdf");
    let mut e = PdfContentEditor::with_document(Document::open(&src).unwrap());
    e.delete_image_all();
    e.save(&out).unwrap();
    assert_eq!(Document::open(&out).unwrap().pages().get(1).unwrap().resources().images().count(), 0);
    assert!(!in_file(&out), "the image data left the file");
}

/// This one did not REMOVE at all, and was a regression from earlier
/// the same day: the field's `/A` came back through the verbatim carry
/// that stops a form rewrite dropping actions — so the script survived
/// the call and would still run. The canonical removes the activation
/// action only, leaving `/AA` scripts in place; so does this.
#[test]
fn removing_a_field_action_removes_its_script() {
    let src = common::unique_temp("rpt_js_src.pdf");
    {
        let mut e = FormEditor::with_document_and_dest(one_page(), src.to_string_lossy().into_owned());
        e.add_field(FieldType::Text, "f", 1, 10.0, 10.0, 100.0, 30.0);
        e.set_field_script("f", "app.alert('LEAK-JS-h8');");
        e.save().unwrap();
    }
    assert!(has_text(&src, "LEAK-JS-h8"), "CONTROL");
    let out = common::unique_temp("rpt_js_out.pdf");
    {
        let mut e = FormEditor::with_document_and_dest(Document::open(&src).unwrap(), out.to_string_lossy().into_owned());
        e.remove_field_action("f");
        e.save().unwrap();
    }
    assert!(!has_text(&out, "LEAK-JS-h8"), "the script is gone — not superseded, gone");
    assert_eq!(Document::open(&out).unwrap().form().count(), 1, "and the field itself stays");
}

#[test]
fn removing_the_open_action_removes_its_script() {
    let src = common::unique_temp("rpt_oa_src.pdf");
    {
        let mut e = PdfContentEditor::with_document(one_page());
        e.add_document_additional_action(PdfContentEditor::DOCUMENT_OPEN, "app.alert('LEAK-OPENJS-k1');");
        e.save(&src).unwrap();
    }
    assert!(has_text(&src, "LEAK-OPENJS-k1"), "CONTROL");
    let out = common::unique_temp("rpt_oa_out.pdf");
    {
        let mut e = PdfContentEditor::with_document(Document::open(&src).unwrap());
        e.remove_document_open_action();
        e.save(&out).unwrap();
    }
    assert!(!has_text(&out, "LEAK-OPENJS-k1"), "the script left the file, not only the catalog");
}

/// A deleted stamp's form XObject leaves the page's `/Resources
/// /XObject` with its draw — registered, it would stay reachable and so
/// be kept by compaction.
#[test]
fn deleting_a_stamp_removes_its_form_from_the_file() {
    let base = common::unique_temp("rpt_st_base.pdf");
    one_page().save_to(&base).unwrap();
    let src = common::unique_temp("rpt_st_src.pdf");
    {
        let mut st = PdfFileStamp::new();
        st.bind_pdf(&base).unwrap();
        st.set_stamp_id(707);
        st.add_header("LEAK-STAMP-m2", 20.0);
        st.save(&src).unwrap();
    }
    assert!(has_text(&src, "LEAK-STAMP-m2"), "CONTROL");
    let out = common::unique_temp("rpt_st_out.pdf");
    {
        let mut e = PdfContentEditor::with_document(Document::open(&src).unwrap());
        e.delete_stamp_by_ids(&[707]);
        e.save(&out).unwrap();
    }
    assert!(!has_text(&out, "/StampId 707"), "the form is gone");
    assert!(!has_text(&out, "LEAK-STAMP-m2"), "and its text with it");
}

/// TRAP 5 of `document_compact`, measured, and closed by
/// `reference_sever`: a page deleted while a bookmark targets it used
/// to survive through the bookmark. Now the bookmark STAYS — nulled,
/// going nowhere, which is also what the canonical reports for it — and
/// the page leaves.
#[test]
fn a_deleted_page_does_not_survive_through_a_bookmark() {
    let doc = Document::new();
    doc.pages().add();
    doc.pages().add();
    let page = doc.pages().get(2).unwrap();
    let mut a = TextAnnotation::on_page(&page, Rectangle::new(10.0, 10.0, 50.0, 50.0, true));
    a.set_contents("LEAK-T5-PAGE-j0".into());
    page.annotations().add(Box::new(a));
    let it = OutlineItemCollection::new(doc.outlines());
    it.set_title("to page 2".into());
    it.set_destination(Box::new(FitExplicitDestination::new(2)));
    doc.outlines().add(&it);
    let src = written(&doc, "t5");
    assert!(has_text(&src, "LEAK-T5-PAGE-j0"), "CONTROL");

    let d = Document::open(&src).unwrap();
    d.pages().delete(2);
    let out = common::unique_temp("rpt_t5_out.pdf");
    d.save_to(&out).unwrap();
    let back = Document::open(&out).unwrap();
    assert_eq!(back.pages().count(), 1);
    assert!(!has_text(&out, "LEAK-T5-PAGE-j0"), "the page left through every reference");
    assert_eq!(back.outlines().count(), 1, "and the bookmark was KEPT, not deleted");
    assert_eq!(back.outlines().get(1).title(), "to page 2");
}

/// Artifacts of a LOADED document are never read into the model, so
/// they cannot be deleted through it. Recorded, not fixed: this test
/// pins the gap so that closing it is noticed rather than assumed.
#[test]
fn artifacts_of_a_loaded_document_are_not_in_the_model() {
    let doc = one_page();
    let mut a = Artifact::new("Pagination", "Header");
    a.set_text("ARTIFACT-IN-FILE");
    doc.pages().get(1).unwrap().artifacts().add(a);
    let src = written(&doc, "art");
    assert!(has_text(&src, "ARTIFACT-IN-FILE"), "CONTROL: it reached the file");
    let n = Document::open(&src).unwrap().pages().get(1).unwrap().artifacts().count();
    assert_eq!(n, 0, "if this ever reads 1, artifact deletion has become possible — gate it");
}
