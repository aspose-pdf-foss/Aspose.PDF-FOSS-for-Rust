// Gate for `signature_embed`.
//
// The placeholders must be found in the signature's OWN object, never
// by searching the whole output for the first `/Contents <`: an
// annotation's `/Contents` can be written that way too, and patching it
// leaves cross-reference entries pointing into the signature's hex and
// no `/ByteRange` in the file.
//
// "A viewer opens it" proves nothing here — `pdfinfo` opened the broken
// file. So every case checks the cross-reference table BY SEEKING, entry
// by entry, and reads the signature back and verifies it.

use aspose_pdf_foss::*;
use std::path::{Path, PathBuf};

#[path = "../common/mod.rs"]
mod common;

/// Every in-use entry of the LAST cross-reference table points at the
/// header of the object it names.
fn xref_intact(bytes: &[u8]) -> Result<usize, String> {
    let at = bytes
        .windows(6)
        .rposition(|w| w == b"\nxref\n")
        .ok_or("no xref table")?
        + 6;
    let mut i = at;
    let mut checked = 0;
    while let Some(nl) = bytes[i..].iter().position(|b| *b == b'\n') {
        let header = String::from_utf8_lossy(&bytes[i..i + nl]).to_string();
        let mut parts = header.split_ascii_whitespace();
        let (Some(first), Some(count)) = (parts.next(), parts.next()) else { break };
        let (Ok(first), Ok(count)) = (first.parse::<u32>(), count.parse::<usize>()) else { break };
        i += nl + 1;
        for k in 0..count {
            let entry = &bytes[i..i + 20];
            i += 20;
            if entry[17] != b'n' {
                continue;
            }
            let off: usize = String::from_utf8_lossy(&entry[..10]).parse().map_err(|_| "offset")?;
            let gen: u32 = String::from_utf8_lossy(&entry[11..16]).parse().map_err(|_| "gen")?;
            let want = format!("{} {gen} obj", first + k as u32);
            let found = String::from_utf8_lossy(&bytes[off..(off + want.len()).min(bytes.len())]).to_string();
            if found != want {
                return Err(format!("entry for object {} at {off} finds {found:?}", first + k as u32));
            }
            checked += 1;
        }
        if bytes[i..].starts_with(b"trailer") {
            break;
        }
    }
    Ok(checked)
}

fn sign(src: &Path, label: &str) -> (PathBuf, Result<(), Error>) {
    let out = common::unique_temp(format!("se_{label}_out.pdf"));
    let mut s = PdfFileSignature::with_document_and_output(
        Document::open(src).unwrap(),
        out.to_string_lossy().into_owned(),
    );
    s.sign_on_page(1, "r", "c", "l", false, &Rectangle::new(0.0, 0.0, 0.0, 0.0, true), &PKCS7::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD));
    let r = s.save();
    (out, r)
}

fn annotated(label: &str) -> PathBuf {
    let p = common::unique_temp(format!("se_{label}_src.pdf"));
    let d = Document::new();
    d.pages().add();
    let page = d.pages().get(1).unwrap();
    let mut a = TextAnnotation::on_page(&page, Rectangle::new(10.0, 10.0, 50.0, 50.0, true));
    a.set_contents("ANNOTATION-SURVIVES".into());
    page.annotations().add(Box::new(a));
    d.save_to(&p).unwrap();
    p
}

/// TRAP 1, and the case that destroyed files.
#[test]
fn a_page_with_an_annotation_signs_cleanly() {
    let src = annotated("annot");
    let (out, r) = sign(&src, "annot");
    r.expect("signing a page with an annotation succeeds");
    let bytes = std::fs::read(&out).unwrap();

    let n = xref_intact(&bytes).expect("every xref entry lands on its object");
    assert!(n > 3, "and there were entries to check: {n}");

    let reader = PdfFileSignature::with_document(Document::open(&out).expect("our reader opens it"));
    assert_eq!(reader.get_sign_names(false), vec!["Signature1".to_string()]);
    assert!(reader.verify_signature("Signature1"), "and the signature verifies");

    // The annotation's text is still there — the overrun wrote over it.
    let doc = Document::open(&out).unwrap();
    let page = doc.pages().get(1).unwrap();
    let ann = page.annotations();
    assert!(
        (0..ann.count()).any(|i| ann.get(i).map(|a| a.contents() == "ANNOTATION-SURVIVES").unwrap_or(false)),
        "the annotation survived the signing"
    );
}

#[test]
fn a_bare_page_still_signs_cleanly() {
    let src = common::unique_temp("se_bare_src.pdf");
    {
        let d = Document::new();
        d.pages().add();
        d.save_to(&src).unwrap();
    }
    let (out, r) = sign(&src, "bare");
    r.expect("sign");
    xref_intact(&std::fs::read(&out).unwrap()).expect("xref intact");
    assert!(PdfFileSignature::with_document(Document::open(&out).unwrap()).verify_signature("Signature1"));
}

/// TRAP 4, measured on the canonical: a second signature is an
/// INCREMENTAL revision. The input stays a byte prefix of the output,
/// the earlier signature keeps its range and keeps verifying, and the
/// new one covers everything.
#[test]
fn a_second_signature_appends_and_both_verify() {
    let signed = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/signature_remove/one_signature.pdf");
    let before = std::fs::read(&signed).unwrap();
    let (out, r) = sign(&signed, "second");
    r.expect("a second signature is written");
    let after = std::fs::read(&out).unwrap();

    assert!(after.starts_with(&before), "the signed input is a byte PREFIX of the output");
    xref_intact(&after).expect("the new section's xref lands on its objects");

    let reader = PdfFileSignature::with_document(Document::open(&out).unwrap());
    let mut names = reader.get_sign_names(false);
    names.sort();
    assert_eq!(names, vec!["Signature1".to_string(), "Signature2".to_string()]);

    // The first signature covers ITS revision; the second covers the
    // whole file — exactly what the canonical reports for this output,
    // where it verifies BOTH as VALID (measured).
    assert!(!reader.covers_whole_document("Signature1"), "the first covers only its revision");
    assert!(reader.covers_whole_document("Signature2"), "the second covers everything");
    assert!(reader.verify_signature("Signature2"));

    // The earlier signature still VERIFIES — the canonical's verdict too.
    // Not assertable while `verify_signature` was a heuristic that
    // called every earlier-revision signature unverified.
    assert!(reader.verify_signature("Signature1"), "the first signature survives the second");

    // The first signature's byte range lies entirely inside the
    // untouched prefix, which is what keeps it valid.
    let text = String::from_utf8_lossy(&after).into_owned();
    let first_range = text
        .find("/ByteRange [0 ")
        .map(|i| &text[i + 14..i + 14 + 32])
        .expect("the first signature's range");
    let nums: Vec<usize> = first_range.split_whitespace().take(3).filter_map(|n| n.parse().ok()).collect();
    assert_eq!(nums.len(), 3);
    assert_eq!(nums[1] + nums[2], before.len(), "the first range ends where its file ended");

    assert_eq!(std::fs::read(&signed).unwrap(), before, "the source is untouched");
}

/// TRAP 14, measured on the canonical: a signature's revision is its
/// place among the SIGNATURES, by where its byte range ends — not a
/// constant, and not a count of `%%EOF` markers. The source is saved
/// with a form, so it carries several sections before it is signed: a
/// reader numbering file revisions answers more than 2 here.
#[test]
fn signatures_are_numbered_in_the_order_they_were_made() {
    let src = common::unique_temp("se_revision_src.pdf");
    {
        let mut d = Document::new();
        d.pages().add();
        let page = d.pages().get(1).unwrap();
        let mut f = TextBoxField::on_page(&page, Rectangle::new(10.0, 700.0, 200.0, 720.0, true));
        f.set_partial_name("note".into());
        d.form_mut().add(Box::new(f));
        d.save_to(&src).unwrap();
    }
    let sections = |p: &Path| std::fs::read(p).unwrap().windows(5).filter(|w| w == b"%%EOF").count();
    assert!(sections(&src) > 1, "the source must carry more than one section, or the control cannot bite");

    let (once, r) = sign(&src, "revision_1");
    r.expect("first signature");
    let (twice, r) = sign(&once, "revision_2");
    r.expect("second signature");
    assert!(sections(&twice) > 2, "more sections than signatures");

    let reader = PdfFileSignature::with_document(Document::open(&twice).unwrap());
    assert_eq!(reader.get_total_revision(), 2);
    assert_eq!(reader.get_revision("Signature1"), 1, "the first signature made");
    assert_eq!(reader.get_revision("Signature2"), 2, "the one appended after it");
    assert_eq!(reader.get_revision("note"), 0, "a field that is not a signature");
    assert_eq!(reader.get_revision("absent"), 0, "no such field");
    // Measured on the same shape: the canonical's GetSignerName is empty
    // too — neither implementation writes /Name.
    assert_eq!(reader.get_signer_name("Signature2"), "");

    let first = PdfFileSignature::with_document(Document::open(&once).unwrap());
    assert_eq!(first.get_revision("Signature1"), 1, "alone, it is still the first");
}

/// TRAP 6: signing a document with a form ADDS the signature field;
/// a filled-in text field is still there after.
#[test]
fn signing_keeps_the_documents_form() {
    let src = common::unique_temp("se_form_src.pdf");
    {
        let mut d = Document::new();
        d.pages().add();
        let page = d.pages().get(1).unwrap();
        let mut f = TextBoxField::on_page(&page, Rectangle::new(10.0, 700.0, 200.0, 720.0, true));
        f.set_partial_name("name_field".into());
        f.set_value("Alice".into());
        d.form_mut().add(Box::new(f));
        d.save_to(&src).unwrap();
    }
    let (out, r) = sign(&src, "form");
    r.expect("sign");
    let d = Document::open(&out).unwrap();
    let form = d.form();
    let mut names: Vec<String> =
        (0..form.count()).filter_map(|i| form.get(i)).map(|f| f.partial_name().to_string()).collect();
    names.sort();
    assert_eq!(names, vec!["Signature1".to_string(), "name_field".to_string()], "both fields");
    let field = form.get_by_name("name_field").expect("the text field is still there");
    assert_eq!(field.value(), "Alice", "with its value");
    assert!(PdfFileSignature::with_document(Document::open(&out).unwrap()).verify_signature("Signature1"));
}

/// TRAP 5: a blank signature field signs nothing and must not block.
#[test]
fn a_blank_signature_field_does_not_block_signing() {
    let src = common::unique_temp("se_blank_src.pdf");
    {
        let mut d = Document::new();
        d.pages().add();
        let page = d.pages().get(1).unwrap();
        let mut f = SignatureField::on_page(&page, Rectangle::new(10.0, 10.0, 150.0, 50.0, true));
        f.set_partial_name("Blank".into());
        d.form_mut().add(Box::new(f));
        d.save_to(&src).unwrap();
    }
    let (out, r) = sign(&src, "blank");
    r.expect("a blank signature field does not count as signed");
    assert!(PdfFileSignature::with_document(Document::open(&out).unwrap()).verify_signature("Signature1"));
}
