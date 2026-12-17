//! A go-to action's destination is written as an array whose page is a
//! reference to the page object — anchor `action_destination`. The
//! assertions read the saved objects; the text form "2 Fit" written as
//! a string is a NAMED destination, and the reference implementation
//! reads it as one: a link to nowhere.

#[path = "../common/mod.rs"]
mod common;

use aspose_pdf_foss::*;
use std::collections::HashMap;

/// The saved file's objects by id (last definition wins), whitespace
/// collapsed so arrays compare as "[ 9 0 R /Fit ]".
fn objects(bytes: &[u8]) -> HashMap<u32, String> {
    let text = String::from_utf8_lossy(bytes).into_owned();
    let mut out = HashMap::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find(" 0 obj") {
        let id: u32 = rest[..at].rsplit(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap_or(0);
        let start = at + " 0 obj".len();
        let end = rest[start..].find("endobj").map(|e| start + e).unwrap_or(rest.len());
        let body: Vec<&str> = rest[start..end].split_whitespace().collect();
        out.insert(id, body.join(" "));
        rest = &rest[end..];
    }
    out
}

/// The page object ids, in page order, from the /Pages /Kids array.
fn page_ids(objects: &HashMap<u32, String>) -> Vec<u32> {
    let pages = objects.values().find(|b| b.contains("/Type /Pages")).unwrap();
    let kids = &pages[pages.find("/Kids [").unwrap() + 7..];
    let kids = &kids[..kids.find(']').unwrap()];
    kids.split(" 0 R").filter_map(|t| t.trim().parse().ok()).collect()
}

/// The `/D` of the go-to action in the object whose text contains
/// `marker`.
fn go_to_target(objects: &HashMap<u32, String>, marker: &str) -> String {
    let body = objects.values().find(|b| b.contains(marker)).unwrap_or_else(|| panic!("no {marker}"));
    let at = body.find("/S /GoTo").unwrap_or_else(|| panic!("no go-to in {body}"));
    let d = &body[at..];
    let d = &d[d.find("/D ").unwrap() + 3..];
    match d.chars().next().unwrap() {
        '[' => d[..d.find(']').unwrap() + 1].to_string(),
        _ => d[..d.find(')').unwrap() + 1].to_string(),
    }
}

/// Anchor assertion `a_go_to_action_targets_the_page_object` (T1–T3).
#[test]
fn a_go_to_action_targets_the_page_object() {
    let out = common::unique_temp("action_destination.pdf");
    {
        let mut doc = Document::new();
        for _ in 0..3 {
            doc.pages().add();
        }
        let p1 = doc.pages().get(1).unwrap();
        let p2 = doc.pages().get(2).unwrap();
        let link = |name: &str, y: f64, action: Box<dyn PdfAction>| {
            let mut l = LinkAnnotation::on_page(&p1, Rectangle::new(10.0, y, 100.0, y + 20.0, true));
            l.set_name(name.into());
            l.set_action(action);
            Box::new(l)
        };
        p1.annotations().add(link("page", 10.0, Box::new(GoToAction::from_page(&p2))));
        p1.annotations().add(link(
            "xyz",
            40.0,
            Box::new(GoToAction::for_destination(Box::new(XYZExplicitDestination::new(3, 10.0, 700.0, 2.0)))),
        ));
        p1.annotations().add(link("named", 70.0, Box::new(GoToAction::for_named_destination(&doc, "chap1".into()))));

        let mut button = ButtonField::for_document(&doc, Rectangle::new(10.0, 100.0, 60.0, 120.0, true));
        button.set_partial_name("go".into());
        button.set_on_activated(Box::new(GoToAction::from_page(&p2)));
        doc.form_mut().add_at(Box::new(button), 1);

        let item = OutlineItemCollection::new(doc.outlines());
        item.set_title("Third".into());
        item.set_action(Box::new(GoToAction::for_destination(Box::new(FitHExplicitDestination::new(3, 500.0)))));
        doc.outlines().add(&item);
        doc.save_to(&out).unwrap();
    }
    let objects = objects(&std::fs::read(&out).unwrap());
    let _ = std::fs::remove_file(&out);
    let pages = page_ids(&objects);
    assert_eq!(pages.len(), 3);

    assert_eq!(go_to_target(&objects, "/NM (page)"), format!("[ {} 0 R /Fit ]", pages[1]));
    assert_eq!(go_to_target(&objects, "/NM (xyz)"), format!("[ {} 0 R /XYZ 10 700 2 ]", pages[2]));
    assert_eq!(go_to_target(&objects, "/NM (named)"), "(chap1)", "a named destination stays a name");
    assert_eq!(go_to_target(&objects, "/T (go)"), format!("[ {} 0 R /Fit ]", pages[1]), "a widget's action too");
    assert_eq!(go_to_target(&objects, "/Title (Third)"), format!("[ {} 0 R /FitH 500 ]", pages[2]), "an outline item's too");
}
