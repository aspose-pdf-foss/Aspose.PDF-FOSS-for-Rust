// Hand-authored gate driver — parse_serialize_roundtrip gate.
// Primitive: bookmark_export
// Freeze gate: for each `tests/fixtures/bookmark_export/*.pdf` fixture
// X, asserts the XML export equals X.xml and the HTML export equals
// X.html, byte for byte.
//
// Like the xfdf driver this one goes through the PUBLIC crate instead
// of mounting the primitive with `#[path]`. The serialiser takes a
// tree, and obtaining that tree from a PDF is `outline_io`'s job plus
// the action mapping in the facade; mounting bookmark_export.rs alone
// would mean reimplementing both inside the test, freezing them rather
// than the primitive. Driving the real facade freezes the primitive
// and its composition together.
//
// No normalisation at all here, unlike the xfdf driver: the XML export
// takes no path, and the HTML export's two environment-dependent
// inputs are both file names the driver controls. It writes into a
// fresh temp directory under the fixture's own base name, so
// `page_title` is the base name and every link is `<base>.pdf#page=N`
// exactly as the sidecars record.
//
// The comparison is raw bytes. The XML must be pure ASCII with no
// byte-order mark and the HTML must open with one, and neither
// property survives a parse-and-compare.

use aspose_pdf_foss::{IFacade, PdfBookmarkEditor};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn corpus_dir() -> PathBuf {
    if let Ok(env_dir) = std::env::var("SPECDEV_CORPUS_DIR") {
        if !env_dir.is_empty() {
            return PathBuf::from(env_dir);
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("bookmark_export")
}

/// A fresh directory, so an output can carry the fixture's own base
/// name — which the HTML's `<title>` is taken from.
fn temp_dir(label: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("bmexp_{}_{}_{}", std::process::id(), n, label));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn compare(produced: &[u8], expected_path: &Path, label: &str) {
    let expected = fs::read(expected_path)
        .unwrap_or_else(|e| panic!("read {}: {e}", expected_path.display()));
    if produced == expected.as_slice() {
        return;
    }
    let at = produced
        .iter()
        .zip(&expected)
        .position(|(a, b)| a != b)
        .unwrap_or(produced.len().min(expected.len()));
    let window = |b: &[u8]| {
        let from = at.saturating_sub(40);
        let to = (at + 40).min(b.len());
        String::from_utf8_lossy(&b[from..to]).into_owned()
    };
    panic!(
        "{label}: differs from {}\n  first difference at byte {at} \
         (produced {} bytes, expected {} bytes)\n  produced: ...{}...\n  expected: ...{}...",
        expected_path.display(),
        produced.len(),
        expected.len(),
        window(produced),
        window(&expected),
    );
}

fn fixtures(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .expect("read corpus dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "pdf"))
        .collect();
    v.sort();
    v
}

#[test]
fn xml_export_matches_the_whole_corpus() {
    let dir = corpus_dir();
    assert!(
        dir.is_dir(),
        "corpus dir not found: {} (set SPECDEV_CORPUS_DIR or vendor \
         tests/fixtures/bookmark_export/)",
        dir.display()
    );
    let pdfs = fixtures(&dir);
    assert!(!pdfs.is_empty(), "corpus is empty: {}", dir.display());

    for pdf in &pdfs {
        let stem = pdf.file_stem().unwrap().to_string_lossy().into_owned();
        let out = temp_dir(&stem).join(format!("{stem}.xml"));
        let mut editor = PdfBookmarkEditor::new();
        editor.bind_pdf(pdf).unwrap_or_else(|e| panic!("bind {}: {e:?}", pdf.display()));
        editor
            .export_bookmarks_to_xml(&out)
            .unwrap_or_else(|e| panic!("export xml for {stem}: {e:?}"));
        let produced = fs::read(&out).expect("read produced xml");
        assert!(
            produced.iter().all(|b| *b < 0x80),
            "{stem}.xml must be pure ASCII — the declared ISO8859-1 carries nothing above it"
        );
        assert!(
            !produced.starts_with(&[0xEF, 0xBB, 0xBF]),
            "{stem}.xml must have no byte-order mark"
        );
        compare(&produced, &dir.join(format!("{stem}.xml")), &stem);
    }
}

#[test]
fn html_export_matches_the_whole_corpus() {
    let dir = corpus_dir();
    let pdfs = fixtures(&dir);
    assert!(!pdfs.is_empty(), "corpus is empty: {}", dir.display());

    for pdf in &pdfs {
        let stem = pdf.file_stem().unwrap().to_string_lossy().into_owned();
        // The output's own name feeds <title>, so it must be the
        // fixture's base name; a unique directory keeps the runs apart.
        let out = temp_dir(&stem).join(format!("{stem}.html"));
        let editor = PdfBookmarkEditor::new();
        editor
            .export_bookmarks_to_html(pdf, &out)
            .unwrap_or_else(|e| panic!("export html for {stem}: {e:?}"));
        let produced = fs::read(&out).expect("read produced html");
        assert!(
            produced.starts_with(&[0xEF, 0xBB, 0xBF]),
            "{stem}.html must open with a UTF-8 byte-order mark"
        );
        compare(&produced, &dir.join(format!("{stem}.html")), &stem);
    }
}

/// The obsolete member derives its own output name and ignores its
/// second argument. Both are asserted, which is why the PDF is copied
/// into a temp directory first — the derived name lands beside the
/// PDF, and writing it beside the fixture would pollute the corpus.
#[test]
#[allow(deprecated)]
fn the_obsolete_member_derives_its_name_and_ignores_the_css_argument() {
    let dir = corpus_dir();
    let work = temp_dir("legacy");
    let pdf = work.join("deep.pdf");
    fs::copy(dir.join("deep.pdf"), &pdf).expect("copy fixture");

    let css = temp_dir("legacy_css").join("styles.css");
    let editor = PdfBookmarkEditor::new();
    editor.extract_bookmarks_to_html(&pdf, &css).expect("extract");

    assert!(!css.exists(), "no stylesheet is produced — the css argument does nothing");
    let derived = work.join("deep-index.html");
    assert!(
        derived.is_file(),
        "the output is written beside the PDF as <stem>-index.html, not at the css path"
    );

    // Identical to the ordinary export but for <title>, which comes
    // from the OUTPUT name — so the derived name shows through.
    let expected = fs::read_to_string(dir.join("deep.html"))
        .expect("read sidecar")
        .replace("<title>deep</title>", "<title>deep-index</title>");
    let produced = fs::read_to_string(&derived).expect("read derived html");
    assert_eq!(produced, expected, "derived export differs only in <title>");
}

#[test]
fn an_unbound_editor_cannot_export_xml() {
    let editor = PdfBookmarkEditor::new();
    let out = temp_dir("unbound").join("x.xml");
    assert!(editor.export_bookmarks_to_xml(&out).is_err());
    assert!(!out.exists(), "nothing is written when no document is bound");
}

#[test]
fn an_empty_document_still_exports_both_forms() {
    let dir = corpus_dir();
    let stem = "empty";
    let out_xml = temp_dir(stem).join(format!("{stem}.xml"));
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(dir.join("empty.pdf")).expect("bind");
    editor.export_bookmarks_to_xml(&out_xml).expect("export xml");
    let xml = fs::read_to_string(&out_xml).expect("read");
    assert!(
        xml.contains("<Bookmark>\n  <Title />\n</Bookmark>"),
        "an empty document emits one placeholder <Title />, not an empty root: {xml}"
    );

    let out_html = temp_dir(stem).join(format!("{stem}.html"));
    PdfBookmarkEditor::new()
        .export_bookmarks_to_html(dir.join("empty.pdf"), &out_html)
        .expect("export html");
    let html = fs::read_to_string(&out_html).expect("read");
    assert!(html.contains("<body>This document has no bookmarks.</body>"), "{html}");
}
