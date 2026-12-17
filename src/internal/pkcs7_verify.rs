//! PKCS#7 / CMS detached signature verification —
//! `Feedstock/PDF/Spec/pkcs7_verify.yaml` merged with its Rust overlay.
//! Strategy lock: from_scratch, std-only.
//!
//! The inverse of [`super::pkcs7_sign`]. Answers whether a DER CMS blob
//! is a valid signature over the given bytes by the key in its OWN
//! embedded certificate — integrity, not trust: a self-signed test
//! certificate verifies.
//!
//! # Why the whole check
//!
//! Presence of a signature and a range reaching the end of the file say
//! nothing about integrity: a document with ONE bit flipped inside the
//! signed range keeps both. Only the digest and the RSA check see it —
//! anchor trap 7.

use super::bignum::{self, Big};
use super::digest;
use super::pkcs7_sign::read_tlv;

/// The three outcomes. "Forged" and "unsupported" are different
/// findings, so they are not folded into one `false` here; the facade
/// does that, because its surface is a `bool`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Verdict {
    Valid,
    Invalid(String),
    CannotCheck(String),
}

const OID_RSA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01];
const OID_SHA1_RSA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x05];
const OID_SHA256_RSA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0B];
const OID_SHA384_RSA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0C];
const OID_SHA512_RSA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0D];
const OID_SHA1: &[u8] = &[0x2B, 0x0E, 0x03, 0x02, 0x1A];
const OID_SHA256: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01];
const OID_SHA384: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02];
const OID_SHA512: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03];
const OID_MESSAGE_DIGEST: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x04];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hash {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    fn from_oid(oid: &[u8]) -> Option<Hash> {
        match oid {
            o if o == OID_SHA1 => Some(Hash::Sha1),
            o if o == OID_SHA256 => Some(Hash::Sha256),
            o if o == OID_SHA384 => Some(Hash::Sha384),
            o if o == OID_SHA512 => Some(Hash::Sha512),
            _ => None,
        }
    }
    fn digest(self, data: &[u8]) -> Vec<u8> {
        match self {
            Hash::Sha1 => digest::sha1(data).to_vec(),
            Hash::Sha256 => digest::sha256(data).to_vec(),
            Hash::Sha384 => digest::sha384(data).to_vec(),
            Hash::Sha512 => digest::sha512(data).to_vec(),
        }
    }
    fn oid(self) -> &'static [u8] {
        match self {
            Hash::Sha1 => OID_SHA1,
            Hash::Sha256 => OID_SHA256,
            Hash::Sha384 => OID_SHA384,
            Hash::Sha512 => OID_SHA512,
        }
    }
}

/// A TLV: tag, and the content's byte range.
#[derive(Clone, Copy)]
struct Tlv {
    tag: u8,
    start: usize,
    end: usize,
    /// Where the whole TLV — header included — began.
    head: usize,
}

fn tlv(data: &[u8], pos: usize) -> Option<Tlv> {
    let (tag, start, end, _) = read_tlv(data, pos)?;
    Some(Tlv { tag, start, end, head: pos })
}

/// The children of a constructed TLV.
fn children(data: &[u8], parent: &Tlv) -> Option<Vec<Tlv>> {
    let mut out = Vec::new();
    let mut pos = parent.start;
    while pos < parent.end {
        let t = tlv(data, pos)?;
        pos = t.end;
        out.push(t);
    }
    Some(out)
}

/// An INTEGER's magnitude, without the sign-padding zero.
fn unsigned(bytes: &[u8]) -> &[u8] {
    let mut b = bytes;
    while b.len() > 1 && b[0] == 0 {
        b = &b[1..];
    }
    b
}

/// Verify a detached CMS signature over `content`.
///
/// `blob` may carry trailing zero padding — a PDF `/Contents` field is
/// fixed width. The blob ends where its OWN outer DER length says, never
/// where the zeros start: a DER blob can legitimately end in 0x00.
pub(crate) fn verify_detached(content: &[u8], blob: &[u8]) -> Verdict {
    match verify_inner(content, blob) {
        Ok(v) => v,
        Err(why) => Verdict::CannotCheck(why),
    }
}

fn verify_inner(content: &[u8], blob: &[u8]) -> Result<Verdict, String> {
    let d = blob;
    // ContentInfo ::= SEQUENCE { contentType, [0] EXPLICIT content }
    let ci = tlv(d, 0).ok_or("not DER")?;
    let ci_kids = children(d, &ci).ok_or("ContentInfo")?;
    let explicit0 = ci_kids.get(1).ok_or("no content")?;
    let sd = tlv(d, explicit0.start).ok_or("SignedData")?;
    let sd_kids = children(d, &sd).ok_or("SignedData children")?;

    // SignedData: version, digestAlgorithms, encapContentInfo,
    // [0] certificates?, [1] crls?, signerInfos
    let certs: Vec<Tlv> = match sd_kids.iter().find(|t| t.tag == 0xA0) {
        Some(c) => children(d, c).ok_or("certificates")?,
        None => Vec::new(),
    };
    let signer_infos = sd_kids.last().ok_or("no signerInfos")?;
    let infos = children(d, signer_infos).ok_or("signerInfos")?;
    let si = infos.first().ok_or("no SignerInfo")?;
    let si_kids = children(d, si).ok_or("SignerInfo")?;

    // SignerInfo: version, sid, digestAlgorithm, [0] signedAttrs?,
    // signatureAlgorithm, signature, [1] unsignedAttrs?
    let mut it = si_kids.iter();
    let _version = it.next().ok_or("SignerInfo version")?;
    let sid = it.next().ok_or("sid")?;
    let digest_alg = it.next().ok_or("digestAlgorithm")?;
    let mut next = it.next().ok_or("SignerInfo truncated")?;
    let signed_attrs = if next.tag == 0xA0 {
        let a = next;
        next = it.next().ok_or("signatureAlgorithm")?;
        Some(a)
    } else {
        None
    };
    let sig_alg = next;
    let signature = it.next().ok_or("signature")?;
    if signature.tag != 0x04 {
        return Err("signature is not an OCTET STRING".into());
    }

    // The digest algorithm.
    let dalg = children(d, digest_alg).ok_or("digestAlgorithm")?;
    let hash = dalg
        .first()
        .filter(|o| o.tag == 0x06)
        .and_then(|o| Hash::from_oid(&d[o.start..o.end]))
        .ok_or("unsupported digest algorithm")?;

    // TRAP 3: `rsaEncryption` and `<hash>WithRSAEncryption` both mean
    // RSASSA-PKCS1-v1_5. Measured: this crate writes the first, the
    // canonical the second. A combined name whose hash disagrees with
    // digestAlgorithm is malformed.
    let salg = children(d, sig_alg).ok_or("signatureAlgorithm")?;
    let soid = salg.first().filter(|o| o.tag == 0x06).ok_or("signatureAlgorithm OID")?;
    let soid = &d[soid.start..soid.end];
    let implied = match soid {
        o if o == OID_RSA => None,
        o if o == OID_SHA1_RSA => Some(Hash::Sha1),
        o if o == OID_SHA256_RSA => Some(Hash::Sha256),
        o if o == OID_SHA384_RSA => Some(Hash::Sha384),
        o if o == OID_SHA512_RSA => Some(Hash::Sha512),
        _ => return Err("unsupported signature algorithm (not RSA PKCS#1 v1.5)".into()),
    };
    if let Some(h) = implied {
        if h != hash {
            return Err("signatureAlgorithm's hash disagrees with digestAlgorithm".into());
        }
    }

    // TRAP 6: the signer's certificate, by its identifier.
    if sid.tag != 0x30 {
        return Err("signer identified by subjectKeyIdentifier, which this verifier does not match".into());
    }
    let sid_kids = children(d, sid).ok_or("issuerAndSerialNumber")?;
    let sid_issuer = sid_kids.first().ok_or("sid issuer")?;
    let sid_serial = sid_kids.get(1).ok_or("sid serial")?;
    let want_issuer = &d[sid_issuer.head..sid_issuer.end];
    let want_serial = unsigned(&d[sid_serial.start..sid_serial.end]);

    let (n, e) = certs
        .iter()
        .find_map(|cert| {
            let c = children(d, cert)?;
            let tbs = children(d, c.first()?)?;
            // tbsCertificate: [0] version?, serial, signature, issuer, validity, subject, spki
            let off = usize::from(tbs.first()?.tag == 0xA0);
            let serial = tbs.get(off)?;
            let issuer = tbs.get(off + 2)?;
            if unsigned(&d[serial.start..serial.end]) != want_serial
                || &d[issuer.head..issuer.end] != want_issuer
            {
                return None;
            }
            rsa_public_key(d, tbs.get(off + 5)?)
        })
        .ok_or("no certificate matches the signer")?;

    // TRAP 8: an encapsulated content (adbe.pkcs7.sha1) is what the
    // signature is over — and it must itself be SHA-1 of the covered
    // bytes, or a valid signature over SOME OTHER document's digest
    // would verify.
    let encap = sd_kids.get(2).ok_or("no encapContentInfo")?;
    let e_content = match children(d, encap).ok_or("encapContentInfo")?.get(1) {
        None => None,
        Some(explicit) => {
            let os = tlv(d, explicit.start).filter(|t| t.tag == 0x04).ok_or("eContent is not an OCTET STRING")?;
            Some(&d[os.start..os.end])
        }
    };
    let content: &[u8] = match e_content {
        None => content,
        Some(e) => {
            if e != digest::sha1(content) {
                return Ok(Verdict::Invalid(
                    "the encapsulated content is not the SHA-1 digest of the signed bytes".into(),
                ));
            }
            e
        }
    };

    // What the signature is over.
    let content_digest = hash.digest(content);
    let signed_bytes: Vec<u8> = match signed_attrs {
        None => content.to_vec(),
        Some(attrs) => {
            // The messageDigest attribute must name THIS content.
            let mut found = None;
            for a in children(d, attrs).ok_or("signedAttrs")? {
                let ak = children(d, &a).ok_or("attribute")?;
                let (Some(oid), Some(vals)) = (ak.first(), ak.get(1)) else { continue };
                if &d[oid.start..oid.end] == OID_MESSAGE_DIGEST {
                    let v = children(d, vals).ok_or("messageDigest value")?;
                    let os = v.first().ok_or("messageDigest empty")?;
                    found = Some(d[os.start..os.end].to_vec());
                }
            }
            let Some(md) = found else {
                return Err("signedAttrs without a messageDigest".into());
            };
            if md != content_digest {
                return Ok(Verdict::Invalid(
                    "the messageDigest attribute does not match the signed bytes".into(),
                ));
            }
            // TRAP 2: signed as a SET OF (0x31), stored under [0] (0xA0).
            let mut der = d[attrs.head..attrs.end].to_vec();
            der[0] = 0x31;
            der
        }
    };
    let to_verify = hash.digest(&signed_bytes);

    Ok(rsassa_pkcs1_v15(&d[signature.start..signature.end], &n, &e, hash, &to_verify))
}

/// TRAP 4: RSASSA-PKCS1-v1_5 — rebuild the WHOLE encoding, compare.
fn rsassa_pkcs1_v15(sig: &[u8], n: &[u8], e: &[u8], hash: Hash, to_verify: &[u8]) -> Verdict {
    let k = n.len();
    if sig.len() > k {
        return Verdict::Invalid("signature longer than the modulus".into());
    }
    let m = bignum::modpow(&Big::from_be_bytes(sig), e, &Big::from_be_bytes(n));
    let em = m.to_be_bytes(k);
    let prefixes = digest_info_prefixes(hash);
    let matches = prefixes.iter().any(|prefix| {
        let t_len = prefix.len() + to_verify.len();
        if k < t_len + 11 {
            return false;
        }
        let mut expected = Vec::with_capacity(k);
        expected.push(0x00);
        expected.push(0x01);
        expected.extend(std::iter::repeat_n(0xFF, k - t_len - 3));
        expected.push(0x00);
        expected.extend_from_slice(prefix);
        expected.extend_from_slice(to_verify);
        expected == em
    });
    if matches {
        Verdict::Valid
    } else {
        Verdict::Invalid("the RSA signature does not match the signed bytes".into())
    }
}

/// The RSA `(n, e)` of a `SubjectPublicKeyInfo` TLV.
fn rsa_public_key(d: &[u8], spki: &Tlv) -> Option<(Vec<u8>, Vec<u8>)> {
    let spki_kids = children(d, spki)?;
    let bits = spki_kids.get(1)?;
    if bits.tag != 0x03 || d.get(bits.start) != Some(&0) {
        return None;
    }
    let key = tlv(d, bits.start + 1)?;
    let k = children(d, &key)?;
    let n = unsigned(&d[k.first()?.start..k.first()?.end]).to_vec();
    let e = unsigned(&d[k.get(1)?.start..k.get(1)?.end]).to_vec();
    Some((n, e))
}

/// Verify an adbe.x509.rsa_sha1 signature (TRAP 9): `octets` is the
/// `/Contents` value — a DER OCTET STRING around a PKCS#1 signature,
/// with zero padding after it — and `certificate` the `/Cert` DER. The
/// signed digest is SHA-1 of `content`.
pub(crate) fn verify_pkcs1(content: &[u8], octets: &[u8], certificate: &[u8]) -> Verdict {
    let Some(os) = tlv(octets, 0).filter(|t| t.tag == 0x04) else {
        return Verdict::CannotCheck("/Contents is not a DER OCTET STRING".into());
    };
    let key = (|| {
        let cert = tlv(certificate, 0)?;
        let tbs_tlv = *children(certificate, &cert)?.first()?;
        let tbs = children(certificate, &tbs_tlv)?;
        let off = usize::from(tbs.first()?.tag == 0xA0);
        rsa_public_key(certificate, tbs.get(off + 5)?)
    })();
    let Some((n, e)) = key else {
        return Verdict::CannotCheck("/Cert holds no readable RSA certificate".into());
    };
    let to_verify = digest::sha1(content);
    rsassa_pkcs1_v15(&octets[os.start..os.end], &n, &e, Hash::Sha1, &to_verify)
}

/// The DigestInfo prefix for `hash`, with the NULL parameters RFC 8017
/// requires and without them, as some signers omit them. Each is still
/// compared as a WHOLE encoding — accepting two exact strings is not
/// searching the block.
fn digest_info_prefixes(hash: Hash) -> Vec<Vec<u8>> {
    let oid = hash.oid();
    let dlen = match hash {
        Hash::Sha1 => 20u8,
        Hash::Sha256 => 32,
        Hash::Sha384 => 48,
        Hash::Sha512 => 64,
    };
    let algid_with_null = [&[0x06, oid.len() as u8][..], oid, &[0x05, 0x00]].concat();
    let algid_without = [&[0x06, oid.len() as u8][..], oid].concat();
    let build = |algid: &[u8]| -> Vec<u8> {
        let alg_seq = [&[0x30, algid.len() as u8][..], algid].concat();
        let inner = [alg_seq.as_slice(), &[0x04, dlen]].concat();
        let total = inner.len() + dlen as usize;
        [&[0x30, total as u8][..], inner.as_slice()].concat()
    };
    vec![build(&algid_with_null), build(&algid_without)]
}

#[cfg(test)]
mod tests {
    //! The anchor's negative controls, at the blob level. Every blob here
    //! is HAND-BUILT from the bundled test key: no measured implementation
    //! writes signed attributes, two certificates, or unsigned attributes,
    //! so those cases cannot be captured — only constructed.
    use super::*;
    use crate::internal::pkcs7_keymat::{RSA_D, RSA_N, SIGNER_CERT_DER};
    use crate::internal::rsa::test_key;

    fn sign_detached(content: &[u8]) -> Vec<u8> {
        crate::internal::pkcs7_sign::sign_detached(content, &test_key::identity()).unwrap()
    }

    const CONTENT: &[u8] = b"%PDF-1.7 the bytes a signature covers";

    fn len(n: usize) -> Vec<u8> {
        if n < 0x80 {
            vec![n as u8]
        } else if n < 0x100 {
            vec![0x81, n as u8]
        } else {
            vec![0x82, (n >> 8) as u8, n as u8]
        }
    }
    fn t(tag: u8, c: &[u8]) -> Vec<u8> {
        [&[tag][..], &len(c.len()), c].concat()
    }
    fn algid(oid: &[u8]) -> Vec<u8> {
        t(0x30, &[t(0x06, oid), vec![0x05, 0x00]].concat())
    }
    /// Raw RSA with the bundled private key over an arbitrary block.
    fn rsa_raw(em: &[u8]) -> Vec<u8> {
        bignum::modpow(&Big::from_be_bytes(em), &RSA_D, &Big::from_be_bytes(&RSA_N)).to_be_bytes(256)
    }
    fn emsa(digest: &[u8]) -> Vec<u8> {
        let prefix = &digest_info_prefixes(Hash::Sha256)[0];
        let mut em = vec![0x00, 0x01];
        em.extend(std::iter::repeat_n(0xFF, 256 - 3 - prefix.len() - digest.len()));
        em.push(0x00);
        em.extend_from_slice(prefix);
        em.extend_from_slice(digest);
        em
    }
    /// issuerAndSerialNumber of a certificate.
    fn ias(cert: &[u8]) -> Vec<u8> {
        let c = tlv(cert, 0).unwrap();
        let tbs = tlv(cert, c.start).unwrap();
        let kids = children(cert, &tbs).unwrap();
        let off = usize::from(kids[0].tag == 0xA0);
        let serial = &kids[off];
        let issuer = &kids[off + 2];
        t(0x30, &[&cert[issuer.head..issuer.end], &cert[serial.head..serial.end]].concat())
    }
    /// A whole ContentInfo around one SignerInfo.
    fn blob(certs: &[Vec<u8>], signer_info: &[u8]) -> Vec<u8> {
        let sd = t(
            0x30,
            &[
                t(0x02, &[1]),
                t(0x31, &algid(OID_SHA256)),
                t(0x30, &t(0x06, &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x01])),
                t(0xA0, &certs.concat()),
                t(0x31, signer_info),
            ]
            .concat(),
        );
        t(
            0x30,
            &[t(0x06, &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x02]), t(0xA0, &sd)].concat(),
        )
    }
    fn signer_info(sig_alg: &[u8], attrs: Option<&[u8]>, signature: &[u8], tail: &[u8]) -> Vec<u8> {
        let mut si = [t(0x02, &[1]), ias(&SIGNER_CERT_DER), algid(OID_SHA256)].concat();
        if let Some(a) = attrs {
            si.extend(t(0xA0, a));
        }
        si.extend(algid(sig_alg));
        si.extend(t(0x04, signature));
        si.extend_from_slice(tail);
        t(0x30, &si)
    }
    fn direct(sig_alg: &[u8], content: &[u8]) -> Vec<u8> {
        let sig = rsa_raw(&emsa(&digest::sha256(content)));
        blob(&[SIGNER_CERT_DER.to_vec()], &signer_info(sig_alg, None, &sig, &[]))
    }
    /// Signed attributes: contentType + messageDigest, signed AS A SET.
    fn with_attrs(md: &[u8], set_tag: u8) -> Vec<u8> {
        let ct = t(0x30, &[t(0x06, &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x03]),
            t(0x31, &t(0x06, &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x01]))].concat());
        let mda = t(0x30, &[t(0x06, OID_MESSAGE_DIGEST), t(0x31, &t(0x04, md))].concat());
        let attrs = [ct, mda].concat();
        let signed = t(set_tag, &attrs);
        let sig = rsa_raw(&emsa(&digest::sha256(&signed)));
        blob(&[SIGNER_CERT_DER.to_vec()], &signer_info(OID_SHA256_RSA, Some(&attrs), &sig, &[]))
    }

    #[test]
    fn this_crates_own_signer_verifies_and_one_flipped_bit_does_not() {
        let b = sign_detached(CONTENT);
        assert_eq!(verify_detached(CONTENT, &b), Verdict::Valid);
        let mut altered = CONTENT.to_vec();
        altered[10] ^= 1;
        assert!(matches!(verify_detached(&altered, &b), Verdict::Invalid(_)), "T7");
    }

    #[test]
    fn both_names_for_the_algorithm_are_accepted() {
        // T3: rsaEncryption (this crate's signer) and sha256WithRSA (the canonical's).
        assert_eq!(verify_detached(CONTENT, &direct(OID_RSA, CONTENT)), Verdict::Valid);
        assert_eq!(verify_detached(CONTENT, &direct(OID_SHA256_RSA, CONTENT)), Verdict::Valid);
        // A combined name whose hash disagrees with digestAlgorithm is malformed.
        assert!(matches!(
            verify_detached(CONTENT, &direct(OID_SHA1_RSA, CONTENT)),
            Verdict::CannotCheck(_)
        ));
    }

    #[test]
    fn signed_attributes_are_verified_as_a_set_and_must_name_the_content() {
        let md = digest::sha256(CONTENT);
        assert_eq!(verify_detached(CONTENT, &with_attrs(&md, 0x31)), Verdict::Valid, "T1");
        // T2's negative control: signed over the STORED [0] tag.
        assert!(matches!(verify_detached(CONTENT, &with_attrs(&md, 0xA0)), Verdict::Invalid(_)), "T2");
        // A valid signature over attributes that name OTHER content.
        let other = digest::sha256(b"something else");
        assert!(matches!(verify_detached(CONTENT, &with_attrs(&other, 0x31)), Verdict::Invalid(_)));
    }

    #[test]
    fn the_whole_encoding_is_compared_not_searched() {
        // T4: the right DigestInfo and digest at the end of a block whose
        // padding is wrong. A verifier searching for the digest accepts it.
        let good = emsa(&digest::sha256(CONTENT));
        let mut bad_type = good.clone();
        bad_type[1] = 0x02;
        let mut bad_pad = good.clone();
        bad_pad[20] = 0x7F;
        for em in [bad_type, bad_pad] {
            let b = blob(&[SIGNER_CERT_DER.to_vec()], &signer_info(OID_RSA, None, &rsa_raw(&em), &[]));
            assert!(matches!(verify_detached(CONTENT, &b), Verdict::Invalid(_)), "T4");
        }
    }

    #[test]
    fn padding_is_ignored_and_a_blob_ending_in_zero_is_not_cut() {
        // T5: trailing zeros are padding...
        let mut padded = sign_detached(CONTENT);
        padded.extend(std::iter::repeat_n(0u8, 500));
        assert_eq!(verify_detached(CONTENT, &padded), Verdict::Valid);
        // ...but a DER blob may END in 0x00: unsigned attributes [1]
        // holding INTEGER 0. Trimming zeros would cut it.
        let sig = rsa_raw(&emsa(&digest::sha256(CONTENT)));
        let unsigned_attrs = t(0xA1, &t(0x30, &[t(0x06, &[0x2B, 0x06, 0x01]), t(0x31, &[0x02, 0x01, 0x00])].concat()));
        let b = blob(&[SIGNER_CERT_DER.to_vec()], &signer_info(OID_RSA, None, &sig, &unsigned_attrs));
        assert_eq!(*b.last().unwrap(), 0x00, "CONTROL: the blob really ends in a zero byte");
        assert_eq!(verify_detached(CONTENT, &b), Verdict::Valid);
        let mut b = b;
        b.extend(std::iter::repeat_n(0u8, 300));
        assert_eq!(verify_detached(CONTENT, &b), Verdict::Valid);
    }

    #[test]
    fn the_signers_certificate_is_found_by_its_identifier() {
        // T6: a decoy certificate FIRST — another serial, another modulus.
        let mut decoy = SIGNER_CERT_DER.to_vec();
        let n_at = decoy.windows(16).position(|w| w == &RSA_N[..16]).expect("modulus in the cert");
        decoy[n_at + 40] ^= 0x55;
        let c = tlv(&decoy, 0).unwrap();
        let tbs = tlv(&decoy, c.start).unwrap();
        let kids = children(&decoy, &tbs).unwrap();
        let serial = &kids[usize::from(kids[0].tag == 0xA0)];
        decoy[serial.end - 1] ^= 0x01;

        let sig = rsa_raw(&emsa(&digest::sha256(CONTENT)));
        let si = signer_info(OID_RSA, None, &sig, &[]);
        let decoy_first = blob(&[decoy.clone(), SIGNER_CERT_DER.to_vec()], &si);
        assert_eq!(verify_detached(CONTENT, &decoy_first), Verdict::Valid, "T6");
        let only_decoy = blob(&[decoy], &si);
        assert!(matches!(verify_detached(CONTENT, &only_decoy), Verdict::CannotCheck(_)), "no match");
    }

    #[test]
    fn three_outcomes_garbage_cannot_be_checked() {
        assert!(matches!(verify_detached(CONTENT, b"not a CMS blob"), Verdict::CannotCheck(_)));
        assert!(matches!(verify_detached(CONTENT, &[]), Verdict::CannotCheck(_)));
    }

    /// TRAP 8: the adbe.pkcs7.sha1 form verifies over its eContent — and
    /// only for the bytes whose digest that eContent is.
    #[test]
    fn sha1_form_verifies_and_its_content_must_be_the_digest_of_these_bytes() {
        let b = crate::internal::pkcs7_sign::sign_sha1(CONTENT, &test_key::identity()).unwrap();
        assert_eq!(verify_detached(CONTENT, &b), Verdict::Valid);
        // The same, valid, CMS over other bytes: the signature over the
        // eContent still checks; only the eContent-to-range check sees it.
        match verify_detached(b"%PDF-1.7 some other document", &b) {
            Verdict::Invalid(why) => assert!(why.contains("encapsulated content"), "{why}"),
            v => panic!("{v:?}"),
        }
    }

    fn pkcs1_octets(content: &[u8]) -> Vec<u8> {
        let id = test_key::identity();
        let info = crate::internal::pkcs7_sign::digest_info(OID_SHA1, &digest::sha1(content));
        let sig = crate::internal::rsa::sign_digest_info(&id.key, &info).unwrap();
        crate::internal::pkcs7_sign::octet_string(&sig)
    }

    /// TRAP 9: adbe.x509.rsa_sha1 — an OCTET STRING, zero-padded, and the
    /// key from `/Cert`.
    #[test]
    fn pkcs1_form_verifies_through_its_octet_string_and_cert() {
        let mut octets = pkcs1_octets(CONTENT);
        octets.extend(std::iter::repeat_n(0u8, 300));
        assert_eq!(verify_pkcs1(CONTENT, &octets, &SIGNER_CERT_DER), Verdict::Valid);
        let mut altered = CONTENT.to_vec();
        altered[3] ^= 1;
        assert!(matches!(verify_pkcs1(&altered, &octets, &SIGNER_CERT_DER), Verdict::Invalid(_)));
        // The raw signature, without its OCTET STRING, is not this form.
        let raw = pkcs1_octets(CONTENT)[4..].to_vec();
        assert!(matches!(verify_pkcs1(CONTENT, &raw, &SIGNER_CERT_DER), Verdict::CannotCheck(_)));
        // Nor is a CMS blob.
        assert!(matches!(verify_pkcs1(CONTENT, &sign_detached(CONTENT), &SIGNER_CERT_DER), Verdict::CannotCheck(_)));
        // No certificate, no key.
        assert!(matches!(verify_pkcs1(CONTENT, &octets, &[]), Verdict::CannotCheck(_)));
    }
}
