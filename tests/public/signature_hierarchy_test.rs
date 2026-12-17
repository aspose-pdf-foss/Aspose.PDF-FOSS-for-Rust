//! A signature field WHEREVER THE FORM PUTS IT — `signature_embed` trap 13
//! and `signature_remove` trap 8, measured on the canonical.
//!
//! Three hand-assembled forms (`fixtures/signature_embed/generate_nested.py`):
//! a blank signature field under a parent with `/FT` on the kid, the same
//! with `/FT` inherited from the parent, and a top-level one under an
//! INDIRECT `/Fields`. This crate signed all three and its own reader then
//! found none. Every part that walks the form is checked here: the
//! reader, the verifier, the blank-field list, the signer's refusals, the
//! removal, and the refusal to rewrite a signed document.

#[path = "../common/mod.rs"]
mod common;

use aspose_pdf_foss::*;
use std::path::{Path, PathBuf};

fn fixture(stem: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/signature_embed/{stem}.pdf"))
}

/// (fixture, the field's fully qualified name)
const CASES: [(&str, &str); 3] =
    [("nested_ft_on_kid", "Parent.Sig"), ("nested_ft_inherited", "Parent.Sig"), ("indirect_fields", "Sig")];

fn signature() -> PKCS7Detached {
    PKCS7Detached::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD)
}

fn facade(path: &Path) -> PdfFileSignature {
    PdfFileSignature::with_document(Document::open(path).unwrap())
}

/// Run `act` on a facade over `src`, save to a fresh file.
fn run(src: &Path, label: &str, act: impl FnOnce(&mut PdfFileSignature)) -> (PathBuf, Result<(), Error>) {
    let out = common::unique_temp(format!("sh_{label}.pdf"));
    let _ = std::fs::remove_file(&out);
    let mut s = PdfFileSignature::with_document_and_output(Document::open(src).unwrap(), out.to_string_lossy().into_owned());
    act(&mut s);
    let r = s.save();
    (out, r)
}

fn signed(stem: &str, name: &str) -> PathBuf {
    let (out, r) = run(&fixture(stem), &format!("signed_{stem}"), |s| s.sign(name, "r", "c", "l", &signature()));
    r.unwrap_or_else(|e| panic!("{stem}: {e}"));
    out
}

/// The blank field is listed by its full name — and a parent that only
/// carries the inherited /FT is not a field of its own to sign. (The
/// canonical lists the partial name, and the parent too: declared.)
#[test]
fn the_blank_field_is_listed_by_its_full_name() {
    for (stem, name) in CASES {
        let s = facade(&fixture(stem));
        assert_eq!(s.get_blank_sign_names(), vec![name.to_string()], "{stem}");
        assert!(s.get_sign_names(false).is_empty(), "{stem}");
    }
}

/// Signed by its full name, the signature is read back under it, and
/// verifies. Measured: the canonical verifies the indirect-/Fields case
/// VALID, and cannot verify a nested one at all (declared).
#[test]
fn a_signature_anywhere_in_the_form_is_read_back_and_verifies() {
    for (stem, name) in CASES {
        let out = signed(stem, name);
        let s = facade(&out);
        assert_eq!(s.get_sign_names(false), vec![name.to_string()], "{stem}");
        assert!(s.get_blank_sign_names().is_empty(), "{stem}");
        assert!(s.verify_signature(name), "{stem}");
        assert_eq!(s.get_reason(name), "r", "{stem}");
        let sn = s.get_signature_names(false);
        assert_eq!((sn[0].name.as_str(), sn[0].full_name.as_str()), ("Sig", name), "{stem}");
        let _ = std::fs::remove_file(&out);
    }
}

/// The partial name of a nested field does not name it, and the parent
/// that only holds children cannot be signed.
#[test]
fn a_partial_name_and_a_parent_are_refused() {
    let (out, r) = run(&fixture("nested_ft_on_kid"), "partial", |s| s.sign("Sig", "r", "c", "l", &signature()));
    assert!(format!("{}", r.unwrap_err()).contains("form field not found"));
    assert!(!out.exists());
    let (out, r) = run(&fixture("nested_ft_inherited"), "parent", |s| s.sign("Parent", "r", "c", "l", &signature()));
    assert!(format!("{}", r.unwrap_err()).contains("has child fields"));
    assert!(!out.exists());
}

/// Every `N G R` in an uncompressed file whose object `N G obj` is not
/// in it.
fn dangling_references(bytes: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(bytes);
    let tokens: Vec<&str> = text.split(|c: char| c.is_whitespace() || "[]<>/()".contains(c)).filter(|t| !t.is_empty()).collect();
    let is_num = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    let (mut defined, mut used) = (std::collections::HashSet::new(), Vec::new());
    for w in tokens.windows(3) {
        if is_num(w[0]) && is_num(w[1]) {
            match w[2] {
                "obj" => {
                    defined.insert(format!("{} {}", w[0], w[1]));
                }
                "R" => used.push(format!("{} {}", w[0], w[1])),
                _ => {}
            }
        }
    }
    assert!(!defined.is_empty(), "CONTROL: the file has objects to check against");
    used.into_iter().filter(|r| !defined.contains(r)).collect()
}

/// Measured: the canonical removes a nested signature by its full name
/// and one under an indirect /Fields by its name, and RemoveSignatures
/// removes both; the parent stays — and with /FT /Sig on it, is then
/// listed as a blank signature field, as on the canonical.
#[test]
fn a_signature_anywhere_in_the_form_can_be_removed() {
    for (stem, name) in CASES {
        let src = signed(stem, name);
        let label = stem.to_string();
        for (how, act) in [
            ("one", Box::new(move |s: &mut PdfFileSignature| s.remove_signature(name)) as Box<dyn FnOnce(&mut PdfFileSignature)>),
            ("all", Box::new(|s: &mut PdfFileSignature| s.remove_signatures())),
        ] {
            let (out, r) = run(&src, &format!("rm_{how}_{label}"), act);
            r.unwrap_or_else(|e| panic!("{label} {how}: {e}"));
            let s = facade(&out);
            assert!(s.get_sign_names(false).is_empty(), "{label} {how}");
            // The field goes. Where /FT /Sig sat on the parent, the parent
            // stays and, childless, is a blank signature field itself —
            // as the canonical lists it after the same removal.
            let blank: Vec<String> = if label == "nested_ft_inherited" { vec!["Parent".into()] } else { vec![] };
            assert_eq!(s.get_blank_sign_names(), blank, "{label} {how}");
            let bytes = std::fs::read(&out).unwrap();
            assert!(!bytes.windows(10).any(|w| w == b"/ByteRange"), "{label} {how}: no signature bytes left");
            // The field is taken out of the array that LISTS it — the
            // parent's /Kids, or the array an indirect /Fields names. Left
            // there, it is a reference to nothing, which a reader skips in
            // silence and the assertions above cannot see.
            let dangling = dangling_references(&bytes);
            assert!(dangling.is_empty(), "{label} {how}: references to no object: {dangling:?}");
            let _ = std::fs::remove_file(&out);
        }
        let _ = std::fs::remove_file(&src);
    }
}

/// A rewrite would void the signature, so it is refused — which needs
/// the signature to be FOUND first.
#[test]
fn a_rewrite_of_a_document_signed_anywhere_in_the_form_is_refused() {
    for (stem, name) in CASES {
        let src = signed(stem, name);
        let doc = Document::open(&src).unwrap();
        doc.pages().get(1).unwrap().annotations().delete_all();
        let out = common::unique_temp(format!("sh_rewrite_{stem}.pdf"));
        let err = doc.save_to(&out).expect_err("must refuse");
        assert!(format!("{err}").contains(name), "{stem}: the refusal names {name}: {err}");
        let _ = std::fs::remove_file(&src);
    }
}
