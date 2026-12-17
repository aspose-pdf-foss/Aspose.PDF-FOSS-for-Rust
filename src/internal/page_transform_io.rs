//! Applying a staged page transformation to a document — the
//! target-layer glue between
//! [`page_transform`](super::page_transform) and a PDF file.
//!
//! Not an anchored primitive: it composes frozen ones. The anchored
//! part is the matrix; this finds the pages, moves their content into
//! a Form XObject, registers it, and writes the result as an
//! incremental update.
//!
//! THE FORM NEEDS THE PAGE'S RESOURCES. The content moving into it
//! still says `/F1`, and a Form XObject resolves names against its own
//! `/Resources` first — so the page's effective resources are copied
//! across. Measured on the canonical's output, whose form carries
//! `/Resources << /XObject << >> /Font << /F1 5 0 R >> >>` beside its
//! `/BBox`, `/FormType 1` and `/Name`.
//!
//! ONE NEW OBJECT PER PAGE. The form takes a fresh id and the old
//! content bytes; the page's EXISTING content stream object is
//! rewritten with the five-operator replacement. The canonical
//! allocates two per page — a form and a new content object — and
//! reusing the existing id is the same document with one fewer object.

use std::collections::HashMap;

use super::page_structure;
use super::objects::Value;
use super::page_transform::{self, Applied, Settings, TransValue};
use super::pdf_writer_incremental::{self, DirtyObject};
use super::trailer;

/// Apply `settings` to the selected pages, 1-based. An EMPTY selection
/// means every page — the measured behaviour, and the opposite of the
/// sentinel reading.
///
/// `None` when nothing could be transformed.
pub(crate) fn apply(
    bytes: &[u8],
    pages: &[i32],
    settings: &Settings,
) -> Option<Vec<u8>> {
    let tr = trailer::parse(bytes).ok()?;
    let objs = page_structure::objects_by_id(bytes);
    let leaves = page_structure::page_leaf_ids(&objs, tr.root_id)?;
    if leaves.is_empty() {
        return None;
    }

    let selected: Vec<usize> = if pages.is_empty() {
        (1..=leaves.len()).collect()
    } else {
        pages.iter().filter(|n| **n >= 1).map(|n| *n as usize).collect()
    };

    let mut next_id = tr.size.max(1) as u32;
    let mut dirty: Vec<DirtyObject> = Vec::new();

    for number in selected {
        let Some(leaf) = number.checked_sub(1).and_then(|i| leaves.get(i)) else {
            continue;
        };
        let Some(Value::Dict(page_dict)) = objs.get(leaf) else { continue };

        let page_box = media_box(&objs, page_dict).unwrap_or([0.0, 0.0, 612.0, 792.0]);
        let stream_ids = page_structure::content_stream_ids(page_dict);
        if stream_ids.is_empty() {
            continue;
        }

        // A page may carry several content streams; §7.8.2 says they
        // concatenate, so the form's body is their concatenation with a
        // newline between, which is what keeps a stream ending
        // mid-token from fusing with the next one's first.
        let mut old_content: Vec<u8> = Vec::new();
        for (sid, _) in &stream_ids {
            let Some(Value::Stream { dict, body }) = objs.get(sid) else { continue };
            let Some(decoded) = page_structure::decode_stream(dict.as_slice(), body) else { continue };
            if !old_content.is_empty() {
                old_content.push(b'\n');
            }
            old_content.extend_from_slice(&decoded);
        }
        if old_content.is_empty() {
            continue;
        }

        let name = "Fm0";
        let Ok(applied) = page_transform::apply(page_box, settings, name) else {
            // A rotation that is not a right angle refuses the whole
            // call rather than transforming some pages and not others.
            return None;
        };

        let form_id = next_id;
        next_id += 1;

        let resources = effective_resources(&objs, page_dict);
        dirty.push(DirtyObject {
            id: form_id,
            generation: 0,
            value: Value::Stream {
                dict: vec![
                    (b"Type".to_vec(), Value::Name(b"XObject".to_vec())),
                    (b"Subtype".to_vec(), Value::Name(b"Form".to_vec())),
                    (b"FormType".to_vec(), Value::Integer(1)),
                    (b"Name".to_vec(), Value::Name(name.as_bytes().to_vec())),
                    (b"BBox".to_vec(), reals(&applied.bbox)),
                    (b"Resources".to_vec(), Value::Dict(resources.clone())),
                ],
                body: old_content,
            },
        });

        // The page's first content object becomes the replacement.
        let (content_id, content_gen) = stream_ids[0];
        dirty.push(DirtyObject {
            id: content_id,
            generation: content_gen,
            value: Value::Stream { dict: Vec::new(), body: applied.content.clone() },
        });

        dirty.push(DirtyObject {
            id: *leaf,
            generation: 0,
            value: Value::Dict(rewrite_page(page_dict, &applied, form_id, content_id, resources)),
        });
    }

    if dirty.is_empty() {
        return None;
    }
    pdf_writer_incremental::append_incremental(bytes, &dirty).ok()
}

/// The page dictionary with the transform applied: a new box, the form
/// registered, one content stream, and the presentation entries.
fn rewrite_page(
    page_dict: &[(Vec<u8>, Value)],
    applied: &Applied,
    form_id: u32,
    content_id: u32,
    mut resources: Vec<(Vec<u8>, Value)>,
) -> Vec<(Vec<u8>, Value)> {
    // Add the form to /XObject, keeping whatever was there.
    let mut xobjects = match page_structure::dict_get(&resources, b"XObject") {
        Some(Value::Dict(entries)) => entries,
        _ => Vec::new(),
    };
    xobjects.retain(|(k, _)| k.as_slice() != b"Fm0");
    xobjects.push((b"Fm0".to_vec(), Value::Ref { id: form_id, gen: 0 }));
    resources.retain(|(k, _)| k.as_slice() != b"XObject");
    resources.push((b"XObject".to_vec(), Value::Dict(xobjects)));

    let mut out: Vec<(Vec<u8>, Value)> = page_dict
        .iter()
        .filter(|(k, _)| {
            !matches!(
                k.as_slice(),
                b"MediaBox" | b"Resources" | b"Contents" | b"Trans" | b"Dur"
            )
        })
        .cloned()
        .collect();
    out.push((b"MediaBox".to_vec(), reals(&applied.media_box)));
    out.push((b"Resources".to_vec(), Value::Dict(resources)));
    out.push((b"Contents".to_vec(), Value::Ref { id: content_id, gen: 0 }));

    if let Some(entries) = &applied.transition {
        let dict: Vec<(Vec<u8>, Value)> = entries
            .iter()
            .map(|(key, value)| {
                let v = match value {
                    TransValue::Name(n) => Value::Name(n.as_bytes().to_vec()),
                    TransValue::Int(i) => Value::Integer(i64::from(*i)),
                };
                (key.as_bytes().to_vec(), v)
            })
            .collect();
        out.push((b"Trans".to_vec(), Value::Dict(dict)));
    }
    if let Some(duration) = applied.duration {
        out.push((b"Dur".to_vec(), Value::Integer(i64::from(duration))));
    }
    out
}

fn reals(values: &[f64; 4]) -> Value {
    Value::Array(
        values
            .iter()
            .map(|v| {
                if *v == v.trunc() {
                    Value::Integer(*v as i64)
                } else {
                    Value::Real(*v)
                }
            })
            .collect(),
    )
}

/// The page's effective `/Resources`, following `/Parent` when the page
/// does not carry its own — §7.7.3.4 makes it inheritable.
fn effective_resources(
    objs: &HashMap<u32, Value>,
    page_dict: &[(Vec<u8>, Value)],
) -> Vec<(Vec<u8>, Value)> {
    let mut current = page_dict.to_vec();
    for _ in 0..64 {
        match page_structure::dict_get(&current, b"Resources") {
            Some(Value::Dict(entries)) => return entries,
            Some(Value::Ref { id, .. }) => {
                if let Some(Value::Dict(entries)) = objs.get(&id) {
                    return entries.clone();
                }
                return Vec::new();
            }
            _ => {}
        }
        let Some(Value::Ref { id, .. }) = page_structure::dict_get(&current, b"Parent") else {
            break;
        };
        let Some(Value::Dict(parent)) = objs.get(&id) else { break };
        current = parent.clone();
    }
    Vec::new()
}

/// The page's `/MediaBox`, inherited the same way.
fn media_box(objs: &HashMap<u32, Value>, page_dict: &[(Vec<u8>, Value)]) -> Option<[f64; 4]> {
    let mut current = page_dict.to_vec();
    for _ in 0..64 {
        if let Some(value) = page_structure::dict_get(&current, b"MediaBox") {
            let resolved = match value {
                Value::Ref { id, .. } => objs.get(&id).cloned()?,
                other => other,
            };
            if let Value::Array(items) = resolved {
                let numbers: Vec<f64> = items
                    .iter()
                    .filter_map(|it| match it {
                        Value::Integer(n) => Some(*n as f64),
                        Value::Real(r) => Some(*r),
                        _ => None,
                    })
                    .collect();
                if numbers.len() >= 4 {
                    return Some([numbers[0], numbers[1], numbers[2], numbers[3]]);
                }
            }
            return None;
        }
        let Some(Value::Ref { id, .. }) = page_structure::dict_get(&current, b"Parent") else { break };
        let Some(Value::Dict(parent)) = objs.get(&id) else { break };
        current = parent.clone();
    }
    None
}

// ---- structural helpers ---------------------------------------------
//
// The same four `redaction_io` and `content_replace_io` carry. Three
// callers now, so the note those two left has come due: they are worth
// consolidating into one page-structure helper.






