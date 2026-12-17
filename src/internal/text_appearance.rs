//! The normal appearance of a text field (ISO 32000-1 §12.7.3.3,
//! §12.7.4.3): the Form XObject a viewer draws for the field's value.
//!
//! A viewer draws `/AP`, not `/V`, so a field whose value changed keeps
//! showing the old text until a new appearance is built (`acroform_io`
//! trap 11). The layout is the one measured on the canonical: the text
//! is clipped to the box inset by one point; its x follows the
//! quadding, from the font's advance widths; a comb field centres each
//! character in its own cell; a multiline field breaks at line breaks,
//! wraps at words, and steps by the font's bounding-box height.
//!
//! Where the canonical uses a constant the standard does not state — the
//! single-line baseline, the size it picks for `/DA` size 0 — this
//! centres the font's bounding box and fits it to the inset box, which
//! lands within a point of the canonical's choice.

use super::encoding_tables::Encoding;
use super::font_encode::Encoder;
use super::objects::Value;
use super::standard14_metrics;

type Entries = Vec<(Vec<u8>, Value)>;

/// What a text appearance is built from.
pub(crate) struct TextField<'a> {
    /// The widget's width and height.
    pub width: f64,
    pub height: f64,
    /// The default appearance string — the field's, else the form's.
    pub da: &'a [u8],
    /// 0 left, 1 centred, 2 right (§12.7.3.3, Table 222).
    pub quadding: i64,
    pub multiline: bool,
    /// The cell count of a comb field: its `/MaxLen`.
    pub comb: Option<usize>,
    pub value: &'a str,
}

/// The appearance stream for `field`. `fonts` is the form's `/DR /Font`
/// dictionary; `resolve` follows an indirect reference.
pub(crate) fn build(field: &TextField<'_>, fonts: &Entries, resolve: &dyn Fn(&Value) -> Option<Value>) -> Value {
    let (font_name, size, colour) = parse_da(field.da);
    let mut resources = fonts.clone();
    let font = match lookup(fonts, &font_name).and_then(|v| match resolve(&v) {
        Some(Value::Dict(d)) => Some(d),
        _ => None,
    }) {
        Some(dict) => Metrics::of(&dict, resolve),
        None => {
            // No resource under that name: a standard font the name stands
            // for, defined in the appearance's own resources.
            let base = standard_font_for(&font_name);
            resources.push((
                font_name.clone(),
                Value::Dict(vec![
                    (b"Type".to_vec(), Value::Name(b"Font".to_vec())),
                    (b"Subtype".to_vec(), Value::Name(b"Type1".to_vec())),
                    (b"BaseFont".to_vec(), Value::Name(base.as_bytes().to_vec())),
                    (b"Encoding".to_vec(), Value::Name(b"WinAnsiEncoding".to_vec())),
                ]),
            ));
            Metrics::standard(base)
        }
    };
    let body = content(field, &font, &font_name, size, &colour);
    Value::Stream {
        dict: vec![
            (b"Type".to_vec(), Value::Name(b"XObject".to_vec())),
            (b"Subtype".to_vec(), Value::Name(b"Form".to_vec())),
            (
                b"BBox".to_vec(),
                Value::Array(vec![Value::Integer(0), Value::Integer(0), Value::Real(field.width), Value::Real(field.height)]),
            ),
            (b"Resources".to_vec(), Value::Dict(vec![(b"Font".to_vec(), Value::Dict(resources))])),
        ],
        body,
    }
}

/// The marked content: `/Tx BMC q <clip> BT <colour> <font> <text> ET Q EMC`.
fn content(field: &TextField<'_>, font: &Metrics, font_name: &[u8], size: f64, colour: &str) -> Vec<u8> {
    let (w, h) = (field.width, field.height);
    if field.value.is_empty() {
        return b"/Tx BMC\nEMC\n".to_vec();
    }
    let encoder = Encoder::build(Encoding::WinAnsi, &[]);
    let codes = |text: &str| -> Vec<u8> {
        text.chars().map(|c| encoder.encode(c.encode_utf8(&mut [0; 4])).map_or(b'?', |b| b[0])).collect()
    };
    let size = if size > 0.0 {
        size
    } else if field.multiline {
        12.0
    } else {
        // Fit the bounding box to the box less the inset, and the text to
        // its width.
        let by_height = (h - 4.0) / font.box_height();
        let unit = font.width(&codes(field.value));
        if unit > 0.0 { by_height.min((w - 4.0) / unit) } else { by_height }
    };
    let mut ops = String::new();
    ops.push_str(&format!("/Tx BMC\nq\n1 1 {} {} re\nW\nn\nBT\n", num(w - 2.0), num(h - 2.0)));
    if !colour.is_empty() {
        ops.push_str(colour);
        ops.push('\n');
    }
    ops.push_str(&format!("/{} {} Tf\n", String::from_utf8_lossy(font_name), num(size)));
    let mut body = ops.into_bytes();
    // Centre the bounding box vertically.
    let baseline = (h - size * font.box_centre_twice()) / 2.0;
    let x_for = |text_width: f64| match field.quadding {
        1 => (w - text_width) / 2.0,
        2 => w - 2.0 - text_width,
        _ => 2.0,
    };
    if let Some(cells) = field.comb.filter(|n| *n > 0 && !field.multiline) {
        let cell = (w - 2.0) / cells as f64;
        let mut at = (0.0, 0.0);
        for (i, ch) in field.value.chars().take(cells).enumerate() {
            let code = codes(&ch.to_string());
            let x = 1.0 + i as f64 * cell + (cell - font.width(&code) * size) / 2.0;
            let y = if i == 0 { baseline } else { at.1 };
            show(&mut body, x - at.0, y - at.1, &code);
            at = (x, y);
        }
    } else if field.multiline {
        let leading = size * font.box_height();
        let inner = w - 4.0;
        let lines = wrap(field.value, inner, &|t: &str| font.width(&codes(t)) * size);
        let mut at = (0.0, 0.0);
        for (i, line) in lines.iter().enumerate() {
            let code = codes(line);
            let x = x_for(font.width(&code) * size);
            let y = if i == 0 { h - 2.0 - leading } else { at.1 - leading };
            show(&mut body, x - at.0, y - at.1, &code);
            at = (x, y);
        }
    } else {
        let code = codes(field.value);
        show(&mut body, x_for(font.width(&code) * size), baseline, &code);
    }
    body.extend_from_slice(b"ET\nQ\nEMC\n");
    body
}

/// `dx dy Td (text) Tj`, the string escaped (§7.3.4.2).
fn show(body: &mut Vec<u8>, dx: f64, dy: f64, code: &[u8]) {
    body.extend_from_slice(format!("{} {} Td\n(", num(dx), num(dy)).as_bytes());
    for &b in code {
        match b {
            b'(' | b')' | b'\\' => body.extend_from_slice(&[b'\\', b]),
            0x20..=0x7E => body.push(b),
            _ => body.extend_from_slice(format!("\\{b:03o}").as_bytes()),
        }
    }
    body.extend_from_slice(b") Tj\n");
}

/// The value as lines: broken at each line break, then wrapped at words
/// to `width`; a word wider than a line is broken between characters.
fn wrap(value: &str, width: f64, measure: &dyn Fn(&str) -> f64) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in value.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        let mut line = String::new();
        for word in paragraph.split(' ') {
            let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if measure(&candidate) <= width || line.is_empty() && measure(word) <= width {
                line = candidate;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            for ch in word.chars() {
                let next = format!("{line}{ch}");
                if measure(&next) > width && !line.is_empty() {
                    lines.push(std::mem::replace(&mut line, ch.to_string()));
                } else {
                    line = next;
                }
            }
        }
        lines.push(line);
    }
    lines
}

/// The font, size and colour operators of a default appearance string:
/// the operands of `Tf`, and every other operator as written.
fn parse_da(da: &[u8]) -> (Vec<u8>, f64, String) {
    let text = String::from_utf8_lossy(da);
    let tokens: Vec<&str> = text.split_whitespace().collect();
    match tokens.iter().position(|t| *t == "Tf").filter(|i| *i >= 2) {
        Some(i) => {
            let name = tokens[i - 2].trim_start_matches('/').as_bytes().to_vec();
            let size = tokens[i - 1].parse().unwrap_or(0.0);
            let rest: Vec<&str> = tokens[..i - 2].iter().chain(&tokens[i + 1..]).copied().collect();
            (name, size, rest.join(" "))
        }
        None => (b"Helv".to_vec(), 0.0, tokens.join(" ")),
    }
}

/// The standard font a conventional resource name stands for.
fn standard_font_for(name: &[u8]) -> &'static str {
    match name {
        b"HeBo" => "Helvetica-Bold",
        b"Cour" => "Courier",
        b"CoBo" => "Courier-Bold",
        b"TiRo" => "Times-Roman",
        b"TiBo" => "Times-Bold",
        _ => "Helvetica",
    }
}

fn lookup(entries: &Entries, key: &[u8]) -> Option<Value> {
    entries.iter().find(|(k, _)| k.as_slice() == key).map(|(_, v)| v.clone())
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Integer(n) => Some(*n as f64),
        Value::Real(r) => Some(*r),
        _ => None,
    }
}

/// What a layout needs of a font: advance widths, and the bottom and top
/// of its bounding box (1000-unit em space).
struct Metrics {
    base_font: String,
    first_char: i64,
    widths: Vec<f64>,
    bottom: f64,
    top: f64,
}

impl Metrics {
    fn of(dict: &Entries, resolve: &dyn Fn(&Value) -> Option<Value>) -> Self {
        let base_font = match lookup(dict, b"BaseFont") {
            Some(Value::Name(n)) => String::from_utf8_lossy(&n).into_owned(),
            _ => "Helvetica".to_string(),
        };
        let first_char = lookup(dict, b"FirstChar").as_ref().and_then(number).unwrap_or(0.0) as i64;
        let widths = match lookup(dict, b"Widths").and_then(|v| resolve(&v)) {
            Some(Value::Array(items)) => items.iter().map(|v| resolve(v).as_ref().and_then(number).unwrap_or(0.0)).collect(),
            _ => Vec::new(),
        };
        let mut metrics = Metrics { first_char, widths, ..Metrics::standard(&base_font) };
        metrics.base_font = base_font;
        let descriptor = match lookup(dict, b"FontDescriptor").and_then(|v| resolve(&v)) {
            Some(Value::Dict(d)) => d,
            _ => Vec::new(),
        };
        if let Some(Value::Array(bbox)) = lookup(&descriptor, b"FontBBox").and_then(|v| resolve(&v)) {
            if let (Some(bottom), Some(top)) = (bbox.get(1).and_then(number), bbox.get(3).and_then(number)) {
                if top > bottom {
                    (metrics.bottom, metrics.top) = (bottom, top);
                }
            }
        }
        metrics
    }

    /// A standard font's metrics: the Standard-14 advance widths, and its
    /// AFM bounding box.
    fn standard(base_font: &str) -> Self {
        let lower = base_font.to_ascii_lowercase();
        let bold = lower.contains("bold");
        let italic = lower.contains("italic") || lower.contains("oblique");
        let (bottom, top) = if lower.starts_with("courier") {
            if bold { (-250.0, 801.0) } else { (-250.0, 805.0) }
        } else if lower.starts_with("times") {
            match (bold, italic) {
                (true, true) => (-218.0, 921.0),
                (true, false) => (-218.0, 935.0),
                (false, true) => (-217.0, 883.0),
                (false, false) => (-218.0, 898.0),
            }
        } else if bold {
            (-228.0, 962.0)
        } else {
            (-225.0, 931.0)
        };
        Metrics { base_font: base_font.to_string(), first_char: 0, widths: Vec::new(), bottom, top }
    }

    /// The width of `codes` at size 1.
    fn width(&self, codes: &[u8]) -> f64 {
        codes
            .iter()
            .map(|&c| {
                let own = (c as i64 - self.first_char)
                    .try_into()
                    .ok()
                    .and_then(|i: usize| self.widths.get(i).copied());
                own.unwrap_or_else(|| standard14_metrics::width(&self.base_font, c).unwrap_or(500) as f64) / 1000.0
            })
            .sum()
    }

    /// The bounding box's height at size 1 — the leading of a multiline
    /// field.
    fn box_height(&self) -> f64 {
        (self.top - self.bottom) / 1000.0
    }

    /// Bottom plus top at size 1: a baseline at (h − size × this) / 2
    /// centres the bounding box in a box h high.
    fn box_centre_twice(&self) -> f64 {
        (self.top + self.bottom) / 1000.0
    }
}

/// A number as content-stream text: at most three decimals, no trailing
/// zeros.
pub(crate) fn num(value: f64) -> String {
    let rounded = (value * 1000.0).round() / 1000.0;
    if rounded == rounded.trunc() {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field<'a>(value: &'a str, da: &'a [u8], quadding: i64, w: f64, h: f64) -> TextField<'a> {
        TextField { width: w, height: h, da, quadding, multiline: false, comb: None, value }
    }

    fn text(v: &Value) -> String {
        match v {
            Value::Stream { body, .. } => String::from_utf8_lossy(body).into_owned(),
            _ => panic!("not a stream"),
        }
    }

    /// The measured x of each quadding.
    #[test]
    fn quadding_places_the_text_by_its_width() {
        let none = |_: &Value| None;
        let fonts = Vec::new();
        let at = |q, da: &[u8]| text(&build(&field("hello", da, q, 200.0, 20.0), &fonts, &none));
        assert!(at(0, b"/Helv 12 Tf 0 g").contains("\n2 "), "{}", at(0, b"/Helv 12 Tf 0 g"));
        assert!(at(1, b"/Helv 10 Tf 1 0 0 rg").contains("\n89.44 "));
        assert!(at(2, b"/Helv 12 Tf 0 g").contains("\n172.656 "));
        assert!(at(1, b"/Helv 10 Tf 1 0 0 rg").contains("1 0 0 rg\n/Helv 10 Tf\n"));
    }

    #[test]
    fn a_long_line_wraps_at_words_and_a_long_word_between_characters() {
        let measure = |t: &str| t.chars().count() as f64;
        assert_eq!(wrap("ab cd ef\ngh", 5.0, &measure), ["ab cd", "ef", "gh"]);
        assert_eq!(wrap("abcdefg", 3.0, &measure), ["abc", "def", "g"]);
    }

    #[test]
    fn a_da_without_a_font_falls_back_to_helvetica() {
        assert_eq!(parse_da(b"0 g"), (b"Helv".to_vec(), 0.0, "0 g".to_string()));
        assert_eq!(parse_da(b"/Cour 12 Tf 0 g"), (b"Cour".to_vec(), 12.0, "0 g".to_string()));
    }
}
