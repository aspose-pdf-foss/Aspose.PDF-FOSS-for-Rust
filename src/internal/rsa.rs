//! RSASSA-PKCS1-v1_5 signing (RFC 8017 §8.2.1) with a caller's private
//! key. From-scratch (composes [`bignum`](super::bignum)).
//!
//! The caller supplies the DER `DigestInfo` — the hash algorithm is
//! theirs to name; this module only pads and exponentiates.

use super::bignum::{self, Big};
use super::pkcs12::RsaPrivateKey;

/// Sign a DER `DigestInfo` with `key`: EMSA-PKCS1-v1_5 encoding, then
/// `m^d mod n`. `None` when the modulus is too short for the encoding
/// (RFC 8017 §9.2 step 3: "intended encoded message length too short").
///
/// The result is checked against the public key before it is returned:
/// a key whose parts do not belong together would otherwise produce a
/// well-formed signature that no verifier accepts — and a wrong CRT half
/// would release a signature from which the modulus can be factored
/// (`bignum.yaml` trap 4).
pub(crate) fn sign_digest_info(key: &RsaPrivateKey, digest_info: &[u8]) -> Option<Vec<u8>> {
    let k = key.n.len();
    if k < digest_info.len() + 11 {
        return None;
    }
    let em = emsa_pkcs1_v15(digest_info, k);
    let n = Big::from_be_bytes(&key.n);
    let m = Big::from_be_bytes(&em);
    // The CRT form when the key carries its factors — about four times
    // less work (RFC 8017 §5.1.2) — else d.
    let sig = bignum::rsa_private_crt(&m, &key.p, &key.q, &key.dp, &key.dq, &key.qinv)
        .unwrap_or_else(|| bignum::modpow(&m, &key.d, &n))
        .to_be_bytes(k);
    let back = bignum::modpow(&Big::from_be_bytes(&sig), &key.e, &n).to_be_bytes(k);
    (back == em).then_some(sig)
}

/// `0x00 0x01 PS(0xFF…) 0x00 T`, `k` bytes in all.
fn emsa_pkcs1_v15(t: &[u8], k: usize) -> Vec<u8> {
    let mut em = Vec::with_capacity(k);
    em.push(0x00);
    em.push(0x01);
    em.extend(std::iter::repeat_n(0xFF, k - 3 - t.len()));
    em.push(0x00);
    em.extend_from_slice(t);
    em
}

#[cfg(test)]
pub(crate) mod test_key {
    //! The bundled test key as an [`RsaPrivateKey`] — for this crate's
    //! own unit tests only. Nothing outside `cfg(test)` can reach it.
    use super::super::pkcs7_keymat::{RSA_D, RSA_E, RSA_N, SIGNER_CERT_DER};
    use super::super::pkcs12::{Identity, RsaPrivateKey};

    pub(crate) fn identity() -> Identity {
        Identity {
            key: RsaPrivateKey {
                n: RSA_N.to_vec(),
                e: RSA_E.to_be_bytes().iter().copied().skip_while(|b| *b == 0).collect(),
                d: RSA_D.to_vec(),
                p: Vec::new(),
                q: Vec::new(),
                dp: Vec::new(),
                dq: Vec::new(),
                qinv: Vec::new(),
            },
            certificate: SIGNER_CERT_DER.to_vec(),
            others: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SHA-256 DigestInfo prefix (RFC 8017 §9.2 note 1).
    const SHA256_PREFIX: [u8; 19] = [
        0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01,
        0x05, 0x00, 0x04, 0x20,
    ];

    #[test]
    fn sign_then_recover_with_the_public_key() {
        let id = test_key::identity();
        let mut t = SHA256_PREFIX.to_vec();
        t.extend_from_slice(&[0x42; 32]);
        let sig = sign_digest_info(&id.key, &t).expect("a 2048-bit key fits a SHA-256 DigestInfo");
        assert_eq!(sig.len(), 256);
        let n = Big::from_be_bytes(&id.key.n);
        let recovered = bignum::modpow(&Big::from_be_bytes(&sig), &id.key.e, &n).to_be_bytes(256);
        assert_eq!(recovered, emsa_pkcs1_v15(&t, 256));
        assert_eq!(&recovered[recovered.len() - 32..], &[0x42; 32]);
    }

    #[test]
    fn a_key_that_does_not_fit_is_refused() {
        let mut id = test_key::identity();
        id.key.n.truncate(40);
        assert_eq!(sign_digest_info(&id.key, &[0u8; 51]), None);
    }

    #[test]
    fn a_mismatched_key_is_refused_rather_than_signing_garbage() {
        let mut id = test_key::identity();
        id.key.d[100] ^= 1;
        let mut t = SHA256_PREFIX.to_vec();
        t.extend_from_slice(&[7; 32]);
        assert_eq!(sign_digest_info(&id.key, &t), None);
    }

    fn corpus_key(stem: &str) -> RsaPrivateKey {
        let path = format!("{}/tests/fixtures/pkcs12/{stem}.p12", env!("CARGO_MANIFEST_DIR"));
        super::super::pkcs12::read(&std::fs::read(path).unwrap(), "pass123").unwrap().key
    }

    /// The same key with p and q exchanged — dP/dQ swap, and qInv becomes
    /// p⁻¹ mod q, by Fermat since q is prime.
    fn swapped(key: &RsaPrivateKey) -> RsaPrivateKey {
        let (p, q) = (Big::from_be_bytes(&key.p), Big::from_be_bytes(&key.q));
        let mut q_minus_2 = q.clone();
        q_minus_2.sub_assign(&Big::from_be_bytes(&[2]));
        let inv = bignum::modpow(&p, &q_minus_2.to_be_bytes(key.q.len()), &q);
        RsaPrivateKey {
            p: key.q.clone(),
            q: key.p.clone(),
            dp: key.dq.clone(),
            dq: key.dp.clone(),
            qinv: inv.to_be_bytes(key.q.len()),
            ..key.clone()
        }
    }

    /// Anchor assertion `crt_equals_the_plain_private_operation`, for p > q
    /// and p < q (trap 3).
    #[test]
    fn crt_equals_the_plain_private_operation() {
        let key = corpus_key("default_aes");
        let other = swapped(&key);
        let ordered = |k: &RsaPrivateKey| Big::from_be_bytes(&k.p).cmp(&Big::from_be_bytes(&k.q)) == std::cmp::Ordering::Greater;
        assert_ne!(ordered(&key), ordered(&other), "one of each order");
        let n = Big::from_be_bytes(&key.n);
        let mut seed = 0x1234_5678_9abc_def1u64;
        for _ in 0..24 {
            let c: Vec<u8> = (0..key.n.len() - 1)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    seed as u8
                })
                .collect();
            let c = Big::from_be_bytes(&c);
            let plain = bignum::modpow(&c, &key.d, &n);
            for k in [&key, &other] {
                assert_eq!(bignum::rsa_private_crt(&c, &k.p, &k.q, &k.dp, &k.dq, &k.qinv), Some(plain.clone()));
            }
        }
        // Trap 3, aimed. Reducing m2 modulo p first matters only when
        // m2 > m1 + p, which random c almost never gives when p and q are
        // close: take m a multiple of the smaller factor (so m1 = 0 in the
        // order where it is p) whose residue modulo the larger exceeds it.
        // c = m^e, so the answer is m.
        let (small, large) = if ordered(&key) { (&key.q, &key.p) } else { (&key.p, &key.q) };
        let (small, large) = (Big::from_be_bytes(small), Big::from_be_bytes(large));
        let m = (2u32..100_000)
            .map(|t| small.mul(&Big::from_be_bytes(&t.to_be_bytes())))
            .find(|m| m.rem(&large).cmp(&small) == std::cmp::Ordering::Greater)
            .expect("a multiple of the smaller factor with a large residue");
        let c = bignum::modpow(&m, &key.e, &n);
        for k in [&key, &other] {
            assert_eq!(bignum::rsa_private_crt(&c, &k.p, &k.q, &k.dp, &k.dq, &k.qinv), Some(m.clone()));
        }
    }

    /// Anchor assertion `signature_matches_openssl_byte_for_byte` — PKCS#1
    /// v1.5 is deterministic, so openssl, given the same key, must write
    /// the same bytes.
    #[test]
    fn signature_matches_openssl_byte_for_byte() {
        use std::process::Command;
        if !Command::new("sh").arg("-c").arg("command -v openssl").status().map(|s| s.success()).unwrap_or(false) {
            eprintln!("openssl not available — skipping");
            return;
        }
        let mut t = SHA256_PREFIX.to_vec();
        t.extend_from_slice(&[0x5a; 32]);
        for stem in ["default_aes", "rsa4096"] {
            let ours = sign_digest_info(&corpus_key(stem), &t).unwrap();
            let dir = std::env::temp_dir();
            let tag = format!("{}_{stem}", std::process::id());
            let (pem, input) = (dir.join(format!("rsa_{tag}.pem")), dir.join(format!("rsa_{tag}.bin")));
            let pfx = format!("{}/tests/fixtures/pkcs12/{stem}.p12", env!("CARGO_MANIFEST_DIR"));
            let ok = Command::new("openssl")
                .args(["pkcs12", "-nocerts", "-nodes", "-passin", "pass:pass123", "-in", &pfx, "-out"])
                .arg(&pem)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "openssl reads {stem}");
            std::fs::write(&input, &t).unwrap();
            let out = Command::new("openssl")
                .args(["pkeyutl", "-sign", "-pkeyopt", "rsa_padding_mode:pkcs1", "-inkey"])
                .arg(&pem)
                .arg("-in")
                .arg(&input)
                .output()
                .unwrap();
            let _ = std::fs::remove_file(&pem);
            let _ = std::fs::remove_file(&input);
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            assert_eq!(ours, out.stdout, "{stem}");
        }
    }

    /// Anchor assertion `rsa4096_private_operation_is_fast` — by the CRT,
    /// and by d alone (a key without its factors), which goes through
    /// `modpow`.
    ///
    /// A wall-clock bound has to hold on the slowest machine that runs
    /// the suite and still fail the slow algorithm on the fastest. On a
    /// developer machine the slow path took 85 s unoptimised and 5.5 s
    /// optimised, the current one 0.7 s and 43 ms by d; a CI runner,
    /// sharing its cores with the rest of the suite, measured 8.6 s
    /// unoptimised — about thirteen times slower. Each bound sits about
    /// halfway, by ratio, between the two.
    #[test]
    fn rsa4096_private_operation_is_fast() {
        let crt = corpus_key("rsa4096");
        let d_only = RsaPrivateKey { p: Vec::new(), q: Vec::new(), ..crt.clone() };
        let mut t = SHA256_PREFIX.to_vec();
        t.extend_from_slice(&[0x33; 32]);
        let bound = if cfg!(debug_assertions) { 40.0 } else { 2.5 };
        for (label, key) in [("crt", &crt), ("d", &d_only)] {
            let start = std::time::Instant::now();
            let sig = sign_digest_info(key, &t);
            let took = start.elapsed();
            eprintln!("one RSA-4096 private operation by {label}: {took:?}");
            assert!(sig.is_some(), "{label}");
            assert!(took.as_secs_f64() < bound, "{label}: {took:?}");
        }
    }
}
