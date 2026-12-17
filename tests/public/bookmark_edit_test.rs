//! The bookmark editor edits the bound document's outline — anchor
//! `bookmark_edit`. Every assertion reads the SAVED objects: an editor
//! that kept a list of its own passed tests that read the list back and
//! wrote files with no bookmarks in them. The expected values were
//! measured on the reference implementation.

#[path = "../common/mod.rs"]
mod common;

use aspose_pdf_foss::*;
use std::collections::HashMap;
use std::option::Option;
use std::path::PathBuf;

/// Three pages, by crop box: A4; [10 20 310 520]; [0 0 400 300]. With `outline`, the outline A (child A), A.
fn source(name: &str, outline: bool) -> PathBuf {
    let doc = Document::new();
    // The reference implementation's new page is A4; this crate's is
    // Letter. A4 keeps the measured numbers comparable.
    doc.pages().add().set_crop_box(Rectangle::new(0.0, 0.0, 595.0, 842.0, true));
    let odd = doc.pages().add();
    odd.set_crop_box(Rectangle::new(10.0, 20.0, 310.0, 520.0, true));
    let short = doc.pages().add();
    short.set_crop_box(Rectangle::new(0.0, 0.0, 400.0, 300.0, true));
    if outline {
        let root = doc.outlines();
        let a = OutlineItemCollection::new(root);
        a.set_title("A".into());
        a.set_destination(Box::new(XYZExplicitDestination::new(1, 0.0, 792.0, 0.0)));
        let nested = OutlineItemCollection::new(root);
        nested.set_title("A".into());
        nested.set_destination(Box::new(FitHExplicitDestination::new(2, 300.0)));
        a.add(&nested);
        let b = OutlineItemCollection::new(root);
        b.set_title("A".into());
        b.set_destination(Box::new(FitRExplicitDestination::new(3, 1.0, 2.0, 3.0, 4.0)));
        root.add(&a);
        root.add(&b);
    }
    let path = common::unique_temp(format!("bm_edit_{name}_src.pdf"));
    doc.save_to(&path).unwrap();
    path
}

/// Bind `src`, apply `edit`, save; return each outline item of the
/// saved file as (title, its dictionary's text), in file order of the
/// last definition.
fn edited(name: &str, src: &PathBuf, edit: impl FnOnce(&mut PdfBookmarkEditor)) -> Vec<(String, String)> {
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(src).unwrap();
    edit(&mut editor);
    let out = common::unique_temp(format!("bm_edit_{name}_out.pdf"));
    editor.save(&out).unwrap();
    items(&out)
}

/// The outline items reachable from the catalog's /Outlines, depth
/// first, as (title, dictionary text).
fn items(path: &PathBuf) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned();
    let mut objects: HashMap<u32, String> = HashMap::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find(" 0 obj") {
        let head = &rest[..at];
        let id: u32 = head.rsplit(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap_or(0);
        let body_start = at + " 0 obj".len();
        let end = rest[body_start..].find("endobj").map(|e| body_start + e).unwrap_or(rest.len());
        objects.insert(id, rest[body_start..end].to_string());
        rest = &rest[end..];
    }
    let reference = |body: &str, key: &str| -> Option<u32> {
        let at = body.find(&format!("/{key} "))? + key.len() + 2;
        body[at..].split_whitespace().next()?.parse().ok()
    };
    let mut out = Vec::new();
    let Some(catalog) = objects.values().find(|b| b.contains("/Catalog")).cloned() else {
        panic!("no catalog among {} objects of {}", objects.len(), path.display())
    };
    let Some(root) = reference(&catalog, "Outlines") else { return out };
    fn walk(objects: &HashMap<u32, String>, first: Option<u32>, out: &mut Vec<(String, String)>, reference: &dyn Fn(&str, &str) -> Option<u32>) {
        let mut cursor = first;
        while let Some(id) = cursor {
            let body = objects[&id].clone();
            let title = body.split("/Title ").nth(1).map(|r| {
                let r = r.trim_start();
                let end = r.find(")\n").or_else(|| r.find(')')).unwrap();
                r[1..end].to_string()
            });
            out.push((title.unwrap_or_default(), body.clone()));
            walk(objects, reference(&body, "First"), out, reference);
            cursor = reference(&body, "Next");
        }
    }
    walk(&objects, reference(&objects[&root], "First"), &mut out, &reference);
    out
}

/// The destination of an item's dictionary as "[<page id> 0 R /Kind …]"
/// flattened to "Kind operands".
fn dest(body: &str) -> String {
    let Some(at) = body.find("/Dest") else { return String::new() };
    let r = &body[at..];
    let arr = &r[r.find('[').unwrap() + 1..r.find(']').unwrap()];
    let toks: Vec<&str> = arr.split_whitespace().collect();
    // page id, 0, R, /Kind, operands…
    toks[3..].join(" ").trim_start_matches('/').to_string()
}

fn titles(items: &[(String, String)]) -> Vec<&str> {
    items.iter().map(|(t, _)| t.as_str()).collect()
}

/// Anchor assertion `created_bookmarks_are_in_the_file` (T1, T2).
#[test]
fn created_bookmarks_are_in_the_file() {
    let src = source("created", false);
    let got = edited("created", &src, |e| {
        e.create_bookmark_of_page("P1", 1);
        e.create_bookmark_of_page("P2", 2);
        e.create_bookmark_of_page("P3", 3);
    });
    assert_eq!(titles(&got), ["P1", "P2", "P3"], "{got:?}");
    assert_eq!(dest(&got[0].1), "FitH 842");
    assert_eq!(dest(&got[1].1), "FitH 520", "the crop box's top edge");
    assert_eq!(dest(&got[2].1), "FitH 300");

    let got = edited("created_all", &src, |e| e.create_bookmarks());
    assert_eq!(titles(&got), ["Page1", "Page2", "Page3"], "{got:?}");
    assert_eq!(dest(&got[1].1), "FitH 520");

    // Refusals add nothing.
    let got = edited("refused", &src, |e| {
        e.create_bookmark_of_page("Zero", 0);
        e.create_bookmark_of_page("Nine", 9);
        e.create_bookmark_of_pages(&["X", "Y", "Z"], &[1, 2]);
        e.create_bookmark_of_pages(&["X", "Y"], &[1, 9]);
    });
    assert!(got.is_empty(), "{got:?}");
    let got = edited("pairs", &src, |e| e.create_bookmark_of_pages(&["X", "Y"], &[1, 3]));
    assert_eq!(titles(&got), ["X", "Y"]);

    // A freshly bound editor extracts the document's own items.
    let with_outline = source("created_read", true);
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(&with_outline).unwrap();
    assert_eq!(editor.extract_bookmarks().count(), 3);
    editor.create_bookmark_of_page("Late", 2);
    assert_eq!(editor.extract_bookmarks().count(), 4, "what was just added is read too");
}

/// Anchor assertion `a_descriptor_maps_onto_an_item` (T3).
#[test]
fn a_descriptor_maps_onto_an_item() {
    let src = source("descriptor", false);
    let one = |name: &str, set: &dyn Fn(&mut Bookmark)| {
        let mut bm = Bookmark::new();
        bm.set_title("T");
        set(&mut bm);
        edited(name, &src, |e| e.create_bookmarks_from(bm)).remove(0).1
    };
    assert_eq!(dest(&one("xyz", &|b| {
        b.set_page_number(1);
        b.set_page_display("XYZ");
        b.set_page_display_left(7);
        b.set_page_display_top(99);
        b.set_page_display_zoom(2);
    })), "XYZ 7 99 2");
    assert_eq!(dest(&one("fith", &|b| {
        b.set_page_number(1);
        b.set_page_display("FitH");
        b.set_page_display_top(40);
    })), "FitH 802");
    assert_eq!(dest(&one("fitr", &|b| {
        b.set_page_number(1);
        b.set_page_display("FitR");
        b.set_page_display_left(1);
        b.set_page_display_bottom(2);
        b.set_page_display_right(3);
        b.set_page_display_top(4);
    })), "FitR 1 2 3 4");
    assert_eq!(dest(&one("fitv", &|b| {
        b.set_page_number(1);
        b.set_page_display("FitV");
        b.set_page_display_left(30);
    })), "FitV 30");
    assert_eq!(dest(&one("foo", &|b| {
        b.set_page_number(1);
        b.set_page_display("Foo");
    })), "FitH 842");
    assert_eq!(dest(&one("lower", &|b| {
        b.set_page_number(1);
        b.set_page_display("fit");
    })), "FitH 842", "the kind is compared exactly");
    let styled = one("styled", &|b| {
        b.set_page_number(1);
        b.set_bold_flag(true);
        b.set_italic_flag(true);
    });
    assert!(styled.contains("/F 3"), "{styled}");
    let bare = one("default_page", &|_| {});
    assert!(!bare.contains("/Dest") && !bare.contains("/A "), "page 0 has no destination: {bare}");
    let remote = one("remote", &|b| {
        b.set_page_number(2);
        b.set_action("GoToR");
        b.set_remote_file("other.pdf");
    });
    assert!(!remote.contains("/Dest"), "not a local page: {remote}");

    let mut parent = Bookmark::new();
    parent.set_title("Par");
    parent.set_page_number(1);
    let mut kid = Bookmark::new();
    kid.set_title("Kid");
    kid.set_page_number(3);
    let mut kids = Bookmarks::new();
    kids.add(kid);
    parent.set_child_items(kids);
    let got = edited("children", &src, |e| e.create_bookmarks_from(parent));
    assert_eq!(titles(&got), ["Par", "Kid"]);
    assert!(got[0].1.contains("/Count -1"), "written closed: {}", got[0].1);
    assert_eq!(dest(&got[1].1), "FitH 300");

    let mut accented = Bookmark::new();
    accented.set_title("Résumé Кир");
    let path = common::unique_temp("bm_edit_title_out.pdf");
    let mut editor = PdfBookmarkEditor::new();
    editor.bind_pdf(&src).unwrap();
    editor.create_bookmarks_from(accented);
    editor.save(&path).unwrap();
    let back = PdfBookmarkEditor::with_document(Document::open(&path).unwrap());
    assert_eq!(back.extract_bookmarks().get(0).unwrap().title(), "Résumé Кир", "a title is written whole (T6)");
}

/// Anchor assertion `rename_and_delete_reach_every_depth` (T4).
#[test]
fn rename_and_delete_reach_every_depth() {
    let src = source("depth", true);
    let got = edited("rename", &src, |e| e.modify_bookmarks("A", "Z"));
    assert_eq!(titles(&got), ["Z", "Z", "Z"], "{got:?}");
    let got = edited("delete", &src, |e| e.delete_bookmarks_named("A"));
    assert!(got.is_empty(), "{got:?}");
    let got = edited("case", &src, |e| {
        e.modify_bookmarks("a", "Z");
        e.delete_bookmarks_named("a");
    });
    assert_eq!(titles(&got), ["A", "A", "A"], "{got:?}");

    // A match below a parent that does not match: only the walk below
    // the top level reaches it.
    let got = edited("nested_delete", &src, |e| {
        let mut parent = Bookmark::new();
        parent.set_title("Keep");
        let mut kid = Bookmark::new();
        kid.set_title("Gone");
        let mut kids = Bookmarks::new();
        kids.add(kid);
        parent.set_child_items(kids);
        e.create_bookmarks_from(parent);
        e.delete_bookmarks_named("Gone");
    });
    assert_eq!(titles(&got), ["A", "A", "A", "Keep"], "{got:?}");
}

/// Anchor assertion `extract_reads_the_outline_flat` (T5).
#[test]
fn extract_reads_the_outline_flat() {
    let src = source("extract", true);
    let editor = PdfBookmarkEditor::with_document(Document::open(&src).unwrap());
    let all = editor.extract_bookmarks();
    let view: Vec<_> = all.iter().map(|b| (b.level(), b.page_number(), b.page_display().to_string())).collect();
    assert_eq!(view, [(1, 1, "XYZ".to_string()), (2, 2, "FitH".to_string()), (1, 3, "FitR".to_string())]);
    let first = all.get(0).unwrap();
    assert_eq!((first.page_display_top(), first.action(), first.destination()), (792, "GoTo", "1"));
    assert_eq!(first.child_items().count(), 1);
    assert_eq!(all.get(1).unwrap().page_display_top(), 300, "FitH reports its operand as written");
    let fit_r = all.get(2).unwrap();
    assert_eq!(
        (fit_r.page_display_left(), fit_r.page_display_bottom(), fit_r.page_display_right(), fit_r.page_display_top()),
        (1, 2, 3, 4)
    );

    assert_eq!(editor.extract_bookmarks_with_children(true).count(), 2, "upper level only");
    assert_eq!(editor.extract_bookmarks_with_children(false).count(), 3);
    let named = editor.extract_bookmarks_named("A");
    assert_eq!(named.count(), 3, "the nested one too");
    let under = editor.extract_bookmarks_under(first);
    assert_eq!((under.count(), under.get(0).unwrap().level()), (1, 2));

    let unbound = PdfBookmarkEditor::new();
    assert!(unbound.extract_bookmarks().is_empty());
}
