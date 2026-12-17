//! Two-phase PDF digital signing + signature read-back. Builds a
//! signature field + `/Sig` dictionary into the document, computes the
//! `/ByteRange` digest, and embeds the signature in `/Contents` — in the
//! encoding the signature object's [`SignatureKind`] names, with the
//! caller's own key and certificate. Backs the `PdfFileSignature` facade.
//!
//! The embedding half is anchored by `Feedstock/PDF/Spec/signature_embed.yaml`
//! (merged with its Rust overlay); the CMS blob it embeds is
//! `pkcs7_sign`'s, and verification is `pkcs7_verify`'s.

use std::collections::HashMap;

use super::pkcs7_verify::Verdict;
use super::document_encrypt::emit_obj;
use super::objects::Value;
use super::pkcs12::{self, Identity};
use super::{signature_appearance, text_string};
use super::{pages_tree, pkcs7_sign, pkcs7_verify, rsa, trailer, xref};

/// The smallest `/Contents` placeholder this signer writes, in bytes.
/// A caller may ask for more; asking for less cannot shrink it below
/// what this signer's own PKCS#7 output needs.
const MIN_SIGNATURE_BYTES: usize = 8192;
/// SHA-1 (1.3.14.3.2.26), for the adbe.x509.rsa_sha1 DigestInfo.
const OID_SHA1: [u8; 5] = [0x2b, 0x0e, 0x03, 0x02, 0x1a];

/// Which encoding a signature object asks for — `signature_embed.yaml`
/// traps 9 and 10.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SignatureKind {
    /// `adbe.pkcs7.sha1`: CMS whose content is SHA-1 of the range.
    Pkcs7Sha1,
    /// `adbe.pkcs7.detached`: CMS without content, over SHA-256.
    Pkcs7Detached,
    /// `adbe.x509.rsa_sha1`: a bare PKCS#1 signature plus `/Cert`.
    Pkcs1Sha1,
}

impl SignatureKind {
    fn sub_filter(self) -> &'static str {
        match self {
            SignatureKind::Pkcs7Sha1 => "adbe.pkcs7.sha1",
            SignatureKind::Pkcs7Detached => "adbe.pkcs7.detached",
            SignatureKind::Pkcs1Sha1 => "adbe.x509.rsa_sha1",
        }
    }
}

/// A PFX file's bytes — or why they could not be read — and its
/// password, as a signature object or the facade holds them until
/// signing. The file is read when the credential is made, as the
/// canonical reads it; `pkcs12::read` runs at signing time, which is
/// where the canonical refuses a wrong password.
#[derive(Clone, PartialEq)]
pub(crate) struct Credential {
    pfx: Result<Vec<u8>, String>,
    password: String,
}

impl std::fmt::Debug for Credential {
    /// Neither the key file nor its password is printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Credential { .. }")
    }
}

impl Credential {
    pub(crate) fn from_file(path: &str, password: &str) -> Self {
        let pfx = std::fs::read(path).map_err(|e| format!("the certificate file {path} cannot be read: {e}"));
        Credential { pfx, password: password.to_string() }
    }

    /// The signing identity the PFX holds, or why it gives none.
    pub(crate) fn identity(&self) -> Result<Identity, SignError> {
        let bytes = self.pfx.as_ref().map_err(|why| SignError::Certificate(why.clone()))?;
        super::pkcs12::read(bytes, &self.password).map_err(|r| SignError::Certificate(r.to_string()))
    }
}

/// Signing request.
pub(crate) struct SignParams {
    /// Which field is signed — see [`SignTarget`].
    pub target: SignTarget,
    /// The SubFilter and encoding.
    pub kind: SignatureKind,
    /// The caller's key and certificate. Never optional: with no
    /// certificate there is no `SignParams` (trap 11).
    pub identity: Identity,
    pub reason: String,
    pub contact: String,
    pub location: String,
    /// `/M`, the time of signing (§12.8.1 Table 252), already in PDF
    /// date form. `None` writes no `/M` at all rather than a date the
    /// caller never gave.
    pub date: Option<String>,
    /// How many bytes the `/Contents` placeholder must hold. Taken as a
    /// minimum — see `MIN_SIGNATURE_BYTES`.
    pub signature_bytes: usize,
    /// What the field's appearance shows (`signature_appearance`).
    pub appearance: signature_appearance::Options,
    /// The date as the appearance shows it; `None` with no date.
    pub shown_date: Option<String>,
}

impl SignParams {
    /// The placeholder width in hex characters: two per byte.
    fn contents_hex_len(&self) -> usize {
        self.signature_bytes.max(MIN_SIGNATURE_BYTES) * 2
    }
}

/// A signature recovered from a signed document.
#[derive(Clone)]
pub(crate) struct SigInfo {
    pub name: String,
    pub signer_name: String,
    pub reason: String,
    pub location: String,
    pub contact: String,
    pub has_signature: bool,
    pub covers_whole: bool,
    /// `/ByteRange` as written, when it is four integers.
    pub byte_range: Option<[i64; 4]>,
    /// `/Contents`, decoded — the signature blob and its zero padding.
    pub contents: Vec<u8>,
    /// `/SubFilter`, which decides how `contents` is read.
    pub sub_filter: Vec<u8>,
    /// `/Cert` — the signer's certificate DER for adbe.x509.rsa_sha1; the
    /// first element when it is an array (§12.8.3.2).
    pub cert: Vec<u8>,
}

/// Which field a signature goes into — `signature_embed.yaml` traps 7
/// and 8. The two are different calls on the canonical, measured: a
/// NAME selects a field already in the document; creating a field takes
/// a page and a rectangle.
#[derive(Debug, Clone)]
pub(crate) enum SignTarget {
    /// An existing, EMPTY signature field, by fully qualified name. It is
    /// signed in place: same field, same page, same rectangle.
    Existing(String),
    /// A new field `Signature<k>`, smallest `k` not already a field name,
    /// on 1-based `page`. `rect` is `None` for an invisible signature,
    /// whose widget is `[0 0 0 0]` on that page.
    Create { page: usize, rect: Option<[f64; 4]> },
}

/// Why a document was not signed. Nothing is written in any case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SignError {
    /// New objects would have to be encrypted with the document's key;
    /// this signer would write them in the clear.
    Encrypted,
    /// No field of that fully qualified name.
    FieldNotFound(String),
    /// A field of that name exists but is not a signature field.
    NotASignatureField(String),
    /// The signature field is already signed.
    AlreadySigned(String),
    /// The name is a field with child fields — a node of the hierarchy,
    /// not a field with a value of its own.
    HasChildFields(String),
    /// `page` is not in `1..=count`.
    PageOutOfRange { page: usize, count: usize },
    /// No certificate was given — the signature object carries no PFX,
    /// or the page call was made before `set_certificate`.
    NoCertificate,
    /// The certificate could not be used: the PFX file is unreadable or
    /// refused, or its key cannot sign.
    Certificate(String),
    /// The appearance options cannot be drawn — a font family with no
    /// font.
    Appearance(String),
    /// The document could not be read, or the signature did not fit.
    Embed,
}

impl std::fmt::Display for SignError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SignError::Encrypted => write!(
                f,
                "cannot sign: the document is encrypted, and this signer would write its new objects in the clear"
            ),
            SignError::FieldNotFound(n) => write!(f, "cannot sign: form field not found: {n}"),
            SignError::NotASignatureField(n) => write!(f, "cannot sign: field {n} is not a signature field"),
            SignError::AlreadySigned(n) => write!(f, "cannot sign: signature field {n} is not empty"),
            SignError::HasChildFields(n) => {
                write!(f, "cannot sign: field {n} has child fields; sign one of them by its full name")
            }
            SignError::PageOutOfRange { page, count } => {
                write!(f, "cannot sign: page {page} is not in the range [1..{count}]")
            }
            SignError::NoCertificate => write!(f, "cannot sign: no certificate was provided"),
            SignError::Certificate(why) => write!(f, "cannot sign: {why}"),
            SignError::Appearance(why) => write!(f, "cannot sign: the appearance cannot be drawn: {why}"),
            SignError::Embed => write!(f, "cannot sign: the signature could not be embedded"),
        }
    }
}

/// A field of the document's form, wherever the form puts it.
#[derive(Debug, Clone)]
pub(crate) struct FieldNode {
    pub id: u32,
    /// Fully qualified: the partial names of its ancestors and its own,
    /// joined by `.` (§12.7.3.2).
    pub name: String,
    /// `/FT`, inherited from the nearest ancestor that has one (§12.7.3.1
    /// Table 220).
    pub ft: Option<Vec<u8>>,
    /// The field whose `/Kids` lists this one; `None` for a top-level
    /// field, which `/Fields` lists.
    pub parent: Option<u32>,
    /// No child FIELDS — children without `/T` are its widgets.
    pub terminal: bool,
}

/// Every field of the form under `root`'s `/AcroForm` — `signature_embed`
/// trap 13. `/AcroForm` and `/Fields` may each be direct or indirect, and
/// a field may sit under another's `/Kids` and inherit its `/FT`. Nodes
/// without `/T` are widgets, not fields. A cycle or a depth past 32 stops
/// the walk rather than looping.
pub(crate) fn form_fields(objs: &HashMap<u32, Value>, root: u32) -> Vec<FieldNode> {
    let resolve = |v: Value| -> Option<Value> {
        match v {
            Value::Ref { id, .. } => objs.get(&id).cloned(),
            other => Some(other),
        }
    };
    let top = objs
        .get(&root)
        .and_then(|c| dict_get(c, b"AcroForm"))
        .and_then(resolve)
        .and_then(|f| dict_get(&f, b"Fields"))
        .and_then(resolve);
    let Some(Value::Array(top)) = top else { return Vec::new() };

    struct Walk<'a> {
        objs: &'a HashMap<u32, Value>,
        seen: std::collections::HashSet<u32>,
        out: Vec<FieldNode>,
    }
    impl Walk<'_> {
        fn items(&mut self, items: &[Value], prefix: &str, ft: Option<Vec<u8>>, parent: Option<u32>, depth: usize) {
            if depth > 32 {
                return;
            }
            for item in items {
                let Value::Ref { id, .. } = item else { continue };
                let Some(node) = self.objs.get(id) else { continue };
                let Some(Value::String(t)) = dict_get(node, b"T") else { continue };
                if !self.seen.insert(*id) {
                    continue;
                }
                let partial = String::from_utf8_lossy(&t).into_owned();
                let name = if prefix.is_empty() { partial } else { format!("{prefix}.{partial}") };
                let own_ft = match dict_get(node, b"FT") {
                    Some(Value::Name(n)) => Some(n),
                    _ => ft.clone(),
                };
                let kids = match dict_get(node, b"Kids") {
                    Some(Value::Array(k)) => k,
                    _ => Vec::new(),
                };
                let terminal = !kids.iter().any(|k| match k {
                    Value::Ref { id, .. } => self.objs.get(id).is_some_and(|n| dict_get(n, b"T").is_some()),
                    _ => false,
                });
                self.out.push(FieldNode { id: *id, name: name.clone(), ft: own_ft.clone(), parent, terminal });
                self.items(&kids, &name, own_ft, Some(*id), depth + 1);
            }
        }
    }
    let mut w = Walk { objs, seen: std::collections::HashSet::new(), out: Vec::new() };
    w.items(&top, "", None, None, 0);
    w.out
}

fn pdf_string(s: &str) -> Value {
    Value::String(s.as_bytes().to_vec())
}

/// Sign `bytes`, returning the signed PDF.
pub(crate) fn sign(bytes: &[u8], p: &SignParams) -> Result<Vec<u8>, SignError> {
    sign_inner(bytes, p)?.ok_or(SignError::Embed)
}

fn sign_inner(bytes: &[u8], p: &SignParams) -> Result<Option<Vec<u8>>, SignError> {
    let Ok(table) = xref::parse(bytes) else { return Ok(None) };
    let Ok(tr) = trailer::parse(bytes) else { return Ok(None) };
    // Objects written into an encrypted document would have to be
    // encrypted with its key; this writes them in the clear.
    if tr.encrypt_id != 0 {
        return Err(SignError::Encrypted);
    }
    let objs = super::page_structure::objects_by_id(bytes);
    let Ok(tree) = pages_tree::parse(bytes) else { return Ok(None) };

    // -- which field: an existing one by name, or a new one on a page --
    let nodes = form_fields(&objs, tr.root_id);
    let placement = match &p.target {
        SignTarget::Existing(name) => {
            let Some(FieldNode { id, ft, terminal, .. }) = nodes.iter().find(|n| &n.name == name) else {
                return Err(SignError::FieldNotFound(name.clone()));
            };
            if ft.as_deref() != Some(b"Sig".as_slice()) {
                return Err(SignError::NotASignatureField(name.clone()));
            }
            // Its children are the fields; its /V would sign none of them.
            if !terminal {
                return Err(SignError::HasChildFields(name.clone()));
            }
            if objs.get(id).and_then(|f| dict_get(f, b"V")).is_some_and(|v| !matches!(v, Value::Null)) {
                return Err(SignError::AlreadySigned(name.clone()));
            }
            Placement::Existing(*id)
        }
        SignTarget::Create { page, rect } => {
            let count = tree.leaves.len();
            if *page == 0 || *page > count {
                return Err(SignError::PageOutOfRange { page: *page, count });
            }
            let taken: std::collections::HashSet<&str> = nodes.iter().map(|n| n.name.as_str()).collect();
            let name = (1..).map(|k| format!("Signature{k}")).find(|n| !taken.contains(n.as_str())).unwrap();
            Placement::Create { page_id: tree.leaves[*page - 1].id, rect: *rect, name }
        }
    };
    Ok(embed(bytes, p, table, tr, objs, placement))
}

/// Where [`embed`] puts the signature, once the target is resolved.
enum Placement {
    Existing(u32),
    Create { page_id: u32, rect: Option<[f64; 4]>, name: String },
}

fn embed(
    bytes: &[u8],
    p: &SignParams,
    table: xref::Table,
    tr: trailer::Trailer,
    objs: HashMap<u32, Value>,
    placement: Placement,
) -> Option<Vec<u8>> {
    // ---- Phase 1: APPEND one revision; never touch a byte already written ----
    //
    // A rewrite would move every byte of an earlier signature's range and
    // void it. Measured on the canonical: a signature is an incremental revision.
    // The input stays a byte prefix of the output, an earlier signature
    // keeps its range and keeps verifying, the new range covers the whole
    // file. The canonical appends even for a first signature, and so does
    // this — one path, and nothing previously written is ever rewritten.
    let root_id = tr.root_id;

    let gen_of: std::collections::HashMap<u32, u16> = table
        .entries
        .iter()
        .filter_map(|e| match *e {
            xref::Entry::InUse { id, gen, .. } => Some((id, gen)),
            _ => None,
        })
        .collect();

    // New objects take ids from /Size, which counts every id the file has
    // ever used — not from the highest LIVE one, which could reuse a freed
    // number an earlier revision still describes.
    let base = (tr.size.max(0) as u32).max(objs.keys().max().map(|m| m + 1).unwrap_or(1));
    // An existing field keeps its own id; only a created one takes a new one.
    let (sig_field_id, sig_value_id) = match &placement {
        Placement::Existing(id) => (*id, base),
        Placement::Create { .. } => (base, base + 1),
    };
    let field_ref = Value::Ref { id: sig_field_id, gen: 0 };
    let creating = matches!(placement, Placement::Create { .. });
    // The widget's normal appearance (signature_appearance trap 1), the
    // last object of the revision.
    let appearance_id = sig_value_id + 1;
    let appearance_entry =
        Value::Dict(vec![(b"N".to_vec(), Value::Ref { id: appearance_id, gen: 0 })]);
    let appearance_for = |width: f64, height: f64| -> Value {
        let format = p.appearance.subject_format.as_deref();
        let signer = signature_appearance::subject_display(&pkcs12::subject_attributes(&p.identity.certificate), format);
        let lines = signature_appearance::lines(
            &p.appearance,
            &signer,
            p.shown_date.as_deref(),
            &p.reason,
            &p.location,
            &p.contact,
        );
        signature_appearance::build(&p.appearance, width, height, &lines)
    };

    // The objects this revision writes, by id.
    let mut written: Vec<(u32, u16, Value)> = Vec::new();
    let resolve = |v: &Value| -> Option<(Option<u32>, Value)> {
        match v {
            Value::Ref { id, .. } => objs.get(id).cloned().map(|o| (Some(*id), o)),
            other => Some((None, other.clone())),
        }
    };

    // -- the form: ADD the field, never replace /AcroForm (anchor trap 6) --
    let Value::Dict(mut catalog) = objs.get(&root_id)?.clone() else { return None };
    let mut catalog_changed = false;
    match catalog.iter().find(|(k, _)| k.as_slice() == b"AcroForm").map(|(_, v)| v.clone()) {
        Some(form_value) => {
            let (form_id, form) = resolve(&form_value)?;
            let Value::Dict(mut form) = form else { return None };
            // /Fields may itself be its own object.
            match form.iter().find(|(k, _)| k.as_slice() == b"Fields").map(|(_, v)| v.clone()) {
                Some(Value::Ref { id: fid, .. }) if creating => {
                    let Some(Value::Array(mut fields)) = objs.get(&fid).cloned() else { return None };
                    fields.push(field_ref.clone());
                    written.push((fid, *gen_of.get(&fid).unwrap_or(&0), Value::Array(fields)));
                }
                Some(Value::Array(mut fields)) if creating => {
                    fields.push(field_ref.clone());
                    set_entry(&mut form, b"Fields", Value::Array(fields));
                }
                Some(_) => {}
                None => set_entry(&mut form, b"Fields", Value::Array(vec![field_ref.clone()])),
            }
            // Signatures exist, append only — without losing other bits.
            let flags = match form.iter().find(|(k, _)| k.as_slice() == b"SigFlags").map(|(_, v)| v.clone()) {
                Some(Value::Integer(n)) => n | 3,
                _ => 3,
            };
            set_entry(&mut form, b"SigFlags", Value::Integer(flags));
            match form_id {
                Some(id) => written.push((id, *gen_of.get(&id).unwrap_or(&0), Value::Dict(form))),
                None => {
                    set_entry(&mut catalog, b"AcroForm", Value::Dict(form));
                    catalog_changed = true;
                }
            }
        }
        None => {
            set_entry(
                &mut catalog,
                b"AcroForm",
                Value::Dict(vec![
                    (b"Fields".to_vec(), Value::Array(vec![field_ref.clone()])),
                    (b"SigFlags".to_vec(), Value::Integer(3)),
                ]),
            );
            catalog_changed = true;
        }
    }
    if catalog_changed {
        written.push((root_id, *gen_of.get(&root_id).unwrap_or(&0), Value::Dict(catalog)));
    }

    match placement {
        // -- an existing field: it gains /V where it stands --
        Placement::Existing(id) => {
            let Some(Value::Dict(mut field)) = objs.get(&id).cloned() else { return None };
            set_entry(&mut field, b"V", Value::Ref { id: sig_value_id, gen: 0 });
            // A merged field and widget is drawn at its own rectangle.
            let rect = field
                .iter()
                .find(|(k, _)| k.as_slice() == b"Rect")
                .and_then(|(_, v)| resolve(v))
                .and_then(|(_, v)| match v {
                    Value::Array(a) => {
                        let n: Vec<f64> = a
                            .iter()
                            .filter_map(|x| match x {
                                Value::Integer(i) => Some(*i as f64),
                                Value::Real(r) => Some(*r),
                                _ => None,
                            })
                            .collect();
                        (n.len() == 4).then(|| [n[0], n[1], n[2], n[3]])
                    }
                    _ => None,
                });
            if let Some(r) = rect {
                set_entry(&mut field, b"AP", appearance_entry.clone());
                written.push((appearance_id, 0, appearance_for((r[2] - r[0]).abs(), (r[3] - r[1]).abs())));
            }
            written.push((id, *gen_of.get(&id).unwrap_or(&0), Value::Dict(field)));
        }
        Placement::Create { page_id, rect, name } => {
            // -- the page: the widget joins its /Annots --
            let Value::Dict(mut page) = objs.get(&page_id)?.clone() else { return None };
            match page.iter().find(|(k, _)| k.as_slice() == b"Annots").map(|(_, v)| v.clone()) {
                Some(Value::Ref { id: aid, .. }) => {
                    let Some(Value::Array(mut annots)) = objs.get(&aid).cloned() else { return None };
                    annots.push(field_ref.clone());
                    written.push((aid, *gen_of.get(&aid).unwrap_or(&0), Value::Array(annots)));
                }
                Some(Value::Array(mut annots)) => {
                    annots.push(field_ref.clone());
                    set_entry(&mut page, b"Annots", Value::Array(annots));
                    written.push((page_id, *gen_of.get(&page_id).unwrap_or(&0), Value::Dict(page)));
                }
                _ => {
                    set_entry(&mut page, b"Annots", Value::Array(vec![field_ref.clone()]));
                    written.push((page_id, *gen_of.get(&page_id).unwrap_or(&0), Value::Dict(page)));
                }
            }
            // -- the signature field (widget annotation); Print flag, as
            // measured; an invisible signature's widget is [0 0 0 0] --
            let r = rect.unwrap_or([0.0; 4]);
            let sig_field = Value::Dict(vec![
                (b"Type".to_vec(), Value::Name(b"Annot".to_vec())),
                (b"Subtype".to_vec(), Value::Name(b"Widget".to_vec())),
                (b"FT".to_vec(), Value::Name(b"Sig".to_vec())),
                (b"T".to_vec(), pdf_string(&name)),
                (b"V".to_vec(), Value::Ref { id: sig_value_id, gen: 0 }),
                (b"Rect".to_vec(), Value::Array(r.iter().map(|v| Value::Real(*v)).collect())),
                (b"F".to_vec(), Value::Integer(4)),
                (b"P".to_vec(), Value::Ref { id: page_id, gen: 0 }),
                (b"AP".to_vec(), appearance_entry.clone()),
            ]);
            written.push((sig_field_id, 0, sig_field));
            written.push((appearance_id, 0, appearance_for((r[2] - r[0]).abs(), (r[3] - r[1]).abs())));
        }
    }

    // -- assemble: the original, byte for byte, then the new revision --
    let mut out: Vec<u8> = bytes.to_vec();
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    let size = appearance_id + 1;
    let mut offsets: Vec<Option<usize>> = vec![None; size.max(base + 1) as usize];
    let mut gens: Vec<u16> = vec![0; offsets.len()];
    for (id, gen, v) in &written {
        emit_obj(&mut out, *id, *gen, v, &mut offsets);
        gens[*id as usize] = *gen;
    }
    let sig_at = out.len();
    offsets[sig_value_id as usize] = Some(sig_at);
    out.extend_from_slice(build_sig_object(sig_value_id, p).as_bytes());
    let sig_end = out.len();
    let contents_hex_len = p.contents_hex_len();

    // A cross-reference SECTION for the objects this revision wrote: one
    // subsection per contiguous run, 20-byte entries, /Prev to the last.
    let xref_at = out.len();
    out.extend_from_slice(b"xref\n");
    let ids: Vec<u32> = (0..offsets.len() as u32).filter(|i| offsets[*i as usize].is_some()).collect();
    let mut k = 0;
    while k < ids.len() {
        let mut run = k;
        while run + 1 < ids.len() && ids[run + 1] == ids[run] + 1 {
            run += 1;
        }
        out.extend_from_slice(format!("{} {}\n", ids[k], run - k + 1).as_bytes());
        for id in &ids[k..=run] {
            let off = offsets[*id as usize].unwrap();
            out.extend_from_slice(format!("{off:010} {:05} n\r\n", gens[*id as usize]).as_bytes());
        }
        k = run + 1;
    }
    let prev = last_startxref(bytes)?;
    out.extend_from_slice(b"trailer\n<< /Size ");
    out.extend_from_slice(size.max(tr.size.max(0) as u32).to_string().as_bytes());
    out.extend_from_slice(format!(" /Root {root_id} 0 R").as_bytes());
    if tr.info_id != 0 {
        out.extend_from_slice(format!(" /Info {} 0 R", tr.info_id).as_bytes());
    }
    if let (Some(a), Some(b)) = (&tr.id_original, &tr.id_modified) {
        out.extend_from_slice(format!(" /ID [<{}> <{}>]", bytes_to_hex(a), bytes_to_hex(b)).as_bytes());
    }
    out.extend_from_slice(format!(" /Prev {prev} >>\nstartxref\n").as_bytes());
    out.extend_from_slice(xref_at.to_string().as_bytes());
    out.extend_from_slice(b"\n%%EOF\n");

    // ---- Phase 2: patch /ByteRange, digest, sign, patch /Contents ----
    //
    // THE PLACEHOLDERS ARE FOUND INSIDE THE SIGNATURE DICTIONARY, never
    // by searching the file (anchor trap 1): any earlier object may carry
    // a hex `/Contents <` — an annotation's text, an earlier signature —
    // and a file-wide search finds it first and writes the signature over
    // it. Searching from the offset this function itself recorded, within
    // that object, cannot collide.
    let lt = find_within(&out, b"/Contents <", sig_at, sig_end)? + b"/Contents ".len(); // '<'
    let a = lt;
    let b = lt + 1 + contents_hex_len + 1; // after the closing '>'
    let c = out.len() - b;

    // Patch the fixed-width /ByteRange placeholder.
    let br_at =
        find_within(&out, b"/ByteRange [0 ", sig_at, sig_end)? + b"/ByteRange [0 ".len();
    let real = format!("{a:010} {b:010} {c:010}");
    out[br_at..br_at + real.len()].copy_from_slice(real.as_bytes());

    // Digest over the signed ranges, sign, embed.
    let mut content = Vec::with_capacity(a + c);
    content.extend_from_slice(&out[..a]);
    content.extend_from_slice(&out[b..]);
    let der = signature_blob(&content, p)?;
    let mut sig_hex = bytes_to_hex(&der);
    // A blob too long for the placeholder cannot be written:
    // truncating it leaves a signature that looks well-formed and
    // fails to verify, which is worse than refusing to sign.
    if sig_hex.len() > contents_hex_len {
        return None;
    }
    while sig_hex.len() < contents_hex_len {
        sig_hex.push('0');
    }
    out[lt + 1..lt + 1 + contents_hex_len].copy_from_slice(sig_hex.as_bytes());

    Some(out)
}

/// The `/Contents` blob for `content`, in the encoding `p.kind` names,
/// signed with the caller's key. `None` when the key cannot sign or the
/// certificate cannot be read — never a blob that cannot verify.
fn signature_blob(content: &[u8], p: &SignParams) -> Option<Vec<u8>> {
    match p.kind {
        SignatureKind::Pkcs7Detached => pkcs7_sign::sign_detached(content, &p.identity),
        SignatureKind::Pkcs7Sha1 => pkcs7_sign::sign_sha1(content, &p.identity),
        // §12.8.3.2: the PKCS#1 signature in a DER OCTET STRING — not
        // the raw signature (trap 10).
        SignatureKind::Pkcs1Sha1 => {
            let info = pkcs7_sign::digest_info(&OID_SHA1, &super::digest::sha1(content));
            let sig = rsa::sign_digest_info(&p.identity.key, &info)?;
            Some(pkcs7_sign::octet_string(&sig))
        }
    }
}

/// The value of the LAST `startxref` — the cross-reference section the
/// new revision's `/Prev` must name.
fn last_startxref(bytes: &[u8]) -> Option<usize> {
    let key = b"startxref";
    let at = bytes.windows(key.len()).rposition(|w| w == key)? + key.len();
    let rest = &bytes[at..];
    let digits: String = rest
        .iter()
        .skip_while(|b| b.is_ascii_whitespace())
        .take_while(|b| b.is_ascii_digit())
        .map(|b| *b as char)
        .collect();
    digits.parse().ok()
}

/// The first `needle` at or after `from` and ending before `until` — the
/// signature dictionary's own span. Never the whole file: see the note
/// at the call sites.
fn find_within(haystack: &[u8], needle: &[u8], from: usize, until: usize) -> Option<usize> {
    let span = haystack.get(from..until.min(haystack.len()))?;
    span.windows(needle.len()).position(|w| w == needle).map(|i| i + from)
}

fn build_sig_object(id: u32, p: &SignParams) -> String {
    let zeros = "0".repeat(p.contents_hex_len());
    // §12.8.1 Table 252: /M is optional, so a signature with no date
    // given carries none — the alternative is stamping every signed
    // document with a time the caller never stated.
    let m = match &p.date {
        Some(date) => format!("/M {} ", literal(date.as_bytes())),
        None => String::new(),
    };
    // adbe.x509.rsa_sha1 carries the signer's certificate beside the
    // signature (§12.8.3.2); the CMS forms carry it inside the blob.
    let cert = match p.kind {
        SignatureKind::Pkcs1Sha1 => format!("/Cert <{}> ", bytes_to_hex(&p.identity.certificate)),
        _ => String::new(),
    };
    // No /Name: the canonical writes none, measured, and its signer-name
    // reader then answers "" — which is what ours answers too.
    let head = format!(
        "{id} 0 obj\n<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /{} {cert}",
        p.kind.sub_filter()
    );
    format!(
        "{head}/Reason {reason} /Location {location} \
         /ContactInfo {contact} {m}\
         /ByteRange [0 0000000000 0000000000 0000000000] \
         /Contents <{zeros}> >>\nendobj\n",
        reason = literal(&text_string::encode_compact(&p.reason)),
        location = literal(&text_string::encode_compact(&p.location)),
        contact = literal(&text_string::encode_compact(&p.contact)),
    )
}

/// A literal string (§7.3.4.2) holding `bytes`, in ASCII: the
/// delimiters escaped, every byte outside printable ASCII as an octal
/// escape.
fn literal(bytes: &[u8]) -> String {
    let mut out = String::from("(");
    for &b in bytes {
        match b {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(b as char);
            }
            0x20..=0x7E => out.push(b as char),
            _ => out.push_str(&format!("\\{b:03o}")),
        }
    }
    out.push(')');
    out
}

fn bytes_to_hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push_str(&format!("{x:02x}"));
    }
    s
}


fn set_entry(entries: &mut Vec<(Vec<u8>, Value)>, key: &[u8], value: Value) {
    if let Some(slot) = entries.iter_mut().find(|(k, _)| k.as_slice() == key) {
        slot.1 = value;
    } else {
        entries.push((key.to_vec(), value));
    }
}

// ---- Read-back -------------------------------------------------------

/// Read all signature fields back from a (possibly signed) document.
/// Whether the signature `info` read from `bytes` is valid —
/// `pkcs7_verify` over the bytes its `/ByteRange` names.
///
/// The range itself is checked first, because a valid CMS over a range
/// that skips arbitrary bytes proves nothing about those bytes: it must
/// start at 0, lie inside the file, and its one gap must be EXACTLY the
/// `/Contents` hex string, `<` to `>`. A range that does not reach the
/// end of the file is fine — that is a signature of an earlier revision,
/// and whether it covers the whole document is a separate question.
pub(crate) fn verify(bytes: &[u8], info: &SigInfo) -> Verdict {
    if !info.has_signature {
        return Verdict::CannotCheck("the field carries no signature".into());
    }
    let Some([a, b, c, d]) = info.byte_range else {
        return Verdict::CannotCheck("no /ByteRange of four integers".into());
    };
    let len = bytes.len() as i64;
    if a != 0 || b <= 0 || c < a + b + 2 || d < 0 || c + d > len {
        return Verdict::Invalid(format!("/ByteRange [{a} {b} {c} {d}] does not fit the file"));
    }
    let (gap_start, gap_end) = (b as usize, c as usize);
    let gap = &bytes[gap_start..gap_end];
    let hex_only = gap[1..gap.len() - 1].iter().all(|x| x.is_ascii_hexdigit());
    if gap[0] != b'<' || gap[gap.len() - 1] != b'>' || !hex_only {
        return Verdict::Invalid("the gap in /ByteRange is not exactly the /Contents string".into());
    }
    let mut covered = Vec::with_capacity((b + d) as usize);
    covered.extend_from_slice(&bytes[0..gap_start]);
    covered.extend_from_slice(&bytes[gap_end..(c + d) as usize]);
    // The SubFilter decides which verification runs (pkcs7_verify traps
    // 8, 9). adbe.pkcs7.sha1 goes through the CMS path, which checks its
    // encapsulated content against the covered bytes.
    if info.sub_filter == b"adbe.x509.rsa_sha1" {
        return pkcs7_verify::verify_pkcs1(&covered, &info.contents, &info.cert);
    }
    pkcs7_verify::verify_detached(&covered, &info.contents)
}

pub(crate) fn read_signatures(bytes: &[u8]) -> Vec<SigInfo> {
    let Ok(tr) = trailer::parse(bytes) else {
        return Vec::new();
    };
    let objs = super::page_structure::objects_by_id(bytes);
    let resolve = |v: &Value| -> Option<Value> {
        match v {
            Value::Ref { id, .. } => objs.get(id).cloned(),
            other => Some(other.clone()),
        }
    };

    // Every TERMINAL signature field, wherever the form puts it (trap
    // 13), by its fully qualified name — the name `sign` takes.
    let mut out = Vec::new();
    for node in form_fields(&objs, tr.root_id) {
        if !node.terminal || node.ft.as_deref() != Some(b"Sig".as_slice()) {
            continue;
        }
        let Some(field) = objs.get(&node.id).cloned() else { continue };
        let name = node.name;
        let mut info = SigInfo {
            name,
            signer_name: String::new(),
            reason: String::new(),
            location: String::new(),
            contact: String::new(),
            has_signature: false,
            covers_whole: false,
            byte_range: None,
            contents: Vec::new(),
            sub_filter: Vec::new(),
            cert: Vec::new(),
        };
        if let Some(sig) = dict_get(&field, b"V").and_then(|v| resolve(&v)) {
            let has_contents = dict_get(&sig, b"Contents").is_some();
            info.has_signature = has_contents;
            if let Some(Value::String(c)) = dict_get(&sig, b"Contents") {
                info.contents = c;
            }
            if let Some(Value::Name(n)) = dict_get(&sig, b"SubFilter") {
                info.sub_filter = n;
            }
            info.cert = match dict_get(&sig, b"Cert") {
                Some(Value::String(c)) => c,
                Some(Value::Array(a)) => match a.first() {
                    Some(Value::String(c)) => c.clone(),
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            };
            info.signer_name = dict_string(&sig, b"Name");
            info.reason = dict_string(&sig, b"Reason");
            info.location = dict_string(&sig, b"Location");
            info.contact = dict_string(&sig, b"ContactInfo");
            if let Some(Value::Array(br)) = dict_get(&sig, b"ByteRange") {
                if let [Value::Integer(a0), _, Value::Integer(b2), Value::Integer(c3)] = br.as_slice() {
                    info.covers_whole = *a0 == 0 && (*b2 + *c3) as usize == bytes.len();
                }
                if let [Value::Integer(a), Value::Integer(b), Value::Integer(c), Value::Integer(d)] = br.as_slice() {
                    info.byte_range = Some([*a, *b, *c, *d]);
                }
            }
        }
        out.push(info);
    }
    out
}

fn dict_get(v: &Value, key: &[u8]) -> Option<Value> {
    let entries = match v {
        Value::Dict(e) => e,
        Value::Stream { dict, .. } => dict,
        _ => return None,
    };
    entries.iter().find(|(k, _)| k.as_slice() == key).map(|(_, val)| val.clone())
}

fn dict_string(v: &Value, key: &[u8]) -> String {
    match dict_get(v, key) {
        Some(Value::String(b)) => text_string::decode(&b),
        _ => String::new(),
    }
}

#[cfg(test)]
mod verify_tests {
    //! The range checks in [`verify`]: a valid CMS over a range that
    //! skips bytes proves nothing about the bytes it skips.
    use super::*;

    const SIGNED: &[u8] = include_bytes!("../../tests/fixtures/pkcs7_verify/valid.pdf");

    fn info() -> SigInfo {
        read_signatures(SIGNED).into_iter().find(|s| s.name == "Signature1").expect("CONTROL")
    }

    #[test]
    fn the_file_as_signed_verifies() {
        assert_eq!(verify(SIGNED, &info()), Verdict::Valid);
    }

    /// The bytes `[a b c d]` names, signed FOR that range — so the CMS
    /// is valid, and only the range check can object.
    fn signed_for(range: [i64; 4], base: &SigInfo) -> SigInfo {
        let [a, b, c, d] = range.map(|v| v as usize);
        let covered = [&SIGNED[a..a + b], &SIGNED[c..c + d]].concat();
        SigInfo {
            byte_range: Some(range),
            contents: crate::internal::pkcs7_sign::sign_detached(&covered, &crate::internal::rsa::test_key::identity())
                .unwrap(),
            ..base.clone()
        }
    }

    #[test]
    fn a_range_that_leaves_bytes_unsigned_is_invalid_even_with_a_valid_cms() {
        let good = info();
        let [a, b, c, d] = good.byte_range.unwrap();
        // CONTROL: a CMS made for the real range verifies.
        assert_eq!(verify(SIGNED, &signed_for([a, b, c, d], &good)), Verdict::Valid);
        // The gap widened by ten bytes on either side, a range not starting
        // at zero: each CMS is valid for ITS range, and ten (or one) signed
        // bytes become unsigned.
        for range in [[a, b - 10, c, d], [a, b, c + 10, d - 10], [1, b - 1, c, d]] {
            let i = signed_for(range, &good);
            assert!(matches!(verify(SIGNED, &i), Verdict::Invalid(_)), "{range:?}");
        }
        // Running past the end.
        let past = SigInfo { byte_range: Some([a, b, c, d + 1]), ..good.clone() };
        assert!(matches!(verify(SIGNED, &past), Verdict::Invalid(_)));
    }
}
