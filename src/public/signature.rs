//! `Aspose.Pdf.Forms.Signature` — the base of the digital-signature
//! family, per `capabilities/signature.yaml`.
//!
//! Ships the signature metadata and appearance surface; the concrete
//! types [`PKCS7`](crate::PKCS7), [`PKCS7Detached`](crate::PKCS7Detached)
//! and [`PKCS1`](crate::PKCS1) build on it. The cryptographic
//! configuration (X509 / digest / validation / timestamp / OCSP / custom
//! sign-hash) and the crypto `Verify` overloads are not shipped, and
//! [`ExternalSignature`](crate::ExternalSignature) refuses to sign.
//!
//! **Whose key signs.** The certificate given to the constructor — a
//! PFX file and its password — and nothing else: a signature object
//! without one is refused when the document is signed, as on the
//! canonical, never signed with a default key. The concrete type
//! ([`PKCS7`](crate::PKCS7), [`PKCS7Detached`](crate::PKCS7Detached),
//! [`PKCS1`](crate::PKCS1)) decides the SubFilter; a base `Signature`
//! signs as `adbe.pkcs7.detached`.
//!
//! **What reaches a signed file, and what does not.** The signing call
//! writes `/Reason`, `/Location` and `/ContactInfo` from its own
//! arguments, as the canonical call shape has it, and reads the rest
//! from here: [`date`](Signature::date) becomes `/M` (§12.8.1 Table 252)
//! and [`default_signature_length`](Signature::default_signature_length)
//! sizes the `/Contents` placeholder. A date left unset writes no `/M`
//! at all — the alternative is stamping every signed document with a
//! time the caller never stated.
//!
//! **What the signed field shows.** Every signature gives its widget an
//! appearance: the signer (the certificate's subject), the date, and the
//! reason, location and contact that are not empty, drawn as
//! [`custom_appearance`](Signature::custom_appearance) says.
//! [`show_properties`](Signature::show_properties) off leaves the
//! appearance empty. A signature with no date shows no date line.
//!
//! **Carried, not written.** [`authority`](Signature::authority) names a
//! timestamp authority and [`use_ltv`](Signature::use_ltv) asks for
//! long-term validation; both mean fetching data from a service at
//! signing time, which this crate does not do.
//! [`avoid_estimating_signature_length`](Signature::avoid_estimating_signature_length)
//! turns off an estimate that is never made — the placeholder is always
//! the length asked for — so the flag describes what already happens.
//! [`byte_range`](Signature::byte_range) is read off a signed file
//! rather than given to one.

use crate::internal::document_sign::{Credential, SignatureKind};
use crate::public::date_time::DateTime;
use crate::public::signature_custom_appearance::SignatureCustomAppearance;

/// A digital signature's metadata and appearance.
#[derive(Debug, Clone, PartialEq)]
pub struct Signature {
    custom_appearance: SignatureCustomAppearance,
    authority: String,
    location: String,
    reason: String,
    contact_info: String,
    byte_range: Vec<i32>,
    use_ltv: bool,
    avoid_estimating_signature_length: bool,
    show_properties: bool,
    default_signature_length: i32,
    date: DateTime,
    /// Set by the concrete type's constructor; `None` for a base
    /// `Signature`, which signs as adbe.pkcs7.detached.
    kind: Option<SignatureKind>,
    /// The PFX given to the constructor, if any.
    credential: Option<Credential>,
}

impl Default for Signature {
    fn default() -> Self {
        Self {
            custom_appearance: SignatureCustomAppearance::new(),
            authority: String::new(),
            location: String::new(),
            reason: String::new(),
            contact_info: String::new(),
            byte_range: Vec::new(),
            use_ltv: false,
            avoid_estimating_signature_length: false,
            show_properties: true,
            default_signature_length: 3000,
            date: DateTime::default(),
            kind: None,
            credential: None,
        }
    }
}

impl Signature {
    /// Construct an empty signature.
    pub fn new() -> Self {
        Self::default()
    }

    /// Construct from a PFX certificate file path and its password.
    ///
    /// The file is read here; a file that cannot be read, or a password
    /// that does not open it, is reported when the document is signed —
    /// the save then fails and writes nothing.
    pub fn with_certificate(pfx_path: String, password: String) -> Self {
        Self { credential: Some(Credential::from_file(&pfx_path, &password)), ..Self::default() }
    }

    /// A base for a concrete signature type: its kind, and its PFX when
    /// one was given.
    pub(crate) fn of_kind(kind: SignatureKind, pfx: Option<(&str, &str)>) -> Self {
        Self {
            kind: Some(kind),
            credential: pfx.map(|(path, password)| Credential::from_file(path, password)),
            ..Self::default()
        }
    }

    /// The SubFilter this signature asks for.
    pub(crate) fn kind(&self) -> SignatureKind {
        self.kind.unwrap_or(SignatureKind::Pkcs7Detached)
    }

    /// The PFX given to the constructor, if any.
    pub(crate) fn credential(&self) -> Option<&Credential> {
        self.credential.as_ref()
    }

    /// Verify the signature. Always returns `false` in the in-memory
    /// model (cryptographic verification is deferred).
    pub fn verify(&self) -> bool {
        false
    }

    /// The signing date (canonical `Date`).
    pub fn date(&self) -> DateTime {
        self.date
    }
    /// Set the signing date.
    pub fn set_date(&mut self, value: DateTime) {
        self.date = value;
    }

    /// The custom visual appearance.
    pub fn custom_appearance(&self) -> &SignatureCustomAppearance { &self.custom_appearance }
    /// Set the custom visual appearance.
    pub fn set_custom_appearance(&mut self, value: SignatureCustomAppearance) { self.custom_appearance = value; }

    /// The certifying authority name.
    pub fn authority(&self) -> &str { &self.authority }
    /// Set the certifying authority name.
    pub fn set_authority(&mut self, value: String) { self.authority = value; }

    /// The signing location.
    pub fn location(&self) -> &str { &self.location }
    /// Set the signing location.
    pub fn set_location(&mut self, value: String) { self.location = value; }

    /// The signing reason.
    pub fn reason(&self) -> &str { &self.reason }
    /// Set the signing reason.
    pub fn set_reason(&mut self, value: String) { self.reason = value; }

    /// The signer contact info.
    pub fn contact_info(&self) -> &str { &self.contact_info }
    /// Set the signer contact info.
    pub fn set_contact_info(&mut self, value: String) { self.contact_info = value; }

    /// The signed byte range.
    pub fn byte_range(&self) -> &[i32] { &self.byte_range }

    /// Whether long-term validation (LTV) is enabled.
    pub fn use_ltv(&self) -> bool { self.use_ltv }
    /// Set whether long-term validation is enabled.
    pub fn set_use_ltv(&mut self, value: bool) { self.use_ltv = value; }

    /// Whether to skip estimating the signature length.
    pub fn avoid_estimating_signature_length(&self) -> bool { self.avoid_estimating_signature_length }
    /// Set whether to skip estimating the signature length.
    pub fn set_avoid_estimating_signature_length(&mut self, value: bool) { self.avoid_estimating_signature_length = value; }

    /// Whether the signature properties dialog is shown.
    pub fn show_properties(&self) -> bool { self.show_properties }
    /// Set whether the signature properties dialog is shown.
    pub fn set_show_properties(&mut self, value: bool) { self.show_properties = value; }

    /// The default reserved signature length, in bytes.
    pub fn default_signature_length(&self) -> i32 { self.default_signature_length }
    /// Set the default reserved signature length.
    pub fn set_default_signature_length(&mut self, value: i32) { self.default_signature_length = value; }
}
