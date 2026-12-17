//! A form field FAMILY — a root field with `/Kids` — read and written
//! back: `acroform_io` anchor, measured on the canonical.
//!
//! Three hand-assembled forms (`fixtures/acroform_io/generate_families.py`),
//! each a family (object 5, kids 6 and 7) beside a merged field "X"
//! (object 8): a text family whose kids are fields, a radio group whose
//! kids are widgets, and a text family whose parent has no `/FT`.
//!
//! What the model reports is checked through the public API. What a
//! rewrite does to the file is checked IN THE BYTES: reading the form
//! back finds a family whose parent was re-numbered or turned into a
//! widget just as well as an intact one — the canonical did, measured.

#[path = "../common/mod.rs"]
mod common;

use aspose_pdf_foss::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn fixture(stem: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/acroform_io/{stem}.pdf"))
}

/// (fixture, family name)
const FAMILIES: [(&str, &str); 3] = [("form_kids", "Name"), ("form_radio", "Choice"), ("form_untyped", "Name")];

/// The CURRENT body of every object — the last definition in the file
/// wins, as an incremental update intends.
fn objects(bytes: &[u8]) -> HashMap<u32, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut out = HashMap::new();
    let mut rest = text.as_ref();
    while let Some(at) = rest.find(" 0 obj") {
        let head = &rest[..at];
        let digits: String = head.chars().rev().take_while(|c| c.is_ascii_digit()).collect();
        let body_start = at + " 0 obj".len();
        let Some(len) = rest[body_start..].find("endobj") else { break };
        if !digits.is_empty() {
            let id: u32 = digits.chars().rev().collect::<String>().parse().unwrap();
            let body = rest[body_start..body_start + len].split_whitespace().collect::<Vec<_>>().join(" ");
            out.insert(id, body);
        }
        rest = &rest[body_start + len..];
    }
    out
}

/// The references in `body` that follow `key`, inside its `[...]`.
fn refs_after(body: &str, key: &str) -> Vec<u32> {
    let Some(at) = body.find(key) else { return Vec::new() };
    let after = &body[at + key.len()..];
    let (Some(open), Some(close)) = (after.find('['), after.find(']')) else { return Vec::new() };
    let tokens: Vec<&str> = after[open + 1..close].split_whitespace().collect();
    tokens.chunks(3).filter(|c| c.len() == 3 && c[2] == "R").map(|c| c[0].parse().unwrap()).collect()
}

fn has_key(body: &str, key: &str) -> bool {
    body.split(|c: char| c.is_whitespace() || "<>[]".contains(c)).any(|t| t == key)
}

/// Delete `name`, save, and return the saved bytes.
fn saved_after_deleting(stem: &str, name: &str) -> Vec<u8> {
    let out = common::unique_temp(format!("ff_{stem}_del_{name}.pdf"));
    let mut doc = Document::open(fixture(stem)).unwrap();
    doc.form_mut().delete_by_name(name);
    doc.save_to(&out).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    bytes
}

/// Anchor assertion `a_family_reads_as_one_field_with_its_widgets` (T3).
/// Measured: Rect 100,670,300,720 (radio 100,670,120,720), page 1, two
/// kids in /Kids order; two root fields.
#[test]
fn a_family_reads_as_one_field_with_its_widgets() {
    for (stem, name) in FAMILIES {
        let doc = Document::open(fixture(stem)).unwrap();
        let form = doc.form();
        assert_eq!(form.count(), 2, "{stem}");
        let family = form.get_by_name(name).unwrap_or_else(|| panic!("{stem}: {name}"));
        let urx = if stem == "form_radio" { 120.0 } else { 300.0 };
        let r = family.rect();
        assert_eq!([r.llx(), r.lly(), r.urx(), r.ury()], [100.0, 670.0, urx, 720.0], "{stem}");
        assert_eq!(family.page_index(), 1, "{stem}");
        assert_eq!(family.count(), 2, "{stem}");
        let first = family.widget_at(0).unwrap().rect();
        assert_eq!((first.lly(), first.ury()), (700.0, 720.0), "{stem}: /Kids order");
    }
}

/// Anchor assertions `editing_another_field_leaves_the_family_intact`
/// (T1, T2) and, for the untyped parent,
/// `a_root_without_a_field_type_survives_a_rewrite` (T6).
#[test]
fn editing_another_field_leaves_the_family_intact() {
    for (stem, name) in FAMILIES {
        let bytes = saved_after_deleting(stem, "X");
        let objs = objects(&bytes);
        let form_id: u32 =
            objs[&1].split("/AcroForm ").nth(1).unwrap().split_whitespace().next().unwrap().parse().unwrap();
        assert_eq!(refs_after(&objs[&form_id], "/Fields"), vec![5], "{stem}: the family keeps its number");
        let parent = &objs[&5];
        for key in ["/Rect", "/Subtype", "/P", "/Type"] {
            assert!(!has_key(parent, key), "{stem}: the parent is a field, not a widget — {key} in {parent}");
        }
        assert!(parent.contains(&format!("/T ({name})")), "{stem}: {parent}");
        assert_eq!(refs_after(parent, "/Kids"), vec![6, 7], "{stem}");
        assert_eq!(has_key(parent, "/FT"), stem != "form_untyped", "{stem}: /FT only where it was: {parent}");
        for kid in [6, 7] {
            assert!(objs[&kid].contains("/Parent 5 0 R"), "{stem}: kid {kid}");
        }
        assert_eq!(refs_after(&objs[&3], "/Annots"), vec![6, 7], "{stem}: the page holds the family's widgets only");

        let back = Document::from_bytes(bytes.clone()).unwrap();
        assert_eq!(back.form().count(), 1, "{stem}");
        assert_eq!(back.form().get_by_name(name).unwrap().count(), 2, "{stem}");
    }
}

/// Anchor assertion `deleting_a_family_takes_its_widgets` (T4).
/// Measured: /Fields [X] and /Annots [X's widget].
#[test]
fn deleting_a_family_takes_its_widgets() {
    for (stem, name) in FAMILIES {
        let bytes = saved_after_deleting(stem, name);
        let objs = objects(&bytes);
        let annots = refs_after(&objs[&3], "/Annots");
        assert_eq!(annots.len(), 1, "{stem}: {annots:?}");
        assert!(objs[&annots[0]].contains("/T (X)"), "{stem}: the one left is X");
        let back = Document::from_bytes(bytes.clone()).unwrap();
        assert_eq!(back.form().count(), 1, "{stem}");
        assert!(back.form().get_by_name("X").is_some(), "{stem}");
    }
}

/// A root with no `/FT` anywhere beneath it. Measured: the canonical
/// counts it as an untyped field; this model cannot build a field
/// without a type and does not list it — declared. What both must do is
/// KEEP it: after another field is deleted it is still in `/Fields`,
/// unchanged, with its widgets on the page (T6).
#[test]
fn a_root_no_model_can_type_is_kept_unchanged() {
    let doc = Document::open(fixture("form_opaque")).unwrap();
    assert_eq!(doc.form().count(), 1, "declared: only X is modelled");

    let bytes = saved_after_deleting("form_opaque", "X");
    let objs = objects(&bytes);
    let form_id: u32 =
        objs[&1].split("/AcroForm ").nth(1).unwrap().split_whitespace().next().unwrap().parse().unwrap();
    assert_eq!(refs_after(&objs[&form_id], "/Fields"), vec![5]);
    // A deletion compacts the whole file, so "unchanged" is read off the
    // dictionary: the same entries, nothing added.
    let root = &objs[&5];
    assert!(root.contains("/T (Name)"), "{root}");
    assert_eq!(refs_after(root, "/Kids"), vec![6, 7]);
    for key in ["/FT", "/Rect", "/Subtype", "/P", "/Type", "/V"] {
        assert!(!has_key(root, key), "nothing added — {key} in {root}");
    }
    for kid in [6, 7] {
        assert!(objs[&kid].contains("/Parent 5 0 R"), "kid {kid}");
    }
    assert_eq!(refs_after(&objs[&3], "/Annots"), vec![6, 7]);
}

/// Anchor assertion `a_nested_field_is_found_and_edited_by_its_full_name`
/// (T7). Measured: Form["Name.First"] found, Form["First"] not;
/// HasField("Name.First") false, HasField("Name.First", true) true;
/// SetFieldLimit("Name.First", 5) true and /MaxLen 5 on that kid,
/// SetFieldLimit("First", 5) false; on a loaded root and a text family's
/// parent it applies as well (it answered false for every loaded field).
#[test]
fn a_nested_field_is_found_and_edited_by_its_full_name() {
    let doc = Document::open(fixture("form_kids")).unwrap();
    let form = doc.form();
    let first = form.get_by_name("Name.First").expect("found by its full name");
    assert_eq!((first.partial_name(), first.full_name(), first.value()), ("First", "Name.First", "Ada"));
    assert!(form.get_by_name("First").is_none(), "a partial name names nothing");
    assert_eq!(form.get_by_name("X").unwrap().full_name(), "X", "a root's full name is its own");
    assert!(form.has_field_by_name("Name") && !form.has_field_by_name("Name.First"), "roots only");
    assert!(form.has_field_searching_children("Name.First", true));
    assert!(!form.has_field_searching_children("Name.First", false));
    assert!(!form.has_field_searching_children("First", true));

    let out = common::unique_temp("ff_nested_limit.pdf");
    let mut editor = FormEditor::with_document_and_dest(doc, out.to_string_lossy().into_owned());
    assert!(editor.set_field_limit("Name.First", 5));
    assert!(!editor.set_field_limit("First", 5));
    // Measured on the same call: a loaded root and a text family's parent
    // take a limit too — /MaxLen 7 on X, /MaxLen 9 on Name.
    assert!(editor.set_field_limit("X", 7));
    assert!(editor.set_field_limit("Name", 9));
    editor.save().unwrap();
    let bytes = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    let objs = objects(&bytes);
    let kid = &objs[&6];
    assert!(kid.contains("/MaxLen 5") && kid.contains("/Parent 5 0 R") && kid.contains("/T (First)"), "{kid}");
    assert!(!objs[&7].contains("/MaxLen"), "only that kid");
    assert!(objs[&5].contains("/MaxLen 9"), "{}", objs[&5]);
    assert!(objs.values().any(|o| o.contains("/T (X)") && o.contains("/MaxLen 7")), "X carries its limit");
    let form_id: u32 =
        objs[&1].split("/AcroForm ").nth(1).unwrap().split_whitespace().next().unwrap().parse().unwrap();
    assert_eq!(refs_after(&objs[&form_id], "/Fields").len(), 2, "the kid is not promoted to a root");
    assert_eq!(refs_after(&objs[&form_id], "/Fields")[0], 5);
    assert_eq!(refs_after(&objs[&5], "/Kids"), vec![6, 7]);
}

/// Anchor assertion `deleting_a_nested_field_takes_it_out_of_the_family`
/// (T7). Measured: Name keeps one kid, the page two widgets; deleting by
/// the partial name finds nothing.
#[test]
fn deleting_a_nested_field_takes_it_out_of_the_family() {
    let bytes = saved_after_deleting("form_kids", "Name.First");
    let objs = objects(&bytes);
    assert_eq!(refs_after(&objs[&5], "/Kids"), vec![7]);
    let annots = refs_after(&objs[&3], "/Annots");
    assert_eq!(annots.len(), 2, "{annots:?}");
    assert_eq!(annots[0], 7);
    assert!(objs[&annots[1]].contains("/T (X)"));
    let back = Document::from_bytes(bytes).unwrap();
    assert_eq!(back.form().count(), 2);
    assert!(back.form().get_by_name("Name.First").is_none());
    assert!(back.form().get_by_name("Name.Last").is_some());

    let mut doc = Document::open(fixture("form_kids")).unwrap();
    doc.form_mut().delete_by_name("First");
    assert!(doc.form().get_by_name("Name.First").is_some(), "a partial name deletes nothing");
}

/// A form whose `/Fields` is an INDIRECT array is read — and so survives
/// a form edit. Read only as a direct array, the form looked empty and
/// the writer, which does resolve it, took every root for deleted.
#[test]
fn an_indirect_fields_array_is_read_and_kept() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/signature_embed/indirect_fields.pdf");
    let mut doc = Document::open(&src).unwrap();
    assert_eq!(doc.form().count(), 1);
    assert!(doc.form().get_by_name("Sig").is_some());
    doc.form_mut().delete_by_name("no such field");
    let out = common::unique_temp("ff_indirect_fields.pdf");
    doc.save_to(&out).unwrap();
    let back = Document::open(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    assert!(back.form().get_by_name("Sig").is_some(), "kept through the rewrite");
}

/// Fill `form_fill` with `values` (name → value), save, and return the
/// current object bodies.
fn filled(values: &[(&str, &str)]) -> HashMap<u32, String> {
    let mut doc = Document::open(fixture("form_fill")).unwrap();
    for (name, value) in values {
        doc.form_mut().get_by_name_mut(name).unwrap_or_else(|| panic!("{name}")).set_value(value.to_string());
    }
    let out = common::unique_temp(format!("ff_fill_{}.pdf", values.iter().map(|(n, v)| format!("{n}{v}")).collect::<String>()));
    doc.save_to(&out).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    objects(&bytes)
}

fn named<'a>(objs: &'a HashMap<u32, String>, t: &str) -> &'a str {
    objs.values().filter(|o| o.contains(&format!("/T ({t})"))).max_by_key(|o| o.len()).unwrap()
}

/// Anchor assertion `filling_a_loaded_form_moves_the_appearance_states`
/// (T8). Measured: Agree=Yes → /V /Yes /AS /Yes; Choice=A → /V /A, kids
/// /AS /A and /Off; X=hello → /V (hello); a state the checkbox has no
/// appearance for → /AS /Off.
#[test]
fn filling_a_loaded_form_moves_the_appearance_states() {
    let objs = filled(&[("Agree", "Yes"), ("Choice", "A"), ("X", "hello")]);
    let agree = named(&objs, "Agree");
    assert!(agree.contains("/V /Yes") && agree.contains("/AS /Yes"), "{agree}");
    assert!(objs[&5].contains("/V /A"), "{}", objs[&5]);
    assert!(objs[&6].contains("/AS /A") && objs[&7].contains("/AS /Off"), "{} / {}", objs[&6], objs[&7]);
    assert!(named(&objs, "X").contains("/V (hello)"));
    assert!(objs.values().any(|o| o.contains("/NeedAppearances true")), "a viewer is asked to build the text appearance");

    let objs = filled(&[("Agree", "Nope")]);
    let agree = named(&objs, "Agree");
    assert!(agree.contains("/V /Nope") && agree.contains("/AS /Off"), "{agree}");

    // The index indexer reaches the same field, and the change reaches
    // the file.
    let mut doc = Document::open(fixture("form_fill")).unwrap();
    doc.form_mut().get_mut(2).unwrap().set_value("Yes".into());
    assert_eq!(doc.form().get_by_name("Agree").unwrap().value(), "Yes");
    let out = common::unique_temp("ff_fill_by_index.pdf");
    doc.save_to(&out).unwrap();
    let objs = objects(&std::fs::read(&out).unwrap());
    let _ = std::fs::remove_file(&out);
    assert!(named(&objs, "Agree").contains("/AS /Yes"), "{}", named(&objs, "Agree"));
}

/// The `/Opt` a form-editor edit on `form_choice` leaves for `field`,
/// and the field's `/V`.
fn options_after(edit: impl FnOnce(&mut FormEditor), field: &str) -> (String, String) {
    let out = common::unique_temp(format!("ff_choice_{field}_{}.pdf", std::process::id()));
    let mut editor = FormEditor::with_document_and_dest(
        Document::open(fixture("form_choice")).unwrap(),
        out.to_string_lossy().into_owned(),
    );
    edit(&mut editor);
    editor.save().unwrap();
    let objs = objects(&std::fs::read(&out).unwrap());
    let _ = std::fs::remove_file(&out);
    let body = named(&objs, field).to_string();
    let opt = body.split("/Opt ").nth(1).unwrap();
    // Up to the bracket that closes /Opt.
    let mut depth = 0;
    let end = opt
        .char_indices()
        .find(|(_, c)| {
            match c {
                '[' => depth += 1,
                ']' => depth -= 1,
                _ => {}
            }
            depth == 0
        })
        .unwrap()
        .0;
    let v = body.split("/V ").nth(1).unwrap().split(" /").next().unwrap().to_string();
    (opt[..=end].split_whitespace().collect::<Vec<_>>().join(" ").replace("[ ", "[").replace(" ]", "]"), v)
}

/// Anchor assertion `editing_a_loaded_choice_fields_options` (T9).
/// Measured on the canonical's form editor, case by case.
#[test]
fn editing_a_loaded_choice_fields_options() {
    let cases: [(&str, &str, bool, &str, &str); 5] = [
        ("Combo", "C", true, "[(A) (B) (C)]", "(A)"),
        ("Combo", "A", false, "[(B)]", "(A)"),
        ("List", "Gamma", true, "[[(a) (Alpha)] [(b) (Beta)] (Gamma)]", "(b)"),
        ("List", "Beta", false, "[[(a) (Alpha)]]", "(b)"),
        ("List", "a", false, "[[(b) (Beta)]]", "(b)"),
    ];
    for (field, item, add, opt, v) in cases {
        let got = options_after(
            |e| if add { e.add_list_item(field, item) } else { e.del_list_item(field, item) },
            field,
        );
        assert_eq!(got, (opt.to_string(), v.to_string()), "{field} {} {item}", if add { "add" } else { "del" });
    }
}

/// A field's full name follows its partial name — measured: a new field
/// has none until it is named, then its partial name; a renamed root is
/// its new name; a renamed kid keeps its parent's prefix.
#[test]
fn the_full_name_follows_the_partial_name() {
    let mut doc = Document::open(fixture("form_kids")).unwrap();
    let mut fresh = TextBoxField::new(&doc);
    assert_eq!(fresh.full_name(), "");
    fresh.set_partial_name("Fresh".into());
    assert_eq!(fresh.full_name(), "Fresh");

    let form = doc.form_mut();
    form.get_by_name_mut("X").unwrap().set_partial_name("Y".into());
    form.get_by_name_mut("Name.First").unwrap().set_partial_name("Given".into());
    assert_eq!(form.get_by_name("Y").unwrap().full_name(), "Y");
    assert_eq!(form.get_by_name("Name.Given").unwrap().full_name(), "Name.Given");
    assert!(form.get_by_name("Name.First").is_none());

    // Renaming the family renames its children's full names.
    form.get_by_name_mut("Name").unwrap().set_partial_name("Person".into());
    assert!(form.get_by_name("Person.Given").is_some() && form.get_by_name("Person.Last").is_some());

    // And the rename reaches the file, in place.
    let out = common::unique_temp("ff_rename.pdf");
    doc.save_to(&out).unwrap();
    let back = Document::open(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    assert_eq!(back.form().get_by_name("Person.Given").unwrap().value(), "Ada");
    assert!(back.form().get_by_name("Y").is_some());
}

/// Anchor assertion `the_form_dictionary_and_its_text_survive_a_rewrite`
/// (T10). Measured: filling one field, the canonical writes the form
/// dictionary back with /DR, /CO, /SigFlags and /Q as they were, keeps
/// every field's number, and writes a non-ASCII value as UTF-16BE behind
/// FE FF. Read back through this crate the value looks right either way
/// — only the bytes show what another reader sees.
#[test]
fn the_form_dictionary_and_its_text_survive_a_rewrite() {
    let mut doc = Document::open(fixture("form_text")).unwrap();
    // A value another writer stored as UTF-16BE reads as its text.
    assert_eq!(doc.form().get_by_name("R").unwrap().value(), "Köln");
    doc.form_mut().get_by_name_mut("C").unwrap().set_value("Grüße".into());
    let out = common::unique_temp("ff_text_survives.pdf");
    doc.save_to(&out).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    let back = Document::open(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    let objs = objects(&bytes);

    let form = objs.values().filter(|o| o.contains("/Fields")).max_by_key(|o| o.len()).unwrap();
    for entry in ["/DR << /Font << /Helv 12 0 R /Cour 14 0 R >> >>", "/CO [ 6 0 R ]", "/SigFlags 1", "/Q 1"] {
        assert!(form.contains(entry), "the form dictionary lost {entry}: {form}");
    }
    // C is still object 6 — what /CO names — and the page lists it there.
    let c = objs.get(&6).unwrap();
    assert!(c.contains("/T (C)"), "object 6 is no longer C: {c}");
    assert!(c.contains(r"/V (\376\377\000G\000r\000\374\000\337\000e)"), "C's value is not UTF-16BE: {c}");
    let page = objs.get(&3).unwrap();
    assert!(page.contains("/Annots [ 5 0 R 6 0 R 7 0 R 8 0 R 9 0 R 10 0 R 11 0 R ]"), "{page}");
    assert_eq!(back.form().get_by_name("C").unwrap().value(), "Grüße");
    assert_eq!(back.form().get_by_name("R").unwrap().value(), "Köln");
}


/// The normal appearance `field` was saved with: its stream, whitespace
/// collapsed. `None` when it has none.
fn appearance<'a>(objs: &'a HashMap<u32, String>, field: &str) -> std::option::Option<&'a str> {
    let id: u32 = named(objs, field).split("/AP << /N ").nth(1)?.split(' ').next()?.parse().ok()?;
    objs.get(&id).map(String::as_str)
}

/// Anchor assertion `a_changed_text_value_gets_a_new_appearance` (T11).
/// The positions are the canonical's, measured on the same fixture.
#[test]
fn a_changed_text_value_gets_a_new_appearance() {
    let mut doc = Document::open(fixture("form_text")).unwrap();
    for (name, value) in [
        ("L", "hello"),
        ("C", "hello"),
        ("R", "hello"),
        ("M", "line one\nline two is a much longer line that has to wrap"),
        ("Comb", "abc"),
        ("Cour", "héllo (x)"),
    ] {
        doc.form_mut().get_by_name_mut(name).unwrap().set_value(value.into());
    }
    let out = common::unique_temp("ff_text_appearance.pdf");
    doc.save_to(&out).unwrap();
    let objs = objects(&std::fs::read(&out).unwrap());
    let _ = std::fs::remove_file(&out);
    let ap = |field: &str| appearance(&objs, field).unwrap_or_else(|| panic!("{field} has no appearance"));

    // The box, the form's fonts, the clip, and the /DA's colour and font.
    let c = ap("C");
    for part in [
        "/Subtype /Form /BBox [ 0 0 200.0 20.0 ]",
        "/Resources << /Font << /Helv 12 0 R /Cour 14 0 R >> >>",
        "/Tx BMC q 1 1 198 18 re W n BT 1 0 0 rg /Helv 10 Tf 89.44 ",
        "(hello) Tj ET Q EMC",
    ] {
        assert!(c.contains(part), "C lacks {part}: {c}");
    }
    // Right-aligned by the text's width.
    assert!(ap("R").contains("/Helv 12 Tf 172.656 "), "{}", ap("R"));
    // A comb centres each character in its own cell.
    let comb = ap("Comb");
    assert!(comb.contains("1 1 98 18 re") && comb.contains(" Tf 7.464 "), "{comb}");
    assert!(comb.contains("(a) Tj 19.6 0 Td (b) Tj 19.936 0 Td (c) Tj"), "{comb}");
    // A multiline field breaks at the line break and wraps at words, one
    // bounding box apart, from the top.
    let m = ap("M");
    assert!(m.contains(" 46.44 Td (line one) Tj "), "{m}");
    assert!(m.contains(" -11.56 Td (line two is a much longer line that has to) Tj "), "{m}");
    assert!(m.contains(" -11.56 Td (wrap) Tj "), "{m}");
    // The font's own encoding, escaped.
    let cour = ap("Cour");
    assert!(cour.contains(r"/Cour 12 Tf") && cour.contains(r"(h\351llo \(x\)) Tj"), "{cour}");
    // The appearance L had is replaced, not drawn under the new one.
    let l = ap("L");
    assert!(l.contains("(hello) Tj") && !l.contains("(old)"), "{l}");
    // A field whose value did not change keeps what it had: here, none.
    assert!(appearance(&objs, "Auto").is_none());
}

/// Declared against the canonical (T11): the form's /Q is the default
/// alignment of every field without its own (§12.7.2, Table 218) — the
/// canonical draws such a field at the left regardless. L and M, which
/// have none, are centred by form_text's /Q 1.
#[test]
fn a_field_without_its_own_alignment_takes_the_forms() {
    let mut doc = Document::open(fixture("form_text")).unwrap();
    doc.form_mut().get_by_name_mut("L").unwrap().set_value("hello".into());
    let out = common::unique_temp("ff_text_form_q.pdf");
    doc.save_to(&out).unwrap();
    let objs = objects(&std::fs::read(&out).unwrap());
    let _ = std::fs::remove_file(&out);
    // (200 - 12 × 2.112) / 2: "hello" is 2112 units wide in Helvetica.
    assert!(appearance(&objs, "L").unwrap().contains("/Helv 12 Tf 87.328 "));
}

/// A form with no /DR: the appearance defines the font /DA names, as a
/// standard Type1 font, in its own resources.
#[test]
fn an_appearance_defines_a_font_the_form_does_not() {
    let objs = filled(&[("X", "hello")]);
    let x = appearance(&objs, "X").unwrap();
    assert!(x.contains("/Helv << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"), "{x}");
    assert!(x.contains("(hello) Tj"), "{x}");
}

/// Anchor assertion `a_shared_text_field_changes_every_widget` (T12).
/// The positions are the canonical's, measured on the same fixture.
#[test]
fn a_shared_text_field_changes_every_widget() {
    let mut doc = Document::open(fixture("form_shared")).unwrap();
    doc.form_mut().get_by_name_mut("Shared").unwrap().set_value("hello".into());
    let out = common::unique_temp("ff_shared_appearance.pdf");
    doc.save_to(&out).unwrap();
    let objs = objects(&std::fs::read(&out).unwrap());
    let _ = std::fs::remove_file(&out);
    assert!(named(&objs, "Shared").contains("/V (hello)"), "{}", named(&objs, "Shared"));
    let widget_ap = |widget: u32| {
        let body = &objs[&widget];
        let id: u32 = body
            .split("/AP << /N ")
            .nth(1)
            .unwrap_or_else(|| panic!("widget {widget} has no /AP: {body}"))
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        objs[&id].clone()
    };
    // The field's /DA, at the first widget's size; the old appearance is
    // replaced.
    let first = widget_ap(6);
    assert!(first.contains("/BBox [ 0 0 200.0 20.0 ]"), "{first}");
    assert!(first.contains("BT 0 g /Helv 12 Tf 2 ") && first.contains("(hello) Tj"), "{first}");
    assert!(!first.contains("(old)"), "{first}");
    // The second widget's own /DA and /Q: red, 10 pt, right-aligned.
    let second = widget_ap(7);
    assert!(second.contains("/BBox [ 0 0 100.0 40.0 ]"), "{second}");
    assert!(second.contains("BT 1 0 0 rg /Helv 10 Tf 76.88 "), "{second}");

    // Another field changed: the shared field's widgets keep theirs.
    let mut doc = Document::open(fixture("form_shared")).unwrap();
    doc.form_mut().get_by_name_mut("X").unwrap().set_value("y".into());
    let out = common::unique_temp("ff_shared_untouched.pdf");
    doc.save_to(&out).unwrap();
    let objs = objects(&std::fs::read(&out).unwrap());
    let _ = std::fs::remove_file(&out);
    assert!(objs[&6].contains("/AP << /N 10 0 R >>"), "{}", objs[&6]);
    assert!(!objs[&7].contains("/AP"), "{}", objs[&7]);
}

/// Anchor assertion `a_built_radio_group_is_a_family_of_its_options`
/// (T13), measured on the canonical: a radio group built with option
/// rectangles is a field with `/Opt` and `/Kids`, and one widget per
/// option at the option's rectangle, with an `/Off` state and one of its
/// own. Reading the group back by name finds it either way — only the
/// bytes tell a family from one merged widget at an empty rectangle.
#[test]
fn a_built_radio_group_is_a_family_of_its_options() {
    let rects = [("monthly", [160.0, 510.0, 176.0, 526.0]), ("yearly", [260.0, 510.0, 276.0, 526.0])];
    let mut doc = Document::new();
    let page = doc.pages().add();
    let mut plan = RadioButtonField::from_page(&page);
    plan.set_partial_name("plan".into());
    for (name, [llx, lly, urx, ury]) in rects {
        plan.add_option_at(name.into(), Rectangle::new(llx, lly, urx, ury, false));
    }
    plan.set_value("yearly".into());
    doc.form_mut().add(Box::new(plan));
    let out = common::unique_temp("ff_built_radio.pdf");
    doc.save_to(&out).unwrap();
    let objs = objects(&std::fs::read(&out).unwrap());

    let field = objs.values().filter(|o| o.contains("/T (plan)")).max_by_key(|o| o.len()).expect("the group");
    assert!(field.contains("/FT /Btn") && field.contains("/V /yearly"), "{field}");
    assert!(field.contains("/Opt [ (monthly) (yearly) ]"), "{field}");
    assert!(!field.contains("/Subtype") && !field.contains("/Rect"), "the group is a field, not a widget: {field}");
    let kids = refs_after(field, "/Kids");
    assert_eq!(kids.len(), 2, "one widget per option: {field}");
    for (kid, (name, [llx, lly, urx, ury])) in kids.iter().zip(rects) {
        let w = &objs[kid];
        assert!(w.contains("/Subtype /Widget"), "{w}");
        assert!(w.contains(&format!("/Rect [ {llx:.1} {lly:.1} {urx:.1} {ury:.1} ]")), "{name}: {w}");
        assert!(w.contains("/N << /Off ") && w.contains(&format!("/{name} ")), "{name}: its own ON state and /Off: {w}");
        let shown = if name == "yearly" { "/AS /yearly" } else { "/AS /Off" };
        assert!(w.contains(shown), "{name}: {w}");
    }
    let annots: Vec<u32> = objs.values().filter(|o| o.contains("/Type /Page ")).flat_map(|p| refs_after(p, "/Annots")).collect();
    for kid in &kids {
        assert!(annots.contains(kid), "the page lists widget {kid}");
    }
    let field_id = objs.iter().find(|(_, o)| o.contains("/T (plan)") && o.contains("/Kids")).map(|(id, _)| *id).unwrap();
    assert!(!annots.contains(&field_id), "the page does not list the field");

    // Read back it is a family: the value holds, and filling it moves
    // the kids' /AS (T5).
    let mut back = Document::open(&out).unwrap();
    assert_eq!(back.form().get_by_name("plan").unwrap().value(), "yearly");
    back.form_mut().get_by_name_mut("plan").unwrap().set_value("monthly".into());
    let again = common::unique_temp("ff_built_radio_again.pdf");
    back.save_to(&again).unwrap();
    let objs = objects(&std::fs::read(&again).unwrap());
    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_file(&again);
    assert!(objs[&kids[0]].contains("/AS /monthly"), "{}", objs[&kids[0]]);
    assert!(objs[&kids[1]].contains("/AS /Off"), "{}", objs[&kids[1]]);
}
