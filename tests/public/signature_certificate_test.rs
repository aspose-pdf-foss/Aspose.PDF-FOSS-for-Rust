//! WHOSE key signs, and in which encoding — `signature_embed.yaml` traps
//! 9 to 12, each measured on the canonical.
//!
//! The certificate is the signature object's PFX, or — for the page call
//! that takes no signature object — the facade's `set_certificate`; with
//! none the save is refused and writes nothing. The object's type decides
//! the SubFilter. Every signed output is checked three ways: the SubFilter
//! written, the EMBEDDED certificate by the SHA-256 of its DER (the
//! PKCS#12 corpus's sidecars name it), and two verifiers — this crate's
//! own, and openssl when it is installed.

#[path = "../common/mod.rs"]
mod common;

#[path = "../../src/internal/digest.rs"]
#[allow(dead_code)]
mod digest;

use aspose_pdf_foss::*;
use std::path::{Path, PathBuf};
use std::process::Command;

/// SHA-256 of each corpus certificate's DER, from its sidecar.
const DEFAULT_AES: &str = "b16df933e80bf0d19c52a6b498789e4235243d948da8ff8f17f20587ac456310";
const RSA4096: &str = "aa7ced8297ec78ca9e09030a34ae791b912f4fbb9647c75b6d2ca49b6a1de1d3";
const CHAIN_LEAF: &str = "fa27b7a9637822292b4b6b3262667e9f080098289f50be2de7819206c6f3f3a6";

fn source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/text_extractor/hello_world.pdf")
}

fn rect() -> Rectangle {
    Rectangle::new(100.0, 100.0, 300.0, 200.0, true)
}

/// Run `act` on a facade over the source, save to a fresh file.
fn run(label: &str, act: impl FnOnce(&mut PdfFileSignature)) -> (PathBuf, Result<(), Error>) {
    let out = common::unique_temp(format!("sc_{label}.pdf"));
    let _ = std::fs::remove_file(&out);
    let mut s = PdfFileSignature::with_document_and_output(
        Document::open(source()).unwrap(),
        out.to_string_lossy().into_owned(),
    );
    act(&mut s);
    let r = s.save();
    (out, r)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

/// One DER TLV at `pos`: `(tag, content_start, content_end)`.
fn tlv(d: &[u8], pos: usize) -> (u8, usize, usize) {
    let l0 = d[pos + 1] as usize;
    let (len, hdr) = if l0 < 0x80 {
        (l0, 2)
    } else {
        let n = l0 & 0x7f;
        (d[pos + 2..pos + 2 + n].iter().fold(0, |a, b| (a << 8) | *b as usize), 2 + n)
    };
    (d[pos], pos + hdr, pos + hdr + len)
}

/// The TLVs directly inside `[start, end)`, with their header offsets.
fn kids(d: &[u8], start: usize, end: usize) -> Vec<(u8, usize, usize, usize)> {
    let mut out = Vec::new();
    let mut p = start;
    while p < end {
        let (t, s, e) = tlv(d, p);
        out.push((t, p, s, e));
        p = e;
    }
    out
}

/// What the last signature in a signed file is made of.
struct Signed {
    bytes: Vec<u8>,
    sub_filter: String,
    /// The `/Contents` value, decoded, padding included.
    contents: Vec<u8>,
    /// Every certificate the signature embeds — `/Cert`, or the CMS's
    /// `certificates` — as DER.
    certificates: Vec<Vec<u8>>,
    /// The bytes the `/ByteRange` covers.
    covered: Vec<u8>,
}

fn read_signed(path: &Path) -> Signed {
    let bytes = std::fs::read(path).unwrap();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let at = text.rfind("/SubFilter /").unwrap() + "/SubFilter /".len();
    let sub_filter: String = text[at..].chars().take_while(|c| !c.is_whitespace() && *c != '/').collect();
    let hex_after = |key: &str| -> std::option::Option<String> {
        let k = text[at..].find(key)? + at + key.len();
        Some(text[k..k + text[k..].find('>').unwrap()].to_string())
    };
    let contents = unhex(&hex_after("/Contents <").unwrap());
    let br_at = text[at..].find("/ByteRange [").unwrap() + at + "/ByteRange [".len();
    let br: Vec<usize> = text[br_at..br_at + text[br_at..].find(']').unwrap()]
        .split_whitespace()
        .map(|x| x.parse().unwrap())
        .collect();
    let covered = [&bytes[br[0]..br[0] + br[1]], &bytes[br[2]..br[2] + br[3]]].concat();
    let certificates = if sub_filter == "adbe.x509.rsa_sha1" {
        vec![unhex(&hex_after("/Cert <").expect("adbe.x509.rsa_sha1 carries /Cert"))]
    } else {
        // ContentInfo { oid, [0] { SignedData { …, [0] certificates, … } } }
        let (_, s, e) = tlv(&contents, 0);
        let ci = kids(&contents, s, e);
        let (_, sd_s, sd_e) = tlv(&contents, ci[1].2);
        let sd = kids(&contents, sd_s, sd_e);
        let certs = sd.iter().find(|k| k.0 == 0xA0).expect("certificates [0]");
        kids(&contents, certs.2, certs.3).iter().map(|c| contents[c.1..c.3].to_vec()).collect()
    };
    Signed { bytes, sub_filter, contents, certificates, covered }
}

fn openssl() -> bool {
    Command::new("sh").arg("-c").arg("command -v openssl").output().map(|o| o.status.success()).unwrap_or(false)
}

/// The second verifier: openssl, by the route each SubFilter needs.
fn openssl_verifies(s: &Signed, label: &str) -> bool {
    let file = |name: &str, data: &[u8]| {
        let p = common::unique_temp(format!("sc_{label}_{name}"));
        std::fs::write(&p, data).unwrap();
        p
    };
    let blob_end = tlv(&s.contents, 0).2;
    let blob = &s.contents[..blob_end];
    match s.sub_filter.as_str() {
        "adbe.pkcs7.detached" => {
            let (c, d) = (file("content", &s.covered), file("cms.der", blob));
            Command::new("openssl")
                .args(["cms", "-verify", "-binary", "-noverify", "-inform", "DER", "-out", "/dev/null", "-in"])
                .arg(&d)
                .arg("-content")
                .arg(&c)
                .output()
                .unwrap()
                .status
                .success()
        }
        "adbe.pkcs7.sha1" => {
            // The content is attached: openssl prints it, and it must be
            // SHA-1 of the covered bytes.
            let d = file("cms.der", blob);
            let out = Command::new("openssl")
                .args(["cms", "-verify", "-binary", "-noverify", "-inform", "DER", "-in"])
                .arg(&d)
                .output()
                .unwrap();
            out.status.success() && out.stdout == digest::sha1(&s.covered)
        }
        "adbe.x509.rsa_sha1" => {
            let (_, start, end) = tlv(blob, 0);
            let (cert, sig, content) =
                (file("cert.der", &s.certificates[0]), file("sig.bin", &blob[start..end]), file("content", &s.covered));
            let pubkey = common::unique_temp(format!("sc_{label}_pub.pem"));
            let ok = Command::new("openssl")
                .args(["x509", "-inform", "DER", "-pubkey", "-noout", "-in"])
                .arg(&cert)
                .arg("-out")
                .arg(&pubkey)
                .status()
                .unwrap()
                .success();
            ok && Command::new("openssl")
                .args(["dgst", "-sha1", "-verify"])
                .arg(&pubkey)
                .arg("-signature")
                .arg(&sig)
                .arg(&content)
                .output()
                .unwrap()
                .status
                .success()
        }
        other => panic!("unexpected SubFilter {other}"),
    }
}

/// The checks every signed output gets: SubFilter, the embedded
/// certificate (exactly one, the leaf), and both verifiers.
fn assert_signed(out: &Path, r: Result<(), Error>, label: &str, sub_filter: &str, certificate: &str) {
    r.unwrap_or_else(|e| panic!("{label}: {e}"));
    let s = read_signed(out);
    assert_eq!(s.sub_filter, sub_filter, "{label}: the SubFilter");
    assert_eq!(s.certificates.len(), 1, "{label}: the leaf alone is embedded");
    assert_eq!(hex(&digest::sha256(&s.certificates[0])), certificate, "{label}: the PFX's certificate, not another");
    let reader = PdfFileSignature::with_document(Document::open(out).unwrap());
    let name = reader.get_sign_names(false).pop().unwrap();
    assert!(reader.verify_signature(&name), "{label}: this crate's verifier");
    if openssl() {
        assert!(openssl_verifies(&s, label), "{label}: openssl");
    }
    let _ = std::fs::remove_file(out);
}

/// A refusal: the message, and no file.
fn assert_refused(out: &Path, r: Result<(), Error>, says: &str) {
    let e = r.expect_err("must refuse");
    assert!(format!("{e}").contains(says), "the refusal says {says:?}: {e}");
    assert!(!out.exists(), "a refused signing writes nothing");
}

// ---- T9: the type decides the SubFilter -------------------------------

/// Measured: PKCS7 -> adbe.pkcs7.sha1, PKCS7Detached -> adbe.pkcs7.detached,
/// PKCS1 -> adbe.x509.rsa_sha1, all VALID; a base Signature here signs
/// detached.
#[test]
fn each_signature_type_writes_its_own_subfilter() {
    let pfx = common::pfx("default_aes");
    let pw = common::PFX_PASSWORD;
    let cases: Vec<(&str, Signature, &str)> = vec![
        ("pkcs7", (*PKCS7::with_certificate(&pfx, pw)).clone(), "adbe.pkcs7.sha1"),
        ("detached", (*PKCS7Detached::with_certificate(&pfx, pw)).clone(), "adbe.pkcs7.detached"),
        ("pkcs1", (*PKCS1::with_certificate(&pfx, pw)).clone(), "adbe.x509.rsa_sha1"),
        ("base", Signature::with_certificate(pfx.clone(), pw.into()), "adbe.pkcs7.detached"),
    ];
    for (label, sig, sub_filter) in cases {
        let (out, r) = run(label, |s| s.sign_on_page(1, "r", "c", "l", true, &rect(), &sig));
        assert_signed(&out, r, label, sub_filter, DEFAULT_AES);
    }
}

/// Measured: a certification keeps the SubFilter of the signature it
/// wraps, for all three types.
#[test]
fn a_certification_keeps_its_inner_signatures_subfilter() {
    let pfx = common::pfx("default_aes");
    let pw = common::PFX_PASSWORD;
    let cases: Vec<(&str, Signature, &str)> = vec![
        ("certify_pkcs7", (*PKCS7::with_certificate(&pfx, pw)).clone(), "adbe.pkcs7.sha1"),
        ("certify_detached", (*PKCS7Detached::with_certificate(&pfx, pw)).clone(), "adbe.pkcs7.detached"),
        ("certify_pkcs1", (*PKCS1::with_certificate(&pfx, pw)).clone(), "adbe.x509.rsa_sha1"),
    ];
    for (label, sig, sub_filter) in cases {
        let mdp = DocMDPSignature::new(&sig, DocMDPAccessPermissions::FillingInForms);
        let (out, r) = run(label, |s| s.certify_on_page(1, "r", "c", "l", true, &rect(), &mdp));
        assert_signed(&out, r, label, sub_filter, DEFAULT_AES);
    }
}

/// Measured: the page call with no signature object signs
/// adbe.x509.rsa_sha1 with the set_certificate PFX.
#[test]
fn the_page_call_without_a_signature_signs_pkcs1_with_set_certificate() {
    let (out, r) = run("setcert", |s| {
        s.set_certificate(common::pfx("rsa4096"), common::PFX_PASSWORD);
        s.sign_on_page_with_certificate(1, "r", "c", "l", true, &rect());
    });
    assert_signed(&out, r, "setcert", "adbe.x509.rsa_sha1", RSA4096);
}

// ---- T11: no certificate is a refusal ---------------------------------

/// Measured: an object without a PFX is refused on save — even when
/// set_certificate was called; the page call without set_certificate is
/// refused too. No default key signs.
#[test]
fn no_certificate_is_refused_and_nothing_is_written() {
    let objects: Vec<(&str, Signature)> = vec![
        ("pkcs7", (*PKCS7::new()).clone()),
        ("detached", (*PKCS7Detached::new()).clone()),
        ("pkcs1", (*PKCS1::new()).clone()),
        ("base", Signature::new()),
    ];
    for (label, sig) in &objects {
        let (out, r) = run(&format!("nocert_{label}"), |s| s.sign_on_page(1, "r", "c", "l", false, &rect(), sig));
        assert_refused(&out, r, "no certificate");
        let (out, r) = run(&format!("nocert_set_{label}"), |s| {
            s.set_certificate(common::pfx("default_aes"), common::PFX_PASSWORD);
            s.sign_on_page(1, "r", "c", "l", false, &rect(), sig);
        });
        assert_refused(&out, r, "no certificate");
    }
    let (out, r) = run("nocert_page_call", |s| s.sign_on_page_with_certificate(1, "r", "c", "l", false, &rect()));
    assert_refused(&out, r, "no certificate");
}

/// Measured: the signature object's certificate signs when
/// set_certificate names another.
#[test]
fn the_objects_certificate_beats_set_certificate() {
    let sig = PKCS7Detached::with_certificate(common::pfx("default_aes"), common::PFX_PASSWORD);
    let (out, r) = run("object_wins", |s| {
        s.set_certificate(common::pfx("rsa4096"), common::PFX_PASSWORD);
        s.sign_on_page(1, "r", "c", "l", false, &rect(), &sig);
    });
    assert_signed(&out, r, "object_wins", "adbe.pkcs7.detached", DEFAULT_AES);
}

/// A PFX that does not open, does not exist, or holds a key this signer
/// cannot use: refused, by name, with nothing written. The writer path
/// refuses as the file path does.
#[test]
fn an_unusable_certificate_is_refused_by_name() {
    let cases = [
        ("wrong_password", common::pfx("default_aes"), "wrong", "password does not open"),
        ("missing", common::pfx("no_such_file"), common::PFX_PASSWORD, "cannot be read"),
        ("ec_key", common::pfx("ec_key"), common::PFX_PASSWORD, "not an RSA key"),
        ("not_a_pfx", common::pfx("not_a_pfx"), common::PFX_PASSWORD, "not a readable PFX"),
    ];
    for (label, path, pw, says) in cases {
        let sig = PKCS7::with_certificate(path, pw);
        let (out, r) = run(label, |s| s.sign_on_page(1, "r", "c", "l", false, &rect(), &sig));
        assert_refused(&out, r, says);
    }
    let mut s = PdfFileSignature::with_document(Document::open(source()).unwrap());
    s.sign_on_page(1, "r", "c", "l", false, &rect(), &PKCS7::new());
    let mut sink = Vec::new();
    assert!(s.save_to_writer(&mut sink).is_err());
    assert!(sink.is_empty(), "nothing reaches the writer either");
}

// ---- T12: the leaf, alone ---------------------------------------------

/// Measured: with the CA certificate first in the PFX, the canonical
/// embeds the leaf alone.
#[test]
fn a_chain_embeds_only_the_leaf() {
    for (label, sig) in [
        ("chain_pkcs7", (*PKCS7::with_certificate(common::pfx("chain_ca_first"), common::PFX_PASSWORD)).clone()),
        ("chain_pkcs1", (*PKCS1::with_certificate(common::pfx("chain_ca_first"), common::PFX_PASSWORD)).clone()),
    ] {
        let sub_filter = if label == "chain_pkcs7" { "adbe.pkcs7.sha1" } else { "adbe.x509.rsa_sha1" };
        let (out, r) = run(label, |s| s.sign_on_page(1, "r", "c", "l", false, &rect(), &sig));
        assert_signed(&out, r, label, sub_filter, CHAIN_LEAF);
    }
}

// ---- Integrity, per form ----------------------------------------------

/// One byte changed inside the signed range — the reason "r" becomes
/// "s" — and every form stops verifying.
#[test]
fn a_change_inside_the_range_fails_every_form() {
    let pfx = common::pfx("default_aes");
    let pw = common::PFX_PASSWORD;
    for (label, sig) in [
        ("tamper_pkcs7", (*PKCS7::with_certificate(&pfx, pw)).clone()),
        ("tamper_detached", (*PKCS7Detached::with_certificate(&pfx, pw)).clone()),
        ("tamper_pkcs1", (*PKCS1::with_certificate(&pfx, pw)).clone()),
    ] {
        let (out, r) = run(label, |s| s.sign_on_page(1, "r", "c", "l", false, &rect(), &sig));
        r.unwrap();
        let mut bytes = read_signed(&out).bytes;
        let at = bytes.windows(11).rposition(|w| w == b"/Reason (r)").unwrap() + 9;
        bytes[at] = b's';
        std::fs::write(&out, &bytes).unwrap();
        let reader = PdfFileSignature::with_document(Document::open(&out).unwrap());
        let name = reader.get_sign_names(false).pop().unwrap();
        assert!(!reader.verify_signature(&name), "{label}");
        let _ = std::fs::remove_file(&out);
    }
}
