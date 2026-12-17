//! Public-surface tests for the `Document` decryption surface:
//! `open_with_password` / `is_encrypted` / `permissions`. Mirrors the
//! C++ `document_encrypted_open` + `document_permissions_getter` smoke
//! tests across the four classic + V5 cipher variants.

use aspose_pdf_foss::{
    Algorithm, CryptoAlgorithm, Document, DocumentPrivilege, KeySize, PasswordType, PdfFileInfo,
    PdfFileSecurity, Permissions, Position, TextAbsorber, TextFragment,
};
use std::path::{Path, PathBuf};

fn enc_fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/encryption").join(name)
}

fn two_pages() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/text_extractor/two_pages.pdf")
}

#[test]
fn unencrypted_doc_reports_false() {
    assert!(!Document::new().is_encrypted());
    assert!(!Document::open(two_pages()).unwrap().is_encrypted());
}

#[test]
fn v1_r2_rc40_user_and_owner() {
    for pw in ["user", "owner"] {
        let doc = Document::open_with_password(enc_fixture("v1_r2_rc40.pdf"), pw).unwrap();
        assert!(doc.is_encrypted(), "pw={pw}");
    }
}

#[test]
fn v1_r2_rc40_wrong_password_errors() {
    assert!(Document::open_with_password(enc_fixture("v1_r2_rc40.pdf"), "nope").is_err());
}

#[test]
fn v2_r3_rc128_user_and_wrong() {
    assert!(Document::open_with_password(enc_fixture("v2_r3_rc128.pdf"), "user").unwrap().is_encrypted());
    assert!(Document::open_with_password(enc_fixture("v2_r3_rc128.pdf"), "wrong").is_err());
}

#[test]
fn v4_r4_aes128_user_owner_and_wrong() {
    assert!(Document::open_with_password(enc_fixture("user_pwd_aes128.pdf"), "user").unwrap().is_encrypted());
    assert!(Document::open_with_password(enc_fixture("user_pwd_aes128.pdf"), "owner").unwrap().is_encrypted());
    assert!(Document::open_with_password(enc_fixture("user_pwd_aes128.pdf"), "bad").is_err());
}

#[test]
fn v5_r5_aes256_user_and_wrong() {
    assert!(Document::open_with_password(enc_fixture("v5_r5_aes256.pdf"), "user").unwrap().is_encrypted());
    assert!(Document::open_with_password(enc_fixture("v5_r5_aes256.pdf"), "nope").is_err());
}

#[test]
fn v5_r6_aes256_user_owner_and_wrong() {
    assert!(Document::open_with_password(enc_fixture("v5_r6_aes256.pdf"), "user").unwrap().is_encrypted());
    assert!(Document::open_with_password(enc_fixture("v5_r6_aes256.pdf"), "owner").unwrap().is_encrypted());
    assert!(Document::open_with_password(enc_fixture("v5_r6_aes256.pdf"), "wrong").is_err());
}

#[test]
fn plain_document_allows_everything() {
    let p = Document::open(two_pages()).unwrap().permissions();
    assert_ne!(p & Permissions::PRINT_DOCUMENT.bits(), 0);
    assert_ne!(p & Permissions::MODIFY_CONTENT.bits(), 0);
}

fn round_trip(algorithm: CryptoAlgorithm, tag: &str) {
    let out = common::unique_temp(format!("aspose_rust_encsave_{tag}.pdf"));
    {
        let mut doc = Document::new();
        doc.encrypt("user", "owner", Permissions::PRINT_DOCUMENT, algorithm);
        assert!(doc.is_encrypted(), "{tag}: staged");
        doc.save_to(&out).unwrap();
    }
    let reopened = Document::open_with_password(&out, "user").unwrap();
    assert!(reopened.is_encrypted(), "{tag}: reopen user");
    assert!(Document::open_with_password(&out, "owner").unwrap().is_encrypted(), "{tag}: reopen owner");
    assert!(Document::open_with_password(&out, "nope").is_err(), "{tag}: wrong pw");
    let _ = std::fs::remove_file(&out);
}

#[test]
fn round_trip_rc4x40() {
    round_trip(CryptoAlgorithm::Rc4x40, "rc4x40");
}

#[test]
fn round_trip_rc4x128() {
    round_trip(CryptoAlgorithm::Rc4x128, "rc4x128");
}

#[test]
fn round_trip_aesx128() {
    round_trip(CryptoAlgorithm::Aesx128, "aesx128");
}

#[test]
fn round_trip_aesx256() {
    round_trip(CryptoAlgorithm::Aesx256, "aesx256");
}

#[test]
fn empty_owner_password_ok() {
    let out = common::unique_temp("aspose_rust_encsave_emptyowner.pdf");
    {
        let mut doc = Document::new();
        doc.encrypt("user", "", Permissions::PRINT_DOCUMENT, CryptoAlgorithm::Aesx128);
        doc.save_to(&out).unwrap();
    }
    assert!(Document::open_with_password(&out, "user").unwrap().is_encrypted());
    let _ = std::fs::remove_file(&out);
}

#[test]
fn reflects_staged_encryption() {
    let mut doc = Document::open(two_pages()).unwrap();
    doc.encrypt("user", "owner", Permissions::PRINT_DOCUMENT, CryptoAlgorithm::Rc4x128);
    let p = doc.permissions();
    assert_ne!(p & Permissions::PRINT_DOCUMENT.bits(), 0, "print permitted");
    assert_eq!(p & Permissions::MODIFY_CONTENT.bits(), 0, "modify denied");
}

const SECRET: &str = "Salary review 2026";

/// Save a one-page document drawing [`SECRET`], encrypted under
/// `user` / `owner` with `permissions`.
fn protected(tag: &str, user: &str, owner: &str, permissions: Permissions, algorithm: CryptoAlgorithm) -> PathBuf {
    let out = common::unique_temp(format!("aspose_rust_enc_{tag}.pdf"));
    let mut doc = Document::new();
    let mut fragment = TextFragment::with_text(SECRET);
    fragment.set_position(Position::new(72.0, 700.0));
    doc.pages().add().paragraphs().add(Box::new(fragment));
    doc.encrypt(user, owner, permissions, algorithm);
    doc.save_to(&out).unwrap();
    out
}

fn text_of(doc: &Document) -> String {
    let mut absorber = TextAbsorber::new();
    absorber.visit_page(&doc.pages().get(1).unwrap()).unwrap();
    absorber.text().to_string()
}

/// The first `/ID` string of the last trailer, as written.
fn file_id(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    let at = text.rfind("/ID")?;
    let open = at + text[at..].find('<')?;
    let close = open + text[open..].find('>')?;
    Some(text[open + 1..close].to_string()).filter(|id| !id.is_empty())
}

fn opens(path: &Path, password: &str) -> bool {
    Document::open_with_password(path, password).is_ok()
}

/// Anchor `document_encrypt`, trap "Opening an encrypted document
/// decrypts it — or refuses to open it": no password (or a wrong one)
/// refuses a file whose user password is not empty; either right
/// password opens it with its content readable, still reporting itself
/// encrypted with the file's permissions. An empty user password opens
/// without asking.
#[test]
fn an_encrypted_file_opens_decrypted_or_not_at_all() {
    let file = protected("open", "reader", "owner", Permissions::PRINT_DOCUMENT, CryptoAlgorithm::Aesx256);
    assert!(Document::open(&file).is_err(), "no password");
    assert!(Document::open_with_password(&file, "guess").is_err(), "wrong password");
    for password in ["reader", "owner"] {
        let doc = Document::open_with_password(&file, password).unwrap();
        assert!(text_of(&doc).contains(SECRET), "{password}: the text reads");
        assert!(doc.is_encrypted(), "{password}");
        assert_eq!(doc.permissions(), Permissions::PRINT_DOCUMENT.bits(), "{password}");
    }
    let open = protected("open_empty", "", "owner", Permissions::PRINT_DOCUMENT, CryptoAlgorithm::Rc4x128);
    let doc = Document::open(&open).unwrap();
    assert!(doc.is_encrypted() && text_of(&doc).contains(SECRET));
    for f in [file, open] {
        let _ = std::fs::remove_file(f);
    }
}

/// Anchor `document_encrypt`, trap "Saving without Decrypt keeps the
/// protection the file came with": opened with the USER password,
/// edited and saved, the file still refuses no password and opens with
/// both original passwords — the owner's too, which the saver never had.
#[test]
fn saving_an_opened_file_keeps_its_protection_and_both_passwords() {
    // R=2 reserves bits 9-12 and writes them set, so a print-only RC4-40
    // file reads those back too (3844), as on the reference.
    for (tag, algorithm, read) in [("keep_rc4", CryptoAlgorithm::Rc4x40, 3844), ("keep_aes", CryptoAlgorithm::Aesx256, 4)] {
        let file = protected(tag, "reader", "owner", Permissions::PRINT_DOCUMENT, algorithm);
        let mut doc = Document::open_with_password(&file, "reader").unwrap();
        doc.info_mut().set_title("Board copy");
        let saved = common::unique_temp(format!("aspose_rust_enc_{tag}_saved.pdf"));
        doc.save_to(&saved).unwrap();
        assert!(!opens(&saved, ""), "{tag}: no password");
        for password in ["reader", "owner"] {
            let doc = Document::open_with_password(&saved, password).unwrap();
            assert_eq!(doc.info().title(), "Board copy", "{tag} {password}");
            assert!(text_of(&doc).contains(SECRET), "{tag} {password}");
            assert_eq!(doc.permissions(), read, "{tag} {password}");
        }
        for f in [file, saved] {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// Anchor `document_encrypt`, trap "Decrypt removes the handler, and the
/// objects are already plaintext": after opening with the user password,
/// decrypt + save writes a file with no /Encrypt whose text reads.
#[test]
fn decrypt_writes_a_plain_readable_file() {
    let file = protected("decrypt", "reader", "owner", Permissions::PRINT_DOCUMENT, CryptoAlgorithm::Aesx128);
    let mut doc = Document::open_with_password(&file, "reader").unwrap();
    doc.decrypt();
    assert!(!doc.is_encrypted());
    let plain = common::unique_temp("aspose_rust_enc_decrypted.pdf");
    doc.save_to(&plain).unwrap();
    let bytes = std::fs::read(&plain).unwrap();
    assert!(!bytes.windows(8).any(|w| w == b"/Encrypt"), "no security handler left");
    assert_eq!(file_id(&bytes), file_id(&std::fs::read(&file).unwrap()), "the /ID is kept");
    let doc = Document::open(&plain).unwrap();
    assert!(!doc.is_encrypted());
    assert!(text_of(&doc).contains(SECRET));
    assert_eq!(doc.permissions(), 3900, "every flag");
    for f in [file, plain] {
        let _ = std::fs::remove_file(f);
    }
}

/// Anchor `document_encrypt`, trap "Changing passwords proves the owner
/// and keeps permissions and cipher" (and `encrypt_parser`'s owner-path
/// trap): the user password is refused, the owner's accepted, a password
/// shared by both roles accepted; the old passwords stop working, the
/// permissions stay. A plain document has no owner to prove. Staged
/// encryption takes the staged owner password (declined quirk).
#[test]
fn changing_passwords_needs_the_owner_and_keeps_the_permissions() {
    let file = protected("change", "reader", "owner", Permissions::PRINT_DOCUMENT, CryptoAlgorithm::Aesx256);
    let mut doc = Document::open_with_password(&file, "reader").unwrap();
    assert!(doc.change_passwords("reader", "u2", "o2").is_err(), "the user password");
    doc.change_passwords("owner", "u2", "o2").unwrap();
    let changed = common::unique_temp("aspose_rust_enc_changed.pdf");
    doc.save_to(&changed).unwrap();
    assert!(!opens(&changed, "reader") && !opens(&changed, "owner"), "old passwords");
    for password in ["u2", "o2"] {
        let doc = Document::open_with_password(&changed, password).unwrap();
        assert_eq!(doc.permissions(), Permissions::PRINT_DOCUMENT.bits(), "{password}");
        assert!(text_of(&doc).contains(SECRET), "{password}");
    }

    let same = protected("change_same", "same", "same", Permissions::PRINT_DOCUMENT, CryptoAlgorithm::Rc4x128);
    let mut doc = Document::open_with_password(&same, "same").unwrap();
    assert!(doc.change_passwords("same", "x", "y").is_ok(), "a password that is both");

    let mut plain = Document::open(two_pages()).unwrap();
    assert!(plain.change_passwords("", "x", "y").is_err(), "not encrypted");

    let mut staged = Document::open(two_pages()).unwrap();
    staged.encrypt("a", "b", Permissions::PRINT_DOCUMENT, CryptoAlgorithm::Aesx128);
    assert!(staged.change_passwords("zz", "c", "d").is_err());
    assert!(staged.change_passwords("b", "c", "d").is_ok());
    for f in [file, changed, same] {
        let _ = std::fs::remove_file(f);
    }
}

/// A file's `/P` carries reserved bits besides the permission flags
/// (the fixture's is -4: every bit but the two lowest); only the
/// defined flags are reported, so a plain-permissions file reads 3900.
#[test]
fn permissions_report_only_the_defined_flags() {
    let doc = Document::open_with_password(enc_fixture("v5_r6_aes256.pdf"), "user").unwrap();
    assert_eq!(doc.permissions(), 3900);
    assert_eq!(Document::open(two_pages()).unwrap().permissions(), 3900);
}

/// Anchor `document_encrypt`, trap "A file that cannot be opened is
/// still known to be encrypted": what `PdfFileInfo` reports per
/// password, measured against the reference.
#[test]
fn file_info_reports_how_a_file_opens() {
    let file = protected("info", "reader", "owner", Permissions::PRINT_DOCUMENT, CryptoAlgorithm::Aesx256);
    let open = protected("info_open", "", "owner", Permissions::PRINT_DOCUMENT, CryptoAlgorithm::Aesx128);
    let same = protected("info_same", "same", "same", Permissions::PRINT_DOCUMENT, CryptoAlgorithm::Aesx128);
    let plain = two_pages();
    // (file, password, is_pdf_file, encrypted, type, has_open, has_edit)
    let rows: [(&Path, &str, bool, bool, PasswordType, bool, bool); 8] = [
        (&plain, "", true, false, PasswordType::None, false, false),
        (&file, "", false, true, PasswordType::Inaccessible, true, true),
        (&file, "guess", false, true, PasswordType::Inaccessible, true, true),
        (&file, "reader", true, true, PasswordType::User, true, true),
        (&file, "owner", true, true, PasswordType::Owner, true, true),
        (&open, "", true, true, PasswordType::User, false, true),
        (&open, "owner", true, true, PasswordType::Owner, false, true),
        (&same, "same", true, true, PasswordType::User, true, true),
    ];
    for (path, password, is_pdf, encrypted, kind, has_open, has_edit) in rows {
        let info = PdfFileInfo::with_file_and_password(path, password).unwrap();
        let name = path.file_name().unwrap().to_string_lossy();
        assert_eq!(info.is_pdf_file(), is_pdf, "{name} [{password}] is_pdf_file");
        assert_eq!(info.is_encrypted(), encrypted, "{name} [{password}] is_encrypted");
        assert_eq!(info.password_type(), kind, "{name} [{password}] password_type");
        assert_eq!(info.has_open_password(), has_open, "{name} [{password}] has_open_password");
        assert_eq!(info.has_edit_password(), has_edit, "{name} [{password}] has_edit_password");
    }
    assert!(PdfFileInfo::with_file(&file).unwrap().is_encrypted(), "with_file on a locked file");
    for f in [file, open, same] {
        let _ = std::fs::remove_file(f);
    }
}

/// `PdfFileSecurity::change_password` keeps the file's permissions — a
/// print-and-copy file stays print-and-copy — and only the owner
/// password authorises it, as measured on the reference facade.
#[test]
fn the_security_facade_changes_passwords_for_the_owner_and_keeps_permissions() {
    let plain = common::unique_temp("aspose_rust_enc_fac_plain.pdf");
    let doc = Document::new();
    doc.pages().add();
    doc.save_to(&plain).unwrap();
    let encrypted = common::unique_temp("aspose_rust_enc_fac.pdf");
    let mut privilege = DocumentPrivilege::forbid_all();
    privilege.set_allow_print(true);
    privilege.set_allow_copy(true);
    let mut security = PdfFileSecurity::with_files(plain.to_string_lossy(), encrypted.to_string_lossy());
    assert!(security.encrypt_file_with_cipher("reader", "owner", &privilege, KeySize::x128, Algorithm::AES));
    // Printing not limited to degraded quality is full-quality printing.
    let expected = Permissions::PRINT_DOCUMENT.bits()
        | Permissions::PRINTING_QUALITY.bits()
        | Permissions::EXTRACT_CONTENT.bits();

    let changed = common::unique_temp("aspose_rust_enc_fac_changed.pdf");
    let mut security = PdfFileSecurity::with_files(encrypted.to_string_lossy(), changed.to_string_lossy());
    assert!(!security.change_password("reader", "a", "b"), "the user password");
    assert!(!changed.exists());
    assert!(security.change_password("owner", "a", "b"));
    for password in ["a", "b"] {
        assert_eq!(Document::open_with_password(&changed, password).unwrap().permissions(), expected, "{password}");
    }
    for f in [plain, encrypted, changed] {
        let _ = std::fs::remove_file(f);
    }
}

/// The integer `/P` of the encryption dictionary as written — the one
/// `/P` followed by a number that is not an object reference.
fn written_p(bytes: &[u8]) -> i64 {
    let text = String::from_utf8_lossy(bytes);
    let mut found = None;
    for (at, _) in text.match_indices("/P ") {
        let rest: Vec<&str> = text[at + 3..].split_whitespace().take(3).collect();
        let is_ref = rest.len() == 3 && rest[2].starts_with('R');
        let number = rest.first().and_then(|t| {
            t.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<i64>().ok()
        });
        if let (Some(n), false) = (number, is_ref) {
            assert!(found.is_none(), "one /P integer in the file");
            found = Some(n);
        }
    }
    found.expect("an /Encrypt /P")
}

/// Anchor `document_encrypt`, trap "/P carries its reserved bits":
/// the flags go into /P with bits 1-2 clear and every other reserved
/// bit set — for R=2 bits 9-12 among them, which then read back as
/// granted, as on the reference implementation.
#[test]
fn the_written_p_carries_the_reserved_bits() {
    let none = Permissions::NONE;
    let print = Permissions::PRINT_DOCUMENT;
    let all = Permissions::from_bits(3900);
    let quality = Permissions::PRINTING_QUALITY;
    // (cipher, flags, written /P, flags read back)
    let cases = [
        (CryptoAlgorithm::Rc4x40, none, -64, 3840),
        (CryptoAlgorithm::Rc4x40, print, -60, 3844),
        (CryptoAlgorithm::Rc4x40, all, -4, 3900),
        (CryptoAlgorithm::Rc4x40, quality, -64, 3840),
        (CryptoAlgorithm::Rc4x128, none, -3904, 0),
        (CryptoAlgorithm::Rc4x128, print, -3900, 4),
        (CryptoAlgorithm::Rc4x128, all, -4, 3900),
        (CryptoAlgorithm::Rc4x128, quality, -1856, 2048),
        (CryptoAlgorithm::Aesx128, print, -3900, 4),
        (CryptoAlgorithm::Aesx256, none, -3904, 0),
        (CryptoAlgorithm::Aesx256, print, -3900, 4),
    ];
    for (i, (algorithm, flags, p, read)) in cases.into_iter().enumerate() {
        let file = protected(&format!("p_bits_{i}"), "u", "o", flags, algorithm);
        let bytes = std::fs::read(&file).unwrap();
        assert_eq!(written_p(&bytes), p, "{algorithm:?} {flags:?}: the written /P");
        for password in ["u", "o"] {
            let doc = Document::open_with_password(&file, password).unwrap();
            assert_eq!(doc.permissions(), read, "{algorithm:?} {flags:?} read with {password}");
        }
        let _ = std::fs::remove_file(file);
    }
}

/// Anchor `document_encrypt`, trap "Degraded printing is printing
/// without bit 12": printing allowed sets PRINT_DOCUMENT, and
/// PRINTING_QUALITY unless it is limited to degraded quality — the
/// flags the reference implementation writes for its presets.
#[test]
fn a_privilege_grants_printing_at_its_quality() {
    let cases = [
        ("print", DocumentPrivilege::print(), 2052),
        ("degraded", DocumentPrivilege::degraded_printing(), 4),
        ("all", DocumentPrivilege::allow_all(), 3900),
        ("forbid", DocumentPrivilege::forbid_all(), 0),
        ("copy", DocumentPrivilege::copy(), 16),
    ];
    for (tag, privilege, flags) in cases {
        let out = common::unique_temp(format!("aspose_rust_priv_{tag}.pdf"));
        let mut doc = Document::open(two_pages()).unwrap();
        doc.encrypt_with_privilege("u", "o", &privilege, CryptoAlgorithm::Aesx128, true);
        doc.save_to(&out).unwrap();
        let back = Document::open_with_password(&out, "o").unwrap();
        assert_eq!(back.permissions(), flags, "{tag}");
        let _ = std::fs::remove_file(out);
    }
}

#[path = "../common/mod.rs"]
mod common;
