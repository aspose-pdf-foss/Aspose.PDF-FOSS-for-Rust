//! Signature removal — `Feedstock/PDF/Spec/signature_remove.yaml`
//! merged with `Feedstock/PDF/Spec/targets/rust/signature_remove.yaml`.
//! Strategy lock: from_scratch, std-only.
//!
//! Nothing cryptographic: the operation verifies nothing and produces
//! nothing, it only takes away.
//!
//! # It rewrites, and that is the point
//!
//! The graph is edited and written out by
//! [`super::pdf_writer_full`], so an object dropped from the graph is
//! gone from the file. Doing this through the incremental writer
//! would leave the signature's `/Contents` in the superseded part of
//! the document — which is the canonical's own defect (see
//! [`remove`]) arriving by another route, and the reason the full
//! writer had to exist before this module could.
//!
//! # Three declared divergences
//!
//! 1. The ONE-ARGUMENT form of the canonical removes the field while
//!    LEAVING `/ByteRange` and the 16 KB `/Contents` in the file, so
//!    its own names reader then reports a name whose field is gone.
//!    Here the one-argument form is the clean removal.
//! 2. A missing or empty name refuses with a named error rather than
//!    the canonical's null-reference leak.
//! # A rewrite invalidates any signature that remains
//!
//! Every byte moves, so a surviving signature's `/ByteRange` no longer
//! describes the file. That is unavoidable and harmless for a removal
//! — the signature being removed is going anyway — but it means an
//! operation that is meant to LEAVE a signature alone must not
//! rewrite. So the entry points here return the input UNCHANGED when
//! there is nothing to remove, rather than rewriting for the sake of
//! uniformity. The gate pins it: removing usage rights from a signed
//! document that has none leaves the file byte-identical.
//!
//! 3. Usage rights were NOT measured on a document that has any — the
//!    oracle cannot produce one — so that part is implemented from
//!    §12.8.2.3 and tested against a hand-authored fixture. This
//!    module does not claim it was measured.

use std::collections::HashMap;

use super::document_sign::{form_fields, FieldNode};
use super::objects::Value;
use super::page_structure::{dict_get, objects_by_id};
use super::pdf_writer_full;
use super::trailer;

/// A dictionary's entries, as the object model spells them.
type Entries = Vec<(Vec<u8>, Value)>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Error {
    /// No signature field of that partial name. Raised for an EMPTY
    /// name too, which the canonical treats as an ordinary lookup
    /// that fails rather than as a special case.
    FieldNotFound(String),
    /// The document's trailer could not be read, so it cannot be
    /// rewritten.
    ///
    /// Note what this is NOT: a document with no form reports
    /// [`Error::FieldNotFound`] instead, because that is the question
    /// the caller asked.
    NoForm,
    /// The document could not be rewritten — see
    /// [`pdf_writer_full::Error`]. Most often its objects live inside
    /// object streams, which cannot be flattened without dropping
    /// them.
    Rewrite(pdf_writer_full::Error),
    /// The removal would leave OTHER signatures behind, and this
    /// rewrites the file, which voids them. Names them.
    ///
    /// A rewrite leaves every surviving signature unverifiable; the
    /// canonical, which also rewrites, does so silently. The alternative, an incremental removal, keeps the survivor
    /// valid but leaves the removed signature's bytes in the file. Refusal
    /// chosen; a caller who means to drop every signature removes them
    /// all, which leaves nothing to void.
    OtherSignatures(Vec<String>),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::FieldNotFound(name) => {
                write!(f, "signature_remove: no signature field named {name:?}")
            }
            Error::NoForm => {
                write!(f, "signature_remove: the document's trailer could not be read")
            }
            Error::Rewrite(e) => write!(f, "signature_remove: {e}"),
            Error::OtherSignatures(names) => write!(
                f,
                "signature_remove: refusing — the document also carries {names:?}; removing a \
                 signature rewrites the file, which would invalidate them. Remove all \
                 signatures together if that is intended"
            ),
        }
    }
}

/// What survives a removal.
pub(crate) struct Keep {
    /// Whether the signature FIELD stays behind, as a blank signature
    /// field. `false` removes it.
    ///
    /// Note the direction: the canonical's flag is named for REMOVING
    /// the field, so this is its inverse and the facade translates.
    pub field: bool,
}

/// Remove one signature by its field's fully qualified name — found
/// wherever the form puts it (`signature_remove` trap 8).
///
/// Always strips `/V` and DROPS the signature dictionary it pointed
/// at, `/ByteRange` and `/Contents` with it. The canonical's
/// one-argument form leaves those in the file while removing the
/// field; this does not.
pub(crate) fn remove(bytes: &[u8], name: &str, keep: Keep) -> Result<Vec<u8>, Error> {
    let mut objs = objects_by_id(bytes);
    // A DOCUMENT WITH NO FORM HAS NO SIGNATURE OF THAT NAME, and that
    // is what the caller asked about. Reporting "no form" instead
    // would answer a question nobody put, and the anchor's trap 3
    // requires the refusal to name the field.
    let (form_at, mut acroform) = acroform(bytes, &objs)
        .ok_or_else(|| Error::FieldNotFound(name.to_string()))?;
    let tr = trailer::parse(bytes).map_err(|_| Error::FieldNotFound(name.to_string()))?;
    let target = signature_fields(&objs, tr.root_id)
        .into_iter()
        .find(|n| n.name == name)
        .ok_or_else(|| Error::FieldNotFound(name.to_string()))?;

    // Anything ELSE still signed would be voided by the rewrite below.
    let others: Vec<String> = super::document_compact::signed_fields(&objs, tr.root_id)
        .into_iter()
        .filter(|n| n != name)
        .collect();
    if !others.is_empty() {
        return Err(Error::OtherSignatures(others));
    }

    strip_one(&mut objs, &mut acroform, &target, keep.field);
    put_form(&mut objs, form_at, acroform);
    rewrite(bytes, &objs)
}

/// Remove every signature, field and all.
///
/// Measured: on a one-signature document this is byte-identical to
/// removing the only one with the field. Nothing more was measured,
/// and nothing more is claimed.
pub(crate) fn remove_all(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    let mut objs = objects_by_id(bytes);
    let Some((form_at, mut acroform)) = acroform(bytes, &objs) else {
        // No form at all: nothing to remove, and not an error — the
        // document already has no signatures. Returned UNCHANGED
        // rather than rewritten, for the reason in the module note.
        return Ok(bytes.to_vec());
    };
    let Ok(tr) = trailer::parse(bytes) else { return Ok(bytes.to_vec()) };
    let targets = signature_fields(&objs, tr.root_id);
    if targets.is_empty() {
        return Ok(bytes.to_vec());
    }
    for target in &targets {
        strip_one(&mut objs, &mut acroform, target, false);
    }
    put_form(&mut objs, form_at, acroform);
    rewrite(bytes, &objs)
}

/// Whether the document carries usage rights — `/Perms` with `/UR3`
/// (§12.8.2.3).
///
/// NEW WITH THE REMOVER. Without it the removal has no observable
/// effect through the public surface, and a rule nothing can falsify
/// is prose. Note what its absence meant: the member that answers
/// this question returned a constant `false`, so a document LOADED
/// with usage rights was reported as having none — a wrong answer,
/// not an absent feature.
pub(crate) fn has_usage_rights(bytes: &[u8]) -> bool {
    let objs = objects_by_id(bytes);
    perms(bytes, &objs)
        .map(|(_, perms)| dict_get(&perms, b"UR3").is_some())
        .unwrap_or(false)
}

/// Remove `/UR3` from `/Perms`, and `/Perms` itself when nothing else
/// is left in it.
///
/// A document without usage rights is returned rewritten but
/// otherwise unchanged, rather than refused — the canonical does not
/// refuse either.
pub(crate) fn remove_usage_rights(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    let mut objs = objects_by_id(bytes);
    // NOTHING TO REMOVE MEANS NO REWRITE. A rewrite moves every byte
    // and so invalidates any signature in the document — which this
    // member is measured to leave alone.
    let Some((catalog_id, perms_value)) = perms_owner(bytes, &objs) else {
        return Ok(bytes.to_vec());
    };
    if dict_get(&perms_value, b"UR3").is_none() {
        return Ok(bytes.to_vec());
    }
    // There IS something to remove, so this will rewrite — and a rewrite
    // voids every signature in the document. Same rule as `remove`.
    if let Ok(tr) = trailer::parse(bytes) {
        let signed = super::document_compact::signed_fields(&objs, tr.root_id);
        if !signed.is_empty() {
            return Err(Error::OtherSignatures(signed));
        }
    }
    let Some(Value::Dict(catalog)) = objs.get(&catalog_id).cloned() else {
        return Ok(bytes.to_vec());
    };

    let kept: Vec<(Vec<u8>, Value)> = perms_value
        .into_iter()
        .filter(|(k, _)| k.as_slice() != b"UR3")
        .collect();

    let mut new_catalog: Vec<(Vec<u8>, Value)> =
        catalog.into_iter().filter(|(k, _)| k.as_slice() != b"Perms").collect();
    if !kept.is_empty() {
        new_catalog.push((b"Perms".to_vec(), Value::Dict(kept)));
    }
    objs.insert(catalog_id, Value::Dict(new_catalog));
    rewrite(bytes, &objs)
}

// ============================================================
// internals
// ============================================================

/// Strip one signature field, in place in the graph.
///
/// The signature dictionary object is REMOVED from the graph rather
/// than merely unreferenced: the writer emits what it is given, so an
/// object left in it would still reach the file.
fn strip_one(objs: &mut HashMap<u32, Value>, acroform: &mut Entries, target: &FieldNode, keep_field: bool) {
    let field_id = target.id;
    let Some(Value::Dict(field)) = objs.get(&field_id).cloned() else { return };

    // The signature dictionary, dropped outright.
    if let Some(Value::Ref { id, .. }) = dict_get(&field, b"V") {
        objs.remove(&id);
    }

    if keep_field {
        // A BLANK signature field: the field's own entries survive,
        // the signature's do not.
        let blank: Vec<(Vec<u8>, Value)> =
            field.into_iter().filter(|(k, _)| k.as_slice() != b"V").collect();
        objs.insert(field_id, Value::Dict(blank));
        return;
    }

    // The field goes — with its widgets, when they are separate kids —
    // out of the graph, out of whatever lists it, and out of whichever
    // page's `/Annots` holds them.
    let mut gone = vec![field_id];
    if let Some(Value::Array(kids)) = dict_get(&field, b"Kids") {
        gone.extend(kids.iter().filter_map(|k| match k {
            Value::Ref { id, .. } => Some(*id),
            _ => None,
        }));
    }
    for id in &gone {
        objs.remove(id);
    }
    detach(objs, acroform, target);

    let refers_to_gone = |a: &Value| matches!(a, Value::Ref { id, .. } if gone.contains(id));
    let page_ids: Vec<u32> = objs
        .iter()
        .filter(|(_, v)| matches!(v, Value::Dict(d) if dict_get(d, b"Type") == Some(Value::Name(b"Page".to_vec()))))
        .map(|(id, _)| *id)
        .collect();
    for page_id in page_ids {
        let Some(Value::Dict(page)) = objs.get(&page_id).cloned() else { continue };
        let Some(Value::Array(annots)) = dict_get(&page, b"Annots") else { continue };
        if !annots.iter().any(refers_to_gone) {
            continue;
        }
        let kept: Vec<Value> = annots.into_iter().filter(|a| !refers_to_gone(a)).collect();
        let mut new_page = page;
        set_entry(&mut new_page, b"Annots", Value::Array(kept));
        objs.insert(page_id, Value::Dict(new_page));
    }
}

/// Take `target` out of the array that lists it: its parent's `/Kids`,
/// or `/Fields` — in the form dictionary, or in the array object an
/// indirect `/Fields` names. The parent itself stays, as measured on the
/// canonical.
fn detach(objs: &mut HashMap<u32, Value>, acroform: &mut Entries, target: &FieldNode) {
    let without = |items: Vec<Value>| -> Vec<Value> {
        items.into_iter().filter(|v| !matches!(v, Value::Ref { id, .. } if *id == target.id)).collect()
    };
    match target.parent {
        Some(parent) => {
            let Some(Value::Dict(mut p)) = objs.get(&parent).cloned() else { return };
            if let Some(Value::Array(kids)) = dict_get(&p, b"Kids") {
                set_entry(&mut p, b"Kids", Value::Array(without(kids)));
                objs.insert(parent, Value::Dict(p));
            }
        }
        None => match dict_get(acroform, b"Fields") {
            Some(Value::Array(items)) => set_entry(acroform, b"Fields", Value::Array(without(items))),
            Some(Value::Ref { id, .. }) => {
                if let Some(Value::Array(items)) = objs.get(&id).cloned() {
                    objs.insert(id, Value::Array(without(items)));
                }
            }
            _ => {}
        },
    }
}

/// Write the edited graph as a whole file.
fn rewrite(bytes: &[u8], objs: &HashMap<u32, Value>) -> Result<Vec<u8>, Error> {
    let tr = trailer::parse(bytes).map_err(|_| Error::NoForm)?;
    let version = bytes
        .get(5..8)
        .and_then(|v| std::str::from_utf8(v).ok())
        .filter(|v| v.starts_with('1') || v.starts_with('2'))
        .unwrap_or("1.7")
        .to_string();
    pdf_writer_full::write(
        objs,
        &pdf_writer_full::Trailer {
            root: tr.root_id,
            info: None,
            version,
            id: None,
            encrypt: None,
        },
    )
    .map_err(Error::Rewrite)
}

/// Every terminal signature field of the form, blank or signed, by its
/// fully qualified name — under `/Kids` and an indirect `/Fields` too.
fn signature_fields(objs: &HashMap<u32, Value>, root: u32) -> Vec<FieldNode> {
    form_fields(objs, root)
        .into_iter()
        .filter(|n| n.terminal && n.ft.as_deref() == Some(b"Sig".as_slice()))
        .collect()
}

/// Where the form lives, so it can be written back to the right place.
///
/// THE DIRECT CASE IS THE TRAP. An earlier version returned the
/// catalogue's id for a direct `/AcroForm` dictionary, and the caller
/// then wrote the FORM over the CATALOGUE — taking `/Pages` with it,
/// which is how the gate reported "catalog missing /Pages entry".
pub(crate) enum FormAt {
    /// `/AcroForm` is an indirect reference to this object.
    Object(u32),
    /// `/AcroForm` is a direct dictionary inside the catalogue.
    InCatalog(u32),
}

fn acroform(
    bytes: &[u8],
    objs: &HashMap<u32, Value>,
) -> Option<(FormAt, Entries)> {
    let tr = trailer::parse(bytes).ok()?;
    let Some(Value::Dict(catalog)) = objs.get(&tr.root_id) else { return None };
    match dict_get(catalog, b"AcroForm")? {
        Value::Ref { id, .. } => match objs.get(&id) {
            Some(Value::Dict(form)) => Some((FormAt::Object(id), form.clone())),
            _ => None,
        },
        Value::Dict(form) => Some((FormAt::InCatalog(tr.root_id), form)),
        _ => None,
    }
}

/// Put an edited form back where it came from.
fn put_form(objs: &mut HashMap<u32, Value>, at: FormAt, form: Entries) {
    match at {
        FormAt::Object(id) => {
            objs.insert(id, Value::Dict(form));
        }
        FormAt::InCatalog(catalog_id) => {
            let Some(Value::Dict(catalog)) = objs.get(&catalog_id).cloned() else { return };
            let mut updated = catalog;
            set_entry(&mut updated, b"AcroForm", Value::Dict(form));
            objs.insert(catalog_id, Value::Dict(updated));
        }
    }
}

/// `/Perms` and the id of the object that owns it.
fn perms_owner(
    bytes: &[u8],
    objs: &HashMap<u32, Value>,
) -> Option<(u32, Entries)> {
    let tr = trailer::parse(bytes).ok()?;
    let Some(Value::Dict(catalog)) = objs.get(&tr.root_id) else { return None };
    match dict_get(catalog, b"Perms")? {
        Value::Dict(p) => Some((tr.root_id, p)),
        Value::Ref { id, .. } => match objs.get(&id) {
            Some(Value::Dict(p)) => Some((tr.root_id, p.clone())),
            _ => None,
        },
        _ => None,
    }
}

fn perms(bytes: &[u8], objs: &HashMap<u32, Value>) -> Option<(u32, Entries)> {
    perms_owner(bytes, objs)
}

fn set_entry(entries: &mut Entries, key: &[u8], value: Value) {
    if let Some(slot) = entries.iter_mut().find(|(k, _)| k.as_slice() == key) {
        slot.1 = value;
        return;
    }
    entries.push((key.to_vec(), value));
}
