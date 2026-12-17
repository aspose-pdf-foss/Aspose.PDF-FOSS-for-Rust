//! Content-stream text replacement — `Feedstock/PDF/Spec/content_text_replace.yaml`
//! merged with `Feedstock/PDF/Spec/targets/rust/content_text_replace.yaml`.
//! Strategy lock: from_scratch, std-only.
//!
//! Rewrites the text a page shows, in place. ISO 32000-1 §9.4 for the
//! operators; the API behaviour was measured, and the anchor carries
//! the measurements.
//!
//! THE WORK IS A SPLICE, AND THAT DICTATES THE INPUT. Every byte the
//! replacement does not touch comes out unchanged, so this walks
//! [`lexer`](super::lexer) tokens — which keep their original bytes
//! and offsets — and not [`content_stream`](super::content_stream)
//! operations, which fold a literal `(text)` and a hex `<74657874>`
//! into the same decoded bytes with the source kind gone. Re-emitting
//! from the semantic form would silently rewrite every string in the
//! stream into one spelling.
//!
//! THE ONE RULE: A RUN IS THE TEXT DRAWN ON ONE LINE. A match may span
//! several show operators, a `TJ` array's elements, a kern, a
//! horizontal `Td`, even a wholesale `Tm` that keeps the same `y`. A
//! move that changes `y` ends the run, and nothing spans the break.
//! The position repair below reaches exactly as far.

use std::fmt;

use super::lexer::{self, Token, TokenKind};

/// Everything about fonts this module refuses to know. The caller
/// resolves a font resource name; here it is an opaque handle.
///
/// `decode_one` rather than a whole-string decode because the splice
/// needs to map a character position in the run's text back to a byte
/// in an operand, and only a per-code decode gives that. The overlay's
/// sketch asked for a whole-string `decode`, which cannot.
pub(crate) trait TextServices {
    /// The characters shown by the code starting at `bytes[at]`, and
    /// how many bytes it consumed. `None` if the font is unresolvable.
    fn decode_one(&self, font: &[u8], bytes: &[u8], at: usize) -> Option<(String, usize)>;

    /// The bytes that show `text`, or `None` when the font cannot
    /// represent some character — which refuses the whole edit rather
    /// than approximating it (anchor trap 6).
    fn encode(&self, font: &[u8], text: &str) -> Option<Vec<u8>>;

    /// The advance of `text` at `size`, in text space. `None` when any
    /// glyph's real width is unknown: a guessed width would anchor the
    /// trailing text plausibly and wrongly.
    fn advance(&self, font: &[u8], size: f64, text: &str) -> Option<f64>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Error {
    /// The stream's tokens do not form the text objects this needs, or
    /// carry a construct the repair cannot reason about.
    Malformed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Malformed(why) => write!(f, "content_text_replace: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// How the replaced run should be drawn, when an overload says so.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Restyle {
    /// A font resource name the caller has already added to the page.
    pub font: Option<Vec<u8>>,
    pub size: Option<f64>,
}

impl Restyle {
    pub(crate) fn is_empty(&self) -> bool {
        self.font.is_none() && self.size.is_none()
    }
}

/// Replace the first occurrence of `search` with `replacement`.
///
/// `Ok(None)` means no match: the caller leaves the original bytes
/// alone rather than writing back an identical copy.
pub(crate) fn replace_first(
    stream: &[u8],
    search: &str,
    replacement: &str,
    restyle: &Restyle,
    services: &dyn TextServices,
) -> Result<Option<Vec<u8>>, Error> {
    let tokens = lexer::lex(stream);
    let ops = operations(&tokens);
    let runs = runs(&ops, &tokens, services)?;

    for run in &runs {
        let Some(hit) = find(run, search) else { continue };
        return splice(stream, &tokens, &ops, run, &hit, replacement, restyle, services)
            .map(Some);
    }
    Ok(None)
}

// ---- operations ------------------------------------------------------

/// One content-stream operation as byte ranges into the stream.
#[derive(Debug, Clone)]
struct Op {
    /// Index of the operator's token.
    operator: usize,
    /// Token indices of the operands, in source order, trivia dropped.
    operands: Vec<usize>,
    /// Byte range covering operands and operator together.
    start: usize,
    end: usize,
}

/// Keywords that are operands rather than operators. Everything else
/// in keyword position closes an operation, which is the shape of a
/// content stream: operands first, operator last.
const OPERAND_KEYWORDS: [&[u8]; 3] = [b"true", b"false", b"null"];

fn operations(tokens: &[Token<'_>]) -> Vec<Op> {
    let mut out = Vec::new();
    let mut operands: Vec<usize> = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        match token.kind {
            TokenKind::Whitespace | TokenKind::Eol | TokenKind::Comment => continue,
            TokenKind::Keyword if !OPERAND_KEYWORDS.contains(&token.bytes) => {
                let start = operands
                    .first()
                    .map(|&f| tokens[f].offset)
                    .unwrap_or(token.offset);
                out.push(Op {
                    operator: i,
                    operands: std::mem::take(&mut operands),
                    start,
                    end: token.offset + token.bytes.len(),
                });
            }
            _ => operands.push(i),
        }
    }
    out
}

// ---- runs ------------------------------------------------------------

/// One show operator inside a run.
#[derive(Debug, Clone)]
struct Show {
    /// Index into the op list.
    op: usize,
    /// The characters it draws, with the byte offset of each code
    /// inside its own operand's decoded bytes. Only used to cut the
    /// operand at a character boundary.
    text: String,
    /// Where it starts drawing, in text space.
    x: f64,
    /// The font resource and size in effect.
    font: Vec<u8>,
    size: f64,
}

/// The show operators drawn on one line, in order, plus the text they
/// draw concatenated.
#[derive(Debug, Clone)]
struct Run {
    shows: Vec<Show>,
    text: String,
    /// Ops after the run inside the same text object, so the closing
    /// `Tm` lands before `ET`.
    text_object_end: Option<usize>,
    /// The line matrix position at the end of the text object, which
    /// the closing `Tm` restores.
    end_x: f64,
    end_y: f64,
}

fn number(tokens: &[Token<'_>], idx: usize) -> Option<f64> {
    std::str::from_utf8(tokens[idx].bytes).ok()?.parse().ok()
}

fn runs(
    ops: &[Op],
    tokens: &[Token<'_>],
    services: &dyn TextServices,
) -> Result<Vec<Run>, Error> {
    let mut out: Vec<Run> = Vec::new();
    let mut current: Vec<Show> = Vec::new();

    let mut font: Vec<u8> = Vec::new();
    let mut size = 0.0f64;
    let mut line = (0.0f64, 0.0f64);
    let mut cur_x = 0.0f64;
    let mut leading = 0.0f64;
    let mut in_text = false;

    // Close the current run, recording where its text object ends.
    macro_rules! flush {
        ($end:expr, $ex:expr, $ey:expr) => {
            if !current.is_empty() {
                let shows = std::mem::take(&mut current);
                let text = shows.iter().map(|s| s.text.as_str()).collect::<String>();
                out.push(Run { shows, text, text_object_end: $end, end_x: $ex, end_y: $ey });
            } else {
                current.clear();
            }
        };
    }

    for (index, op) in ops.iter().enumerate() {
        let operator = tokens[op.operator].bytes;
        match operator {
            b"BT" => {
                in_text = true;
                line = (0.0, 0.0);
                cur_x = 0.0;
                leading = 0.0;
                current.clear();
            }
            b"ET" => {
                flush!(Some(index), line.0, line.1);
                in_text = false;
            }
            _ if !in_text => {}
            b"Tf" => {
                if let Some(&name) = op.operands.first() {
                    font = tokens[name].bytes.strip_prefix(b"/").unwrap_or(tokens[name].bytes).to_vec();
                }
                if let Some(&sz) = op.operands.get(1) {
                    size = number(tokens, sz).unwrap_or(size);
                }
            }
            b"Td" | b"TD" => {
                let tx = op.operands.first().and_then(|&i| number(tokens, i)).unwrap_or(0.0);
                let ty = op.operands.get(1).and_then(|&i| number(tokens, i)).unwrap_or(0.0);
                if operator == b"TD" {
                    leading = -ty;
                }
                if ty != 0.0 {
                    // A new line: the run ends here.
                    flush!(None, 0.0, 0.0);
                }
                line = (line.0 + tx, line.1 + ty);
                cur_x = line.0;
            }
            b"Tm" => {
                let v: Vec<f64> = op
                    .operands
                    .iter()
                    .map(|&i| number(tokens, i).unwrap_or(0.0))
                    .collect();
                if v.len() < 6 {
                    return Err(Error::Malformed("Tm with fewer than six operands".into()));
                }
                if v[0] != 1.0 || v[1] != 0.0 || v[2] != 0.0 || v[3] != 1.0 {
                    // Scaled, rotated or skewed text: the advance
                    // arithmetic below would be wrong, and a wrong
                    // anchor is worse than a refusal.
                    return Err(Error::Malformed(
                        "a Tm that scales, rotates or skews is out of scope".into(),
                    ));
                }
                if v[5] != line.1 {
                    flush!(None, 0.0, 0.0);
                }
                line = (v[4], v[5]);
                cur_x = line.0;
            }
            b"T*" => {
                if leading != 0.0 {
                    flush!(None, 0.0, 0.0);
                }
                line = (line.0, line.1 - leading);
                cur_x = line.0;
            }
            b"TL" => {
                leading = op.operands.first().and_then(|&i| number(tokens, i)).unwrap_or(leading);
            }
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                if operator == b"'" || operator == b"\"" {
                    // Both move to the next line before showing.
                    if leading != 0.0 {
                        flush!(None, 0.0, 0.0);
                    }
                    line = (line.0, line.1 - leading);
                    cur_x = line.0;
                }
                let text = shown_text(op, tokens, &font, services);
                let advance = match services.advance(&font, size, &text) {
                    Some(a) => a,
                    None => {
                        // An unmeasurable run cannot be repaired past,
                        // so it ends the run rather than poisoning it.
                        flush!(None, 0.0, 0.0);
                        continue;
                    }
                };
                current.push(Show {
                    op: index,
                    text,
                    x: cur_x,
                    font: font.clone(),
                    size,
                });
                cur_x += advance;
            }
            _ => {}
        }
    }
    flush!(None, 0.0, 0.0);
    Ok(out)
}

/// The text a show operation draws: the one string of a `Tj`, or every
/// string element of a `TJ` array concatenated.
fn shown_text(
    op: &Op,
    tokens: &[Token<'_>],
    font: &[u8],
    services: &dyn TextServices,
) -> String {
    let mut out = String::new();
    for &idx in &op.operands {
        let token = &tokens[idx];
        let Some(raw) = string_bytes(token) else { continue };
        let mut at = 0usize;
        while at < raw.len() {
            match services.decode_one(font, &raw, at) {
                Some((chunk, used)) if used > 0 => {
                    out.push_str(&chunk);
                    at += used;
                }
                _ => break,
            }
        }
    }
    out
}

/// The decoded bytes of a string token, literal or hex.
fn string_bytes(token: &Token<'_>) -> Option<Vec<u8>> {
    match token.kind {
        TokenKind::StringLiteral => Some(unescape_literal(token.bytes)),
        TokenKind::StringHex => {
            let inner: Vec<u8> = token
                .bytes
                .iter()
                .copied()
                .filter(|b| b.is_ascii_hexdigit())
                .collect();
            let mut out = Vec::with_capacity(inner.len() / 2 + 1);
            for pair in inner.chunks(2) {
                let hi = (pair[0] as char).to_digit(16)? as u8;
                let lo = pair.get(1).map(|c| (*c as char).to_digit(16).unwrap_or(0) as u8).unwrap_or(0);
                out.push(hi << 4 | lo);
            }
            Some(out)
        }
        _ => None,
    }
}

fn unescape_literal(bytes: &[u8]) -> Vec<u8> {
    let inner = bytes
        .strip_prefix(b"(")
        .and_then(|b| b.strip_suffix(b")"))
        .unwrap_or(bytes);
    let mut out = Vec::with_capacity(inner.len());
    let mut i = 0;
    while i < inner.len() {
        if inner[i] != b'\\' {
            out.push(inner[i]);
            i += 1;
            continue;
        }
        i += 1;
        if i >= inner.len() {
            break;
        }
        match inner[i] {
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'\n' => {}
            d @ b'0'..=b'7' => {
                let mut value = (d - b'0') as u32;
                let mut taken = 1;
                while taken < 3 && i + 1 < inner.len() && (b'0'..=b'7').contains(&inner[i + 1]) {
                    i += 1;
                    value = value * 8 + (inner[i] - b'0') as u32;
                    taken += 1;
                }
                out.push(value as u8);
            }
            other => out.push(other),
        }
        i += 1;
    }
    out
}

/// A literal string operand for `bytes`.
fn literal(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![b'('];
    for &b in bytes {
        match b {
            b'(' | b')' | b'\\' => {
                out.push(b'\\');
                out.push(b);
            }
            0x20..=0x7e => out.push(b),
            other => out.extend_from_slice(format!("\\{other:03o}").as_bytes()),
        }
    }
    out.push(b')');
    out
}

// ---- matching --------------------------------------------------------

#[derive(Debug, Clone)]
struct Hit {
    /// Index into `run.shows` of the first and last show the match
    /// touches, and the character offsets inside each.
    first: usize,
    first_char: usize,
    last: usize,
    last_char_end: usize,
    /// The matched text, for measuring the old advance.
    matched: String,
}

fn find(run: &Run, search: &str) -> Option<Hit> {
    // An empty search swallows the whole run — measured, and the
    // alternative readings are "no match" (diverges) and an infinite
    // loop over empty matches.
    let (at, matched) = if search.is_empty() {
        (0usize, run.text.clone())
    } else {
        (run.text.find(search)?, search.to_string())
    };
    let end = at + matched.len();

    let mut first = None;
    let mut first_char = 0;
    let mut last = 0;
    let mut last_char_end = 0;
    let mut cursor = 0usize;
    for (i, show) in run.shows.iter().enumerate() {
        let len = show.text.len();
        let piece = cursor..cursor + len;
        if first.is_none() && piece.end > at {
            first = Some(i);
            first_char = at.saturating_sub(piece.start);
        }
        if piece.start < end {
            last = i;
            last_char_end = (end - piece.start).min(len);
        }
        cursor = piece.end;
    }
    Some(Hit { first: first?, first_char, last, last_char_end, matched })
}

// ---- the splice ------------------------------------------------------

struct Edit {
    start: usize,
    end: usize,
    bytes: Vec<u8>,
}

fn format_number(value: f64) -> String {
    let rounded = (value * 1e6).round() / 1e6;
    if rounded == rounded.trunc() && rounded.abs() < 1e15 {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded}")
    }
}

fn tm(x: f64, y: f64) -> Vec<u8> {
    format!("1 0 0 1 {} {} Tm", format_number(x), format_number(y)).into_bytes()
}

#[allow(clippy::too_many_arguments)]
fn splice(
    stream: &[u8],
    tokens: &[Token<'_>],
    ops: &[Op],
    run: &Run,
    hit: &Hit,
    replacement: &str,
    restyle: &Restyle,
    services: &dyn TextServices,
) -> Result<Vec<u8>, Error> {
    let first = &run.shows[hit.first];
    let last = &run.shows[hit.last];

    // The text that stays either side of the match, inside the ops the
    // match touches.
    let prefix: String = first.text.chars().take(hit.first_char).collect();
    let suffix: String = {
        let mut chars = last.text.chars();
        let skip = last.text[..hit.last_char_end].chars().count();
        for _ in 0..skip {
            chars.next();
        }
        chars.collect()
    };

    let draw_font = restyle.font.clone().unwrap_or_else(|| first.font.clone());
    let draw_size = restyle.size.unwrap_or(first.size);

    // Without a restyle the text either side of the match stays in the
    // same operand, which draws the same marks as splitting it. WITH a
    // restyle it may not: a `Tf` before the operand would restyle the
    // prefix and the suffix too, so the operand splits in three and
    // only the replacement sits between the two `Tf`s (trap 4). The
    // suffix then follows the replacement where the restyled advance
    // leaves it, which is the original position plus the delta below.
    let has_neighbours = !prefix.is_empty() || !suffix.is_empty();
    let split = !restyle.is_empty() && has_neighbours;
    let unencodable = || Error::Malformed(format!("the font cannot represent {replacement:?}"));
    let pieces: Vec<(Vec<u8>, bool)> = if split {
        let mut pieces = Vec::new();
        if !prefix.is_empty() {
            pieces.push((services.encode(&first.font, &prefix).ok_or_else(unencodable)?, false));
        }
        pieces.push((services.encode(&draw_font, replacement).ok_or_else(unencodable)?, true));
        if !suffix.is_empty() {
            pieces.push((services.encode(&first.font, &suffix).ok_or_else(unencodable)?, false));
        }
        pieces
    } else {
        let whole = format!("{prefix}{replacement}{suffix}");
        vec![(services.encode(&draw_font, &whole).ok_or_else(unencodable)?, true)]
    };

    // The delta that moves everything after the match, measured in the
    // state the replacement is ACTUALLY drawn in — the anchor's
    // declared divergence from the canonical, which measures in the
    // pre-call state and so draws the tail under the replacement.
    let old_advance = services
        .advance(&first.font, first.size, &hit.matched)
        .ok_or_else(|| Error::Malformed("the matched text has no measurable width".into()))?;
    let new_advance = services
        .advance(&draw_font, draw_size, replacement)
        .ok_or_else(|| Error::Malformed("the replacement has no measurable width".into()))?;
    let delta = new_advance - old_advance;

    let mut edits: Vec<Edit> = Vec::new();

    // 1. The matched span becomes the first op's operand — or, split,
    //    three shows in its place — with the restyle around the
    //    replacement alone.
    let first_op = &ops[first.op];
    let is_array = ops[first.op]
        .operands
        .first()
        .map(|&i| tokens[i].kind == TokenKind::ArrayOpen)
        .unwrap_or(false);
    let mut operand = Vec::new();
    for (encoded, restyled) in &pieces {
        if !operand.is_empty() {
            operand.push(b' ');
        }
        if *restyled && !restyle.is_empty() {
            operand.extend_from_slice(b"/");
            operand.extend_from_slice(&draw_font);
            operand.extend_from_slice(format!(" {} Tf ", format_number(draw_size)).as_bytes());
        }
        if is_array {
            operand.push(b'[');
            operand.extend_from_slice(&literal(encoded));
            operand.push(b']');
        } else {
            operand.extend_from_slice(&literal(encoded));
        }
        operand.push(b' ');
        operand.extend_from_slice(tokens[first_op.operator].bytes);
        if *restyled && !restyle.is_empty() {
            operand.extend_from_slice(b" /");
            operand.extend_from_slice(&first.font);
            operand.extend_from_slice(format!(" {} Tf", format_number(first.size)).as_bytes());
        }
    }
    edits.push(Edit { start: first_op.start, end: first_op.end, bytes: operand });

    // 2. Every other show op the match touched disappears; positioning
    //    operators between them stay.
    for show in &run.shows[hit.first + 1..=hit.last] {
        let op = &ops[show.op];
        edits.push(Edit { start: op.start, end: op.end, bytes: Vec::new() });
    }

    // 3. Each following show on the same line is re-anchored at its own
    //    original position plus the delta.
    let mut repaired = false;
    if delta != 0.0 {
        for show in &run.shows[hit.last + 1..] {
            let op = &ops[show.op];
            let mut bytes = tm(show.x + delta, run.end_y);
            bytes.push(b' ');
            bytes.extend_from_slice(&stream[op.start..op.end]);
            edits.push(Edit { start: op.start, end: op.end, bytes });
            repaired = true;
        }
    }

    // 4. One closing Tm restores the position the original stream would
    //    have reached. Only when something was re-anchored.
    if repaired {
        if let Some(end_index) = run.text_object_end {
            let et = &ops[end_index];
            let mut bytes = tm(run.end_x, run.end_y);
            bytes.push(b' ');
            bytes.extend_from_slice(&stream[et.start..et.end]);
            edits.push(Edit { start: et.start, end: et.end, bytes });
        }
    }

    Ok(apply(stream, edits))
}

/// Apply the edits, trimming the whitespace an emptied operation leaves
/// behind so the output has no double spaces.
fn apply(stream: &[u8], mut edits: Vec<Edit>) -> Vec<u8> {
    edits.sort_by_key(|e| e.start);
    let mut out = Vec::with_capacity(stream.len());
    let mut cursor = 0usize;
    for edit in edits {
        if edit.start < cursor {
            continue;
        }
        out.extend_from_slice(&stream[cursor..edit.start]);
        if edit.bytes.is_empty() {
            // Swallow one following space so `(a) Tj (b) Tj` losing its
            // second operation does not leave `(a) Tj  `.
            cursor = edit.end;
            if stream.get(cursor) == Some(&b' ') {
                cursor += 1;
            } else if out.last() == Some(&b' ') {
                out.pop();
            }
            continue;
        }
        out.extend_from_slice(&edit.bytes);
        cursor = edit.end;
    }
    out.extend_from_slice(&stream[cursor..]);
    out
}
