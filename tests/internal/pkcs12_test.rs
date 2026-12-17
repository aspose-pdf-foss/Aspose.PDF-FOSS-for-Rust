// Hand-authored gate driver — two_oracle_agreement gate.
// Primitive: pkcs12
//
// Every `.p12` under tests/fixtures/pkcs12/ (or
// $SPECDEV_CORPUS_DIR/pkcs12) is read with the password its sidecar
// names, and the outcome must be the sidecar's: the identity — the
// certificate by the SHA-256 of its DER, the key by the SHA-256 of its
// modulus — or the named refusal. The sidecars were written from
// openssl's view of each file, and the first comment line of each
// records what the canonical implementation did with it.

#[path = "../../src/internal/aes_cbc.rs"]
mod aes_cbc;

// Mounted for `modpow` alone, in the key-consistency check.
#[path = "../../src/internal/bignum.rs"]
#[allow(dead_code)]
mod bignum;

#[path = "../../src/internal/digest.rs"]
mod digest;

#[path = "../../src/internal/pkcs12.rs"]
mod pkcs12;

use std::collections::BTreeSet;
use std::path::PathBuf;

use pkcs12::Refusal;

fn corpus_dir() -> PathBuf {
    match std::env::var("SPECDEV_CORPUS_DIR") {
        Ok(d) => PathBuf::from(d).join("pkcs12"),
        Err(_) => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pkcs12"),
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn reason(r: &Refusal) -> &'static str {
    match r {
        Refusal::WrongPassword => "wrong_password",
        Refusal::Unsupported(_) => "unsupported",
        Refusal::Malformed(_) => "malformed",
        Refusal::NoPrivateKey => "no_private_key",
        Refusal::KeyNotRsa(_) => "key_not_rsa",
        Refusal::NoMatchingCertificate => "no_matching_certificate",
    }
}

struct Case {
    stem: String,
    password: String,
    expect: Vec<String>,
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    let mut files: Vec<_> = std::fs::read_dir(corpus_dir())
        .expect("corpus dir")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "p12"))
        .collect();
    files.sort();
    for p12 in files {
        let side = std::fs::read_to_string(p12.with_extension("txt")).expect("sidecar");
        let field = |k: &str| {
            side.lines().find_map(|l| l.strip_prefix(k)).unwrap_or_else(|| panic!("{p12:?}: no {k}")).to_string()
        };
        out.push(Case {
            stem: p12.file_stem().unwrap().to_string_lossy().into_owned(),
            password: field("password|"),
            expect: field("expect|").split('|').map(str::to_string).collect(),
        });
    }
    out
}

#[test]
fn every_fixture_reads_as_its_sidecar_says() {
    let cases = cases();
    assert_eq!(cases.len(), 23, "the corpus is not the 23 files generate.py writes");
    let mut failures = Vec::new();
    let mut refusals_seen = BTreeSet::new();
    for c in &cases {
        let bytes = std::fs::read(corpus_dir().join(format!("{}.p12", c.stem))).unwrap();
        let got = pkcs12::read(&bytes, &c.password);
        let ok = match (c.expect[0].as_str(), &got) {
            ("identity", Ok(id)) => {
                hex(&digest::sha256(&id.certificate)) == c.expect[2]
                    && hex(&digest::sha256(&id.key.n)) == c.expect[3]
            }
            ("refused", Err(r)) => {
                refusals_seen.insert(reason(r));
                reason(r) == c.expect[1]
            }
            _ => false,
        };
        if !ok {
            let shown = match &got {
                Ok(id) => format!("identity cert={} n={}", hex(&digest::sha256(&id.certificate)), hex(&digest::sha256(&id.key.n))),
                Err(r) => format!("refused {r:?}"),
            };
            failures.push(format!("{}: expected {:?}, got {shown}", c.stem, c.expect));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
    // Trap 9: every refusal is reached by at least one file.
    for r in ["wrong_password", "unsupported", "malformed", "no_private_key", "key_not_rsa", "no_matching_certificate"] {
        assert!(refusals_seen.contains(r), "no fixture reaches {r}");
    }
}

#[test]
fn a_chain_returns_the_leaf_and_keeps_the_rest_in_order() {
    // Trap 4, both orders. The CA is the one certificate that is not the
    // identity's, so `others` must be exactly it.
    let leaf_first = pkcs12::read(&std::fs::read(corpus_dir().join("chain_leaf_first.p12")).unwrap(), "pass123").unwrap();
    let ca_first = pkcs12::read(&std::fs::read(corpus_dir().join("chain_ca_first.p12")).unwrap(), "pass123").unwrap();
    assert_eq!(leaf_first.certificate, ca_first.certificate, "the same leaf, whatever the order");
    assert_eq!(leaf_first.others.len(), 1);
    assert_eq!(leaf_first.others, ca_first.others, "and the same CA beside it");
    assert_ne!(leaf_first.others[0], leaf_first.certificate);
}

#[test]
fn an_unsupported_algorithm_is_named() {
    // Trap 9: the OID is in the refusal, so the caller knows what to convert.
    let aes192 = pkcs12::read(&std::fs::read(corpus_dir().join("aes192.p12")).unwrap(), "pass123");
    assert_eq!(aes192.unwrap_err(), Refusal::Unsupported("2.16.840.1.101.3.4.1.22".into()));
    let pbmac1 = pkcs12::read(&std::fs::read(corpus_dir().join("pbmac1.p12")).unwrap(), "pass123");
    assert_eq!(pbmac1.unwrap_err(), Refusal::Unsupported("1.2.840.113549.1.5.14".into()));
    let ec = pkcs12::read(&std::fs::read(corpus_dir().join("ec_key.p12")).unwrap(), "pass123");
    assert_eq!(ec.unwrap_err(), Refusal::KeyNotRsa("1.2.840.10045.2.1".into()));
}

#[test]
fn the_key_is_whole_and_consistent() {
    // The parts belong together: for a message m, (m^d)^e mod n == m,
    // and the CRT exponent dP signs the same as d does modulo p.
    let id = pkcs12::read(&std::fs::read(corpus_dir().join("default_aes.p12")).unwrap(), "pass123").unwrap();
    let k = &id.key;
    assert_eq!(k.n.len(), 256);
    assert_eq!(k.e, vec![1, 0, 1]);
    for part in [&k.d, &k.p, &k.q, &k.dp, &k.dq, &k.qinv] {
        assert!(!part.is_empty() && part[0] != 0, "a magnitude, without leading zeros");
    }
    let n = bignum::Big::from_be_bytes(&k.n);
    let m = bignum::Big::from_be_bytes(b"a message that is shorter than the modulus");
    let s = bignum::modpow(&m, &k.d, &n);
    assert_eq!(bignum::modpow(&s, &k.e, &n).to_be_bytes(256), m.to_be_bytes(256), "d and e invert each other mod n");
    let p = bignum::Big::from_be_bytes(&k.p);
    assert_eq!(
        bignum::modpow(&m, &k.dp, &p).to_be_bytes(128),
        bignum::modpow(&m, &k.d, &p).to_be_bytes(128),
        "dP is d mod (p-1)"
    );
}

/// The subject is read attribute by attribute, in certificate order,
/// with the display names and each value by its string type
/// (`signature_appearance` trap 3).
#[test]
fn the_subject_is_read_in_certificate_order() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/signature_appearance/five_attributes.p12");
    let id = pkcs12::read(&std::fs::read(path).unwrap(), "pass123").unwrap();
    let got = pkcs12::subject_attributes(&id.certificate);
    let want = [("C", "DE"), ("O", "Example Org"), ("OU", "Signing"), ("CN", "Jörg Müller"), ("E", "jm@example.org")];
    assert_eq!(got, want.map(|(k, v)| (k.to_string(), v.to_string())));
    assert!(pkcs12::subject_attributes(b"not a certificate").is_empty());
}
