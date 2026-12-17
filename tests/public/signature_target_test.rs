//! WHICH field a signature goes into — `signature_embed.yaml` traps 7
//! and 8, both measured on the canonical.
//!
//! A NAME selects a signature field already in the document, and it is
//! signed in place; an absent name, or an already-signed field, refuses.
//! Creating a field is `sign_on_page`, which names it `Signature<k>`.
//! Each test below states the canonical's verdict it reproduces.

#[path = "../common/mod.rs"]
mod common;

use aspose_pdf_foss::*;
use std::path::{Path, PathBuf};

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(rel)
}
/// Two pages; a BLANK signature field "Blank" on page 2 at 100,200,300,260.
fn blank() -> PathBuf {
    fixture("signature_embed/blank_field_on_page2.pdf")
}
fn signed() -> PathBuf {
    fixture("signature_remove/one_signature.pdf")
}
fn plain(label: &str) -> PathBuf {
    let p = common::unique_temp(format!("st_plain_{label}.pdf"));
    let d = Document::new();
    d.pages().add();
    d.pages().add();
    d.save_to(&p).unwrap();
    p
}

/// Run `act` on a facade over `src`, save to a fresh file.
fn run(src: &Path, label: &str, act: impl FnOnce(&mut PdfFileSignature)) -> (PathBuf, Result<(), Error>) {
    let out = common::unique_temp(format!("st_{label}.pdf"));
    let _ = std::fs::remove_file(&out);
    let mut s = PdfFileSignature::with_document_and_output(
        Document::open(src).unwrap(),
        out.to_string_lossy().into_owned(),
    );
    act(&mut s);
    let r = s.save();
    (out, r)
}

/// Every form field's name and rectangle.
fn fields(path: &Path) -> Vec<(String, [f64; 4])> {
    let d = Document::open(path).unwrap();
    d.form()
        .fields()
        .iter()
        .map(|f| {
            let r = f.rect();
            (f.partial_name().to_string(), [r.llx(), r.lly(), r.urx(), r.ury()])
        })
        .collect()
}

fn page_widgets(path: &Path, page: usize) -> usize {
    let d = Document::open(path).unwrap();
    let p = d.pages().get(page).unwrap();
    p.annotations().count()
}

fn verifies(path: &Path, name: &str) -> bool {
    PdfFileSignature::with_document(Document::open(path).unwrap()).verify_signature(name)
}

fn refused(src: &Path, out: &Path, r: Result<(), Error>, says: &str) {
    let before = std::fs::read(src).unwrap();
    let e = r.expect_err("must refuse");
    assert!(format!("{e}").contains(says), "the refusal says {says:?}: {e}");
    assert!(!out.exists(), "nothing is written");
    assert_eq!(std::fs::read(src).unwrap(), before, "the source is untouched");
}

const BLANK_RECT: [f64; 4] = [100.0, 200.0, 300.0, 260.0];
const INVISIBLE: [f64; 4] = [0.0; 4];

// ---- T7: a name selects an existing, empty field ----------------------

#[test]
fn a_name_signs_the_existing_blank_field_in_place() {
    assert_eq!(fields(&blank()), vec![("Blank".to_string(), BLANK_RECT)], "CONTROL");
    let src = std::fs::read(blank()).unwrap();
    type Act = Box<dyn FnOnce(&mut PdfFileSignature)>;
    let calls: Vec<(&str, Act)> = vec![
        ("sign", Box::new(|s| s.sign("Blank", "r", "c", "l", &PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD)))),
        ("sign_simple", Box::new(|s| s.sign_simple("Blank", &PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD)))),
        (
            "certify",
            Box::new(|s| {
                s.certify("Blank", &DocMDPSignature::new(&PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD), DocMDPAccessPermissions::FillingInForms))
            }),
        ),
    ];
    for (label, act) in calls {
        let (out, r) = run(&blank(), &format!("inplace_{label}"), act);
        r.unwrap_or_else(|e| panic!("{label}: {e}"));
        // Canonical: still one field "Blank", page 2, same rect; VALID.
        assert_eq!(fields(&out), vec![("Blank".to_string(), BLANK_RECT)], "{label}: one field, in place");
        assert_eq!((page_widgets(&out, 1), page_widgets(&out, 2)), (0, 1), "{label}: still on page 2");
        assert!(verifies(&out, "Blank"), "{label}: and it verifies");
        assert!(std::fs::read(&out).unwrap().starts_with(&src), "{label}: appended, not rewritten");
    }
}

#[test]
fn an_absent_name_refuses_with_or_without_a_form() {
    // Canonical: "Form field not found : Nope", both cases.
    let (out, r) = run(&blank(), "absent_with_form", |s| s.sign("Nope", "r", "c", "l", &PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD)));
    refused(&blank(), &out, r, "form field not found: Nope");
    let src = plain("absent");
    let (out, r) = run(&src, "absent_no_form", |s| s.sign("Nope", "r", "c", "l", &PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD)));
    refused(&src, &out, r, "form field not found: Nope");
    let (out, r) = run(&src, "absent_certify", |s| {
        s.certify("Nope", &DocMDPSignature::new(&PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD), DocMDPAccessPermissions::FillingInForms))
    });
    refused(&src, &out, r, "form field not found: Nope");
}

#[test]
fn an_already_signed_field_refuses() {
    // Canonical: "...signature field is not empty."
    let (out, r) = run(&signed(), "already_signed", |s| s.sign("Signature1", "r", "c", "l", &PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD)));
    refused(&signed(), &out, r, "is not empty");
}

#[test]
fn a_field_of_another_type_refuses() {
    // Not measured on the canonical — the anchor says so — but by the
    // same reading the name must select a SIGNATURE field.
    let src = common::unique_temp("st_textfield_src.pdf");
    {
        let mut d = Document::new();
        d.pages().add();
        let page = d.pages().get(1).unwrap();
        let mut f = TextBoxField::on_page(&page, Rectangle::new(10.0, 10.0, 100.0, 30.0, true));
        f.set_partial_name("name".into());
        d.form_mut().add(Box::new(f));
        d.save_to(&src).unwrap();
    }
    let (out, r) = run(&src, "textfield", |s| s.sign("name", "r", "c", "l", &PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD)));
    refused(&src, &out, r, "not a signature field");
}

// ---- T8: creating a field is sign_on_page -----------------------------

fn rect() -> Rectangle {
    // Canonical Rectangle(10, 20, 100, 40) — x, y, width, height — came
    // out as [10 20 110 60]; this crate's Rectangle is those corners.
    Rectangle::new(10.0, 20.0, 110.0, 60.0, true)
}

#[test]
fn sign_on_page_creates_signature1_where_asked() {
    let src = plain("create");
    let (out, r) = run(&src, "create_p1", |s| s.sign_on_page(1, "r", "c", "l", true, &rect(), &PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD)));
    r.unwrap();
    assert_eq!(fields(&out), vec![("Signature1".to_string(), [10.0, 20.0, 110.0, 60.0])]);
    assert_eq!((page_widgets(&out, 1), page_widgets(&out, 2)), (1, 0));
    assert!(verifies(&out, "Signature1"));

    // Page 2 of the blank-field document: beside "Blank", not in it.
    let (out, r) = run(&blank(), "create_p2", |s| s.sign_on_page(2, "r", "c", "l", true, &rect(), &PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD)));
    r.unwrap();
    let mut got = fields(&out);
    got.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(got, vec![("Blank".to_string(), BLANK_RECT), ("Signature1".to_string(), [10.0, 20.0, 110.0, 60.0])]);
    assert_eq!(page_widgets(&out, 2), 2);
    assert!(verifies(&out, "Signature1"));
}

#[test]
fn an_invisible_signature_has_a_zero_widget_on_its_page() {
    let src = plain("invisible");
    let (out, r) = run(&src, "invisible", |s| s.sign_on_page(1, "r", "c", "l", false, &rect(), &PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD)));
    r.unwrap();
    assert_eq!(fields(&out), vec![("Signature1".to_string(), INVISIBLE)]);
    assert_eq!(page_widgets(&out, 1), 1, "an invisible signature still has a widget");
    assert!(verifies(&out, "Signature1"));
}

#[test]
fn the_created_name_is_the_smallest_free_signature_k() {
    // Canonical: Signature2 when Signature1 exists — on our own output
    // and on an already signed document.
    let src = plain("twice");
    let (once, r) = run(&src, "twice_1", |s| s.sign_on_page(1, "r", "c", "l", true, &rect(), &PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD)));
    r.unwrap();
    for (input, label) in [(once, "twice_2"), (signed(), "on_signed")] {
        let (out, r) = run(&input, label, |s| s.sign_on_page(1, "r", "c", "l", true, &rect(), &PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD)));
        r.unwrap();
        let mut names: Vec<String> = fields(&out).into_iter().map(|f| f.0).collect();
        names.sort();
        assert_eq!(names, vec!["Signature1".to_string(), "Signature2".to_string()], "{label}");
        assert!(verifies(&out, "Signature1") && verifies(&out, "Signature2"), "{label}: both VALID");
    }
}

#[test]
fn a_page_that_does_not_exist_refuses() {
    // Canonical: IndexOutOfRangeException "[1..n]" for 0 and past the end.
    let src = plain("pages");
    for page in [0, 3, -1] {
        let (out, r) = run(&src, &format!("page_{page}"), |s| {
            s.sign_on_page(page, "r", "c", "l", true, &rect(), &PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD))
        });
        refused(&src, &out, r, "[1..2]");
    }
}

#[test]
fn certify_on_page_creates_the_same_way() {
    let src = plain("certify");
    let (out, r) = run(&src, "certify_create", |s| {
        s.certify_on_page(
            1,
            "r",
            "c",
            "l",
            true,
            &rect(),
            &DocMDPSignature::new(&PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD), DocMDPAccessPermissions::FillingInForms),
        )
    });
    r.unwrap();
    assert_eq!(fields(&out), vec![("Signature1".to_string(), [10.0, 20.0, 110.0, 60.0])]);
    assert!(verifies(&out, "Signature1"));
}
