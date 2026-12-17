//! `Aspose.Pdf.Forms.PKCS7` — a PKCS#7 (adbe.pkcs7.sha1) signature, per
//! `capabilities/pkc_s7.yaml`.
//!
//! Extends [`Signature`] (Rust models
//! the inheritance by embedding a base `Signature` + [`Deref`] so the
//! inherited metadata accessors apply). The kind and the PFX live in that
//! base, where the signing call reads them: it is handed a `&Signature`,
//! which no longer knows it was a `PKCS7`. Signs as `adbe.pkcs7.sha1`. The
//! `Stream` / `DigestHashAlgorithm` constructors are dropped.

use crate::internal::document_sign::SignatureKind;
use crate::public::signature::Signature;
use std::ops::{Deref, DerefMut};

/// A PKCS#7 (adbe.pkcs7.sha1) signature configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct PKCS7 {
    base: Signature,
}

impl Default for PKCS7 {
    fn default() -> Self {
        Self { base: Signature::of_kind(SignatureKind::Pkcs7Sha1, None) }
    }
}

impl PKCS7 {
    /// Construct a signature with no certificate. Signing with it is
    /// refused, as on the canonical: the save fails and writes nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Construct from a PFX certificate file path and its password. The
    /// file is read here; a problem with it is reported when signing.
    pub fn with_certificate(pfx_path: impl Into<String>, password: impl Into<String>) -> Self {
        let (path, password) = (pfx_path.into(), password.into());
        Self { base: Signature::of_kind(SignatureKind::Pkcs7Sha1, Some((&path, &password))) }
    }

}

impl Deref for PKCS7 {
    type Target = Signature;
    fn deref(&self) -> &Signature {
        &self.base
    }
}

impl DerefMut for PKCS7 {
    fn deref_mut(&mut self) -> &mut Signature {
        &mut self.base
    }
}
