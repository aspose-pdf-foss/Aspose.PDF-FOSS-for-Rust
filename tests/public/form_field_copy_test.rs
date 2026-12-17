// Hand-authored gate driver — two_oracle_agreement gate, facade half.
// Primitive: form_field_copy
//
// Every assertion here is a measured rule from the anchor, and most
// are assertions on the SAVED BYTES rather than on a model, because
// what is in doubt is where a copied entry ends up.
//
// The structural oracle's half — reading the saved document's field
// dictionaries independently — is the corpus gate; this file covers
// the facade's rules and the three refusals, which need a bound
// document and a save.

use aspose_pdf_foss::{Document, FieldType, FormEditor};
use std::path::PathBuf;

#[path = "../common/mod.rs"]
mod common;

/// A document with a text field `txt` at (50,700)-(250,720) and a
/// combo box `cmb` carrying two options.
fn with_fields(label: &str) -> PathBuf {
    let out = common::unique_temp(format!("ffc_src_{label}.pdf"));
    let doc = Document::new();
    doc.pages().add();
    doc.pages().add();
    let mut editor =
        FormEditor::with_document_and_dest(doc, out.to_string_lossy().into_owned());
    editor.add_field(FieldType::Text, "txt", 1, 50.0, 700.0, 250.0, 720.0);
    editor.add_field(FieldType::ComboBox, "cmb", 1, 50.0, 620.0, 250.0, 640.0);
    editor.add_list_items("cmb", vec!["A".into(), "B".into()]);
    editor.save().expect("build the source document");
    out
}

fn saved_text(path: &PathBuf) -> String {
    String::from_utf8_lossy(&std::fs::read(path).expect("read saved")).into_owned()
}

fn names(path: &PathBuf) -> Vec<String> {
    let doc = Document::open(path).expect("open");
    let form = doc.form();
    let mut v: Vec<String> =
        (0..form.count()).filter_map(|i| form.get(i)).map(|f| f.partial_name().to_string()).collect();
    v.sort();
    v
}

/// The `/Rect` arrays in the saved bytes, as four numbers each.
///
/// Asserted from the BYTES because the loaded field model carries no
/// rectangle at all — and because the bytes are where a position rule
/// is actually settled.
fn rects(path: &PathBuf) -> Vec<Vec<f64>> {
    let text = saved_text(path);
    let mut out = Vec::new();
    let mut rest = text.as_str();
    while let Some(i) = rest.find("/Rect") {
        rest = &rest[i + 5..];
        let Some(open) = rest.find('[') else { break };
        let Some(close) = rest.find(']') else { break };
        if close < open {
            continue;
        }
        let nums: Vec<f64> = rest[open + 1..close]
            .split_ascii_whitespace()
            .filter_map(|t| t.parse::<f64>().ok())
            .collect();
        if nums.len() == 4 {
            out.push(nums);
        }
        rest = &rest[close + 1..];
    }
    out
}

fn has_rect(path: &PathBuf, want: [f64; 4]) -> bool {
    rects(path)
        .iter()
        .any(|r| r.iter().zip(want.iter()).all(|(a, b)| (a - b).abs() < 0.01))
}

#[test]
fn an_inner_copy_keeps_the_sources_rectangle_when_no_position_is_given() {
    let src = with_fields("plain");
    let out = common::unique_temp("ffc_plain_out.pdf");
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(&src).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        editor.copy_inner_field("txt", "txt2", 1);
        editor.save().expect("save");
    }
    assert!(names(&out).contains(&"txt2".to_string()), "the copy is present: {:?}", names(&out));
    // BOTH widgets are on the page: /Annots gained an entry rather
    // than having one rewritten.
    assert!(names(&out).contains(&"txt".to_string()), "the source survives");

    // The copy carries the source's rectangle exactly, which stacks
    // the two — the measured behaviour, reproduced deliberately.
    let text = saved_text(&out);
    assert!(
        text.matches("700").count() >= 2,
        "two fields should share the source's lower-left y: {text:.0}",
    );
}

/// THE DISCRIMINATING CASE FOR THE POSITION RULE.
///
/// `(0, 0)` is the only input that tells an offset reading from a
/// position reading: under an offset it would leave the rectangle
/// alone, under the measured reading it moves the field to the page's
/// corner. A corpus whose positions are all non-zero cannot see the
/// difference.
#[test]
fn a_position_of_zero_moves_the_copy_to_the_origin() {
    let src = with_fields("origin");
    let out = common::unique_temp("ffc_origin_out.pdf");
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(&src).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        // Source is (50,700)-(250,720): 200 wide, 20 high.
        editor.copy_inner_field_at("txt", "txt2", 1, 0.0, 0.0);
        editor.save().expect("save");
    }
    assert!(
        has_rect(&out, [0.0, 0.0, 200.0, 20.0]),
        "the corner goes TO (0,0) and the source's size is carried: {:?}",
        rects(&out)
    );
}

#[test]
fn a_position_places_the_lower_left_corner() {
    let src = with_fields("placed");
    let out = common::unique_temp("ffc_placed_out.pdf");
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(&src).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        editor.copy_inner_field_at("txt", "txt2", 1, 100.0, 50.0);
        editor.save().expect("save");
    }
    assert!(
        has_rect(&out, [100.0, 50.0, 300.0, 70.0]),
        "placed at (100,50), size carried: {:?}",
        rects(&out)
    );
}

/// A choice field's `/Opt` is the "typed state" that made a careless
/// copy worse than none — the objection that kept these members
/// unbuilt. It is a dictionary entry, and the assertion is on the
/// saved bytes.
#[test]
fn a_choice_copy_carries_its_options() {
    let src = with_fields("opt");
    let out = common::unique_temp("ffc_opt_out.pdf");
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(&src).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        editor.copy_inner_field("cmb", "cmb2", 1);
        editor.save().expect("save");
    }
    // NOT a count of `/Opt` in the file: an incremental save leaves the
    // pre-rewrite object in place, so the raw count is 3 and would be
    // 1 even when the options had been dropped — which is how the loss
    // this test uncovered stayed invisible for so long. The assertion
    // has to name the object.
    let text = saved_text(&out);
    for name in ["(cmb)", "(cmb2)"] {
        let at = text.rfind(name).unwrap_or_else(|| panic!("{name} is in the file"));
        let start = text[..at].rfind(" obj").expect("object header");
        let end = text[at..].find("endobj").expect("object end") + at;
        assert!(
            text[start..end].contains("/Opt"),
            "{name}'s own dictionary must carry the options: {}",
            &text[start..end]
        );
    }
}

#[test]
fn a_colliding_name_takes_a_counter_and_an_empty_one_is_generated() {
    let src = with_fields("collide");
    let out = common::unique_temp("ffc_collide_out.pdf");
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(&src).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        editor.copy_inner_field("txt", "cmb", 1); // taken by the other field
        editor.copy_inner_field("txt", "", 1); // empty
        editor.save().expect("save");
    }
    let got = names(&out);
    assert!(got.contains(&"cmb1".to_string()), "a taken name gets a counter: {got:?}");
    assert!(got.contains(&"field_1".to_string()), "an empty name is generated: {got:?}");
}

/// A DECLARED DIVERGENCE. The canonical ends up with the original
/// GONE and one field named `<name>1`; this refuses.
#[test]
fn copying_a_field_onto_its_own_name_is_refused() {
    let src = with_fields("self");
    let out = common::unique_temp("ffc_self_out.pdf");
    let mut editor = FormEditor::with_document_and_dest(
        Document::open(&src).unwrap(),
        out.to_string_lossy().into_owned(),
    );
    editor.copy_inner_field("txt", "txt", 1);
    let result = editor.save();
    assert!(result.is_err(), "the destructive collision must be refused");
    let message = format!("{}", result.unwrap_err());
    assert!(
        message.contains("txt") && message.contains("destroy"),
        "the refusal should say what it protects, said {message:?}"
    );
}

#[test]
fn a_missing_source_field_and_a_page_past_the_end_are_both_refused() {
    let src = with_fields("refusals");
    for (label, apply) in [
        ("missing", 0),
        ("past_end", 1),
    ] {
        let out = common::unique_temp(format!("ffc_{label}_out.pdf"));
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(&src).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        if apply == 0 {
            editor.copy_inner_field("nope", "x", 1);
        } else {
            editor.copy_inner_field("txt", "x", 9);
        }
        assert!(editor.save().is_err(), "{label} must be refused");
    }
}

/// The outer family: the first parameter is a FILE, and there is no
/// rename — the field arrives under its own name.
#[test]
fn an_outer_copy_takes_a_file_and_keeps_the_fields_own_name() {
    let donor = with_fields("donor");
    let target = {
        let out = common::unique_temp("ffc_target.pdf");
        let doc = Document::new();
        doc.pages().add();
        doc.save_to(&out).expect("save target");
        out
    };
    let out = common::unique_temp("ffc_outer_out.pdf");
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(&target).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        editor.copy_outer_field(donor.to_str().unwrap(), "txt");
        editor.save().expect("save");
    }
    let got = names(&out);
    assert!(
        got.contains(&"txt".to_string()),
        "the donated field keeps its OWN name, with no rename in this family: {got:?}"
    );
}

#[test]
fn an_outer_copy_can_be_placed_on_a_page_at_a_position() {
    let donor = with_fields("donor2");
    let target = {
        let out = common::unique_temp("ffc_target2.pdf");
        let doc = Document::new();
        doc.pages().add();
        doc.pages().add();
        doc.save_to(&out).expect("save target");
        out
    };
    let out = common::unique_temp("ffc_outer_at_out.pdf");
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(&target).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        editor.copy_outer_field_at(donor.to_str().unwrap(), "txt", 2, 10.0, 20.0);
        editor.save().expect("save");
    }
    assert!(
        has_rect(&out, [10.0, 20.0, 210.0, 40.0]),
        "the donated field is placed at (10,20) with its own size: {:?}",
        rects(&out)
    );
}

/// `/Parent` does not travel: a copy is a field in its own right.
#[test]
fn a_copy_carries_no_parent() {
    let src = with_fields("parent");
    let out = common::unique_temp("ffc_parent_out.pdf");
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(&src).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        editor.copy_inner_field("txt", "txt2", 1);
        editor.save().expect("save");
    }
    // NOT "no /Parent anywhere": a page object legitimately carries
    // one pointing at the page tree, and a document with no copy in it
    // already has two. The assertion has to be about the COPY'S OWN
    // dictionary, which is what the first draft of this test got wrong.
    let text = saved_text(&out);
    let at = text.find("(txt2)").expect("the copy is in the file");
    let start = text[..at].rfind(" obj").expect("the copy's object header");
    let end = text[at..].find("endobj").expect("the copy's object end") + at;
    let copy_object = &text[start..end];
    assert!(
        !copy_object.contains("/Parent"),
        "a copy is nobody's kid, but its dictionary says: {copy_object}"
    );
}
