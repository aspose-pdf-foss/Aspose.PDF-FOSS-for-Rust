// Protect a document with passwords and permissions, open and edit it,
// change its passwords, and take the protection off — through `Document`
// and through the `PdfFileSecurity` facade.
//
//   usage: 19_encrypt <output-dir>
//
// Steps, each writing one file into <output-dir>:
//   1  plain.pdf        a one-page document, not encrypted
//   2  protected.pdf    `Document::encrypt`: AES-256, user password
//                       "reader", owner password "owner-secret", printing
//                       the only permission; then opened with no password,
//                       a wrong one, the user's and the owner's
//   3  edited.pdf       opened with the user password, retitled and saved:
//                       the protection stays, both passwords still open it
//   4  rekeyed.pdf      `change_passwords`: refused with the user password,
//                       done with the owner's
//   5  unlocked.pdf     `decrypt`: the protection removed
//   6  facade*.pdf      `PdfFileSecurity`: AES-128 from a
//                       `DocumentPrivilege` that allows printing and
//                       copying, a password change, and `decrypt_file`
//
// A PDF has two passwords (ISO 32000 §7.6.4). The user password opens the
// document; a viewer then honours the permissions. The owner password opens
// it with every permission, and it is what changing the passwords needs.
// An empty user password lets anyone open the file, with the permissions
// still applied. The permissions are a request to the viewer, not access
// control: the content is encrypted, what to do with it once open is not.
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use aspose_pdf_foss::{
    Algorithm, CryptoAlgorithm, Document, DocumentPrivilege, Error, FontRepository, KeySize, Page,
    PdfFileInfo, PdfFileSecurity, Permissions, Position, TextAbsorber, TextFragment,
};

const USER: &str = "reader";
const OWNER: &str = "owner-secret";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 2 {
        eprintln!("usage: 19_encrypt <output-dir>");
        return ExitCode::from(2);
    }
    match run(&PathBuf::from(&args[1])) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("19_encrypt: {e}");
            ExitCode::from(1)
        }
    }
}

fn run(dir: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(dir)?;
    let out = |name: &str| dir.join(name);
    let path = |name: &str| out(name).to_string_lossy().into_owned();

    // ---- 1. a plain document -----------------------------------------
    plain().save_to(out("plain.pdf"))?;
    println!("1  wrote plain.pdf");
    describe(&out("plain.pdf"), "")?;

    // ---- 2. encrypt it, and open it four ways --------------------------
    let mut doc = Document::open(out("plain.pdf"))?;
    doc.encrypt(USER, OWNER, Permissions::PRINT_DOCUMENT, CryptoAlgorithm::Aesx256);
    doc.save_to(out("protected.pdf"))?;
    println!("2  wrote protected.pdf (AES-256, printing only)");
    for password in ["", "a guess", USER, OWNER] {
        describe(&out("protected.pdf"), password)?;
    }

    // ---- 3. edit it while it is protected -------------------------------
    let mut doc = Document::open_with_password(out("protected.pdf"), USER)?;
    doc.info_mut().set_title("Salary review 2026, board copy");
    doc.save_to(out("edited.pdf"))?;
    println!("3  wrote edited.pdf (opened with the user password, retitled)");
    for password in ["", USER, OWNER] {
        describe(&out("edited.pdf"), password)?;
    }

    // ---- 4. change its passwords ---------------------------------------
    let mut doc = Document::open_with_password(out("protected.pdf"), USER)?;
    match doc.change_passwords(USER, "new-reader", "new-owner") {
        Ok(()) => println!("4  change_passwords with the user password: done (unexpected)"),
        Err(e) => println!("4  change_passwords with the user password: refused — {e}"),
    }
    doc.change_passwords(OWNER, "new-reader", "new-owner")?;
    doc.save_to(out("rekeyed.pdf"))?;
    println!("   change_passwords with the owner password: done, wrote rekeyed.pdf");
    for password in [USER, "new-reader", "new-owner"] {
        describe(&out("rekeyed.pdf"), password)?;
    }

    // ---- 5. remove the protection ---------------------------------------
    let mut doc = Document::open_with_password(out("protected.pdf"), USER)?;
    doc.decrypt();
    doc.save_to(out("unlocked.pdf"))?;
    println!("5  wrote unlocked.pdf (decrypt after opening with the user password)");
    describe(&out("unlocked.pdf"), "")?;

    // ---- 6. the same through the facade ---------------------------------
    let mut privilege = DocumentPrivilege::forbid_all();
    privilege.set_allow_print(true);
    privilege.set_allow_copy(true);
    let mut security = PdfFileSecurity::with_files(path("plain.pdf"), path("facade.pdf"));
    let done = security.encrypt_file_with_cipher(USER, OWNER, &privilege, KeySize::x128, Algorithm::AES);
    println!("6  encrypt_file_with_cipher (AES-128, printing and copying): {done}");
    describe(&out("facade.pdf"), USER)?;

    let mut security = PdfFileSecurity::with_files(path("facade.pdf"), path("facade-rekeyed.pdf"));
    println!("   change_password with the user password: {}", security.change_password(USER, "a", "b"));
    println!("   change_password with the owner password: {}", security.change_password(OWNER, "a", "b"));

    let mut security = PdfFileSecurity::with_files(path("facade-rekeyed.pdf"), path("facade-decrypted.pdf"));
    println!("   decrypt_file with the old owner password: {}", security.decrypt_file(OWNER));
    println!("   decrypt_file with the new one: {}", security.decrypt_file("b"));
    describe(&out("facade-decrypted.pdf"), "")?;
    Ok(())
}

fn plain() -> Document {
    let doc = Document::new();
    let page = doc.pages().add();
    text(&page, "Salary review 2026", 72.0, 700.0, 20.0, "Helvetica-Bold");
    text(&page, "Confidential: for the review board only.", 72.0, 670.0, 12.0, "Helvetica");
    doc
}

/// What `PdfFileInfo` reports for a file opened with `password` (empty:
/// none), and, when it opens, its permissions, title and first line.
fn describe(pdf: &Path, password: &str) -> Result<(), Error> {
    let name = pdf.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let info = PdfFileInfo::with_file_and_password(pdf, password)?;
    let shown = if password.is_empty() { "no password".to_string() } else { format!("{password:?}") };
    print!(
        "     {name} with {shown}: encrypted {}, password type {:?}",
        info.is_encrypted(),
        info.password_type()
    );
    if !info.is_pdf_file() {
        println!(" — does not open");
        return Ok(());
    }
    let doc = Document::open_with_password(pdf, password)?;
    let permissions = doc.permissions();
    println!(
        "; may print {}, may copy {}; title {:?}; text {:?}",
        permissions & Permissions::PRINT_DOCUMENT.bits() != 0,
        permissions & Permissions::EXTRACT_CONTENT.bits() != 0,
        doc.info().title(),
        first_line(&doc)?
    );
    Ok(())
}

fn first_line(doc: &Document) -> Result<String, Error> {
    let mut absorber = TextAbsorber::new();
    absorber.visit_page(&doc.pages().get(1)?)?;
    Ok(absorber.text().lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string())
}

fn text(page: &Page, text: &str, x: f64, y: f64, size: f32, font: &str) {
    let mut fragment = TextFragment::with_text(text);
    fragment.text_state_mut().set_font_size(size);
    fragment.text_state_mut().set_font(FontRepository::find_font(font));
    fragment.set_position(Position::new(x, y));
    page.paragraphs().add(Box::new(fragment));
}
