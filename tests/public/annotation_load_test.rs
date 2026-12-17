//! A loaded annotation reports what its dictionary says — the
//! `annotation_io` anchor.
//!
//! The model read a page's annotations with their rectangle, /Contents
//! and /NM, and carried every other entry verbatim: nothing was lost on
//! save, but colour, date, flags, border, appearance state and page all
//! reported their defaults. The fixture
//! (`fixtures/annotation_load/generate.py`) is the one measured on the
//! canonical.

#[path = "../common/mod.rs"]
mod common;

use aspose_pdf_foss::*;
use std::path::PathBuf;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/annotation_load/annots.pdf")
}

/// Anchor assertion `a_loaded_annotation_reports_what_the_file_says` (T1).
#[test]
fn a_loaded_annotation_reports_what_the_file_says() {
    let doc = Document::open(fixture()).unwrap();
    let page = doc.pages().get(1).unwrap();
    let annotations = page.annotations();
    assert_eq!(annotations.count(), 3);

    let text = annotations.get(0).unwrap();
    assert_eq!(text.color(), Color::from_rgb(1.0, 0.0, 0.0));
    assert_eq!(text.modified(), DateTime::new(2024, 1, 2, 3, 4, 5));
    assert_eq!(text.flags(), AnnotationFlags::Print);
    assert_eq!(text.border().width(), 2, "from /Border");
    assert_eq!(text.page_index(), 1);
    drop(text);

    let square = annotations.get(1).unwrap();
    assert_eq!(square.color(), Color::from_rgb(0.0, 0.0, 1.0));
    assert_eq!(square.modified(), DateTime::new(2023, 12, 31, 23, 59, 59));
    assert_eq!(square.border().width(), 3, "from /BS /W");
    assert_eq!(square.page_index(), 1);
    // /F 6 is Hidden and Print: one flag cannot say it (declared, T3).
    assert_eq!(square.flags(), AnnotationFlags::Default);
    drop(square);

    let widget = annotations.get(2).unwrap();
    assert_eq!(widget.active_state(), "Off");
    assert_eq!(widget.border().width(), 1, "the default border");
    assert_eq!(widget.page_index(), 1);
}

/// Anchor assertion `an_unchanged_annotation_keeps_its_entries` (T2, T3).
/// Reporting the values must not rewrite them: the model would write /C
/// as reals, /M with a Z and no offset, the border as /BS, and /F 6 as
/// nothing at all.
#[test]
fn an_unchanged_annotation_keeps_its_entries() {
    let doc = Document::open(fixture()).unwrap();
    {
        let page = doc.pages().get(1).unwrap();
        page.annotations().add(Box::new(TextAnnotation::on_page(&page, Rectangle::new(300.0, 700.0, 320.0, 720.0, false))));
    }
    let out = common::unique_temp("annotation_load_unchanged.pdf");
    doc.save_to(&out).unwrap();
    let text = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();
    let _ = std::fs::remove_file(&out);

    // The last definition of the note — the rewrite — is what counts.
    let at = text.rfind("/NM (note-1)").expect("the note is rewritten");
    let start = text[..at].rfind(" 0 obj").unwrap();
    let note = &text[start..start + text[start..].find("endobj").unwrap()];
    for entry in ["/C [ 1 0 0 ]", "/M (D:20240102030405+01'00')", "/F 4", "/Border [ 0 0 2 ]"] {
        assert!(note.contains(entry), "the note lost {entry}: {note}");
    }
    assert!(!note.contains("/BS"), "the border was rewritten: {note}");
    let at = text.rfind("/Subtype /Square").unwrap();
    let start = text[..at].rfind(" 0 obj").unwrap();
    let square = &text[start..start + text[start..].find("endobj").unwrap()];
    assert!(square.contains("/F 6"), "the flags were lost: {square}");
}

/// `authors.pdf`: page 1 holds Text t1 /T (Alice), Square s1 (alice),
/// a widget (Alice), FreeText f1 (Alice ), Popup p1 (Alice) and
/// Highlight h1 with "Alice" in UTF-16; page 2 Text t2 (Alice) and an
/// untitled Circle c2.
fn authors() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/annotation_load/authors.pdf")
}

/// Rename across `from..=to`, save, and return each annotation's /T as
/// written, by its /NM (the widget, which has none, as "widget").
fn renamed(from: i32, to: i32, old: &str, new: &str) -> std::collections::HashMap<String, String> {
    let mut editor = PdfAnnotationEditor::with_document(Document::open(authors()).unwrap());
    editor.modify_annotations_author(from, to, old, new);
    let out = common::unique_temp(format!("al_authors_{from}_{to}_{}.pdf", new.len()));
    editor.document().unwrap().save_to(&out).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    let text = String::from_utf8_lossy(&bytes).into_owned();
    // The last definition of each object wins.
    let mut bodies = std::collections::HashMap::new();
    for chunk in text.split(" 0 obj").skip(1) {
        let body = chunk.split("endobj").next().unwrap();
        let name = body
            .split("/NM (")
            .nth(1)
            .map(|r| r.split(')').next().unwrap().to_string())
            .or_else(|| body.contains("/Widget").then(|| "widget".to_string()));
        if let Some(name) = name {
            let t = body.split("/T ").nth(1).map(|r| {
                let r = r.trim_start();
                let end = if r.starts_with('(') { r.find(')').unwrap() + 1 } else { r.find('>').unwrap() + 1 };
                r[..end].to_string()
            });
            bodies.insert(name, t.unwrap_or_default());
        }
    }
    bodies
}

/// Anchor assertion `renaming_an_author_touches_markup_annotations_only`
/// (T4), each outcome measured on the reference implementation.
#[test]
fn renaming_an_author_touches_markup_annotations_only() {
    let t = renamed(1, 2, "Alice", "Bob");
    for renamed in ["t1", "h1", "t2"] {
        assert_eq!(t[renamed], "(Bob)", "{renamed}: {t:?}");
    }
    assert_eq!(t["s1"], "(alice)", "case counts");
    assert_eq!(t["f1"], "(Alice )", "spaces count");
    assert_eq!(t["widget"], "(Alice)", "a field's name is not an author");
    assert_eq!(t["p1"], "(Alice)", "a popup is not markup");
    assert_eq!(t["c2"], "", "an untitled annotation stays untitled");

    let page_two = renamed(2, 2, "Alice", "Bob");
    assert_eq!((page_two["t1"].as_str(), page_two["t2"].as_str()), ("(Alice)", "(Bob)"));

    for (from, to, old) in [(2, 1, "Alice"), (1, 2, ""), (0, 2, "Alice"), (1, 3, "Alice")] {
        let t = renamed(from, to, old, "Bob");
        assert!(!t.values().any(|v| v == "(Bob)"), "{from}..{to} {old:?}: {t:?}");
    }

    let t = renamed(1, 2, "Alice", "Кир");
    assert_eq!(t["t1"], r"(\376\377\004\032\0048\004@)", "{t:?}");
    let t = renamed(1, 2, "Alice", "");
    assert_eq!(t["t1"], "()", "{t:?}");
}

/// An annotation this crate built is renamed through its model.
#[test]
fn renaming_reaches_an_annotation_built_here() {
    let doc = Document::new();
    let page = doc.pages().add();
    let mut note = TextAnnotation::on_page(&page, Rectangle::new(10.0, 10.0, 30.0, 30.0, true));
    note.set_title("Alice".into());
    page.annotations().add(Box::new(note));
    // An untitled one: an empty author names no one, so it stays untitled.
    page.annotations().add(Box::new(SquareAnnotation::on_page(&page, Rectangle::new(40.0, 10.0, 60.0, 30.0, true))));
    let mut editor = PdfAnnotationEditor::with_document(doc);
    editor.modify_annotations_author(1, 1, "", "Nobody");
    editor.modify_annotations_author(1, 1, "Alice", "Bob");
    let out = common::unique_temp("al_authors_model.pdf");
    editor.document().unwrap().save_to(&out).unwrap();
    let text = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();
    let _ = std::fs::remove_file(&out);
    assert!(text.contains("/T (Bob)") && !text.contains("Alice"), "{text}");
    assert!(!text.contains("Nobody"), "{text}");
}
