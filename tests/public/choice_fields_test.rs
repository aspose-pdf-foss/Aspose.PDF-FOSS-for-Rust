// Public-API smoke driver — F-4 choice fields + Option/OptionCollection.
//
// ComboBox / ListBox / RadioButton (ChoiceField) + RadioButtonOptionField.
// Exercises the ChoiceField trait surface (options / selected /
// add_option) plus the inherited Field properties.

use aspose_pdf_foss::{
    Annotation, AnnotationType, BoxStyle, ChoiceField, ComboBoxField, Document, Field,
    ListBoxField, Option as FormOption, OptionCollection, RadioButtonField,
    RadioButtonOptionField, Rectangle, TextFragment,
};
use std::path::PathBuf;

fn page_doc() -> Document {
    Document::open(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("pages_tree/single.pdf"),
    )
    .unwrap()
}

#[test]
fn option_and_collection() {
    let mut o = FormOption::new();
    o.set_value("v1".into());
    o.set_name("One".into());
    assert_eq!(o.value(), "v1");
    assert!(!o.selected());

    let mut col = OptionCollection::new();
    col.add(o.clone());
    let mut o2 = FormOption::new();
    o2.set_name("Two".into());
    col.add(o2);
    assert_eq!(col.count(), 2);
    assert_eq!(col.at(0).unwrap().name(), "One");
    assert_eq!(col.at(1).unwrap().index(), 1); // index assigned on add
    assert!(col.by_name("Two").is_some());
    assert!(col.contains(&o));
    assert!(col.remove(&o));
    assert_eq!(col.count(), 1);
}

#[test]
fn combo_box() {
    let doc = Document::new();
    let mut c = ComboBoxField::new(&doc);
    assert_eq!(c.annotation_type(), AnnotationType::Widget);
    assert!(!c.editable());
    assert!(!c.multi_select()); // from ChoiceField
    c.set_editable(true);
    c.add_option("Red".into());
    c.add_option_named("g".into(), "Green".into());
    assert!(c.editable());
    assert_eq!(c.options().count(), 2);
    assert_eq!(c.options().by_name("Green").unwrap().value(), "g");
    c.delete_option("Red");
    assert_eq!(c.options().count(), 1);
    // inherited Field property
    c.set_partial_name("combo".into());
    assert_eq!(c.partial_name(), "combo");
}

#[test]
fn list_box() {
    let doc = page_doc();
    let page = doc.pages().get(1).unwrap();
    let mut l = ListBoxField::on_page(&page, Rectangle::new(0.0, 0.0, 50.0, 40.0, false));
    assert_eq!(l.annotation_type(), AnnotationType::Widget);
    assert_eq!(l.top_index(), 0);
    l.set_top_index(2);
    l.set_multi_select(true);
    l.add_option("a".into());
    assert_eq!(l.top_index(), 2);
    assert!(l.multi_select());
    assert_eq!(l.options().count(), 1);
}

#[test]
fn radio_button() {
    let doc = page_doc();
    let page = doc.pages().get(1).unwrap();
    let mut r = RadioButtonField::new(&doc);
    assert_eq!(r.annotation_type(), AnnotationType::Widget);
    assert_eq!(r.style(), BoxStyle::Circle);
    assert!(r.no_toggle_to_off(), "a new group cannot be toggled off");
    r.set_no_toggle_to_off(false);
    assert!(!r.no_toggle_to_off());
    r.set_no_toggle_to_off(true);

    let mut opt = RadioButtonOptionField::on_page(&page, Rectangle::new(0.0, 0.0, 10.0, 10.0, false));
    opt.set_option_name("Yes".into());
    assert_eq!(opt.caption().text(), "");
    opt.set_caption(TextFragment::with_text("Yes"));
    assert_eq!(opt.caption().text(), "Yes");
    r.add(opt);
    r.add_option("No".into());
    assert!(r.no_toggle_to_off());
    assert_eq!(r.options().count(), 2);
    assert_eq!(r.options().at(0).unwrap().value(), "Yes");
}

// ---- the whole-form rewrite must not drop what it did not parse ----
//
// REGRESSION, found 2026-12-02 by the field-copy gate. Any change to a
// form rewrites ALL of it from the public model, and the model never
// read `/Opt` or `/MK`. So: open a document holding a choice field,
// touch the form at all, save — and the options were GONE.
//
// It stayed invisible because an incremental save leaves the
// pre-rewrite object in the file, so a text search for `/Opt` still
// found one. The assertions below therefore name the OBJECT rather
// than counting occurrences, which is the only way to see it.
//
// The fix carries every entry the model does not name, verbatim, the
// way the outline writer already carries an action it cannot describe
// — so the next unparsed key is not lost the same way.

#[path = "../common/mod.rs"]
mod common_rt;

/// The dictionary of the object whose `/T` is `name`, from the LAST
/// place it appears — the live one after an incremental update.
fn live_object(text: &str, name: &str) -> String {
    let at = text.rfind(&format!("({name})")).unwrap_or_else(|| panic!("{name} is in the file"));
    let start = text[..at].rfind(" obj").expect("object header");
    let end = text[at..].find("endobj").expect("object end") + at;
    text[start..end].to_string()
}

#[test]
fn touching_a_form_does_not_drop_a_choice_fields_options() {
    use aspose_pdf_foss::{FieldType, FormEditor};

    let src = common_rt::unique_temp("opt_survives_src.pdf");
    {
        let doc = Document::new();
        doc.pages().add();
        let mut editor =
            FormEditor::with_document_and_dest(doc, src.to_string_lossy().into_owned());
        editor.add_field(FieldType::ComboBox, "cmb", 1, 50.0, 620.0, 250.0, 640.0);
        editor.add_list_items("cmb", vec!["A".into(), "B".into()]);
        editor.save().expect("write the source");
    }
    let first = String::from_utf8_lossy(&std::fs::read(&src).unwrap()).into_owned();
    assert!(live_object(&first, "cmb").contains("/Opt"), "written fresh, the options are there");

    // Reopen and touch the form with something unrelated, which is what
    // triggers the whole-form rewrite.
    let out = common_rt::unique_temp("opt_survives_out.pdf");
    {
        let mut editor = FormEditor::with_document_and_dest(
            Document::open(&src).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        editor.add_field(FieldType::Text, "unrelated", 1, 10.0, 10.0, 60.0, 30.0);
        editor.save().expect("save after touching the form");
    }
    let second = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();
    let cmb = live_object(&second, "cmb");
    assert!(
        cmb.contains("/Opt"),
        "the rewrite must carry the options it never parsed: {cmb}"
    );
    assert!(
        cmb.contains("(A)") && cmb.contains("(B)"),
        "and both options, not an empty array: {cmb}"
    );
    // The unrelated field is really there, so the rewrite did happen
    // and this is not passing because nothing was rewritten.
    assert!(second.contains("(unrelated)"), "the form was actually rewritten");
}

/// A radio group added through the form editor is the same new group a
/// caller builds: its answer cannot be clicked away, so it is written
/// Radio | NoToggleToOff, `/Ff 49152`, as the reference implementation's
/// editor writes it.
#[test]
fn an_editor_radio_group_cannot_be_toggled_off() {
    use aspose_pdf_foss::{FieldType, FormEditor};

    let out = common_rt::unique_temp("editor_radio_ntto.pdf");
    {
        let doc = Document::new();
        doc.pages().add();
        let mut editor =
            FormEditor::with_document_and_dest(doc, out.to_string_lossy().into_owned());
        editor.set_items(vec!["a".into(), "b".into()]);
        assert!(editor.add_field(FieldType::Radio, "plan", 1, 100.0, 500.0, 200.0, 520.0));
        editor.save().expect("write the radio group");
    }
    let text = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();
    let plan = live_object(&text, "plan");
    assert!(plan.contains("/Ff 49152"), "Radio | NoToggleToOff: {plan}");
    let _ = std::fs::remove_file(&out);
}
