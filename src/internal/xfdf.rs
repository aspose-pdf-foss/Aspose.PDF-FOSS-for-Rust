//! XFDF serialiser — `Feedstock/PDF/Spec/xfdf.yaml` merged with
//! `Feedstock/PDF/Spec/targets/rust/xfdf.yaml`. Export only; import is
//! a separate v2 anchor. Strategy lock: from_scratch, std-only.
//!
//! The input is what the PDF writer itself would serialise: the
//! annotation's `/Subtype`, `/Rect`, `/Contents` and `/NM` plus the
//! dictionary entries from
//! [`snapshot_entries`](crate::public::annotation_collection::snapshot_entries).
//! That function is the crate's ONLY merged view of an annotation's
//! dictionary — `AnnotationBase::carried` holds what a loaded
//! annotation carried and the model's own accessors hold what it
//! names, and an annotation of either provenance has one half empty.
//! Reading either half alone emits almost nothing for half of all
//! documents while passing a suite that exercises a single provenance.
//!
//! `document_bytes` in [`Params`] is a resolution context, not a data
//! source: `/IRT` and `/Popup` are indirect references, and the public
//! annotation model carries no object identity, so the referenced
//! object is looked up in the file to recover the parent's `/NM` or
//! the popup's rectangle. An unresolvable reference omits the
//! attribute rather than guessing.

use std::collections::HashMap;

use super::objects::{self, Value};
use super::xref;

/// What can go wrong. Every attribute is individually optional, so a
/// thin annotation is not an error — only a filter that names
/// something nonexistent, or a range that is not a range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Error {
    /// A type filter named a string that is not a PDF annotation
    /// subtype. The canonical implementation throws here rather than
    /// ignoring the name, so this does too.
    UnknownAnnotationType(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::UnknownAnnotationType(name) => {
                write!(f, "requested value '{name}' was not found")
            }
        }
    }
}

impl std::error::Error for Error {}

/// One annotation, as the writer sees it.
#[derive(Clone, Copy)]
pub(crate) struct AnnotRecord<'a> {
    /// 0-based page index — emitted verbatim as `page`.
    pub page_index: i32,
    /// The `/Subtype` name without its slash.
    pub subtype: &'static str,
    pub rect: [f64; 4],
    pub contents: &'a str,
    pub name: &'a str,
    /// The merged dictionary; see the module note.
    pub entries: &'a [(Vec<u8>, Value)],
}

/// Document-level inputs the serialiser cannot derive from the
/// annotations.
#[derive(Clone, Copy)]
pub(crate) struct Params<'a> {
    /// The string for `f/@href`. Empty omits the `<f>` element; no
    /// path is invented here.
    pub source_href: &'a str,
    /// The trailer `/ID` strings, already uppercase hex. Both empty
    /// omits the `<ids>` element.
    pub id_original: &'a str,
    pub id_modified: &'a str,
    /// Inclusive 1-based page range, or `None` for every page.
    pub page_range: Option<(i32, i32)>,
    /// Clamps the range's upper bound.
    pub page_count: i32,
    /// Subtypes to keep, without slashes. `None` keeps every type;
    /// `Some(&[])` keeps NONE — the two are different inputs and an
    /// empty slice is not a shorthand for "all".
    pub type_filter: Option<&'a [&'a str]>,
    /// The file the annotations came from, for resolving `/IRT` and
    /// `/Popup`. Empty is fine; those attributes are then omitted.
    pub document_bytes: &'a [u8],
}

/// The XFDF element name for a `/Subtype`, or `None` for the subtypes
/// the format has nowhere to put. Note `Redact` (not "redaction") and
/// the fully lowercase `polyline`.
pub(crate) fn element_name(subtype: &str) -> Option<&'static str> {
    Some(match subtype {
        "Text" => "text",
        "Square" => "square",
        "Circle" => "circle",
        "Line" => "line",
        "Highlight" => "highlight",
        "Underline" => "underline",
        "StrikeOut" => "strikeout",
        "Squiggly" => "squiggly",
        "FreeText" => "freetext",
        "Ink" => "ink",
        "Polygon" => "polygon",
        "PolyLine" => "polyline",
        "Stamp" => "stamp",
        "Caret" => "caret",
        "FileAttachment" => "fileattachment",
        "Redact" => "redact",
        _ => return None,
    })
}

/// Every `/Subtype` this crate can name, for validating a filter. A
/// subtype that is real but unmapped still validates — the filter is
/// about what the caller asked for, not about what XFDF can carry.
const KNOWN_SUBTYPES: &[&str] = &[
    "Text", "Circle", "Polygon", "PolyLine", "Line", "Square", "FreeText", "Highlight",
    "Underline", "Squiggly", "StrikeOut", "Caret", "Ink", "Link", "Popup", "FileAttachment",
    "Sound", "Movie", "Screen", "Widget", "Watermark", "TrapNet", "PrinterMark", "Redact",
    "Stamp", "RichMedia", "3D", "Unknown",
];

/// Serialise `annots` into an XFDF document.
///
/// `annots` is in the caller's traversal order, which is the emission
/// order — nothing is re-sorted here.
pub(crate) fn serialize(annots: &[AnnotRecord<'_>], params: &Params<'_>) -> Result<Vec<u8>, Error> {
    if let Some(filter) = params.type_filter {
        for wanted in filter {
            if !KNOWN_SUBTYPES.contains(wanted) {
                return Err(Error::UnknownAnnotationType((*wanted).to_string()));
            }
        }
    }

    let keep: Vec<&AnnotRecord<'_>> = annots
        .iter()
        .filter(|a| element_name(a.subtype).is_some())
        .filter(|a| match params.page_range {
            None => true,
            Some((from, to)) => {
                let lo = from.max(1);
                let hi = to.min(params.page_count);
                lo <= hi && (lo..=hi).contains(&(a.page_index + 1))
            }
        })
        .filter(|a| match params.type_filter {
            None => true,
            Some(filter) => filter.contains(&a.subtype),
        })
        .collect();

    let objs = if params.document_bytes.is_empty() {
        HashMap::new()
    } else {
        build_objs(params.document_bytes)
    };

    let mut out = String::new();
    out.push('\u{feff}');
    out.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    out.push_str("<xfdf xmlns=\"http://ns.adobe.com/xfdf/\" xml:space=\"preserve\">\n");
    if !params.source_href.is_empty() {
        out.push_str(&format!("  <f href=\"{}\" />\n", esc_attr(params.source_href)));
    }
    if !params.id_original.is_empty() || !params.id_modified.is_empty() {
        out.push_str(&format!(
            "  <ids original=\"{}\" modified=\"{}\" />\n",
            esc_attr(params.id_original),
            esc_attr(params.id_modified)
        ));
    }
    if keep.is_empty() {
        out.push_str("  <annots />\n");
    } else {
        out.push_str("  <annots>\n");
        for a in &keep {
            push_annot(&mut out, a, &objs);
        }
        out.push_str("  </annots>\n");
    }
    out.push_str("</xfdf>\n");
    Ok(out.into_bytes())
}

// ============================================================
// One annotation
// ============================================================

fn push_annot(out: &mut String, a: &AnnotRecord<'_>, objs: &HashMap<u32, Value>) {
    let element = element_name(a.subtype).expect("filtered above");
    let mut attrs: Vec<(&str, String)> = Vec::new();

    attrs.push(("page", a.page_index.to_string()));
    if let Some(c) = get(a.entries, b"C").map(reals) {
        if !c.is_empty() {
            attrs.push(("color", colour(&c)));
        }
    }
    if let Some(m) = text_entry(a.entries, b"M") {
        attrs.push(("date", m));
    }
    if let Some(bits) = get(a.entries, b"F").and_then(integer) {
        if bits != 0 {
            attrs.push(("flags", flag_names(bits)));
        }
    }
    if !a.name.is_empty() {
        attrs.push(("name", a.name.to_string()));
    }
    attrs.push(("rect", a.rect.iter().map(|v| geom(*v)).collect::<Vec<_>>().join(",")));
    if let Some(t) = text_entry(a.entries, b"T") {
        attrs.push(("title", t));
    }
    if let Some(d) = text_entry(a.entries, b"CreationDate") {
        attrs.push(("creationdate", d));
    }
    if let Some(s) = text_entry(a.entries, b"Subj") {
        attrs.push(("subject", s));
    }
    if let Some(ca) = get(a.entries, b"CA").and_then(number) {
        attrs.push(("opacity", opacity(ca)));
    }
    if let Some(w) = border_width(a.entries) {
        attrs.push(("width", geom(w)));
    }
    if let Some(ic) = get(a.entries, b"IC").map(reals) {
        if !ic.is_empty() {
            attrs.push(("interior-color", colour(&ic)));
        }
    }
    if let Some(q) = get(a.entries, b"QuadPoints").map(reals) {
        if !q.is_empty() {
            attrs.push(("coords", q.iter().map(|v| geom(*v)).collect::<Vec<_>>().join(",")));
        }
    }
    if let Some(icon) = get(a.entries, b"Name").and_then(name_of) {
        attrs.push(("icon", icon));
    }
    if let Some(l) = get(a.entries, b"L").map(reals) {
        if l.len() >= 4 {
            attrs.push(("start", format!("{},{}", geom(l[0]), geom(l[1]))));
            attrs.push(("end", format!("{},{}", geom(l[2]), geom(l[3]))));
        }
    }
    if let Some(Value::Array(le)) = get(a.entries, b"LE") {
        if le.len() >= 2 {
            if let (Some(h), Some(t)) = (name_of(&le[0]), name_of(&le[1])) {
                attrs.push(("head", h));
                attrs.push(("tail", t));
            }
        }
    }
    if let Some(parent_name) = referenced_name(a.entries, b"IRT", objs) {
        attrs.push(("inreplyto", parent_name));
    }
    // A word, not the name lowercased: /R is "reply" (trap 4).
    let reply_type = match get(a.entries, b"RT").and_then(name_of).as_deref() {
        Some("R" | "Reply") => Some("reply"),
        Some("Group") => Some("group"),
        _ => None,
    };
    if let Some(word) = reply_type {
        attrs.push(("replyType", word.to_string()));
    }
    if let Some(ot) = text_entry(a.entries, b"OverlayText") {
        attrs.push(("overlay-text", ot));
    } else if a.subtype == "Redact" {
        attrs.push(("overlay-text", String::new()));
    }
    push_file_attachment_attrs(&mut attrs, a.entries, objs);

    let rendered: Vec<String> =
        attrs.iter().map(|(k, v)| format!("{k}=\"{}\"", esc_attr(v))).collect();
    let head = format!("    <{element} {}", rendered.join(" "));

    let mut kids = String::new();
    if a.subtype == "Ink" {
        if let Some(Value::Array(strokes)) = get(a.entries, b"InkList") {
            kids.push_str("      <inklist>\n");
            for stroke in strokes {
                kids.push_str(&format!("        <gesture>{}</gesture>\n", points(&reals(stroke))));
            }
            kids.push_str("      </inklist>\n");
        }
    }
    if matches!(a.subtype, "Polygon" | "PolyLine") {
        if let Some(v) = get(a.entries, b"Vertices").map(reals) {
            if !v.is_empty() {
                kids.push_str(&format!("      <vertices>{}</vertices>\n", points(&v)));
            }
        }
    }
    if a.subtype == "FreeText" {
        if let Some(ds) = text_entry(a.entries, b"DS") {
            kids.push_str(&format!("      <defaultstyle>{}</defaultstyle>\n", esc_text(&ds)));
        }
    }
    match text_entry(a.entries, b"RC") {
        // Rich text is inlined as live XML, prologue stripped, and it
        // replaces <contents> rather than joining it.
        Some(rc) => kids.push_str(&format!(
            "      <contents-richtext>{}</contents-richtext>\n",
            strip_xml_prologue(&rc)
        )),
        None => {
            if !a.contents.is_empty() {
                kids.push_str(&format!("      <contents>{}</contents>\n", esc_text(a.contents)));
            }
        }
    }
    if a.subtype == "FreeText" {
        if let Some(da) = text_entry(a.entries, b"DA") {
            kids.push_str(&format!(
                "      <defaultappearance>{}</defaultappearance>\n",
                esc_text(&da)
            ));
        }
    }
    if let Some(popup) = popup_element(a, objs) {
        kids.push_str(&popup);
    }

    if kids.is_empty() {
        out.push_str(&format!("{head} />\n"));
    } else {
        out.push_str(&format!("{head}>\n{kids}    </{element}>\n"));
    }
}

/// `<popup>` is a child of the annotation that owns it and appears
/// nowhere else; a popup sitting in the page's `/Annots` array must not
/// also produce a top-level element (it is an unmapped subtype, so the
/// element filter already drops it).
///
/// The popup's own page is not read from its `/P`: a popup is on its
/// parent's page in every document the format describes, and taking the
/// parent's index avoids a page-tree walk for a display box.
fn popup_element(a: &AnnotRecord<'_>, objs: &HashMap<u32, Value>) -> Option<String> {
    let dict = referenced_dict(a.entries, b"Popup", objs)?;
    let entries = dict_entries(&dict)?;
    let rect = get(entries, b"Rect").map(reals)?;
    if rect.len() < 4 {
        return None;
    }
    let mut attrs = vec![("page", a.page_index.to_string())];
    if let Some(bits) = get(entries, b"F").and_then(integer) {
        if bits != 0 {
            attrs.push(("flags", flag_names(bits)));
        }
    }
    attrs.push(("rect", rect.iter().map(|v| geom(*v)).collect::<Vec<_>>().join(",")));
    let rendered: Vec<String> =
        attrs.iter().map(|(k, v)| format!("{k}=\"{}\"", esc_attr(v))).collect();
    Some(format!("      <popup {} />\n", rendered.join(" ")))
}

/// `size`, `modification`, `creation`, `file` — in that order, which is
/// not the order of the `/Params` dictionary they come from.
fn push_file_attachment_attrs(
    attrs: &mut Vec<(&str, String)>,
    entries: &[(Vec<u8>, Value)],
    objs: &HashMap<u32, Value>,
) {
    let Some(fs) = resolve(objs, get(entries, b"FS")) else { return };
    let Some(fs_entries) = dict_entries(&fs) else { return };
    let params = resolve(objs, get(fs_entries, b"EF"))
        .and_then(|ef| dict_entries(&ef).and_then(|e| resolve(objs, get(e, b"F"))))
        .and_then(|stream| dict_entries(&stream).and_then(|e| resolve(objs, get(e, b"Params"))));
    if let Some(p) = params.as_ref().and_then(dict_entries) {
        if let Some(size) = get(p, b"Size").and_then(integer) {
            attrs.push(("size", size.to_string()));
        }
        if let Some(m) = text_entry(p, b"ModDate") {
            attrs.push(("modification", m));
        }
        if let Some(c) = text_entry(p, b"CreationDate") {
            attrs.push(("creation", c));
        }
    }
    if let Some(f) = text_entry(fs_entries, b"F") {
        attrs.push(("file", f));
    }
}

// ============================================================
// Value helpers
// ============================================================

fn get<'a>(entries: &'a [(Vec<u8>, Value)], key: &[u8]) -> Option<&'a Value> {
    entries.iter().find(|(k, _)| k.as_slice() == key).map(|(_, v)| v)
}

fn dict_entries(v: &Value) -> Option<&[(Vec<u8>, Value)]> {
    match v {
        Value::Dict(e) => Some(e),
        Value::Stream { dict, .. } => Some(dict),
        _ => None,
    }
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Integer(n) => Some(*n as f64),
        Value::Real(r) => Some(*r),
        _ => None,
    }
}

fn integer(v: &Value) -> Option<i64> {
    match v {
        Value::Integer(n) => Some(*n),
        Value::Real(r) => Some(*r as i64),
        _ => None,
    }
}

fn reals(v: &Value) -> Vec<f64> {
    match v {
        Value::Array(items) => items.iter().filter_map(number).collect(),
        _ => Vec::new(),
    }
}

fn name_of(v: &Value) -> Option<String> {
    match v {
        Value::Name(n) => Some(String::from_utf8_lossy(n).into_owned()),
        _ => None,
    }
}

/// A `/BS` sub-dictionary's `/W`.
fn border_width(entries: &[(Vec<u8>, Value)]) -> Option<f64> {
    let bs = get(entries, b"BS")?;
    get(dict_entries(bs)?, b"W").and_then(number)
}

/// A PDF text string, decoded (§7.9.2.2). Entries that hold dates are
/// text strings too and come back verbatim, which is the point: a date
/// must never be parsed and re-formatted, or the output picks up the
/// machine's timezone and stops being reproducible.
fn text_entry(entries: &[(Vec<u8>, Value)], key: &[u8]) -> Option<String> {
    match get(entries, key) {
        Some(Value::String(bytes)) => Some(decode_text_string(bytes)),
        Some(Value::Name(bytes)) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

/// §7.9.2.2 — see [`text_string::decode`](super::text_string::decode).
pub(crate) fn decode_text_string(bytes: &[u8]) -> String {
    super::text_string::decode(bytes)
}

// ============================================================
// Reference resolution
// ============================================================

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

fn resolve(objs: &HashMap<u32, Value>, v: Option<&Value>) -> Option<Value> {
    match v? {
        Value::Ref { id, .. } => objs.get(id).cloned(),
        other => Some(other.clone()),
    }
}

fn referenced_dict(
    entries: &[(Vec<u8>, Value)],
    key: &[u8],
    objs: &HashMap<u32, Value>,
) -> Option<Value> {
    resolve(objs, get(entries, key))
}

/// The `/NM` of the annotation `key` points at. `inreplyto` carries a
/// name, never an object reference, so an unresolvable reference omits
/// the attribute rather than inventing one.
fn referenced_name(
    entries: &[(Vec<u8>, Value)],
    key: &[u8],
    objs: &HashMap<u32, Value>,
) -> Option<String> {
    let target = referenced_dict(entries, key, objs)?;
    text_entry(dict_entries(&target)?, b"NM")
}

// ============================================================
// Value formatting
// ============================================================

/// Geometry: the shortest decimal that round-trips, with no trailing
/// `.0`. Rust's `Display` for `f64` is exactly that.
fn geom(x: f64) -> String {
    format!("{x}")
}

/// Opacity: fifteen SIGNIFICANT digits, trailing zeros trimmed. Not
/// fifteen decimals, and not the shortest round-trip form a modern
/// formatter gives by default.
fn opacity(x: f64) -> String {
    if x == 0.0 {
        return "0".to_string();
    }
    if !x.is_finite() {
        return format!("{x}");
    }
    let exponent = x.abs().log10().floor() as i32;
    let decimals = (15 - 1 - exponent).clamp(0, 17) as usize;
    let formatted = format!("{x:.decimals$}");
    let trimmed = if formatted.contains('.') {
        formatted.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        formatted
    };
    if trimmed.is_empty() || trimmed == "-" {
        "0".to_string()
    } else {
        trimmed
    }
}

/// `#` plus two uppercase hex digits per component — no colour-space
/// conversion, so a gray `/C` emits two digits and a CMYK one emits
/// eight. Converting either to `#RRGGBB` diverges on every non-RGB
/// annotation while still looking like a colour.
fn colour(components: &[f64]) -> String {
    let mut s = String::with_capacity(1 + components.len() * 2);
    s.push('#');
    for c in components {
        let scaled = (c * 255.0 + 0.5).floor();
        let byte = scaled.clamp(0.0, 255.0) as u8;
        s.push_str(&format!("{byte:02X}"));
    }
    s
}

/// The ten `/F` flag bits as XFDF names, bit 0 first. Exposed because
/// the import side needs the SAME table to go back the other way, and
/// two copies would drift.
pub(crate) const FLAG_NAMES: [&str; 10] = [
    "invisible",
    "hidden",
    "print",
    "nozoom",
    "norotate",
    "noview",
    "readonly",
    "locked",
    "togglenoview",
    "lockedcontents",
];

/// Set bits as lowercase names in ASCENDING BIT ORDER — not the order
/// the caller combined them in.
fn flag_names(bits: i64) -> String {
    FLAG_NAMES
        .iter()
        .enumerate()
        .filter(|(index, _)| bits & (1 << index) != 0)
        .map(|(_, name)| *name)
        .collect::<Vec<_>>()
        .join(",")
}

/// `x,y;x,y` from a flat coordinate list.
fn points(flat: &[f64]) -> String {
    flat.chunks(2)
        .filter(|pair| pair.len() == 2)
        .map(|pair| format!("{},{}", geom(pair[0]), geom(pair[1])))
        .collect::<Vec<_>>()
        .join(";")
}

/// Strip a leading `<?xml ... ?>` declaration from inlined rich text.
fn strip_xml_prologue(text: &str) -> &str {
    let trimmed = text.trim_start();
    match trimmed.strip_prefix("<?xml") {
        Some(rest) => match rest.find("?>") {
            Some(end) => trimmed[5 + end + 2..].trim_start(),
            None => trimmed,
        },
        None => trimmed,
    }
}

/// Attribute escaping. `>` IS escaped, the apostrophe is NOT, a newline
/// becomes a character reference and a tab stays literal — which means
/// a conformant reader folds that tab into a space, so a round-trip
/// gate has to compare the raw attribute text.
fn esc_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            other => out.push(other),
        }
    }
    out
}

/// Text-node escaping: three substitutions. The quote, the apostrophe,
/// the newline and the tab all stay literal.
fn esc_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reader's name map and the writer's must be exact inverses,
    /// or an exported document does not import back as itself. Lives
    /// here rather than in `xfdf_import` because that file is mounted
    /// standalone by its gate driver, where this path is unreachable.
    #[test]
    fn the_element_map_and_the_readers_subtype_map_are_inverses() {
        use super::super::xfdf_import;
        for subtype in [
            "Text", "Square", "Circle", "Line", "Highlight", "Underline", "StrikeOut",
            "Squiggly", "FreeText", "Ink", "Polygon", "PolyLine", "Stamp", "Caret",
            "FileAttachment", "Redact",
        ] {
            let element = element_name(subtype).expect("mapped subtype");
            assert_eq!(
                xfdf_import::subtype_of(element),
                Some(subtype),
                "{subtype} -> {element} does not come back"
            );
        }
        // And the five with no element must stay unmapped in both.
        for subtype in ["Link", "Movie", "Screen", "Watermark", "Popup"] {
            assert_eq!(element_name(subtype), None, "{subtype} must have no element");
        }
    }

    #[test]
    fn geometry_drops_the_trailing_zero_and_keeps_the_fraction() {
        assert_eq!(geom(200.0), "200");
        assert_eq!(geom(10.5), "10.5");
        assert_eq!(geom(100.333333), "100.333333");
    }

    #[test]
    fn opacity_uses_fifteen_significant_digits_not_fifteen_decimals() {
        assert_eq!(opacity(1.0 / 3.0), "0.333333333333333");
        assert_eq!(opacity(1.0), "1");
        assert_eq!(opacity(0.0), "0");
        assert_eq!(opacity(0.75), "0.75");
    }

    #[test]
    fn colour_is_per_component_hex_with_no_space_conversion() {
        assert_eq!(colour(&[1.0, 0.0, 0.0]), "#FF0000");
        assert_eq!(colour(&[0.5]), "#80");
        assert_eq!(colour(&[0.1, 0.2, 0.3, 0.4]), "#1A334D66");
        assert_eq!(colour(&[0.0, 0.502, 0.0]), "#008000");
    }

    #[test]
    fn flags_come_out_in_ascending_bit_order() {
        // print | readonly | locked | nozoom, combined out of order.
        assert_eq!(flag_names(4 | 64 | 128 | 8), "print,nozoom,readonly,locked");
        assert_eq!(flag_names(0), "");
    }

    #[test]
    fn escaping_differs_between_an_attribute_and_a_text_node() {
        assert_eq!(esc_attr("a&b<c>d\"e'f\ng\th"), "a&amp;b&lt;c&gt;d&quot;e'f&#xA;g\th");
        assert_eq!(esc_text("a&b<c>d\"e'f\ng\th"), "a&amp;b&lt;c&gt;d\"e'f\ng\th");
    }

    #[test]
    fn unmapped_subtypes_have_no_element() {
        assert_eq!(element_name("Link"), None);
        assert_eq!(element_name("Popup"), None);
        assert_eq!(element_name("Redact"), Some("redact"));
        assert_eq!(element_name("PolyLine"), Some("polyline"));
    }

    #[test]
    fn utf16be_text_strings_decode_including_outside_the_bmp() {
        let mut bytes = vec![0xFE, 0xFF];
        for unit in "Кир 😀".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        assert_eq!(decode_text_string(&bytes), "Кир 😀");
    }

    #[test]
    fn an_empty_type_filter_keeps_nothing_and_absent_keeps_everything() {
        let entries: Vec<(Vec<u8>, Value)> = Vec::new();
        let record = AnnotRecord {
            page_index: 0,
            subtype: "Square",
            rect: [0.0, 0.0, 1.0, 1.0],
            contents: "",
            name: "a",
            entries: &entries,
        };
        let base = Params {
            source_href: "",
            id_original: "",
            id_modified: "",
            page_range: None,
            page_count: 1,
            type_filter: None,
            document_bytes: &[],
        };
        let all = String::from_utf8(serialize(&[record], &base).unwrap()).unwrap();
        assert!(all.contains("<square"), "absent filter must keep everything");

        let empty = Params { type_filter: Some(&[]), ..base };
        let none = String::from_utf8(serialize(&[record], &empty).unwrap()).unwrap();
        assert!(none.contains("<annots />"), "an empty filter must keep nothing");
    }

    #[test]
    fn an_unknown_type_in_the_filter_is_an_error() {
        let params = Params {
            source_href: "",
            id_original: "",
            id_modified: "",
            page_range: None,
            page_count: 1,
            type_filter: Some(&["NoSuchType"]),
            document_bytes: &[],
        };
        assert_eq!(
            serialize(&[], &params),
            Err(Error::UnknownAnnotationType("NoSuchType".to_string()))
        );
    }
}
