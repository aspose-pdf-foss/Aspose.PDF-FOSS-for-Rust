// Public-API smoke driver — Facades cluster (navigation / editing /
// metadata / forms + the facade base contract).
//
// Ports the C++ smoke tests:
//   facades_pdf_bookmark_editor_smoke_test
//   facades_pdf_page_editor_smoke_test
//   facades_pdf_annotation_editor_smoke_test
//   facades_pdf_xmp_metadata_smoke_test
//   facades_form_editor_smoke_test
//   facades_form_field_facade_smoke_test
//   facades_foundation_smoke_test
//
// Each scenario is exercised against the REAL Rust facade surface.
// Where the Rust lib ships a v1 stub (e.g. bookmark create/extract is
// in-memory only, annotation deletion is a no-op stub, AcroForm save-
// through is a follow-on) the C++ behavioural assertion is relaxed to
// match real Rust behaviour — see the OMITTED notes in the port report.

use aspose_pdf_foss::{
    AlignmentType, Annotation, AnnotationType, Bookmark, Bookmarks, CircleAnnotation, Document,
    EncodingType, Facade, FieldType, FontStyle, FormEditor, FormFieldFacade, HorizontalAlignment,
    IFacade, ISaveableFacade, PageSize, PdfAnnotationEditor, PdfBookmarkEditor, PdfPageEditor,
    PdfXmpMetadata, Rectangle, SaveableFacade, SquareAnnotation, SubmitFormFlag,
    VerticalAlignment, VerticalAlignmentType, XmpValue,
};
use std::path::{Path, PathBuf};

fn hello_world() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/text_extractor/hello_world.pdf")
}

fn two_pages() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/text_extractor/two_pages.pdf")
}

fn with_info() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/metadata/with_info.pdf")
}

// =============================================================================
// PdfBookmarkEditor + Bookmark / Bookmarks value types
// =============================================================================

#[test]
fn bookmark_pod_defaults_and_roundtrip() {
    let mut bm = Bookmark::new();
    assert!(bm.title().is_empty());
    // The canonical defaults: no page, level 0.
    assert_eq!(bm.page_number(), 0);
    assert_eq!(bm.level(), 0);
    assert!(!bm.bold_flag());
    assert!(!bm.italic_flag());
    assert!(!bm.open());

    bm.set_title("Chapter 1");
    bm.set_page_number(5);
    bm.set_level(2);
    bm.set_bold_flag(true);
    bm.set_italic_flag(true);
    bm.set_open(true);
    bm.set_action("GoTo");
    bm.set_destination("dest1");
    bm.set_page_display("FitH");
    bm.set_page_display_left(10);
    bm.set_page_display_top(700);
    bm.set_page_display_zoom(100);
    bm.set_remote_file("other.pdf");

    assert_eq!(bm.title(), "Chapter 1");
    assert_eq!(bm.page_number(), 5);
    assert_eq!(bm.level(), 2);
    assert!(bm.bold_flag());
    assert!(bm.italic_flag());
    assert!(bm.open());
    assert_eq!(bm.action(), "GoTo");
    assert_eq!(bm.destination(), "dest1");
    assert_eq!(bm.page_display(), "FitH");
    assert_eq!(bm.page_display_left(), 10);
    assert_eq!(bm.page_display_top(), 700);
    assert_eq!(bm.page_display_zoom(), 100);
    assert_eq!(bm.remote_file(), "other.pdf");
}

#[test]
fn bookmarks_collection_is_a_list() {
    let mut list = Bookmarks::new();
    assert!(list.is_empty());

    let mut a = Bookmark::new();
    a.set_title("A");
    let mut b = Bookmark::new();
    b.set_title("B");
    list.add(a);
    list.add(b);

    assert_eq!(list.count(), 2);
    assert_eq!(list.get(0).unwrap().title(), "A");
    assert_eq!(list.get(1).unwrap().title(), "B");
}

#[test]
fn child_items_roundtrip() {
    let mut parent = Bookmark::new();
    parent.set_title("Parent");

    let mut children = Bookmarks::new();
    let mut child = Bookmark::new();
    child.set_title("Child");
    children.add(child);

    parent.set_child_items(children);
    let back = parent.child_items();
    assert_eq!(back.count(), 1);
    assert_eq!(back.get(0).unwrap().title(), "Child");

    // ChildItem is a canonical alias over the same backing collection.
    assert_eq!(parent.child_item().count(), 1);
}

/// The editor's members act on the document; `bookmark_edit_test`
/// reads what they write from the saved file.
#[test]
fn editor_members_act_on_the_document() {
    let mut editor = PdfBookmarkEditor::with_document(Document::open(hello_world()).unwrap());

    let mut bm = Bookmark::new();
    bm.set_title("Intro");
    bm.set_page_number(1);

    editor.create_bookmarks_from(bm);
    editor.create_bookmark_of_page("Intro", 1);
    editor.create_bookmark_of_pages(&["A", "B"], &[1, 1]);
    assert_eq!(editor.extract_bookmarks().count(), 4);
    editor.modify_bookmarks("A", "new");
    assert_eq!(editor.extract_bookmarks_named("new").count(), 1);
    editor.delete_bookmarks_named("Intro");
    assert_eq!(editor.extract_bookmarks().count(), 2);
    editor.delete_bookmarks();
    assert!(editor.extract_bookmarks().is_empty());
}

/// A document with no outline extracts nothing; the parameterless
/// create adds one bookmark per page.
#[test]
fn bookmark_editor_reads_nothing_from_a_document_without_an_outline() {
    let mut editor = PdfBookmarkEditor::with_document(Document::open(hello_world()).unwrap());
    assert_eq!(editor.extract_bookmarks().count(), 0);
    editor.create_bookmarks();
    let pages = editor.document().unwrap().pages().count();
    let bookmarks = editor.extract_bookmarks();
    assert_eq!(bookmarks.count(), pages);
    assert_eq!(bookmarks.get(0).unwrap().title(), "Page1");
}

/// Both exports ship now. The sample document has no outline, so this
/// also covers the two empty forms, which are not symmetric: the XML
/// emits a placeholder `<Title />` and the HTML a literal sentence.
#[test]
fn bookmark_editor_exports_xml_and_html() {
    let pdf = hello_world();
    let editor = PdfBookmarkEditor::with_document(Document::open(&pdf).unwrap());
    let xml_path = common::unique_temp("bookmarks.xml");
    editor.export_bookmarks_to_xml(&xml_path).expect("xml export");
    let xml = std::fs::read(&xml_path).expect("read xml");
    assert!(xml.iter().all(|b| *b < 0x80), "the XML export is pure ASCII");
    assert!(!xml.starts_with(&[0xEF, 0xBB, 0xBF]), "the XML export carries no BOM");
    let xml = String::from_utf8(xml).unwrap();
    assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"ISO8859-1\"?>"), "{xml}");
    assert!(xml.contains("<Title />"), "an outline-less document emits a placeholder: {xml}");

    let html_path = common::unique_temp("bookmarks.html");
    editor.export_bookmarks_to_html(&pdf, &html_path).expect("html export");
    let html = std::fs::read(&html_path).expect("read html");
    assert!(html.starts_with(&[0xEF, 0xBB, 0xBF]), "the HTML export opens with a BOM");
    let html = String::from_utf8(html).unwrap();
    assert!(html.contains("<body>This document has no bookmarks.</body>"), "{html}");
}

/// Import USED TO BE a stated boundary here, on the grounds that the
/// canonical raises `NotImplementedException` for it too. Re-measured
/// 2026-12-02: only a URI destination does. This test now asserts the
/// member works, over the writer's own output, so that the import path
/// is exercised from this file as well as from its own gate.
///
/// A missing file still refuses, which is the nearest thing left to the
/// old assertion and is worth keeping: it is the one refusal a caller
/// meets without a malformed document.
#[test]
fn bookmark_editor_imports_the_xml_it_exported() {
    let pdf = hello_world();
    let editor = PdfBookmarkEditor::with_document(Document::open(&pdf).unwrap());

    // This fixture has no bookmarks, so what gets exported is the
    // placeholder — which makes this the EMPTY round trip, and the
    // assertion below is that reading it back adds nothing. A tree
    // with bookmarks in it is round-tripped by the primitive's own
    // gate; here the point is that the facade path runs at all.
    let xml_path = common::unique_temp("import_me.xml");
    editor.export_bookmarks_to_xml(&xml_path).expect("export");

    let mut back = PdfBookmarkEditor::with_document(Document::open(&pdf).unwrap());
    back.import_bookmarks_with_xml(&xml_path)
        .expect("the crate must be able to read what it just wrote");
    assert_eq!(
        back.extract_bookmarks().count(),
        0,
        "the placeholder must not become a bookmark"
    );

    // A path that does not exist refuses.
    let mut missing = PdfBookmarkEditor::with_document(Document::open(&pdf).unwrap());
    assert!(missing.import_bookmarks_with_xml("no-such-file.xml").is_err());
}

#[test]
fn extract_returns_empty_for_fresh_editor() {
    let editor = PdfBookmarkEditor::with_document(Document::open(hello_world()).unwrap());
    assert!(editor.extract_bookmarks().is_empty());
    assert!(editor.extract_bookmarks_with_children(true).is_empty());
    assert!(editor.extract_bookmarks_named("Intro").is_empty());

    let parent = Bookmark::new();
    assert!(editor.extract_bookmarks_under(&parent).is_empty());
}

#[test]
fn create_then_extract_in_memory() {
    // Created into the document's outline, and read back from it.
    let mut ed = PdfBookmarkEditor::with_document(Document::open(two_pages()).unwrap());
    ed.create_bookmark_of_page("Chapter 1", 1);
    ed.create_bookmark_of_page("Chapter 2", 2);

    let bms = ed.extract_bookmarks();
    assert_eq!(bms.count(), 2);
    assert_eq!(bms.get(0).unwrap().title(), "Chapter 1");
    assert_eq!(bms.get(1).unwrap().title(), "Chapter 2");
}

#[test]
fn nested_bookmarks_round_trip_in_memory() {
    let mut ed = PdfBookmarkEditor::with_document(Document::open(two_pages()).unwrap());
    let mut parent = Bookmark::new();
    parent.set_title("Part I");
    parent.set_page_number(1);

    let mut kids = Bookmarks::new();
    let mut child = Bookmark::new();
    child.set_title("Section 1.1");
    child.set_page_number(2);
    kids.add(child);
    parent.set_child_items(kids);

    ed.create_bookmarks_from(parent);
    let bms = ed.extract_bookmarks_with_children(true);
    assert_eq!(bms.count(), 1, "one top-level bookmark");
    assert_eq!(ed.extract_bookmarks().count(), 2, "two in all");
    let p = bms.get(0).unwrap();
    assert_eq!(p.title(), "Part I");
    assert_eq!(p.child_items().get(0).unwrap().title(), "Section 1.1");
}

#[test]
fn delete_clears_the_documents_bookmarks() {
    let mut ed = PdfBookmarkEditor::with_document(Document::open(two_pages()).unwrap());
    ed.create_bookmark_of_page("Temp", 1);
    ed.delete_bookmarks();
    assert!(ed.extract_bookmarks().is_empty());
}

// =============================================================================
// PdfPageEditor
// =============================================================================

#[test]
fn page_editor_transition_constants() {
    assert_eq!(PdfPageEditor::SPLITVOUT, 1);
    assert_eq!(PdfPageEditor::SPLITHIN, 4);
    assert_eq!(PdfPageEditor::INBOX, 7);
    assert_eq!(PdfPageEditor::DISSOLVE, 13);
    assert_eq!(PdfPageEditor::DGLITTER, 16);
}

#[test]
fn page_editor_get_pages_real() {
    let doc = Document::open(hello_world()).unwrap();
    let expected = doc.pages().count() as i32;
    let editor = PdfPageEditor::with_document(doc);
    assert_eq!(editor.get_pages(), expected);
    assert!(editor.get_pages() > 0);
}

#[test]
fn page_editor_geometry() {
    let editor = PdfPageEditor::with_document(Document::open(hello_world()).unwrap());
    let sz = editor.get_page_size(1);
    assert_eq!(sz.width(), 612.0);
    assert_eq!(sz.height(), 792.0);
    assert_eq!(editor.get_page_rotation(1), 0);
}

#[test]
fn page_editor_move_position_only_stages() {
    let mut editor = PdfPageEditor::with_document(Document::open(hello_world()).unwrap());
    // Staging must not touch the document; apply_changes does that.
    editor.move_position(10.0, 20.0);
    assert_eq!(editor.get_pages(), 1, "staging changed nothing");
}

#[test]
fn page_editor_unbound_get_pages_zero() {
    let editor = PdfPageEditor::new();
    assert_eq!(editor.get_pages(), 0);
}

#[test]
fn page_editor_property_roundtrip() {
    let mut editor = PdfPageEditor::new();
    editor.set_transition_duration(5);
    editor.set_transition_type(PdfPageEditor::BLINDV);
    editor.set_display_duration(3);
    editor.set_process_pages(vec![1, 3, 5]);
    editor.set_rotation(90);
    editor.set_zoom(1.5);
    editor.set_page_size(PageSize::new(595.0, 842.0));
    editor.set_horizontal_alignment(HorizontalAlignment::Left);
    editor.set_vertical_alignment_type(VerticalAlignment::Top);

    assert_eq!(editor.transition_duration(), 5);
    assert_eq!(editor.transition_type(), PdfPageEditor::BLINDV);
    assert_eq!(editor.display_duration(), 3);
    assert_eq!(editor.process_pages().len(), 3);
    assert_eq!(editor.process_pages()[1], 3);
    assert_eq!(editor.rotation(), 90);
    assert_eq!(editor.zoom(), 1.5);
    assert_eq!(editor.page_size().width(), 595.0);
    assert_eq!(editor.horizontal_alignment(), HorizontalAlignment::Left);
    assert_eq!(editor.vertical_alignment_type(), VerticalAlignment::Top);
}

// =============================================================================
// PdfAnnotationEditor — the extract / delete / flatten family is real;
// XFDF import-export and the two modify overloads remain stubs
// =============================================================================

/// Deleting on a document whose pages carry no annotations is a no-op
/// rather than a failure, and the annotations a document DOES carry are
/// deleted — see `the_annotation_editor_extracts_and_deletes_by_name_and_type`
/// for that half.
#[test]
fn deleting_annotations_that_are_not_there_is_harmless() {
    let mut editor = PdfAnnotationEditor::with_document(Document::open(hello_world()).unwrap());
    editor.delete_annotations();
    editor.delete_annotation("first");
    assert_eq!(
        editor
            .document()
            .unwrap()
            .pages()
            .get(1)
            .unwrap()
            .annotations()
            .count(),
        0
    );
}



/// Flattening is structural: the annotations stop being interactive
/// objects and the save writes the pages without them. It does not draw
/// their appearances into the content first — that needs an appearance
/// generator this crate does not have, which is what FlattenSettings
/// steers and why those options change nothing.
#[test]
fn flattening_annotations_removes_them_from_the_page() {
    use aspose_pdf_foss::{
        AnnotationType, FlattenSettings, Rectangle, SquareAnnotation, TextAnnotation,
    };

    let out = common::unique_temp("aspose_rust_flatten_annots.pdf")
        .to_string_lossy()
        .into_owned();
    {
        let doc = Document::open(hello_world()).unwrap();
        {
            let page = doc.pages().get(1).unwrap();
            let r = Rectangle::new(10.0, 10.0, 40.0, 40.0, false);
            page.annotations().add(Box::new(TextAnnotation::on_page(&page, r)));
            page.annotations().add(Box::new(SquareAnnotation::on_page(&page, r)));
            assert_eq!(page.annotations().count(), 2);
        }
        let mut editor = PdfAnnotationEditor::with_document(doc);
        // Only the note is asked for, so the square stays.
        editor.flattening_annotations_range(1, 1, &[AnnotationType::Text]);
        {
            let doc = editor.document().unwrap();
            let page = doc.pages().get(1).unwrap();
            assert_eq!(page.annotations().count(), 1, "the note was flattened");
            assert_eq!(
                page.annotations().get(0).unwrap().annotation_type(),
                AnnotationType::Square,
                "and the square was not"
            );
        }
        // Settings are accepted and steer the part that is missing.
        editor.flattening_annotations_with_settings(FlattenSettings::new());
        {
            let doc = editor.document().unwrap();
            assert_eq!(
                doc.pages().get(1).unwrap().annotations().count(),
                0,
                "the rest are flattened too"
            );
            doc.save_to(&out).unwrap();
        }
    }
    let reopened = Document::open(&out).unwrap();
    assert_eq!(
        reopened.pages().get(1).unwrap().annotations().count(),
        0,
        "and the saved file carries none"
    );
    let _ = std::fs::remove_file(&out);
}

/// An unbound editor has no pages to walk, so every one of these is a
/// quiet no-op — there is no document to be wrong about.
#[test]
fn an_unbound_annotation_editor_does_nothing() {
    let mut editor = PdfAnnotationEditor::new();
    editor.delete_annotations();
    editor.delete_annotation("first");
    editor.flattening_annotations();
    assert!(editor.extract_annotations(1, 1, &["a"]).is_empty());
}

// =============================================================================
// PdfXmpMetadata — wired through the real foundation Metadata
// =============================================================================

#[test]
fn xmp_add_contains_count_through_bound_doc() {
    let mut xmp = PdfXmpMetadata::with_document(Document::open(with_info()).unwrap());
    xmp.add("dc:creator", XmpValue::from_string("LibForge")).unwrap();
    assert!(xmp.contains("dc:creator"));
    assert!(xmp.contains_key("dc:creator"));
    assert!(xmp.count() >= 1);
    assert!(!xmp.is_read_only());
    assert!(!xmp.is_fixed_size());

    // The mutation is visible on the underlying document Metadata.
    assert!(xmp.document().unwrap().metadata().contains_key("dc:creator"));
}

#[test]
fn xmp_try_get_value_and_indexer() {
    let mut xmp = PdfXmpMetadata::with_document(Document::open(with_info()).unwrap());
    xmp.add("dc:title", XmpValue::from_string("Hello XMP")).unwrap();

    let got = xmp.try_get_value("dc:title").unwrap();
    assert_eq!(got.to_string_value(), "Hello XMP");
    assert_eq!(xmp.get("dc:title").unwrap().to_string_value(), "Hello XMP");

    // Indexer assignment routes to the document Metadata.
    xmp.set("dc:title", XmpValue::from_string("Updated"));
    assert_eq!(xmp.get("dc:title").unwrap().to_string_value(), "Updated");
}

#[test]
fn xmp_keys_values_remove_clear() {
    let mut xmp = PdfXmpMetadata::with_document(Document::open(with_info()).unwrap());
    xmp.add("dc:a", XmpValue::from_string("1")).unwrap();
    xmp.add("dc:b", XmpValue::from_string("2")).unwrap();

    assert!(xmp.keys().len() >= 2);
    assert!(xmp.values().len() >= 2);

    assert!(xmp.remove("dc:a"));
    assert!(!xmp.contains("dc:a"));

    xmp.clear();
    assert_eq!(xmp.count(), 0);
}

#[test]
fn xmp_namespace_registry() {
    let mut xmp = PdfXmpMetadata::with_document(Document::open(with_info()).unwrap());
    let uri = "http://purl.org/dc/elements/1.1/";
    xmp.register_namespace_uri("dc", uri);
    assert_eq!(xmp.namespace_uri_by_prefix("dc"), uri);
    assert_eq!(xmp.prefix_by_namespace_uri(uri), "dc");
}

#[test]
fn xmp_save_then_reload_persists() {
    let out = common::unique_temp("aspose_rust_facades_nav_xmp_roundtrip.pdf");
    {
        let mut xmp = PdfXmpMetadata::with_document(Document::open(with_info()).unwrap());
        xmp.register_namespace_uri("dc", "http://purl.org/dc/elements/1.1/");
        xmp.add("dc:title", XmpValue::from_string("Facade Title")).unwrap();
        xmp.save(&out).unwrap();
    }
    assert!(out.exists());

    let reloaded = Document::open(&out).unwrap();
    assert_eq!(
        reloaded.metadata().get("dc:title").unwrap().to_string_value(),
        "Facade Title"
    );
    let _ = std::fs::remove_file(&out);
}

#[test]
fn xmp_unbound_reads_safe_mutations_error() {
    let mut xmp = PdfXmpMetadata::new();
    assert_eq!(xmp.count(), 0);
    assert!(!xmp.contains("k"));
    assert!(xmp.keys().is_empty());
    assert!(xmp.add("k", XmpValue::from_string("v")).is_err());
}

// =============================================================================
// FormEditor
// =============================================================================

#[test]
fn form_editor_add_field_real() {
    let mut editor = FormEditor::with_document(Document::open(hello_world()).unwrap());
    assert!(editor.add_field(FieldType::Text, "name1", 1, 100.0, 600.0, 300.0, 620.0));
    assert!(editor.add_field(FieldType::CheckBox, "agree", 1, 100.0, 560.0, 120.0, 580.0));
}

#[test]
fn form_editor_add_field_invalid_type_returns_false() {
    let mut editor = FormEditor::with_document(Document::open(hello_world()).unwrap());
    assert!(!editor.add_field(FieldType::InvalidNameOrType, "x", 1, 0.0, 0.0, 10.0, 10.0));
}

#[test]
fn form_editor_remove_field_real() {
    let mut editor = FormEditor::with_document(Document::open(hello_world()).unwrap());
    editor.add_field(FieldType::Text, "keep", 1, 100.0, 600.0, 300.0, 620.0);
    editor.add_field(FieldType::Text, "drop", 1, 100.0, 560.0, 300.0, 580.0);
    editor.remove_field("drop"); // real removal from the editor's Form
}

#[test]
fn form_editor_file_based_add_field_save() {
    let out = common::unique_temp("aspose_rust_facades_nav_formeditor_persist.pdf")
        .to_string_lossy()
        .into_owned();
    {
        let mut editor = FormEditor::with_files(hello_world(), &out).unwrap();
        assert!(editor.add_field(FieldType::Text, "myfield", 1, 100.0, 600.0, 300.0, 620.0));
        editor.save().unwrap();
    }
    assert!(Path::new(&out).exists());
    let _ = std::fs::remove_file(&out);
}

#[test]
fn form_editor_unbound_add_field_returns_false() {
    let mut editor = FormEditor::new();
    assert!(!editor.add_field(FieldType::Text, "x", 1, 0.0, 0.0, 10.0, 10.0));
    editor.remove_field("x"); // safe no-op
}

#[test]
fn form_editor_adds_a_field_and_resets() {
    let mut editor = FormEditor::with_document(Document::open(hello_world()).unwrap());
    editor.add_field(FieldType::Text, "f", 1, 100.0, 600.0, 300.0, 620.0);
    editor.reset_facade();
}


#[test]
fn form_editor_property_roundtrip() {
    let mut editor = FormEditor::new();
    editor.set_src_file_name("in.pdf");
    editor.set_dest_file_name("out.pdf");
    editor.set_radio_gap(2.5);
    editor.set_radio_horiz(true);
    editor.set_radio_button_item_size(15.0);
    editor.set_submit_flag_value(SubmitFormFlag::Pdf);
    editor.set_items(vec!["x".to_string(), "y".to_string()]);

    assert_eq!(editor.src_file_name(), "in.pdf");
    assert_eq!(editor.dest_file_name(), "out.pdf");
    assert_eq!(editor.radio_gap(), 2.5);
    assert!(editor.radio_horiz());
    assert_eq!(editor.radio_button_item_size(), 15.0);
    assert_eq!(editor.submit_flag(), SubmitFormFlag::Pdf);
    assert_eq!(editor.items().len(), 2);
    assert_eq!(editor.items()[0], "x");
}

// =============================================================================
// FormFieldFacade — appearance descriptor value type
// =============================================================================

#[test]
fn form_field_facade_canonical_constants() {
    assert_eq!(FormFieldFacade::BORDER_WIDTH_UNDEFINED, -1.0);
    assert_eq!(FormFieldFacade::BORDER_WIDTH_UNDIFIED, -1.0);
    assert_eq!(FormFieldFacade::BORDER_WIDTH_THIN, 1.0);
    assert_eq!(FormFieldFacade::BORDER_WIDTH_MEDIUM, 2.0);
    assert_eq!(FormFieldFacade::BORDER_WIDTH_THICK, 3.0);

    assert_eq!(FormFieldFacade::BORDER_STYLE_SOLID, 0);
    assert_eq!(FormFieldFacade::BORDER_STYLE_UNDERLINE, 4);
    assert_eq!(FormFieldFacade::BORDER_STYLE_UNDEFINED, 5);

    assert_eq!(FormFieldFacade::ALIGN_LEFT, 0);
    assert_eq!(FormFieldFacade::ALIGN_JUSTIFIED, 4);
    assert_eq!(FormFieldFacade::ALIGN_TOP, 0);
    assert_eq!(FormFieldFacade::ALIGN_BOTTOM, 2);

    assert_eq!(FormFieldFacade::CHECK_BOX_STYLE_CIRCLE, 108);
    assert_eq!(FormFieldFacade::CHECK_BOX_STYLE_CHECK, 52);
    assert_eq!(FormFieldFacade::CHECK_BOX_STYLE_CROSS, 56);
    assert_eq!(FormFieldFacade::CHECK_BOX_STYLE_DIAMOND, 117);
    assert_eq!(FormFieldFacade::CHECK_BOX_STYLE_STAR, 72);
    assert_eq!(FormFieldFacade::CHECK_BOX_STYLE_SQUARE, 110);
    assert_eq!(FormFieldFacade::CHECK_BOX_STYLE_UNDEFINED, 32);
}

#[test]
fn form_field_facade_defaults() {
    let f = FormFieldFacade::new();
    assert_eq!(f.border_style(), FormFieldFacade::BORDER_STYLE_UNDEFINED);
    assert_eq!(f.border_width(), FormFieldFacade::BORDER_WIDTH_UNDEFINED);
    assert_eq!(f.font(), FontStyle::Courier);
    assert!(f.custom_font().is_empty());
    assert_eq!(f.font_size(), 0.0);
    assert_eq!(f.text_encoding(), EncodingType::Identity_h);
    assert_eq!(f.alignment(), FormFieldFacade::ALIGN_UNDEFINED);
    assert_eq!(f.rotation(), 0);
    assert!(f.caption().is_empty());
    assert_eq!(f.button_style(), FormFieldFacade::CHECK_BOX_STYLE_UNDEFINED);
    assert!(f.position().is_empty());
    assert_eq!(f.page_number(), 1);
    assert!(f.items().is_empty());
    assert!(f.export_items().is_empty());
}

#[test]
fn form_field_facade_property_roundtrip() {
    let mut f = FormFieldFacade::new();
    f.set_border_style(FormFieldFacade::BORDER_STYLE_BEVELED);
    f.set_border_width(FormFieldFacade::BORDER_WIDTH_THICK);
    f.set_font(FontStyle::CourierBold);
    f.set_custom_font("MyFont");
    f.set_font_size(12.5);
    f.set_text_encoding(EncodingType::Cp1250);
    f.set_alignment(FormFieldFacade::ALIGN_CENTER);
    f.set_rotation(90);
    f.set_caption("Submit");
    f.set_button_style(FormFieldFacade::CHECK_BOX_STYLE_STAR);
    f.set_position(vec![1.0, 2.0, 3.0, 4.0]);
    f.set_page_number(3);
    f.set_items(vec!["A".to_string(), "B".to_string()]);
    f.set_export_items(vec![
        vec!["x".to_string(), "1".to_string()],
        vec!["y".to_string(), "2".to_string()],
    ]);

    assert_eq!(f.border_style(), FormFieldFacade::BORDER_STYLE_BEVELED);
    assert_eq!(f.border_width(), 3.0);
    assert_eq!(f.font(), FontStyle::CourierBold);
    assert_eq!(f.custom_font(), "MyFont");
    assert_eq!(f.font_size(), 12.5);
    assert_eq!(f.text_encoding(), EncodingType::Cp1250);
    assert_eq!(f.alignment(), FormFieldFacade::ALIGN_CENTER);
    assert_eq!(f.rotation(), 90);
    assert_eq!(f.caption(), "Submit");
    assert_eq!(f.button_style(), FormFieldFacade::CHECK_BOX_STYLE_STAR);
    assert_eq!(f.position().len(), 4);
    assert_eq!(f.position()[2], 3.0);
    assert_eq!(f.page_number(), 3);
    assert_eq!(f.items().len(), 2);
    assert_eq!(f.items()[1], "B");
    assert_eq!(f.export_items().len(), 2);
    assert_eq!(f.export_items()[0][0], "x");
}

#[test]
fn form_field_facade_reset_restores_defaults() {
    let mut f = FormFieldFacade::new();
    f.set_font_size(20.0);
    f.set_caption("temp");
    f.set_page_number(9);
    f.set_items(vec!["z".to_string()]);

    f.reset();
    assert_eq!(f.font_size(), 0.0);
    assert!(f.caption().is_empty());
    assert_eq!(f.page_number(), 1);
    assert!(f.items().is_empty());
}

// =============================================================================
// Foundation — facade base contract + the type-safe alignment enum classes
// =============================================================================

#[test]
fn alignment_type_named_instances() {
    assert_eq!(AlignmentType::left().to_string(), "Left");
    assert_eq!(AlignmentType::center().to_string(), "Center");
    assert_eq!(AlignmentType::right().to_string(), "Right");

    assert_eq!(AlignmentType::left(), AlignmentType::left());
    assert_ne!(AlignmentType::left(), AlignmentType::center());

    let custom = AlignmentType::new("Justify");
    assert_eq!(custom.to_string(), "Justify");
    assert_ne!(custom, AlignmentType::left());
}

#[test]
fn vertical_alignment_type_named_instances() {
    assert_eq!(VerticalAlignmentType::top().to_string(), "Top");
    assert_eq!(VerticalAlignmentType::center().to_string(), "Center");
    assert_eq!(VerticalAlignmentType::bottom().to_string(), "Bottom");

    assert_ne!(VerticalAlignmentType::top(), VerticalAlignmentType::bottom());
}

#[test]
fn facade_bind_by_document() {
    let mut f = Facade::new();
    assert!(f.document().is_none());
    f.bind_pdf_document(Document::new());
    assert!(f.document().is_some());
    f.close();
    assert!(f.document().is_none());
}

#[test]
fn facade_bind_by_file() {
    let mut f = Facade::new();
    f.bind_pdf(hello_world()).unwrap();
    assert!(f.document().is_some());
    assert!(f.document().unwrap().pages().count() > 0);
    f.dispose(); // alias for close
    assert!(f.document().is_none());
}

#[test]
fn saveable_facade_roundtrip() {
    let mut sf = SaveableFacade::new();
    sf.bind_pdf(hello_world()).unwrap();

    let out = common::unique_temp("aspose_rust_facades_nav_facade_save.pdf");
    sf.save(&out).unwrap();

    // Reload the saved file through a fresh Document to confirm it parses.
    let reloaded = Document::open(&out).unwrap();
    assert!(reloaded.pages().count() > 0);
    let _ = std::fs::remove_file(&out);
}

#[test]
fn saveable_facade_without_bind_errors() {
    let sf = SaveableFacade::new();
    assert!(sf.save(common::unique_temp("never.pdf")).is_err());
}

/// A field added through the editor used to go into a form of the
/// editor's own, while Save wrote the bound document — so the field
/// never reached the file. It now goes into the document's form, which
/// is the one the save path walks.
#[test]
fn a_field_added_through_the_editor_reaches_the_saved_file() {
    let out = common::unique_temp("aspose_rust_form_editor.pdf").to_string_lossy().into_owned();
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(hello_world()).unwrap(),
            out.clone(),
        );
        assert!(editor.add_field(FieldType::Text, "surname", 1, 100.0, 600.0, 300.0, 620.0));
        assert!(editor.add_field(FieldType::CheckBox, "agree", 1, 100.0, 560.0, 120.0, 580.0));
        editor.remove_field("agree");
        editor.save().unwrap();
    }
    let saved = std::fs::read(&out).unwrap();
    let text = String::from_utf8_lossy(&saved);
    assert!(text.contains("/AcroForm"), "the form reaches the file");
    assert!(text.contains("(surname)"), "with the field that was added");
    assert!(!text.contains("(agree)"), "and without the one removed");

    // And it is a field, not just a string: reopening finds it.
    let reopened = Document::open(&out).unwrap();
    assert!(reopened.form().has_field_by_name("surname"));
    assert_eq!(reopened.form().count(), 1);
    let _ = std::fs::remove_file(&out);
}

/// The facade is the editor's appearance carrier, and nothing read it:
/// the border, the font and the check-box mark were set on the editor
/// and the field came out with none of them. The three that reach the
/// file are now applied to the field the editor adds.
#[test]
fn the_editors_facade_reaches_the_field_it_adds() {
    use aspose_pdf_foss::{BorderStyle, FontStyle};

    let out = common::unique_temp("aspose_rust_facade_applied.pdf")
        .to_string_lossy()
        .into_owned();
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(hello_world()).unwrap(),
            out.clone(),
        );
        let mut facade = FormFieldFacade::new();
        facade.set_border_width(FormFieldFacade::BORDER_WIDTH_THICK);
        facade.set_border_style(FormFieldFacade::BORDER_STYLE_DASHED);
        facade.set_font(FontStyle::TimesBold);
        facade.set_font_size(14.0);
        facade.set_button_style(FormFieldFacade::CHECK_BOX_STYLE_CROSS);
        editor.set_facade(facade);

        assert!(editor.add_field(FieldType::Text, "styled", 1, 10.0, 10.0, 200.0, 40.0));
        assert!(editor.add_field(FieldType::CheckBox, "ticked", 1, 10.0, 50.0, 30.0, 70.0));
        editor.save().unwrap();
    }
    let text = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();

    // The border reaches the file as the §12.5.4 style dictionary.
    assert!(text.contains("/W 3"), "the facade's border width");
    assert!(text.contains("/S /D"), "and its dashed style");
    // The font and size reach it as the field's /DA.
    assert!(text.contains("/DA (/Times-Bold 14 Tf 0 g)"), "the facade's font");
    // The check-box mark is the /MK caption, a ZapfDingbats character.
    assert!(text.contains("/CA (8)"), "a cross is the character 8");

    // Sanity: the enum the facade's constant maps onto.
    assert_eq!(BorderStyle::Dashed as i32, FormFieldFacade::BORDER_STYLE_DASHED);
    let _ = std::fs::remove_file(&out);
}

/// Eleven of the editor's configuration methods panicked on
/// `form_field_configuration`. They became implementable when the
/// field writer learned what they need: all three Table 226 bits, the
/// comb flag, /MaxLen, /Opt and the annotation /F. Each answers whether
/// it was applied, which is what the canonical `bool` means.
///
/// The slug is now CLOSED — its last five members were the field-copy
/// family, gated in `form_field_copy_test`.
#[test]
fn the_editor_configures_a_field_it_can_find() {
    use aspose_pdf_foss::{AnnotationFlags, PropertyFlag};

    let out = common::unique_temp("aspose_rust_editor_config.pdf")
        .to_string_lossy()
        .into_owned();
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(hello_world()).unwrap(),
            out.clone(),
        );
        editor.add_field(FieldType::Text, "code", 1, 10.0, 10.0, 200.0, 40.0);
        editor.add_field(FieldType::ComboBox, "country", 1, 10.0, 50.0, 200.0, 70.0);

        // Flags, limits and geometry on the text field.
        assert!(editor.set_field_attribute("code", PropertyFlag::Required));
        assert!(editor.set_field_attribute("code", PropertyFlag::NoExport));
        assert!(editor.set_field_comb_number("code", 6));
        assert!(editor.move_field("code", 20.0, 25.0, 220.0, 55.0));
        assert!(editor.set_field_appearance("code", AnnotationFlags::NoZoom));
        assert_eq!(editor.get_field_appearance("code"), AnnotationFlags::NoZoom);

        // Options on the choice field.
        editor.add_list_items("country", vec!["Ukraine".into(), "Poland".into()]);
        editor.add_list_item("country", "Georgia");
        editor.del_list_item("country", "Poland");

        editor.rename_field("code", "pin");
        editor.save().unwrap();
    }
    let text = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();

    // Required (1 << 1) | NoExport (1 << 2) | Comb (1 << 24) = 16777222.
    assert!(text.contains("/Ff 16777222"), "the three bits and the comb flag");
    assert!(text.contains("/MaxLen 6"), "the comb cell count is the limit");
    assert!(text.contains("/Rect [ 20.0 25.0 220.0 55.0 ]"), "the new rectangle");
    assert!(text.contains("/F 8"), "the appearance flags, not the hard-coded 4");
    assert!(text.contains("(pin)"), "the new name");
    assert!(!text.contains("(code)"), "and not the old one");
    assert!(text.contains("(Ukraine)") && text.contains("(Georgia)"), "the options kept");
    assert!(!text.contains("(Poland)"), "and the one deleted is gone");
    let _ = std::fs::remove_file(&out);
}

/// Each answers `false` rather than failing when there is nothing to
/// apply it to: an absent name, or a family the request means nothing
/// to. A button has no character limit and no options.
#[test]
fn a_configuration_request_with_no_target_is_declined() {
    use aspose_pdf_foss::PropertyFlag;

    let mut editor = FormEditor::with_document(Document::open(hello_world()).unwrap());
    editor.add_field(FieldType::PushButton, "go", 1, 10.0, 10.0, 60.0, 30.0);

    // No such field.
    assert!(!editor.set_field_attribute("absent", PropertyFlag::ReadOnly));
    assert!(!editor.set_field_limit("absent", 5));
    assert!(!editor.move_field("absent", 0.0, 0.0, 1.0, 1.0));
    // The flag that names no property.
    assert!(!editor.set_field_attribute("go", PropertyFlag::InvalidFlag));
    // A button understands neither a limit nor multiline.
    assert!(!editor.set_field_limit("go", 5));
    assert!(!editor.single_to_multiple("go"));
    // And an unbound editor reports the default appearance.
    let bare = FormEditor::new();
    assert_eq!(
        bare.get_field_appearance("anything"),
        aspose_pdf_foss::AnnotationFlags::Default
    );
}

/// A field with no appearance flags of its own is still written as
/// Print, which is what a form field is for — the hard-coded 4 was
/// right for the default case and wrong for every other.
#[test]
fn a_field_with_no_flags_is_still_printed() {
    use aspose_pdf_foss::{Field, TextBoxField};

    let mut doc = Document::open(hello_world()).unwrap();
    let mut tf = TextBoxField::new(&doc);
    tf.set_partial_name("plain".into());
    doc.form_mut().add_at(Box::new(tf), 1);
    let mut out = Vec::new();
    doc.save_to_writer(&mut out).unwrap();
    assert!(
        String::from_utf8_lossy(&out).contains("/F 4"),
        "the default stays Print"
    );
}

/// The action group: a field's script, a button's submit target and
/// format, and removing an action again. All six panicked before; the
/// widget `/A` they need has been written since 2 Oct.
#[test]
fn the_editor_sets_a_fields_script_and_submit_action() {
    use aspose_pdf_foss::SubmitFormFlag;

    let out = common::unique_temp("aspose_rust_editor_actions.pdf")
        .to_string_lossy()
        .into_owned();
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(hello_world()).unwrap(),
            out.clone(),
        );
        editor.add_field(FieldType::Text, "total", 1, 10.0, 10.0, 200.0, 40.0);
        assert!(editor.set_field_script("total", "app.alert('one')"));
        // /A holds one action, so a second script joins the first.
        assert!(editor.add_field_script("total", "app.alert('two')"));

        editor.set_submit_flag_value(SubmitFormFlag::Xfdf);
        editor.add_submit_btn("send", 1, "Send it", "https://example.test/post", 10.0, 50.0, 90.0, 70.0);

        // A field whose action is dropped keeps the field.
        editor.add_field(FieldType::Text, "quiet", 1, 10.0, 80.0, 200.0, 100.0);
        editor.set_field_script("quiet", "app.alert('gone')");
        editor.remove_field_action("quiet");
        editor.save().unwrap();
    }
    let text = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();

    assert!(text.contains("/S /JavaScript"), "the script action");
    // The parentheses come out escaped inside a literal string
    // (§7.3.4.2), so the two scripts are matched by their arguments
    // and by their order rather than by the whole text.
    let first = text.find("'one'").expect("the first script");
    let second = text.find("'two'").expect("the second script");
    assert!(first < second, "both scripts, in the order they were added");
    assert!(text.contains("/S /SubmitForm"), "the submit action");
    assert!(text.contains("(https://example.test/post)"), "its target");
    assert!(text.contains("/Flags 32"), "XFDF is bit 6 of Table 237");
    assert!(text.contains("/CA (Send it)"), "the button's caption");
    assert!(text.contains("(quiet)"), "the field whose action was removed stays");
    assert_eq!(
        text.matches("/S /JavaScript").count(),
        1,
        "and its script is gone, leaving one script in the file"
    );
    let _ = std::fs::remove_file(&out);
}

/// Changing the format alone keeps the URL the button already submits
/// to — the editor reads it back off the action rather than losing it.
#[test]
fn changing_the_submit_format_keeps_the_url() {
    use aspose_pdf_foss::SubmitFormFlag;

    let out = common::unique_temp("aspose_rust_editor_submit_fmt.pdf")
        .to_string_lossy()
        .into_owned();
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(hello_world()).unwrap(),
            out.clone(),
        );
        editor.add_field(FieldType::PushButton, "send", 1, 10.0, 10.0, 90.0, 30.0);
        assert!(editor.set_submit_url("send", "https://example.test/keep"));
        assert!(editor.set_submit_flag("send", SubmitFormFlag::Pdf));
        editor.save().unwrap();
    }
    let text = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();
    assert!(text.contains("(https://example.test/keep)"), "the URL survives");
    assert!(text.contains("/Flags 256"), "and the new format applies");
    let _ = std::fs::remove_file(&out);
}

/// Alignment and the three decorate overloads. /Q is a field entry
/// (§12.7.4.1) with three values, so justified and undefined are
/// declined, and vertical alignment is declined outright — the format
/// has no field entry for it.
#[test]
fn the_editor_aligns_and_decorates_existing_fields() {
    use aspose_pdf_foss::{FontStyle, PropertyFlag};

    let out = common::unique_temp("aspose_rust_editor_decorate.pdf")
        .to_string_lossy()
        .into_owned();
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(hello_world()).unwrap(),
            out.clone(),
        );
        editor.add_field(FieldType::Text, "centred", 1, 10.0, 10.0, 200.0, 40.0);
        editor.add_field(FieldType::ComboBox, "choice", 1, 10.0, 50.0, 200.0, 70.0);

        assert!(editor.set_field_alignment("centred", FormFieldFacade::ALIGN_CENTER));
        assert!(!editor.set_field_alignment("centred", FormFieldFacade::ALIGN_JUSTIFIED));
        assert!(!editor.set_field_alignment("centred", FormFieldFacade::ALIGN_UNDEFINED));
        assert!(!editor.set_field_alignment_v("centred", FormFieldFacade::ALIGN_MIDDLE));

        // The facade is applied to the text field only: asking for the
        // Text type reaches every /Tx field, and the combo box is /Ch.
        let mut facade = FormFieldFacade::new();
        facade.set_border_width(FormFieldFacade::BORDER_WIDTH_THICK);
        facade.set_font(FontStyle::Courier);
        facade.set_font_size(11.0);
        editor.set_facade(facade);
        editor.decorate_field_of_type(FieldType::Text);
        editor.save().unwrap();
    }
    let text = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();

    assert!(text.contains("/Q 1"), "centred quadding");
    assert_eq!(text.matches("/W 3").count(), 1, "one field was decorated");
    assert_eq!(
        text.matches("/DA (/Courier 11 Tf 0 g)").count(),
        1,
        "and it is the /Tx one"
    );

    // Decorating everything reaches the choice field too.
    let out2 = common::unique_temp("aspose_rust_editor_decorate_all.pdf")
        .to_string_lossy()
        .into_owned();
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(hello_world()).unwrap(),
            out2.clone(),
        );
        editor.add_field(FieldType::Text, "a", 1, 10.0, 10.0, 200.0, 40.0);
        editor.add_field(FieldType::ComboBox, "b", 1, 10.0, 50.0, 200.0, 70.0);
        let mut facade = FormFieldFacade::new();
        facade.set_border_width(FormFieldFacade::BORDER_WIDTH_MEDIUM);
        editor.set_facade(facade);
        editor.decorate_facade();
        // A named field can be decorated on its own as well.
        editor.set_field_attribute("a", PropertyFlag::ReadOnly);
        editor.decorate_field("a");
        editor.save().unwrap();
    }
    let all = String::from_utf8_lossy(&std::fs::read(&out2).unwrap()).into_owned();
    assert_eq!(all.matches("/W 2").count(), 2, "both fields were decorated");

    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_file(&out2);
}

/// The extract / delete family. An extracted annotation is a
/// standalone copy carrying every entry its source would be written
/// with, which is what makes it writable into another document; it is
/// not of the source's concrete type, because nothing can build one of
/// those from a `&dyn Annotation`.
#[test]
fn the_annotation_editor_extracts_and_deletes_by_name_and_type() {
    use aspose_pdf_foss::{
        Annotation, AnnotationType, CaretAnnotation, CommonFigureAnnotation, LinkAnnotation,
        Rectangle, SquareAnnotation,
    };

    let doc = Document::open(hello_world()).unwrap();
    {
        let page = doc.pages().get(1).unwrap();
        let r = Rectangle::new(10.0, 10.0, 40.0, 40.0, false);
        let mut caret = CaretAnnotation::on_page(&page, r);
        caret.set_name("c1".into());
        page.annotations().add(Box::new(caret));
        let mut square = SquareAnnotation::on_page(&page, r);
        square.set_name("s1".into());
        square.set_interior_color(aspose_pdf_foss::Color::from_rgb(1.0, 0.0, 0.0));
        page.annotations().add(Box::new(square));
        page.annotations().add(Box::new(LinkAnnotation::on_page(&page, r)));
        assert_eq!(page.annotations().count(), 3);
    }

    let mut editor = PdfAnnotationEditor::with_document(doc);

    // By type, and the copy carries the source's own entries.
    let squares = editor.extract_annotations_with_types(1, 1, &[AnnotationType::Square]);
    assert_eq!(squares.len(), 1);
    assert_eq!(squares[0].annotation_type(), AnnotationType::Square);
    assert_eq!(squares[0].name(), "s1");

    // By name, and an empty list extracts nothing.
    assert_eq!(editor.extract_annotations(1, 1, &["c1"]).len(), 1);
    assert_eq!(editor.extract_annotations(1, 1, &[]).len(), 0);
    // A page range outside the document yields nothing rather than failing.
    assert_eq!(editor.extract_annotations(5, 9, &["c1"]).len(), 0);

    // Deleting by name takes one; deleting everything takes the rest.
    editor.delete_annotation("c1");
    {
        let doc = editor.document().unwrap();
        assert_eq!(doc.pages().get(1).unwrap().annotations().count(), 2);
    }
    editor.delete_annotations();
    {
        let doc = editor.document().unwrap();
        assert_eq!(doc.pages().get(1).unwrap().annotations().count(), 0);
    }
}

/// A link annotation extracted through the content editor keeps its
/// action, which is the entry that makes a link a link.
#[test]
fn an_extracted_link_keeps_its_action() {
    use aspose_pdf_foss::{
        AnnotationType, GoToURIAction, LinkAnnotation, PdfContentEditor, Rectangle,
    };

    let out = common::unique_temp("aspose_rust_extract_link.pdf")
        .to_string_lossy()
        .into_owned();
    {
        let doc = Document::open(hello_world()).unwrap();
        {
            let page = doc.pages().get(1).unwrap();
            let mut link =
                LinkAnnotation::on_page(&page, Rectangle::new(10.0, 10.0, 80.0, 30.0, false));
            link.set_action(Box::new(GoToURIAction::new("https://example.test/go".into())));
            page.annotations().add(Box::new(link));
        }
        let editor = PdfContentEditor::with_document(doc);
        let links = editor.extract_link();
        assert_eq!(links.len(), 1, "the one link");
        assert_eq!(links[0].annotation_type(), AnnotationType::Link);

        // Writing the copy into another document reproduces the action.
        let other = Document::open(hello_world()).unwrap();
        {
            let page = other.pages().get(1).unwrap();
            for link in links {
                page.annotations().add(link);
            }
        }
        other.save_to(&out).unwrap();
    }
    let text = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();
    assert!(text.contains("/S /URI"), "the copied link still acts");
    assert!(text.contains("https://example.test/go"), "on the same target");
    let _ = std::fs::remove_file(&out);
}

#[path = "../common/mod.rs"]
mod common;

// ---- document-to-document annotation copying -------------------------
//
// `ImportAnnotations` sits beside the XFDF members but takes PDF files:
// measured against the canonical, an XFDF there raises an
// incorrect-file-header error. These assertions pin the behaviour that
// was measured — page-by-page placement, appending rather than
// replacing, several sources merging, the type filter, and a refusal
// when a source has more pages than there is room for.

/// A PDF with `pages` pages carrying one square per page, named
/// `<tag>-p<n>`, saved to a temp path.
fn annotated_source(tag: &str, pages: usize) -> PathBuf {
    let doc = Document::new();
    for _ in 0..pages {
        doc.pages().add();
    }
    for number in 1..=pages {
        let page = doc.pages().get(number).unwrap();
        let mut sq =
            SquareAnnotation::on_page(&page, Rectangle::new(10.0, 10.0, 60.0, 60.0, false));
        sq.set_name(format!("{tag}-p{number}"));
        sq.set_contents(format!("{tag} on page {number}"));
        page.annotations().add(Box::new(sq));
    }
    let path = common::unique_temp(format!("aspose_rust_src_{tag}.pdf"));
    doc.save_to(&path).expect("save source");
    path
}

/// A blank PDF with `pages` pages.
fn blank_target(label: &str, pages: usize) -> PathBuf {
    let doc = Document::new();
    for _ in 0..pages {
        doc.pages().add();
    }
    let path = common::unique_temp(format!("aspose_rust_target_{label}.pdf"));
    doc.save_to(&path).expect("save target");
    path
}

/// The annotation names on each page of a saved document, read back from
/// the FILE — the point being that an import must reach the bytes, not
/// just the in-memory model.
fn names_by_page(pdf: &Path) -> Vec<Vec<String>> {
    let doc = Document::open(pdf).expect("reopen");
    (1..=doc.pages().count())
        .map(|number| {
            let page = doc.pages().get(number).unwrap();
            let annots = page.annotations();
            (0..annots.count())
                .map(|i| annots.get(i).unwrap().name().to_string())
                .collect()
        })
        .collect()
}

/// Assert the per-page annotation names, with expectations written as
/// plain string slices — `Vec<Vec<String>>` against `Vec<Vec<&str>>`
/// otherwise turns every assertion into type noise.
fn assert_pages(got: &[Vec<String>], want: &[&[&str]], label: &str) {
    let flat: Vec<Vec<&str>> =
        got.iter().map(|page| page.iter().map(|s| s.as_str()).collect()).collect();
    let want_flat: Vec<Vec<&str>> = want.iter().map(|page| page.to_vec()).collect();
    assert_eq!(flat, want_flat, "{label}");
}

fn import_and_reread(
    target: &Path,
    label: &str,
    body: impl FnOnce(&mut PdfAnnotationEditor),
) -> Vec<Vec<String>> {
    let out = common::unique_temp(format!("aspose_rust_imported_{label}.pdf"));
    {
        let mut editor = PdfAnnotationEditor::new();
        editor.bind_pdf(target).expect("bind");
        body(&mut editor);
        editor.save(&out).expect("save");
    }
    names_by_page(&out)
}

#[test]
fn copying_places_each_source_page_on_the_same_target_page() {
    let source = annotated_source("A", 3);
    let target = blank_target("same", 3);
    let got = import_and_reread(&target, "same", |ed| {
        ed.import_annotations(&[source.to_str().unwrap()]);
    });
    assert_pages(&got, &[&["A-p1"], &["A-p2"], &["A-p3"]], "one source, equal page count");
}

#[test]
fn copying_appends_and_leaves_the_target_s_own_annotations_alone() {
    let source = annotated_source("A", 1);
    // A target that already carries an annotation of its own.
    let doc = Document::new();
    doc.pages().add();
    {
        let page = doc.pages().get(1).unwrap();
        let mut own = CircleAnnotation::on_page(&page, Rectangle::new(0.0, 0.0, 9.0, 9.0, false));
        own.set_name("existing".to_string());
        page.annotations().add(Box::new(own));
    }
    let target = common::unique_temp("aspose_rust_target_populated.pdf");
    doc.save_to(&target).expect("save");

    let got = import_and_reread(&target, "populated", |ed| {
        ed.import_annotations(&[source.to_str().unwrap()]);
    });
    assert_pages(&got, &[&["existing", "A-p1"]], "the target's own annotation comes first");
}

#[test]
fn several_sources_merge_in_the_order_given() {
    let a = annotated_source("A", 2);
    let b = annotated_source("B", 2);
    let target = blank_target("merge", 2);
    let got = import_and_reread(&target, "merge", |ed| {
        ed.import_annotations(&[a.to_str().unwrap(), b.to_str().unwrap()]);
    });
    assert_pages(&got, &[&["A-p1", "B-p1"], &["A-p2", "B-p2"]], "sources merge in order");
}

#[test]
fn a_source_with_fewer_pages_leaves_the_rest_untouched() {
    let source = annotated_source("A", 2);
    let target = blank_target("fewer", 4);
    let got = import_and_reread(&target, "fewer", |ed| {
        ed.import_annotations(&[source.to_str().unwrap()]);
    });
    assert_pages(&got, &[&["A-p1"], &["A-p2"], &[], &[]], "the extra pages stay empty");
}

/// The canonical raises an index error when a source names a page the
/// bound document does not have. This member returns nothing, so the
/// refusal is all that can be conveyed — but it must be a WHOLE
/// refusal, with nothing half-imported from the pages that did fit.
#[test]
fn a_source_with_more_pages_than_the_target_imports_nothing_at_all() {
    let source = annotated_source("A", 3);
    let target = blank_target("toosmall", 2);
    let got = import_and_reread(&target, "toosmall", |ed| {
        ed.import_annotations(&[source.to_str().unwrap()]);
    });
    assert_pages(&got, &[&[], &[]], "an oversized source imports nothing");
}

/// And the refusal covers the whole call, not just the offending
/// source: a good source listed first must not land either.
#[test]
fn one_oversized_source_refuses_the_whole_call() {
    let good = annotated_source("A", 2);
    let oversized = annotated_source("B", 5);
    let target = blank_target("mixed", 2);
    let got = import_and_reread(&target, "mixed", |ed| {
        ed.import_annotations(&[good.to_str().unwrap(), oversized.to_str().unwrap()]);
    });
    assert_pages(&got, &[&[], &[]], "one oversized source refuses the whole call");
}

#[test]
fn the_type_filter_keeps_only_the_listed_types() {
    // One square and one circle on the same source page.
    let doc = Document::new();
    doc.pages().add();
    {
        let page = doc.pages().get(1).unwrap();
        let mut sq =
            SquareAnnotation::on_page(&page, Rectangle::new(10.0, 10.0, 60.0, 60.0, false));
        sq.set_name("the-square".to_string());
        page.annotations().add(Box::new(sq));
        let mut ci =
            CircleAnnotation::on_page(&page, Rectangle::new(20.0, 20.0, 70.0, 70.0, false));
        ci.set_name("the-circle".to_string());
        page.annotations().add(Box::new(ci));
    }
    let source = common::unique_temp("aspose_rust_src_two_types.pdf");
    doc.save_to(&source).expect("save");
    let target = blank_target("filtered", 1);

    let got = import_and_reread(&target, "filtered", |ed| {
        ed.import_annotations_with_types(
            &[source.to_str().unwrap()],
            &[AnnotationType::Square],
        );
    });
    assert_pages(&got, &[&["the-square"]], "only the listed type travels");
}

/// An empty type list imports NOTHING. It is not a shorthand for every
/// type — the same trap the export side carries, and the dangerous
/// reading is the permissive one.
#[test]
fn an_empty_type_list_imports_nothing() {
    let source = annotated_source("A", 1);
    let target = blank_target("notypes", 1);
    let got = import_and_reread(&target, "notypes", |ed| {
        ed.import_annotations_with_types(&[source.to_str().unwrap()], &[]);
    });
    assert_pages(&got, &[&[]], "an empty type list imports nothing");
}

#[test]
fn the_byte_buffer_overloads_behave_the_same() {
    let source = annotated_source("A", 2);
    let bytes = std::fs::read(&source).expect("read source");
    let target = blank_target("bytes", 2);
    let got = import_and_reread(&target, "bytes", |ed| {
        ed.import_annotations_bytes(&[bytes.as_slice()]);
    });
    assert_pages(&got, &[&["A-p1"], &["A-p2"]], "the bytes overload places pages the same");

    let target2 = blank_target("bytes_typed", 2);
    let got2 = import_and_reread(&target2, "bytes_typed", |ed| {
        ed.import_annotations_bytes_with_types(&[bytes.as_slice()], &[AnnotationType::Circle]);
    });
    assert_pages(&got2, &[&[], &[]], "no circles in the source, so nothing travels");
}

#[test]
fn an_unreadable_source_imports_nothing_and_an_unbound_editor_does_nothing() {
    let target = blank_target("unreadable", 1);
    let got = import_and_reread(&target, "unreadable", |ed| {
        ed.import_annotations(&["/nonexistent/path/to/a.pdf"]);
    });
    assert_pages(&got, &[&[]], "an unreadable source imports nothing");

    // An unbound editor must not panic and must not invent a document.
    let mut editor = PdfAnnotationEditor::new();
    editor.import_annotations(&[]);
    editor.import_annotations_bytes(&[]);
}

#[test]
fn a_source_that_is_not_a_pdf_imports_nothing() {
    let junk = common::unique_temp("aspose_rust_not_a.pdf");
    std::fs::write(&junk, b"this is not a PDF at all").expect("write junk");
    let target = blank_target("junk", 1);
    let got = import_and_reread(&target, "junk", |ed| {
        ed.import_annotations(&[junk.to_str().unwrap()]);
    });
    assert_pages(&got, &[&[]], "a non-PDF source imports nothing");
}

// ---- FDF annotation import ------------------------------------------
//
// FDF is PDF object syntax, not XML, and every annotation names its own
// zero-based page with /Page. These assertions pin what was measured,
// including the one place FDF import deliberately differs from its two
// neighbours: an annotation naming a page the document does not have is
// SKIPPED, while `import_annotations` refuses a whole oversized source.

/// Assemble an FDF from object bodies, numbered from one.
fn fdf_bytes(objects: &[&str], root: u32) -> Vec<u8> {
    let mut out = b"%FDF-1.2\n%\xe2\xe3\xcf\xd3\n".to_vec();
    for (index, body) in objects.iter().enumerate() {
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Root {root} 0 R >>\n%%EOF\n").as_bytes());
    out
}

fn write_fdf(label: &str, objects: &[&str]) -> PathBuf {
    let path = common::unique_temp(format!("aspose_rust_{label}.fdf"));
    std::fs::write(&path, fdf_bytes(objects, 1)).expect("write fdf");
    path
}

fn square_on(page: i32, name: &str) -> String {
    format!(
        "<< /Type /Annot /Subtype /Square /Page {page} /Rect [10 10 60 60]          /T (Auth) /Contents (c-{name}) /NM ({name}) /C [1 0 0] /F 4 >>"
    )
}

fn import_fdf_and_reread(target_pages: usize, label: &str, fdf: &Path) -> Vec<Vec<String>> {
    let target = blank_target(label, target_pages);
    let out = common::unique_temp(format!("aspose_rust_fdf_out_{label}.pdf"));
    {
        let mut editor = PdfAnnotationEditor::new();
        editor.bind_pdf(&target).expect("bind");
        editor.import_annotations_from_fdf(fdf.to_str().unwrap());
        editor.save(&out).expect("save");
    }
    names_by_page(&out)
}

#[test]
fn fdf_page_numbers_are_zero_based_and_reach_the_file() {
    let fdf = write_fdf(
        "zero_based",
        &[
            "<< /Version /1.2 /FDF << /Annots [2 0 R 3 0 R] >> >>",
            &square_on(0, "first"),
            &square_on(2, "third"),
        ],
    );
    let got = import_fdf_and_reread(3, "zero_based", &fdf);
    assert_pages(&got, &[&["first"], &[], &["third"]], "/Page 0 is page one");
}

#[test]
fn an_fdf_annotation_with_no_page_lands_on_the_first() {
    let fdf = write_fdf(
        "nopage",
        &[
            "<< /FDF << /Annots [2 0 R] >> >>",
            "<< /Type /Annot /Subtype /Square /Rect [10 10 60 60] /NM (nopage) >>",
        ],
    );
    let got = import_fdf_and_reread(2, "nopage", &fdf);
    assert_pages(&got, &[&["nopage"], &[]], "a missing /Page means page one");
}

/// The divergence worth a test of its own: one unplaceable annotation
/// does not cost the others. `import_annotations` refuses a whole
/// oversized source; FDF import skips the one that does not fit.
#[test]
fn an_fdf_annotation_naming_a_missing_page_is_skipped_and_the_rest_import() {
    let fdf = write_fdf(
        "oob",
        &[
            "<< /FDF << /Annots [2 0 R 3 0 R] >> >>",
            &square_on(9, "beyond"),
            &square_on(0, "fits"),
        ],
    );
    let got = import_fdf_and_reread(2, "oob", &fdf);
    assert_pages(&got, &[&["fits"], &[]], "the placeable annotation still lands");
}

#[test]
fn fdf_import_appends_and_leaves_the_document_s_own_annotations_alone() {
    let doc = Document::new();
    doc.pages().add();
    {
        let page = doc.pages().get(1).unwrap();
        let mut own = CircleAnnotation::on_page(&page, Rectangle::new(0.0, 0.0, 9.0, 9.0, false));
        own.set_name("existing".to_string());
        page.annotations().add(Box::new(own));
    }
    let target = common::unique_temp("aspose_rust_fdf_populated.pdf");
    doc.save_to(&target).expect("save");

    let fdf = write_fdf("append", &["<< /FDF << /Annots [2 0 R] >> >>", &square_on(0, "from-fdf")]);
    let out = common::unique_temp("aspose_rust_fdf_appended.pdf");
    {
        let mut editor = PdfAnnotationEditor::new();
        editor.bind_pdf(&target).expect("bind");
        editor.import_annotations_from_fdf(fdf.to_str().unwrap());
        editor.save(&out).expect("save");
    }
    assert_pages(&names_by_page(&out), &[&["existing", "from-fdf"]], "the document's own comes first");
}

#[test]
fn an_fdf_s_form_fields_are_not_read_as_annotations() {
    let fdf = write_fdf(
        "fields",
        &[
            "<< /FDF << /Fields [<< /T (f1) /V (v1) >>] /Annots [2 0 R] >> >>",
            &square_on(0, "only-annot"),
        ],
    );
    let got = import_fdf_and_reread(1, "fields", &fdf);
    assert_pages(&got, &[&["only-annot"]], "the field is form data, not an annotation");
}

#[test]
fn an_unreadable_or_non_fdf_source_imports_nothing() {
    let junk = common::unique_temp("aspose_rust_not_an.fdf");
    std::fs::write(&junk, b"this is not an FDF").expect("write junk");
    assert_pages(&import_fdf_and_reread(1, "junk", &junk), &[&[]], "junk imports nothing");

    let missing = PathBuf::from("/nonexistent/path/to/a.fdf");
    assert_pages(
        &import_fdf_and_reread(1, "missing", &missing),
        &[&[]],
        "an unreadable path imports nothing",
    );

    let empty = write_fdf("emptyannots", &["<< /FDF << /Annots [] >> >>"]);
    assert_pages(&import_fdf_and_reread(1, "emptyannots", &empty), &[&[]], "an empty /Annots");

    // And an unbound editor must not panic.
    let mut editor = PdfAnnotationEditor::new();
    editor.import_annotations_from_fdf("whatever.fdf");
}

// ---- XFDF import -----------------------------------------------------
//
// The primitive is frozen by its own gate driver over a twenty-one case
// corpus; these cover the facade's share — the page arithmetic, the
// refusal policy, the type filter, the attribute mapping back onto the
// model, and the round trip through our own exporter.

const XFDF_NS: &str = "http://ns.adobe.com/xfdf/";

/// An XFDF document wrapping the given elements.
fn xfdf_doc(elements: &str) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<xfdf xmlns=\"{XFDF_NS}\">\n <annots>\n\
         {elements} </annots>\n</xfdf>\n"
    )
    .into_bytes()
}

fn xfdf_square(page: i32, name: &str) -> String {
    format!(
        "  <square page=\"{page}\" color=\"#FF0000\" flags=\"print\" name=\"{name}\" \
         rect=\"10,10,60,60\" title=\"Auth\">\n    <contents>c-{name}</contents>\n  </square>\n"
    )
}

/// Import into a blank document of `pages` pages and read the names
/// back from the saved file, as the FDF tests do.
fn import_xfdf_and_reread(pages: usize, label: &str, bytes: &[u8]) -> Vec<Vec<String>> {
    let target = blank_target(label, pages);
    let out = common::unique_temp(format!("aspose_rust_xfdf_out_{label}.pdf"));
    {
        let mut editor = PdfAnnotationEditor::new();
        editor.bind_pdf(&target).expect("bind");
        editor.import_annotations_from_xfdf_bytes(bytes);
        editor.save(&out).expect("save");
    }
    names_by_page(&out)
}

#[test]
fn xfdf_page_numbers_are_zero_based_and_reach_the_file() {
    let doc = xfdf_doc(&format!("{}{}", xfdf_square(0, "first"), xfdf_square(2, "third")));
    let got = import_xfdf_and_reread(3, "xi_zero_based", &doc);
    assert_pages(&got, &[&["first"], &[], &["third"]], "page=\"0\" is page one");
}

#[test]
fn an_xfdf_element_with_no_page_lands_on_the_first() {
    let doc = xfdf_doc(
        "  <square name=\"nopage\" rect=\"10,10,60,60\" />\n",
    );
    let got = import_xfdf_and_reread(2, "xi_nopage", &doc);
    assert_pages(&got, &[&["nopage"], &[]], "a missing page means page one");
}

/// The policy this path takes, and the one that differs from both its
/// neighbours: FDF skips the single annotation, PDF-to-PDF copying
/// refuses the call, and so does this.
#[test]
fn an_xfdf_page_beyond_the_document_refuses_the_whole_call() {
    let doc = xfdf_doc(&format!("{}{}", xfdf_square(0, "fine"), xfdf_square(7, "toofar")));
    let got = import_xfdf_and_reread(2, "xi_toofar", &doc);
    assert_pages(&got, &[&[], &[]], "one bad page imports nothing at all");
}

#[test]
fn xfdf_annotations_are_appended_so_the_documents_own_survive() {
    let target = blank_target("xi_append", 1);
    let out = common::unique_temp("aspose_rust_xfdf_append.pdf");
    {
        let mut editor = PdfAnnotationEditor::new();
        editor.bind_pdf(&target).expect("bind");
        editor.import_annotations_from_xfdf_bytes(&xfdf_doc(&xfdf_square(0, "one")));
        editor.import_annotations_from_xfdf_bytes(&xfdf_doc(&xfdf_square(0, "two")));
        editor.save(&out).expect("save");
    }
    assert_pages(&names_by_page(&out), &[&["one", "two"]], "a second import appends");
}

#[test]
fn the_xfdf_attributes_come_back_onto_the_model() {
    let target = blank_target("xi_attrs", 1);
    let out = common::unique_temp("aspose_rust_xfdf_attrs.pdf");
    {
        let mut editor = PdfAnnotationEditor::new();
        editor.bind_pdf(&target).expect("bind");
        editor.import_annotations_from_xfdf_bytes(&xfdf_doc(&xfdf_square(0, "mapped")));
        editor.save(&out).expect("save");
    }
    let bytes = std::fs::read(&out).expect("read back");
    let text = String::from_utf8_lossy(&bytes);
    // The written dictionary is the proof the mapping landed: a colour
    // array from `color`, the flag bits from `flags`, the title from
    // `title` and the contents from the child element.
    assert!(
        text.contains("/C [ 1.0 0.0 0.0 ]"),
        "color=#FF0000 becomes /C [ 1.0 0.0 0.0 ] — each hex pair over 255:\n{text}"
    );
    assert!(text.contains("/F 4"), "flags=print is bit 2, so /F 4:\n{text}");
    assert!(text.contains("/T (Auth)"), "title becomes /T:\n{text}");
    assert!(text.contains("/Contents (c-mapped)"), "the contents child becomes /Contents");
    assert!(text.contains("/NM (mapped)"), "name becomes /NM");
}

/// A round trip through our OWN exporter, which is the strongest thing
/// these two anchors can assert together: what the writer emits, the
/// reader must recover.
#[test]
fn annotations_survive_a_round_trip_out_to_xfdf_and_back() {
    let source = blank_target("xi_rt_source", 2);
    let xfdf = common::unique_temp("aspose_rust_xfdf_rt.xfdf");
    {
        let mut editor = PdfAnnotationEditor::new();
        editor.bind_pdf(&source).expect("bind");
        editor.import_annotations_from_xfdf_bytes(&xfdf_doc(&format!(
            "{}{}",
            xfdf_square(0, "alpha"),
            xfdf_square(1, "beta")
        )));
        let staged = common::unique_temp("aspose_rust_xfdf_rt_staged.pdf");
        editor.save(&staged).expect("save staged");

        let mut exporter = PdfAnnotationEditor::new();
        exporter.bind_pdf(&staged).expect("rebind");
        let sink = std::fs::File::create(&xfdf).expect("create xfdf");
        exporter.export_annotations_to_xfdf(sink);
    }
    let exported = std::fs::read(&xfdf).expect("the export produced a file");
    let got = import_xfdf_and_reread(2, "xi_rt_back", &exported);
    assert_pages(&got, &[&["alpha"], &["beta"]], "the export reads back as itself");
}

#[test]
fn a_malformed_xfdf_imports_nothing_and_does_not_panic() {
    let got = import_xfdf_and_reread(1, "xi_broken", b"<xfdf><annots><square page=\"0\"");
    assert_pages(&got, &[&[]], "a broken document is refused quietly");
}

#[test]
fn an_unreadable_xfdf_path_is_a_no_op() {
    let target = blank_target("xi_nofile", 1);
    let mut editor = PdfAnnotationEditor::new();
    editor.bind_pdf(&target).expect("bind");
    editor.import_annotations_from_xfdf("no/such/file.xfdf");
    assert_eq!(
        editor.document().unwrap().pages().get(1).unwrap().annotations().count(),
        0
    );
}

/// The four obsolete members behave as their replacements do, and the
/// two `_with_types` ones are the only way to get a type filter at all.
#[test]
#[allow(deprecated)]
fn the_deprecated_xfdf_members_do_the_same_work() {
    let doc = xfdf_doc(&format!("{}{}", xfdf_square(0, "sq"), {
        let c = xfdf_square(0, "ci");
        c.replace("<square", "<circle").replace("</square>", "</circle>")
    }));

    // The bytes member with no filter: both elements.
    let target = blank_target("xi_dep_all", 1);
    let out = common::unique_temp("aspose_rust_xfdf_dep_all.pdf");
    {
        let mut editor = PdfAnnotationEditor::new();
        editor.bind_pdf(&target).expect("bind");
        editor.import_annotation_from_xfdf_bytes(&doc);
        editor.save(&out).expect("save");
    }
    assert_pages(&names_by_page(&out), &[&["sq", "ci"]], "the deprecated member imports both");

    // With a filter: only the circle.
    let target = blank_target("xi_dep_filtered", 1);
    let out = common::unique_temp("aspose_rust_xfdf_dep_filtered.pdf");
    {
        let mut editor = PdfAnnotationEditor::new();
        editor.bind_pdf(&target).expect("bind");
        editor.import_annotation_from_xfdf_bytes_with_types(&doc, &[AnnotationType::Circle]);
        editor.save(&out).expect("save");
    }
    assert_pages(&names_by_page(&out), &[&["ci"]], "the type filter keeps only the circle");

    // An EMPTY filter imports nothing — measured, not assumed.
    let target = blank_target("xi_dep_empty", 1);
    let out = common::unique_temp("aspose_rust_xfdf_dep_empty.pdf");
    {
        let mut editor = PdfAnnotationEditor::new();
        editor.bind_pdf(&target).expect("bind");
        editor.import_annotation_from_xfdf_bytes_with_types(&doc, &[]);
        editor.save(&out).expect("save");
    }
    assert_pages(&names_by_page(&out), &[&[]], "an empty filter is 'none', not 'all'");
}

#[test]
#[allow(deprecated)]
fn the_deprecated_file_members_read_a_file_like_the_current_ones() {
    let doc = xfdf_doc(&xfdf_square(0, "fromfile"));
    let path = common::unique_temp("aspose_rust_xfdf_dep_file.xfdf");
    std::fs::write(&path, &doc).expect("write xfdf");

    for (label, use_types) in [("xi_depf_plain", false), ("xi_depf_types", true)] {
        let target = blank_target(label, 1);
        let out = common::unique_temp(format!("aspose_rust_xfdf_{label}.pdf"));
        {
            let mut editor = PdfAnnotationEditor::new();
            editor.bind_pdf(&target).expect("bind");
            if use_types {
                editor.import_annotation_from_xfdf_with_types(
                    path.to_str().unwrap(),
                    &[AnnotationType::Square],
                );
            } else {
                editor.import_annotation_from_xfdf(path.to_str().unwrap());
            }
            editor.save(&out).expect("save");
        }
        assert_pages(&names_by_page(&out), &[&["fromfile"]], label);
    }
}

/// An element the format does not define is skipped, and a prefixed
/// namespace reads as nothing — the facade must not rescue either.
#[test]
fn the_readers_tolerances_reach_the_facade() {
    let with_unknown = xfdf_doc(&format!(
        "  <sparkle page=\"0\" name=\"nope\" />\n{}",
        xfdf_square(0, "kept")
    ));
    assert_pages(
        &import_xfdf_and_reread(1, "xi_unknown", &with_unknown),
        &[&["kept"]],
        "an unknown element is skipped, its sibling kept",
    );

    let prefixed = format!(
        "<x:xfdf xmlns:x=\"{XFDF_NS}\"><x:annots><x:square page=\"0\" name=\"p\" \
         rect=\"0,0,1,1\" /></x:annots></x:xfdf>"
    );
    assert_pages(
        &import_xfdf_and_reread(1, "xi_prefixed", prefixed.as_bytes()),
        &[&[]],
        "a namespace prefix reads as nothing",
    );
}
/// Every attribute the mapping claims to handle, asserted on the
/// WRITTEN DICTIONARY — the only place a mis-wired mapping shows. The
/// reader itself is frozen by its own gate over the corpus; this is the
/// target-side half, which no anchor covers.
#[test]
fn every_mapped_xfdf_attribute_reaches_the_written_dictionary() {
    let elements = concat!(
        "  <square page=\"0\" name=\"sq\" rect=\"10,10,60,60\" color=\"#0000FF\" ",
        "interior-color=\"#00FF00\" opacity=\"0.5\" width=\"3\" ",
        "date=\"D:20261124120000+01'00'\" creationdate=\"D:20261124100000+01'00'\" ",
        "title=\"Writer\" subject=\"Topic\" flags=\"print,readonly\">\n",
        "    <contents>plain</contents>\n  </square>\n",
        "  <text page=\"0\" name=\"tx\" rect=\"0,0,20,20\" icon=\"Comment\" />\n",
        "  <line page=\"0\" name=\"ln\" rect=\"0,0,99,99\" start=\"5,6\" end=\"7,8\" ",
        "head=\"OpenArrow\" tail=\"Circle\" />\n",
        "  <polygon page=\"0\" name=\"pg\" rect=\"0,0,99,99\">\n",
        "    <vertices>1,2;3,4;5,6</vertices>\n  </polygon>\n",
        "  <ink page=\"0\" name=\"ik\" rect=\"0,0,99,99\">\n    <inklist>\n",
        "      <gesture>10,11;12,13</gesture>\n      <gesture>20,21</gesture>\n",
        "    </inklist>\n  </ink>\n",
        "  <redact page=\"0\" name=\"rd\" rect=\"0,0,9,9\" overlay-text=\"HIDDEN\" />\n",
        "  <freetext page=\"0\" name=\"ft\" rect=\"0,0,9,9\">\n",
        "    <defaultstyle>font: Helv 12pt</defaultstyle>\n",
        "    <defaultappearance>0 0 0 rg /Helv 12 Tf</defaultappearance>\n  </freetext>\n",
        "  <highlight page=\"0\" name=\"hl\" rect=\"0,0,9,9\" coords=\"1,2,3,4,5,6,7,8\" ",
        "replyType=\"group\">\n",
        "    <contents-richtext><body><p>rich</p></body></contents-richtext>\n  </highlight>\n",
    );
    let target = blank_target("xi_everything", 1);
    let out = common::unique_temp("aspose_rust_xfdf_everything.pdf");
    {
        let mut editor = PdfAnnotationEditor::new();
        editor.bind_pdf(&target).expect("bind");
        editor.import_annotations_from_xfdf_bytes(&xfdf_doc(elements));
        editor.save(&out).expect("save");
    }
    let bytes = std::fs::read(&out).expect("read back");
    let text = String::from_utf8_lossy(&bytes);

    for (want, why) in [
        ("/C [ 0.0 0.0 1.0 ]", "color, three components over 255"),
        ("/IC [ 0.0 1.0 0.0 ]", "interior-color"),
        ("/CA 0.5", "opacity"),
        ("/BS", "width becomes a /BS dictionary, the only nested one here"),
        ("/W 3.0", "the width inside it"),
        ("/M (D:20261124120000+01'00')", "date, verbatim and never reformatted"),
        ("/CreationDate (D:20261124100000+01'00')", "creationdate"),
        ("/T (Writer)", "title"),
        ("/Subj (Topic)", "subject"),
        ("/F 68", "flags print|readonly is bit 2 plus bit 6"),
        ("/Name /Comment", "icon becomes a name, not a string"),
        ("/L [ 5.0 6.0 7.0 8.0 ]", "start and end are two halves of one /L"),
        ("/LE [ /OpenArrow /Circle ]", "head and tail"),
        ("/Vertices [ 1.0 2.0 3.0 4.0 5.0 6.0 ]", "a polygon's vertices"),
        ("/InkList", "an ink annotation's strokes stay grouped"),
        ("/OverlayText (HIDDEN)", "a redaction's overlay text"),
        ("/DS (font: Helv 12pt)", "defaultstyle"),
        ("/DA (0 0 0 rg /Helv 12 Tf)", "defaultappearance"),
        ("/QuadPoints [ 1.0 2.0 3.0 4.0 5.0 6.0 7.0 8.0 ]", "coords"),
        ("/RT /Group", "replyType lowercased by the writer goes back up"),
        ("/RC (<body><p>rich</p></body>)", "rich text kept as markup"),
    ] {
        assert!(text.contains(want), "{why}: expected {want:?} in\n{text}");
    }

    // Two strokes, not one flat list: `/InkList` is an array OF arrays.
    assert!(
        text.contains("[ [ 10.0 11.0 12.0 13.0 ] [ 20.0 21.0 ] ]"),
        "each <gesture> is its own stroke:\n{text}"
    );
}

// ---- the staged page transformation, end to end ----------------------
//
// The composition is frozen by its own gate driver over a 27-case
// corpus. These cover what the corpus cannot: a real document, the
// Form XObject allocated and registered, the page rewritten, and the
// nine configuration properties finally reaching the file.

/// A PDF with `n` pages, each 300x200 with a one-line content stream.
fn pt_pdf(label: &str, n: usize) -> PathBuf {
    let font_id = 3 + n * 2;
    let mut objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {n} >>",
            (0..n).map(|i| format!("{} 0 R", 3 + i)).collect::<Vec<_>>().join(" ")
        ),
    ];
    for i in 0..n {
        objs.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] \
             /Resources << /Font << /F1 {font_id} 0 R >> >> /Contents {} 0 R >>",
            3 + n + i
        ));
    }
    let streams: Vec<String> = (0..n)
        .map(|i| format!("BT /F1 12 Tf 20 100 Td (page {}) Tj ET", i + 1))
        .collect();
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    let mut index = 1;
    for body in &objs {
        offsets.push(out.len());
        out.extend_from_slice(format!("{index} 0 obj\n{body}\nendobj\n").as_bytes());
        index += 1;
    }
    for s in &streams {
        offsets.push(out.len());
        out.extend_from_slice(
            format!("{index} 0 obj\n<< /Length {} >>\nstream\n{s}\nendstream\nendobj\n", s.len())
                .as_bytes(),
        );
        index += 1;
    }
    offsets.push(out.len());
    out.extend_from_slice(
        format!(
            "{index} 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica \
             /Encoding /WinAnsiEncoding >>\nendobj\n"
        )
        .as_bytes(),
    );
    let total = offsets.len() + 1;
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {total}\n0000000000 65535 f \n").as_bytes());
    for off in &offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {total} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    let path = common::unique_temp(format!("aspose_rust_pt_{label}.pdf"));
    std::fs::write(&path, out).expect("write pdf");
    path
}

/// Apply a staged configuration and hand back the saved bytes as text.
fn pt_apply(label: &str, pages: usize, stage: impl Fn(&mut PdfPageEditor)) -> String {
    let src = pt_pdf(label, pages);
    let out = common::unique_temp(format!("aspose_rust_pt_{label}_out.pdf"));
    {
        let mut editor = PdfPageEditor::new();
        editor.bind_pdf(&src).expect("bind");
        stage(&mut editor);
        editor.apply_changes();
        editor.save(&out).expect("save");
    }
    String::from_utf8_lossy(&std::fs::read(&out).expect("read back")).into_owned()
}

#[test]
fn applying_a_move_wraps_the_content_in_a_form_and_draws_it_through_a_matrix() {
    let text = pt_apply("move", 1, |e| e.move_position(30.0, 40.0));
    assert!(text.contains("q 1 0 0 1 30 40 cm /Fm0 Do Q"), "the new content stream:\n{text}");
    assert!(text.contains("/Subtype /Form"), "a Form XObject was written");
    assert!(text.contains("/FormType 1"), "with its form type");
    assert!(text.contains("/BBox [ 0 0 300 200 ]"), "and the page's ORIGINAL box as its bbox");
    assert!(text.contains("/XObject"), "registered in the page's resources");
    // The old content moved into the form rather than being deleted.
    assert!(text.contains("(page 1) Tj"), "the original content survives inside the form");
}

#[test]
fn the_form_carries_the_pages_resources_so_its_content_still_resolves() {
    let text = pt_apply("resources", 1, |e| e.move_position(10.0, 0.0));
    // The form's own /Resources must name /F1, or the (page 1) Tj
    // inside it draws nothing.
    let form = text
        .split("/Subtype /Form")
        .nth(1)
        .expect("a form was written");
    let head: String = form.chars().take(400).collect();
    assert!(head.contains("/Font"), "the form carries a font resource:\n{head}");
    assert!(head.contains("/F1"), "and it is the one the content names:\n{head}");
}

#[test]
fn staging_nothing_still_wraps_the_page_with_an_identity_transform() {
    let text = pt_apply("identity", 1, |_| {});
    assert!(
        text.contains("q 1 0 0 1 0 0 cm /Fm0 Do Q"),
        "the wrap is unconditional — the reference implementation does this too:\n{text}"
    );
}

/// THE ACCEPTANCE TEST FOR THIS BEAT. Every configuration property the
/// editor stores must reach the file; before `apply_changes` existed,
/// all nine were setters nothing read.
#[test]
fn every_staged_property_reaches_the_document() {
    let text = pt_apply("everything", 1, |e| {
        e.move_position(5.0, 7.0);
        e.set_zoom(2.0);
        e.set_page_size(PageSize::new(595.0, 842.0));
        e.set_horizontal_alignment(HorizontalAlignment::Center);
        e.set_vertical_alignment_type(VerticalAlignment::Top);
        e.set_transition_type(3);
        e.set_transition_duration(5);
        e.set_display_duration(7);
    });
    // zoom 2 on 300x200 gives a 600x400 extent; centred in 595 that is
    // (595 - 600) / 2 = -2.5, and topped in 842 it is 842 - 400 = 442.
    // Then the move adds 5 and 7.
    assert!(text.contains("q 2 0 0 2 2.5 449 cm /Fm0 Do Q"), "the composed matrix:\n{text}");
    assert!(text.contains("/MediaBox [ 0 0 595 842 ]"), "the staged page size:\n{text}");
    assert!(text.contains("/Trans"), "the transition dictionary");
    assert!(text.contains("/Split"), "with the style the type maps to");
    assert!(text.contains("/D 5"), "and the staged duration");
    assert!(text.contains("/Dur 7"), "the display duration");
}

#[test]
fn a_rotation_turns_the_content_and_swaps_the_box_without_touching_rotate() {
    let text = pt_apply("rotate", 1, |e| e.set_rotation(90));
    assert!(text.contains("q 0 -1 1 0 0 300 cm /Fm0 Do Q"), "the rotation matrix:\n{text}");
    assert!(text.contains("/MediaBox [ 0 0 200 300 ]"), "the box is swapped:\n{text}");
    assert!(!text.contains("/Rotate"), "no /Rotate entry is written:\n{text}");
}

#[test]
fn an_unrecognised_transition_type_writes_no_trans_at_all() {
    let text = pt_apply("badtrans", 1, |e| e.set_transition_type(99));
    assert!(
        !text.contains("/Trans"),
        "type 99 writes nothing — the reference implementation writes a \
         valueless /S instead:\n{text}"
    );
}

#[test]
fn process_pages_scopes_the_transform_and_empty_means_every_page() {
    let scoped = pt_apply("scoped", 3, |e| {
        e.set_process_pages(vec![2]);
        e.move_position(30.0, 40.0);
    });
    assert_eq!(
        scoped.matches("cm /Fm0 Do Q").count(),
        1,
        "exactly one page was transformed:\n{scoped}"
    );

    let all = pt_apply("allpages", 3, |e| e.move_position(30.0, 40.0));
    assert_eq!(
        all.matches("cm /Fm0 Do Q").count(),
        3,
        "an empty selection means EVERY page, not none:\n{all}"
    );
}

#[test]
fn a_rotation_that_is_not_a_right_angle_leaves_the_document_alone() {
    let text = pt_apply("badangle", 1, |e| {
        e.set_rotation(45);
        e.move_position(30.0, 40.0);
    });
    assert!(!text.contains("cm /Fm0 Do Q"), "nothing was applied:\n{text}");
    assert!(text.contains("(page 1) Tj"), "the original content is untouched");
}

/// Anchor `xfdf` trap 4, measured on the canonical: `replyType` is a
/// WORD — /RT /R exports as "reply", /RT /Group as "group" — and an
/// import maps the word back to the name, "reply" to /R. Lowercasing
/// the name gives "r", and the canonical refuses a whole XFDF file
/// carrying it; capitalising the word gives /Reply, which §12.5.6.2
/// does not define.
#[test]
fn reply_types_cross_xfdf_as_words() {
    use aspose_pdf_foss::{MarkupAnnotation, ReplyType};
    let doc = Document::new();
    let page = doc.pages().add();
    for (name, reply_type) in [("reply", ReplyType::Reply), ("group", ReplyType::Group)] {
        let mut square = SquareAnnotation::on_page(&page, Rectangle::new(10.0, 10.0, 60.0, 60.0, false));
        square.set_name(name.into());
        square.set_reply_type(reply_type);
        page.annotations().add(Box::new(square));
    }
    let source = common::unique_temp("aspose_rust_reply_types.pdf");
    doc.save_to(&source).unwrap();
    let written = String::from_utf8_lossy(&std::fs::read(&source).unwrap()).into_owned();
    let names = |text: &str| -> Vec<String> {
        text.split("/RT /").skip(1).map(|r| r.chars().take_while(|c| c.is_ascii_alphanumeric()).collect()).collect()
    };
    assert_eq!(names(&written), ["R", "Group"], "the source stores the names");

    let mut editor = PdfAnnotationEditor::new();
    editor.bind_pdf(&source).unwrap();
    let mut xfdf = Vec::new();
    editor.export_annotations_to_xfdf(&mut xfdf);
    let xfdf = String::from_utf8(xfdf).unwrap();
    let attribute_of = |name: &str| {
        let element = xfdf.split('<').find(|e| e.contains(&format!("name=\"{name}\""))).unwrap();
        element.split("replyType=\"").nth(1).map(|r| r.split('"').next().unwrap().to_string())
    };
    assert_eq!(attribute_of("reply").as_deref(), Some("reply"), "{xfdf}");
    assert_eq!(attribute_of("group").as_deref(), Some("group"), "{xfdf}");

    // Back in, with one more element carrying a word the format does not
    // have: it imports, and stores no /RT.
    let mut odd = xfdf.replacen("<square ", "<square name=\"odd\" page=\"0\" rect=\"1,1,2,2\" replyType=\"r\" /><square ", 1);
    odd = odd.replacen("name=\"odd\" page=\"0\"", "page=\"0\" name=\"odd\"", 1);
    let xfdf_path = common::unique_temp("aspose_rust_reply_types.xfdf");
    std::fs::write(&xfdf_path, odd).unwrap();
    let target = blank_target("reply_types", 1);
    let out = common::unique_temp("aspose_rust_reply_types_back.pdf");
    let mut editor = PdfAnnotationEditor::new();
    editor.bind_pdf(&target).unwrap();
    editor.import_annotations_from_xfdf(xfdf_path.to_str().unwrap());
    editor.save(&out).unwrap();
    let back = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();
    for p in [&source, &xfdf_path, &target, &out] {
        let _ = std::fs::remove_file(p);
    }
    let dict_of = |name: &str| {
        let at = back.find(&format!("/NM ({name})")).unwrap_or_else(|| panic!("{name} imported"));
        let start = back[..at].rfind("obj").unwrap();
        let end = at + back[at..].find("endobj").unwrap();
        back[start..end].to_string()
    };
    assert_eq!(names(&dict_of("reply")), ["R"], "{}", dict_of("reply"));
    assert_eq!(names(&dict_of("group")), ["Group"], "{}", dict_of("group"));
    assert!(names(&dict_of("odd")).is_empty(), "{}", dict_of("odd"));
}
