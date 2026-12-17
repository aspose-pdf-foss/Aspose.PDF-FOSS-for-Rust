//! From-scratch PKCS#7 / CMS `SignedData` (RFC 5652) for a PDF signature
//! dictionary's `/Contents`, signed with a caller's RSA key and
//! certificate. Two forms:
//!
//! * `adbe.pkcs7.detached` — no encapsulated content; RSA-PKCS#1-v1.5
//!   over `SHA-256(content)`.
//! * `adbe.pkcs7.sha1` — the encapsulated content is `SHA-1(content)`,
//!   and the RSA signature is over SHA-1 OF THAT CONTENT.
//!
//! No signed attributes in either: the signature is over the content
//! digest directly (RFC 5652 §5.4), as the canonical writes it.

use super::digest::{sha1, sha256};
use super::pkcs12::Identity;
use super::rsa;

// ---- DER primitives --------------------------------------------------

fn der_len(n: usize) -> Vec<u8> {
    if n < 0x80 {
        vec![n as u8]
    } else {
        let mut be = Vec::new();
        let mut v = n;
        while v > 0 {
            be.insert(0, (v & 0xff) as u8);
            v >>= 8;
        }
        let mut out = vec![0x80 | be.len() as u8];
        out.extend(be);
        out
    }
}

fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend(der_len(content.len()));
    out.extend_from_slice(content);
    out
}

fn seq(content: &[u8]) -> Vec<u8> {
    tlv(0x30, content)
}
fn set(content: &[u8]) -> Vec<u8> {
    tlv(0x31, content)
}
fn integer(bytes: &[u8]) -> Vec<u8> {
    // Strip leading zeros, then re-add one if the high bit is set
    // (DER INTEGER is signed).
    let mut b = bytes;
    while b.len() > 1 && b[0] == 0 {
        b = &b[1..];
    }
    if !b.is_empty() && b[0] & 0x80 != 0 {
        let mut v = vec![0u8];
        v.extend_from_slice(b);
        tlv(0x02, &v)
    } else {
        tlv(0x02, b)
    }
}
pub(crate) fn octet_string(content: &[u8]) -> Vec<u8> {
    tlv(0x04, content)
}
fn oid(value: &[u8]) -> Vec<u8> {
    tlv(0x06, value)
}
fn explicit(tag_no: u8, content: &[u8]) -> Vec<u8> {
    tlv(0xA0 | tag_no, content)
}
const NULL: [u8; 2] = [0x05, 0x00];

// Object identifiers (value bytes only).
const OID_SIGNED_DATA: [u8; 9] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x02];
const OID_DATA: [u8; 9] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x01];
const OID_SHA256: [u8; 9] = [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01];
const OID_SHA1: [u8; 5] = [0x2b, 0x0e, 0x03, 0x02, 0x1a];
const OID_RSA: [u8; 9] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];

fn algid(oid_value: &[u8]) -> Vec<u8> {
    let mut c = oid(oid_value);
    c.extend_from_slice(&NULL);
    seq(&c)
}

// ---- Minimal TLV reader (cert issuer + serial extraction) ------------

/// Read one DER TLV at `pos`; return `(tag, content_start, content_end,
/// next_pos)`.
pub(crate) fn read_tlv(data: &[u8], pos: usize) -> Option<(u8, usize, usize, usize)> {
    if pos + 1 >= data.len() {
        return None;
    }
    let tag = data[pos];
    let l0 = data[pos + 1];
    let (len, hdr) = if l0 < 0x80 {
        (l0 as usize, 2)
    } else {
        let nb = (l0 & 0x7f) as usize;
        if pos + 2 + nb > data.len() {
            return None;
        }
        let mut len = 0usize;
        for i in 0..nb {
            len = (len << 8) | data[pos + 2 + i] as usize;
        }
        (len, 2 + nb)
    };
    let start = pos + hdr;
    let end = start + len;
    if end > data.len() {
        return None;
    }
    Some((tag, start, end, end))
}

/// The `IssuerAndSerialNumber` SEQUENCE built from `cert`'s issuer Name
/// and serialNumber.
fn issuer_and_serial(cert: &[u8]) -> Option<Vec<u8>> {
    // Certificate ::= SEQUENCE { tbsCertificate ::= SEQUENCE { ... } ... }
    let (_, tbs_start, _, _) = read_tlv(cert, 0)?; // outer SEQUENCE content
    let (_, fields_start, fields_end, _) = read_tlv(cert, tbs_start)?; // tbs SEQUENCE content
    let mut pos = fields_start;
    // Optional [0] version.
    let (tag, _, _, after) = read_tlv(cert, pos)?;
    if tag == 0xA0 {
        pos = after;
    }
    // serialNumber INTEGER (full TLV).
    let (_, _, _, after_serial) = read_tlv(cert, pos)?;
    let serial = cert[pos..after_serial].to_vec();
    pos = after_serial;
    // signature AlgorithmIdentifier SEQUENCE.
    let (_, _, _, after_sigalg) = read_tlv(cert, pos)?;
    pos = after_sigalg;
    // issuer Name (full SEQUENCE TLV).
    let (_, _, _, after_issuer) = read_tlv(cert, pos)?;
    if after_issuer > fields_end {
        return None;
    }
    let issuer = cert[pos..after_issuer].to_vec();

    let mut c = issuer;
    c.extend(serial);
    Some(seq(&c))
}

// ---- SignedData assembly --------------------------------------------

/// `DigestInfo ::= SEQUENCE { AlgorithmIdentifier, OCTET STRING digest }`
/// (RFC 8017 §9.2) — what RSASSA-PKCS1-v1_5 signs.
pub(crate) fn digest_info(oid_value: &[u8], digest: &[u8]) -> Vec<u8> {
    let mut c = algid(oid_value);
    c.extend(octet_string(digest));
    seq(&c)
}

/// The adbe.pkcs7.detached form: no eContent, RSA over SHA-256(content).
///
/// `None` when the certificate's issuer and serial cannot be read or the
/// key cannot sign — never a blob that cannot verify.
pub(crate) fn sign_detached(content: &[u8], id: &Identity) -> Option<Vec<u8>> {
    let signature = rsa::sign_digest_info(&id.key, &digest_info(&OID_SHA256, &sha256(content)))?;
    signed_data(id, &OID_SHA256, None, &signature)
}

/// The adbe.pkcs7.sha1 form: eContent = SHA-1(content), and the RSA
/// signature is over SHA-1 OF THE eContent — with no signed attributes
/// the message digest is the digest of the encapsulated content
/// (RFC 5652 §5.4), not of the bytes it describes.
pub(crate) fn sign_sha1(content: &[u8], id: &Identity) -> Option<Vec<u8>> {
    let e_content = sha1(content);
    let signature = rsa::sign_digest_info(&id.key, &digest_info(&OID_SHA1, &sha1(&e_content)))?;
    signed_data(id, &OID_SHA1, Some(&e_content), &signature)
}

/// `ContentInfo { signedData, [0] SignedData }` around one SignerInfo.
/// Only the signer's own certificate is embedded.
fn signed_data(id: &Identity, digest_oid: &[u8], e_content: Option<&[u8]>, signature: &[u8]) -> Option<Vec<u8>> {
    // SignerInfo ::= SEQUENCE { version(1), sid, digestAlg, sigAlg, sig }
    let mut signer = Vec::new();
    signer.extend(integer(&[1]));
    signer.extend(issuer_and_serial(&id.certificate)?);
    signer.extend(algid(digest_oid));
    signer.extend(algid(&OID_RSA));
    signer.extend(octet_string(signature));
    let signer_info = seq(&signer);

    // EncapsulatedContentInfo ::= SEQUENCE { eContentType,
    //                                        [0] EXPLICIT OCTET STRING OPTIONAL }
    let mut encap = oid(&OID_DATA);
    if let Some(c) = e_content {
        encap.extend(explicit(0, &octet_string(c)));
    }

    // SignedData ::= SEQUENCE { version, digestAlgs SET, encapContentInfo,
    //                           [0] certificates, signerInfos SET }
    let mut sd = Vec::new();
    sd.extend(integer(&[1]));
    sd.extend(set(&algid(digest_oid)));
    sd.extend(seq(&encap));
    sd.extend(explicit(0, &id.certificate));
    sd.extend(set(&signer_info));
    let signed_data = seq(&sd);

    // ContentInfo ::= SEQUENCE { OID signedData, [0] EXPLICIT SignedData }
    let mut ci = oid(&OID_SIGNED_DATA);
    ci.extend(explicit(0, &signed_data));
    Some(seq(&ci))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::internal::rsa::test_key;

    /// The children of the TLV at `pos`, as `(tag, start, end)`.
    fn kids(d: &[u8], pos: usize) -> Vec<(u8, usize, usize)> {
        let (_, mut p, end, _) = read_tlv(d, pos).unwrap();
        let mut out = Vec::new();
        while p < end {
            let (tag, s, e, next) = read_tlv(d, p).unwrap();
            out.push((tag, s, e));
            p = next;
        }
        out
    }

    /// SignedData's children: version, digestAlgorithms, encap, certs, signerInfos.
    fn signed_data_kids(der: &[u8]) -> Vec<(u8, usize, usize)> {
        let ci = kids(der, 0);
        let explicit0 = ci[1];
        kids(der, explicit0.1)
    }

    #[test]
    fn detached_has_no_econtent_and_only_the_signers_certificate() {
        let id = test_key::identity();
        let der = sign_detached(b"hello world", &id).unwrap();
        let sd = signed_data_kids(&der);
        let encap = kids(&der, sd[2].1 - 2);
        assert_eq!(encap.len(), 1, "detached: eContentType only");
        let certs = sd[3];
        assert_eq!(certs.0, 0xA0);
        assert_eq!(&der[certs.1..certs.2], &id.certificate[..], "exactly the leaf, once");
    }

    #[test]
    fn sha1_encapsulates_the_digest_of_the_content() {
        let id = test_key::identity();
        let der = sign_sha1(b"hello world", &id).unwrap();
        let sd = signed_data_kids(&der);
        // digestAlgorithms { sha1 }
        assert!(der[sd[1].1..sd[1].2].windows(OID_SHA1.len()).any(|w| w == OID_SHA1));
        // encapContentInfo { data, [0] { OCTET STRING SHA-1(content) } }
        let encap = kids(&der, sd[2].1 - 2);
        assert_eq!(encap.len(), 2);
        let inner = kids(&der, encap[1].1 - 2);
        let (tag, s, e) = inner[0];
        assert_eq!(tag, 0x04);
        assert_eq!(&der[s..e], &sha1(b"hello world"));
    }

    #[test]
    fn an_unreadable_certificate_gives_no_blob() {
        let mut id = test_key::identity();
        id.certificate = vec![0x30, 0x03, 0x02, 0x01, 0x01];
        assert_eq!(sign_detached(b"x", &id), None);
        assert_eq!(sign_sha1(b"x", &id), None);
    }
}

#[cfg(test)]
mod openssl_tests {
    use super::*;
    use crate::internal::rsa::test_key;
    use std::process::Command;

    fn openssl() -> bool {
        Command::new("sh").arg("-c").arg("command -v openssl").output().map(|o| o.status.success()).unwrap_or(false)
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("aspose_pkcs7_{}_{name}", std::process::id()))
    }

    #[test]
    fn openssl_verifies_detached_signature() {
        if !openssl() {
            eprintln!("openssl not available — skipping");
            return;
        }
        let content = b"The quick brown fox jumps over the lazy dog.";
        let der = sign_detached(content, &test_key::identity()).unwrap();
        let (cpath, dpath) = (scratch("detached_content.bin"), scratch("detached_sig.der"));
        std::fs::write(&cpath, content).unwrap();
        std::fs::write(&dpath, &der).unwrap();
        let cmd = format!(
            "openssl cms -verify -binary -inform DER -in '{}' -content '{}' -noverify -out /dev/null 2>/dev/null",
            dpath.display(),
            cpath.display()
        );
        let status = Command::new("sh").arg("-c").arg(&cmd).status().unwrap();
        let _ = std::fs::remove_file(&cpath);
        let _ = std::fs::remove_file(&dpath);
        assert!(status.success(), "openssl failed to verify the detached PKCS#7");
    }

    /// The anchor's gate for the sha1 form: openssl verifies the attached
    /// content and prints exactly SHA-1(content).
    #[test]
    fn openssl_verifies_sha1_signature_and_its_content_is_the_digest() {
        if !openssl() {
            eprintln!("openssl not available — skipping");
            return;
        }
        let content = b"The quick brown fox jumps over the lazy dog.";
        let der = sign_sha1(content, &test_key::identity()).unwrap();
        let dpath = scratch("sha1_sig.der");
        std::fs::write(&dpath, &der).unwrap();
        let out = Command::new("openssl")
            .args(["cms", "-verify", "-binary", "-inform", "DER", "-noverify", "-in"])
            .arg(&dpath)
            .output()
            .unwrap();
        let _ = std::fs::remove_file(&dpath);
        assert!(out.status.success(), "openssl failed to verify: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.stdout, sha1(content).to_vec());
    }
}
