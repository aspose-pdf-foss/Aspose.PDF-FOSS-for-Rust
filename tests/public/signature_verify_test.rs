//! `verify_signature` verifies — `pkcs7_verify.yaml`.
//!
//! Presence and whole-document coverage are not verification: a
//! signature over content with one bit flipped has both. Each fixture's
//! verdict is the one BOTH independent verifiers gave, measured: the
//! canonical's `VerifySignature`, and
//! `openssl cms -verify -binary -noverify`. The fixtures are hand-made
//! from this crate's own signed file.

use aspose_pdf_foss::*;
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pkcs7_verify").join(name)
}

fn verify(name: &str, field: &str) -> bool {
    PdfFileSignature::with_document(Document::open(fixture(name)).unwrap()).verify_signature(field)
}

#[test]
fn a_valid_signature_verifies() {
    assert!(verify("valid.pdf", "Signature1"));
}

#[test]
fn one_flipped_bit_inside_the_range_fails() {
    // `12 Tf` -> `12!Tf` in a content stream. Canonical: INVALID.
    let reader = PdfFileSignature::with_document(Document::open(fixture("tampered_inside_range.pdf")).unwrap());
    assert!(reader.contains_signature(), "CONTROL: the signature is still there");
    assert!(reader.covers_whole_document("Signature1"), "CONTROL: the range still reaches the end");
    assert!(!reader.verify_signature("Signature1"), "the shipped heuristic answered true here");
}

#[test]
fn the_other_name_for_the_algorithm_verifies() {
    // The SignerInfo's signatureAlgorithm renamed from rsaEncryption to
    // sha256WithRSAEncryption — the name the canonical writes.
    assert!(verify("algorithm_renamed.pdf", "Signature1"));
}

#[test]
fn changing_the_padding_outside_the_range_does_not_fail() {
    assert!(verify("padding_changed.pdf", "Signature1"));
}

#[test]
fn an_earlier_revisions_signature_is_valid_without_covering_the_whole_file() {
    let reader = PdfFileSignature::with_document(Document::open(fixture("two_signatures.pdf")).unwrap());
    assert!(!reader.covers_whole_document("Signature1"), "CONTROL: an earlier revision");
    assert!(reader.verify_signature("Signature1"), "valid all the same — the canonical says VALID");
    assert!(reader.covers_whole_document("Sig_second"));
    assert!(reader.verify_signature("Sig_second"));
}

#[test]
fn an_unknown_or_unsigned_name_is_not_verified() {
    assert!(!verify("valid.pdf", "NoSuchField"));
}
