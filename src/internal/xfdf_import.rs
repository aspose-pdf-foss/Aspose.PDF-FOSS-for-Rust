//! XFDF reader — `Feedstock/PDF/Spec/xfdf_import.yaml` merged with
//! `Feedstock/PDF/Spec/targets/rust/xfdf_import.yaml`. The other half
//! of [`xfdf`](super::xfdf). Strategy lock: from_scratch, std-only.
//!
//! XFDF bytes in, annotation records out. The reader knows nothing
//! about annotations — it yields elements, attributes and decoded
//! text, and the caller maps them onto its own model.
//!
//! TWO RULES HERE ARE DELIBERATELY NOT WHAT AN XML LIBRARY WOULD DO,
//! and both were measured against the canonical rather than chosen:
//!
//! * ELEMENT NAMES ARE MATCHED LITERALLY, with no namespace handling
//!   at all. A document with no namespace declaration imports, one
//!   with a WRONG namespace imports, and one using a namespace PREFIX
//!   (`<x:square>`) imports NOTHING. A namespace-aware reader gets all
//!   three backwards, so reaching for a library here would be a
//!   correctness mistake and not merely a weight one.
//! * ATTRIBUTE WHITESPACE IS NOT NORMALISED. XML 1.0 §3.3.3 replaces a
//!   literal tab inside an attribute value with a space; the
//!   canonical's reader does not, and the `xfdf` writer emits such a
//!   tab literally — so normalising would turn a lossless round trip
//!   into a silently lossy one.
//!
//! The `<annots>` wrapper is optional, `<f>` and `<ids>` are ignored,
//! and an element whose name is not one of the sixteen is skipped in
//! silence so that a `<fields>` block or a newer element from a later
//! revision does not make a document unreadable.

/// The sixteen element names the format defines for an annotation.
/// `Link`, `Movie`, `Screen`, `Watermark` and a top-level `Popup` have
/// no element, which is why the writer drops them and the reader never
/// meets them.
const ELEMENTS: [&str; 16] = [
    "text", "square", "circle", "line", "highlight", "underline", "strikeout", "squiggly",
    "freetext", "ink", "polygon", "polyline", "stamp", "caret", "fileattachment", "redact",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Error {
    /// An unclosed element, a mismatched close, a broken reference, or
    /// end of input inside a tag.
    MalformedXml(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::MalformedXml(why) => write!(f, "xfdf_import: malformed XML: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// One recognised annotation element.
///
/// `Eq` is deliberately absent: `point_lists` holds `f64` coordinates,
/// so equality here is `PartialEq` only. The overlay's sketch asked for
/// both and was wrong on that one point.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Record {
    /// The element's literal name, e.g. `"square"`.
    pub element: String,
    /// The `page` attribute, ZERO-BASED; `0` when absent.
    pub page_index: i32,
    /// Every attribute in document order, values decoded.
    pub attributes: Vec<(String, String)>,
    /// `<contents>`, decoded.
    pub contents: Option<String>,
    /// `<contents-richtext>`, kept as the raw inner XML — it is live
    /// markup, not text, and decoding it would destroy it.
    pub rich_text: Option<String>,
    /// `<vertices>`, or one entry per `<gesture>` of an `<inklist>`.
    pub point_lists: Vec<Vec<(f64, f64)>>,
    pub default_style: Option<String>,
    pub default_appearance: Option<String>,
    /// A nested `<popup>`'s attributes. The popup is a CHILD here and
    /// never a record of its own; a caller that builds annotations may
    /// still materialise it as one, which is what the canonical does.
    pub popup: Option<Vec<(String, String)>>,
}

/// The `/Subtype` an XFDF element name stands for — the reverse of
/// [`xfdf::element_name`](super::xfdf::element_name), and not derivable
/// from it by case rules: `redact` is `Redact`, `polyline` is
/// `PolyLine`, `freetext` is `FreeText`.
pub(crate) fn subtype_of(element: &str) -> Option<&'static str> {
    Some(match element {
        "text" => "Text",
        "square" => "Square",
        "circle" => "Circle",
        "line" => "Line",
        "highlight" => "Highlight",
        "underline" => "Underline",
        "strikeout" => "StrikeOut",
        "squiggly" => "Squiggly",
        "freetext" => "FreeText",
        "ink" => "Ink",
        "polygon" => "Polygon",
        "polyline" => "PolyLine",
        "stamp" => "Stamp",
        "caret" => "Caret",
        "fileattachment" => "FileAttachment",
        "redact" => "Redact",
        _ => return None,
    })
}

/// Read an XFDF document into records, in document order.
pub(crate) fn parse(input: &[u8]) -> Result<Vec<Record>, Error> {
    let text = String::from_utf8_lossy(input);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);

    let mut records: Vec<Record> = Vec::new();
    let mut open: Vec<String> = Vec::new();
    let mut current: Option<Record> = None;
    let mut cursor = 0usize;

    while let Some(start) = text[cursor..].find('<') {
        let at = cursor + start;
        let Some(end_rel) = find_tag_end(&text[at..]) else {
            return Err(Error::MalformedXml("end of input inside a tag".into()));
        };
        let end = at + end_rel;
        let body = &text[at + 1..end];
        cursor = end + 1;

        // Declarations, processing instructions and comments carry no
        // element structure.
        if body.starts_with('?') || body.starts_with('!') {
            continue;
        }

        if let Some(name) = body.strip_prefix('/') {
            let name = name.trim();
            match open.pop() {
                Some(top) if top == name => {}
                Some(top) => {
                    return Err(Error::MalformedXml(format!("</{name}> closes <{top}>")))
                }
                None => return Err(Error::MalformedXml(format!("stray </{name}>"))),
            }
            if is_element(name) {
                if let Some(record) = current.take() {
                    records.push(record);
                }
            }
            continue;
        }

        let self_closing = body.ends_with('/');
        let body = body.strip_suffix('/').unwrap_or(body);
        let (name, attr_blob) = split_name(body);

        if is_element(name) {
            let mut record = Record { element: name.to_string(), ..Record::default() };
            record.attributes = attributes(attr_blob)?;
            for (key, value) in &record.attributes {
                if key == "page" {
                    record.page_index = value.trim().parse::<f64>().map(|n| n as i32).unwrap_or(0);
                }
            }
            if self_closing {
                records.push(record);
            } else {
                current = Some(record);
                open.push(name.to_string());
            }
            continue;
        }

        if !self_closing {
            open.push(name.to_string());
        }

        // Children only mean anything inside a recognised element.
        let Some(record) = current.as_mut() else { continue };
        match name {
            "popup" => record.popup = Some(attributes(attr_blob)?),
            "contents" | "contents-richtext" | "vertices" | "gesture" | "defaultstyle"
            | "defaultappearance" => {
                let raw = if self_closing {
                    String::new()
                } else {
                    let close = format!("</{name}");
                    let Some(rel) = text[cursor..].find(&close) else {
                        return Err(Error::MalformedXml(format!("<{name}> is never closed")));
                    };
                    let inner = text[cursor..cursor + rel].to_string();
                    // The close tag is consumed here, so pop the stack
                    // entry this element pushed a moment ago.
                    cursor += rel;
                    open.pop();
                    // Step the cursor past `</name...>`.
                    if let Some(gt) = text[cursor..].find('>') {
                        cursor += gt + 1;
                    }
                    inner
                };
                match name {
                    // Live markup: kept exactly as written.
                    "contents-richtext" => record.rich_text = Some(raw),
                    "contents" => record.contents = Some(decode(&raw)?),
                    "defaultstyle" => record.default_style = Some(decode(&raw)?),
                    "defaultappearance" => record.default_appearance = Some(decode(&raw)?),
                    "vertices" | "gesture" => record.point_lists.push(points(&decode(&raw)?)),
                    _ => unreachable!(),
                }
            }
            // Anything else is skipped in silence.
            _ => {}
        }
    }

    if let Some(unclosed) = open.first() {
        return Err(Error::MalformedXml(format!("<{unclosed}> is never closed")));
    }
    // A recognised element left open at end of input is the same fault,
    // caught above; a record still in hand means the stack lied.
    if current.is_some() {
        return Err(Error::MalformedXml("an annotation element is never closed".into()));
    }
    Ok(records)
}

// ---- scanning --------------------------------------------------------

fn is_element(name: &str) -> bool {
    ELEMENTS.contains(&name)
}

/// The offset of the `>` closing a tag, skipping over quoted attribute
/// values so a `>` inside one does not end it early.
fn find_tag_end(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = 1;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i),
            None => {}
        }
        i += 1;
    }
    None
}

fn split_name(body: &str) -> (&str, &str) {
    match body.find(|c: char| c.is_ascii_whitespace()) {
        Some(at) => (&body[..at], &body[at..]),
        None => (body, ""),
    }
}

/// Attribute values, decoded, with WHITESPACE LEFT EXACTLY AS WRITTEN.
fn attributes(blob: &str) -> Result<Vec<(String, String)>, Error> {
    let mut out = Vec::new();
    let bytes = blob.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        if name_start == i {
            break;
        }
        let name = &blob[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            // A bare attribute with no value; XFDF has none, so skip it
            // rather than refuse the element over it.
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || (bytes[i] != b'"' && bytes[i] != b'\'') {
            return Err(Error::MalformedXml(format!("attribute {name} has no quoted value")));
        }
        let quote = bytes[i];
        i += 1;
        let value_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        if i >= bytes.len() {
            return Err(Error::MalformedXml(format!("attribute {name} is never closed")));
        }
        let value = &blob[value_start..i];
        i += 1;
        out.push((name.to_string(), decode(value)?));
    }
    Ok(out)
}

/// The five named entities plus decimal and hexadecimal character
/// references, in attributes and text alike.
fn decode(text: &str) -> Result<String, Error> {
    if !text.contains('&') {
        return Ok(text.to_string());
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];
        let Some(semi) = tail.find(';') else {
            return Err(Error::MalformedXml("an & that starts no reference".into()));
        };
        let body = &tail[..semi];
        let resolved = match body {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let code = if let Some(hex) = body.strip_prefix("#x").or(body.strip_prefix("#X")) {
                    u32::from_str_radix(hex, 16).ok()
                } else if let Some(dec) = body.strip_prefix('#') {
                    dec.parse::<u32>().ok()
                } else {
                    None
                };
                let Some(code) = code.and_then(char::from_u32) else {
                    return Err(Error::MalformedXml(format!("unknown reference &{body};")));
                };
                code
            }
        };
        out.push(resolved);
        rest = &tail[semi + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// `x,y;x,y` into points. A malformed pair is dropped rather than
/// refusing the element, matching how an unknown attribute is treated.
fn points(text: &str) -> Vec<(f64, f64)> {
    text.split(';')
        .filter_map(|pair| {
            let mut parts = pair.split(',');
            let x = parts.next()?.trim().parse().ok()?;
            let y = parts.next()?.trim().parse().ok()?;
            Some((x, y))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NS: &str = "http://ns.adobe.com/xfdf/";

    fn wrap(inner: &str, ns: Option<&str>) -> String {
        let attr = ns.map(|n| format!(" xmlns=\"{n}\"")).unwrap_or_default();
        format!("<?xml version=\"1.0\"?>\n<xfdf{attr}>\n <annots>\n{inner} </annots>\n</xfdf>\n")
    }

    const SQ: &str = "  <square page=\"0\" color=\"#FF0000\" name=\"sq\" rect=\"10,10,60,60\" \
                      title=\"Auth\">\n    <contents>body</contents>\n  </square>\n";

    fn one(text: &str) -> Record {
        let got = parse(text.as_bytes()).expect("reads");
        assert_eq!(got.len(), 1, "expected one record: {got:?}");
        got.into_iter().next().unwrap()
    }

    #[test]
    fn a_square_reads_with_its_attributes_and_contents() {
        let r = one(&wrap(SQ, Some(NS)));
        assert_eq!(r.element, "square");
        assert_eq!(r.page_index, 0);
        assert_eq!(r.contents.as_deref(), Some("body"));
        let attrs: Vec<&str> = r.attributes.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(attrs, vec!["page", "color", "name", "rect", "title"]);
    }

    /// The measured namespace behaviour, all four ways. A reader that
    /// resolves namespaces gets three of these wrong.
    #[test]
    fn element_names_are_matched_literally_with_no_namespace_handling() {
        assert_eq!(one(&wrap(SQ, Some(NS))).element, "square");
        assert_eq!(one(&wrap(SQ, None)).element, "square", "no declaration still reads");
        assert_eq!(
            one(&wrap(SQ, Some("http://example.org/other"))).element,
            "square",
            "a wrong namespace still reads"
        );
        let prefixed = SQ
            .replace("<square", "<x:square")
            .replace("</square>", "</x:square>")
            .replace("<contents>", "<x:contents>")
            .replace("</contents>", "</x:contents>");
        let text = format!(
            "<x:xfdf xmlns:x=\"{NS}\">\n <x:annots>\n{prefixed} </x:annots>\n</x:xfdf>\n"
        );
        assert!(parse(text.as_bytes()).expect("reads").is_empty(), "a prefix reads as nothing");
    }

    #[test]
    fn the_annots_wrapper_and_the_declaration_are_both_optional() {
        let bare = format!("<xfdf xmlns=\"{NS}\">\n{SQ}</xfdf>\n");
        assert_eq!(one(&bare).element, "square");
        let one_line = format!("<xfdf><annots>{}</annots></xfdf>", SQ.trim());
        assert_eq!(one(&one_line).element, "square");
    }

    #[test]
    fn the_head_elements_are_ignored() {
        let text = format!(
            "<xfdf xmlns=\"{NS}\">\n  <f href=\"/nowhere.pdf\" />\n  \
             <ids original=\"00\" modified=\"11\" />\n <annots>\n{SQ} </annots>\n</xfdf>\n"
        );
        assert_eq!(one(&text).element, "square");
    }

    #[test]
    fn an_unknown_element_is_skipped_and_its_siblings_still_read() {
        let text = wrap(&format!("  <sparkle page=\"0\" name=\"nope\" />\n{SQ}"), Some(NS));
        let r = one(&text);
        assert_eq!(r.attributes.iter().find(|(k, _)| k == "name").unwrap().1, "sq");
    }

    #[test]
    fn references_are_decoded_in_attributes_and_in_text() {
        let text = wrap(
            "  <square page=\"0\" name=\"caf&#233; &amp; co &lt;x&gt;\" rect=\"0,0,1,1\">\n    \
             <contents>&#1050;&#1080;&#1088; &#x41; &quot;q&quot; &apos;a&apos;</contents>\n  \
             </square>\n",
            Some(NS),
        );
        let r = one(&text);
        assert_eq!(r.attributes.iter().find(|(k, _)| k == "name").unwrap().1, "café & co <x>");
        assert_eq!(r.contents.as_deref(), Some("Кир A \"q\" 'a'"));
    }

    /// Deliberately not XML 1.0 §3.3.3: the canonical keeps the tab and
    /// the writer emits it literally, so folding it would make a
    /// lossless round trip lossy.
    #[test]
    fn attribute_whitespace_is_not_normalised() {
        let text = wrap(
            "  <square page=\"0\" title=\"before\tafter\" rect=\"0,0,1,1\" />\n",
            Some(NS),
        );
        let r = one(&text);
        assert_eq!(r.attributes.iter().find(|(k, _)| k == "title").unwrap().1, "before\tafter");
    }

    #[test]
    fn a_nested_popup_is_a_child_and_not_a_record() {
        let text = wrap(
            "  <text page=\"0\" name=\"parent\" rect=\"0,0,1,1\">\n    \
             <contents>note</contents>\n    \
             <popup page=\"0\" flags=\"print\" rect=\"5,5,9,9\" />\n  </text>\n",
            Some(NS),
        );
        let r = one(&text);
        let popup = r.popup.expect("the popup is captured");
        assert_eq!(popup.iter().find(|(k, _)| k == "rect").unwrap().1, "5,5,9,9");
    }

    #[test]
    fn point_lists_come_from_vertices_and_from_each_gesture() {
        let poly = wrap(
            "  <polygon page=\"0\" name=\"p\" rect=\"0,0,9,9\">\n    \
             <vertices>1,2;3,4;5,6</vertices>\n  </polygon>\n",
            Some(NS),
        );
        assert_eq!(one(&poly).point_lists, vec![vec![(1.0, 2.0), (3.0, 4.0), (5.0, 6.0)]]);

        let ink = wrap(
            "  <ink page=\"0\" name=\"i\" rect=\"0,0,9,9\">\n    <inklist>\n      \
             <gesture>1,1;2,2</gesture>\n      <gesture>7,7</gesture>\n    </inklist>\n  \
             </ink>\n",
            Some(NS),
        );
        assert_eq!(one(&ink).point_lists, vec![vec![(1.0, 1.0), (2.0, 2.0)], vec![(7.0, 7.0)]]);
    }

    #[test]
    fn rich_text_is_kept_as_live_markup() {
        let text = wrap(
            "  <square page=\"0\" name=\"r\" rect=\"0,0,1,1\">\n    \
             <contents-richtext><body><p>bold <b>here</b></p></body></contents-richtext>\n  \
             </square>\n",
            Some(NS),
        );
        let r = one(&text);
        assert_eq!(r.rich_text.as_deref(), Some("<body><p>bold <b>here</b></p></body>"));
        assert!(r.contents.is_none());
    }

    #[test]
    fn a_self_closed_element_is_a_record_with_no_children() {
        let text = wrap("  <caret page=\"1\" name=\"c\" rect=\"0,0,1,1\" />\n", Some(NS));
        let r = one(&text);
        assert_eq!(r.page_index, 1);
        assert!(r.contents.is_none());
    }

    #[test]
    fn an_empty_annots_element_reads_as_no_records() {
        let text = format!("<xfdf xmlns=\"{NS}\"><annots /></xfdf>\n");
        assert!(parse(text.as_bytes()).expect("reads").is_empty());
    }

    #[test]
    fn malformed_documents_are_refused() {
        for bad in [
            "<xfdf><annots><square page=\"0\" name=\"x\"",
            "<xfdf><annots><square page=\"0\" /></xfdf>",
            "<xfdf><annots></square></annots></xfdf>",
            "<xfdf><annots><square page=\"0\" name=\"x\"></annots></xfdf>",
        ] {
            assert!(parse(bad.as_bytes()).is_err(), "must refuse: {bad}");
        }
    }

    #[test]
    fn a_greater_than_inside_an_attribute_does_not_end_the_tag() {
        let text = wrap(
            "  <square page=\"0\" name=\"a&gt;b\" title=\"x > y\" rect=\"0,0,1,1\" />\n",
            Some(NS),
        );
        let r = one(&text);
        assert_eq!(r.attributes.iter().find(|(k, _)| k == "title").unwrap().1, "x > y");
        assert_eq!(r.attributes.iter().find(|(k, _)| k == "name").unwrap().1, "a>b");
    }

    /// The three names a `to_uppercase` guess gets wrong, spelled out,
    /// plus the invariant that every element maps to something. The
    /// cross-check against the writer's own map lives in
    /// `xfdf::tests` — it has to, because this file is also mounted
    /// with `#[path]` by the gate driver, where `super::super::xfdf`
    /// does not exist.
    #[test]
    fn every_element_maps_and_the_irregular_names_are_right() {
        for element in ELEMENTS {
            assert!(subtype_of(element).is_some(), "{element} maps to no subtype");
        }
        assert_eq!(subtype_of("redact"), Some("Redact"));
        assert_eq!(subtype_of("polyline"), Some("PolyLine"));
        assert_eq!(subtype_of("freetext"), Some("FreeText"));
        assert_eq!(subtype_of("strikeout"), Some("StrikeOut"));
        assert_eq!(subtype_of("fileattachment"), Some("FileAttachment"));
        assert_eq!(subtype_of("link"), None, "Link has no element");
        assert_eq!(subtype_of("popup"), None, "a popup is a child, not an element");
    }
}
