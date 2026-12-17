//! PKCS#12 (PFX) — read a signing identity: an RSA private key and the
//! certificate whose public key is that key's. Against the `pkcs12`
//! anchor (RFC 7292, RFC 8018, RFC 2268, NIST SP 800-67).
//!
//! Pure: bytes and a password in, an [`Identity`] or a [`Refusal`] out.
//! The refusals are distinct because the caller's remedy differs — a
//! wrong password, an algorithm this reader does not implement, and a
//! file that is not a PFX are three different problems (anchor trap 9).
//!
//! What is read: the MAC (HMAC-SHA-1/256/384/512 keyed by the RFC 7292
//! KDF); PBES2 with PBKDF2 (HMAC-SHA-1/256/384/512) and AES-128/256-CBC
//! or DES-EDE3-CBC; the RFC 7292 PBE schemes with SHA-1 and three-key or
//! two-key Triple DES, RC2-128 or RC2-40; plain and shrouded key bags,
//! certificate bags and nested SafeContents. DER only — a BER
//! indefinite-length encoding is refused as malformed.
//!
//! Only the decryption directions of DES and RC2 exist: this module
//! reads PFX files, it never writes them.

use super::{aes_cbc, digest};
use std::fmt;

// ===================================================================
// What comes out
// ===================================================================

/// An RSA private key, as big-endian unsigned magnitudes (no leading
/// zero bytes).
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct RsaPrivateKey {
    pub(crate) n: Vec<u8>,
    pub(crate) e: Vec<u8>,
    pub(crate) d: Vec<u8>,
    pub(crate) p: Vec<u8>,
    pub(crate) q: Vec<u8>,
    pub(crate) dp: Vec<u8>,
    pub(crate) dq: Vec<u8>,
    pub(crate) qinv: Vec<u8>,
}

impl fmt::Debug for RsaPrivateKey {
    /// The private parts are never printed.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RsaPrivateKey {{ {} bits, .. }}", self.n.len() * 8)
    }
}

/// What a PFX holds for signing.
#[derive(Debug, Clone)]
pub(crate) struct Identity {
    pub(crate) key: RsaPrivateKey,
    /// DER of the certificate whose public key is `key`'s.
    pub(crate) certificate: Vec<u8>,
    /// DER of every other certificate, in file order. Not embedded in a
    /// signature — only the leaf is (`signature_embed` trap 12) — and
    /// read by the corpus gate, which checks the chain's order.
    #[allow(dead_code)]
    pub(crate) others: Vec<Vec<u8>>,
}

/// Why a PFX gave no identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The MAC does not verify; or, with no MAC, the decryption's
    /// padding or structure fails.
    WrongPassword,
    /// An algorithm this reader does not implement, by dotted OID.
    Unsupported(String),
    /// Not a PFX, or a structure that does not parse.
    Malformed(String),
    /// No key bag at all.
    NoPrivateKey,
    /// The key's algorithm, by dotted OID, is not rsaEncryption.
    KeyNotRsa(String),
    /// No certificate carries the key's public key.
    NoMatchingCertificate,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::WrongPassword => {
                write!(f, "the password does not open this PFX file")
            }
            Refusal::Unsupported(oid) => {
                write!(f, "the PFX file uses an algorithm this reader does not implement ({oid})")
            }
            Refusal::Malformed(what) => write!(f, "not a readable PFX file: {what}"),
            Refusal::NoPrivateKey => write!(f, "the PFX file holds no private key"),
            Refusal::KeyNotRsa(oid) => {
                write!(f, "the PFX file's private key is not an RSA key ({oid})")
            }
            Refusal::NoMatchingCertificate => {
                write!(f, "the PFX file holds no certificate for its private key")
            }
        }
    }
}

// ===================================================================
// Read
// ===================================================================

/// Read the signing identity a PFX holds.
pub(crate) fn read(pfx: &[u8], password: &str) -> Result<Identity, Refusal> {
    let (top, _) = next(pfx)?;
    let parts = seq(top, "PFX")?;
    if parts.len() < 2 {
        return Err(malformed("PFX has no authSafe"));
    }
    if uint(parts[0], "PFX version")? != 3 {
        return Err(malformed("PFX version is not 3"));
    }
    let (oid, content) = content_info(parts[1])?;
    if oid != OID_DATA {
        return Err(Refusal::Unsupported(dotted(oid)));
    }
    let auth_safe = expect(content, OCTET, "authSafe content")?.body;

    // Trap 1: the MAC and the RFC 7292 PBE take the BMPString of the
    // password's code points; PBES2 takes its UTF-8 bytes. Trap 6: the
    // empty password is `00 00`, and some writers derive from no bytes.
    let utf8 = password.as_bytes();
    let mut bmps = vec![bmp_string(password)];
    if password.is_empty() {
        bmps.push(Vec::new());
    }

    match parts.get(2) {
        // Trap 2: the MAC decides the password, encrypted or not.
        Some(mac) => {
            let bmp = verify_mac(*mac, auth_safe, &bmps)?.ok_or(Refusal::WrongPassword)?;
            collect(auth_safe, &Passwords { utf8, bmp: &bmp }, true)
        }
        // Trap 3: no MAC — only the decryption can say no.
        None => {
            for bmp in &bmps {
                match collect(auth_safe, &Passwords { utf8, bmp }, false) {
                    Err(Refusal::WrongPassword) => continue,
                    other => return other,
                }
            }
            Err(Refusal::WrongPassword)
        }
    }
}

struct Passwords<'a> {
    utf8: &'a [u8],
    bmp: &'a [u8],
}

fn bmp_string(password: &str) -> Vec<u8> {
    let mut out: Vec<u8> = password.encode_utf16().flat_map(u16::to_be_bytes).collect();
    out.extend_from_slice(&[0, 0]);
    out
}

/// Which password encoding, if any, makes the MAC verify. A MAC
/// algorithm this reader does not implement is a refusal of its own,
/// never a wrong password.
fn verify_mac(mac: Tlv<'_>, data: &[u8], bmps: &[Vec<u8>]) -> Result<Option<Vec<u8>>, Refusal> {
    let mac_data = seq(mac, "MacData")?;
    let digest_info = seq(*mac_data.first().ok_or_else(|| malformed("empty MacData"))?, "DigestInfo")?;
    if digest_info.len() != 2 {
        return Err(malformed("DigestInfo"));
    }
    let alg = seq(digest_info[0], "MAC algorithm")?;
    let alg_oid = expect(*alg.first().ok_or_else(|| malformed("MAC algorithm"))?, OID, "MAC OID")?.body;
    let hash = Hash::from_digest_oid(alg_oid).ok_or_else(|| Refusal::Unsupported(dotted(alg_oid)))?;
    let stored = expect(digest_info[1], OCTET, "MAC value")?.body;
    let salt = expect(*mac_data.get(1).ok_or_else(|| malformed("MAC salt"))?, OCTET, "MAC salt")?.body;
    let iterations = match mac_data.get(2) {
        Some(t) => uint(*t, "MAC iterations")?,
        None => 1,
    };
    for bmp in bmps {
        let key = p12_kdf(hash, bmp, salt, iterations, 3, hash.len());
        if hmac(hash, &key, data) == stored {
            return Ok(Some(bmp.clone()));
        }
    }
    Ok(None)
}

enum Key {
    Rsa(RsaPrivateKey),
    Other(String),
}

#[derive(Default)]
struct Found {
    keys: Vec<Key>,
    certs: Vec<Vec<u8>>,
}

/// Walk the AuthenticatedSafe, then choose. `mac_ok` says whether the
/// password is already proven: if so, a decryption that fails is a
/// damaged file; if not, it is the password.
fn collect(auth_safe: &[u8], pw: &Passwords<'_>, mac_ok: bool) -> Result<Identity, Refusal> {
    let (list, _) = next(auth_safe)?;
    let mut found = Found::default();
    // Trap 5: id-data and id-encryptedData, both.
    for info in seq(list, "AuthenticatedSafe")? {
        let (oid, content) = content_info(info)?;
        if oid == OID_DATA {
            let contents = expect(content, OCTET, "SafeContents")?.body;
            safe_contents(contents, pw, mac_ok, &mut found)?;
        } else if oid == OID_ENCRYPTED_DATA {
            let encrypted = seq(content, "EncryptedData")?;
            let eci = seq(*encrypted.get(1).ok_or_else(|| malformed("EncryptedData"))?, "EncryptedContentInfo")?;
            let alg = *eci.get(1).ok_or_else(|| malformed("EncryptedContentInfo"))?;
            let ciphertext = match eci.get(2) {
                Some(t) if t.tag == 0x80 => t.body,
                Some(_) => return Err(malformed("encryptedContent is not a primitive [0]")),
                None => return Err(malformed("EncryptedContentInfo has no content")),
            };
            let plain = decrypted(decrypt(alg, ciphertext, pw)?, mac_ok)?;
            safe_contents(&plain, pw, mac_ok, &mut found).map_err(|r| password_or(r, mac_ok))?;
        } else {
            return Err(Refusal::Unsupported(dotted(oid)));
        }
    }
    choose(found)
}

/// A decryption with bad padding: the password, unless it is proven.
fn decrypted(plain: Option<Vec<u8>>, mac_ok: bool) -> Result<Vec<u8>, Refusal> {
    plain.ok_or_else(|| if mac_ok { malformed("decryption padding") } else { Refusal::WrongPassword })
}

/// A decrypted structure that does not parse: the password, unless it
/// is proven (trap 3 — padding alone is not enough).
fn password_or(r: Refusal, mac_ok: bool) -> Refusal {
    match r {
        Refusal::Malformed(_) if !mac_ok => Refusal::WrongPassword,
        other => other,
    }
}

fn safe_contents(der: &[u8], pw: &Passwords<'_>, mac_ok: bool, found: &mut Found) -> Result<(), Refusal> {
    let (list, _) = next(der)?;
    for bag in seq(list, "SafeContents")? {
        let parts = seq(bag, "SafeBag")?;
        if parts.len() < 2 {
            return Err(malformed("SafeBag"));
        }
        let bag_id = expect(parts[0], OID, "bagId")?.body;
        let (value, _) = next(expect(parts[1], 0xA0, "bagValue")?.body)?;
        match bag_id {
            OID_KEY_BAG => found.keys.push(private_key_info(value.raw)?),
            OID_SHROUDED_KEY_BAG => {
                let epki = seq(value, "EncryptedPrivateKeyInfo")?;
                if epki.len() != 2 {
                    return Err(malformed("EncryptedPrivateKeyInfo"));
                }
                let ciphertext = expect(epki[1], OCTET, "encryptedData")?.body;
                let plain = decrypted(decrypt(epki[0], ciphertext, pw)?, mac_ok)?;
                let key = private_key_info(&plain).map_err(|r| password_or(r, mac_ok))?;
                found.keys.push(key);
            }
            OID_CERT_BAG => {
                let cert_bag = seq(value, "CertBag")?;
                if cert_bag.len() != 2 {
                    return Err(malformed("CertBag"));
                }
                if expect(cert_bag[0], OID, "certId")?.body == OID_X509_CERTIFICATE {
                    let (octet, _) = next(expect(cert_bag[1], 0xA0, "certValue")?.body)?;
                    found.certs.push(expect(octet, OCTET, "x509Certificate")?.body.to_vec());
                }
            }
            OID_SAFE_CONTENTS_BAG => safe_contents(value.raw, pw, mac_ok, found)?,
            // CRLs, secrets and anything newer carry no identity.
            _ => {}
        }
    }
    Ok(())
}

fn private_key_info(der: &[u8]) -> Result<Key, Refusal> {
    let (top, _) = next(der)?;
    let parts = seq(top, "PrivateKeyInfo")?;
    if parts.len() < 3 {
        return Err(malformed("PrivateKeyInfo"));
    }
    uint(parts[0], "PrivateKeyInfo version")?;
    let alg = seq(parts[1], "privateKeyAlgorithm")?;
    let oid = expect(*alg.first().ok_or_else(|| malformed("privateKeyAlgorithm"))?, OID, "key OID")?.body;
    let private_key = expect(parts[2], OCTET, "privateKey")?.body;
    if oid != OID_RSA {
        return Ok(Key::Other(dotted(oid)));
    }
    let (rsa, _) = next(private_key)?;
    let f = seq(rsa, "RSAPrivateKey")?;
    if f.len() < 9 {
        return Err(malformed("RSAPrivateKey"));
    }
    let m = |i: usize| -> Result<Vec<u8>, Refusal> { Ok(magnitude(expect(f[i], INTEGER, "RSA integer")?.body)) };
    Ok(Key::Rsa(RsaPrivateKey {
        n: m(1)?,
        e: m(2)?,
        d: m(3)?,
        p: m(4)?,
        q: m(5)?,
        dp: m(6)?,
        dq: m(7)?,
        qinv: m(8)?,
    }))
}

/// Trap 4: the certificate is the one whose public key is the key's —
/// never the first one.
fn choose(found: Found) -> Result<Identity, Refusal> {
    let Found { keys, mut certs } = found;
    let mut other_key = None;
    let mut had_rsa = false;
    for key in keys {
        match key {
            Key::Rsa(key) => {
                had_rsa = true;
                let at = certs.iter().position(|c| {
                    rsa_public_key(c).is_some_and(|(n, e)| n == key.n && e == key.e)
                });
                if let Some(at) = at {
                    let certificate = certs.remove(at);
                    return Ok(Identity { key, certificate, others: certs });
                }
            }
            Key::Other(oid) => {
                other_key.get_or_insert(oid);
            }
        }
    }
    if had_rsa {
        Err(Refusal::NoMatchingCertificate)
    } else if let Some(oid) = other_key {
        Err(Refusal::KeyNotRsa(oid))
    } else {
        Err(Refusal::NoPrivateKey)
    }
}

/// A certificate's subject: each attribute as (short name, value), in
/// the order the certificate encodes them. The short names are the
/// display ones (`signature_appearance` trap 3) — `E` for emailAddress,
/// `S` for stateOrProvince — and an attribute with none is shown as
/// `OID.<dotted>`. A multi-valued RDN gives one entry per value. Empty
/// when the certificate cannot be read.
pub(crate) fn subject_attributes(cert: &[u8]) -> Vec<(String, String)> {
    subject_of(cert).unwrap_or_default()
}

fn subject_of(cert: &[u8]) -> Option<Vec<(String, String)>> {
    let (top, _) = next(cert).ok()?;
    let certificate = seq(top, "Certificate").ok()?;
    let tbs = seq(*certificate.first()?, "TBSCertificate").ok()?;
    // version?, serial, signature, issuer, validity, SUBJECT, spki
    let at = if tbs.first()?.tag == 0xA0 { 5 } else { 4 };
    let mut out = Vec::new();
    for rdn in children(tbs.get(at)?.body).ok()? {
        for atv in children(rdn.body).ok()? {
            let parts = seq(atv, "AttributeTypeAndValue").ok()?;
            let oid = expect(*parts.first()?, OID, "attribute type").ok()?.body;
            let value = *parts.get(1)?;
            out.push((attribute_name(oid), directory_string(value.tag, value.body)));
        }
    }
    Some(out)
}

/// The display name of an X.520 attribute type.
fn attribute_name(oid: &[u8]) -> String {
    let dotted = dotted(oid);
    let short = match dotted.as_str() {
        "2.5.4.3" => "CN",
        "2.5.4.4" => "SN",
        "2.5.4.5" => "SERIALNUMBER",
        "2.5.4.6" => "C",
        "2.5.4.7" => "L",
        "2.5.4.8" => "S",
        "2.5.4.9" => "STREET",
        "2.5.4.10" => "O",
        "2.5.4.11" => "OU",
        "2.5.4.12" => "T",
        "2.5.4.42" => "G",
        "2.5.4.43" => "I",
        "1.2.840.113549.1.9.1" => "E",
        "0.9.2342.19200300.100.1.25" => "DC",
        "0.9.2342.19200300.100.1.1" => "UID",
        _ => return format!("OID.{dotted}"),
    };
    short.to_string()
}

/// A DirectoryString (or IA5String) as text, by its tag.
fn directory_string(tag: u8, body: &[u8]) -> String {
    match tag {
        // BMPString: UTF-16BE.
        0x1E => char::decode_utf16(body.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])))
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect(),
        // UniversalString: UTF-32BE.
        0x1C => body
            .chunks_exact(4)
            .map(|c| char::from_u32(u32::from_be_bytes([c[0], c[1], c[2], c[3]])).unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect(),
        // TeletexString, read as Latin-1, as is usual in practice.
        0x14 => body.iter().map(|&b| b as char).collect(),
        // UTF8String, PrintableString, IA5String and the rest.
        _ => String::from_utf8_lossy(body).into_owned(),
    }
}

/// The (n, e) of a certificate's RSA subjectPublicKeyInfo.
fn rsa_public_key(cert: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let (top, _) = next(cert).ok()?;
    let certificate = seq(top, "Certificate").ok()?;
    let tbs = seq(*certificate.first()?, "TBSCertificate").ok()?;
    let at = if tbs.first()?.tag == 0xA0 { 6 } else { 5 };
    let spki = seq(*tbs.get(at)?, "SubjectPublicKeyInfo").ok()?;
    let alg = seq(*spki.first()?, "algorithm").ok()?;
    if expect(*alg.first()?, OID, "OID").ok()?.body != OID_RSA {
        return None;
    }
    let bits = expect(*spki.get(1)?, 0x03, "subjectPublicKey").ok()?.body;
    let (&unused, key) = bits.split_first()?;
    if unused != 0 {
        return None;
    }
    let (rsa, _) = next(key).ok()?;
    let ne = seq(rsa, "RSAPublicKey").ok()?;
    let n = magnitude(expect(*ne.first()?, INTEGER, "n").ok()?.body);
    let e = magnitude(expect(*ne.get(1)?, INTEGER, "e").ok()?.body);
    Some((n, e))
}

// ===================================================================
// Password-based decryption
// ===================================================================

/// Decrypt under an AlgorithmIdentifier. `Ok(None)` means the padding
/// did not check out — a wrong password unless the MAC proved it.
fn decrypt(alg: Tlv<'_>, data: &[u8], pw: &Passwords<'_>) -> Result<Option<Vec<u8>>, Refusal> {
    let parts = seq(alg, "AlgorithmIdentifier")?;
    let oid = expect(*parts.first().ok_or_else(|| malformed("AlgorithmIdentifier"))?, OID, "algorithm")?.body;
    let params = parts.get(1).copied();
    match oid {
        OID_PBES2 => pbes2(params.ok_or_else(|| malformed("PBES2 parameters"))?, data, pw.utf8),
        OID_PBE_SHA1_3DES | OID_PBE_SHA1_2DES | OID_PBE_SHA1_RC2_128 | OID_PBE_SHA1_RC2_40 => {
            let p = seq(params.ok_or_else(|| malformed("PBE parameters"))?, "PBE parameters")?;
            if p.len() != 2 {
                return Err(malformed("PBE parameters"));
            }
            let salt = expect(p[0], OCTET, "PBE salt")?.body;
            let iterations = uint(p[1], "PBE iterations")?;
            let (key_len, cipher) = match oid {
                OID_PBE_SHA1_3DES => (24, Cipher::Tdea),
                OID_PBE_SHA1_2DES => (16, Cipher::Tdea),
                OID_PBE_SHA1_RC2_128 => (16, Cipher::Rc2 { effective_bits: 128 }),
                _ => (5, Cipher::Rc2 { effective_bits: 40 }), // trap 7
            };
            let key = p12_kdf(Hash::Sha1, pw.bmp, salt, iterations, 1, key_len);
            let iv = p12_kdf(Hash::Sha1, pw.bmp, salt, iterations, 2, 8);
            cipher.decrypt(&key, &iv, data)
        }
        _ => Err(Refusal::Unsupported(dotted(oid))),
    }
}

fn pbes2(params: Tlv<'_>, data: &[u8], password: &[u8]) -> Result<Option<Vec<u8>>, Refusal> {
    let p = seq(params, "PBES2-params")?;
    if p.len() != 2 {
        return Err(malformed("PBES2-params"));
    }
    let kdf = seq(p[0], "keyDerivationFunc")?;
    let kdf_oid = expect(*kdf.first().ok_or_else(|| malformed("keyDerivationFunc"))?, OID, "KDF")?.body;
    if kdf_oid != OID_PBKDF2 {
        return Err(Refusal::Unsupported(dotted(kdf_oid)));
    }
    let kp = seq(*kdf.get(1).ok_or_else(|| malformed("PBKDF2-params"))?, "PBKDF2-params")?;
    let salt_tlv = *kp.first().ok_or_else(|| malformed("PBKDF2 salt"))?;
    if salt_tlv.tag != OCTET {
        // The `otherSource` choice: an AlgorithmIdentifier.
        let other = seq(salt_tlv, "PBKDF2 salt source")?;
        let oid = expect(*other.first().ok_or_else(|| malformed("salt source"))?, OID, "salt source")?;
        return Err(Refusal::Unsupported(dotted(oid.body)));
    }
    let salt = salt_tlv.body;
    let iterations = uint(*kp.get(1).ok_or_else(|| malformed("PBKDF2 iterations"))?, "PBKDF2 iterations")?;
    // Trap 8: keyLength and prf are both optional; prf DEFAULT hmacWithSHA1.
    let mut key_length = None;
    let mut prf = Hash::Sha1;
    for t in &kp[2..] {
        match t.tag {
            INTEGER => key_length = Some(uint(*t, "PBKDF2 keyLength")?),
            SEQUENCE => {
                let a = seq(*t, "prf")?;
                let o = expect(*a.first().ok_or_else(|| malformed("prf"))?, OID, "prf")?.body;
                prf = Hash::from_hmac_oid(o).ok_or_else(|| Refusal::Unsupported(dotted(o)))?;
            }
            _ => return Err(malformed("PBKDF2-params")),
        }
    }
    let scheme = seq(p[1], "encryptionScheme")?;
    let cipher_oid = expect(*scheme.first().ok_or_else(|| malformed("encryptionScheme"))?, OID, "cipher")?.body;
    let (key_len, cipher) = match cipher_oid {
        OID_AES128_CBC => (16, Cipher::Aes),
        OID_AES256_CBC => (32, Cipher::Aes),
        OID_DES_EDE3_CBC => (24, Cipher::Tdea),
        _ => return Err(Refusal::Unsupported(dotted(cipher_oid))),
    };
    if key_length.is_some_and(|k| k as usize != key_len) {
        return Err(malformed("PBKDF2 keyLength does not fit the cipher"));
    }
    let iv = expect(*scheme.get(1).ok_or_else(|| malformed("cipher IV"))?, OCTET, "cipher IV")?.body;
    let key = pbkdf2(prf, password, salt, iterations, key_len);
    cipher.decrypt(&key, iv, data)
}

#[derive(Clone, Copy)]
enum Cipher {
    Aes,
    Tdea,
    Rc2 { effective_bits: usize },
}

impl Cipher {
    fn decrypt(self, key: &[u8], iv: &[u8], data: &[u8]) -> Result<Option<Vec<u8>>, Refusal> {
        let (plain, block) = match self {
            Cipher::Aes => {
                if iv.len() != 16 || data.is_empty() || data.len() % 16 != 0 {
                    return Err(malformed("AES-CBC ciphertext or IV length"));
                }
                let plain = aes_cbc::decrypt_no_pad(key, iv, data)
                    .map_err(|e| malformed(&format!("AES-CBC: {e}")))?;
                (plain, 16)
            }
            Cipher::Tdea => {
                let ks = tdea_keys(key);
                (cbc8(iv, data, |b| tdea_decrypt_block(b, &ks))?, 8)
            }
            Cipher::Rc2 { effective_bits } => {
                let k = rc2_expand(key, effective_bits);
                (cbc8(iv, data, |b| rc2_decrypt_block(b, &k))?, 8)
            }
        };
        Ok(unpad(plain, block))
    }
}

/// Strict PKCS#7 padding: 1..=block bytes, every one equal to the count.
fn unpad(mut plain: Vec<u8>, block: usize) -> Option<Vec<u8>> {
    let n = *plain.last()? as usize;
    if n == 0 || n > block || n > plain.len() || plain[plain.len() - n..].iter().any(|&b| b as usize != n) {
        return None;
    }
    plain.truncate(plain.len() - n);
    Some(plain)
}

/// CBC decryption over an 8-byte block cipher.
fn cbc8(iv: &[u8], data: &[u8], block: impl Fn([u8; 8]) -> [u8; 8]) -> Result<Vec<u8>, Refusal> {
    if iv.len() != 8 || data.is_empty() || data.len() % 8 != 0 {
        return Err(malformed("CBC ciphertext or IV length"));
    }
    let mut prev: [u8; 8] = iv.try_into().expect("checked");
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks_exact(8) {
        let c: [u8; 8] = chunk.try_into().expect("exact");
        let p = block(c);
        out.extend(p.iter().zip(prev.iter()).map(|(a, b)| a ^ b));
        prev = c;
    }
    Ok(out)
}

// ===================================================================
// Hashes, HMAC, PBKDF2, and the RFC 7292 KDF
// ===================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hash {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    fn digest(self, data: &[u8]) -> Vec<u8> {
        match self {
            Hash::Sha1 => digest::sha1(data).to_vec(),
            Hash::Sha256 => digest::sha256(data).to_vec(),
            Hash::Sha384 => digest::sha384(data).to_vec(),
            Hash::Sha512 => digest::sha512(data).to_vec(),
        }
    }
    /// Output size, `u` in RFC 7292 Appendix B.
    fn len(self) -> usize {
        match self {
            Hash::Sha1 => 20,
            Hash::Sha256 => 32,
            Hash::Sha384 => 48,
            Hash::Sha512 => 64,
        }
    }
    /// Block size, `v` in RFC 7292 Appendix B, and HMAC's B.
    fn block(self) -> usize {
        match self {
            Hash::Sha1 | Hash::Sha256 => 64,
            Hash::Sha384 | Hash::Sha512 => 128,
        }
    }
    fn from_digest_oid(oid: &[u8]) -> Option<Hash> {
        match oid {
            OID_SHA1 => Some(Hash::Sha1),
            OID_SHA256 => Some(Hash::Sha256),
            OID_SHA384 => Some(Hash::Sha384),
            OID_SHA512 => Some(Hash::Sha512),
            _ => None,
        }
    }
    fn from_hmac_oid(oid: &[u8]) -> Option<Hash> {
        match oid {
            OID_HMAC_SHA1 => Some(Hash::Sha1),
            OID_HMAC_SHA256 => Some(Hash::Sha256),
            OID_HMAC_SHA384 => Some(Hash::Sha384),
            OID_HMAC_SHA512 => Some(Hash::Sha512),
            _ => None,
        }
    }
}

/// RFC 2104.
fn hmac(hash: Hash, key: &[u8], message: &[u8]) -> Vec<u8> {
    let b = hash.block();
    let mut k = if key.len() > b { hash.digest(key) } else { key.to_vec() };
    k.resize(b, 0);
    let mut inner: Vec<u8> = k.iter().map(|x| x ^ 0x36).collect();
    inner.extend_from_slice(message);
    let mut outer: Vec<u8> = k.iter().map(|x| x ^ 0x5c).collect();
    outer.extend_from_slice(&hash.digest(&inner));
    hash.digest(&outer)
}

/// RFC 8018 §5.2.
fn pbkdf2(prf: Hash, password: &[u8], salt: &[u8], iterations: u32, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut index: u32 = 1;
    while out.len() < len {
        let mut first = salt.to_vec();
        first.extend_from_slice(&index.to_be_bytes());
        let mut u = hmac(prf, password, &first);
        let mut t = u.clone();
        for _ in 1..iterations {
            u = hmac(prf, password, &u);
            t.iter_mut().zip(&u).for_each(|(a, b)| *a ^= b);
        }
        out.extend_from_slice(&t);
        index += 1;
    }
    out.truncate(len);
    out
}

/// RFC 7292 Appendix B.2 (trap 6). `id`: 1 key, 2 IV, 3 MAC key.
/// `password` is already the BMPString, terminator included.
fn p12_kdf(hash: Hash, password: &[u8], salt: &[u8], iterations: u32, id: u8, n: usize) -> Vec<u8> {
    let v = hash.block();
    let fill = |s: &[u8]| -> Vec<u8> {
        if s.is_empty() {
            return Vec::new();
        }
        s.iter().cycle().take(v * s.len().div_ceil(v)).copied().collect()
    };
    let mut i = fill(salt);
    i.extend(fill(password));
    let mut out = Vec::with_capacity(n + hash.len());
    loop {
        let mut a = vec![id; v];
        a.extend_from_slice(&i);
        let mut a = hash.digest(&a);
        for _ in 1..iterations {
            a = hash.digest(&a);
        }
        out.extend_from_slice(&a);
        if out.len() >= n {
            break;
        }
        // I_j = (I_j + B + 1) mod 2^(8v), B = A repeated to v bytes.
        let b: Vec<u8> = a.iter().cycle().take(v).copied().collect();
        for chunk in i.chunks_mut(v) {
            let mut carry = 1u16;
            for k in (0..v).rev() {
                let sum = chunk[k] as u16 + b[k] as u16 + carry;
                chunk[k] = sum as u8;
                carry = sum >> 8;
            }
        }
    }
    out.truncate(n);
    out
}

// ===================================================================
// DES / Triple DES (NIST SP 800-67), decryption only
// ===================================================================

const IP: [u8; 64] = [
    58, 50, 42, 34, 26, 18, 10, 2, 60, 52, 44, 36, 28, 20, 12, 4, 62, 54, 46, 38, 30, 22, 14, 6, 64, 56,
    48, 40, 32, 24, 16, 8, 57, 49, 41, 33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3, 61, 53, 45, 37,
    29, 21, 13, 5, 63, 55, 47, 39, 31, 23, 15, 7,
];

/// The final permutation is IP's inverse — derived, not typed.
const FP: [u8; 64] = {
    let mut fp = [0u8; 64];
    let mut i = 0;
    while i < 64 {
        fp[IP[i] as usize - 1] = i as u8 + 1;
        i += 1;
    }
    fp
};

const E: [u8; 48] = [
    32, 1, 2, 3, 4, 5, 4, 5, 6, 7, 8, 9, 8, 9, 10, 11, 12, 13, 12, 13, 14, 15, 16, 17, 16, 17, 18, 19,
    20, 21, 20, 21, 22, 23, 24, 25, 24, 25, 26, 27, 28, 29, 28, 29, 30, 31, 32, 1,
];

const P: [u8; 32] = [
    16, 7, 20, 21, 29, 12, 28, 17, 1, 15, 23, 26, 5, 18, 31, 10, 2, 8, 24, 14, 32, 27, 3, 9, 19, 13, 30,
    6, 22, 11, 4, 25,
];

const PC1: [u8; 56] = [
    57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18, 10, 2, 59, 51, 43, 35, 27, 19, 11, 3, 60, 52,
    44, 36, 63, 55, 47, 39, 31, 23, 15, 7, 62, 54, 46, 38, 30, 22, 14, 6, 61, 53, 45, 37, 29, 21, 13, 5,
    28, 20, 12, 4,
];

const PC2: [u8; 48] = [
    14, 17, 11, 24, 1, 5, 3, 28, 15, 6, 21, 10, 23, 19, 12, 4, 26, 8, 16, 7, 27, 20, 13, 2, 41, 52, 31,
    37, 47, 55, 30, 40, 51, 45, 33, 48, 44, 49, 39, 56, 34, 53, 46, 42, 50, 36, 29, 32,
];

const SHIFTS: [u32; 16] = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1];

#[rustfmt::skip]
const SBOX: [[u8; 64]; 8] = [
    [14, 4, 13, 1, 2, 15, 11, 8, 3, 10, 6, 12, 5, 9, 0, 7,
     0, 15, 7, 4, 14, 2, 13, 1, 10, 6, 12, 11, 9, 5, 3, 8,
     4, 1, 14, 8, 13, 6, 2, 11, 15, 12, 9, 7, 3, 10, 5, 0,
     15, 12, 8, 2, 4, 9, 1, 7, 5, 11, 3, 14, 10, 0, 6, 13],
    [15, 1, 8, 14, 6, 11, 3, 4, 9, 7, 2, 13, 12, 0, 5, 10,
     3, 13, 4, 7, 15, 2, 8, 14, 12, 0, 1, 10, 6, 9, 11, 5,
     0, 14, 7, 11, 10, 4, 13, 1, 5, 8, 12, 6, 9, 3, 2, 15,
     13, 8, 10, 1, 3, 15, 4, 2, 11, 6, 7, 12, 0, 5, 14, 9],
    [10, 0, 9, 14, 6, 3, 15, 5, 1, 13, 12, 7, 11, 4, 2, 8,
     13, 7, 0, 9, 3, 4, 6, 10, 2, 8, 5, 14, 12, 11, 15, 1,
     13, 6, 4, 9, 8, 15, 3, 0, 11, 1, 2, 12, 5, 10, 14, 7,
     1, 10, 13, 0, 6, 9, 8, 7, 4, 15, 14, 3, 11, 5, 2, 12],
    [7, 13, 14, 3, 0, 6, 9, 10, 1, 2, 8, 5, 11, 12, 4, 15,
     13, 8, 11, 5, 6, 15, 0, 3, 4, 7, 2, 12, 1, 10, 14, 9,
     10, 6, 9, 0, 12, 11, 7, 13, 15, 1, 3, 14, 5, 2, 8, 4,
     3, 15, 0, 6, 10, 1, 13, 8, 9, 4, 5, 11, 12, 7, 2, 14],
    [2, 12, 4, 1, 7, 10, 11, 6, 8, 5, 3, 15, 13, 0, 14, 9,
     14, 11, 2, 12, 4, 7, 13, 1, 5, 0, 15, 10, 3, 9, 8, 6,
     4, 2, 1, 11, 10, 13, 7, 8, 15, 9, 12, 5, 6, 3, 0, 14,
     11, 8, 12, 7, 1, 14, 2, 13, 6, 15, 0, 9, 10, 4, 5, 3],
    [12, 1, 10, 15, 9, 2, 6, 8, 0, 13, 3, 4, 14, 7, 5, 11,
     10, 15, 4, 2, 7, 12, 9, 5, 6, 1, 13, 14, 0, 11, 3, 8,
     9, 14, 15, 5, 2, 8, 12, 3, 7, 0, 4, 10, 1, 13, 11, 6,
     4, 3, 2, 12, 9, 5, 15, 10, 11, 14, 1, 7, 6, 0, 8, 13],
    [4, 11, 2, 14, 15, 0, 8, 13, 3, 12, 9, 7, 5, 10, 6, 1,
     13, 0, 11, 7, 4, 9, 1, 10, 14, 3, 5, 12, 2, 15, 8, 6,
     1, 4, 11, 13, 12, 3, 7, 14, 10, 15, 6, 8, 0, 5, 9, 2,
     6, 11, 13, 8, 1, 4, 10, 7, 9, 5, 0, 15, 14, 2, 3, 12],
    [13, 2, 8, 4, 6, 15, 11, 1, 10, 9, 3, 14, 5, 0, 12, 7,
     1, 15, 13, 8, 10, 3, 7, 4, 12, 5, 6, 11, 0, 14, 9, 2,
     7, 11, 4, 1, 9, 12, 14, 2, 0, 6, 10, 13, 15, 3, 5, 8,
     2, 1, 14, 7, 4, 10, 8, 13, 15, 12, 9, 0, 3, 5, 6, 11],
];

/// Permute `width` input bits by a 1-based table counted from the MSB.
fn permute(input: u64, width: u32, table: &[u8]) -> u64 {
    table.iter().fold(0u64, |out, &p| (out << 1) | ((input >> (width - p as u32)) & 1))
}

fn des_subkeys(key: &[u8]) -> [u64; 16] {
    let k = u64::from_be_bytes(key.try_into().expect("an 8-byte DES key"));
    let cd = permute(k, 64, &PC1);
    let (mut c, mut d) = ((cd >> 28) & 0x0fff_ffff, cd & 0x0fff_ffff);
    let rot = |x: u64, n: u32| ((x << n) | (x >> (28 - n))) & 0x0fff_ffff;
    let mut sub = [0u64; 16];
    for (r, s) in sub.iter_mut().enumerate() {
        c = rot(c, SHIFTS[r]);
        d = rot(d, SHIFTS[r]);
        *s = permute((c << 28) | d, 56, &PC2);
    }
    sub
}

fn feistel(r: u32, k: u64) -> u32 {
    let x = permute(r as u64, 32, &E) ^ k;
    let mut s = 0u32;
    for (i, sbox) in SBOX.iter().enumerate() {
        let six = ((x >> (42 - 6 * i)) & 0x3f) as usize;
        let row = ((six >> 4) & 2) | (six & 1);
        let col = (six >> 1) & 0xf;
        s = (s << 4) | sbox[row * 16 + col] as u32;
    }
    permute(s as u64, 32, &P) as u32
}

fn des_block(block: u64, sub: &[u64; 16], decrypt: bool) -> u64 {
    let ip = permute(block, 64, &IP);
    let (mut l, mut r) = ((ip >> 32) as u32, ip as u32);
    for i in 0..16 {
        let k = if decrypt { sub[15 - i] } else { sub[i] };
        let t = r;
        r = l ^ feistel(r, k);
        l = t;
    }
    permute(((r as u64) << 32) | l as u64, 64, &FP)
}

/// Three-key (24 bytes) or two-key (16 bytes, K3 = K1) TDEA.
fn tdea_keys(key: &[u8]) -> [[u64; 16]; 3] {
    let k3 = if key.len() == 24 { &key[16..24] } else { &key[0..8] };
    [des_subkeys(&key[0..8]), des_subkeys(&key[8..16]), des_subkeys(k3)]
}

/// TDEA decryption is D(K1, E(K2, D(K3, c))).
fn tdea_decrypt_block(block: [u8; 8], ks: &[[u64; 16]; 3]) -> [u8; 8] {
    let x = u64::from_be_bytes(block);
    let x = des_block(x, &ks[2], true);
    let x = des_block(x, &ks[1], false);
    des_block(x, &ks[0], true).to_be_bytes()
}

// ===================================================================
// RC2 (RFC 2268), decryption only
// ===================================================================

#[rustfmt::skip]
const PITABLE: [u8; 256] = [
    0xd9, 0x78, 0xf9, 0xc4, 0x19, 0xdd, 0xb5, 0xed, 0x28, 0xe9, 0xfd, 0x79, 0x4a, 0xa0, 0xd8, 0x9d,
    0xc6, 0x7e, 0x37, 0x83, 0x2b, 0x76, 0x53, 0x8e, 0x62, 0x4c, 0x64, 0x88, 0x44, 0x8b, 0xfb, 0xa2,
    0x17, 0x9a, 0x59, 0xf5, 0x87, 0xb3, 0x4f, 0x13, 0x61, 0x45, 0x6d, 0x8d, 0x09, 0x81, 0x7d, 0x32,
    0xbd, 0x8f, 0x40, 0xeb, 0x86, 0xb7, 0x7b, 0x0b, 0xf0, 0x95, 0x21, 0x22, 0x5c, 0x6b, 0x4e, 0x82,
    0x54, 0xd6, 0x65, 0x93, 0xce, 0x60, 0xb2, 0x1c, 0x73, 0x56, 0xc0, 0x14, 0xa7, 0x8c, 0xf1, 0xdc,
    0x12, 0x75, 0xca, 0x1f, 0x3b, 0xbe, 0xe4, 0xd1, 0x42, 0x3d, 0xd4, 0x30, 0xa3, 0x3c, 0xb6, 0x26,
    0x6f, 0xbf, 0x0e, 0xda, 0x46, 0x69, 0x07, 0x57, 0x27, 0xf2, 0x1d, 0x9b, 0xbc, 0x94, 0x43, 0x03,
    0xf8, 0x11, 0xc7, 0xf6, 0x90, 0xef, 0x3e, 0xe7, 0x06, 0xc3, 0xd5, 0x2f, 0xc8, 0x66, 0x1e, 0xd7,
    0x08, 0xe8, 0xea, 0xde, 0x80, 0x52, 0xee, 0xf7, 0x84, 0xaa, 0x72, 0xac, 0x35, 0x4d, 0x6a, 0x2a,
    0x96, 0x1a, 0xd2, 0x71, 0x5a, 0x15, 0x49, 0x74, 0x4b, 0x9f, 0xd0, 0x5e, 0x04, 0x18, 0xa4, 0xec,
    0xc2, 0xe0, 0x41, 0x6e, 0x0f, 0x51, 0xcb, 0xcc, 0x24, 0x91, 0xaf, 0x50, 0xa1, 0xf4, 0x70, 0x39,
    0x99, 0x7c, 0x3a, 0x85, 0x23, 0xb8, 0xb4, 0x7a, 0xfc, 0x02, 0x36, 0x5b, 0x25, 0x55, 0x97, 0x31,
    0x2d, 0x5d, 0xfa, 0x98, 0xe3, 0x8a, 0x92, 0xae, 0x05, 0xdf, 0x29, 0x10, 0x67, 0x6c, 0xba, 0xc9,
    0xd3, 0x00, 0xe6, 0xcf, 0xe1, 0x9e, 0xa8, 0x2c, 0x63, 0x16, 0x01, 0x3f, 0x58, 0xe2, 0x89, 0xa9,
    0x0d, 0x38, 0x34, 0x1b, 0xab, 0x33, 0xff, 0xb0, 0xbb, 0x48, 0x0c, 0x5f, 0xb9, 0xb1, 0xcd, 0x2e,
    0xc5, 0xf3, 0xdb, 0x47, 0xe5, 0xa5, 0x9c, 0x77, 0x0a, 0xa6, 0x20, 0x68, 0xfe, 0x7f, 0xc1, 0xad,
];

/// RFC 2268 §2. `effective_bits` is T1 — the expansion masks the key
/// table to that length, which is what makes RC2-40 forty bits (trap 7).
fn rc2_expand(key: &[u8], effective_bits: usize) -> [u16; 64] {
    let t = key.len();
    let mut l = [0u8; 128];
    l[..t].copy_from_slice(key);
    for i in t..128 {
        l[i] = PITABLE[l[i - 1].wrapping_add(l[i - t]) as usize];
    }
    let t8 = effective_bits.div_ceil(8);
    let tm = (0xffu32 >> (8 * t8 - effective_bits)) as u8;
    l[128 - t8] = PITABLE[(l[128 - t8] & tm) as usize];
    for i in (0..128 - t8).rev() {
        l[i] = PITABLE[(l[i + 1] ^ l[i + t8]) as usize];
    }
    let mut k = [0u16; 64];
    for (i, w) in k.iter_mut().enumerate() {
        *w = u16::from_le_bytes([l[2 * i], l[2 * i + 1]]);
    }
    k
}

/// RFC 2268 §4: five r-mixing rounds, an r-mashing round, six r-mixing,
/// an r-mashing, five r-mixing.
fn rc2_decrypt_block(block: [u8; 8], k: &[u16; 64]) -> [u8; 8] {
    const S: [u32; 4] = [1, 2, 3, 5];
    let mut r = [0u16; 4];
    for (i, w) in r.iter_mut().enumerate() {
        *w = u16::from_le_bytes([block[2 * i], block[2 * i + 1]]);
    }
    let mut j = 64usize;
    let mut r_mix = |r: &mut [u16; 4]| {
        for i in (0..4).rev() {
            j -= 1;
            r[i] = r[i].rotate_right(S[i]);
            r[i] = r[i]
                .wrapping_sub(k[j])
                .wrapping_sub(r[(i + 3) % 4] & r[(i + 2) % 4])
                .wrapping_sub(!r[(i + 3) % 4] & r[(i + 1) % 4]);
        }
    };
    let r_mash = |r: &mut [u16; 4]| {
        for i in (0..4).rev() {
            r[i] = r[i].wrapping_sub(k[(r[(i + 3) % 4] & 63) as usize]);
        }
    };
    for _ in 0..5 {
        r_mix(&mut r);
    }
    r_mash(&mut r);
    for _ in 0..6 {
        r_mix(&mut r);
    }
    r_mash(&mut r);
    for _ in 0..5 {
        r_mix(&mut r);
    }
    let mut out = [0u8; 8];
    for (i, w) in r.iter().enumerate() {
        out[2 * i..2 * i + 2].copy_from_slice(&w.to_le_bytes());
    }
    out
}

// ===================================================================
// DER
// ===================================================================

const SEQUENCE: u8 = 0x30;
const INTEGER: u8 = 0x02;
const OCTET: u8 = 0x04;
const OID: u8 = 0x06;

#[derive(Clone, Copy)]
struct Tlv<'a> {
    tag: u8,
    body: &'a [u8],
    /// The whole TLV, header included.
    raw: &'a [u8],
}

fn malformed(what: &str) -> Refusal {
    Refusal::Malformed(what.to_string())
}

/// The TLV at the start of `data`, and what follows it.
fn next(data: &[u8]) -> Result<(Tlv<'_>, &[u8]), Refusal> {
    if data.len() < 2 {
        return Err(malformed("truncated DER"));
    }
    let tag = data[0];
    if tag & 0x1f == 0x1f {
        return Err(malformed("multi-byte DER tag"));
    }
    let (len, header) = match data[1] {
        l if l < 0x80 => (l as usize, 2),
        0x80 => return Err(malformed("indefinite length (BER); only DER is read")),
        l => {
            let count = (l & 0x7f) as usize;
            if count > 4 || data.len() < 2 + count {
                return Err(malformed("DER length"));
            }
            (data[2..2 + count].iter().fold(0usize, |n, &b| (n << 8) | b as usize), 2 + count)
        }
    };
    let end = header.checked_add(len).filter(|&e| e <= data.len()).ok_or_else(|| malformed("DER length past the end"))?;
    Ok((Tlv { tag, body: &data[header..end], raw: &data[..end] }, &data[end..]))
}

fn children(mut body: &[u8]) -> Result<Vec<Tlv<'_>>, Refusal> {
    let mut out = Vec::new();
    while !body.is_empty() {
        let (t, rest) = next(body)?;
        out.push(t);
        body = rest;
    }
    Ok(out)
}

fn expect<'a>(t: Tlv<'a>, tag: u8, what: &str) -> Result<Tlv<'a>, Refusal> {
    if t.tag == tag {
        Ok(t)
    } else {
        Err(malformed(&format!("{what}: expected tag {tag:#04x}, found {:#04x}", t.tag)))
    }
}

fn seq<'a>(t: Tlv<'a>, what: &str) -> Result<Vec<Tlv<'a>>, Refusal> {
    children(expect(t, SEQUENCE, what)?.body)
}

/// A non-negative INTEGER that fits a u32.
fn uint(t: Tlv<'_>, what: &str) -> Result<u32, Refusal> {
    let b = expect(t, INTEGER, what)?.body;
    if b.is_empty() || b[0] & 0x80 != 0 {
        return Err(malformed(what));
    }
    let m = magnitude(b);
    if m.len() > 4 {
        return Err(malformed(what));
    }
    Ok(m.iter().fold(0u32, |n, &x| (n << 8) | x as u32))
}

/// An INTEGER's content without its leading zero bytes.
fn magnitude(b: &[u8]) -> Vec<u8> {
    let start = b.iter().position(|&x| x != 0).unwrap_or(b.len());
    b[start..].to_vec()
}

/// ContentInfo ::= SEQUENCE { contentType OID, content [0] EXPLICIT }.
fn content_info(t: Tlv<'_>) -> Result<(&[u8], Tlv<'_>), Refusal> {
    let parts = seq(t, "ContentInfo")?;
    if parts.len() != 2 {
        return Err(malformed("ContentInfo"));
    }
    let oid = expect(parts[0], OID, "contentType")?.body;
    let (content, _) = next(expect(parts[1], 0xA0, "content")?.body)?;
    Ok((oid, content))
}

/// A dotted OID, for refusals.
fn dotted(oid: &[u8]) -> String {
    let mut arcs: Vec<u64> = Vec::new();
    let mut v = 0u64;
    for &b in oid {
        v = (v << 7) | (b & 0x7f) as u64;
        if b & 0x80 == 0 {
            if arcs.is_empty() {
                let first = (v / 40).min(2);
                arcs.push(first);
                arcs.push(v - 40 * first);
            } else {
                arcs.push(v);
            }
            v = 0;
        }
    }
    arcs.iter().map(u64::to_string).collect::<Vec<_>>().join(".")
}

// Object identifiers, as DER content bytes.
const OID_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x01];
const OID_ENCRYPTED_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x06];
const OID_KEY_BAG: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x0a, 0x01, 0x01];
const OID_SHROUDED_KEY_BAG: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x0a, 0x01, 0x02];
const OID_CERT_BAG: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x0a, 0x01, 0x03];
const OID_SAFE_CONTENTS_BAG: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x0a, 0x01, 0x06];
const OID_X509_CERTIFICATE: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x16, 0x01];
const OID_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
const OID_PBES2: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x05, 0x0d];
const OID_PBKDF2: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x05, 0x0c];
const OID_HMAC_SHA1: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x02, 0x07];
const OID_HMAC_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x02, 0x09];
const OID_HMAC_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x02, 0x0a];
const OID_HMAC_SHA512: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x02, 0x0b];
const OID_AES128_CBC: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x01, 0x02];
const OID_AES256_CBC: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x01, 0x2a];
const OID_DES_EDE3_CBC: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x03, 0x07];
const OID_PBE_SHA1_3DES: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x01, 0x03];
const OID_PBE_SHA1_2DES: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x01, 0x04];
const OID_PBE_SHA1_RC2_128: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x01, 0x05];
const OID_PBE_SHA1_RC2_40: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x01, 0x06];
const OID_SHA1: &[u8] = &[0x2b, 0x0e, 0x03, 0x02, 0x1a];
const OID_SHA256: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01];
const OID_SHA384: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02];
const OID_SHA512: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03];

// ===================================================================
// Known-answer vectors for the building blocks
// ===================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn hmac_rfc2202_and_rfc4231() {
        let k = [0x0bu8; 20];
        assert_eq!(hmac(Hash::Sha1, &k, b"Hi There"), hex("b617318655057264e28bc0b6fb378c8ef146be00"));
        assert_eq!(
            hmac(Hash::Sha1, b"Jefe", b"what do ya want for nothing?"),
            hex("effcdf6ae5eb2fa2d27416d5f184df9c259a7c79")
        );
        assert_eq!(
            hmac(Hash::Sha256, &k, b"Hi There"),
            hex("b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7")
        );
        assert_eq!(
            hmac(Hash::Sha256, b"Jefe", b"what do ya want for nothing?"),
            hex("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843")
        );
        assert_eq!(
            hmac(Hash::Sha512, &k, b"Hi There"),
            hex("87aa7cdea5ef619d4ff0b4241a1d6cb02379f4e2ce4ec2787ad0b30545e17cde
                 daa833b7d6b8a702038b274eaea3f4e4be9d914eeb61f1702e696c203a126854")
        );
        // RFC 4231 case 6: a key longer than the block is hashed first.
        let long = [0xaau8; 131];
        assert_eq!(
            hmac(Hash::Sha256, &long, b"Test Using Larger Than Block-Size Key - Hash Key First"),
            hex("60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54")
        );
    }

    #[test]
    fn pbkdf2_rfc6070() {
        for (c, dk) in [
            (1, "0c60c80f961f0e71f3a9b524af6012062fe037a6"),
            (2, "ea6c014dc72d6f8ccd1ed92ace1d41f0d8de8957"),
            (4096, "4b007901b765489abead49d926f721d065a429c1"),
        ] {
            assert_eq!(pbkdf2(Hash::Sha1, b"password", b"salt", c, 20), hex(dk), "c={c}");
        }
        // More than one output block.
        assert_eq!(
            pbkdf2(Hash::Sha1, b"passwordPASSWORDpassword", b"saltSALTsaltSALTsaltSALTsaltSALTsalt", 4096, 25),
            hex("3d2eec4fe41c849b80c8d83662c0e44a8b291a964cf2f07038")
        );
    }

    #[test]
    fn des_and_tdea_known_answers() {
        // The classic single-DES worked example.
        let sub = des_subkeys(&hex("133457799bbcdff1"));
        let c = u64::from_be_bytes(hex("85e813540f0ab405").try_into().unwrap());
        assert_eq!(des_block(c, &sub, true).to_be_bytes().to_vec(), hex("0123456789abcdef"));
        assert_eq!(des_block(0x0123_4567_89ab_cdef, &sub, false), c);
        // NIST SP 800-67 Appendix B, three-key TDEA, ECB.
        let ks = tdea_keys(&hex("0123456789abcdef23456789abcdef01456789abcdef0123"));
        let ct = hex("a826fd8ce53b855fcce21c8112256fe668d5c05dd9b6b900");
        let pt: Vec<u8> =
            ct.chunks(8).flat_map(|b| tdea_decrypt_block(b.try_into().unwrap(), &ks)).collect();
        assert_eq!(pt, b"The qufck brown fox jump".to_vec());
        // CBC chaining, from an independent implementation (openssl enc).
        let plain = Cipher::Tdea
            .decrypt(
                &hex("0123456789abcdef23456789abcdef01456789abcdef0123"),
                &hex("0001020304050607"),
                &hex("29b01b011b9ebb6f10308a42938279068782e8bec97fe03f"),
            )
            .unwrap();
        // That ciphertext was made with -nopad, so the PKCS#7 check fails.
        assert_eq!(plain, None);
        let raw = cbc8(&hex("0001020304050607"), &hex("29b01b011b9ebb6f10308a42938279068782e8bec97fe03f"), |b| {
            tdea_decrypt_block(b, &ks)
        })
        .unwrap();
        assert_eq!(raw, b"The quick brown fox jump".to_vec());
    }

    #[test]
    fn every_sbox_row_is_a_permutation() {
        for sbox in SBOX {
            for row in sbox.chunks(16) {
                let mut seen = [false; 16];
                row.iter().for_each(|&v| seen[v as usize] = true);
                assert!(seen.iter().all(|&s| s));
            }
        }
    }

    #[test]
    fn rc2_rfc2268_vectors() {
        for (key, bits, pt, ct) in [
            ("0000000000000000", 63, "0000000000000000", "ebb773f993278eff"),
            ("ffffffffffffffff", 64, "ffffffffffffffff", "278b27e42e2f0d49"),
            ("3000000000000000", 64, "1000000000000001", "30649edf9be7d2c2"),
            ("88", 64, "0000000000000000", "61a8a244adacccf0"),
            ("88bca90e90875a", 64, "0000000000000000", "6ccf4308974c267f"),
            ("88bca90e90875a7f0f79c384627bafb2", 64, "0000000000000000", "1a807d272bbe5db1"),
            ("88bca90e90875a7f0f79c384627bafb2", 128, "0000000000000000", "2269552ab0f85ca6"),
            (
                "88bca90e90875a7f0f79c384627bafb216f80a6f85920584c42fceb0be255daf1e",
                129,
                "0000000000000000",
                "5b78d3a43dfff1f1",
            ),
        ] {
            let k = rc2_expand(&hex(key), bits);
            let out = rc2_decrypt_block(hex(ct).try_into().unwrap(), &k);
            assert_eq!(out.to_vec(), hex(pt), "key {key}, T1 {bits}");
        }
    }

    #[test]
    fn rc2_cbc_40_and_128_from_an_independent_implementation() {
        let iv = hex("0807060504030201");
        let forty = Cipher::Rc2 { effective_bits: 40 }
            .decrypt(&hex("0102030405"), &iv, &hex("6d9c4eff9c330d9dfac30c301771b23f"))
            .unwrap();
        assert_eq!(forty, Some(b"pkcs12 rc2 cbc".to_vec()));
        let full = Cipher::Rc2 { effective_bits: 128 }
            .decrypt(&hex("000102030405060708090a0b0c0d0e0f"), &iv, &hex("d85db3ae6e13dac58c6b112e5aca1f00"))
            .unwrap();
        assert_eq!(full, Some(b"pkcs12 rc2 cbc".to_vec()));
        // The same five key bytes with a different effective length is a
        // different cipher (trap 7).
        let wrong = Cipher::Rc2 { effective_bits: 128 }
            .decrypt(&hex("0102030405"), &iv, &hex("6d9c4eff9c330d9dfac30c301771b23f"))
            .unwrap();
        assert_ne!(wrong, Some(b"pkcs12 rc2 cbc".to_vec()));
    }

    #[test]
    fn padding_is_checked_strictly() {
        assert_eq!(unpad(vec![1, 2, 3, 5, 5, 5, 5, 5], 8), Some(vec![1, 2, 3]));
        assert_eq!(unpad(vec![1, 2, 3, 4, 5, 6, 7, 1], 8), Some(vec![1, 2, 3, 4, 5, 6, 7]));
        assert_eq!(unpad(vec![1, 2, 3, 4, 5, 6, 3, 2], 8), None);
        assert_eq!(unpad(vec![1, 2, 3, 4, 5, 6, 7, 0], 8), None);
        assert_eq!(unpad(vec![9; 8], 8), None);
    }

    #[test]
    fn bmp_string_is_the_code_points_with_a_terminator() {
        assert_eq!(bmp_string(""), vec![0, 0]);
        assert_eq!(bmp_string("ab"), vec![0, b'a', 0, b'b', 0, 0]);
        // `ü` is ONE code point, U+00FC — not the two UTF-8 bytes C3 BC.
        assert_eq!(bmp_string("ü"), vec![0x00, 0xfc, 0, 0]);
        assert_eq!(bmp_string("п"), vec![0x04, 0x3f, 0, 0]);
    }

    #[test]
    fn dotted_oids() {
        assert_eq!(dotted(OID_PBES2), "1.2.840.113549.1.5.13");
        assert_eq!(dotted(OID_AES256_CBC), "2.16.840.1.101.3.4.1.42");
        assert_eq!(dotted(OID_SHA1), "1.3.14.3.2.26");
    }

    #[test]
    fn the_private_key_is_never_printed() {
        let k = RsaPrivateKey {
            n: vec![0xab; 256],
            e: vec![1, 0, 1],
            d: vec![0xcd; 256],
            p: vec![0xef; 128],
            q: vec![0x12; 128],
            dp: vec![0x34; 128],
            dq: vec![0x56; 128],
            qinv: vec![0x78; 128],
        };
        let s = format!("{k:?}");
        assert_eq!(s, "RsaPrivateKey { 2048 bits, .. }");
    }
}
