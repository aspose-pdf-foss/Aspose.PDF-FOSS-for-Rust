//! What a signed signature field shows — `signature_appearance.yaml`.
//! Each expectation below was measured on the reference implementation:
//! sign, save, read the bytes.

#[path = "../common/mod.rs"]
mod common;

use aspose_pdf_foss::*;
use std::path::{Path, PathBuf};

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(rel)
}

/// Subject C=DE, O=Example Org, OU=Signing, CN=Jörg Müller,
/// emailAddress=jm@example.org, in that order.
fn five_attributes() -> PKCS7 {
    certificate("five_attributes")
}

fn certificate(stem: &str) -> PKCS7 {
    let path = fixture(&format!("signature_appearance/{stem}.p12"));
    let mut sig = PKCS7::with_certificate(path.to_string_lossy(), common::PFX_PASSWORD);
    sig.set_date(DateTime::new(2024, 1, 2, 3, 4, 5));
    sig
}

fn plain(label: &str) -> PathBuf {
    let p = common::unique_temp(format!("sa_plain_{label}.pdf"));
    let d = Document::new();
    d.pages().add();
    d.save_to(&p).unwrap();
    p
}

fn rect() -> Rectangle {
    Rectangle::new(100.0, 100.0, 300.0, 200.0, true)
}

/// Run `act` on a facade over `src` and save; the output, or the error.
fn run(src: &Path, label: &str, act: impl FnOnce(&mut PdfFileSignature)) -> Result<PathBuf, Error> {
    let out = common::unique_temp(format!("sa_{label}.pdf"));
    let _ = std::fs::remove_file(&out);
    let mut s = PdfFileSignature::with_document_and_output(Document::open(src).unwrap(), out.to_string_lossy().into_owned());
    act(&mut s);
    s.save().map(|_| out)
}

fn signed_on_page(label: &str, sig: &PKCS7, reason: &str, contact: &str, location: &str) -> PathBuf {
    run(&plain(label), label, |s| s.sign_on_page(1, reason, contact, location, true, &rect(), sig)).unwrap()
}

/// The text of the last object `id` in the file.
fn object(bytes: &[u8], id: u32) -> String {
    let text = String::from_utf8_lossy(bytes);
    let head = format!("\n{id} 0 obj\n");
    let at = text.rfind(&head).unwrap_or_else(|| panic!("no object {id}")) + head.len();
    let end = text[at..].find("\nendobj").unwrap() + at;
    text[at..end].to_string()
}

/// The signed widget's dictionary and its normal appearance: (widget,
/// appearance dictionary, content stream).
fn appearance(path: &Path) -> (String, String, String) {
    let bytes = std::fs::read(path).unwrap();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let widget_at = text.rfind("/FT /Sig").expect("a signature widget");
    let start = text[..widget_at].rfind(" 0 obj\n").unwrap();
    let id: u32 = text[..start].rsplit('\n').next().unwrap().trim().parse().unwrap();
    let widget = object(&bytes, id);
    let n = widget.split("/AP << /N ").nth(1).unwrap_or_else(|| panic!("no /AP in {widget}"));
    let ap_id: u32 = n.split(' ').next().unwrap().parse().unwrap();
    let ap = object(&bytes, ap_id);
    let (dict, rest) = ap.split_once("\nstream\n").unwrap();
    let content = rest.rsplit_once("\nendstream").unwrap().0.to_string();
    (widget, dict.to_string(), content)
}

/// The shown lines, each string decoded from WinAnsi.
fn lines(content: &str) -> Vec<String> {
    content
        .lines()
        .filter_map(|l| l.strip_prefix('(').and_then(|l| l.strip_suffix(") Tj")))
        .map(|s| {
            let mut out = String::new();
            let mut chars = s.chars().peekable();
            while let Some(c) = chars.next() {
                if c != '\\' {
                    out.push(c);
                    continue;
                }
                let first = chars.next().unwrap();
                if first.is_ascii_digit() {
                    let mut code = first.to_digit(8).unwrap();
                    for _ in 0..2 {
                        code = code * 8 + chars.next().unwrap().to_digit(8).unwrap();
                    }
                    out.push(char::from_u32(code).unwrap());
                } else {
                    out.push(first);
                }
            }
            out
        })
        .collect()
}

fn bbox(dict: &str) -> String {
    let at = dict.find("/BBox [").unwrap() + "/BBox [".len();
    dict[at..at + dict[at..].find(']').unwrap()].to_string()
}

#[test]
fn a_visible_signature_shows_its_text() {
    let out = signed_on_page("visible", &five_attributes(), "r", "c", "l");
    let (_, dict, content) = appearance(&out);
    assert_eq!(bbox(&dict), "0 0 200 100");
    assert_eq!(
        lines(&content),
        [
            "Digitally signed by 'E=jm@example.org, CN=Jörg Müller, OU=Signing, O=Example Org, C=DE'",
            "Date: 2024.01.02 03:04:05",
            "Reason: r",
            "Location: l",
            "Contact: c",
        ]
    );
    // #4D80FF, 10 points, the first baseline 10 below the top, leading
    // 12, and no background at the default.
    assert!(content.starts_with("0.302 0.502 1 rg\n"), "{content}");
    for expected in ["/F1 10 Tf", "12 TL", "1 0 0 1 0 90 Tm"] {
        assert!(content.contains(expected), "{expected} in {content}");
    }
    assert!(!content.contains(" re\n"), "{content}");
    assert!(dict.contains("/BaseFont /Helvetica"), "{dict}");

    // The appearance is inside the signed range: the signature verifies.
    let s = PdfFileSignature::with_document(Document::open(&out).unwrap());
    assert!(s.verify_signature("Signature1"));
}

#[test]
fn every_signed_field_gets_an_appearance() {
    // An empty field already in the document, signed in place, at its
    // own 200 × 60 rectangle; empty values show two lines.
    let out = run(&fixture("signature_embed/blank_field_on_page2.pdf"), "existing", |s| {
        s.sign("Blank", "", "", "", &five_attributes())
    })
    .unwrap();
    let (widget, dict, content) = appearance(&out);
    assert!(widget.contains("/T (Blank)") || widget.contains("/T <426c616e6b>"), "{widget}");
    assert_eq!(bbox(&dict), "0 0 200 60");
    assert_eq!(lines(&content).len(), 2, "{content}");
    assert!(content.contains("1 0 0 1 0 50 Tm"), "{content}");

    // An invisible signature: a box of no size.
    let out = run(&plain("invisible"), "invisible", |s| {
        s.sign_on_page(1, "r", "c", "l", false, &rect(), &five_attributes())
    })
    .unwrap();
    let (_, dict, _) = appearance(&out);
    assert_eq!(bbox(&dict), "0 0 0 0");
}

#[test]
fn the_signer_is_the_certificates_subject() {
    let mut sig = five_attributes();
    let mut options = SignatureCustomAppearance::new();
    options.set_use_digital_subject_format(true);
    sig.set_custom_appearance(options.clone());
    let (_, _, content) = appearance(&signed_on_page("subject_default_format", &sig, "", "", ""));
    assert_eq!(lines(&content)[0], "Digitally signed by 'CN=Jörg Müller, O=Example Org, OU=Signing, C=DE'");

    options.set_digital_subject_format(vec![SubjectNameElements::CN, SubjectNameElements::O]);
    sig.set_custom_appearance(options);
    let (_, _, content) = appearance(&signed_on_page("subject_cn_o", &sig, "", "", ""));
    assert_eq!(lines(&content)[0], "Digitally signed by 'CN=Jörg Müller, O=Example Org'");

    let (_, _, content) = appearance(&signed_on_page("subject_comma", &certificate("comma_value"), "", "", ""));
    assert_eq!(lines(&content)[0], "Digitally signed by 'CN=Tess Q Ter, O=\"Acme, Inc.\", C=US'");
}

#[test]
fn the_options_change_what_is_shown() {
    // A new options object answers the reference implementation's
    // defaults.
    let defaults = SignatureCustomAppearance::new();
    assert_eq!(defaults.font_family_name(), "Arial");
    assert_eq!(defaults.font_size(), 10.0);
    assert_eq!(defaults.foreground_color(), Color::from_argb_rgb(0x4D, 0x80, 0xFF));
    assert_eq!(defaults.background_color(), Color::white());
    assert!(defaults.show_reason() && defaults.show_location() && defaults.show_contact_info());
    assert_eq!(
        [
            defaults.digital_signed_label(),
            defaults.date_signed_at_label(),
            defaults.reason_label(),
            defaults.location_label(),
            defaults.contact_info_label(),
        ],
        ["Digitally signed by", "Date", "Reason", "Location", "Contact"]
    );
    assert_eq!(defaults.date_time_format(), "yyyy.MM.dd HH:mm:ss");
    assert_eq!(defaults.date_time_local_format(), "yyyy.MM.dd HH:mm:ss zzz");
    assert!(!defaults.use_digital_subject_format());
    assert_eq!(defaults.digital_subject_format().len(), 6);

    let mut options = SignatureCustomAppearance::new();
    options.set_font_size(14.0);
    options.set_foreground_color(Color::red());
    options.set_background_color(Color::yellow());
    options.set_show_reason(false);
    options.set_digital_signed_label("Signiert von".into());
    options.set_date_signed_at_label("Datum".into());
    options.set_location_label("Ort".into());
    options.set_date_time_format("dd.MM.yyyy".into());
    let mut sig = five_attributes();
    sig.set_custom_appearance(options);
    let (_, _, content) = appearance(&signed_on_page("custom", &sig, "r", "c", "l"));
    let shown = lines(&content);
    assert!(shown[0].starts_with("Signiert von 'E=jm@example.org"), "{shown:?}");
    assert_eq!(shown[1..], ["Datum: 02.01.2024", "Ort: l", "Contact: c"]);
    assert!(content.starts_with("1 1 0 rg\n0 0 200 100 re\nf\n1 0 0 rg\n"), "{content}");
    assert!(content.contains("/F1 14 Tf"), "{content}");

    // White, once set, is painted.
    let mut options = SignatureCustomAppearance::new();
    options.set_background_color(Color::white());
    let mut sig = five_attributes();
    sig.set_custom_appearance(options);
    let (_, _, content) = appearance(&signed_on_page("white", &sig, "r", "c", "l"));
    assert!(content.starts_with("1 1 1 rg\n0 0 200 100 re\nf\n"), "{content}");

    // A half turn; a quarter turn lays the text along the box's height,
    // so the first line starts at (90, 100) — inside the 200 × 100 box.
    for (rotation, matrix) in [(Rotation::On180, "-1 0 0 -1 200 100 cm"), (Rotation::On90, "0 -1 1 0 0 100 cm")] {
        let mut options = SignatureCustomAppearance::new();
        options.set_rotation(rotation);
        let mut sig = five_attributes();
        sig.set_custom_appearance(options);
        let (_, _, content) = appearance(&signed_on_page("rotation", &sig, "r", "c", "l"));
        assert!(content.contains(matrix), "{matrix} in {content}");
    }

    // The signature's own switch off: an appearance with nothing in it.
    let mut sig = five_attributes();
    sig.set_show_properties(false);
    let (_, _, content) = appearance(&signed_on_page("no_properties", &sig, "r", "c", "l"));
    assert!(lines(&content).is_empty(), "{content}");

    // A family with no font refuses, and writes nothing.
    let mut options = SignatureCustomAppearance::new();
    options.set_font_family_name("NoSuchFontAnywhere".into());
    let mut sig = five_attributes();
    sig.set_custom_appearance(options);
    let r = run(&plain("nofont"), "nofont", |s| s.sign_on_page(1, "r", "c", "l", true, &rect(), &sig));
    let message = r.expect_err("refused").to_string();
    assert!(message.contains("NoSuchFontAnywhere"), "{message}");
}

#[test]
fn the_signature_text_is_a_text_string() {
    let out = signed_on_page("text", &five_attributes(), "Grüße", "Кир", "Café");
    let bytes = std::fs::read(&out).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("/Reason (Gr\\374\\337e)"), "reason");
    assert!(text.contains("/Location (Caf\\351)"), "location");
    assert!(text.contains("/ContactInfo (\\376\\377\\004\\032\\0048\\004@)"), "contact");
    let s = PdfFileSignature::with_document(Document::open(&out).unwrap());
    assert_eq!(s.get_reason("Signature1"), "Grüße");
    assert_eq!(s.get_location("Signature1"), "Café");
    assert_eq!(s.get_contact_info("Signature1"), "Кир");
    // The appearance cannot draw Cyrillic in a standard font.
    let (_, _, content) = appearance(&out);
    assert_eq!(lines(&content)[2..], ["Reason: Grüße", "Location: Café", "Contact: ???"]);
}
