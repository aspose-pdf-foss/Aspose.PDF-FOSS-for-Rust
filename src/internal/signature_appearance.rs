//! The normal appearance of a signed signature field (ISO 32000-1
//! §12.5.5, §12.7.4.5): the Form XObject a viewer draws where the
//! signature is.
//!
//! A viewer draws `/AP /N`, so a signature written without one shows an
//! empty box (`signature_appearance` trap 1). The text is the one
//! measured on the canonical — the signer, the date, then reason,
//! location and contact when shown and not empty (trap 2) — in the
//! options' font, size and colours, turned by the options' rotation
//! inside the box (trap 5).

use super::encoding_tables::Encoding;
use super::font_encode::Encoder;
use super::objects::Value;
use super::text_appearance::num;

/// What the appearance shows and how — the caller's appearance options,
/// resolved.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Options {
    /// The standard Type 1 font the text is drawn in.
    pub font: &'static str,
    pub size: f64,
    pub foreground: (f64, f64, f64),
    /// Painted under the text only when the caller set one (trap 6).
    pub background: Option<(f64, f64, f64)>,
    pub show_reason: bool,
    pub show_location: bool,
    pub show_contact: bool,
    pub signed_label: String,
    pub date_label: String,
    pub reason_label: String,
    pub location_label: String,
    pub contact_label: String,
    /// The subject elements to show, in order; `None` shows the whole
    /// subject (trap 3).
    pub subject_format: Option<Vec<&'static str>>,
    pub date_format: String,
    /// Clockwise quarter turns, 0 to 3.
    pub quarter_turns: u8,
    /// Whether the text is shown at all — the signature's own switch;
    /// off, the appearance is empty (trap 2).
    pub show_text: bool,
}

/// The standard font a font family is drawn in, or `None` for a family
/// this writer has no font for — the signature is then refused, as the
/// canonical refuses a family it cannot find.
pub(crate) fn standard_font(family: &str) -> Option<&'static str> {
    let f: String = family.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    match f.as_str() {
        "" | "arial" | "helvetica" => Some("Helvetica"),
        "couriernew" | "courier" => Some("Courier"),
        "timesnewroman" | "times" | "times-roman" | "timesroman" => Some("Times-Roman"),
        _ => None,
    }
}

/// The signer as shown: the subject's attributes most specific first
/// (the reverse of their certificate order), or — with a subject format
/// — the format's elements in its order, each the subject has. A value
/// holding a separator is quoted (trap 3).
pub(crate) fn subject_display(attributes: &[(String, String)], format: Option<&[&str]>) -> String {
    let shown: Vec<&(String, String)> = match format {
        None => attributes.iter().rev().collect(),
        Some(names) => names.iter().filter_map(|n| attributes.iter().find(|(k, _)| k == n)).collect(),
    };
    shown.iter().map(|(k, v)| format!("{k}={}", quoted(v))).collect::<Vec<_>>().join(", ")
}

fn quoted(v: &str) -> String {
    let special = v.chars().any(|c| matches!(c, ',' | '+' | '=' | '"' | '\n' | '<' | '>' | '#' | ';'))
        || v.starts_with(' ')
        || v.ends_with(' ');
    if special {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v.to_string()
    }
}

/// A date in a custom date format (trap 4): `yyyy yy MM M dd d HH H hh h
/// mm m ss s`; text in single quotes, and a character after a
/// backslash, literally; anything else literally.
pub(crate) fn format_date(format: &str, y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64) -> String {
    let chars: Vec<char> = format.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' || c == '"' {
            i += 1;
            while i < chars.len() && chars[i] != c {
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        if c == '\\' {
            if let Some(&n) = chars.get(i + 1) {
                out.push(n);
            }
            i += 2;
            continue;
        }
        let run = chars[i..].iter().take_while(|&&x| x == c).count();
        let twelve = if h % 12 == 0 { 12 } else { h % 12 };
        let field = match c {
            'y' => Some(if run <= 2 { format!("{:0w$}", y % 100, w = run) } else { format!("{y:0run$}") }),
            'M' if run <= 2 => Some(format!("{mo:0run$}")),
            'd' if run <= 2 => Some(format!("{d:0run$}")),
            'H' => Some(format!("{h:0w$}", w = run.min(2))),
            'h' => Some(format!("{twelve:0w$}", w = run.min(2))),
            'm' => Some(format!("{mi:0w$}", w = run.min(2))),
            's' => Some(format!("{s:0w$}", w = run.min(2))),
            _ => None,
        };
        match field {
            Some(f) => out.push_str(&f),
            None => out.extend(std::iter::repeat_n(c, run)),
        }
        i += run;
    }
    out
}

/// The lines shown, top to bottom (trap 2). `date` is the formatted
/// date, `None` for a signature with no date.
pub(crate) fn lines(o: &Options, signer: &str, date: Option<&str>, reason: &str, location: &str, contact: &str) -> Vec<String> {
    if !o.show_text {
        return Vec::new();
    }
    let mut out = vec![format!("{} '{signer}'", o.signed_label)];
    if let Some(date) = date {
        out.push(format!("{}: {date}", o.date_label));
    }
    for (show, label, value) in [
        (o.show_reason, &o.reason_label, reason),
        (o.show_location, &o.location_label, location),
        (o.show_contact, &o.contact_label, contact),
    ] {
        if show && !value.is_empty() {
            out.push(format!("{label}: {value}"));
        }
    }
    out
}

/// The appearance stream for a box `width` × `height`.
pub(crate) fn build(o: &Options, width: f64, height: f64, lines: &[String]) -> Value {
    let mut body = Vec::new();
    if let Some((r, g, b)) = o.background {
        body.extend_from_slice(format!("{} {} {} rg\n0 0 {} {} re\nf\n", num(r), num(g), num(b), num(width), num(height)).as_bytes());
    }
    let (r, g, b) = o.foreground;
    body.extend_from_slice(format!("{} {} {} rg\nq\n", num(r), num(g), num(b)).as_bytes());
    // The text's frame: the box, or the box on its side for a quarter
    // turn (trap 5).
    let frame_height = match o.quarter_turns % 4 {
        0 => {
            body.extend_from_slice(b"1 0 0 1 0 0 cm\n");
            height
        }
        1 => {
            body.extend_from_slice(format!("0 -1 1 0 0 {} cm\n", num(height)).as_bytes());
            width
        }
        2 => {
            body.extend_from_slice(format!("-1 0 0 -1 {} {} cm\n", num(width), num(height)).as_bytes());
            height
        }
        _ => {
            body.extend_from_slice(format!("0 1 -1 0 {} 0 cm\n", num(width)).as_bytes());
            width
        }
    };
    let leading = o.size * 1.2;
    body.extend_from_slice(
        format!("BT\n/F1 {} Tf\n{} TL\n1 0 0 1 0 {} Tm\n", num(o.size), num(leading), num(frame_height - o.size)).as_bytes(),
    );
    let encoder = Encoder::build(Encoding::WinAnsi, &[]);
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            body.extend_from_slice(b"T*\n");
        }
        body.push(b'(');
        for c in line.chars() {
            let code = encoder.encode(c.encode_utf8(&mut [0; 4])).map_or(b'?', |b| b[0]);
            match code {
                b'(' | b')' | b'\\' => body.extend_from_slice(&[b'\\', code]),
                0x20..=0x7E => body.push(code),
                _ => body.extend_from_slice(format!("\\{code:03o}").as_bytes()),
            }
        }
        body.extend_from_slice(b") Tj\n");
    }
    body.extend_from_slice(b"ET\nQ\n");
    let font = Value::Dict(vec![
        (b"Type".to_vec(), Value::Name(b"Font".to_vec())),
        (b"Subtype".to_vec(), Value::Name(b"Type1".to_vec())),
        (b"BaseFont".to_vec(), Value::Name(o.font.as_bytes().to_vec())),
        (b"Encoding".to_vec(), Value::Name(b"WinAnsiEncoding".to_vec())),
    ]);
    Value::Stream {
        dict: vec![
            (b"Type".to_vec(), Value::Name(b"XObject".to_vec())),
            (b"Subtype".to_vec(), Value::Name(b"Form".to_vec())),
            (
                b"BBox".to_vec(),
                Value::Array(vec![Value::Integer(0), Value::Integer(0), Value::Real(width), Value::Real(height)]),
            ),
            (
                b"Resources".to_vec(),
                Value::Dict(vec![(b"Font".to_vec(), Value::Dict(vec![(b"F1".to_vec(), font)]))]),
            ),
        ],
        body,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> Options {
        Options {
            font: "Helvetica",
            size: 10.0,
            foreground: (77.0 / 255.0, 128.0 / 255.0, 1.0),
            background: None,
            show_reason: true,
            show_location: true,
            show_contact: true,
            signed_label: "Digitally signed by".into(),
            date_label: "Date".into(),
            reason_label: "Reason".into(),
            location_label: "Location".into(),
            contact_label: "Contact".into(),
            subject_format: None,
            date_format: "yyyy.MM.dd HH:mm:ss".into(),
            quarter_turns: 0,
            show_text: true,
        }
    }

    fn subject() -> Vec<(String, String)> {
        [("C", "DE"), ("O", "Example Org"), ("OU", "Signing"), ("CN", "Jörg Müller"), ("E", "jm@example.org")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn the_subject_is_shown_most_specific_first() {
        assert_eq!(
            subject_display(&subject(), None),
            "E=jm@example.org, CN=Jörg Müller, OU=Signing, O=Example Org, C=DE"
        );
        assert_eq!(subject_display(&subject(), Some(&["CN", "O"])), "CN=Jörg Müller, O=Example Org");
        assert_eq!(
            subject_display(&subject(), Some(&["CN", "O", "L", "OU", "S", "C"])),
            "CN=Jörg Müller, O=Example Org, OU=Signing, C=DE"
        );
        let acme = vec![("C".to_string(), "US".to_string()), ("O".to_string(), "Acme, Inc.".to_string())];
        assert_eq!(subject_display(&acme, None), "O=\"Acme, Inc.\", C=US");
    }

    #[test]
    fn dates_follow_the_format() {
        assert_eq!(format_date("yyyy.MM.dd HH:mm:ss", 2024, 1, 2, 3, 4, 5), "2024.01.02 03:04:05");
        assert_eq!(format_date("dd.MM.yyyy HH:mm", 2024, 1, 2, 3, 4, 5), "02.01.2024 03:04");
        assert_eq!(format_date("d/M/yy h:m 'at' s", 2024, 1, 2, 15, 4, 5), "2/1/24 3:4 at 5");
    }

    #[test]
    fn empty_and_hidden_values_are_left_out() {
        let o = defaults();
        assert_eq!(
            lines(&o, "CN=x", Some("D"), "r", "l", "c"),
            ["Digitally signed by 'CN=x'", "Date: D", "Reason: r", "Location: l", "Contact: c"]
        );
        assert_eq!(lines(&o, "CN=x", Some("D"), "", "", ""), ["Digitally signed by 'CN=x'", "Date: D"]);
        let hidden = Options { show_reason: false, reason_label: String::new(), ..defaults() };
        assert_eq!(lines(&hidden, "CN=x", None, "r", "l", "")[1..], ["Location: l"]);
        let unlabelled = Options { reason_label: String::new(), ..defaults() };
        assert_eq!(lines(&unlabelled, "CN=x", None, "r", "", "")[1], ": r");
        let silent = Options { show_text: false, ..defaults() };
        assert!(lines(&silent, "CN=x", Some("D"), "r", "l", "c").is_empty());
    }

    #[test]
    fn a_quarter_turn_keeps_the_text_in_the_box() {
        let o = Options { quarter_turns: 1, ..defaults() };
        let Value::Stream { body, .. } = build(&o, 200.0, 100.0, &["a".into()]) else { panic!() };
        let text = String::from_utf8(body).unwrap();
        // The frame is 100 wide and 200 high and maps (u, v) to
        // (v, 100 − u): the first line starts at (190, 100) and runs
        // down — inside 200 × 100.
        assert!(text.contains("0 -1 1 0 0 100 cm"), "{text}");
        assert!(text.contains("1 0 0 1 0 190 Tm"), "{text}");
        let o = Options { quarter_turns: 3, ..defaults() };
        let Value::Stream { body, .. } = build(&o, 200.0, 100.0, &["a".into()]) else { panic!() };
        assert!(String::from_utf8(body).unwrap().contains("0 1 -1 0 200 0 cm"));
    }
}
