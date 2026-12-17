// Sign a document twice, verify both signatures, catch a tampered copy,
// and remove the signatures again — the life of a signed PDF through
// `PdfFileSignature`.
//
//   usage: 13_sign_and_verify <output-dir> [<certificate.p12> <password>]
//
// With no certificate given, the example signs with the RSA-2048 test
// identity the crate's own suite uses (tests/fixtures/pkcs12, password
// `pass123`). It is a test key: a viewer will show the signatures as
// intact but issued by an untrusted, self-signed certificate.
//
// Steps, each writing one file into <output-dir>:
//   1  unsigned.pdf      a one-page document with an EMPTY signature
//                        field named "approval" — the place a signer fills
//   2  signed.pdf        that field signed by its name: a detached PKCS#7
//                        signature (adbe.pkcs7.detached) over the file
//   3  signed_twice.pdf  a second signature in a NEW field on page 1,
//                        appended as an incremental revision so the first
//                        one stays valid
//   4  (report)          both signatures read back and verified: their
//                        revision, reason, location and contact, and
//                        whether each covers the whole file
//   5  tampered.pdf      one byte of the first revision changed: neither
//                        signature verifies any more
//   6  unsigned_again.pdf  removing one signature of two is refused — the
//                        rewrite would void the other — so both go
//                        together
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use aspose_pdf_foss::{
    Document, Error, Field, FontRepository, PKCS7Detached, PdfFileSignature, Position, Rectangle,
    SignatureCustomAppearance, SignatureField, TextFragment, PKCS7,
};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let (dir, pfx, password) = match args.len() {
        2 => {
            let pfx = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pkcs12/default_aes.p12");
            (PathBuf::from(&args[1]), pfx.to_string_lossy().into_owned(), "pass123".to_string())
        }
        4 => (PathBuf::from(&args[1]), args[2].clone(), args[3].clone()),
        _ => {
            eprintln!("usage: 13_sign_and_verify <output-dir> [<certificate.p12> <password>]");
            return ExitCode::from(2);
        }
    };
    match run(&dir, &pfx, &password) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("13_sign_and_verify: {e}");
            ExitCode::from(1)
        }
    }
}

fn run(dir: &Path, pfx: &str, password: &str) -> Result<(), Error> {
    std::fs::create_dir_all(dir)?;
    let out = |name: &str| dir.join(name);

    // ---- 1. a document with an empty signature field ----------------
    let mut doc = Document::new();
    let page = doc.pages().add();
    put(&page, "Purchase order 2026-117", 64.0, 720.0, 18.0, "Helvetica-Bold");
    put(&page, "Approved by the signature in the box below.", 64.0, 690.0, 11.0, "Helvetica");
    let mut field = SignatureField::on_page(&page, Rectangle::new(64.0, 560.0, 304.0, 640.0, false));
    field.set_partial_name("approval".into());
    doc.form_mut().add(Box::new(field));
    doc.save_to(out("unsigned.pdf"))?;
    println!("1  wrote unsigned.pdf with an empty signature field \"approval\"");

    // ---- 2. sign the existing field by its name ---------------------
    // `sign` selects a field that is already there; it never creates one.
    let mut signer = PdfFileSignature::with_document(Document::open(out("unsigned.pdf"))?);
    let detached = PKCS7Detached::with_certificate(pfx, password);
    signer.sign("approval", "Approved for payment", "accounts@example.com", "Head office", &detached);
    // A signing problem (a wrong password, a missing field) is reported
    // here, by the save, and nothing is written.
    signer.save_to_file(out("signed.pdf"))?;
    println!("2  wrote signed.pdf: field \"approval\" signed (adbe.pkcs7.detached)");

    // ---- 3. a second signature, in a new field ----------------------
    // `sign_on_page` creates the field, named Signature<k>. The document
    // is already signed, so this signature is appended as a new revision
    // and the bytes the first one covers are left exactly as they were.
    let mut signer = PdfFileSignature::with_document(Document::open(out("signed.pdf"))?);
    let mut pkcs7 = PKCS7::with_certificate(pfx, password);
    let mut look = SignatureCustomAppearance::new();
    look.set_font_size(8.0);
    pkcs7.set_custom_appearance(look);
    signer.sign_on_page(
        1,
        "Countersigned",
        "audit@example.com",
        "Branch office",
        true,
        &Rectangle::new(320.0, 560.0, 548.0, 640.0, false),
        &pkcs7,
    );
    signer.save_to_file(out("signed_twice.pdf"))?;
    println!("3  wrote signed_twice.pdf: a second signature in a new field (adbe.pkcs7.sha1)");

    // ---- 4. verify --------------------------------------------------
    let reader = PdfFileSignature::with_document(Document::open(out("signed_twice.pdf"))?);
    // A revision here is a signature's place among the signatures, in
    // the order they were made. Only the last one covers the whole file;
    // the first still verifies over the bytes it signed. Who signed is
    // the embedded certificate's business: no signer name is written, so
    // `get_signer_name` answers an empty string, as the reference
    // implementation does for its own signatures.
    println!("4  {} signature revision(s):", reader.get_total_revision());
    for name in reader.get_sign_names(false) {
        println!(
            "     {name}: revision {}, reason \"{}\", location \"{}\", contact \"{}\"",
            reader.get_revision(&name),
            reader.get_reason(&name),
            reader.get_location(&name),
            reader.get_contact_info(&name),
        );
        println!(
            "     {:width$}  covers the whole file: {}, valid: {}",
            "",
            reader.covers_whole_document(&name),
            reader.verify_signature(&name),
            width = name.len(),
        );
    }

    // ---- 5. tamper with one byte ------------------------------------
    // The first signature covers its own reason text. Change one letter
    // of it and the digest no longer matches — for the second signature
    // too, which covers the whole file, the first revision included.
    let mut bytes = std::fs::read(out("signed_twice.pdf"))?;
    let at = find(&bytes, b"Approved for payment").expect("the reason is written as text");
    bytes[at] = b'a';
    std::fs::write(out("tampered.pdf"), &bytes)?;
    let tampered = PdfFileSignature::with_document(Document::open(out("tampered.pdf"))?);
    println!("5  wrote tampered.pdf with one letter of the first reason changed:");
    for name in tampered.get_sign_names(false) {
        println!("     {name}: valid: {}", tampered.verify_signature(&name));
    }

    // ---- 6. remove --------------------------------------------------
    // Removal rewrites the file, which moves every byte; with two
    // signatures, removing one would silently void the other, so it is
    // refused and the refusal names the survivor.
    let mut remover = PdfFileSignature::with_document(Document::open(out("signed_twice.pdf"))?);
    remover.remove_signature("approval");
    match remover.save_to_file(out("unsigned_again.pdf")) {
        Ok(()) => println!("6  removing one of two signatures was accepted"),
        Err(e) => println!("6  removing one of two signatures is refused: {e}"),
    }
    let mut remover = PdfFileSignature::with_document(Document::open(out("signed_twice.pdf"))?);
    remover.remove_signatures();
    remover.save_to_file(out("unsigned_again.pdf"))?;
    let check = PdfFileSignature::with_document(Document::open(out("unsigned_again.pdf"))?);
    println!(
        "   removing both together works: unsigned_again.pdf contains a signature: {}",
        check.contains_signature()
    );
    Ok(())
}

fn put(page: &aspose_pdf_foss::Page, text: &str, x: f64, y: f64, size: f32, font: &str) {
    let mut fragment = TextFragment::with_text(text);
    fragment.text_state_mut().set_font_size(size);
    fragment.text_state_mut().set_font(FontRepository::find_font(font));
    fragment.set_position(Position::new(x, y));
    page.paragraphs().add(Box::new(fragment));
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}
