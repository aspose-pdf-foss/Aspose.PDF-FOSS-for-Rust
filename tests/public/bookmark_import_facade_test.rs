// Hand-authored gate driver — the FACADE half of the
// `bookmark_import` gate.
//
// The primitive's own gate lives in-crate, where it can see the tree
// the parser returns. Two rules from the anchor are not the parser's,
// though, and this file owns them:
//
//   * TRAP 3's REFUSAL. A `Page` past the end of the document is
//     refused, and the check needs a document — the parser has none.
//     The corpus case is `page_past_end.xml`, whose sidecar says
//     `!refused page_out_of_range`; the in-crate gate asserts the
//     parser ACCEPTS it, so if this file did not refuse it, the case
//     would be green on both sides while nothing refused anything.
//
//   * TRAP 6. An import ADDS to the document's outline rather than
//     replacing it.
//
// Both read the same corpus the primitive's gate reads, so no fixture
// is driven from one side only.

use aspose_pdf_foss::{Document, IFacade, ISaveableFacade, OutlineItemCollection, PdfBookmarkEditor};
use std::path::{Path, PathBuf};

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bookmark_import")
}

fn temp(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bmimp_{}_{label}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// A two-page document, which is what the in-crate gate's
/// `page_out_of_range` assertion is calibrated against.
fn two_pages(label: &str) -> PathBuf {
    let doc = Document::new();
    doc.pages().add();
    doc.pages().add();
    assert_eq!(doc.pages().count(), 2);
    let path = temp(label).join("two_pages.pdf");
    doc.save_to(&path).expect("save base document");
    path
}

#[test]
fn a_page_past_the_end_is_refused_and_changes_nothing() {
    let base = two_pages("past_end");
    let case = corpus().join("page_past_end.xml");
    assert!(case.exists(), "the corpus case is missing: {}", case.display());

    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(&base).expect("bind");
    let before = editor.extract_bookmarks().count();

    let result = editor.import_bookmarks_with_xml(&case);
    assert!(result.is_err(), "a page past the end must be refused");
    let message = format!("{}", result.unwrap_err());
    assert!(
        message.contains('9') && message.contains('2'),
        "the refusal should name the page and the document's size, said {message:?}"
    );

    // The check runs BEFORE anything is added, so a refused import
    // leaves the outline exactly as it was rather than half done.
    assert_eq!(
        editor.extract_bookmarks().count(),
        before,
        "a refused import must not have added anything"
    );
}

#[test]
fn a_page_inside_the_document_is_accepted() {
    let base = two_pages("inside");
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(&base).expect("bind");
    editor
        .import_bookmarks_with_xml(corpus().join("writer_output.xml"))
        .expect("pages 1 and 2 are both inside a two-page document");
}

#[test]
fn import_adds_to_the_existing_outline_rather_than_replacing_it() {
    // A document that already HAS a bookmark.
    let base = two_pages("appends");
    let staged = temp("appends").join("with_one.pdf");
    {
        let doc = Document::open(&base).expect("open");
        let item = OutlineItemCollection::new(doc.outlines());
        item.set_title("Existing".to_string());
        doc.outlines().add(&item);
        doc.save_to(&staged).expect("save with a bookmark");
    }

    let doc = Document::open(&staged).expect("reopen");
    let existing = doc.outlines().count();
    assert!(existing >= 1, "the base document should carry a bookmark");
    drop(doc);

    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(&staged).expect("bind");
    editor
        .import_bookmarks_with_xml(corpus().join("writer_output.xml"))
        .expect("import");

    let out = temp("appends").join("after.pdf");
    editor.save(&out).expect("save");

    let after = Document::open(&out).expect("open result");
    assert_eq!(
        after.outlines().count(),
        existing + 2,
        "the document's own bookmark must survive and the two imported ones be added"
    );
}

#[test]
fn malformed_xml_is_refused_at_the_facade_too() {
    let base = two_pages("malformed");
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(&base).expect("bind");
    assert!(editor
        .import_bookmarks_with_xml(corpus().join("malformed_unclosed.xml"))
        .is_err());
}

#[test]
fn an_unbound_facade_refuses() {
    let mut editor = PdfBookmarkEditor::new();
    assert!(editor
        .import_bookmarks_with_xml(corpus().join("writer_output.xml"))
        .is_err());
}

/// The empty-document round trip, through the real facade: export a
/// document with no bookmarks and import the result, and the document
/// still has none.
///
/// This is the composition the canonical leaves open — its writer
/// emits a placeholder and its reader imports it as a nameless
/// bookmark — and the one this track closes deliberately.
#[test]
fn the_empty_round_trip_closes_through_the_facade() {
    let base = two_pages("empty_rt");
    let xml = temp("empty_rt").join("exported.xml");

    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(&base).expect("bind");
    assert_eq!(editor.extract_bookmarks().count(), 0);
    editor.export_bookmarks_to_xml(&xml).expect("export");

    let emitted = std::fs::read(&xml).expect("read export");
    assert!(
        String::from_utf8_lossy(&emitted).contains("<Title"),
        "the writer emits the placeholder, which is what makes this a real test"
    );

    let mut back = PdfBookmarkEditor::new();
    back.bind_pdf(&base).expect("bind");
    back.import_bookmarks_with_xml(&xml).expect("import the placeholder");
    let out = temp("empty_rt").join("after.pdf");
    back.save(&out).expect("save");

    let doc = Document::open(&out).expect("open");
    assert_eq!(
        doc.outlines().count(),
        0,
        "importing the empty-document placeholder must add no bookmark"
    );
}

/// A URI bookmark imports WHOLE, and the assertion is on the SAVED
/// BYTES.
///
/// This test exists because the rustdoc first claimed the facade could
/// not surface a URI — that the outline item carried a destination
/// rather than an action. `GoToURIAction` was there all along. A test
/// that only checked the parsed tree would have agreed with the wrong
/// claim, because the tree was always right; only looking at what
/// reaches the file settles where the value ended up.
#[test]
fn an_imported_uri_reaches_the_saved_bytes() {
    let base = two_pages("uri");
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(&base).expect("bind");
    editor
        .import_bookmarks_with_xml(corpus().join("uri_action.xml"))
        .expect("a URI destination is read on this track, unlike the canonical");

    let out = temp("uri").join("after.pdf");
    editor.save(&out).expect("save");

    let bytes = std::fs::read(&out).expect("read the saved document");
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.contains("example.org"),
        "the imported URI must reach the file, not stop in the tree"
    );
    assert!(
        text.contains("/URI"),
        "and it must land in a /URI entry, not in some other key"
    );

    // And it reads back out through the export path, which is the
    // round trip closing on a case the canonical refuses outright.
    let xml = temp("uri").join("again.xml");
    let back = PdfBookmarkEditor::with_document(Document::open(&out).expect("open"));
    back.export_bookmarks_to_xml(&xml).expect("re-export");
    let emitted = std::fs::read_to_string(&xml).expect("read re-export");
    assert!(
        emitted.contains("Action=\"URI\"") && emitted.contains("example.org"),
        "the re-export should carry the URI action: {emitted}"
    );
}

/// Anchor `bookmark_export` trap 9, measured on the canonical: `Page`
/// carries the destination's operands and `Color` is there only when
/// the item has a `/C`. Read with the import, that closes the round
/// trip — an XYZ bookmark keeps its point, a coloured one its colour —
/// and a rewrite of the outline keeps `/C` on the items it re-emits.
#[test]
fn an_outline_round_trips_through_xml_with_its_points_and_colours() {
    use aspose_pdf_foss::Bookmark;
    let dir = temp("operands");
    let base = dir.join("three.pdf");
    let doc = Document::new();
    for _ in 0..3 {
        doc.pages().add();
    }
    doc.save_to(&base).unwrap();

    // An XYZ and a FitH bookmark, neither with a colour.
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(&base).unwrap();
    let mut point = Bookmark::new();
    point.set_title("point");
    point.set_page_number(3);
    point.set_page_display("XYZ");
    point.set_page_display_left(72);
    point.set_page_display_top(420);
    editor.create_bookmarks_from(point);
    editor.create_bookmark_of_page("top", 2);
    let made = dir.join("made.pdf");
    editor.save(&made).unwrap();
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(&made).unwrap();
    let xml_path = dir.join("made.xml");
    editor.export_bookmarks_to_xml(&xml_path).unwrap();
    let xml = std::fs::read_to_string(&xml_path).unwrap();
    assert!(xml.contains(r#"Page="3 XYZ 72 420 0""#), "{xml}");
    assert!(xml.contains(r#"Page="2 FitH 792""#), "{xml}");
    assert!(!xml.contains("Color="), "no /C, no Color: {xml}");

    // Coloured, then imported into the bare document: the point and the
    // colour both arrive, and export again unchanged.
    let coloured = xml.replacen(r#"<Title Page="3"#, r#"<Title Color="1 0 0" Page="3"#, 1);
    std::fs::write(&xml_path, &coloured).unwrap();
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(&base).unwrap();
    editor.import_bookmarks_with_xml(&xml_path).unwrap();
    let imported = dir.join("imported.pdf");
    editor.save(&imported).unwrap();
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(&imported).unwrap();
    let point = editor.extract_bookmarks_named("point");
    let point = point.get(0).expect("imported");
    assert_eq!((point.page_display(), point.page_display_left(), point.page_display_top()), ("XYZ", 72, 420));
    let again = dir.join("again.xml");
    editor.export_bookmarks_to_xml(&again).unwrap();
    assert_eq!(std::fs::read_to_string(&again).unwrap(), coloured, "export → import → export");

    // A rename rewrites the whole outline; the colour stays.
    editor.modify_bookmarks("top", "top of page 2");
    let renamed = dir.join("renamed.pdf");
    editor.save(&renamed).unwrap();
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(&renamed).unwrap();
    let last = dir.join("renamed.xml");
    editor.export_bookmarks_to_xml(&last).unwrap();
    let last = std::fs::read_to_string(&last).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(last.contains(r#"<Title Color="1 0 0" Page="3 XYZ 72 420 0""#), "{last}");
    assert!(last.contains(">top of page 2<"), "{last}");
}
