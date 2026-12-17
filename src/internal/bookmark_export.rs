//! Bookmark export — `Feedstock/PDF/Spec/bookmark_export.yaml` merged
//! with `Feedstock/PDF/Spec/targets/rust/bookmark_export.yaml`. Export
//! only. Strategy lock: from_scratch, std-only.
//!
//! Two writers over one tree, and they disagree about almost
//! everything — which is the point of keeping their escaping and their
//! layout separate rather than sharing a routine:
//!
//! | | XML | HTML |
//! |---|---|---|
//! | byte-order mark | none | UTF-8 BOM |
//! | declared charset | `ISO8859-1` | `utf-8` |
//! | above U+007F | decimal character reference | passed through |
//! | nesting | tight, no indent | two spaces per level |
//! | style order | italic, then bold | bold, then italic |
//! | style separator | one space | `;` with no following space |
//! | colour | emitted | never |
//!
//! This is a vendor format with no specification of any kind, so every
//! rule above was measured from the canonical implementation's output
//! rather than read. The anchor records what was measured and what was
//! inferred; a doubtful rule has to be re-measured, because there is
//! nothing to check it against.

/// One bookmark, flattened out of the outline tree.
///
/// Owned rather than borrowed: the trees are small and the facade
/// builds this from `outline_io::OutlineData`, so copying is cheaper
/// than threading a lifetime through a recursive borrow.
#[derive(Debug, Default, Clone)]
pub(crate) struct Node {
    pub title: String,
    pub bold: bool,
    pub italic: bool,
    /// Whether the bookmark is expanded. Reaches the output only when
    /// `children` is non-empty — see the note on `Open` below.
    pub open: bool,
    /// Three components in 0..1, formatted as `f32` — the item's `/C`.
    /// `None`, for an item without one, omits `Color` (trap 9).
    pub colour: Option<[f32; 3]>,
    /// The action verb, `"GoTo"` or `"URI"`. `None` omits both
    /// `Action` and `Page`.
    pub action: Option<String>,
    pub page_number: Option<i32>,
    /// The destination's fit name and its operands as stored, e.g.
    /// `"Fit"`, `"FitH 792"`, `"XYZ 72 420 0"` (trap 9).
    pub page_display: Option<String>,
    /// The target of a URI action.
    pub uri: Option<String>,
    pub children: Vec<Node>,
}

// ============================================================
// XML
// ============================================================

/// Serialise `nodes` as the bookmark XML document.
///
/// `ISO8859-1`, no byte-order mark, and every character above U+007F
/// as a decimal character reference — so the output is pure ASCII and
/// the declaration is inert in practice. It is written anyway, because
/// the canonical writes it.
///
/// Top-level elements are indented two spaces; nested ones are not
/// indented at all. An empty `nodes` emits the root holding one empty
/// `<Title />`, which is a placeholder rather than a bookmark.
pub(crate) fn to_xml(nodes: &[Node]) -> Vec<u8> {
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"ISO8859-1\"?>\n");
    out.push_str("<Bookmark>\n");
    if nodes.is_empty() {
        out.push_str("  <Title />\n");
    } else {
        for node in nodes {
            out.push_str("  ");
            push_xml_element(&mut out, node);
            out.push('\n');
        }
    }
    out.push_str("</Bookmark>\n");
    out.into_bytes()
}

fn push_xml_element(out: &mut String, node: &Node) {
    let mut attrs: Vec<(&str, String)> = Vec::new();

    // Italic before bold, space-joined — the opposite order from the
    // HTML's inline style.
    let mut styles: Vec<&str> = Vec::new();
    if node.italic {
        styles.push("italic");
    }
    if node.bold {
        styles.push("bold");
    }
    if !styles.is_empty() {
        attrs.push(("Style", styles.join(" ")));
    }

    if let Some(colour) = node.colour {
        attrs.push(("Color", colour_attr(colour)));
    }

    if let (Some(page), Some(fit)) = (node.page_number, node.page_display.as_deref()) {
        attrs.push(("Page", format!("{page} {fit}")));
    }
    if let Some(uri) = node.uri.as_deref() {
        attrs.push(("URI", uri.to_string()));
    }
    if let Some(action) = node.action.as_deref() {
        attrs.push(("Action", action.to_string()));
    }
    // Emitted because the bookmark HAS CHILDREN, not because the flag
    // is true: every leaf omits it, and a collapsed parent prints
    // "False" rather than vanishing.
    if !node.children.is_empty() {
        attrs.push(("Open", if node.open { "True" } else { "False" }.to_string()));
    }

    let rendered: Vec<String> =
        attrs.iter().map(|(k, v)| format!("{k}=\"{}\"", esc_attr(v))).collect();
    let head = format!("<Title {}", rendered.join(" "));

    let title = esc_xml_text(&node.title);
    if title.is_empty() && node.children.is_empty() {
        out.push_str(&format!("{head} />"));
        return;
    }
    out.push_str(&format!("{head}>"));
    out.push_str(&title);
    // Tight: no newline, no indentation, closing tags running together.
    for child in &node.children {
        push_xml_element(out, child);
    }
    out.push_str("</Title>");
}

// ============================================================
// HTML
// ============================================================

/// Serialise `nodes` as the standalone HTML page.
///
/// UTF-8 with a byte-order mark. `page_title` is the stem of the file
/// being written, not the PDF's — the canonical takes it from the
/// output name, so exporting one document to two names gives two
/// different `<title>` elements. `pdf_name` is the PDF's base name and
/// is used verbatim in every link, never made relative to where the
/// HTML lands; an HTML written into a sibling directory therefore
/// links to nothing, which is the canonical's behaviour.
///
/// An empty `nodes` emits a literal English sentence in place of the
/// list.
pub(crate) fn to_html(nodes: &[Node], pdf_name: &str, page_title: &str) -> Vec<u8> {
    let mut out = String::new();
    out.push('\u{feff}');
    out.push_str("<!DOCTYPE html>\n<html>\n  <head>\n");
    out.push_str(&format!("    <title>{}</title>\n", esc_html_text(page_title)));
    out.push_str("    <meta charset=\"utf-8\" />\n");
    out.push_str("    <style type=\"text/css\">ul { list-style-type: none; }</style>\n");
    out.push_str("  </head>\n");
    if nodes.is_empty() {
        out.push_str("  <body>This document has no bookmarks.</body>\n");
    } else {
        out.push_str("  <body>\n");
        push_html_list(&mut out, nodes, pdf_name, 0);
        out.push_str("  </body>\n");
    }
    out.push_str("</html>\n");
    out.into_bytes()
}

fn push_html_list(out: &mut String, nodes: &[Node], pdf_name: &str, depth: usize) {
    let ul = " ".repeat(4 + 4 * depth);
    let li = " ".repeat(6 + 4 * depth);
    out.push_str(&format!("{ul}<ul>\n"));
    for node in nodes {
        let anchor = html_anchor(node, pdf_name);
        if node.children.is_empty() {
            out.push_str(&format!("{li}<li>{anchor}</li>\n"));
        } else {
            out.push_str(&format!("{li}<li>{anchor}\n"));
            push_html_list(out, &node.children, pdf_name, depth + 1);
            out.push_str(&format!("{li}</li>\n"));
        }
    }
    out.push_str(&format!("{ul}</ul>\n"));
}

fn html_anchor(node: &Node, pdf_name: &str) -> String {
    // Bold before italic, semicolon-joined with NO following space and
    // a trailing semicolon — the opposite order from the XML's Style.
    let mut decls = String::new();
    if node.bold {
        decls.push_str("font-weight: bold;");
    }
    if node.italic {
        decls.push_str("font-style: italic;");
    }
    let style =
        if decls.is_empty() { String::new() } else { format!(" style=\"{decls}\"") };

    // Three cases, and a URI bookmark does not link into the document
    // at all.
    let href = match (node.uri.as_deref(), node.page_number) {
        (Some(uri), _) => format!(" href=\"{}\"", esc_attr(uri)),
        (None, Some(page)) => {
            format!(" href=\"{}#page={page}\"", esc_attr(pdf_name))
        }
        (None, None) => String::new(),
    };

    let title = esc_html_text(&node.title);
    if title.is_empty() {
        format!("<a{href}{style} />")
    } else {
        format!("<a{href}{style}>{title}</a>")
    }
}

// ============================================================
// Formatting
// ============================================================

/// A colour component as a 32-bit float's shortest round-tripping
/// decimal. An 8-bit channel of 128 gives `0.5019608`; computing in
/// `f64` would give `0.5019607843137255` and mismatch every coloured
/// fixture.
fn f32_str(x: f32) -> String {
    format!("{x}")
}

fn colour_attr(components: [f32; 3]) -> String {
    let parts: Vec<String> = components.iter().map(|c| f32_str(*c)).collect();
    parts.join(" ")
}

/// Attribute escaping, shared by both formats: `>` IS escaped, the
/// apostrophe is NOT, a newline becomes a character reference.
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

/// XML text node: the three markup characters, plus EVERY character
/// above U+007F as a decimal character reference. Not just those
/// outside Latin-1 — `café` emits `caf&#233;` — which is what makes
/// the output pure ASCII.
fn esc_xml_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other if other as u32 > 0x7F => {
                out.push_str(&format!("&#{};", other as u32));
            }
            other => out.push(other),
        }
    }
    out
}

/// HTML text node: the three markup characters only. The charset is
/// UTF-8, so non-ASCII passes through, including outside the Basic
/// Multilingual Plane.
fn esc_html_text(s: &str) -> String {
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

    fn leaf(title: &str, page: i32) -> Node {
        Node {
            title: title.to_string(),
            page_number: Some(page),
            page_display: Some("Fit".to_string()),
            action: Some("GoTo".to_string()),
            open: true,
            ..Node::default()
        }
    }

    fn text(bytes: &[u8]) -> String {
        String::from_utf8(bytes.to_vec()).expect("UTF-8")
    }

    #[test]
    fn an_empty_tree_emits_one_placeholder_title_not_an_empty_root() {
        let xml = text(&to_xml(&[]));
        assert!(xml.contains("<Bookmark>\n  <Title />\n</Bookmark>"), "{xml}");
        let html = text(&to_html(&[], "d.pdf", "d"));
        assert!(html.contains("<body>This document has no bookmarks.</body>"), "{html}");
    }

    #[test]
    fn the_xml_has_no_bom_and_the_html_has_one() {
        assert!(!to_xml(&[]).starts_with(&[0xEF, 0xBB, 0xBF]));
        assert!(to_html(&[], "d.pdf", "d").starts_with(&[0xEF, 0xBB, 0xBF]));
    }

    #[test]
    fn the_xml_is_pure_ascii_even_for_latin_one() {
        let nodes = vec![leaf("café naïve straße Кир 漢 \u{1F600}", 1)];
        let xml = to_xml(&nodes);
        assert!(xml.iter().all(|b| *b < 0x80), "XML must be pure ASCII");
        let s = text(&xml);
        assert!(s.contains("caf&#233; na&#239;ve stra&#223;e"), "{s}");
        assert!(s.contains("&#1050;&#1080;&#1088; &#28450; &#128512;"), "{s}");
    }

    #[test]
    fn the_html_passes_non_ascii_through() {
        let nodes = vec![leaf("café Кир 漢 \u{1F600}", 1)];
        let s = text(&to_html(&nodes, "d.pdf", "d"));
        assert!(s.contains("café Кир 漢 \u{1F600}"), "{s}");
    }

    #[test]
    fn the_two_formats_order_bold_and_italic_oppositely() {
        let node = Node { bold: true, italic: true, ..leaf("Both", 1) };
        let xml = text(&to_xml(std::slice::from_ref(&node)));
        assert!(xml.contains(r#"Style="italic bold""#), "{xml}");
        let html = text(&to_html(std::slice::from_ref(&node), "d.pdf", "d"));
        assert!(html.contains(r#"style="font-weight: bold;font-style: italic;""#), "{html}");
    }

    #[test]
    fn open_is_emitted_for_parents_only_and_carries_the_flag() {
        let collapsed = Node { open: false, children: vec![leaf("kid", 2)], ..leaf("p", 1) };
        let expanded = Node { open: true, children: vec![leaf("kid", 2)], ..leaf("p", 1) };
        let xml = text(&to_xml(&[collapsed, expanded, leaf("leaf", 3)]));
        assert_eq!(xml.matches(r#"Open="False""#).count(), 1, "{xml}");
        assert_eq!(xml.matches(r#"Open="True""#).count(), 1, "{xml}");
        // Three parents' children plus one top-level leaf carry no Open.
        assert_eq!(xml.matches("Open=").count(), 2, "{xml}");
    }

    #[test]
    fn nested_xml_elements_are_not_indented() {
        let node = Node {
            children: vec![Node { children: vec![leaf("deep", 3)], ..leaf("mid", 2) }],
            ..leaf("top", 1)
        };
        let xml = text(&to_xml(std::slice::from_ref(&node)));
        assert!(xml.contains("top<Title "), "a child must follow the text tightly: {xml}");
        assert!(xml.contains("</Title></Title></Title>"), "closers must run together: {xml}");
        assert_eq!(xml.matches("\n  <Title").count(), 1, "only the top level is indented");
    }

    #[test]
    fn the_html_anchor_has_three_href_cases() {
        let goto = leaf("page", 2);
        let uri = Node {
            uri: Some("https://example.org/a&b".to_string()),
            action: Some("URI".to_string()),
            page_number: None,
            page_display: None,
            ..leaf("out", 1)
        };
        let none = Node {
            action: None,
            page_number: None,
            page_display: None,
            ..leaf("nowhere", 1)
        };
        let s = text(&to_html(&[goto, uri, none], "d.pdf", "d"));
        assert!(s.contains(r#"<a href="d.pdf#page=2">page</a>"#), "{s}");
        assert!(s.contains(r#"<a href="https://example.org/a&amp;b">out</a>"#), "{s}");
        assert!(s.contains("<a>nowhere</a>"), "an action-less bookmark has no href: {s}");
    }

    #[test]
    fn an_empty_title_self_closes_in_both_formats() {
        let node = Node { title: String::new(), ..leaf("", 1) };
        let xml = text(&to_xml(std::slice::from_ref(&node)));
        assert!(xml.contains(r#"Action="GoTo" />"#), "{xml}");
        let html = text(&to_html(std::slice::from_ref(&node), "d.pdf", "d"));
        assert!(html.contains(r#"<li><a href="d.pdf#page=1" /></li>"#), "{html}");
    }

    #[test]
    fn a_url_bookmark_carries_no_page_attribute() {
        let node = Node {
            uri: Some("https://example.org/".to_string()),
            action: Some("URI".to_string()),
            page_number: None,
            page_display: None,
            ..leaf("out", 1)
        };
        let xml = text(&to_xml(std::slice::from_ref(&node)));
        assert!(!xml.contains("Page="), "{xml}");
        assert!(xml.contains(r#"Action="URI""#), "{xml}");
    }

    #[test]
    fn colour_components_format_as_f32_not_f64() {
        // 128/255 computed in f64 is 0.5019607843137255; narrowed to f32
        // and printed shortest it is 0.5019608, which is what the
        // canonical writes.
        let component = (128.0_f64 / 255.0) as f32;
        assert_eq!(f32_str(component), "0.5019608");
        let node = Node { colour: Some([1.0, 0.0, component]), ..leaf("c", 1) };
        let xml = text(&to_xml(std::slice::from_ref(&node)));
        assert!(xml.contains(r#"Color="1 0 0.5019608""#), "{xml}");
    }

    #[test]
    fn colour_never_reaches_the_html() {
        let node = Node { colour: Some([1.0, 0.0, 0.0]), ..leaf("c", 1) };
        let html = text(&to_html(std::slice::from_ref(&node), "d.pdf", "d"));
        assert!(!html.contains("color"), "{html}");
    }
}
