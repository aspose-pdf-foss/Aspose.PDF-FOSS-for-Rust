//! Target-side helper: read / write the catalog's `/AcroForm /Fields`
//! interactive form. Backs the public `Document::form` save-through.
//! Non-anchored (composes the trailer / xref / objects / pages_tree
//! parsers + the incremental writer).
//!
//! Each field is written as a merged field / widget object (PDF
//! §12.7.3.1): a single dictionary carrying both the field entries
//! (`/FT`, `/T`, `/TU`, `/TM`, `/V`, `/Ff`) and the widget annotation entries
//! (`/Subtype /Widget`, `/Rect`, `/P`). The object is referenced from
//! `/AcroForm /Fields` and from its page's `/Annots`. `/V` is written as
//! a text string (correct for `/Tx`; button / choice values round-trip
//! their text). A text field whose value changed gets a new normal
//! appearance ([`text_appearance`], trap 11) — each of its widgets when
//! it has several (trap 12); `/NeedAppearances true` still asks the
//! viewer to rebuild what this does not — a field's border and
//! background, and the appearance of a choice field.

use std::collections::HashMap;

use super::objects::{self, Value};
use super::pdf_writer_incremental::{self, DirtyObject};
use super::{pages_tree, text_appearance, text_string, trailer, xref};

/// One field parsed from `/AcroForm /Fields`.
use crate::internal::annotation_io::Entry;

pub(crate) struct FieldData {
    pub ft: String,
    pub partial_name: String,
    /// `/TU` — the name shown to the user, empty when absent.
    pub alternate_name: String,
    /// `/TM` — the name used when the form is exported, empty when
    /// absent.
    pub mapping_name: String,
    pub value: String,
    pub rect: [f64; 4],
    /// 1-based page number the widget sits on, or 0 when unknown.
    pub page_number: i32,
    pub read_only: bool,
    pub required: bool,
    pub exportable: bool,
    /// The `/Ff` bits beyond the three of Table 226, so a field loaded
    /// from a document keeps the ones this crate's model does not name
    /// when the form is written back.
    pub other_flags: i64,
    /// Every OTHER entry of the field dictionary, VERBATIM.
    ///
    /// The whole form is rewritten whenever any field changes, so an
    /// entry this struct does not name would be lost on the way back
    /// out — and that is exactly what happened to `/Opt` and `/MK`
    /// until a field-copy gate caught it: open a document holding a
    /// choice field, touch the form at all, save, and its options were
    /// gone. The old object lingers in the incremental update, so a
    /// text search for `/Opt` still found one and the loss stayed
    /// invisible.
    ///
    /// Carried as raw entries rather than as named fields, the way
    /// `outline_io::OutlineData::carried_action` carries an action the
    /// model cannot describe: naming `/Opt` and `/MK` would fix the
    /// two keys that were noticed and leave the next one to be found
    /// the same way.
    pub carried: Entries,
    /// The root's object number when it is a FAMILY — a field with
    /// `/Kids` — which the rewrite keeps (trap 2). `None` for a merged
    /// field/widget, which is re-emitted under a new number.
    pub family_id: Option<u32>,
    /// A family's widgets, each `(rect, 1-based page or 0)`, in `/Kids`
    /// order, descending through child fields (trap 3). Empty for a
    /// merged field.
    pub widgets: Vec<([f64; 4], i32)>,
    /// Fully qualified: the ancestors' partial names and this one's,
    /// joined by `.` (§12.7.3.2). A root's is its partial name.
    pub full_name: String,
    /// The object number of a field that is not a family — a child
    /// field (trap 7) or a merged root (trap 10) — which a rewrite keeps.
    /// `None` for a family, which keeps `family_id`, and for a root held
    /// directly in `/Fields`, which has no number.
    pub node_id: Option<u32>,
    /// A family's child FIELDS, in `/Kids` order (trap 7). Its widgets
    /// without `/T` are in `widgets`, not here.
    pub children: Vec<FieldData>,
}

/// One field to write. `page_leaf_id` is the page object the widget is
/// attached to.
pub(crate) struct FieldSpec {
    pub ft: String,
    pub partial_name: String,
    pub alternate_name: String,
    pub mapping_name: String,
    pub value: String,
    pub rect: [f64; 4],
    pub page_leaf_id: u32,
    pub read_only: bool,
    pub required: bool,
    /// Whether the field's value is exported with the form — NoExport
    /// is the third bit of §12.7.4 Table 226.
    pub exportable: bool,
    /// The annotation `/F` flags (§12.5.3). `Print` is what a form
    /// field wants by default — a field a viewer will not print is
    /// unusual — but a caller who says otherwise is obeyed.
    pub appearance_flags: i64,
    /// The `/Ff` bits the field type contributes — multiline, combo,
    /// radio and the rest of §12.7.4. ReadOnly and Required come from
    /// the two flags above.
    pub flags: i64,
    /// Entries to emit verbatim beside the named ones — see
    /// [`FieldData::carried`]. A key that the writer sets itself wins,
    /// so a caller cannot use this to override `/T` or `/Rect`.
    pub carried: Entries,
    /// Entries beyond the common ones: `/MaxLen`, `/Q`.
    pub entries: Vec<(&'static str, Entry)>,
    /// A FAMILY read from the document: written back under this object
    /// number as a field dictionary, with no widget entries and on no
    /// page (`acroform_io` traps 1 and 2).
    pub family_id: Option<u32>,
    /// A field rewritten IN PLACE under this number: a child field, with
    /// its `/Parent` (trap 7), or a merged root read from the document
    /// (trap 10). `None` for a field the document did not have.
    pub node_id: Option<u32>,
    /// A family's child fields still in the model. One the document
    /// lists and this does not was deleted (trap 7).
    pub children: Vec<FieldSpec>,
    /// The value the field had when it was read from the document;
    /// `None` for a field the caller created. A text field whose value
    /// differs gets a new appearance (trap 11).
    pub loaded_value: Option<String>,
    /// The options of a radio group the caller BUILT, each with its own
    /// widget (trap 13). Empty for every other field — a loaded group's
    /// widgets are its family's kids, which the document already has.
    pub option_widgets: Vec<OptionWidget>,
}

/// One option of a built radio group: the name of its ON state, and
/// where its widget goes.
#[derive(Debug, Clone)]
pub(crate) struct OptionWidget {
    pub state: String,
    pub rect: [f64; 4],
    pub page_leaf_id: u32,
}

// ---- Read ------------------------------------------------------------

/// Parse the form fields from `bytes`, in `/Fields` order.
pub(crate) fn parse(bytes: &[u8]) -> Vec<FieldData> {
    let Ok(tr) = trailer::parse(bytes) else {
        return Vec::new();
    };
    let objs = build_objs(bytes);
    let page_num_by_id = page_numbers(bytes);

    let Some(catalog) = objs.get(&tr.root_id) else {
        return Vec::new();
    };
    let Some(acroform) = dict_get(catalog, b"AcroForm").and_then(|v| resolve(&objs, &v)) else {
        return Vec::new();
    };
    // `/Fields` may be an indirect array; the writer resolves it too,
    // and a root it finds that this did not read would count as deleted.
    let Some(Value::Array(fields)) = dict_get(&acroform, b"Fields").and_then(|v| resolve(&objs, &v)) else {
        return Vec::new();
    };
    let page_of = |d: &Value| match dict_get(d, b"P") {
        Some(Value::Ref { id, .. }) => *page_num_by_id.get(&id).unwrap_or(&0) as i32,
        _ => 0,
    };
    fields
        .iter()
        .filter_map(|f| read_root(&objs, f, None))
        .map(|root| field_data(&objs, &page_of, root, "", 0))
        .collect()
}

/// The model's view of one field node, and of its child fields.
fn field_data(
    objs: &HashMap<u32, Value>,
    page_of: &dyn Fn(&Value) -> i32,
    root: Root,
    prefix: &str,
    depth: usize,
) -> FieldData {
    let dict = root.dict;
    let partial_name = string_or_name(&dict, b"T");
    let full_name = if prefix.is_empty() { partial_name.clone() } else { format!("{prefix}.{partial_name}") };
    let widgets: Vec<([f64; 4], i32)> = root.widgets.iter().map(|w| (rect_of(w), page_of(w))).collect();
    // A family's rectangle is the union of its widgets' and its page is
    // theirs (trap 3); the parent has neither of its own.
    let (rect, page_number) = if root.family_id.is_some() {
        let rect = widgets
            .iter()
            .map(|(r, _)| *r)
            .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
        (rect.unwrap_or([0.0; 4]), widgets.iter().map(|(_, p)| *p).find(|p| *p > 0).unwrap_or(0))
    } else {
        (rect_of(&dict), page_of(&dict))
    };
    let flags = match dict_get(&dict, b"Ff") {
        Some(Value::Integer(n)) => n,
        _ => 0,
    };
    // Everything the struct above does not name, kept so the rewrite
    // does not drop it — `/Parent` and `/Kids` among it.
    let named: [&[u8]; 10] = [b"Type", b"Subtype", b"FT", b"T", b"TU", b"TM", b"V", b"Rect", b"P", b"Ff"];
    let carried: Entries = match &dict {
        Value::Dict(entries) => {
            entries.iter().filter(|(k, _)| !named.contains(&k.as_slice())).cloned().collect()
        }
        _ => Vec::new(),
    };
    // Child FIELDS — kids with a /T — each with the type it inherits.
    let mut children = Vec::new();
    if root.family_id.is_some() && depth < 32 {
        if let Some(Value::Array(kids)) = dict_get(&dict, b"Kids") {
            for kid in &kids {
                let is_field = resolve(objs, kid).is_some_and(|k| dict_get(&k, b"T").is_some());
                if let Some(child) = is_field.then(|| read_root(objs, kid, Some(&root.ft))).flatten() {
                    children.push(field_data(objs, page_of, child, &full_name, depth + 1));
                }
            }
        }
    }
    FieldData {
        ft: root.ft,
        alternate_name: string_or_name(&dict, b"TU"),
        mapping_name: string_or_name(&dict, b"TM"),
        value: string_or_name(&dict, b"V"),
        partial_name,
        rect,
        page_number,
        read_only: flags & 0x1 != 0,
        required: flags & 0x2 != 0,
        exportable: flags & 0x4 == 0,
        other_flags: flags & !0x7,
        carried,
        family_id: root.family_id,
        widgets,
        full_name,
        node_id: if root.family_id.is_some() && depth == 0 { None } else { root.node_id },
        children,
    }
}

/// A root of `/Fields` as the model reads it.
struct Root {
    dict: Value,
    /// Its own `/FT`, or for a family the first one among its
    /// descendants (§12.7.3.1: `/FT` is inheritable, and a parent may
    /// leave it to its kids).
    ft: String,
    family_id: Option<u32>,
    /// Its object number, when `/Fields` or `/Kids` refers to it.
    node_id: Option<u32>,
    /// A family's widget dictionaries, in `/Kids` order.
    widgets: Vec<Value>,
}

/// Read one `/Fields` entry, or `None` when the model cannot describe
/// it — no field type anywhere, or not a dictionary. What this returns
/// `None` for, [`append`] keeps in `/Fields` untouched (trap 6).
fn read_root(objs: &HashMap<u32, Value>, entry: &Value, inherited: Option<&str>) -> Option<Root> {
    let dict = resolve(objs, entry)?;
    if !matches!(dict, Value::Dict(_)) {
        return None;
    }
    let family_id = match (entry, dict_get(&dict, b"Kids")) {
        (Value::Ref { id, .. }, Some(Value::Array(k))) if !k.is_empty() => Some(*id),
        _ => None,
    };
    let mut ft = match dict_get(&dict, b"FT") {
        Some(Value::Name(n)) => Some(String::from_utf8_lossy(&n).into_owned()),
        _ => None,
    };
    let mut widgets = Vec::new();
    if family_id.is_some() {
        let mut seen = std::collections::HashSet::new();
        descend(objs, &dict, &mut ft, &mut widgets, &mut seen, 0);
    }
    let node_id = match entry {
        Value::Ref { id, .. } => Some(*id),
        _ => None,
    };
    let ft = ft.or_else(|| inherited.map(str::to_string))?;
    Some(Root { dict, ft, family_id, node_id, widgets })
}

/// Every widget under `node`'s `/Kids`, and the first `/FT` met when
/// `ft` has none yet. A node with no `/Kids` is a widget.
fn descend(
    objs: &HashMap<u32, Value>,
    node: &Value,
    ft: &mut Option<String>,
    widgets: &mut Vec<Value>,
    seen: &mut std::collections::HashSet<u32>,
    depth: usize,
) {
    let Some(Value::Array(kids)) = dict_get(node, b"Kids") else { return };
    if depth > 32 {
        return;
    }
    for kid in kids {
        let Value::Ref { id, .. } = kid else { continue };
        if !seen.insert(id) {
            continue;
        }
        let Some(k) = objs.get(&id).cloned() else { continue };
        if ft.is_none() {
            if let Some(Value::Name(n)) = dict_get(&k, b"FT") {
                *ft = Some(String::from_utf8_lossy(&n).into_owned());
            }
        }
        if matches!(dict_get(&k, b"Kids"), Some(Value::Array(_))) {
            descend(objs, &k, ft, widgets, seen, depth + 1);
        } else {
            widgets.push(k);
        }
    }
}

/// Every object number under `node`'s `/Kids`, at any depth.
fn descendants(objs: &HashMap<u32, Value>, node: &Value, out: &mut std::collections::HashSet<u32>, depth: usize) {
    let Some(Value::Array(kids)) = dict_get(node, b"Kids") else { return };
    if depth > 32 {
        return;
    }
    for kid in kids {
        let Value::Ref { id, .. } = kid else { continue };
        if out.insert(id) {
            if let Some(k) = objs.get(&id) {
                descendants(objs, k, out, depth + 1);
            }
        }
    }
}

fn rect_of(d: &Value) -> [f64; 4] {
    match dict_get(d, b"Rect") {
        Some(Value::Array(r)) if r.len() == 4 => [num(&r[0]), num(&r[1]), num(&r[2]), num(&r[3])],
        _ => [0.0; 4],
    }
}

/// Entries of a widget annotation (§12.5.2, §12.5.6.19) — never written
/// on a family's parent, which is a field and not an annotation (trap 1).
const WIDGET_ONLY: [&[u8]; 16] = [
    b"Type", b"Subtype", b"Rect", b"P", b"F", b"H", b"MK", b"A", b"AS", b"AP", b"BS", b"Border", b"C", b"NM",
    b"M", b"StructParent",
];

// ---- Write -----------------------------------------------------------

/// Append an incremental update writing `fields` as the catalog's
/// `/AcroForm /Fields`, attaching each widget to its page's `/Annots`.
/// Returns `None` when the document can't be parsed.
pub(crate) fn append(bytes: &[u8], fields: &[FieldSpec]) -> Option<Vec<u8>> {
    let tr = trailer::parse(bytes).ok()?;
    let objs = build_objs(bytes);
    let mut catalog = match objs.get(&tr.root_id)? {
        Value::Dict(d) => d.clone(),
        _ => return None,
    };

    // THE FIELD OBJECTS THIS REWRITE SUPERSEDES. A merged field is
    // re-emitted below as a NEW object with a NEW id, so the object the
    // current `/Fields` lists is being replaced — and its widget
    // reference has to leave the page's `/Annots`, or it stays there
    // beside the new one, drawn with the old value, and a removed field
    // stays reachable through its page.
    //
    // A FAMILY keeps its number (trap 2), so its widgets stay where
    // they are — unless the model no longer has it: a deleted family
    // takes its widgets with it (trap 4). A root the model could not
    // read is kept as it is, in `/Fields` and on its page (trap 6).
    let old_roots: Vec<Value> = match dict_get(&Value::Dict(catalog.clone()), b"AcroForm")
        .and_then(|v| resolve(&objs, &v))
        .and_then(|form| dict_get(&form, b"Fields"))
        .and_then(|v| resolve(&objs, &v))
    {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    };
    let kept_families: std::collections::HashSet<u32> = fields.iter().filter_map(|f| f.family_id).collect();
    // A merged root the model still has is rewritten under its own number
    // (trap 10): whatever names it by number — /CO, an action, another
    // document's reference — still finds it, and its widget stays where
    // its page lists it.
    let in_place: HashMap<u32, u32> =
        fields.iter().filter(|f| f.family_id.is_none()).filter_map(|f| Some((f.node_id?, f.page_leaf_id))).collect();
    let mut superseded: std::collections::HashSet<u32> = std::collections::HashSet::new();
    let mut unread: Vec<(usize, Value)> = Vec::new();
    for (index, entry) in old_roots.iter().enumerate() {
        let Some(root) = read_root(&objs, entry, None) else {
            unread.push((index, entry.clone()));
            continue;
        };
        match (root.family_id, entry) {
            (Some(id), _) if kept_families.contains(&id) => {}
            (Some(id), _) => {
                superseded.insert(id);
                descendants(&objs, &root.dict, &mut superseded, 0);
            }
            (None, Value::Ref { id, .. }) if !in_place.contains_key(id) => {
                superseded.insert(*id);
            }
            _ => {}
        }
    }

    // The document's form dictionary: the base of the one written below,
    // and the defaults — /DA, /Q, /DR — a text appearance falls back on.
    let form: Entries = match dict_get(&Value::Dict(catalog.clone()), b"AcroForm").and_then(|v| resolve(&objs, &v)) {
        Some(Value::Dict(entries)) => entries,
        _ => Vec::new(),
    };

    let mut next_id = tr.size as u32;
    let acroform_id = next_id;
    next_id += 1;

    let mut dirty: Vec<DirtyObject> = Vec::new();
    let mut field_refs: Vec<Value> = Vec::with_capacity(fields.len());
    // Widget refs to attach, grouped by page object.
    let mut by_page: HashMap<u32, Vec<Value>> = HashMap::new();

    for spec in fields {
        if spec.family_id.is_none() && spec.node_id.is_none() && !spec.option_widgets.is_empty() {
            let id = emit_built_radio_group(&objs, spec, &mut next_id, &mut dirty, &mut by_page);
            field_refs.push(Value::Ref { id, gen: 0 });
            continue;
        }
        if let Some(id) = spec.family_id {
            emit_family(&objs, &form, spec, id, &mut next_id, &mut dirty, &mut superseded);
            field_refs.push(Value::Ref { id, gen: 0 });
            continue;
        }
        let id = spec.node_id.unwrap_or_else(|| {
            next_id += 1;
            next_id - 1
        });
        let dict = with_appearance(&objs, &form, spec, merged_dict(&objs, spec), &mut next_id, &mut dirty);
        dirty.push(DirtyObject { id, generation: 0, value: Value::Dict(dict) });
        field_refs.push(Value::Ref { id, gen: 0 });
        by_page.entry(spec.page_leaf_id).or_default().push(Value::Ref { id, gen: 0 });
    }

    // Roots the model could not read, back where they were.
    for (index, entry) in unread {
        field_refs.insert(index.min(field_refs.len()), entry);
    }

    // The /AcroForm dictionary: the document's own, with the new /Fields.
    // Every other entry stays as it was (trap 10) — /DR above all, which
    // defines the fonts every field's /DA names; /CO, /SigFlags, /Q and
    // /XFA besides. Only a form with no default appearance gets one.
    let mut acroform = form;
    set_entry(&mut acroform, b"Fields", Value::Array(field_refs));
    set_entry(&mut acroform, b"NeedAppearances", Value::Bool(true));
    if !acroform.iter().any(|(k, _)| k.as_slice() == b"DA") {
        acroform.push((b"DA".to_vec(), Value::String(b"/Helv 0 Tf 0 g".to_vec())));
    }
    dirty.push(DirtyObject { id: acroform_id, generation: 0, value: Value::Dict(acroform) });

    set_entry(&mut catalog, b"AcroForm", Value::Ref { id: acroform_id, gen: 0 });
    dirty.push(DirtyObject { id: tr.root_id, generation: 0, value: Value::Dict(catalog) });

    // Attach each widget to its page's /Annots, AFTER dropping the
    // references to the field objects this rewrite supersedes. Every
    // page that held such a reference is rewritten — including a page
    // that gains no new widget, which is where a REMOVED field's
    // widget would otherwise have stayed.
    let mut pages: Vec<u32> = by_page.keys().copied().collect();
    for (id, value) in &objs {
        let Value::Dict(d) = value else { continue };
        let holds_superseded = matches!(
            dict_get(&Value::Dict(d.clone()), b"Annots").and_then(|v| resolve(&objs, &v)),
            Some(Value::Array(a)) if a.iter().any(|v| matches!(v, Value::Ref { id: r, .. }
                if superseded.contains(r) || in_place.get(r).is_some_and(|page| page != id)))
        );
        if holds_superseded && !pages.contains(id) {
            pages.push(*id);
        }
    }
    for leaf_id in pages {
        let mut page_dict = match objs.get(&leaf_id) {
            Some(Value::Dict(d)) => d.clone(),
            _ => continue,
        };
        let mut annots: Vec<Value> = match dict_get(&Value::Dict(page_dict.clone()), b"Annots")
            .and_then(|v| resolve(&objs, &v))
        {
            // Off this page: what the rewrite supersedes, and a field kept
            // in place whose page is now another.
            Some(Value::Array(a)) => a
                .into_iter()
                .filter(|v| {
                    !matches!(v, Value::Ref { id, .. }
                        if superseded.contains(id) || in_place.get(id).is_some_and(|page| *page != leaf_id))
                })
                .collect(),
            _ => Vec::new(),
        };
        // A widget already listed keeps its place in the order.
        for widget in by_page.get(&leaf_id).into_iter().flatten() {
            if !annots.contains(widget) {
                annots.push(widget.clone());
            }
        }
        set_entry(&mut page_dict, b"Annots", Value::Array(annots));
        dirty.push(DirtyObject { id: leaf_id, generation: 0, value: Value::Dict(page_dict) });
    }

    super::action_destination::resolve_all(bytes, &mut dirty);
    pdf_writer_incremental::append_incremental(bytes, &dirty).ok()
}

/// The widget entries of §12.5.6.19 a field built as a merged
/// field/widget carries, and which a FAMILY's field dictionary must not
/// (trap 1): its kids are the widgets.
const WIDGET_KEYS: [&[u8]; 9] = [b"Type", b"Subtype", b"Rect", b"P", b"F", b"AS", b"H", b"MK", b"BS"];

/// Write a radio group the caller built as a family (trap 13): a field
/// dictionary with `/Opt` and `/Kids`, and one widget per option at the
/// option's own rectangle, whose normal appearance has two states —
/// `/Off` and the option's name — and whose `/AS` is the option's name
/// when it is the group's value. The widgets go on their pages; the
/// field goes on none. Returns the field's object number.
fn emit_built_radio_group(
    objs: &HashMap<u32, Value>,
    spec: &FieldSpec,
    next_id: &mut u32,
    dirty: &mut Vec<DirtyObject>,
    by_page: &mut HashMap<u32, Vec<Value>>,
) -> u32 {
    let mut alloc = || {
        *next_id += 1;
        *next_id - 1
    };
    let field_id = alloc();
    let merged = merged_dict(objs, spec);
    let widget_entries: Entries =
        merged.iter().filter(|(k, _)| matches!(k.as_slice(), b"H" | b"MK" | b"BS")).cloned().collect();
    let mut field: Entries = merged.into_iter().filter(|(k, _)| !WIDGET_KEYS.contains(&k.as_slice())).collect();

    let mut kids = Vec::with_capacity(spec.option_widgets.len());
    for option in &spec.option_widgets {
        let kid_id = alloc();
        let [llx, lly, urx, ury] = option.rect;
        let (width, height) = ((urx - llx).abs(), (ury - lly).abs());
        let off = alloc();
        dirty.push(DirtyObject { id: off, generation: 0, value: radio_appearance(width, height, false) });
        let on = alloc();
        dirty.push(DirtyObject { id: on, generation: 0, value: radio_appearance(width, height, true) });
        let state = option.state.clone().into_bytes();
        let shown = if option.state == spec.value { state.clone() } else { b"Off".to_vec() };
        let mut kid: Entries = vec![
            (b"Type".to_vec(), Value::Name(b"Annot".to_vec())),
            (b"Subtype".to_vec(), Value::Name(b"Widget".to_vec())),
            (b"Rect".to_vec(), Value::Array(option.rect.iter().map(|c| Value::Real(*c)).collect())),
            (b"P".to_vec(), Value::Ref { id: option.page_leaf_id, gen: 0 }),
            (b"F".to_vec(), Value::Integer(spec.appearance_flags)),
            (b"Parent".to_vec(), Value::Ref { id: field_id, gen: 0 }),
            (
                b"AP".to_vec(),
                Value::Dict(vec![(
                    b"N".to_vec(),
                    Value::Dict(vec![
                        (b"Off".to_vec(), Value::Ref { id: off, gen: 0 }),
                        (state, Value::Ref { id: on, gen: 0 }),
                    ]),
                )]),
            ),
            (b"AS".to_vec(), Value::Name(shown)),
        ];
        kid.extend(widget_entries.iter().cloned());
        dirty.push(DirtyObject { id: kid_id, generation: 0, value: Value::Dict(kid) });
        by_page.entry(option.page_leaf_id).or_default().push(Value::Ref { id: kid_id, gen: 0 });
        kids.push(Value::Ref { id: kid_id, gen: 0 });
    }
    let options = spec.option_widgets.iter().map(|o| Value::String(text_string::encode(&o.state))).collect();
    set_entry(&mut field, b"Opt", Value::Array(options));
    set_entry(&mut field, b"Kids", Value::Array(kids));
    dirty.push(DirtyObject { id: field_id, generation: 0, value: Value::Dict(field) });
    field_id
}

/// A radio button's appearance in a `width` × `height` box: an outlined
/// circle, and for the ON state a filled dot inside it — the Circle
/// style (trap 13).
fn radio_appearance(width: f64, height: f64, on: bool) -> Value {
    fn circle(cx: f64, cy: f64, r: f64) -> String {
        // Four Bézier quarters; k is the standard circle constant.
        let k = 0.552_284_75 * r;
        format!(
            "{x0} {cy} m {x0} {a} {b} {y1} {cx} {y1} c {c} {y1} {x1} {a} {x1} {cy} c \
             {x1} {d} {c} {y0} {cx} {y0} c {b} {y0} {x0} {d} {x0} {cy} c",
            x0 = fmt(cx - r),
            x1 = fmt(cx + r),
            y0 = fmt(cy - r),
            y1 = fmt(cy + r),
            a = fmt(cy + k),
            d = fmt(cy - k),
            b = fmt(cx - k),
            c = fmt(cx + k),
            cx = fmt(cx),
            cy = fmt(cy),
        )
    }
    fn fmt(v: f64) -> String {
        let s = format!("{v:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
    let (cx, cy) = (width / 2.0, height / 2.0);
    let r = (width.min(height) / 2.0 - 0.5).max(0.0);
    let mut body = format!("q 1 w 0 G {} s", circle(cx, cy, r));
    if on {
        body.push_str(&format!(" 0 g {} f", circle(cx, cy, r * 0.45)));
    }
    body.push_str(" Q");
    Value::Stream {
        dict: vec![
            (b"Type".to_vec(), Value::Name(b"XObject".to_vec())),
            (b"Subtype".to_vec(), Value::Name(b"Form".to_vec())),
            (b"BBox".to_vec(), Value::Array(vec![Value::Integer(0), Value::Integer(0), Value::Real(width), Value::Real(height)])),
        ],
        body: body.into_bytes(),
    }
}

/// `dict` — a merged text field's dictionary — with a NEW normal
/// appearance when its value changed (trap 11): a viewer draws /AP, not
/// /V, and would go on showing the old text. The old appearance is
/// replaced, not added to. Fields whose value did not change, and
/// fields of other types, are returned as they are.
fn with_appearance(
    objs: &HashMap<u32, Value>,
    form: &Entries,
    spec: &FieldSpec,
    mut dict: Entries,
    next_id: &mut u32,
    dirty: &mut Vec<DirtyObject>,
) -> Entries {
    if !text_changed(spec) {
        return dict;
    }
    let ap = text_appearance_for(objs, form, &dict, &dict, spec.rect, &spec.value, next_id, dirty);
    set_entry(&mut dict, b"AP", ap);
    dict
}

/// Whether a text field's value is new to the document: changed since it
/// was read, or set on a field that was not.
fn text_changed(spec: &FieldSpec) -> bool {
    let changed = match &spec.loaded_value {
        Some(old) => *old != spec.value,
        None => !spec.value.is_empty(),
    };
    spec.ft == "Tx" && changed
}

/// A new normal appearance for one widget of a text field, as an `/AP`
/// dictionary; the stream goes into `dirty` under a new number. `widget`
/// is the widget's own dictionary and `field` the field's — the same
/// dictionary for a merged field (trap 11), the parent for a shared one
/// (trap 12). /DA and /Q are the widget's, else the field's, else the
/// form's; /Ff and /MaxLen are the field's.
#[allow(clippy::too_many_arguments)]
fn text_appearance_for(
    objs: &HashMap<u32, Value>,
    form: &Entries,
    widget: &Entries,
    field: &Entries,
    rect: [f64; 4],
    value: &str,
    next_id: &mut u32,
    dirty: &mut Vec<DirtyObject>,
) -> Value {
    let get = |d: &Entries, key: &[u8]| d.iter().find(|(k, _)| k.as_slice() == key).map(|(_, v)| v.clone());
    let inherited = |key: &[u8]| get(widget, key).or_else(|| get(field, key)).or_else(|| get(form, key));
    let da = match inherited(b"DA").and_then(|v| resolve(objs, &v)) {
        Some(Value::String(s)) => s,
        _ => b"/Helv 0 Tf 0 g".to_vec(),
    };
    let integer = |v: Option<Value>| match v.and_then(|v| resolve(objs, &v)) {
        Some(Value::Integer(n)) => Some(n),
        _ => None,
    };
    let flags = integer(get(field, b"Ff")).unwrap_or(0);
    let max_len = integer(get(field, b"MaxLen")).filter(|n| *n > 0);
    let fonts: Entries = match inherited(b"DR")
        .and_then(|v| resolve(objs, &v))
        .and_then(|dr| dict_get(&dr, b"Font"))
        .and_then(|v| resolve(objs, &v))
    {
        Some(Value::Dict(fonts)) => fonts,
        _ => Vec::new(),
    };
    let [llx, lly, urx, ury] = rect;
    let text_field = text_appearance::TextField {
        width: (urx - llx).abs(),
        height: (ury - lly).abs(),
        da: &da,
        quadding: integer(inherited(b"Q")).unwrap_or(0),
        multiline: flags & (1 << 12) != 0,
        comb: max_len.filter(|_| flags & (1 << 24) != 0).map(|n| n as usize),
        value,
    };
    let stream = text_appearance::build(&text_field, &fonts, &|v| resolve(objs, v));
    let id = *next_id;
    *next_id += 1;
    dirty.push(DirtyObject { id, generation: 0, value: stream });
    Value::Dict(vec![(b"N".to_vec(), Value::Ref { id, gen: 0 })])
}

/// A field merged with its only widget (§12.7.3.1): field entries and
/// widget entries in one dictionary.
fn merged_dict(objs: &HashMap<u32, Value>, spec: &FieldSpec) -> Entries {
    let flags = (spec.read_only as i64)
        | ((spec.required as i64) << 1)
        | ((!spec.exportable as i64) << 2)
        | spec.flags;
    let mut dict: Vec<(Vec<u8>, Value)> = vec![
        (b"Type".to_vec(), Value::Name(b"Annot".to_vec())),
        (b"Subtype".to_vec(), Value::Name(b"Widget".to_vec())),
        (b"FT".to_vec(), Value::Name(spec.ft.clone().into_bytes())),
        (b"T".to_vec(), Value::String(text_string::encode(&spec.partial_name))),
        (b"Rect".to_vec(), Value::Array(spec.rect.iter().map(|c| Value::Real(*c)).collect())),
        (b"P".to_vec(), Value::Ref { id: spec.page_leaf_id, gen: 0 }),
        (b"F".to_vec(), Value::Integer(spec.appearance_flags)),
    ];
    // §12.7.4.1 Table 220: /TU is what a viewer shows the user — a
    // tooltip, or the label a screen reader reads — and /TM the name the
    // field exports under. Each is written when given.
    if !spec.alternate_name.is_empty() {
        dict.push((b"TU".to_vec(), Value::String(text_string::encode(&spec.alternate_name))));
    }
    if !spec.mapping_name.is_empty() {
        dict.push((b"TM".to_vec(), Value::String(text_string::encode(&spec.mapping_name))));
    }
    if !spec.value.is_empty() {
        // §12.7.4.2.3: a button field's value is the NAME of its state —
        // /Yes, /Off, an export value — while a text or choice field's is
        // a string. Writing a name as a string leaves a checkbox reading
        // as unchecked in every viewer.
        let value = if spec.ft == "Btn" {
            Value::Name(spec.value.clone().into_bytes())
        } else {
            Value::String(text_string::encode(&spec.value))
        };
        dict.push((b"V".to_vec(), value));
        // A viewer draws /AS, not /V (trap 8): a button's appearance state
        // follows its value — that state when the widget has it, /Off
        // when it has not, which is what the canonical writes.
        if spec.ft == "Btn" {
            if let Some(state) = appearance_state(objs, &spec.carried, &spec.value) {
                dict.push((b"AS".to_vec(), Value::Name(state)));
            }
        }
    }
    if flags != 0 {
        dict.push((b"Ff".to_vec(), Value::Integer(flags)));
    }
    for (key, entry) in &spec.entries {
        dict.push((key.as_bytes().to_vec(), entry.to_value()));
    }
    // The carried entries last, and only where the writer has not
    // already set the key: a key this writer owns — `/T`, `/Rect`, `/P`
    // — must not be overridden by a stale value carried in from the
    // document the field was read out of.
    for (key, value) in &spec.carried {
        if dict.iter().any(|(k, _)| k == key) {
            continue;
        }
        dict.push((key.clone(), value.clone()));
    }
    dict
}

/// The appearance state a button widget with entries `widget` shows for
/// `value`: `value` when its normal appearance has that state, `Off`
/// when it has not (traps 5 and 8). `None` when it has no normal
/// appearance dictionary to choose from.
fn appearance_state(objs: &HashMap<u32, Value>, widget: &Entries, value: &str) -> Option<Vec<u8>> {
    let states = dict_get(&Value::Dict(widget.clone()), b"AP")
        .and_then(|ap| resolve(objs, &ap))
        .and_then(|ap| dict_get(&ap, b"N"))
        .and_then(|n| resolve(objs, &n));
    let Some(Value::Dict(states)) = states else { return None };
    let on = states.iter().any(|(s, _)| s.as_slice() == value.as_bytes());
    Some(if on { value.as_bytes().to_vec() } else { b"Off".to_vec() })
}

/// Write a family under its own number, and its child fields in place
/// under theirs (traps 2 and 7). A child field the document lists and
/// the model no longer has leaves the parent's `/Kids`, and its number
/// — with everything beneath it — goes into `superseded`, which takes
/// its widgets off their page.
fn emit_family(
    objs: &HashMap<u32, Value>,
    form: &Entries,
    spec: &FieldSpec,
    id: u32,
    next_id: &mut u32,
    dirty: &mut Vec<DirtyObject>,
    superseded: &mut std::collections::HashSet<u32>,
) {
    let (mut parent, kids) = family_parent(objs, form, spec, id, next_id);
    let kept: std::collections::HashSet<u32> = spec.children.iter().filter_map(|c| c.node_id).collect();
    if let Some(Value::Array(listed)) = objs.get(&id).and_then(|p| dict_get(p, b"Kids")) {
        let mut remaining = Vec::with_capacity(listed.len());
        for kid in listed {
            let child_field = match &kid {
                Value::Ref { id: k, .. } => objs.get(k).is_some_and(|d| dict_get(d, b"T").is_some()).then_some(*k),
                _ => None,
            };
            match child_field {
                Some(k) if !kept.contains(&k) => {
                    superseded.insert(k);
                    if let Some(d) = objs.get(&k) {
                        descendants(objs, d, superseded, 0);
                    }
                }
                _ => remaining.push(kid),
            }
        }
        set_entry(&mut parent, b"Kids", Value::Array(remaining));
    }
    dirty.push(DirtyObject { id, generation: 0, value: Value::Dict(parent) });
    dirty.extend(kids);
    for child in &spec.children {
        let Some(child_id) = child.node_id else { continue };
        match child.family_id {
            Some(_) => emit_family(objs, form, child, child_id, next_id, dirty, superseded),
            None => {
                let dict = with_appearance(objs, form, child, merged_dict(objs, child), next_id, dirty);
                dirty.push(DirtyObject { id: child_id, generation: 0, value: Value::Dict(dict) });
            }
        }
    }
}

/// A family's parent as a FIELD dictionary under its own number, and
/// the kids whose appearance state the value moves.
///
/// The model's named entries first, then what it carried — `/Kids`
/// above all — and nothing that belongs to a widget (trap 1). For a
/// button family the value names the ON state of one kid (§12.7.4.2.4):
/// that kid's `/AS` becomes the value and every other kid's `/Off`
/// (trap 5), or the old button stays drawn as selected.
fn family_parent(
    objs: &HashMap<u32, Value>,
    form: &Entries,
    spec: &FieldSpec,
    id: u32,
    next_id: &mut u32,
) -> (Entries, Vec<DirtyObject>) {
    let flags = (spec.read_only as i64)
        | ((spec.required as i64) << 1)
        | ((!spec.exportable as i64) << 2)
        | spec.flags;
    // `/FT` only where the parent had one: a type read from the kids is
    // theirs, and writing it on the parent would retype the field (trap 6).
    let own_ft = objs.get(&id).is_some_and(|p| dict_get(p, b"FT").is_some());
    let mut dict: Entries = Vec::new();
    if own_ft {
        dict.push((b"FT".to_vec(), Value::Name(spec.ft.clone().into_bytes())));
    }
    dict.push((b"T".to_vec(), Value::String(text_string::encode(&spec.partial_name))));
    if !spec.alternate_name.is_empty() {
        dict.push((b"TU".to_vec(), Value::String(text_string::encode(&spec.alternate_name))));
    }
    if !spec.mapping_name.is_empty() {
        dict.push((b"TM".to_vec(), Value::String(text_string::encode(&spec.mapping_name))));
    }
    let button = spec.ft == "Btn";
    if !spec.value.is_empty() {
        let value = if button {
            Value::Name(spec.value.clone().into_bytes())
        } else {
            Value::String(text_string::encode(&spec.value))
        };
        dict.push((b"V".to_vec(), value));
    }
    if flags != 0 {
        dict.push((b"Ff".to_vec(), Value::Integer(flags)));
    }
    let extra = spec.entries.iter().map(|(k, e)| (k.as_bytes().to_vec(), e.to_value()));
    for (key, value) in extra.chain(spec.carried.iter().cloned()) {
        if WIDGET_ONLY.contains(&key.as_slice()) || dict.iter().any(|(k, _)| *k == key) {
            continue;
        }
        dict.push((key, value));
    }

    let mut kids_dirty = Vec::new();
    if button && !spec.value.is_empty() {
        let kids = match objs.get(&id).and_then(|p| dict_get(p, b"Kids")) {
            Some(Value::Array(k)) => k,
            _ => Vec::new(),
        };
        for kid in kids {
            let Value::Ref { id: kid_id, .. } = kid else { continue };
            let Some(Value::Dict(mut k)) = objs.get(&kid_id).cloned() else { continue };
            // A child FIELD has its own value; only widgets are moved.
            if k.iter().any(|(key, _)| key.as_slice() == b"T") {
                continue;
            }
            let Some(state) = appearance_state(objs, &k, &spec.value) else { continue };
            if dict_get(&Value::Dict(k.clone()), b"AS") != Some(Value::Name(state.clone())) {
                set_entry(&mut k, b"AS", Value::Name(state));
                kids_dirty.push(DirtyObject { id: kid_id, generation: 0, value: Value::Dict(k) });
            }
        }
    }
    // A shared text field: every widget is drawn from its own /AP, at its
    // own rectangle (trap 12).
    if text_changed(spec) {
        let kids = match objs.get(&id).and_then(|p| dict_get(p, b"Kids")) {
            Some(Value::Array(k)) => k,
            _ => Vec::new(),
        };
        let mut streams = Vec::new();
        for kid in kids {
            let Value::Ref { id: kid_id, .. } = kid else { continue };
            let Some(Value::Dict(mut k)) = objs.get(&kid_id).cloned() else { continue };
            if k.iter().any(|(key, _)| key.as_slice() == b"T") {
                continue;
            }
            let Some(Value::Array(r)) = dict_get(&Value::Dict(k.clone()), b"Rect").and_then(|v| resolve(objs, &v)) else {
                continue;
            };
            let n: Vec<f64> = r
                .iter()
                .filter_map(|x| match x {
                    Value::Integer(i) => Some(*i as f64),
                    Value::Real(f) => Some(*f),
                    _ => None,
                })
                .collect();
            let [a, b, c, d] = n[..] else { continue };
            let ap = text_appearance_for(objs, form, &k, &dict, [a, b, c, d], &spec.value, next_id, &mut streams);
            set_entry(&mut k, b"AP", ap);
            kids_dirty.push(DirtyObject { id: kid_id, generation: 0, value: Value::Dict(k) });
        }
        kids_dirty.extend(streams);
    }
    (dict, kids_dirty)
}

/// Append an incremental update that removes the catalog's
/// `/AcroForm`, so the document carries no interactive form at all
/// (§12.7.2: the form IS that entry). Returns `None` when the document
/// cannot be parsed, or when there was no form to remove.
pub(crate) fn remove(bytes: &[u8]) -> Option<Vec<u8>> {
    let tr = trailer::parse(bytes).ok()?;
    let objs = build_objs(bytes);
    let mut catalog = match objs.get(&tr.root_id)? {
        Value::Dict(d) => d.clone(),
        _ => return None,
    };
    let before = catalog.len();
    catalog.retain(|(key, _)| key.as_slice() != b"AcroForm");
    if catalog.len() == before {
        return None;
    }
    let dirty = vec![DirtyObject { id: tr.root_id, generation: 0, value: Value::Dict(catalog) }];
    pdf_writer_incremental::append_incremental(bytes, &dirty).ok()
}

/// Resolve a 1-based page number to its page-object id.
pub(crate) fn page_leaf_for_number(bytes: &[u8], page_number: i32) -> Option<u32> {
    let tree = pages_tree::parse(bytes).ok()?;
    let idx = if page_number >= 1 { page_number as usize - 1 } else { 0 };
    tree.leaves.get(idx).map(|l| l.id)
}

// ---- Shared helpers --------------------------------------------------

fn build_objs(bytes: &[u8]) -> HashMap<u32, Value> {
    let mut objs = HashMap::new();
    if let Ok(table) = xref::parse(bytes) {
        for entry in &table.entries {
            if let xref::Entry::InUse { id, offset, .. } = *entry {
                if let Ok(o) = objects::parse_object(bytes, offset as usize) {
                    objs.insert(id, o.value);
                }
            }
        }
    }
    objs
}

fn page_numbers(bytes: &[u8]) -> HashMap<u32, u64> {
    let mut m = HashMap::new();
    if let Ok(tree) = pages_tree::parse(bytes) {
        for leaf in &tree.leaves {
            m.insert(leaf.id, leaf.pagenum);
        }
    }
    m
}

fn resolve(objs: &HashMap<u32, Value>, v: &Value) -> Option<Value> {
    match v {
        Value::Ref { id, .. } => objs.get(id).cloned(),
        other => Some(other.clone()),
    }
}

fn dict_get(v: &Value, key: &[u8]) -> Option<Value> {
    let entries = match v {
        Value::Dict(e) => e,
        Value::Stream { dict, .. } => dict,
        _ => return None,
    };
    entries.iter().find(|(k, _)| k.as_slice() == key).map(|(_, val)| val.clone())
}

pub(crate) fn set_entry(entries: &mut Vec<(Vec<u8>, Value)>, key: &[u8], value: Value) {
    if let Some(slot) = entries.iter_mut().find(|(k, _)| k.as_slice() == key) {
        slot.1 = value;
    } else {
        entries.push((key.to_vec(), value));
    }
}

/// A text entry — `/T`, `/V`, `/TU` — as the text it holds: a string
/// is a text string (§7.9.2.2, trap 10), a name its bytes.
pub(crate) fn string_or_name(v: &Value, key: &[u8]) -> String {
    match dict_get(v, key) {
        Some(Value::String(b)) => text_string::decode(&b),
        Some(Value::Name(b)) => String::from_utf8_lossy(&b).into_owned(),
        _ => String::new(),
    }
}

fn num(v: &Value) -> f64 {
    match v {
        Value::Integer(n) => *n as f64,
        Value::Real(r) => *r,
        _ => 0.0,
    }
}

/// Field entries that belong to the FIELD half of a merged
/// field/widget object (§12.7.3.1), and therefore travel from a parent
/// into a widget being promoted. Everything else on the parent — and
/// `/Kids` above all — stays behind.
/// A dictionary's entries, as `objects` hands them over. Named because
/// the promotion below builds several of these and clippy is right that
/// the raw type is a mouthful.
pub(crate) type Entries = Vec<(Vec<u8>, Value)>;

/// The nine field-half entries that travel when a field is copied
/// or promoted. Shared with `form_field_copy`, which is the second
/// user — the point at which this stopped being private to the
/// promote path.
pub(crate) const FIELD_ENTRIES: [&[u8]; 9] =
    [b"FT", b"TU", b"TM", b"V", b"DV", b"Ff", b"DA", b"Q", b"MaxLen"];

/// Promote the widgets of `page_number` out of the multi-appearance
/// fields they belong to, making each a field of its own.
///
/// A field with appearances on several pages is a PARENT carrying
/// `/Kids` and one widget per page, each with its own `/Rect`, `/P` and
/// `/AP`. This takes the widgets on the named page out of that
/// arrangement: each becomes a merged field/widget object of its own,
/// with the parent's field entries copied in and `/Parent` dropped.
///
/// THE PROMOTED WIDGET KEEPS ITS OBJECT ID, so the page's `/Annots`
/// goes on pointing at it and needs no rewrite. Allocating a fresh
/// object would mean editing every `/Annots` that referenced the old
/// one — more work and more to get wrong.
///
/// A parent left with one kid is NOT merged back into a single object.
/// That is legal PDF (§12.7.3.1 allows a parent with any number of
/// kids) and the alternative would orphan the kid its page's `/Annots`
/// still references.
///
/// NAMING DIVERGES FROM THE REFERENCE IMPLEMENTATION, DELIBERATELY. It
/// names every promoted field `<parent>0` with no uniqueness check, so
/// promoting two widgets of one field — or promoting into a document
/// that already has a `<parent>0` — produces two siblings with the same
/// partial name. §12.7.3.1 requires a fully qualified field name to be
/// unique, and a viewer resolving the duplicate has two candidates.
/// This takes `<parent>0`, then `<parent>1`, `<parent>2` and so on,
/// which matches the reference implementation in the single-promotion
/// case and is well-formed where it is not.
///
/// `None` when nothing was promoted: no form, no such page, or no
/// multi-appearance widget on it. The caller then leaves the document
/// alone.
pub(crate) fn make_independent(bytes: &[u8], page_number: i32) -> Option<Vec<u8>> {
    let tr = trailer::parse(bytes).ok()?;
    let objs = build_objs(bytes);
    let catalog = objs.get(&tr.root_id)?;
    let Value::Dict(acroform) = resolve(&objs, &dict_get(catalog, b"AcroForm")?)? else {
        return None;
    };
    let fields = match resolve(&objs, &dict_get(&Value::Dict(acroform.clone()), b"Fields")?)? {
        Value::Array(items) => items,
        _ => return None,
    };
    let target_leaf = page_leaf_for_number(bytes, page_number)?;

    // Every partial name already in use, so a promoted field can be
    // given one that is not.
    let mut taken: Vec<String> = Vec::new();
    for field in &fields {
        if let Some(dict) = resolve(&objs, field) {
            let name = string_or_name(&dict, b"T");
            if !name.is_empty() {
                taken.push(name);
            }
        }
    }

    let mut dirty: Vec<DirtyObject> = Vec::new();
    let mut extra_field_refs: Vec<Value> = Vec::new();
    let mut parents_to_rewrite: Vec<(u32, Entries)> = Vec::new();

    for field in &fields {
        let Value::Ref { id: parent_id, .. } = field else { continue };
        let Some(Value::Dict(parent)) = objs.get(parent_id).cloned() else { continue };
        let Some(Value::Array(kids)) = dict_get(&Value::Dict(parent.clone()), b"Kids") else {
            continue;
        };

        let mut remaining: Vec<Value> = Vec::new();
        let mut promoted: Vec<(u32, Entries)> = Vec::new();
        for kid in &kids {
            let Value::Ref { id: kid_id, .. } = kid else {
                remaining.push(kid.clone());
                continue;
            };
            let Some(Value::Dict(kid_dict)) = objs.get(kid_id).cloned() else {
                remaining.push(kid.clone());
                continue;
            };
            let on_target = matches!(
                dict_get(&Value::Dict(kid_dict.clone()), b"P"),
                Some(Value::Ref { id, .. }) if id == target_leaf
            );
            if on_target {
                promoted.push((*kid_id, kid_dict));
            } else {
                remaining.push(kid.clone());
            }
        }
        if promoted.is_empty() {
            continue;
        }

        let parent_name = string_or_name(&Value::Dict(parent.clone()), b"T");
        for (kid_id, kid_dict) in promoted {
            let mut merged: Entries = kid_dict
                .iter()
                .filter(|(k, _)| k.as_slice() != b"Parent")
                .cloned()
                .collect();
            set_entry(&mut merged, b"Type", Value::Name(b"Annot".to_vec()));
            set_entry(&mut merged, b"Subtype", Value::Name(b"Widget".to_vec()));
            // The parent's field half travels; a value the kid already
            // carries wins, since a kid may override.
            for key in FIELD_ENTRIES {
                if dict_get(&Value::Dict(merged.clone()), key).is_some() {
                    continue;
                }
                if let Some(value) = dict_get(&Value::Dict(parent.clone()), key) {
                    set_entry(&mut merged, key, value);
                }
            }
            let name = unique_name(&parent_name, &mut taken);
            set_entry(&mut merged, b"T", Value::String(text_string::encode(&name)));

            dirty.push(DirtyObject { id: kid_id, generation: 0, value: Value::Dict(merged) });
            extra_field_refs.push(Value::Ref { id: kid_id, gen: 0 });
        }

        let mut new_parent: Entries =
            parent.iter().filter(|(k, _)| k.as_slice() != b"Kids").cloned().collect();
        if !remaining.is_empty() {
            new_parent.push((b"Kids".to_vec(), Value::Array(remaining)));
        }
        parents_to_rewrite.push((*parent_id, new_parent));
    }

    if dirty.is_empty() {
        return None;
    }

    // A parent left with no kids has nothing to draw and is dropped
    // from /Fields; the widgets that were its kids are fields now.
    let mut emptied: Vec<u32> = Vec::new();
    for (parent_id, new_parent) in parents_to_rewrite {
        let has_kids = new_parent.iter().any(|(k, _)| k.as_slice() == b"Kids");
        if has_kids {
            dirty.push(DirtyObject {
                id: parent_id,
                generation: 0,
                value: Value::Dict(new_parent),
            });
        } else {
            emptied.push(parent_id);
        }
    }

    let mut new_fields: Vec<Value> = fields
        .into_iter()
        .filter(|f| !matches!(f, Value::Ref { id, .. } if emptied.contains(id)))
        .collect();
    new_fields.extend(extra_field_refs);

    let mut new_acroform: Entries = acroform.clone();
    set_entry(&mut new_acroform, b"Fields", Value::Array(new_fields));
    set_entry(&mut new_acroform, b"NeedAppearances", Value::Bool(true));

    // /AcroForm may be a direct dictionary in the catalog or an object
    // of its own; only the latter can be rewritten on its own.
    match dict_get(catalog, b"AcroForm") {
        Some(Value::Ref { id, .. }) => {
            dirty.push(DirtyObject {
                id,
                generation: 0,
                value: Value::Dict(new_acroform),
            });
        }
        _ => {
            let Value::Dict(catalog_dict) = catalog else { return None };
            let mut new_catalog = catalog_dict.clone();
            set_entry(&mut new_catalog, b"AcroForm", Value::Dict(new_acroform));
            dirty.push(DirtyObject {
                id: tr.root_id,
                generation: 0,
                value: Value::Dict(new_catalog),
            });
        }
    }

    pdf_writer_incremental::append_incremental(bytes, &dirty).ok()
}

/// `<base>0`, then `<base>1`, `<base>2` … skipping what is already
/// taken, and recording the result so the next call skips it too.
pub(crate) fn unique_name(base: &str, taken: &mut Vec<String>) -> String {
    for suffix in 0..u32::MAX {
        let candidate = format!("{base}{suffix}");
        if !taken.contains(&candidate) {
            taken.push(candidate.clone());
            return candidate;
        }
    }
    base.to_string()
}

#[cfg(test)]
mod independent_tests {
    use super::*;

    /// A two-page PDF with ONE field whose appearances are on both
    /// pages: a parent carrying `/Kids` and a widget per page. This
    /// crate's own writer never produces that shape — it writes merged
    /// field/widget objects — so the input has to be authored by hand,
    /// which is also the only way to be sure what is under test.
    fn shared_field_pdf(extra_field: Option<&str>) -> Vec<u8> {
        // 1 catalog, 2 pages node, 3+4 pages, 5 parent, 6+7 kids,
        // 8 acroform, 9 the optional extra field.
        let extra_ref = if extra_field.is_some() { " 9 0 R" } else { "" };
        let mut objs: Vec<String> = vec![
            "<< /Type /Catalog /Pages 2 0 R /AcroForm 8 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Annots [6 0 R] >>".into(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Annots [7 0 R{}] >>",
                if extra_field.is_some() { " 9 0 R" } else { "" }
            ),
            "<< /FT /Tx /T (shared) /V (hello) /Ff 2 /Kids [6 0 R 7 0 R] >>".into(),
            "<< /Type /Annot /Subtype /Widget /Parent 5 0 R /Rect [20 100 200 130] /P 3 0 R >>"
                .into(),
            "<< /Type /Annot /Subtype /Widget /Parent 5 0 R /Rect [30 40 210 70] /P 4 0 R >>"
                .into(),
            format!("<< /Fields [5 0 R{extra_ref}] /NeedAppearances true >>"),
        ];
        if let Some(name) = extra_field {
            objs.push(format!(
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T ({name}) /V (taken) \
                 /Rect [10 10 100 30] /P 4 0 R >>"
            ));
        }

        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
        }
        let total = objs.len() + 1;
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {total}\n0000000000 65535 f \n").as_bytes());
        for off in &offsets {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!("trailer\n<< /Size {total} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n")
                .as_bytes(),
        );
        out
    }

    /// The field dictionaries the catalog's `/AcroForm /Fields` points
    /// at, in order, read back from the saved bytes.
    fn fields_of(bytes: &[u8]) -> Vec<Entries> {
        let tr = trailer::parse(bytes).expect("trailer");
        let objs = build_objs(bytes);
        let catalog = objs.get(&tr.root_id).expect("catalog");
        let Value::Dict(acroform) =
            resolve(&objs, &dict_get(catalog, b"AcroForm").expect("acroform")).expect("resolved")
        else {
            panic!("acroform is not a dictionary");
        };
        let Some(Value::Array(refs)) =
            resolve(&objs, &dict_get(&Value::Dict(acroform), b"Fields").expect("fields"))
        else {
            panic!("fields is not an array");
        };
        refs.iter()
            .filter_map(|r| match resolve(&objs, r) {
                Some(Value::Dict(d)) => Some(d),
                _ => None,
            })
            .collect()
    }

    fn name_of(dict: &[(Vec<u8>, Value)]) -> String {
        string_or_name(&Value::Dict(dict.to_vec()), b"T")
    }

    fn has(dict: &[(Vec<u8>, Value)], key: &[u8]) -> bool {
        dict.iter().any(|(k, _)| k.as_slice() == key)
    }

    #[test]
    fn the_named_pages_widget_becomes_a_field_of_its_own() {
        let before = shared_field_pdf(None);
        assert_eq!(fields_of(&before).len(), 1, "one field to begin with");

        let after = make_independent(&before, 2).expect("promotes");
        let fields = fields_of(&after);
        let names: Vec<String> = fields.iter().map(|f| name_of(f)).collect();
        assert_eq!(names, vec!["shared", "shared0"], "{names:?}");

        let promoted = fields.iter().find(|f| name_of(f) == "shared0").expect("promoted");
        // It carries the parent's field half …
        assert_eq!(
            dict_get(&Value::Dict(promoted.to_vec()), b"FT"),
            Some(Value::Name(b"Tx".to_vec())),
            "the field type travelled"
        );
        assert_eq!(
            string_or_name(&Value::Dict(promoted.to_vec()), b"V"),
            "hello",
            "and so did the value"
        );
        assert_eq!(
            dict_get(&Value::Dict(promoted.to_vec()), b"Ff"),
            Some(Value::Integer(2)),
            "and the flags"
        );
        // … its own geometry and page …
        assert_eq!(
            dict_get(&Value::Dict(promoted.to_vec()), b"Rect"),
            Some(Value::Array(vec![
                Value::Integer(30),
                Value::Integer(40),
                Value::Integer(210),
                Value::Integer(70)
            ])),
            "the widget's own rectangle, not the other page's"
        );
        assert_eq!(
            dict_get(&Value::Dict(promoted.to_vec()), b"P"),
            Some(Value::Ref { id: 4, gen: 0 }),
            "and its own page"
        );
        // … and no longer belongs to anyone.
        assert!(!has(promoted, b"Parent"), "/Parent is gone");
        assert!(!has(promoted, b"Kids"), "and it has no kids of its own");
    }

    /// The promoted widget KEEPS ITS OBJECT ID, so the page's /Annots
    /// goes on pointing at it. Allocating a fresh object would mean
    /// rewriting every /Annots that referenced the old one.
    #[test]
    fn the_promoted_widget_keeps_its_object_id() {
        let after = make_independent(&shared_field_pdf(None), 2).expect("promotes");
        let objs = build_objs(&after);
        let Some(Value::Dict(page2)) = objs.get(&4) else { panic!("page 2") };
        let Some(Value::Array(annots)) = dict_get(&Value::Dict(page2.clone()), b"Annots") else {
            panic!("annots")
        };
        assert!(
            annots.contains(&Value::Ref { id: 7, gen: 0 }),
            "page 2 still references object 7: {annots:?}"
        );
        let Some(Value::Dict(seven)) = objs.get(&7) else { panic!("object 7") };
        assert_eq!(name_of(seven), "shared0", "and object 7 is now the promoted field");
    }

    #[test]
    fn the_parent_keeps_the_widget_on_the_other_page() {
        let after = make_independent(&shared_field_pdf(None), 2).expect("promotes");
        let objs = build_objs(&after);
        let Some(Value::Dict(parent)) = objs.get(&5) else { panic!("parent") };
        let Some(Value::Array(kids)) = dict_get(&Value::Dict(parent.clone()), b"Kids") else {
            panic!("the parent still has /Kids")
        };
        assert_eq!(kids, vec![Value::Ref { id: 6, gen: 0 }], "only page 1's widget is left");
    }

    /// The declared divergence: the reference implementation names
    /// every promoted field `<parent>0` with no uniqueness check, so a
    /// document already holding `shared0` ends up with two. This takes
    /// the next free suffix.
    #[test]
    fn a_taken_name_is_skipped_rather_than_duplicated() {
        let before = shared_field_pdf(Some("shared0"));
        let names_before: Vec<String> = fields_of(&before).iter().map(|f| name_of(f)).collect();
        assert_eq!(names_before, vec!["shared", "shared0"]);

        let after = make_independent(&before, 2).expect("promotes");
        let mut names: Vec<String> = fields_of(&after).iter().map(|f| name_of(f)).collect();
        names.sort();
        assert_eq!(
            names,
            vec!["shared", "shared0", "shared1"],
            "the promoted field takes shared1, not a second shared0"
        );
    }

    #[test]
    fn a_page_with_nothing_to_promote_is_left_alone() {
        let before = shared_field_pdf(None);
        // Page 1 has a widget, so promoting it works; a page number
        // beyond the document has nothing.
        assert!(make_independent(&before, 9).is_none(), "no such page");
        // And a document with no form at all.
        let no_form: Vec<u8> = {
            let mut b = before.clone();
            let text = String::from_utf8_lossy(&b).replace("/AcroForm 8 0 R ", "");
            b = text.into_bytes();
            b
        };
        assert!(make_independent(&no_form, 2).is_none(), "no form");
    }

    #[test]
    fn promoting_the_same_page_twice_is_idempotent() {
        let once = make_independent(&shared_field_pdf(None), 2).expect("promotes");
        let names_once: Vec<String> = fields_of(&once).iter().map(|f| name_of(f)).collect();
        // The second call finds no /Kids widget on page 2 any more.
        assert!(
            make_independent(&once, 2).is_none(),
            "nothing left to promote on page 2"
        );
        assert_eq!(names_once, vec!["shared", "shared0"]);
    }

    #[test]
    fn promoting_both_pages_empties_the_parent_and_drops_it() {
        let first = make_independent(&shared_field_pdf(None), 2).expect("page 2");
        let second = make_independent(&first, 1).expect("page 1");
        let mut names: Vec<String> = fields_of(&second).iter().map(|f| name_of(f)).collect();
        names.sort();
        assert_eq!(
            names,
            vec!["shared0", "shared1"],
            "the parent had no kids left and was dropped from /Fields"
        );
    }
}

#[cfg(test)]
mod family_tests {
    use super::*;

    fn radio() -> Vec<u8> {
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/acroform_io/form_radio.pdf")).unwrap()
    }

    /// The parsed root fields, as the save path would hand them back.
    fn specs(bytes: &[u8], value_of: impl Fn(&str) -> Option<&'static str>) -> Vec<FieldSpec> {
        parse(bytes)
            .into_iter()
            .map(|f| FieldSpec {
                value: value_of(&f.partial_name).map(str::to_string).unwrap_or(f.value.clone()),
                ft: f.ft,
                partial_name: f.partial_name,
                alternate_name: f.alternate_name,
                mapping_name: f.mapping_name,
                rect: f.rect,
                page_leaf_id: page_leaf_for_number(bytes, f.page_number).unwrap(),
                read_only: f.read_only,
                required: f.required,
                exportable: f.exportable,
                appearance_flags: 4,
                flags: f.other_flags,
                carried: f.carried,
                entries: Vec::new(),
                family_id: f.family_id,
                // The radio group's kids are widgets, not child fields.
                node_id: f.node_id,
                children: Vec::new(),
                option_widgets: Vec::new(),
                loaded_value: Some(f.value.clone()),
            })
            .collect()
    }

    /// Anchor assertion `setting_a_radio_value_moves_the_appearance_state`
    /// (trap 5). Measured: /V /A on the parent, /AS /A on the kid with an
    /// A appearance, /AS /Off on the other.
    #[test]
    fn setting_a_radio_value_moves_the_appearance_state() {
        let bytes = radio();
        let out = append(&bytes, &specs(&bytes, |n| (n == "Choice").then_some("A"))).unwrap();
        let objs = build_objs(&out);
        assert_eq!(dict_get(&objs[&5], b"V"), Some(Value::Name(b"A".to_vec())));
        assert_eq!(dict_get(&objs[&6], b"AS"), Some(Value::Name(b"A".to_vec())));
        assert_eq!(dict_get(&objs[&7], b"AS"), Some(Value::Name(b"Off".to_vec())));
    }

    /// The value unchanged, nothing about the kids is rewritten.
    #[test]
    fn an_unchanged_radio_value_leaves_the_kids_alone() {
        let bytes = radio();
        let out = append(&bytes, &specs(&bytes, |_| None)).unwrap();
        let tail = String::from_utf8_lossy(&out[bytes.len()..]).into_owned();
        assert!(!tail.contains("\n6 0 obj") && !tail.contains("\n7 0 obj"), "{tail}");
        let objs = build_objs(&out);
        assert_eq!(dict_get(&objs[&7], b"AS"), Some(Value::Name(b"B".to_vec())));
    }
}
