//! Form field copying — `Feedstock/PDF/Spec/form_field_copy.yaml`
//! merged with `Feedstock/PDF/Spec/targets/rust/form_field_copy.yaml`.
//! Strategy lock: from_scratch, std-only.
//!
//! Produce a second field dictionary from an existing one, in this
//! document or in another. Dictionary work over a document's objects:
//! it reads the source field, writes a new object, and adds an
//! `/Annots` entry. No font, no content stream, no appearance
//! generation.
//!
//! THE RUSTDOC THIS REPLACES CLAIMED THE MODEL COULD NOT EXPRESS IT —
//! that a copy needs "a second field of the same concrete type where
//! the model offers a trait object that cannot be cloned", since a
//! field owns a boxed action. That was a CATEGORY ERROR and it kept
//! five members unbuilt. The operation never touches the public
//! model: a field is a dictionary, the "typed state" that makes a
//! careless copy dangerous is `/Opt` and `/MK`, and the boxed action
//! is `/A`, carried verbatim the way the outline writer already
//! carries one it cannot model.
//!
//! Shares [`FIELD_ENTRIES`] and [`unique_name`] with
//! [`super::acroform_io`], whose promote-out-of-`/Kids` path does the
//! same merge from a different source.

use std::collections::HashMap;

use super::acroform_io::{set_entry, string_or_name, Entries, FIELD_ENTRIES};
use super::objects::Value;
use super::page_structure::{dict_get, objects_by_id};
use super::pdf_writer_incremental::{self, DirtyObject};
use super::{pages_tree, trailer};

/// Entries beyond the field half that a copy must carry.
///
/// `/Opt` is a choice field's options and `/MK` a button's appearance
/// characteristics — the "typed state" a careless copy would drop.
/// `/A` and `/AA` are actions, carried VERBATIM: a copy that
/// re-derived one from a model knowing only the common kinds would
/// silently lose a scripted action.
const EXTRA_ENTRIES: [&[u8]; 6] = [b"Opt", b"MK", b"A", b"AA", b"DS", b"RV"];

/// Where a copy's source comes from.
pub(crate) enum Source<'a> {
    /// A field in the document being edited, by partial name.
    Inner(&'a str),
    /// A field in ANOTHER document: its bytes, and the field's partial
    /// name there. The caller reads the file; this does no I/O.
    Outer { bytes: &'a [u8], field_name: &'a str },
}

/// What a copy is called, and where it goes.
pub(crate) struct Placement<'a> {
    /// The copy's partial name. `None` for the OUTER family, which has
    /// no rename — the field keeps the name it has in its own
    /// document.
    pub new_name: Option<&'a str>,
    pub page_number: i32,
    /// The copy's new LOWER-LEFT CORNER, with the source's size
    /// carried over. `None` keeps the source's rectangle exactly,
    /// which on the same page stacks the copy on the source — the
    /// measured behaviour, not an oversight.
    pub corner: Option<(f32, f32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Error {
    /// No field of that partial name in the source document. The
    /// canonical raises a null-reference error here, which tells a
    /// caller nothing; this names what was not found.
    FieldNotFound(String),
    /// The target document has no such page.
    PageOutOfRange { page: i32, pages: i32 },
    /// The new name is the SOURCE's own name.
    ///
    /// REFUSED RATHER THAN REPRODUCED. Measured, the canonical ends up
    /// with the original GONE and a single field named `<name>1` — a
    /// copy operation that loses what it copied. Nothing a caller
    /// could rely on, and destructive, so this refuses instead.
    NameIsSource(String),
    /// The document has no form, or its structure could not be read.
    NoForm,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::FieldNotFound(name) => {
                write!(f, "form_field_copy: no field named {name:?}")
            }
            Error::PageOutOfRange { page, pages } => write!(
                f,
                "form_field_copy: page {page} is past the end of a {pages}-page document"
            ),
            Error::NameIsSource(name) => write!(
                f,
                "form_field_copy: {name:?} is the source's own name; copying a field onto \
                 it would destroy the original"
            ),
            Error::NoForm => write!(f, "form_field_copy: the document has no form"),
        }
    }
}

/// Copy a field, returning the updated document bytes.
///
/// The copy is a NEW object: the page's `/Annots` gains an entry and
/// the source's object is untouched. `/Parent` does not travel.
pub(crate) fn copy(
    bytes: &[u8],
    source: Source<'_>,
    placement: Placement<'_>,
) -> Result<Vec<u8>, Error> {
    let objs = objects_by_id(bytes);

    // The page the copy lands on, resolved before anything is built so
    // that a refused copy leaves the document untouched.
    let leaves = page_leaves(bytes);
    if placement.page_number < 1 || placement.page_number as usize > leaves.len() {
        return Err(Error::PageOutOfRange {
            page: placement.page_number,
            pages: leaves.len() as i32,
        });
    }
    let target_leaf = leaves[placement.page_number as usize - 1];

    let own_fields = form_fields(bytes, &objs);

    // The source dictionary, and the name it carries.
    let (source_dict, source_name) = match &source {
        Source::Inner(name) => {
            let found = find_field(&objs, &own_fields, name)
                .ok_or_else(|| Error::FieldNotFound(name.to_string()))?;
            (found, name.to_string())
        }
        Source::Outer { bytes: donor, field_name } => {
            let donor_objs = objects_by_id(donor);
            let donor_fields = form_fields(donor, &donor_objs);
            let found = find_field(&donor_objs, &donor_fields, field_name)
                .ok_or_else(|| Error::FieldNotFound(field_name.to_string()))?;
            (found, field_name.to_string())
        }
    };

    // The names already in use, which the collision rules need.
    let mut taken: Vec<String> = field_names(&objs, &own_fields);

    let wanted = placement.new_name.unwrap_or(&source_name);
    if matches!(source, Source::Inner(_)) && wanted == source_name {
        return Err(Error::NameIsSource(source_name));
    }
    let name = resolved_name(wanted, &mut taken);

    // Build the copy.
    let mut copy: Entries = Vec::new();
    set_entry(&mut copy, b"Type", Value::Name(b"Annot".to_vec()));
    set_entry(&mut copy, b"Subtype", Value::Name(b"Widget".to_vec()));
    for key in FIELD_ENTRIES.iter().chain(EXTRA_ENTRIES.iter()) {
        if let Some(value) = dict_get(&source_dict, key) {
            set_entry(&mut copy, key, value);
        }
    }
    set_entry(&mut copy, b"T", Value::String(name.clone().into_bytes()));
    set_entry(&mut copy, b"P", Value::Ref { id: target_leaf, gen: 0 });
    set_entry(&mut copy, b"Rect", placed_rect(&source_dict, placement.corner));
    // `/Parent` deliberately absent: a copy is a field in its own
    // right, carrying what it inherited rather than a pointer to where
    // it inherited it from.

    let tr = trailer::parse(bytes).map_err(|_| Error::NoForm)?;
    let new_id = tr.size as u32;

    let mut dirty = vec![DirtyObject { id: new_id, generation: 0, value: Value::Dict(copy) }];

    // The page's /Annots gains an entry; no existing entry is
    // rewritten, so a document whose source and copy share a page
    // keeps both widgets.
    let Some(Value::Dict(leaf_dict)) = objs.get(&target_leaf).cloned() else {
        return Err(Error::NoForm);
    };
    let mut leaf: Entries = leaf_dict.clone();
    let mut annots = match dict_get(&leaf_dict, b"Annots") {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    };
    annots.push(Value::Ref { id: new_id, gen: 0 });
    set_entry(&mut leaf, b"Annots", Value::Array(annots));
    dirty.push(DirtyObject { id: target_leaf, generation: 0, value: Value::Dict(leaf) });

    // And /AcroForm /Fields.
    let (acroform_id, acroform) = acroform(bytes, &objs).ok_or(Error::NoForm)?;
    let mut form: Entries = acroform.clone();
    let mut fields = match dict_get(&acroform, b"Fields") {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    };
    fields.push(Value::Ref { id: new_id, gen: 0 });
    set_entry(&mut form, b"Fields", Value::Array(fields));
    dirty.push(DirtyObject { id: acroform_id, generation: 0, value: Value::Dict(form) });

    pdf_writer_incremental::append_incremental(bytes, &dirty).map_err(|_| Error::NoForm)
}

/// The copy's partial name after the measured collision rules.
///
/// A free name is taken AS GIVEN; a name already in use gets a counter
/// appended; an EMPTY name becomes `field_<n>`. All three measured.
///
/// THIS DELIBERATELY DOES NOT USE `acroform_io::unique_name`, and the
/// reason is the asymmetry the anchor's trap 3 records: that helper
/// appends `0` UNCONDITIONALLY, with no check of whether the name was
/// free, because the promote-out-of-`/Kids` operation it serves
/// matches a canonical that does the same. Copying does not: a free
/// name survives untouched here. Wiring this to the sibling helper
/// produced `txt20` where `txt2` was asked for, and the gate caught
/// it — the two rules look alike and are not.
fn resolved_name(wanted: &str, taken: &mut Vec<String>) -> String {
    let base = if wanted.is_empty() {
        let mut n = 1;
        loop {
            let candidate = format!("field_{n}");
            if !taken.iter().any(|t| t == &candidate) {
                taken.push(candidate.clone());
                return candidate;
            }
            n += 1;
        }
    } else {
        wanted.to_string()
    };
    if !taken.iter().any(|t| t == &base) {
        taken.push(base.clone());
        return base;
    }
    let mut n = 1;
    loop {
        let candidate = format!("{base}{n}");
        if !taken.iter().any(|t| t == &candidate) {
            taken.push(candidate.clone());
            return candidate;
        }
        n += 1;
    }
}

/// The copy's rectangle: the source's, or the source's size moved so
/// its LOWER-LEFT CORNER sits at `corner`.
fn placed_rect(source: &Entries, corner: Option<(f32, f32)>) -> Value {
    let rect = match dict_get(source, b"Rect") {
        Some(Value::Array(items)) if items.len() == 4 => items,
        _ => return Value::Array(Vec::new()),
    };
    let Some((x, y)) = corner else { return Value::Array(rect) };
    // `/Rect` numbers arrive as either variant, and a copy must not
    // change the TYPE of a coordinate it is not moving.
    let n = |v: &Value| match v {
        Value::Integer(i) => *i as f64,
        Value::Real(f) => *f,
        _ => 0.0,
    };
    let (llx, lly, urx, ury) = (n(&rect[0]), n(&rect[1]), n(&rect[2]), n(&rect[3]));
    let (w, h) = ((urx - llx).abs(), (ury - lly).abs());
    Value::Array(vec![
        Value::Real(x as f64),
        Value::Real(y as f64),
        Value::Real(x as f64 + w),
        Value::Real(y as f64 + h),
    ])
}

/// The field of that partial name, found THROUGH `/AcroForm /Fields`.
///
/// NOT by scanning every object in the file, which is what the first
/// draft did and is wrong twice over: a `HashMap` has no order, so a
/// name carried by more than one object — a merged widget beside the
/// field it belongs to, or a stale generation an incremental update
/// left behind — resolves differently from run to run. The gate saw
/// that as a choice copy whose `/Opt` travelled on some runs and not
/// others.
///
/// Walking `/Fields` resolves exactly the object the form itself
/// considers the field, and recurses into `/Kids` so a field inside a
/// family is reachable.
fn find_field(objs: &HashMap<u32, Value>, fields: &[Value], name: &str) -> Option<Entries> {
    for item in fields {
        let dict = match resolve_dict(objs, item) {
            Some(d) => d,
            None => continue,
        };
        if string_or_name(&Value::Dict(dict.clone()), b"T") == name {
            return Some(dict);
        }
        if let Some(Value::Array(kids)) = dict_get(&dict, b"Kids") {
            if let Some(found) = find_field(objs, &kids, name) {
                return Some(found);
            }
        }
    }
    None
}

/// Every field name the form already uses, so the collision rules can
/// see what is taken. Walks `/Fields` for the same reason.
fn field_names(objs: &HashMap<u32, Value>, fields: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    for item in fields {
        let Some(dict) = resolve_dict(objs, item) else { continue };
        let name = string_or_name(&Value::Dict(dict.clone()), b"T");
        if !name.is_empty() {
            out.push(name);
        }
        if let Some(Value::Array(kids)) = dict_get(&dict, b"Kids") {
            out.extend(field_names(objs, &kids));
        }
    }
    out
}

fn resolve_dict(objs: &HashMap<u32, Value>, value: &Value) -> Option<Entries> {
    match value {
        Value::Ref { id, .. } => match objs.get(id) {
            Some(Value::Dict(d)) => Some(d.clone()),
            _ => None,
        },
        Value::Dict(d) => Some(d.clone()),
        _ => None,
    }
}

/// The page leaves in document order, so a page number resolves to an
/// object id and a past-the-end number is detectable before anything
/// is built.
fn page_leaves(bytes: &[u8]) -> Vec<u32> {
    let Ok(tree) = pages_tree::parse(bytes) else { return Vec::new() };
    let mut leaves: Vec<(u64, u32)> =
        tree.leaves.iter().map(|l| (l.pagenum, l.id)).collect();
    leaves.sort_by_key(|(n, _)| *n);
    leaves.into_iter().map(|(_, id)| id).collect()
}

/// The form's `/Fields` array, or empty when the document has no form.
fn form_fields(bytes: &[u8], objs: &HashMap<u32, Value>) -> Vec<Value> {
    match acroform(bytes, objs).and_then(|(_, form)| dict_get(&form, b"Fields")) {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    }
}

fn acroform(bytes: &[u8], objs: &HashMap<u32, Value>) -> Option<(u32, Entries)> {
    let tr = trailer::parse(bytes).ok()?;
    let Some(Value::Dict(catalog)) = objs.get(&tr.root_id).cloned() else { return None };
    match dict_get(&catalog, b"AcroForm") {
        Some(Value::Ref { id, .. }) => match objs.get(&id).cloned() {
            Some(Value::Dict(form)) => Some((id, form)),
            _ => None,
        },
        _ => None,
    }
}
