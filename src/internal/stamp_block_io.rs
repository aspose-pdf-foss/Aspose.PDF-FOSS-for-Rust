//! Applying a stamp operation to a document — the target-layer glue
//! between [`stamp_block`](super::stamp_block) and a PDF file.
//!
//! Not an anchored primitive: it composes frozen ones. The anchored
//! part is finding and rewriting the block; this finds the pages,
//! reads each form's `/StampId` out of the page's `/XObject`
//! resources, and writes the rewritten stream back as an incremental
//! update.
//!
//! THE FORM OBJECTS ARE LEFT ALONE, deliberately. A delete removes
//! only the draw, so the form stays as unreferenced garbage — and
//! collecting it here would be wrong rather than merely out of scope:
//! two blocks may draw the SAME form, so removing the object would
//! blank an unrelated stamp, and only sometimes.

use super::objects::Value;
use super::page_structure as ps;
use super::pdf_writer_incremental::{self, DirtyObject};
use super::stamp_block::{self, Block, Op};
use super::trailer;

/// Which stamps an operation names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Select {
    /// By `/StampId`.
    Ids(Vec<i32>),
    /// By position among the page's stamps, zero-based. Resolved
    /// against the enumeration BEFORE the call, so one call naming
    /// several indices behaves as a set.
    Indices(Vec<i32>),
}

/// What to do to them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Action {
    Delete,
    Hide,
    Show,
    /// Absolute coordinates.
    MoveTo(f64, f64),
}

/// Apply `action` to the stamps `select` names.
///
/// `page` is 1-based; `None` sweeps every page, which is what the
/// page-less members of a stamping surface do. Returns the new
/// document bytes, or `None` when nothing matched — a caller then
/// leaves the document alone rather than writing an identical copy.
pub(crate) fn apply(
    bytes: &[u8],
    page: Option<usize>,
    select: &Select,
    action: Action,
) -> Option<Vec<u8>> {
    let tr = trailer::parse(bytes).ok()?;
    let objs = ps::objects_by_id(bytes);
    let leaves = ps::page_leaf_ids(&objs, tr.root_id)?;

    let numbers: Vec<usize> = match page {
        Some(n) => vec![n.max(1)],
        None => (1..=leaves.len()).collect(),
    };

    let mut dirty: Vec<DirtyObject> = Vec::new();
    for number in numbers {
        let Some(leaf) = number.checked_sub(1).and_then(|i| leaves.get(i)) else {
            continue;
        };
        let Some(Value::Dict(page_dict)) = objs.get(leaf) else { continue };
        let ids = stamp_ids(&objs, page_dict);
        if ids.is_empty() {
            continue;
        }

        // The bodies as they will stand, and the forms whose draw was
        // DELETED — to drop their resource registration afterwards.
        let mut bodies: Vec<Vec<u8>> = Vec::new();
        let mut deleted_forms: Vec<Vec<u8>> = Vec::new();

        for (sid, sgen) in ps::content_stream_ids(page_dict) {
            let Some(Value::Stream { dict, body }) = objs.get(&sid) else { continue };
            let Some(decoded) = ps::decode_stream(dict.as_slice(), body) else { continue };

            let found = stamp_block::blocks(&decoded, &ids);
            if found.is_empty() {
                bodies.push(decoded);
                continue;
            }
            let targets = chosen(&found, select);
            if targets.is_empty() {
                bodies.push(decoded);
                continue;
            }
            if matches!(action, Action::Delete) {
                deleted_forms.extend(targets.iter().map(|b| b.form.clone()));
            }

            let rewritten = match action {
                Action::Delete => stamp_block::rewrite(&decoded, &targets, Op::Delete),
                Action::Hide => stamp_block::rewrite(&decoded, &targets, Op::Hide),
                Action::Show => stamp_block::rewrite(&decoded, &targets, Op::Show),
                // A move names ONE stamp; the first match wins, as the
                // canonical's single-id signature implies.
                Action::MoveTo(x, y) => stamp_block::move_to(&decoded, &targets[0], x, y),
            };
            if rewritten == decoded {
                bodies.push(decoded);
                continue;
            }
            bodies.push(rewritten.clone());

            // The rewritten body is uncompressed, so the keys that
            // described the old filter must go; the writer re-injects
            // /Length.
            let new_dict: Vec<(Vec<u8>, Value)> = dict
                .iter()
                .filter(|(k, _)| {
                    !matches!(k.as_slice(), b"Filter" | b"Length" | b"DecodeParms" | b"DP")
                })
                .cloned()
                .collect();
            dirty.push(DirtyObject {
                id: sid,
                generation: sgen,
                value: Value::Stream { dict: new_dict, body: rewritten },
            });
        }

        // A DELETED STAMP'S FORM MUST ALSO LEAVE THE PAGE'S RESOURCES.
        //
        // Once no content draws the form, its `/Resources /XObject`
        // entry is all that keeps it reachable, and a save that compacts
        // by reachability would rightly keep it, text and all. A hidden stamp keeps its
        // registration, since showing it again needs it; only a delete
        // drops it, and only when no remaining content draws that name.
        let orphaned: Vec<Vec<u8>> = deleted_forms
            .into_iter()
            .filter(|form| !bodies.iter().any(|b| draws(b, form)))
            .collect();
        if !orphaned.is_empty() {
            if let Some(update) = unregister_forms(&objs, *leaf, page_dict, &orphaned) {
                dirty.extend(update);
            }
        }
    }

    if dirty.is_empty() {
        return None;
    }
    pdf_writer_incremental::append_incremental(bytes, &dirty).ok()
}

/// Whether `body` draws the form named `form`: `/Name` followed, after
/// optional whitespace, by the `Do` operator.
fn draws(body: &[u8], form: &[u8]) -> bool {
    let mut needle = Vec::with_capacity(form.len() + 1);
    needle.push(b'/');
    needle.extend_from_slice(form);
    let mut from = 0;
    while let Some(pos) = body[from..].windows(needle.len()).position(|w| w == needle.as_slice()) {
        let mut i = from + pos + needle.len();
        // the name must end here, not run on into a longer name
        if body.get(i).is_some_and(|b| b.is_ascii_alphanumeric()) {
            from = i;
            continue;
        }
        while body.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
            i += 1;
        }
        if body.get(i..i + 2) == Some(b"Do") {
            return true;
        }
        from = i;
    }
    false
}

/// Drop `forms` from the page's `/Resources /XObject`, wherever the
/// dictionaries live — inline in the page, or as their own objects.
fn unregister_forms(
    objs: &std::collections::HashMap<u32, Value>,
    leaf: u32,
    page_dict: &[(Vec<u8>, Value)],
    forms: &[Vec<u8>],
) -> Option<Vec<DirtyObject>> {
    let drop_from = |entries: &[(Vec<u8>, Value)]| -> Vec<(Vec<u8>, Value)> {
        entries.iter().filter(|(k, _)| !forms.contains(k)).cloned().collect()
    };
    let set = |entries: &mut Vec<(Vec<u8>, Value)>, key: &[u8], v: Value| {
        if let Some(slot) = entries.iter_mut().find(|(k, _)| k.as_slice() == key) {
            slot.1 = v;
        }
    };

    let res_value = ps::dict_get(page_dict, b"Resources")?;
    let (res_id, mut resources) = match &res_value {
        Value::Ref { id, .. } => match objs.get(id) {
            Some(Value::Dict(d)) => (Some(*id), d.clone()),
            _ => return None,
        },
        Value::Dict(d) => (None, d.clone()),
        _ => return None,
    };
    let xo_value = ps::dict_get(&resources, b"XObject")?;

    let mut out = Vec::new();
    match &xo_value {
        // /XObject is its own object: rewrite only that object.
        Value::Ref { id, .. } => {
            let Some(Value::Dict(xo)) = objs.get(id) else { return None };
            out.push(DirtyObject { id: *id, generation: 0, value: Value::Dict(drop_from(xo)) });
            return Some(out);
        }
        Value::Dict(xo) => set(&mut resources, b"XObject", Value::Dict(drop_from(xo))),
        _ => return None,
    }
    match res_id {
        // /Resources is its own object.
        Some(id) => out.push(DirtyObject { id, generation: 0, value: Value::Dict(resources) }),
        // /Resources is inline in the page.
        None => {
            let mut page: Vec<(Vec<u8>, Value)> = page_dict.to_vec();
            set(&mut page, b"Resources", Value::Dict(resources));
            out.push(DirtyObject { id: leaf, generation: 0, value: Value::Dict(page) });
        }
    }
    Some(out)
}

/// The blocks a selection names, resolved against the enumeration as
/// it stands — the anchor's index rule.
fn chosen(found: &[Block], select: &Select) -> Vec<Block> {
    match select {
        Select::Ids(ids) => found.iter().filter(|b| ids.contains(&b.id)).cloned().collect(),
        Select::Indices(indices) => found
            .iter()
            .filter(|b| i32::try_from(b.index).is_ok_and(|i| indices.contains(&i)))
            .cloned()
            .collect(),
    }
}

/// Each form resource name on the page mapped to its `/StampId`.
///
/// A form without a `/StampId` is not a stamp and is left out, which
/// is what keeps an ordinary Form XObject — a logo, a page
/// transformation's wrapper — from being enumerated as one.
fn stamp_ids(
    objs: &std::collections::HashMap<u32, Value>,
    page_dict: &[(Vec<u8>, Value)],
) -> Vec<(Vec<u8>, i32)> {
    let Some(resources) = resolve_dict(objs, ps::dict_get(page_dict, b"Resources")) else {
        return Vec::new();
    };
    let Some(xobjects) = resolve_dict(objs, ps::dict_get(&resources, b"XObject")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, value) in &xobjects {
        let dict = match value {
            Value::Ref { id, .. } => match objs.get(id) {
                Some(Value::Stream { dict, .. }) => dict.clone(),
                _ => continue,
            },
            Value::Stream { dict, .. } => dict.clone(),
            _ => continue,
        };
        match ps::dict_get(&dict, b"Subtype") {
            Some(Value::Name(sub)) if sub == b"Form" => {}
            _ => continue,
        }
        if let Some(Value::Integer(id)) = ps::dict_get(&dict, b"StampId") {
            if let Ok(id) = i32::try_from(id) {
                out.push((name.clone(), id));
            }
        }
    }
    out
}

fn resolve_dict(
    objs: &std::collections::HashMap<u32, Value>,
    value: Option<Value>,
) -> Option<Vec<(Vec<u8>, Value)>> {
    match value? {
        Value::Dict(entries) => Some(entries),
        Value::Ref { id, .. } => match objs.get(&id) {
            Some(Value::Dict(entries)) => Some(entries.clone()),
            _ => None,
        },
        _ => None,
    }
}
