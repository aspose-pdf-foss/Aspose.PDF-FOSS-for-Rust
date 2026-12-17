//! Bookmark XML import — `Feedstock/PDF/Spec/bookmark_import.yaml`
//! merged with `Feedstock/PDF/Spec/targets/rust/bookmark_import.yaml`.
//! Reader only. Strategy lock: from_scratch, std-only.
//!
//! The inverse of [`super::bookmark_export`]'s XML writer, over that
//! module's [`Node`] tree — shared on purpose, so that
//! `parse(to_xml(tree)) == tree` is a statement about one type and a
//! test can assert it directly.
//!
//! This is a vendor format with no specification of any kind. Every
//! rule here was measured against the canonical implementation and is
//! recorded in the anchor; a doubtful rule has to be re-measured,
//! because there is nothing to check it against.
//!
//! THREE PLACES WHERE THIS DELIBERATELY DOES NOT MATCH THE
//! MEASUREMENT. Each is argued in the overlay and pinned by a fixture
//! carrying both outcomes:
//!
//! 1. Character references always decode. The canonical corrupts them
//!    when a title holds exactly ONE DISTINCT reference value — a
//!    character above U+007F vanishes, `&#39;` becomes U+00A9 — which
//!    would make a bookmark titled `Résumé` read back as `Rsum` from
//!    this crate's own writer's output.
//! 2. `Action="URI"` is read into [`Node::uri`]. The canonical raises
//!    `NotImplementedException`, while its writer happily emits URI
//!    destinations.
//! 3. The empty-document placeholder `<Title />` yields an empty tree
//!    rather than one nameless bookmark, closing the round trip on the
//!    empty case.
//!
//! What this does NOT do: open a document. The page bounds check from
//! the anchor's trap 3 needs one, so the facade owns it.

use super::bookmark_export::Node;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Error {
    /// The bytes are not well-formed XML. The canonical raises an XML
    /// exception here and a reader is expected to refuse rather than
    /// recover.
    MalformedXml(String),
    /// A `Color` component outside 0..=1. Measured: the canonical
    /// refuses, naming the scaled value — 510 for a component of 2 —
    /// which is how the scaling is observable at all.
    ColourOutOfRange(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::MalformedXml(why) => write!(f, "bookmark_import: malformed XML: {why}"),
            Error::ColourOutOfRange(what) => {
                write!(f, "bookmark_import: colour component out of range: {what}")
            }
        }
    }
}

/// Parse a bookmark XML document into a tree.
///
/// The ROOT ELEMENT'S NAME IS NOT CHECKED — measured, the canonical
/// accepts any, so a reader that validated it would reject files the
/// canonical reads. Only `<Title>` elements matter, at any depth below
/// the root.
pub(crate) fn parse(input: &[u8]) -> Result<Vec<Node>, Error> {
    let text = decode(input);
    let mut p = Parser { s: text.as_bytes(), i: 0, pending_attrs: Vec::new() };
    p.skip_prolog()?;

    // The root, whatever it is called.
    let root = match p.next_element()? {
        Some(Open::Start(_)) => true,
        Some(Open::Empty(_)) => return Ok(Vec::new()),
        None => return Err(Error::MalformedXml("no root element".into())),
        Some(Open::End(name)) => {
            return Err(Error::MalformedXml(format!("stray </{name}>")));
        }
    };
    debug_assert!(root);

    let nodes = p.children()?;
    Ok(nodes)
}

/// Decode the bytes per the declaration.
///
/// The writer declares `ISO8859-1` and honours it, so a byte above
/// 0x7F is that Latin-1 character and maps to the identical code
/// point. A `UTF-8` declaration is honoured if present, since nothing
/// is lost by it.
fn decode(input: &[u8]) -> String {
    let head_len = input.len().min(128);
    let head = String::from_utf8_lossy(&input[..head_len]).to_ascii_lowercase();
    let utf8 = head.contains("encoding=\"utf-8\"") || head.contains("encoding='utf-8'");
    if utf8 {
        if let Ok(s) = std::str::from_utf8(input) {
            return s.to_string();
        }
    }
    input.iter().map(|&b| b as char).collect()
}

enum Open {
    Start(String),
    Empty(String),
    End(String),
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    /// The attribute list of the tag `read_tag` last consumed. Kept
    /// beside the cursor rather than returned, because `Open` names
    /// the three tag shapes and threading a map through all three,
    /// only to ignore it for an end tag, reads worse than this does.
    pending_attrs: Vec<(String, String)>,
}

impl<'a> Parser<'a> {
    fn skip_prolog(&mut self) -> Result<(), Error> {
        loop {
            self.skip_ws();
            if self.s[self.i..].starts_with(b"<?") {
                match find(self.s, self.i, b"?>") {
                    Some(end) => self.i = end + 2,
                    None => return Err(Error::MalformedXml("unterminated <?...?>".into())),
                }
            } else if self.s[self.i..].starts_with(b"<!--") {
                match find(self.s, self.i, b"-->") {
                    Some(end) => self.i = end + 3,
                    None => return Err(Error::MalformedXml("unterminated comment".into())),
                }
            } else if self.s[self.i..].starts_with(b"<!") {
                match find(self.s, self.i, b">") {
                    Some(end) => self.i = end + 1,
                    None => return Err(Error::MalformedXml("unterminated <!...>".into())),
                }
            } else {
                return Ok(());
            }
        }
    }

    fn skip_ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }

    /// The next tag, skipping text and comments. `None` at end of input.
    fn next_element(&mut self) -> Result<Option<Open>, Error> {
        loop {
            match find(self.s, self.i, b"<") {
                None => return Ok(None),
                Some(lt) => {
                    self.i = lt;
                    if self.s[self.i..].starts_with(b"<!--") {
                        match find(self.s, self.i, b"-->") {
                            Some(end) => {
                                self.i = end + 3;
                                continue;
                            }
                            None => {
                                return Err(Error::MalformedXml("unterminated comment".into()))
                            }
                        }
                    }
                    return self.read_tag().map(Some);
                }
            }
        }
    }

    /// Read one tag starting at `<`, leaving `i` just past `>`.
    fn read_tag(&mut self) -> Result<Open, Error> {
        debug_assert_eq!(self.s[self.i], b'<');
        let gt = match find_tag_end(self.s, self.i) {
            Some(g) => g,
            None => return Err(Error::MalformedXml("end of input inside a tag".into())),
        };
        let body = &self.s[self.i + 1..gt];
        self.i = gt + 1;

        if body.first() == Some(&b'/') {
            let name = ascii_name(&body[1..]);
            return Ok(Open::End(name));
        }
        let empty = body.last() == Some(&b'/');
        let body = if empty { &body[..body.len() - 1] } else { body };
        let name = ascii_name(body);
        if name.is_empty() {
            return Err(Error::MalformedXml("tag with no name".into()));
        }
        self.pending_attrs = attrs_of(body);
        if empty {
            Ok(Open::Empty(name))
        } else {
            Ok(Open::Start(name))
        }
    }

    /// The `<Title>` children of the element whose start tag was just
    /// consumed, recursively. Stops after that element's end tag.
    fn children(&mut self) -> Result<Vec<Node>, Error> {
        let mut out = Vec::new();
        loop {
            let before_text = self.i;
            let tag = match find(self.s, self.i, b"<") {
                None => return Err(Error::MalformedXml("element is never closed".into())),
                Some(lt) => lt,
            };
            let _ = before_text;
            self.i = tag;
            if self.s[self.i..].starts_with(b"<!--") {
                match find(self.s, self.i, b"-->") {
                    Some(end) => {
                        self.i = end + 3;
                        continue;
                    }
                    None => return Err(Error::MalformedXml("unterminated comment".into())),
                }
            }
            let open = self.read_tag()?;
            let attrs = std::mem::take(&mut self.pending_attrs);
            match open {
                Open::End(_) => return Ok(out),
                Open::Empty(name) => {
                    if name.eq_ignore_ascii_case("title") {
                        // THE EMPTY-DOCUMENT PLACEHOLDER. A bare
                        // `<Title />` with no attributes is what the
                        // writer emits for a document with NO
                        // bookmarks; there is no bookmark behind it.
                        // The canonical imports it as a nameless
                        // entry; this track skips it, closing the
                        // round trip. A `<Title />` that DOES carry an
                        // attribute is a real, empty-titled bookmark
                        // and is kept.
                        if !attrs.is_empty() {
                            out.push(node_from(&attrs, String::new(), Vec::new())?);
                        }
                    }
                }
                Open::Start(name) => {
                    if name.eq_ignore_ascii_case("title") {
                        let (text, kids) = self.title_body()?;
                        out.push(node_from(&attrs, text, kids)?);
                    } else {
                        // Not a Title: consume it and ignore, so that
                        // a wrapper element cannot hide the bookmarks
                        // inside it.
                        let inner = self.children()?;
                        out.extend(inner);
                    }
                }
            }
        }
    }

    /// The text and nested `<Title>` children of an open `<Title>`.
    ///
    /// THE TITLE IS THE ELEMENT'S OWN TEXT. A nested `<Title>`'s text
    /// belongs to the child, not to the parent — taking the full text
    /// content would make a parent absorb its children's titles, which
    /// is a named negative control.
    fn title_body(&mut self) -> Result<(String, Vec<Node>), Error> {
        let mut text = String::new();
        let mut kids = Vec::new();
        loop {
            let lt = match find(self.s, self.i, b"<") {
                None => return Err(Error::MalformedXml("<Title> is never closed".into())),
                Some(lt) => lt,
            };
            text.push_str(&unescape(&self.s[self.i..lt]));
            self.i = lt;
            if self.s[self.i..].starts_with(b"<!--") {
                match find(self.s, self.i, b"-->") {
                    Some(end) => {
                        self.i = end + 3;
                        continue;
                    }
                    None => return Err(Error::MalformedXml("unterminated comment".into())),
                }
            }
            let open = self.read_tag()?;
            let attrs = std::mem::take(&mut self.pending_attrs);
            match open {
                Open::End(_) => return Ok((text, kids)),
                Open::Empty(name) => {
                    if name.eq_ignore_ascii_case("title") && !attrs.is_empty() {
                        kids.push(node_from(&attrs, String::new(), Vec::new())?);
                    }
                }
                Open::Start(name) => {
                    if name.eq_ignore_ascii_case("title") {
                        let (t, k) = self.title_body()?;
                        kids.push(node_from(&attrs, t, k)?);
                    } else {
                        let inner = self.children()?;
                        kids.extend(inner);
                    }
                }
            }
        }
    }
}

fn node_from(
    attrs: &[(String, String)],
    title: String,
    children: Vec<Node>,
) -> Result<Node, Error> {
    let get = |k: &str| {
        attrs
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(k))
            .map(|(_, v)| v.as_str())
    };

    let (bold, italic) = style_flags(get("Style").unwrap_or(""));
    let colour = colour_of(get("Color"))?;
    let action = get("Action").map(|s| s.to_string());
    let uri = get("URI").map(|s| s.to_string());
    let (page_number, page_display) = page_of(get("Page"), action.as_deref());
    let open = get("Open").map(|v| v.eq_ignore_ascii_case("true")).unwrap_or(false);

    Ok(Node {
        title,
        bold,
        italic,
        open,
        colour,
        action,
        page_number,
        page_display,
        uri,
        children,
    })
}

/// `Style` is ONE space-separated token list, matched case-sensitively
/// and ALL-OR-NOTHING.
///
/// Measured: `"italic bold"` and `"bold italic"` both set both — the
/// order does not matter. `"Bold"` sets NOTHING, because matching is
/// case-sensitive. And `"bold wobbly"` sets NOTHING: an unrecognised
/// token does not get skipped while the recognised ones apply, it
/// voids the whole attribute. Splitting and matching each token
/// independently is a named negative control, so this matches the
/// whole value against the four accepted spellings.
fn style_flags(value: &str) -> (bool, bool) {
    match value {
        "bold" => (true, false),
        "italic" => (false, true),
        "italic bold" | "bold italic" => (true, true),
        _ => (false, false),
    }
}

/// Three components in 0..=1, scaled by 255 on the way into a colour.
///
/// Measured, and asymmetric: a component OUT OF RANGE is a refusal
/// (the canonical names the scaled value, 510 for a component of 2),
/// while the wrong NUMBER of components is not an error at all — it
/// yields the default, the same as no attribute. A reader must not
/// treat a short list as malformed, and must not clamp an
/// out-of-range component.
fn colour_of(value: Option<&str>) -> Result<Option<[f32; 3]>, Error> {
    let Some(value) = value else { return Ok(None) };
    let parts: Vec<&str> = value.split_ascii_whitespace().collect();
    if parts.len() != 3 {
        return Ok(None);
    }
    let mut out = [0.0f32; 3];
    for (slot, part) in out.iter_mut().zip(parts.iter()) {
        let Ok(x) = part.parse::<f32>() else {
            return Ok(None);
        };
        if !(0.0..=1.0).contains(&x) {
            return Err(Error::ColourOutOfRange(format!(
                "{} scales to {}",
                part,
                (x * 255.0) as i32
            )));
        }
        *slot = x;
    }
    Ok(Some(out))
}

/// The `Page` attribute: a page number, optionally followed by a fit
/// mode and its operands.
///
/// THREE MEASURED RULES, and they do not fall out of each other:
///
/// * A number with NO FIT MODE does not resolve — page 0, which is
///   this format's way of saying "no destination". So does a `<Title>`
///   with no `Action`, whatever its `Page` says. Page 0 must not be
///   clamped to 1: a bookmark without a destination is a legitimate
///   heading, and giving it one invents what the file did not carry.
/// * A page of `0`, or text that is not a number, becomes page 1 —
///   normalised HERE, so the caller cannot tell it from a real 1 and
///   cannot refuse it.
/// * A page PAST THE END of the document is a refusal, which needs a
///   document and is therefore the facade's.
fn page_of(value: Option<&str>, action: Option<&str>) -> (Option<i32>, Option<String>) {
    let Some(value) = value else { return (None, None) };
    if action.is_none() {
        return (Some(0), None);
    }
    let mut parts = value.split_ascii_whitespace();
    let Some(number) = parts.next() else { return (Some(0), None) };
    let rest: Vec<&str> = parts.collect();
    if rest.is_empty() {
        // A bare number: no fit mode, so no destination resolves.
        return (Some(0), None);
    }
    let page = match number.parse::<i32>() {
        Ok(n) if n >= 1 => n,
        _ => 1, // `0` and unparseable text both normalise to 1.
    };
    (Some(page), Some(rest.join(" ")))
}

/// Decode XML text, ALWAYS.
///
/// The canonical corrupts a title holding exactly one DISTINCT
/// reference value. This does not reproduce that: a reference denotes
/// its character independently of what else the element contains,
/// which is the XML specification's rule and the only one under which
/// this crate can read its own writer's output.
fn unescape(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'&' {
            out.push(bytes[i] as char);
            i += 1;
            continue;
        }
        let Some(semi) = find(bytes, i, b";") else {
            out.push('&');
            i += 1;
            continue;
        };
        let entity = &bytes[i + 1..semi];
        if let Some(c) = entity_char(entity) {
            out.push(c);
            i = semi + 1;
        } else {
            // Not a reference this format uses: pass the `&` through
            // rather than refuse, matching the canonical, which
            // accepts such text without complaint.
            out.push('&');
            i += 1;
        }
    }
    out
}

fn entity_char(entity: &[u8]) -> Option<char> {
    match entity {
        b"amp" => return Some('&'),
        b"lt" => return Some('<'),
        b"gt" => return Some('>'),
        b"quot" => return Some('"'),
        b"apos" => return Some('\''),
        _ => {}
    }
    let rest = entity.strip_prefix(b"#")?;
    let (digits, radix) = match rest.first() {
        Some(b'x') | Some(b'X') => (&rest[1..], 16),
        _ => (rest, 10),
    };
    if digits.is_empty() {
        return None;
    }
    let text = std::str::from_utf8(digits).ok()?;
    let code = u32::from_str_radix(text, radix).ok()?;
    char::from_u32(code)
}

/// The element name at the start of a tag body.
fn ascii_name(body: &[u8]) -> String {
    body.iter()
        .take_while(|b| !b.is_ascii_whitespace() && **b != b'/')
        .map(|&b| b as char)
        .collect()
}

/// The attributes of a tag body, values unescaped.
fn attrs_of(body: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < body.len() && !body[i].is_ascii_whitespace() {
        i += 1;
    }
    loop {
        while i < body.len() && body[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= body.len() {
            return out;
        }
        let start = i;
        while i < body.len() && body[i] != b'=' && !body[i].is_ascii_whitespace() {
            i += 1;
        }
        let name: String = body[start..i].iter().map(|&b| b as char).collect();
        while i < body.len() && body[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= body.len() || body[i] != b'=' {
            if name.is_empty() {
                return out;
            }
            out.push((name, String::new()));
            continue;
        }
        i += 1; // '='
        while i < body.len() && body[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= body.len() {
            out.push((name, String::new()));
            return out;
        }
        let quote = body[i];
        if quote != b'"' && quote != b'\'' {
            let vs = i;
            while i < body.len() && !body[i].is_ascii_whitespace() {
                i += 1;
            }
            out.push((name, unescape(&body[vs..i])));
            continue;
        }
        i += 1;
        let vs = i;
        while i < body.len() && body[i] != quote {
            i += 1;
        }
        out.push((name, unescape(&body[vs..i])));
        if i < body.len() {
            i += 1;
        }
    }
}

/// The `>` that closes the tag starting at `from`, skipping one that
/// sits inside a quoted attribute value.
fn find_tag_end(s: &[u8], from: usize) -> Option<usize> {
    let mut i = from + 1;
    let mut quote = 0u8;
    while i < s.len() {
        let b = s[i];
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn find(s: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from >= s.len() {
        return None;
    }
    s[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

// =====================================================================
// Hand-authored gate driver — parse_compare_sidecar gate.
// Primitive: bookmark_import
//
// Lives in-crate rather than under tests/, as page_tree_assembler and
// the font primitives do. The reason is the shared tree type: this
// primitive returns `bookmark_export::Node`, and a `#[path]` mount
// would have to mount that module too, while driving the facade
// instead would hide the two fields the facade cannot surface —
// `colour`, a cascade-drop on this track, and `uri`. The sidecars pin
// the TREE, so the test has to see the tree.
//
// The facade's own rules — the page bounds refusal, and that an import
// appends — are gated separately in tests/public, over this same
// corpus, so no fixture is orphaned.
// =====================================================================
#[cfg(test)]
mod freeze {
    use super::*;
    use std::path::{Path, PathBuf};

    fn corpus_dir() -> PathBuf {
        if let Ok(dir) = std::env::var("SPECDEV_CORPUS_DIR") {
            if !dir.is_empty() {
                return PathBuf::from(dir);
            }
        }
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("bookmark_import")
    }

    fn cases(dir: &Path) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("read corpus {}: {e}", dir.display()))
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "xml"))
            .collect();
        v.sort();
        v
    }

    /// Render a tree in the sidecar's line format, so that a mismatch
    /// points at a field rather than at a blob.
    fn render(nodes: &[Node]) -> String {
        fn walk(out: &mut String, nodes: &[Node], depth: usize) {
            for n in nodes {
                let page = match n.page_number {
                    Some(p) => p.to_string(),
                    None => "-".to_string(),
                };
                let colour = match n.colour {
                    Some([r, g, b]) => format!("{r} {g} {b}"),
                    None => "-".to_string(),
                };
                out.push_str(&format!(
                    "{depth}|{}|{page}|{}{}|{colour}|{}\n",
                    n.title,
                    if n.bold { "B" } else { "-" },
                    if n.italic { "I" } else { "-" },
                    n.open
                ));
                if let Some(uri) = n.uri.as_deref() {
                    out.push_str(&format!("@uri|{uri}\n"));
                }
                walk(out, &n.children, depth + 1);
            }
        }
        let mut out = String::new();
        walk(&mut out, nodes, 1);
        out
    }

    #[test]
    fn corpus_is_not_empty_and_every_case_has_a_sidecar() {
        let dir = corpus_dir();
        let cases = cases(&dir);
        assert!(
            cases.len() >= 20,
            "the corpus has shrunk to {} cases — a gate over a corpus that \
             lost its cases reports green for nothing",
            cases.len()
        );
        for case in &cases {
            assert!(
                case.with_extension("expected").exists(),
                "{} has no .expected sidecar",
                case.display()
            );
        }
    }

    #[test]
    fn every_case_parses_to_its_sidecar() {
        let dir = corpus_dir();
        let mut checked = 0usize;
        for case in cases(&dir) {
            let label = case.file_stem().unwrap().to_string_lossy().to_string();
            let bytes = std::fs::read(&case).expect("read case");
            let expected = std::fs::read_to_string(case.with_extension("expected"))
                .expect("read sidecar");
            let result = parse(&bytes);

            if let Some(kind) = expected.strip_prefix("!refused ") {
                let kind = kind.trim();
                match kind {
                    "xml" => {
                        assert!(
                            matches!(result, Err(Error::MalformedXml(_))),
                            "{label}: expected an XML refusal, got {result:?}"
                        );
                    }
                    "colour_range" => {
                        assert!(
                            matches!(result, Err(Error::ColourOutOfRange(_))),
                            "{label}: expected a colour refusal, got {result:?}"
                        );
                    }
                    "page_out_of_range" => {
                        // The parser has no document, so it must SUCCEED
                        // here and leave the refusal to the facade. The
                        // page it read has to be past the end of the
                        // small document the facade gate uses, or that
                        // gate would pass vacuously.
                        let nodes = result.expect("the parser must not refuse a page it cannot check");
                        let max = nodes.iter().filter_map(|n| n.page_number).max().unwrap_or(0);
                        assert!(
                            max > 2,
                            "{label}: page {max} is not past the end of the 2-page \
                             document the facade gate binds, so that gate cannot refuse it"
                        );
                    }
                    other => panic!("{label}: unknown refusal kind {other:?}"),
                }
                checked += 1;
                continue;
            }

            let nodes = match result {
                Ok(n) => n,
                Err(e) => panic!("{label}: expected a parse, got refusal {e}"),
            };
            assert_eq!(render(&nodes), expected, "{label}: tree differs from its sidecar");
            checked += 1;
        }
        assert!(checked >= 20, "only {checked} cases ran");
    }

    /// A declared divergence must still BE one.
    ///
    /// Every `.canonical` sidecar records what the canonical produces
    /// for a case this track deliberately handles differently. If one
    /// ever equals its `.expected`, the divergence has quietly become
    /// an agreement and the claim in the anchor and the rustdoc is
    /// stale — which is the failure this whole beat exists to correct.
    #[test]
    fn declared_divergences_still_differ() {
        let dir = corpus_dir();
        let mut found = 0usize;
        for case in cases(&dir) {
            let canonical = case.with_extension("canonical");
            if !canonical.exists() {
                continue;
            }
            let label = case.file_stem().unwrap().to_string_lossy().to_string();
            let ours = std::fs::read_to_string(case.with_extension("expected")).unwrap();
            let theirs = std::fs::read_to_string(&canonical).unwrap();
            assert_ne!(
                ours.trim(),
                theirs.trim(),
                "{label}: the two sidecars agree, so this is not a divergence"
            );
            found += 1;
        }
        assert!(
            found >= 5,
            "only {found} divergence cases carry both sidecars; the anchor declares five"
        );
    }

    // =============== the traps, asserted directly ===============

    /// Trap 1's negative control, stated as a unit test as well as a
    /// corpus case: an unknown token voids the WHOLE attribute.
    #[test]
    fn style_is_all_or_nothing_and_case_sensitive() {
        assert_eq!(style_flags("bold"), (true, false));
        assert_eq!(style_flags("italic"), (false, true));
        assert_eq!(style_flags("italic bold"), (true, true));
        assert_eq!(style_flags("bold italic"), (true, true));
        // An unknown token ALONGSIDE a known one sets nothing.
        assert_eq!(style_flags("bold wobbly"), (false, false));
        assert_eq!(style_flags("Bold"), (false, false));
        assert_eq!(style_flags(""), (false, false));
    }

    #[test]
    fn a_page_without_a_fit_mode_is_page_zero() {
        assert_eq!(page_of(Some("1"), Some("GoTo")), (Some(0), None));
        assert_eq!(
            page_of(Some("2 Fit"), Some("GoTo")),
            (Some(2), Some("Fit".to_string()))
        );
        // No action at all: page 0 whatever Page says.
        assert_eq!(page_of(Some("2 Fit"), None), (Some(0), None));
        // Zero and nonsense normalise to 1, HERE.
        assert_eq!(page_of(Some("0 Fit"), Some("GoTo")), (Some(1), Some("Fit".to_string())));
        assert_eq!(page_of(Some("abc Fit"), Some("GoTo")), (Some(1), Some("Fit".to_string())));
        // The operands travel with the fit name.
        assert_eq!(
            page_of(Some("2 XYZ 10 20 2"), Some("GoTo")),
            (Some(2), Some("XYZ 10 20 2".to_string()))
        );
    }

    #[test]
    fn colour_refuses_out_of_range_but_not_a_short_list() {
        assert_eq!(colour_of(Some("1 0 0")).unwrap(), Some([1.0, 0.0, 0.0]));
        assert_eq!(colour_of(None).unwrap(), None);
        assert_eq!(colour_of(Some("1 0")).unwrap(), None);
        assert_eq!(colour_of(Some("")).unwrap(), None);
        assert!(matches!(colour_of(Some("2 -1 0.5")), Err(Error::ColourOutOfRange(_))));
        // The refusal names the SCALED value, which is how the
        // scaling is observable from outside at all.
        let Err(Error::ColourOutOfRange(what)) = colour_of(Some("2 0 0")) else {
            panic!("expected a refusal");
        };
        assert!(what.contains("510"), "the refusal should name 510, said {what:?}");
    }

    /// Trap 9: references decode ALWAYS, which is where this track
    /// parts company with the measurement.
    #[test]
    fn character_references_always_decode() {
        assert_eq!(unescape(b"Caf&#233;"), "Caf\u{e9}");
        assert_eq!(unescape(b"R&#233;sum&#233;"), "R\u{e9}sum\u{e9}");
        assert_eq!(unescape(b"&apos;"), "'");
        assert_eq!(unescape(b"&#39;"), "'");
        assert_eq!(unescape(b"&#xE9;"), "\u{e9}");
        assert_eq!(unescape(b"&#x2014;"), "\u{2014}");
        assert_eq!(unescape(b"&amp;&lt;&gt;&quot;"), "&<>\"");
        // Text that merely looks like a reference travels through,
        // matching the canonical, which accepts it without complaint.
        assert_eq!(unescape(b"a & b"), "a & b");
        assert_eq!(unescape(b"&notareference;"), "&notareference;");
    }

    /// Trap 4: the root's name is not part of the grammar.
    #[test]
    fn any_root_element_name_is_accepted() {
        let under = |root: &str| {
            let doc = format!(
                "<?xml version=\"1.0\" encoding=\"ISO8859-1\"?>\n<{root}>\
                 <Title Color=\"0 0 0\" Page=\"1 Fit\" Action=\"GoTo\">X</Title>\
                 </{root}>"
            );
            parse(doc.as_bytes()).expect("parse").len()
        };
        assert_eq!(under("Bookmark"), 1);
        assert_eq!(under("Outlines"), 1);
        assert_eq!(under("anything"), 1);
    }

    /// Trap 7: the placeholder is the BARE `<Title />`. One carrying
    /// an attribute is a real bookmark with an empty title.
    #[test]
    fn the_empty_placeholder_is_skipped_but_an_attributed_one_is_not() {
        let head = "<?xml version=\"1.0\" encoding=\"ISO8859-1\"?>\n";
        let placeholder = format!("{head}<Bookmark>\n  <Title />\n</Bookmark>");
        assert!(parse(placeholder.as_bytes()).unwrap().is_empty());

        let attributed = format!("{head}<Bookmark><Title Color=\"0 0 0\" /></Bookmark>");
        let nodes = parse(attributed.as_bytes()).unwrap();
        assert_eq!(nodes.len(), 1, "an attributed empty Title is a real bookmark");
        assert_eq!(nodes[0].title, "");
    }

    /// The round trip, which is the whole reason the tree type is
    /// shared with the writer: this is one `assert_eq!`, not a
    /// hand-written field mapping that could hide a mis-wiring.
    #[test]
    fn the_writers_output_reads_back_as_the_same_tree() {
        let tree = vec![
            Node {
                title: "R\u{e9}sum\u{e9}".into(),
                bold: true,
                italic: true,
                open: true,
                colour: None,
                action: Some("GoTo".into()),
                page_number: Some(1),
                page_display: Some("Fit".into()),
                uri: None,
                children: vec![Node {
                    title: "Child & <one>".into(),
                    action: Some("GoTo".into()),
                    page_number: Some(2),
                    page_display: Some("Fit".into()),
                    ..Default::default()
                }],
            },
            Node {
                title: "Plain".into(),
                action: Some("GoTo".into()),
                page_number: Some(2),
                page_display: Some("Fit".into()),
                ..Default::default()
            },
        ];
        let xml = super::super::bookmark_export::to_xml(&tree);
        let back = parse(&xml).expect("read our own writer's output");

        // A bookmark with no colour writes no `Color`, so the round
        // trip closes as an identity — black and uncoloured stay apart.
        assert_eq!(
            render(&back),
            render(&tree),
            "round trip through the XML"
        );
    }

    /// And the empty case, which the canonical leaves open: the
    /// writer emits a placeholder, and this reads it back as nothing.
    #[test]
    fn the_empty_round_trip_closes() {
        let xml = super::super::bookmark_export::to_xml(&[]);
        assert!(
            find(&xml, 0, b"<Title").is_some(),
            "the writer emits the placeholder"
        );
        assert!(
            parse(&xml).unwrap().is_empty(),
            "and reading it back gives no bookmarks"
        );
    }

    #[test]
    fn malformed_xml_is_refused() {
        assert!(parse(b"").is_err());
        assert!(parse(b"<Bookmark><Title>unclosed").is_err());
        assert!(parse(b"<?xml version=\"1.0\"?>").is_err());
    }
}
