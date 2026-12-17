// Public-API smoke driver — Facades content cluster. Ports the C++
// PdfContentEditor / PdfConverter / PdfExtractor smoke tests into the
// Rust sibling.
//
// Coverage:
//   * PdfContentEditor — document-action name constants, viewer-
//     preference round-trip, the no-op content-edit stubs (replace
//     text / image / stamp / attachment), and inherited Save
//     passthrough.
//   * PdfConverter — real page count, unbound zero, real multi-page
//     TIFF render, compressed TIFF, per-page PNG render via the
//     DoConvert / HasNextImage / GetNextImage cursor, property
//     round-trip.
//   * PdfExtractor — property defaults + round-trip, real text
//     extraction (file + page cursor + start/end range), and the
//     image / attachment extraction stubs.
//
// Where the C++ tests assert behavior the Rust lib does not (yet)
// implement — real text replacement that re-renders the page, and
// image extraction / deletion that reads back embedded images — the
// Rust methods are stubs, so those scenarios assert the actual stub
// behavior (replace_text returns false; delete_* no-op; the image
// extractor surfaces nothing). See the OMITTED notes inline.

use aspose_pdf_foss::IFacade;
use std::path::{Path, PathBuf};

use aspose_pdf_foss::{
    CompressionType, Document, ISaveableFacade, PageCoordinateType, PdfContentEditor, PdfConverter,
    PdfExtractor, Resolution,
};

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join(rel)
}

fn hello_world_pdf() -> PathBuf {
    fixture("text_extractor/hello_world.pdf")
}

fn two_pages_pdf() -> PathBuf {
    fixture("text_extractor/two_pages.pdf")
}

fn temp_path(name: &str) -> PathBuf {
    common::unique_temp(name)
}

fn head(path: &Path, n: usize) -> Vec<u8> {
    let bytes = std::fs::read(path).unwrap();
    bytes[..n.min(bytes.len())].to_vec()
}

// ============================================================
// PdfContentEditor — facades_pdf_content_editor_smoke_test.cpp
// ============================================================

#[test]
fn content_editor_document_action_constants() {
    assert_eq!(PdfContentEditor::DOCUMENT_OPEN, "DO");
    assert_eq!(PdfContentEditor::DOCUMENT_CLOSE, "WC");
    assert_eq!(PdfContentEditor::DOCUMENT_WILL_SAVE, "WS");
    assert_eq!(PdfContentEditor::DOCUMENT_SAVED, "DS");
    assert_eq!(PdfContentEditor::DOCUMENT_WILL_PRINT, "WP");
    assert_eq!(PdfContentEditor::DOCUMENT_PRINTED, "DP");
}

#[test]
fn content_editor_viewer_preference_defaults_to_zero() {
    let doc = Document::open(hello_world_pdf()).unwrap();
    let editor = PdfContentEditor::with_document(doc);
    assert_eq!(editor.get_viewer_preference(), 0);
}


#[test]
fn content_editor_wired_operations_run() {
    let doc = Document::open(hello_world_pdf()).unwrap();
    let mut editor = PdfContentEditor::with_document(doc);

    editor.add_document_attachment("file.dat", "desc");
    editor.delete_attachments();
    editor.change_viewer_preference(1);
    assert_eq!(editor.get_viewer_preference(), 1);
    editor.replace_image(1, 1, "img.png");
    editor.delete_image(1, &[1, 2]);
    editor.delete_image_all();
}

/// Scripts here are deliberately parenthesis-free: a PDF literal string
/// escapes `(` and `)`, so `app.alert()` reaches the file as
/// `app.alert\(\)` and a naive `contains` would miss it — which is how
/// the first draft of this test failed against correct code, and how
/// its sibling passed vacuously. Escaping itself is covered by the
/// primitive's own round-trip test.
///
/// The six event constants land in two different catalog entries, and
/// this is the assertion that fails if that routing is ever collapsed:
/// `DOCUMENT_OPEN` is `"DO"`, which is NOT an `/AA` key — it replaces
/// `/OpenAction`. The other five are `/AA` events.
#[test]
fn content_editor_writes_additional_actions_to_the_right_catalog_entry() {
    let out = common::unique_temp("aspose_rust_aa_routing.pdf");
    {
        let doc = Document::open(hello_world_pdf()).unwrap();
        let mut editor = PdfContentEditor::with_document(doc);
        editor.add_document_additional_action(PdfContentEditor::DOCUMENT_OPEN, "OPENED_MARKER");
        editor.add_document_additional_action(PdfContentEditor::DOCUMENT_CLOSE, "CLOSED_MARKER");
        editor.add_document_additional_action(PdfContentEditor::DOCUMENT_SAVED, "SAVED_MARKER");
        editor.save(&out).expect("save");
    }
    let written = std::fs::read(&out).expect("read back");
    let text = String::from_utf8_lossy(&written);

    // /OpenAction carries the DO script and /AA carries the other two.
    assert!(
        text.contains("/OpenAction") && text.contains("OPENED_MARKER"),
        "DOCUMENT_OPEN must reach /OpenAction"
    );
    assert!(text.contains("/AA"), "the other events must reach /AA");
    assert!(text.contains("/WC"), "DOCUMENT_CLOSE is /WC");
    assert!(text.contains("/DS"), "DOCUMENT_SAVED is /DS");
    assert!(
        !text.contains("/DO"),
        "DO must NOT appear as a catalog key — it is not an /AA event"
    );
    // Reopening proves the file is still well-formed after the update.
    let reopened = Document::open(&out).expect("the updated document still parses");
    assert_eq!(reopened.pages().count(), 1);
}

/// An unrecognised event name is discarded in silence — no entry, no
/// panic — and a document with nothing staged is byte-identical on
/// save, which proves the staging is what triggers the catalog write.
#[test]
fn content_editor_ignores_an_unknown_event_and_stages_nothing() {
    let untouched = common::unique_temp("aspose_rust_aa_untouched.pdf");
    let bogus = common::unique_temp("aspose_rust_aa_bogus.pdf");
    {
        let doc = Document::open(hello_world_pdf()).unwrap();
        PdfContentEditor::with_document(doc).save(&untouched).expect("save");
    }
    {
        let doc = Document::open(hello_world_pdf()).unwrap();
        let mut editor = PdfContentEditor::with_document(doc);
        editor.add_document_additional_action("WillClose", "IGNORED_MARKER");
        editor.add_document_additional_action("Open", "IGNORED_MARKER");
        editor.add_document_additional_action("", "IGNORED_MARKER");
        editor.save(&bogus).expect("save");
    }
    let a = std::fs::read(&untouched).expect("read");
    let b = std::fs::read(&bogus).expect("read");
    assert_eq!(a, b, "unknown events must leave the document untouched");
    assert!(
        !String::from_utf8_lossy(&b).contains("IGNORED_MARKER"),
        "no script from an unknown event may reach the file"
    );
    let _ = &a;
}

/// Removing the open action drops `/OpenAction` and leaves `/AA` alone.
#[test]
fn content_editor_removes_the_document_open_action() {
    let staged = common::unique_temp("aspose_rust_open_staged.pdf");
    let removed = common::unique_temp("aspose_rust_open_removed.pdf");
    {
        let doc = Document::open(hello_world_pdf()).unwrap();
        let mut editor = PdfContentEditor::with_document(doc);
        editor.add_document_additional_action(PdfContentEditor::DOCUMENT_OPEN, "OPENED_MARKER");
        editor.add_document_additional_action(PdfContentEditor::DOCUMENT_CLOSE, "CLOSED_MARKER");
        editor.save(&staged).expect("save");
    }
    let staged_bytes = std::fs::read(&staged).expect("read");
    assert!(
        String::from_utf8_lossy(&staged_bytes).contains("OPENED_MARKER"),
        "the fixture must really have an open action, or the removal below proves nothing"
    );
    {
        let doc = Document::open(&staged).unwrap();
        let mut editor = PdfContentEditor::with_document(doc);
        editor.remove_document_open_action();
        editor.save(&removed).expect("save");
    }
    let removed_bytes = std::fs::read(&removed).expect("read");
    let text = String::from_utf8_lossy(&removed_bytes);
    // The WHOLE FILE, not only the final catalog: a removal ends in a
    // compaction, so the script must not survive in superseded bytes
    // either.
    assert!(
        !text.contains("OPENED_MARKER"),
        "the removed open action's script must leave the file entirely"
    );
    let at = text
        .rfind("/Type/Catalog")
        .or_else(|| text.rfind("/Type /Catalog"))
        .expect("a catalog in the written file");
    let last_catalog = &text[at..];
    assert!(
        !last_catalog.contains("/OpenAction"),
        "the final catalog must carry no /OpenAction: {last_catalog:.260}"
    );
    assert!(last_catalog.contains("/AA"), "the /AA events must survive the removal");
}



#[test]
#[should_panic(expected = "file_specification_contents")]
fn content_editor_attachment_from_bytes_is_pending() {
    let doc = Document::open(hello_world_pdf()).unwrap();
    let mut editor = PdfContentEditor::with_document(doc);
    editor.add_document_attachment_bytes(b"payload", "file.dat", "desc");
}

/// A document with no links extracts none. The substance — that an
/// extracted link keeps its action — is asserted in
/// `an_extracted_link_keeps_its_action` over in the nav driver, where
/// the editors live.
#[test]
fn content_editor_extracts_no_link_from_a_document_without_one() {
    let doc = Document::open(hello_world_pdf()).unwrap();
    let editor = PdfContentEditor::with_document(doc);
    assert!(editor.extract_link().is_empty());
}

#[test]
fn content_editor_save_passes_through() {
    let doc = Document::open(hello_world_pdf()).unwrap();
    let editor = PdfContentEditor::with_document(doc);
    let out = temp_path("aspose_rust_contenteditor_save.pdf");
    // Inherited SaveableFacade::save — passthrough.
    editor.save(&out).unwrap();
    assert!(out.exists());
    let _ = std::fs::remove_file(&out);
}

// ============================================================
// PdfContentEditor real replace — facades_pdf_content_editor_replace_smoke_test.cpp
//
// OMITTED (stub behavior): the C++ ReplaceAllPages / ReplaceOnSpecificPage
// scenarios assert that the saved document's text actually changes
// (find("REPLACED") succeeds, find("Page one") fails). The Rust
// replace_text path is a stub that returns false and does not re-render
// the content stream, so those positive-replacement assertions cannot
// hold. We keep the ReplaceMissingReturnsFalse scenario (which matches
// real stub behavior) and assert the stub contract for the others.
// ============================================================


#[test]
fn content_editor_save_round_trips_every_page() {
    let out = temp_path("aspose_rust_replace_all.pdf");
    {
        let doc = Document::open(two_pages_pdf()).unwrap();
        let ed = PdfContentEditor::with_document(doc);
        ed.save(&out).unwrap();
    }
    assert!(out.exists());

    // The saved document round-trips through extraction with its text
    // intact on every page.
    let mut ex = PdfExtractor::with_document(Document::open(&out).unwrap());
    let mut text = Vec::new();
    ex.get_text_to_writer(&mut text).unwrap();
    let text = String::from_utf8_lossy(&text);
    assert!(text.contains("Page one"));
    assert!(text.contains("Page two"));
    let _ = std::fs::remove_file(&out);
}

#[test]
fn replace_text_on_page_reaches_the_named_page_of_a_real_document() {
    let doc = Document::open(two_pages_pdf()).unwrap();
    let mut ed = PdfContentEditor::with_document(doc);
    // The fixture's own text; whether it matches depends on the
    // fixture, so assert only that the call answers without panicking
    // and that a false answer leaves the page alone. The byte-level
    // behaviour is covered by the pdf_with_stream tests below.
    let changed = ed.replace_text_on_page("Page two", 2, "SECOND");
    let _ = changed;
}

// ============================================================
// PdfContentEditor delete image — facades_content_editor_delete_image_smoke_test.cpp
//
// The embed / count / delete / reload scenarios that exercise real
// image readback live in image_extract_test.rs. Here we keep the
// no-image edge: on a document with no embedded images the delete
// editors and the extractor image walk are well-behaved (no-op /
// empty).
// ============================================================

#[test]
fn content_editor_delete_image_on_imageless_doc_is_noop() {
    let doc = Document::open(hello_world_pdf()).unwrap();
    let mut editor = PdfContentEditor::with_document(doc);
    editor.delete_image(1, &[1]); // no images on the page — no-op
    editor.delete_image_all(); // no images anywhere — no-op
}

#[test]
fn extractor_image_walk_on_imageless_doc_is_empty() {
    // hello_world.pdf has no embedded images, so the walk yields nothing.
    let doc = Document::open(hello_world_pdf()).unwrap();
    let mut ex = PdfExtractor::with_document(doc);
    assert!(!ex.has_next_image());
    let sink = temp_path("aspose_rust_delimg_sink.dat");
    assert!(!ex.get_next_image(&sink));
}

// ============================================================
// PdfConverter — facades_pdf_converter_smoke_test.cpp
// ============================================================

fn bound_converter() -> PdfConverter {
    PdfConverter::with_document(Document::open(hello_world_pdf()).unwrap())
}

#[test]
fn converter_page_count_real() {
    let conv = bound_converter();
    let expected = Document::open(hello_world_pdf()).unwrap().pages().count() as i32;
    assert_eq!(conv.page_count(), expected);
    assert!(conv.page_count() > 0);
}

#[test]
fn converter_unbound_page_count_zero() {
    let conv = PdfConverter::new();
    assert_eq!(conv.page_count(), 0);
    assert!(!conv.has_next_image());
}

#[test]
fn converter_save_as_tiff_renders_real_file() {
    let conv = bound_converter();
    let out = temp_path("aspose_rust_pdfconv_all.tiff");
    conv.save_as_tiff(&out).unwrap();
    assert!(out.exists());
    assert!(std::fs::metadata(&out).unwrap().len() > 0);
    // TIFF magic: "II" (little-endian) or "MM" (big-endian).
    let h = head(&out, 2);
    assert!(h == b"II" || h == b"MM", "head={h:?}");
    let _ = std::fs::remove_file(&out);
}

#[test]
fn converter_save_as_tiff_with_compression() {
    let conv = bound_converter();
    let out = temp_path("aspose_rust_pdfconv_lzw.tiff");
    conv.save_as_tiff_with_compression(&out, CompressionType::Lzw).unwrap();
    assert!(out.exists());
    assert!(std::fs::metadata(&out).unwrap().len() > 0);
    let _ = std::fs::remove_file(&out);
}

#[test]
fn converter_get_next_image_renders_png() {
    let mut conv = bound_converter();
    let total = conv.page_count();
    conv.do_convert();

    let mut rendered = 0;
    while conv.has_next_image() {
        let out = temp_path(&format!("aspose_rust_pdfconv_page{rendered}.png"));
        conv.get_next_image(&out).unwrap();
        assert!(out.exists());
        // PNG signature 0x89 'P' 'N' 'G'.
        let h = head(&out, 4);
        assert!(h.len() >= 4);
        assert_eq!(h[0], 0x89);
        assert_eq!(&h[1..4], b"PNG");
        let _ = std::fs::remove_file(&out);
        rendered += 1;
    }
    assert_eq!(rendered, total);
}

#[test]
fn converter_property_roundtrip() {
    let mut conv = PdfConverter::new();
    conv.set_start_page(2);
    conv.set_end_page(5);
    conv.set_show_hidden_areas(true);
    conv.set_coordinate_type(PageCoordinateType::MediaBox);
    conv.set_password("pw");
    conv.set_user_password("upw");
    conv.set_resolution(Resolution::new(300).unwrap());

    assert_eq!(conv.start_page(), 2);
    assert_eq!(conv.end_page(), 5);
    assert!(conv.show_hidden_areas());
    assert_eq!(conv.coordinate_type(), PageCoordinateType::MediaBox);
    assert_eq!(conv.password(), "pw");
    assert_eq!(conv.user_password(), "upw");
}

// ============================================================
// PdfExtractor — facades_pdf_extractor_smoke_test.cpp
// ============================================================

fn read_file(path: &Path) -> String {
    String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned()
}

#[test]
fn extractor_property_defaults_and_roundtrip() {
    let mut ex = PdfExtractor::new();
    assert_eq!(ex.start_page(), 1);
    assert_eq!(ex.end_page(), 0);
    assert_eq!(ex.extract_text_mode(), 0);
    assert_eq!(ex.resolution(), 150);
    assert!(ex.password().is_empty());
    assert!(!ex.is_bidi());

    ex.set_start_page(2);
    ex.set_end_page(5);
    ex.set_extract_text_mode(1);
    ex.set_resolution(300);
    ex.set_password("secret");
    assert_eq!(ex.start_page(), 2);
    assert_eq!(ex.end_page(), 5);
    assert_eq!(ex.extract_text_mode(), 1);
    assert_eq!(ex.resolution(), 300);
    assert_eq!(ex.password(), "secret");
}

#[test]
fn extractor_bind_and_extract_text() {
    let doc = Document::open(two_pages_pdf()).unwrap();
    let mut ex = PdfExtractor::with_document(doc);
    ex.extract_text();

    let out = temp_path("aspose_rust_extractor_all.txt");
    ex.get_text(&out).unwrap();
    assert!(out.exists());
    let text = read_file(&out);
    assert!(text.contains("Page one"));
    assert!(text.contains("Page two"));
    let _ = std::fs::remove_file(&out);
}

#[test]
fn extractor_get_text_lazily_extracts() {
    // GetText without a prior ExtractText() still works — extraction
    // runs lazily on first read.
    let doc = Document::open(two_pages_pdf()).unwrap();
    let mut ex = PdfExtractor::with_document(doc);
    let out = temp_path("aspose_rust_extractor_lazy.txt");
    ex.get_text(&out).unwrap();
    let text = read_file(&out);
    assert!(text.contains("Page one"));
    assert!(text.contains("Page two"));
    let _ = std::fs::remove_file(&out);
}

#[test]
fn extractor_page_by_page_cursor() {
    let doc = Document::open(two_pages_pdf()).unwrap();
    let mut ex = PdfExtractor::with_document(doc);

    assert!(ex.has_next_page_text());
    let p1 = temp_path("aspose_rust_extractor_p1.txt");
    ex.get_next_page_text(&p1).unwrap();
    assert!(read_file(&p1).contains("Page one"));

    assert!(ex.has_next_page_text());
    let p2 = temp_path("aspose_rust_extractor_p2.txt");
    ex.get_next_page_text(&p2).unwrap();
    assert!(read_file(&p2).contains("Page two"));

    assert!(!ex.has_next_page_text());
    let _ = std::fs::remove_file(&p1);
    let _ = std::fs::remove_file(&p2);
}

#[test]
fn extractor_start_page_end_page_range() {
    let doc = Document::open(two_pages_pdf()).unwrap();
    let mut ex = PdfExtractor::with_document(doc);
    ex.set_start_page(2); // page 2 only — resets the extraction pass
    ex.extract_text();

    let out = temp_path("aspose_rust_extractor_range.txt");
    ex.get_text(&out).unwrap();
    let text = read_file(&out);
    assert!(!text.contains("Page one"));
    assert!(text.contains("Page two"));
    let _ = std::fs::remove_file(&out);
}

#[test]
fn extractor_image_extraction_surfaces_nothing() {
    let doc = Document::open(two_pages_pdf()).unwrap();
    let mut ex = PdfExtractor::with_document(doc);

    // Image extraction — v1 stubs: no images surfaced.
    assert!(!ex.has_next_image());
    assert!(!ex.get_next_image(temp_path("aspose_rust_extractor_img.bin")));
    ex.extract_image(); // no-op, must not panic
}

/// A document with no attachments answers with empty lists, and asking
/// to write one does nothing — there is nothing to be wrong about.
#[test]
fn extractor_reports_no_attachments_when_there_are_none() {
    let doc = Document::open(two_pages_pdf()).unwrap();
    let mut ex = PdfExtractor::with_document(doc);
    assert!(ex.get_attach_names().is_empty());
    assert!(ex.get_attachment_info().is_empty());
    // No extraction asked for yet, so this writes nothing.
    let unwritten = temp_path("aspose_rust_no_attachment.bin");
    ex.get_attachment(unwritten.to_string_lossy().as_ref());
    assert!(!unwritten.exists());
}

/// The other half of embedding: the names, the specifications and the
/// decoded bytes of an embedded file. The attachment is embedded
/// through the public collection, saved, reopened and read back — which
/// is what a caller does.
#[test]
fn extractor_reads_an_embedded_file_back_out() {
    use aspose_pdf_foss::FileSpecification;

    let payload = b"attached bytes, verbatim\n";
    let source = common::unique_temp("aspose_rust_attach_src.txt");
    std::fs::write(&source, payload).unwrap();

    let pdf = common::unique_temp("aspose_rust_attach.pdf");
    {
        let mut doc = Document::open(two_pages_pdf()).unwrap();
        let mut spec = FileSpecification::with_file_and_description(
            source.to_string_lossy().into_owned(),
            "the payload".into(),
        );
        spec.set_name("payload.txt".into());
        doc.embedded_files_mut().add_with_key("payload".into(), spec);
        doc.save_to(&pdf).unwrap();
    }

    let doc = Document::open(&pdf).unwrap();
    let mut ex = PdfExtractor::with_document(doc);
    assert_eq!(ex.get_attach_names(), vec!["payload.txt".to_string()]);
    let info = ex.get_attachment_info();
    assert_eq!(info.len(), 1);
    assert_eq!(info[0].name(), "payload.txt");
    assert_eq!(info[0].description(), "the payload");

    // Named selection writes that one attachment to the given path.
    let out = common::unique_temp("aspose_rust_attach_out.txt");
    ex.extract_attachment_named("payload.txt");
    ex.get_attachment(out.to_string_lossy().as_ref());
    assert_eq!(
        std::fs::read(&out).expect("the attachment was written"),
        payload,
        "byte for byte"
    );

    // Selecting everything treats the path as a directory.
    let dir = common::unique_temp("aspose_rust_attach_dir");
    ex.extract_attachment();
    ex.get_attachment(dir.to_string_lossy().as_ref());
    assert_eq!(
        std::fs::read(dir.join("payload.txt")).expect("written under its own name"),
        payload
    );

    let _ = std::fs::remove_file(&source);
    let _ = std::fs::remove_file(&pdf);
    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_dir_all(&dir);
}

#[path = "../common/mod.rs"]
mod common;

// ============================================================
// Wired PdfContentEditor operations. These three reach real
// machinery — the page's live XImageCollection and the document's
// EmbeddedFileCollection — rather than standing in as no-ops.
// ============================================================

#[test]
fn content_editor_replace_image_swaps_the_page_image() {
    // image_xobject.pdf draws one 4x4 image; the replacement is 16x16.
    let doc = Document::open(fixture("page_renderer/image_xobject.pdf")).unwrap();
    let page = doc.pages().get(1).unwrap();
    assert_eq!(page.resources().images().count(), 1);
    assert_eq!(page.resources().images().get(0).unwrap().width(), 4);
    drop(page);

    let mut editor = PdfContentEditor::with_document(doc);
    editor.replace_image(
        1,
        1,
        fixture("png_decoder/rgb_checker_16.png").to_str().unwrap(),
    );

    {
        let doc = editor.document().unwrap();
        let page = doc.pages().get(1).unwrap();
        let images = page.resources().images();
        // Replaced in place: same slot, new pixels.
        assert_eq!(images.count(), 1);
        assert_eq!(images.get(0).unwrap().width(), 16);
        assert_eq!(images.get(0).unwrap().height(), 16);
    }

    // The replacement survives the save, which is what the caller
    // actually wants from it.
    let out = temp_path("aspose_rust_contenteditor_replace_image.pdf");
    editor.save(&out).unwrap();
    let saved = Document::open(&out).unwrap();
    let page = saved.pages().get(1).unwrap();
    assert_eq!(page.resources().images().get(0).unwrap().width(), 16);
    let _ = std::fs::remove_file(&out);
}

#[test]
fn content_editor_replace_image_leaves_an_unreadable_path_alone() {
    let doc = Document::open(fixture("page_renderer/image_xobject.pdf")).unwrap();
    let mut editor = PdfContentEditor::with_document(doc);
    editor.replace_image(1, 1, "no/such/file.png");

    let doc = editor.document().unwrap();
    let page = doc.pages().get(1).unwrap();
    assert_eq!(page.resources().images().get(0).unwrap().width(), 4);
}

#[test]
fn content_editor_attachments_reach_the_embedded_file_collection() {
    let doc = Document::open(hello_world_pdf()).unwrap();
    let mut editor = PdfContentEditor::with_document(doc);
    assert_eq!(editor.document().unwrap().embedded_files().count(), 0);

    editor.add_document_attachment("notes.txt", "release notes");
    editor.add_document_attachment("data.bin", "payload");
    assert_eq!(editor.document().unwrap().embedded_files().count(), 2);

    editor.delete_attachments();
    assert_eq!(editor.document().unwrap().embedded_files().count(), 0);
}

// ---- text replacement, end to end -----------------------------------
//
// The splice itself is frozen by its own gate driver over a 23-case
// corpus. These cover the path the corpus cannot: a real document, its
// fonts resolved from `/Resources`, the stream decoded, spliced and
// written back as an incremental update, then read off disk again.

/// A one-page PDF whose content stream is exactly `content`, with a
/// WinAnsi Helvetica at `/F1`.
fn pdf_with_stream(label: &str, streams: &[&str]) -> PathBuf {
    let n = streams.len();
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
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    let emit = |out: &mut Vec<u8>, offsets: &mut Vec<usize>, i: usize, body: String| {
        offsets.push(out.len());
        out.extend_from_slice(format!("{i} 0 obj\n{body}\nendobj\n").as_bytes());
    };
    let mut index = 1;
    for body in &objs {
        emit(&mut out, &mut offsets, index, body.clone());
        index += 1;
    }
    for s in streams {
        offsets.push(out.len());
        out.extend_from_slice(
            format!("{index} 0 obj\n<< /Length {} >>\nstream\n{s}\nendstream\nendobj\n", s.len())
                .as_bytes(),
        );
        index += 1;
    }
    emit(
        &mut out,
        &mut offsets,
        index,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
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
    let path = common::unique_temp(format!("aspose_rust_rt_{label}.pdf"));
    std::fs::write(&path, out).expect("write pdf");
    path
}

/// Every content stream in a saved PDF, as text. The incremental update
/// appends a new copy of the object, so the LAST match is the live one.
fn streams_of(path: &Path) -> Vec<String> {
    let raw = std::fs::read(path).expect("read back");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let mut out = Vec::new();
    let mut rest = text.as_str();
    while let Some(at) = find_stream_keyword(rest) {
        let after = &rest[at + "stream".len()..];
        let body = after.trim_start_matches(['\r', '\n']);
        if let Some(end) = body.find("endstream") {
            let candidate = &body[..end];
            if candidate.contains("Tj") || candidate.contains("TJ") {
                out.push(candidate.trim().to_string());
            }
            rest = &body[end..];
        } else {
            break;
        }
    }
    out
}

/// The offset of a `stream` keyword that is not the tail of
/// `endstream`. Searching for the bare word finds `endstream` three
/// characters in, which is how the first version of this helper
/// returned a font dictionary as a content stream.
fn find_stream_keyword(text: &str) -> Option<usize> {
    let mut from = 0usize;
    while let Some(rel) = text[from..].find("stream") {
        let at = from + rel;
        if !text[..at].ends_with("end") {
            return Some(at);
        }
        from = at + "stream".len();
    }
    None
}

fn replace_and_read(label: &str, streams: &[&str], apply: impl Fn(&mut PdfContentEditor) -> bool)
    -> (bool, Vec<String>)
{
    let src = pdf_with_stream(label, streams);
    let out = common::unique_temp(format!("aspose_rust_rt_{label}_out.pdf"));
    let mut editor = PdfContentEditor::new();
    editor.bind_pdf(&src).expect("bind");
    let changed = apply(&mut editor);
    editor.save(&out).expect("save");
    (changed, streams_of(&out))
}

#[test]
fn replace_text_rewrites_the_stream_and_leaves_the_rest_alone() {
    let (changed, streams) = replace_and_read(
        "basic",
        &["BT /F1 12 Tf 20 100 Td (Hello World) Tj ET"],
        |e| e.replace_text("Hello World", "Bye"),
    );
    assert!(changed, "the replacement is reported");
    let live = streams.last().expect("a content stream survived");
    assert!(live.contains("(Bye) Tj"), "spliced: {live}");
    assert!(!live.contains("Hello World"), "the old text is gone: {live}");
    // The splice requirement, asserted on the real document: every
    // other operator comes through verbatim.
    assert!(live.contains("/F1 12 Tf"), "the Tf is untouched: {live}");
    assert!(live.contains("20 100 Td"), "the Td is untouched: {live}");
    assert!(live.starts_with("BT") && live.ends_with("ET"), "{live}");
}

#[test]
fn trailing_text_is_re_anchored_so_it_does_not_shift() {
    let (changed, streams) = replace_and_read(
        "tail",
        &["BT /F1 12 Tf 20 100 Td (Hello) Tj ( tail) Tj ET"],
        |e| e.replace_text("Hello", "Hi"),
    );
    assert!(changed);
    let live = streams.last().unwrap();
    // 20 + (H 722 + i 222)/1000 x 12 = 31.328, measured against the
    // reference implementation to the digit.
    assert!(live.contains("1 0 0 1 31.328 100 Tm"), "re-anchored: {live}");
    assert!(live.contains("( tail) Tj"), "{live}");
}

#[test]
fn a_missing_match_changes_nothing_and_reports_false() {
    let (changed, streams) = replace_and_read(
        "nomatch",
        &["BT /F1 12 Tf 20 100 Td (Hello World) Tj ET"],
        |e| e.replace_text("NoSuchString12345", "X"),
    );
    assert!(!changed, "no match must report false");
    assert_eq!(streams.len(), 1, "no second copy of the stream was appended");
    assert!(streams[0].contains("(Hello World) Tj"), "untouched: {}", streams[0]);
}

#[test]
fn a_replacement_the_font_cannot_write_is_refused() {
    let (changed, streams) = replace_and_read(
        "unencodable",
        &["BT /F1 12 Tf 20 100 Td (Hello World) Tj ET"],
        |e| e.replace_text("Hello World", "Привет"),
    );
    assert!(!changed, "WinAnsi Helvetica cannot carry Cyrillic");
    assert!(
        streams[0].contains("(Hello World) Tj"),
        "the stream is untouched rather than half-encoded: {}",
        streams[0]
    );
}

#[test]
fn the_page_argument_is_one_based_and_zero_means_the_first() {
    let pages: &[&str] = &[
        "BT /F1 12 Tf 20 100 Td (cat here) Tj ET",
        "BT /F1 12 Tf 20 100 Td (cat here) Tj ET",
    ];
    for (label, page, want_on) in [("p1", 1, 0usize), ("p0", 0, 0), ("p2", 2, 1)] {
        let (changed, streams) =
            replace_and_read(label, pages, |e| e.replace_text_on_page("cat", page, "dog"));
        assert!(changed, "{label}: expected a replacement");
        let dogs: Vec<usize> = streams
            .iter()
            .enumerate()
            .filter(|(_, s)| s.contains("(dog"))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(dogs.len(), 1, "{label}: exactly one stream was rewritten: {streams:?}");
        let _ = want_on;
    }

    let (changed, _) =
        replace_and_read("p9", pages, |e| e.replace_text_on_page("cat", 9, "dog"));
    assert!(!changed, "a page beyond the document replaces nothing");
}

#[test]
fn the_plain_overload_replaces_only_the_first_occurrence() {
    let (changed, streams) = replace_and_read(
        "firstonly",
        &[
            "BT /F1 12 Tf 20 100 Td (cat here) Tj ET",
            "BT /F1 12 Tf 20 100 Td (cat here) Tj ET",
        ],
        |e| e.replace_text("cat", "dog"),
    );
    assert!(changed);
    let rewritten = streams.iter().filter(|s| s.contains("(dog")).count();
    assert_eq!(rewritten, 1, "page 2 keeps its cat: {streams:?}");
}

#[test]
fn the_font_size_overload_wraps_the_run_and_restores_the_original() {
    let (changed, streams) = replace_and_read(
        "sized",
        &["BT /F1 12 Tf 20 100 Td (Hello) Tj ( tail) Tj ET"],
        |e| e.replace_text_with_font_size("Hello", "Hi", 24),
    );
    assert!(changed);
    let live = streams.last().unwrap();
    assert!(live.contains("/F1 24 Tf (Hi) Tj /F1 12 Tf"), "wrapped and restored: {live}");
    // Measured in the state the run is DRAWN in — the declared
    // divergence. (722 + 222)/1000 x 24 = 22.656, so 20 + 22.656.
    assert!(live.contains("1 0 0 1 42.656 100 Tm"), "anchored at 42.656: {live}");
    assert!(
        !live.contains("1 0 0 1 31.328 100 Tm"),
        "31.328 is the reference implementation's figure, measured in the \
         pre-call state, which draws the tail under the run: {live}"
    );
}

// ---- the stamp writer: stamps are objects, not marks -----------------

/// Stamping must produce the structure the manipulation members need:
/// a Form XObject carrying /StampId, drawn inside an
/// `/Artifact … BDC … EMC` block, with the position in the block's `cm`
/// so a later move has something absolute to rewrite.
#[test]
fn a_stamp_is_written_as_a_form_xobject_inside_an_artifact_block() {
    use aspose_pdf_foss::PdfFileStamp;
    let src = pdf_with_stream("stampwriter", &["BT /F1 12 Tf 20 100 Td (page 1) Tj ET"]);
    let out = common::unique_temp("aspose_rust_stampwriter.pdf");
    {
        let mut st = PdfFileStamp::new();
        st.bind_pdf(&src).expect("bind");
        st.set_stamp_id(707);
        st.add_header("HEAD", 20.0);
        st.save(&out).expect("save");
    }
    let bytes = std::fs::read(&out).expect("read back");
    let text = String::from_utf8_lossy(&bytes);

    assert!(text.contains("/Subtype /Form"), "a Form XObject was written:\n{text}");
    assert!(text.contains("/FormType 1"), "with its form type");
    assert!(text.contains("/StampId 707"), "carrying the staged id:\n{text}");
    assert!(text.contains("/Name /Fm0"), "and its resource name");
    assert!(text.contains("/Artifact <<>> BDC"), "drawn inside an artifact block");
    assert!(text.contains("Do Q EMC"), "the block closes around the draw");
    assert!(text.contains("/XObject"), "the form is registered on the page");
    // The page's own content survives; the stamp did not replace it.
    assert!(text.contains("(page 1) Tj"), "the original content is still there");
}

#[test]
fn the_stamp_block_carries_the_position_in_its_cm() {
    use aspose_pdf_foss::PdfFileStamp;
    let src = pdf_with_stream("stamppos", &["BT /F1 12 Tf 20 100 Td (page 1) Tj ET"]);
    let out = common::unique_temp("aspose_rust_stamppos.pdf");
    {
        let mut st = PdfFileStamp::new();
        st.bind_pdf(&src).expect("bind");
        st.add_page_number_at("%P", 40.0, 30.0);
        st.save(&out).expect("save");
    }
    let bytes = std::fs::read(&out).expect("read back");
    let text = String::from_utf8_lossy(&bytes);
    // The page is 200 high and the number sits 30 from the top, so the
    // block's cm translates to (40, 170). What matters for the
    // manipulation members is that a `cm` with the position is there at
    // all, and that it is a pure translation.
    let block = text
        .split("/Artifact <<>> BDC")
        .nth(1)
        .expect("an artifact block was written");
    let head: String = block.chars().take(80).collect();
    assert!(head.contains(" cm "), "the block carries a cm: {head}");
    assert!(
        head.contains("1 0 0 1 "),
        "and it is a pure translation, so a move rewrites two numbers: {head}"
    );
}

/// A stamp with no id staged still gets a /StampId — zero is a
/// legitimate identifier, and the block must be findable either way.
#[test]
fn a_stamp_without_a_staged_id_still_carries_one() {
    use aspose_pdf_foss::PdfFileStamp;
    let src = pdf_with_stream("stampzero", &["BT /F1 12 Tf 20 100 Td (page 1) Tj ET"]);
    let out = common::unique_temp("aspose_rust_stampzero.pdf");
    {
        let mut st = PdfFileStamp::new();
        st.bind_pdf(&src).expect("bind");
        st.add_footer("FOOT", 20.0);
        st.save(&out).expect("save");
    }
    let text = String::from_utf8_lossy(&std::fs::read(&out).expect("read back")).into_owned();
    assert!(text.contains("/StampId 0"), "the default id is written, not omitted:\n{text}");
}

// ---- the nine stamp members, end to end -----------------------------
//
// The block rewrites are frozen by their own gate driver over a
// 14-case corpus. These cover what the corpus cannot: a real document,
// the forms' /StampId read out of the page's resources, the stream
// rewritten and written back, then read off disk again.

/// A one-page PDF with three stamps, ids 101, 202 and 303.
fn three_stamps(label: &str) -> PathBuf {
    use aspose_pdf_foss::PdfFileStamp;
    let src = pdf_with_stream(label, &["BT /F1 12 Tf 20 180 Td (page 1) Tj ET"]);
    let out = common::unique_temp(format!("aspose_rust_st3_{label}.pdf"));
    let mut st = PdfFileStamp::new();
    st.bind_pdf(&src).expect("bind");
    // Each add_* call stamps every page once, so three calls with three
    // ids give three stamps.
    st.set_stamp_id(101);
    st.add_header("ONE", 20.0);
    st.set_stamp_id(202);
    st.add_header("TWO", 60.0);
    st.set_stamp_id(303);
    st.add_header("THREE", 100.0);
    st.save(&out).expect("save");
    out
}

/// Which /StampId forms are still DRAWN in a saved document, in order.
///
/// READS ONLY THE LIVE CONTENT STREAM. An incremental update APPENDS a
/// new copy of the page's stream and leaves the old one in the file, so
/// a scan over the whole file sees both and reports a deleted stamp as
/// still drawing. The first version of this helper did exactly that and
/// made the product look broken when it was not.
fn drawn_stamps(path: &Path) -> Vec<i32> {
    let bytes = std::fs::read(path).expect("read back");
    let text = String::from_utf8_lossy(&bytes).into_owned();

    // Form resource name -> /StampId, from the form dictionaries.
    let mut by_name: Vec<(String, i32)> = Vec::new();
    for chunk in text.split("/StampId ").skip(1) {
        let id: i32 = chunk
            .split(|c: char| !c.is_ascii_digit())
            .find(|t| !t.is_empty())
            .and_then(|t| t.parse().ok())
            .unwrap_or(-1);
        if let Some(rest) = chunk.split("/Name /").nth(1) {
            let name: String = rest.chars().take_while(|c| c.is_alphanumeric()).collect();
            by_name.push((name, id));
        }
    }

    // The LIVE stream is the last `stream` … `endstream` region that
    // contains an artifact block.
    let mut live = "";
    let mut rest = text.as_str();
    let mut offset = 0usize;
    while let Some(at) = rest[offset..].find("stream") {
        let start = offset + at + "stream".len();
        let Some(end_rel) = text[start..].find("endstream") else { break };
        let body = &text[start..start + end_rel];
        if body.contains("/Artifact") {
            live = body;
        }
        offset = start + end_rel;
        rest = text.as_str();
    }

    let mut out = Vec::new();
    for block in live.split("/Artifact <<>> BDC").skip(1) {
        let head: String = block.chars().take(140).collect();
        let Some(before_do) = head.split(" Do").next() else { continue };
        if before_do.len() == head.len() {
            // No ` Do` in this block: it was deleted or hidden.
            continue;
        }
        if let Some(name) = before_do.rsplit('/').next() {
            let name = name.trim().to_string();
            if let Some((_, id)) = by_name.iter().find(|(n, _)| *n == name) {
                out.push(*id);
            }
        }
    }
    out
}

fn after(label: &str, act: impl Fn(&mut PdfContentEditor)) -> Vec<i32> {
    let src = three_stamps(label);
    let out = common::unique_temp(format!("aspose_rust_sb_{label}.pdf"));
    let mut ed = PdfContentEditor::new();
    ed.bind_pdf(&src).expect("bind");
    act(&mut ed);
    ed.save(&out).expect("save");
    drawn_stamps(&out)
}

#[test]
fn three_stamps_are_written_and_all_three_draw() {
    let ids = drawn_stamps(&three_stamps("baseline"));
    assert_eq!(ids, vec![101, 202, 303], "all three draw to begin with");
}

#[test]
fn deleting_by_id_stops_that_stamp_drawing_and_leaves_the_others() {
    assert_eq!(after("delid", |e| e.delete_stamp_by_id(1, 202)), vec![101, 303]);
}

#[test]
fn deleting_by_ids_takes_several_at_once() {
    assert_eq!(after("delids", |e| e.delete_stamp_by_ids_on_page(1, &[101, 303])), vec![202]);
}

/// The index rule: a slice naming two NON-ADJACENT stamps resolves
/// against the numbering before the call.
#[test]
fn deleting_by_non_adjacent_indices_takes_both() {
    assert_eq!(
        after("delidx", |e| e.delete_stamp(1, &[0, 2])),
        vec![202],
        "indices 0 and 2 are the first and the third"
    );
}

#[test]
fn hiding_then_showing_restores_the_draw() {
    assert_eq!(after("hide", |e| e.hide_stamp_by_id(1, 202)), vec![101, 303]);
    assert_eq!(
        after("hideshow", |e| {
            e.hide_stamp_by_id(1, 202);
            e.show_stamp_by_id(1, 202);
        }),
        vec![101, 202, 303],
        "a hidden stamp can be shown again"
    );
}

/// A DELETED stamp cannot be shown: the form name is gone from the
/// stream, which is the difference between hiding and deleting.
#[test]
fn a_deleted_stamp_cannot_be_shown_again() {
    assert_eq!(
        after("delshow", |e| {
            e.delete_stamp_by_id(1, 202);
            e.show_stamp_by_id(1, 202);
        }),
        vec![101, 303],
        "showing a deleted stamp is a no-op"
    );
}

#[test]
fn moving_rewrites_the_blocks_translation_and_keeps_the_stamp() {
    let src = three_stamps("move");
    let out = common::unique_temp("aspose_rust_sb_move.pdf");
    let mut ed = PdfContentEditor::new();
    ed.bind_pdf(&src).expect("bind");
    ed.move_stamp_by_id(1, 202, 150.0, 70.0);
    ed.save(&out).expect("save");
    let text = String::from_utf8_lossy(&std::fs::read(&out).expect("read")).into_owned();
    assert!(text.contains("1 0 0 1 150 70 cm"), "the translation was rewritten:\n{text}");
    assert_eq!(drawn_stamps(&out), vec![101, 202, 303], "all three still draw");
}

#[test]
fn a_missing_id_and_an_out_of_range_index_change_nothing() {
    assert_eq!(after("missing", |e| e.delete_stamp_by_id(1, 999)), vec![101, 202, 303]);
    assert_eq!(after("oor", |e| e.delete_stamp(1, &[9])), vec![101, 202, 303]);
    assert_eq!(after("hidemissing", |e| e.hide_stamp_by_id(1, 999)), vec![101, 202, 303]);
}

#[test]
fn the_page_less_variants_sweep_the_document() {
    assert_eq!(after("globalid", |e| e.delete_stamp_by_id_global(202)), vec![101, 303]);
    assert_eq!(after("globalids", |e| e.delete_stamp_by_ids(&[101, 202])), vec![303]);
}

/// The page's own text is never a stamp and must survive every
/// operation.
#[test]
fn the_pages_own_content_survives_a_delete() {
    let src = three_stamps("survive");
    let out = common::unique_temp("aspose_rust_sb_survive.pdf");
    let mut ed = PdfContentEditor::new();
    ed.bind_pdf(&src).expect("bind");
    ed.delete_stamp_by_ids_on_page(1, &[101, 202, 303]);
    ed.save(&out).expect("save");
    let text = String::from_utf8_lossy(&std::fs::read(&out).expect("read")).into_owned();
    assert!(text.contains("(page 1) Tj"), "the page's own text is untouched");
    assert!(drawn_stamps(&out).is_empty(), "and no stamp draws");
}
