//! `Aspose.Pdf.Facades.PdfFileSignature` — the digital-signature facade,
//! per `capabilities/pdf_file_signature.yaml`.
//!
//! Extends [`SaveableFacade`](crate::SaveableFacade). `Sign` / `Certify`
//! perform real two-phase signing over the `/ByteRange`, via
//! `document_sign`, with the caller's certificate: the signature object's
//! PFX, or — for [`sign_on_page_with_certificate`](PdfFileSignature::sign_on_page_with_certificate),
//! which takes no signature object — the one given to
//! [`set_certificate`](PdfFileSignature::set_certificate). With no
//! certificate the save fails; no default key ever signs. The enumeration /
//! verify surface reads the AcroForm `/Sig` fields back. `RemoveSignature*`
//! / `RemoveUsageRights` are stubs (a revision rewrite is deferred). The
//! `Drawing.Rectangle` Sign/Certify overloads, the `DateTime` getters, the
//! `ValidationOptions` / `X509` / `SignatureAlgorithmInfo` verify
//! overloads, and the `Stream` extract surfaces are dropped.

use crate::internal::document_sign::{self, Credential, SignError, SignParams, SignTarget, SignatureKind};
use crate::public::doc_mdp_access_permissions::DocMDPAccessPermissions;
use crate::public::doc_mdp_signature::DocMDPSignature;
use crate::public::document::Document;
use crate::public::rectangle::Rectangle;
use crate::public::error::Error;
use crate::public::i_facade::{impl_facade, FacadeBase};
use crate::public::signature::Signature;
use crate::public::signature_name::SignatureName;

/// One staged signature edit, applied when the document is saved.
///
/// Staged because the members return nothing and the operation is a
/// whole-document rewrite that only makes sense over the bytes a save
/// produces. A refusal therefore surfaces from the save.
#[derive(Debug, Clone)]
pub(crate) enum SignatureEdit {
    Remove { name: String, remove_field: bool },
    RemoveAll,
    RemoveUsageRights,
}
use std::path::Path;

/// A facade for digitally signing PDFs and reading signatures back.
#[derive(Debug, Default)]
pub struct PdfFileSignature {
    base: FacadeBase,
    input_file: String,
    output_file: String,
    /// The PFX given to [`set_certificate`](Self::set_certificate) —
    /// used only by the call that takes no signature object.
    certificate: Option<Credential>,
    signature_appearance: String,
    signed_bytes: Option<Vec<u8>>,
    /// The refusal from the last staged edit, surfaced by
    /// [`PdfFileSignature::save`].
    ///
    /// The removal members return nothing, so there is nowhere to
    /// report a refusal AT THE CALL. Swallowing it is not an option —
    /// a caller told nothing would believe a signature was removed
    /// when it was not — so it is held here and returned by the save,
    /// which is the next thing that can fail honestly.
    last_error: Option<String>,
}

impl PdfFileSignature {
    /// Construct an unbound facade.
    pub fn new() -> Self {
        Self::default()
    }

    /// Construct bound to an input PDF file.
    pub fn with_file(input_file: impl Into<String>) -> Result<Self, Error> {
        let input_file = input_file.into();
        let document = Document::open(&input_file)?;
        Ok(Self { base: FacadeBase { document: Some(document) }, input_file, ..Self::default() })
    }

    /// Construct bound to an input PDF file, staging the output file.
    pub fn with_files(input_file: impl Into<String>, output_file: impl Into<String>) -> Result<Self, Error> {
        let input_file = input_file.into();
        let document = Document::open(&input_file)?;
        Ok(Self {
            base: FacadeBase { document: Some(document) },
            input_file,
            output_file: output_file.into(),
            ..Self::default()
        })
    }

    /// Construct bound to an in-memory [`Document`].
    pub fn with_document(document: Document) -> Self {
        Self { base: FacadeBase { document: Some(document) }, ..Self::default() }
    }

    /// Construct bound to an in-memory [`Document`], staging the output.
    pub fn with_document_and_output(document: Document, output_file: impl Into<String>) -> Self {
        Self {
            base: FacadeBase { document: Some(document) },
            output_file: output_file.into(),
            ..Self::default()
        }
    }

    /// The bytes currently representing the document (post-`Sign` if it
    /// has run, else the bound document's source).
    fn current_bytes(&self) -> Option<Vec<u8>> {
        if let Some(b) = &self.signed_bytes {
            return Some(b.clone());
        }
        self.base.document.as_ref().map(|d| d.stored_bytes().to_vec())
    }

    fn signatures(&self) -> Vec<document_sign::SigInfo> {
        match self.current_bytes() {
            Some(b) => document_sign::read_signatures(&b),
            None => Vec::new(),
        }
    }

    fn find<'a>(&self, sigs: &'a [document_sign::SigInfo], name: &str) -> Option<&'a document_sign::SigInfo> {
        sigs.iter().find(|s| s.name == name)
    }

    // ---- Signing ----

    /// Sign the EXISTING, empty signature field `name` in place. Mirrors
    /// `Sign(SigName, SigReason, SigContact, SigLocation, Signature)`.
    ///
    /// The name selects a field already in the document — it does not
    /// name a new one; [`sign_on_page`](Self::sign_on_page) creates a
    /// field. [`save`](Self::save) then reports an error, and writes
    /// nothing, when no field has that name, when it is not a signature
    /// field, or when it is already signed.
    pub fn sign(&mut self, name: &str, reason: &str, contact: &str, location: &str, cert: &Signature) {
        let target = SignTarget::Existing(name.to_string());
        self.sign_into(target, reason, contact, location, cert);
    }

    /// Sign the existing, empty signature field `name` with empty
    /// metadata. Mirrors `Sign(SigName, Signature)`.
    pub fn sign_simple(&mut self, name: &str, cert: &Signature) {
        self.sign(name, "", "", "", cert);
    }

    /// Create a signature field on 1-based `page` and sign it. Mirrors
    /// `Sign(page, SigReason, SigContact, SigLocation, visible, annotRect,
    /// Signature)`.
    ///
    /// The field is named `Signature<k>`, with the smallest `k` not
    /// already a field name. `annot_rect` gives the widget's four corners
    /// — the canonical takes x, y, width and height, and the field's
    /// rectangle comes out as these same corners. With `visible` false
    /// the widget is `[0 0 0 0]` on that page. [`save`](Self::save)
    /// reports an error when the page does not exist.
    #[allow(clippy::too_many_arguments)]
    pub fn sign_on_page(
        &mut self,
        page: i32,
        reason: &str,
        contact: &str,
        location: &str,
        visible: bool,
        annot_rect: &Rectangle,
        cert: &Signature,
    ) {
        let target = Self::create_target(page, visible, annot_rect);
        self.sign_into(target, reason, contact, location, cert);
    }

    /// Certify the existing, empty signature field `name`. Mirrors
    /// `Certify(sigName, DocMDPSignature)`. (A certification signature is
    /// produced like an approval signature in the shipped subset.)
    pub fn certify(&mut self, name: &str, signature: &DocMDPSignature) {
        let target = SignTarget::Existing(name.to_string());
        self.sign_into(target, "", "", "", signature.signature());
    }

    /// Create a signature field on 1-based `page` and certify it. Mirrors
    /// `Certify(page, SigReason, SigContact, SigLocation, visible,
    /// annotRect, DocMDPSignature)`; the field is created as by
    /// [`sign_on_page`](Self::sign_on_page).
    #[allow(clippy::too_many_arguments)]
    pub fn certify_on_page(
        &mut self,
        page: i32,
        reason: &str,
        contact: &str,
        location: &str,
        visible: bool,
        annot_rect: &Rectangle,
        signature: &DocMDPSignature,
    ) {
        let target = Self::create_target(page, visible, annot_rect);
        self.sign_into(target, reason, contact, location, signature.signature());
    }

    fn create_target(page: i32, visible: bool, rect: &Rectangle) -> SignTarget {
        SignTarget::Create {
            // A negative page is as absent as page 0; both are refused.
            page: page.max(0) as usize,
            rect: visible.then(|| [rect.llx(), rect.lly(), rect.urx(), rect.ury()]),
        }
    }

    /// Create a signature field on 1-based `page` and sign it with the
    /// certificate given to [`set_certificate`](Self::set_certificate),
    /// as `adbe.x509.rsa_sha1`. Mirrors `Sign(page, SigReason, SigContact,
    /// SigLocation, visible, annotRect)`.
    ///
    /// The field is created as by [`sign_on_page`](Self::sign_on_page).
    /// [`save`](Self::save) reports an error, and writes nothing, when no
    /// certificate was set.
    pub fn sign_on_page_with_certificate(
        &mut self,
        page: i32,
        reason: &str,
        contact: &str,
        location: &str,
        visible: bool,
        annot_rect: &Rectangle,
    ) {
        let target = Self::create_target(page, visible, annot_rect);
        let identity = self.certificate.as_ref().ok_or(SignError::NoCertificate).and_then(Credential::identity);
        // No signature object: nothing carries a date or a length.
        self.sign_with(target, SignatureKind::Pkcs1Sha1, identity, reason, contact, location, &Signature::new());
    }

    fn sign_into(&mut self, target: SignTarget, reason: &str, contact: &str, location: &str, cert: &Signature) {
        // The object's own certificate, and only it: measured, the
        // canonical refuses an object without one even when
        // set_certificate was called.
        let identity = cert.credential().ok_or(SignError::NoCertificate).and_then(Credential::identity);
        self.sign_with(target, cert.kind(), identity, reason, contact, location, cert);
    }

    #[allow(clippy::too_many_arguments)]
    fn sign_with(
        &mut self,
        target: SignTarget,
        kind: SignatureKind,
        identity: Result<crate::internal::pkcs12::Identity, SignError>,
        reason: &str,
        contact: &str,
        location: &str,
        cert: &Signature,
    ) {
        let Some(bytes) = self.current_bytes() else {
            return;
        };
        let identity = match identity {
            Ok(identity) => identity,
            Err(e) => {
                self.last_error = Some(e.to_string());
                return;
            }
        };
        let appearance = match cert.custom_appearance().resolve() {
            Ok(appearance) => crate::internal::signature_appearance::Options { show_text: cert.show_properties(), ..appearance },
            Err(why) => {
                self.last_error = Some(SignError::Appearance(why).to_string());
                return;
            }
        };
        let d = cert.date();
        let shown_date = d.to_pdf_date().map(|_| {
            crate::internal::signature_appearance::format_date(
                cert.custom_appearance().date_time_format(),
                d.year() as i64,
                d.month() as i64,
                d.day() as i64,
                d.hour() as i64,
                d.minute() as i64,
                d.second() as i64,
            )
        });
        // The metadata comes from the arguments, as the canonical call
        // shape has it; the signature object carries the rest — when it
        // was signed and how much room its blob needs.
        let params = SignParams {
            target,
            kind,
            identity,
            reason: reason.to_string(),
            contact: contact.to_string(),
            location: location.to_string(),
            date: cert.date().to_pdf_date(),
            signature_bytes: cert.default_signature_length().max(0) as usize,
            appearance,
            shown_date,
        };
        self.apply_signature(&bytes, &params);
    }

    /// The document's certification access permissions.
    pub fn get_access_permissions(&self) -> DocMDPAccessPermissions {
        DocMDPAccessPermissions::NoChanges
    }

    // ---- Enumeration ----

    /// The names of the signed signature fields.
    pub fn get_sign_names(&self, _certified_only: bool) -> Vec<String> {
        self.signatures().into_iter().filter(|s| s.has_signature).map(|s| s.name).collect()
    }

    /// The signed signature fields as [`SignatureName`]s.
    pub fn get_signature_names(&self, _certified_only: bool) -> Vec<SignatureName> {
        self.signatures()
            .into_iter()
            .filter(|s| s.has_signature)
            .map(|s| SignatureName {
                // A partial name never contains a period (§12.7.3.2), so
                // the last component of the full name is the field's own.
                name: s.name.rsplit('.').next().unwrap_or_default().to_string(),
                full_name: s.name,
                has_signature: true,
            })
            .collect()
    }

    /// The names of the blank (unsigned) signature fields.
    pub fn get_blank_sign_names(&self) -> Vec<String> {
        self.signatures().into_iter().filter(|s| !s.has_signature).map(|s| s.name).collect()
    }

    /// The blank signature fields as [`SignatureName`]s.
    pub fn get_blank_signature_names(&self) -> Vec<SignatureName> {
        self.signatures()
            .into_iter()
            .filter(|s| !s.has_signature)
            .map(|s| SignatureName { name: s.name.clone(), full_name: s.name, has_signature: false })
            .collect()
    }

    /// Whether the document contains any signature.
    pub fn contains_signature(&self) -> bool {
        self.signatures().iter().any(|s| s.has_signature)
    }

    /// Alias of [`contains_signature`](Self::contains_signature).
    pub fn is_contain_signature(&self) -> bool {
        self.contains_signature()
    }

    /// Whether the document declares usage rights.
    pub fn contains_usage_rights(&self) -> bool {
        // Used to return a constant `false`, which is a WRONG ANSWER
        // for a document loaded with usage rights rather than an
        // absent feature. It is also what made `remove_usage_rights`
        // unobservable through this surface.
        match self.current_bytes() {
            Some(b) => crate::internal::signature_remove::has_usage_rights(&b),
            None => false,
        }
    }

    /// The number of signature revisions.
    pub fn get_total_revision(&self) -> i32 {
        self.signatures().iter().filter(|s| s.has_signature).count() as i32
    }

    // ---- Read accessors ----

    /// Whether signature `name` covers the whole document.
    pub fn covers_whole_document(&self, name: &str) -> bool {
        self.find(&self.signatures(), name).map(|s| s.covers_whole).unwrap_or(false)
    }

    /// Alias of [`covers_whole_document`](Self::covers_whole_document).
    pub fn is_covers_whole_document(&self, name: &str) -> bool {
        self.covers_whole_document(name)
    }

    /// [`covers_whole_document`](Self::covers_whole_document) by
    /// [`SignatureName`].
    pub fn covers_whole_document_by(&self, name: &SignatureName) -> bool {
        self.covers_whole_document(&name.full_name)
    }

    /// The signer name of signature `name`.
    pub fn get_signer_name(&self, name: &str) -> String {
        self.find(&self.signatures(), name).map(|s| s.signer_name.clone()).unwrap_or_default()
    }
    /// [`get_signer_name`](Self::get_signer_name) by [`SignatureName`].
    pub fn get_signer_name_by(&self, name: &SignatureName) -> String {
        self.get_signer_name(&name.full_name)
    }

    /// The reason of signature `name`.
    pub fn get_reason(&self, name: &str) -> String {
        self.find(&self.signatures(), name).map(|s| s.reason.clone()).unwrap_or_default()
    }
    /// [`get_reason`](Self::get_reason) by [`SignatureName`].
    pub fn get_reason_by(&self, name: &SignatureName) -> String {
        self.get_reason(&name.full_name)
    }

    /// The location of signature `name`.
    pub fn get_location(&self, name: &str) -> String {
        self.find(&self.signatures(), name).map(|s| s.location.clone()).unwrap_or_default()
    }
    /// [`get_location`](Self::get_location) by [`SignatureName`].
    pub fn get_location_by(&self, name: &SignatureName) -> String {
        self.get_location(&name.full_name)
    }

    /// The contact info of signature `name`.
    pub fn get_contact_info(&self, name: &str) -> String {
        self.find(&self.signatures(), name).map(|s| s.contact.clone()).unwrap_or_default()
    }
    /// [`get_contact_info`](Self::get_contact_info) by [`SignatureName`].
    pub fn get_contact_info_by(&self, name: &SignatureName) -> String {
        self.get_contact_info(&name.full_name)
    }

    /// The signature revision of `name`: its place, from 1, among the
    /// document's signatures ordered by where their `/ByteRange` ends —
    /// so the first signature made is 1 and one appended after it is 2.
    /// 0 for an unsigned field or an absent name.
    ///
    /// Signatures are counted, not file revisions: measured on the
    /// canonical, a document saved several times before it was signed
    /// still numbers its signatures 1, 2, … (`signature_embed.yaml`
    /// trap 14).
    pub fn get_revision(&self, name: &str) -> i32 {
        let signatures = self.signatures();
        let Some(target) = self.find(&signatures, name).filter(|s| s.has_signature) else {
            return 0;
        };
        let end = |s: &document_sign::SigInfo| s.byte_range.map(|r| r[2] + r[3]).unwrap_or(0);
        let own = end(target);
        let earlier = signatures.iter().filter(|s| s.has_signature && end(s) < own).count();
        earlier as i32 + 1
    }
    /// [`get_revision`](Self::get_revision) by [`SignatureName`].
    pub fn get_revision_by(&self, name: &SignatureName) -> i32 {
        self.get_revision(&name.full_name)
    }

    /// Whether signature `name` is cryptographically valid: its CMS is a
    /// valid signature, by the key in its own embedded certificate, over
    /// exactly the bytes its `/ByteRange` names.
    ///
    /// Integrity, not trust — the certificate is not judged. Valid for a
    /// signature of an EARLIER revision too, which does not cover the whole
    /// file: ask [`covers_whole_document`](Self::covers_whole_document) for
    /// that. `false` when the signature is invalid AND when it cannot be
    /// checked (an algorithm this verifier does not implement).
    pub fn verify_signature(&self, name: &str) -> bool {
        let Some(bytes) = self.current_bytes() else { return false };
        document_sign::read_signatures(&bytes)
            .iter()
            .find(|s| s.name == name)
            .map(|s| document_sign::verify(&bytes, s) == crate::internal::pkcs7_verify::Verdict::Valid)
            .unwrap_or(false)
    }
    /// [`verify_signature`](Self::verify_signature) by [`SignatureName`].
    pub fn verify_signature_by(&self, name: &SignatureName) -> bool {
        self.verify_signature(&name.full_name)
    }
    /// Whether field `name` carries a signature.
    pub fn verify_signed(&self, name: &str) -> bool {
        self.find(&self.signatures(), name).map(|s| s.has_signature).unwrap_or(false)
    }

    // ---- Stubs / properties ----

    /// Whether LTV is enabled (always false in the shipped subset).
    pub fn is_ltv_enabled(&self) -> bool {
        false
    }
    /// Whether the document is certified (always false in the subset).
    pub fn is_certified(&self) -> bool {
        false
    }

    /// Remove a signature by name.
    ///
    /// The field goes with it — this is the CLEAN removal, and it is a
    /// **declared divergence**. Measured, the canonical's one-argument
    /// form removes the field from the form while leaving the
    /// signature's `/ByteRange` and its 16 KB `/Contents` in the file,
    /// so its own signature-names reader then reports a name whose
    /// field no longer exists: it reads back its own orphan. There is
    /// no observable contract to be faithful to there, so this track
    /// removes both.
    ///
    /// Use [`remove_signature_with_field`](Self::remove_signature_with_field)
    /// with `false` to keep a blank signature field instead.
    ///
    /// The document is REWRITTEN, not appended to, so the signature's
    /// bytes do not survive. Refused on a document whose objects live
    /// inside object streams, where a rewrite cannot see the whole
    /// graph. Applied when the document is saved.
    pub fn remove_signature(&mut self, name: &str) {
        self.stage(SignatureEdit::Remove { name: name.to_string(), remove_field: true });
    }

    /// Remove a signature by name, removing its field when
    /// `remove_field` is true and leaving a BLANK signature field when
    /// it is false.
    ///
    /// This member was first published as `remove_signature_keep_field`,
    /// a name that contradicted its own parameter: at
    /// `remove_field = true` a member named "keep field" removed the
    /// field. The flag is named for removing, so the member is now too.
    pub fn remove_signature_with_field(&mut self, name: &str, remove_field: bool) {
        self.stage(SignatureEdit::Remove { name: name.to_string(), remove_field });
    }

    /// Remove a signature by [`SignatureName`].
    ///
    /// As [`remove_signature`](Self::remove_signature), including its
    /// divergence.
    pub fn remove_signature_by(&mut self, name: &SignatureName) {
        self.stage(SignatureEdit::Remove { name: name.name.clone(), remove_field: true });
    }

    /// Remove a signature by [`SignatureName`], removing its field
    /// when `remove_field` is true.
    ///
    /// Renamed from `remove_signature_by_keep_field` for the reason in
    /// [`remove_signature_with_field`](Self::remove_signature_with_field).
    pub fn remove_signature_by_with_field(
        &mut self,
        name: &SignatureName,
        remove_field: bool,
    ) {
        self.stage(SignatureEdit::Remove { name: name.name.clone(), remove_field });
    }

    /// Remove all signatures, fields and all.
    ///
    /// Measured on a one-signature document this is byte-identical to
    /// removing the only signature with its field. NOTHING MORE WAS
    /// MEASURED: no multiply-signed input could be produced, so what
    /// happens to a second signature's byte range is not claimed here
    /// — and since the document is rewritten, the honest expectation
    /// is that any signature that remained would be invalidated.
    pub fn remove_signatures(&mut self) {
        self.stage(SignatureEdit::RemoveAll);
    }

    /// Remove usage rights — `/Perms` `/UR3` (§12.8.2.3).
    ///
    /// NOT A SIGNATURE REMOVAL: a signature in the document survives,
    /// which is what was measured.
    ///
    /// **This part was not measured against a document that HAS usage
    /// rights.** Producing one requires Reader-enabling, which the
    /// oracle cannot do, so the behaviour is implemented from the
    /// specification and tested against a hand-authored fixture.
    /// [`contains_usage_rights`](Self::contains_usage_rights) answers
    /// honestly now, which is what makes this observable at all — it
    /// used to return a constant `false`.
    pub fn remove_usage_rights(&mut self) {
        self.stage(SignatureEdit::RemoveUsageRights);
    }

    /// Apply an edit immediately, so that every reader on this facade
    /// sees the result rather than only the saved file.
    fn stage(&mut self, edit: SignatureEdit) {
        let Some(bytes) = self.current_bytes() else {
            self.last_error = Some("no document bound".to_string());
            return;
        };
        use crate::internal::signature_remove as sr;
        let result = match edit {
            SignatureEdit::Remove { name, remove_field } => {
                sr::remove(&bytes, &name, sr::Keep { field: !remove_field })
            }
            SignatureEdit::RemoveAll => sr::remove_all(&bytes),
            SignatureEdit::RemoveUsageRights => sr::remove_usage_rights(&bytes),
        };
        match result {
            Ok(updated) => self.signed_bytes = Some(updated),
            Err(e) => self.last_error = Some(e.to_string()),
        }
    }

    /// Embed a signature, or record WHY it could not be — never neither.
    /// A failure is held and returned by the save, which then writes
    /// nothing, the same way a refused removal is: silently saving the
    /// UNSIGNED document would answer a sign call with no signature.
    fn apply_signature(&mut self, bytes: &[u8], params: &SignParams) {
        match document_sign::sign(bytes, params) {
            Ok(signed) => self.signed_bytes = Some(signed),
            Err(e) => self.last_error = Some(e.to_string()),
        }
    }

    /// Set the signing certificate (PFX path + password) for
    /// [`sign_on_page_with_certificate`](Self::sign_on_page_with_certificate).
    /// A signature object's own certificate is not replaced by this, and
    /// an object without one is not completed by it — as on the
    /// canonical. The file is read here; a problem with it is reported
    /// when signing.
    pub fn set_certificate(&mut self, pfx_path: impl Into<String>, password: impl Into<String>) {
        self.certificate = Some(Credential::from_file(&pfx_path.into(), &password.into()));
    }

    /// The signature appearance image path.
    pub fn signature_appearance(&self) -> &str {
        &self.signature_appearance
    }
    /// Set the signature appearance image path.
    ///
    /// Carried, not drawn: a signature's appearance here is its text
    /// (see [`Signature`]), with no image.
    pub fn set_signature_appearance(&mut self, value: impl Into<String>) {
        self.signature_appearance = value.into();
    }

    /// The staged input file path.
    ///
    /// Carried, not read: the facade signs the document
    /// [`bind_pdf`](crate::IFacade::bind_pdf) opened, so this names a
    /// second input nothing consults.
    /// [`output_file`](PdfFileSignature::output_file) beside it *is*
    /// read — the no-arg `Save` writes there.
    pub fn input_file(&self) -> &str {
        &self.input_file
    }
    /// Set the input file path.
    pub fn set_input_file(&mut self, value: impl Into<String>) {
        self.input_file = value.into();
    }

    /// The staged output file path.
    pub fn output_file(&self) -> &str {
        &self.output_file
    }
    /// Set the output file path.
    pub fn set_output_file(&mut self, value: impl Into<String>) {
        self.output_file = value.into();
    }

    // ---- Save ----

    /// Save the (signed) document to `path`. Mirrors `Save(String)`.
    pub fn save_to_file(&self, path: impl AsRef<Path>) -> Result<(), Error> {
        if let Some(e) = &self.last_error {
            return Err(Error::InvalidPdf(e.clone()));
        }
        let bytes = self.current_bytes().ok_or_else(|| Error::InvalidPdf("no document bound".into()))?;
        std::fs::write(path.as_ref(), bytes)?;
        Ok(())
    }

    /// Save the (signed) document to a byte sink. Mirrors `Save(Stream)`.
    pub fn save_to_writer(&self, mut writer: impl std::io::Write) -> Result<(), Error> {
        if let Some(e) = &self.last_error {
            return Err(Error::InvalidPdf(e.clone()));
        }
        let bytes = self.current_bytes().ok_or_else(|| Error::InvalidPdf("no document bound".into()))?;
        writer.write_all(&bytes)?;
        Ok(())
    }

    /// Save the (signed) document to the staged output file. Mirrors the
    /// no-arg `Save()`.
    pub fn save(&self) -> Result<(), Error> {
        if let Some(e) = &self.last_error {
            return Err(Error::InvalidPdf(e.clone()));
        }
        if self.output_file.is_empty() {
            return Err(Error::InvalidPdf("no output file set".into()));
        }
        self.save_to_file(&self.output_file)
    }
}

impl_facade!(PdfFileSignature);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::public::pkcs7::PKCS7;

    fn hello_world_pdf() -> String {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/text_extractor/hello_world.pdf")
            .to_string_lossy()
            .into_owned()
    }

    fn tmp(name: &str) -> String {
        std::env::temp_dir().join(format!("aspose_rust_sig_{name}.pdf")).to_string_lossy().into_owned()
    }

    /// A signature with the PKCS#12 corpus's default certificate.
    fn pkcs7() -> PKCS7 {
        let pfx = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pkcs12/default_aes.p12");
        PKCS7::with_certificate(pfx.to_string_lossy(), "pass123")
    }

    #[test]
    fn enumerations_empty_on_unsigned_doc() {
        let sig = PdfFileSignature::with_document(Document::open(hello_world_pdf()).unwrap());
        assert!(!sig.contains_signature());
        assert!(!sig.is_contain_signature());
        assert!(!sig.contains_usage_rights());
        assert_eq!(sig.get_total_revision(), 0);
        assert!(sig.get_sign_names(false).is_empty());
        assert!(sig.get_signature_names(false).is_empty());
        assert!(sig.get_blank_sign_names().is_empty());
    }

    #[test]
    fn read_accessors_return_defaults() {
        let sig = PdfFileSignature::with_document(Document::open(hello_world_pdf()).unwrap());
        assert!(!sig.verify_signature("Sig1"));
        assert!(!sig.verify_signed("Sig1"));
        assert_eq!(sig.get_signer_name("Sig1"), "");
        assert_eq!(sig.get_reason("Sig1"), "");
        assert_eq!(sig.get_revision("Sig1"), 0);
        assert!(!sig.covers_whole_document("Sig1"));
        assert_eq!(sig.get_access_permissions(), DocMDPAccessPermissions::NoChanges);
        assert!(!sig.is_ltv_enabled());
        assert!(!sig.is_certified());
    }

    #[test]
    fn sign_adds_readable_signature() {
        let out = tmp("readable");
        {
            let mut sig = PdfFileSignature::with_document_and_output(
                Document::open(hello_world_pdf()).unwrap(),
                out.clone(),
            );
            sig.sign_on_page(1, "I approve this document", "signer@example.com", "Prague", false, &Rectangle::new(0.0, 0.0, 0.0, 0.0, true), &pkcs7());
            sig.save().unwrap();
        }
        let reader = PdfFileSignature::with_document(Document::open(&out).unwrap());
        assert!(reader.contains_signature());
        assert_eq!(reader.get_total_revision(), 1);
        let names = reader.get_sign_names(false);
        assert_eq!(names, vec!["Signature1".to_string()]);
        assert!(reader.get_blank_sign_names().is_empty());
        // No /Name is written, as on the canonical, whose reader then
        // answers "" — measured.
        assert_eq!(reader.get_signer_name("Signature1"), "");
        assert_eq!(reader.get_reason("Signature1"), "I approve this document");
        assert_eq!(reader.get_contact_info("Signature1"), "signer@example.com");
        assert_eq!(reader.get_location("Signature1"), "Prague");
        assert!(reader.covers_whole_document("Signature1"));
        assert!(reader.verify_signature("Signature1"));
        let sn = reader.get_signature_names(false);
        assert_eq!(sn.len(), 1);
        assert!(sn[0].has_signature());
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn byte_range_and_contents_well_formed() {
        let out = tmp("byterange");
        {
            let mut sig = PdfFileSignature::with_document_and_output(
                Document::open(hello_world_pdf()).unwrap(),
                out.clone(),
            );
            sig.sign_on_page(1, "", "", "", false, &Rectangle::new(0.0, 0.0, 0.0, 0.0, true), &pkcs7());
            sig.save().unwrap();
        }
        let bytes = std::fs::read(&out).unwrap();
        let s = String::from_utf8_lossy(&bytes);
        let br_at = s.find("/ByteRange [").unwrap() + "/ByteRange [".len();
        let br: Vec<usize> = s[br_at..].split(']').next().unwrap().split_whitespace().map(|x| x.parse().unwrap()).collect();
        assert_eq!(br.len(), 4);
        assert_eq!(br[0], 0);
        assert_eq!(bytes[br[1]], b'<');
        assert_eq!(bytes[br[2] - 1], b'>');
        assert_eq!(br[2] + br[3], bytes.len());
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn openssl_verifies_embedded_pkcs7() {
        use std::process::Command;
        if Command::new("sh").arg("-c").arg("command -v openssl").output().map(|o| !o.status.success()).unwrap_or(true) {
            return;
        }
        let out = tmp("openssl");
        {
            let mut sig = PdfFileSignature::with_document_and_output(
                Document::open(hello_world_pdf()).unwrap(),
                out.clone(),
            );
            // Detached: openssl is handed the covered bytes as the content.
            let pfx = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pkcs12/default_aes.p12");
            let detached = crate::public::pkcs7_detached::PKCS7Detached::with_certificate(pfx.to_string_lossy(), "pass123");
            sig.sign_on_page(1, "openssl-verify", "x@y.z", "Earth", false, &Rectangle::new(0.0, 0.0, 0.0, 0.0, true), &detached);
            sig.save().unwrap();
        }
        let bytes = std::fs::read(&out).unwrap();
        let s = String::from_utf8_lossy(&bytes);
        let br_at = s.find("/ByteRange [").unwrap() + "/ByteRange [".len();
        let br: Vec<usize> = s[br_at..].split(']').next().unwrap().split_whitespace().map(|x| x.parse().unwrap()).collect();

        let mut content = Vec::new();
        content.extend_from_slice(&bytes[..br[1]]);
        content.extend_from_slice(&bytes[br[2]..]);
        // Extract the /Contents hex → DER.
        let lt = s.find("/Contents <").unwrap() + "/Contents <".len();
        let gt = s[lt..].find('>').unwrap() + lt;
        let hexs: String = s[lt..gt].chars().collect();
        let der: Vec<u8> = (0..hexs.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hexs[i..i + 2], 16).unwrap())
            .collect();
        // Trim trailing zero padding back to the DER length.
        let der_len = 2 + der_total_len(&der);
        let der = &der[..der_len.min(der.len())];

        let dir = std::env::temp_dir();
        let cpath = dir.join("aspose_sig_content.bin");
        let dpath = dir.join("aspose_sig.der");
        std::fs::write(&cpath, &content).unwrap();
        std::fs::write(&dpath, der).unwrap();
        let cmd = format!(
            "openssl smime -verify -inform DER -in '{}' -content '{}' -noverify -out /dev/null 2>/dev/null",
            dpath.display(), cpath.display()
        );
        let ok = Command::new("sh").arg("-c").arg(&cmd).status().unwrap().success();
        let _ = std::fs::remove_file(&cpath);
        let _ = std::fs::remove_file(&dpath);
        let _ = std::fs::remove_file(&out);
        assert!(ok, "openssl failed to verify the embedded PKCS#7");
    }

    // Compute the total DER length of a top-level SEQUENCE (tag + len header + content).
    fn der_total_len(der: &[u8]) -> usize {
        if der.len() < 2 || der[0] != 0x30 {
            return der.len();
        }
        let l0 = der[1];
        if l0 < 0x80 {
            l0 as usize
        } else {
            let nb = (l0 & 0x7f) as usize;
            let mut len = 0usize;
            for i in 0..nb {
                len = (len << 8) | der[2 + i] as usize;
            }
            len + nb
        }
    }
}
