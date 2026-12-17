// Hand-authored gate driver — the facade half of the
// `signature_remove` gate.
//
// EVERY ASSERTION THAT MATTERS IS ON THE SAVED BYTES. The anchor's
// trap 1 is precisely a case where a model-level reader and the file
// disagree: the canonical's default removal reports the field gone
// while the signature's 16 KB `/Contents` is still in the document,
// and its own names reader then reads that orphan back. A gate that
// trusted a reader would have recorded the orphan as a clean removal.

use aspose_pdf_foss::{Document, PdfFileSignature};
use std::path::{Path, PathBuf};

#[path = "../common/mod.rs"]
mod common;

fn signed() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/signature_remove/one_signature.pdf")
}

fn usage_rights() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/signature_remove/usage_rights.pdf")
}

/// The saved bytes after `edit` has been applied to the signed fixture.
fn after(label: &str, edit: impl FnOnce(&mut PdfFileSignature)) -> Vec<u8> {
    let out = common::unique_temp(format!("sigrm_{label}.pdf"));
    {
        let mut sig = PdfFileSignature::with_document_and_output(
            Document::open(signed()).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        edit(&mut sig);
        sig.save().unwrap_or_else(|e| panic!("{label}: save failed: {e}"));
    }
    std::fs::read(&out).expect("read saved")
}

/// The longest opaque run in the file — the signature's `/Contents`
/// blob is 16 KB of hex, so its presence or absence is unmistakable.
fn longest_blob(bytes: &[u8]) -> usize {
    let mut best = 0;
    let mut run = 0;
    for b in bytes {
        if b.is_ascii_alphanumeric() {
            run += 1;
            best = best.max(run);
        } else {
            run = 0;
        }
    }
    best
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn the_fixture_really_carries_a_signature() {
    let src = std::fs::read(signed()).unwrap();
    let t = text(&src);
    assert!(t.contains("/ByteRange"), "a byte range");
    assert!(t.contains("/FT /Sig") || t.contains("/FT/Sig"), "a signature field");
    assert!(longest_blob(&src) > 10_000, "and a 16 KB contents blob");
    let reader = PdfFileSignature::with_document(Document::open(signed()).unwrap());
    assert!(reader.contains_signature());
    assert_eq!(reader.get_sign_names(false), vec!["Signature1".to_string()]);
}

/// The one-argument form is the CLEAN removal — a declared divergence
/// from a canonical that leaves the blob behind.
#[test]
fn removing_by_name_takes_the_field_and_the_bytes() {
    let out = after("by_name", |s| s.remove_signature("Signature1"));
    let t = text(&out);
    assert!(!t.contains("/ByteRange"), "the byte range is gone");
    // NOT a blanket `/Contents` check: a PAGE carries one too, and
    // asserting its absence would demand the page lose its content
    // stream. The blob below is what distinguishes a signature's.
    assert!(!t.contains("/SubFilter"), "and the signature dictionary");
    assert!(
        longest_blob(&out) < 1_000,
        "and the 16 KB blob: longest run is {}",
        longest_blob(&out)
    );
    assert!(!t.contains("Signature1"), "and the field's name");
}

/// With the field kept, a BLANK signature field survives and the
/// signature's own entries do not.
#[test]
fn keeping_the_field_leaves_it_blank() {
    let out = after("blank", |s| s.remove_signature_with_field("Signature1", false));
    let t = text(&out);
    assert!(t.contains("Signature1"), "the field survives, by name");
    assert!(
        t.contains("/FT /Sig") || t.contains("/FT/Sig"),
        "and it is still a signature field"
    );
    assert!(!t.contains("/ByteRange"), "but the signature's entries are gone");
    assert!(longest_blob(&out) < 1_000, "and so is the blob");

    let reader = PdfFileSignature::with_document(Document::from_bytes(out).unwrap());
    assert!(!reader.contains_signature(), "no signature in the document");
    assert_eq!(
        reader.get_blank_sign_names(),
        vec!["Signature1".to_string()],
        "and the field reports as BLANK"
    );
}

#[test]
fn removing_the_field_explicitly_matches_the_one_argument_form() {
    let a = after("with_field", |s| s.remove_signature_with_field("Signature1", true));
    let b = after("by_name_again", |s| s.remove_signature("Signature1"));
    assert_eq!(a, b, "the default IS the field-removing form on this track");
}

/// Measured byte-identical on a one-signature document, and the test
/// says no more than that — see the anchor's trap 6.
#[test]
fn remove_all_matches_removing_the_only_one() {
    let all = after("all", |s| s.remove_signatures());
    let one = after("one", |s| s.remove_signature_with_field("Signature1", true));
    assert_eq!(all, one);
}

#[test]
fn the_result_is_one_revision() {
    let out = after("revision", |s| s.remove_signature("Signature1"));
    let t = text(&out);
    assert_eq!(t.matches("startxref").count(), 1, "one cross-reference section");
    assert_eq!(t.matches("%%EOF").count(), 1, "one revision");
    // And the source is not embedded whole, which an append would do.
    let src = std::fs::read(signed()).unwrap();
    assert!(
        !out.windows(src.len().min(out.len())).any(|w| w == &src[..]),
        "a rewrite, not an append"
    );
}

#[test]
fn a_missing_name_and_an_empty_name_are_both_refused() {
    for (label, name) in [("missing", "NoSuchSig"), ("empty", "")] {
        let out = common::unique_temp(format!("sigrm_refuse_{label}.pdf"));
        let mut sig = PdfFileSignature::with_document_and_output(
            Document::open(signed()).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        sig.remove_signature(name);
        let result = sig.save();
        assert!(result.is_err(), "{label} must be refused");
        let message = format!("{}", result.unwrap_err());
        assert!(
            message.contains("no signature field"),
            "{label}: the refusal should name what was not found, said {message:?}"
        );
        assert!(!out.exists(), "{label}: nothing may be written");
    }
}

#[test]
fn the_document_still_opens_and_keeps_its_page() {
    let out = after("reopen", |s| s.remove_signature("Signature1"));
    let doc = Document::from_bytes(out).expect("the rewritten document opens");
    assert_eq!(doc.pages().count(), 1, "and keeps its page");
}

// ---- usage rights, from the specification rather than measurement ----

#[test]
fn usage_rights_are_read_and_removed() {
    let src = std::fs::read(usage_rights()).unwrap();
    assert!(text(&src).contains("/UR3"), "the hand-authored fixture carries /UR3");

    let reader = PdfFileSignature::with_document(Document::open(usage_rights()).unwrap());
    assert!(
        reader.contains_usage_rights(),
        "and the reader sees them — it used to return a constant false"
    );

    let out = common::unique_temp("sigrm_ur.pdf");
    {
        let mut sig = PdfFileSignature::with_document_and_output(
            Document::open(usage_rights()).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        sig.remove_usage_rights();
        sig.save().expect("save");
    }
    let after_bytes = std::fs::read(&out).unwrap();
    let t = text(&after_bytes);
    assert!(!t.contains("/UR3"), "the usage rights are gone");
    assert!(!t.contains("/Perms"), "and /Perms with them, since nothing else was in it");

    let reader = PdfFileSignature::with_document(Document::from_bytes(after_bytes).unwrap());
    assert!(!reader.contains_usage_rights());
}

/// Removing usage rights is NOT removing a signature — the measured
/// behaviour on a signed document.
///
/// AND IT MUST NOT REWRITE when there is nothing to remove. A rewrite
/// moves every byte, so a surviving signature's `/ByteRange` would
/// stop describing the file: the signature would be intact to look at
/// and broken to verify. The assertion is therefore byte-identity.
#[test]
fn removing_usage_rights_from_a_document_without_them_changes_nothing() {
    let out = after("ur_on_signed", |s| s.remove_usage_rights());
    let src = std::fs::read(signed()).unwrap();
    assert_eq!(out, src, "byte-identical: no rewrite, so the signature still verifies");

    let reader = PdfFileSignature::with_document(Document::from_bytes(out).unwrap());
    assert!(reader.contains_signature(), "the document still has its signature");
    assert!(
        reader.verify_signature("Signature1"),
        "and it still VERIFIES, which a rewrite would have broken"
    );
}

// ---- several signatures ---------------------------------------
//
// Removing ONE of two signatures by rewrite voids the survivor — on the
// canonical too, which reports it INVALID, silently, measured. Removal
// refuses when a signature would be left behind, and names it. Removing
// them ALL leaves nothing to void.

fn two() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/signature_remove/two_signatures.pdf")
}

#[test]
fn removing_one_of_two_signatures_is_refused_and_names_the_survivor() {
    let reader = PdfFileSignature::with_document(Document::open(two()).unwrap());
    let mut names = reader.get_sign_names(false);
    names.sort();
    assert_eq!(names, vec!["Sig_second".to_string(), "Signature1".to_string()], "CONTROL");

    let before = std::fs::read(two()).unwrap();
    for (remove, survivor) in [("Sig_second", "Signature1"), ("Signature1", "Sig_second")] {
        let out = common::unique_temp(format!("sigrm_one_of_two_{remove}.pdf"));
        let mut sig = PdfFileSignature::with_document_and_output(
            Document::open(two()).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        sig.remove_signature(remove);
        let err = sig.save().expect_err("must refuse");
        let message = format!("{err}");
        assert!(message.contains(survivor), "the refusal names {survivor}: {message}");
        assert!(!out.exists(), "nothing is written");
    }
    assert_eq!(std::fs::read(two()).unwrap(), before, "the source is untouched");
}

#[test]
fn removing_all_signatures_from_a_multiply_signed_document_works() {
    let out = common::unique_temp("sigrm_all_of_two.pdf");
    {
        let mut sig = PdfFileSignature::with_document_and_output(
            Document::open(two()).unwrap(),
            out.to_string_lossy().into_owned(),
        );
        sig.remove_signatures();
        sig.save().expect("removing every signature leaves nothing to void");
    }
    let reader = PdfFileSignature::with_document(Document::open(&out).unwrap());
    assert!(!reader.contains_signature());
    assert!(reader.get_sign_names(false).is_empty());
    let t = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();
    assert!(!t.contains("/ByteRange"), "both signatures' bytes left the file");
}
