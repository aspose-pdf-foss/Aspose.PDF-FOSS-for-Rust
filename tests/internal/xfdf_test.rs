// Hand-authored gate driver — parse_serialize_roundtrip gate.
// Primitive: xfdf
// Freeze gate: for each `tests/fixtures/xfdf/*.pdf` fixture X with
// sidecar X.canonical, asserts the XFDF export equals X.canonical
// byte-for-byte, plus the argument variants named
// X.<variant>.canonical.
//
// Unlike the other foundation drivers this one goes through the PUBLIC
// crate instead of mounting the primitive with `#[path]`. The
// serialiser's input is the annotation model's merged dictionary
// snapshot, so mounting `xfdf.rs` alone would mean reimplementing the
// `/Annots` walk, the page tree and the entry merge inside the test —
// three things the driver would then be freezing instead of the
// primitive. Driving the real facade freezes the primitive and its
// composition together, which is strictly more than the gate asks for.
//
// The one normalisation: `f/@href` is the absolute path of the bound
// file, so it differs on every machine. The fixtures carry the base
// name and the driver rewrites the produced href to match before
// comparing. Nothing else is touched — the comparison is raw bytes,
// which is what the escaping rules require (a literal tab inside an
// attribute does not survive an XML reader's attribute-value
// normalisation, so no parse-and-compare would see it).

use aspose_pdf_foss::{AnnotationType, IFacade, PdfAnnotationEditor};
use std::fs;
use std::path::{Path, PathBuf};

fn corpus_dir() -> PathBuf {
    if let Ok(env_dir) = std::env::var("SPECDEV_CORPUS_DIR") {
        if !env_dir.is_empty() {
            return PathBuf::from(env_dir);
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("xfdf")
}

/// Replace the `f/@href` value with `base`, so the comparison does not
/// depend on where the corpus is checked out.
fn normalise_href(bytes: &[u8], base: &str) -> Vec<u8> {
    let text = String::from_utf8(bytes.to_vec()).expect("export is UTF-8");
    let Some(start) = text.find("<f href=\"") else {
        return bytes.to_vec();
    };
    let value_at = start + "<f href=\"".len();
    let Some(end_offset) = text[value_at..].find('"') else {
        return bytes.to_vec();
    };
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..value_at]);
    out.push_str(base);
    out.push_str(&text[value_at + end_offset..]);
    out.into_bytes()
}

fn bind(pdf: &Path) -> PdfAnnotationEditor {
    let mut editor = PdfAnnotationEditor::new();
    editor.bind_pdf(pdf).unwrap_or_else(|e| panic!("bind {}: {e:?}", pdf.display()));
    editor
}

fn compare(produced: Vec<u8>, sidecar: &Path, base: &str, label: &str) {
    let expected = fs::read(sidecar)
        .unwrap_or_else(|e| panic!("read {}: {e}", sidecar.display()));
    let got = normalise_href(&produced, base);
    if got == expected {
        return;
    }
    // Name the first divergence rather than dumping two blobs.
    let at = got.iter().zip(&expected).position(|(a, b)| a != b).unwrap_or(got.len().min(expected.len()));
    let window = |b: &[u8]| {
        let from = at.saturating_sub(40);
        let to = (at + 40).min(b.len());
        String::from_utf8_lossy(&b[from..to]).into_owned()
    };
    panic!(
        "{label}: XFDF differs from {}\n  first difference at byte {at} \
         (produced {} bytes, expected {} bytes)\n  produced: ...{}...\n  expected: ...{}...",
        sidecar.display(),
        got.len(),
        expected.len(),
        window(&got),
        window(&expected),
    );
}

#[test]
fn export_matches_the_whole_corpus() {
    let dir = corpus_dir();
    assert!(
        dir.is_dir(),
        "corpus dir not found: {} (set SPECDEV_CORPUS_DIR or vendor tests/fixtures/xfdf/)",
        dir.display()
    );

    let mut pdfs: Vec<PathBuf> = fs::read_dir(&dir)
        .expect("read corpus dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "pdf"))
        .collect();
    pdfs.sort();
    assert!(!pdfs.is_empty(), "corpus is empty: {}", dir.display());

    for pdf in &pdfs {
        let base = pdf.file_name().unwrap().to_string_lossy().into_owned();
        let stem = pdf.file_stem().unwrap().to_string_lossy().into_owned();
        let editor = bind(pdf);
        let mut produced: Vec<u8> = Vec::new();
        editor.export_annotations_to_xfdf(&mut produced);
        compare(produced, &dir.join(format!("{stem}.canonical")), &base, &stem);
    }
}

#[test]
fn page_range_and_type_filter_variants_match() {
    let dir = corpus_dir();
    let pdf = dir.join("three_pages.pdf");
    assert!(pdf.is_file(), "missing {}", pdf.display());
    let base = "three_pages.pdf";

    // The range is HONOURED here, unlike in the canonical
    // implementation, which ignores its own from/to arguments and
    // returns the whole document (xfdf.yaml, trap 1).
    for (variant, from, to) in
        [("pages2-2", 2, 2), ("pages1-2", 1, 2), ("pages0-99", 0, 99), ("pages3-1", 3, 1)]
    {
        let editor = bind(&pdf);
        let mut produced: Vec<u8> = Vec::new();
        editor.export_annotations_xfdf(&mut produced, from, to, &["Square"]);
        compare(produced, &dir.join(format!("three_pages.{variant}.canonical")), base, variant);
    }

    // An empty type list exports NOTHING; it is not a shorthand for
    // "every type" (trap 3).
    let editor = bind(&pdf);
    let mut produced: Vec<u8> = Vec::new();
    editor.export_annotations_xfdf(&mut produced, 1, 3, &[]);
    compare(produced, &dir.join("three_pages.types-none.canonical"), base, "types-none");

    let editor = bind(&pdf);
    let mut produced: Vec<u8> = Vec::new();
    editor.export_annotations_xfdf(&mut produced, 1, 3, &["Square"]);
    compare(produced, &dir.join("three_pages.types-square.canonical"), base, "types-square");
}

#[test]
fn an_unknown_type_name_writes_nothing() {
    let dir = corpus_dir();
    let editor = bind(&dir.join("three_pages.pdf"));
    let mut produced: Vec<u8> = Vec::new();
    editor.export_annotations_xfdf(&mut produced, 1, 3, &["NoSuchType"]);
    assert!(
        produced.is_empty(),
        "an unknown type name must write nothing, not a partial document"
    );
}

#[test]
fn an_unbound_editor_writes_nothing() {
    let editor = PdfAnnotationEditor::new();
    let mut produced: Vec<u8> = Vec::new();
    editor.export_annotations_to_xfdf(&mut produced);
    assert!(produced.is_empty(), "an unbound editor must write nothing");
}

/// The typed overload maps every `AnnotationType` to a `/Subtype`
/// name, and the serialiser rejects a name it does not know. A variant
/// whose subtype were missing from that list would make the typed
/// export write NOTHING — silently, because the methods return `()`.
/// So every variant is passed through and the export must still
/// produce a document.
#[test]
fn every_annotation_type_is_a_name_the_serialiser_knows() {
    let dir = corpus_dir();
    let pdf = dir.join("all_elements.pdf");
    assert!(pdf.is_file(), "missing {}", pdf.display());

    const EVERY: [AnnotationType; 33] = [
        AnnotationType::Text,
        AnnotationType::Circle,
        AnnotationType::Polygon,
        AnnotationType::PolyLine,
        AnnotationType::Line,
        AnnotationType::Square,
        AnnotationType::FreeText,
        AnnotationType::Highlight,
        AnnotationType::Underline,
        AnnotationType::Squiggly,
        AnnotationType::StrikeOut,
        AnnotationType::Caret,
        AnnotationType::Ink,
        AnnotationType::Link,
        AnnotationType::Popup,
        AnnotationType::FileAttachment,
        AnnotationType::Sound,
        AnnotationType::Movie,
        AnnotationType::Screen,
        AnnotationType::Widget,
        AnnotationType::Watermark,
        AnnotationType::TrapNet,
        AnnotationType::PrinterMark,
        AnnotationType::Redaction,
        AnnotationType::Stamp,
        AnnotationType::RichMedia,
        AnnotationType::Unknown,
        AnnotationType::PDF3D,
        AnnotationType::ColorBar,
        AnnotationType::TrimMark,
        AnnotationType::BleedMark,
        AnnotationType::RegistrationMark,
        AnnotationType::PageInformation,
    ];

    for one in EVERY {
        let editor = bind(&pdf);
        let mut produced: Vec<u8> = Vec::new();
        editor.export_annotations_xfdf_with_types(&mut produced, 1, 1, &[one]);
        assert!(
            !produced.is_empty(),
            "{one:?} produced no output at all — its /Subtype name is missing from \
             the serialiser's known-subtype list, so the filter was rejected"
        );
    }

    // And the whole set at once still exports the mapped elements.
    let editor = bind(&pdf);
    let mut produced: Vec<u8> = Vec::new();
    editor.export_annotations_xfdf_with_types(&mut produced, 1, 1, &EVERY);
    let text = String::from_utf8(produced).expect("UTF-8");
    assert!(text.contains("<square"), "the full type set must still export a square");
    assert!(!text.contains("<link"), "Link has no XFDF element even when asked for");
}
