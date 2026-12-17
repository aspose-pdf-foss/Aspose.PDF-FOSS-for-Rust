// Hand-authored gate driver — parse_serialize_roundtrip gate.
// Primitive: content_text_replace
// Freeze gate: for each `tests/fixtures/content_text_replace/*.case`,
// asserts the primitive turns the input content stream into the pinned
// output stream BYTE FOR BYTE, or reports no replacement when the case
// says so.
//
// The corpus was authored in closed form from the anchor and
// cross-checked against the eight position figures the canonical
// emitted before a single fixture was written; the canonical does not
// run here and was never asked for this output.
//
// WHY THE COMPARISON IS BYTES. The splice requirement is itself a
// statement about bytes: every operator the replacement does not touch
// must come out unchanged, down to its spelling. A driver that
// re-parsed both sides into operations would pass a stream that had
// been reformatted or had its strings re-spelled, which is the one
// failure mode anchor trap 3 exists to prevent.
//
// Mounts the primitive and the four leaf modules its services need.
// All four — lexer, agl, encoding_tables, standard14_metrics — import
// nothing from the crate, so the chain is flat; page_renderer_test
// mounts twenty.

#[path = "../../src/internal/lexer.rs"]
mod lexer;
#[path = "../../src/internal/agl.rs"]
mod agl;
#[path = "../../src/internal/encoding_tables.rs"]
mod encoding_tables;
#[path = "../../src/internal/standard14_metrics.rs"]
mod standard14_metrics;
#[path = "../../src/internal/font_encode.rs"]
mod font_encode;
#[path = "../../src/internal/content_text_replace.rs"]
mod content_text_replace;

use content_text_replace::{replace_first, Restyle, TextServices};
use std::fs;
use std::path::PathBuf;

/// The two fonts the corpus uses, both WinAnsi simple fonts: `F1` is
/// Helvetica and `F0` is Courier, which only ever appears as a restyle
/// target.
struct CorpusFonts;

impl CorpusFonts {
    fn base(font: &[u8]) -> &'static str {
        match font {
            b"F0" => "Courier",
            _ => "Helvetica",
        }
    }

    fn encoder() -> font_encode::Encoder {
        font_encode::Encoder::build(encoding_tables::Encoding::WinAnsi, &[])
    }
}

impl TextServices for CorpusFonts {
    fn decode_one(&self, _font: &[u8], bytes: &[u8], at: usize) -> Option<(String, usize)> {
        let code = *bytes.get(at)?;
        let name = encoding_tables::byte_to_glyph_name(encoding_tables::Encoding::WinAnsi, code);
        let points = agl::lookup(name);
        let text: String = points.iter().filter_map(|p| char::from_u32(*p)).collect();
        Some((text, 1))
    }

    fn encode(&self, _font: &[u8], text: &str) -> Option<Vec<u8>> {
        Self::encoder().encode(text)
    }

    fn advance(&self, font: &[u8], size: f64, text: &str) -> Option<f64> {
        let base = Self::base(font);
        let codes = Self::encoder().encode(text)?;
        let mut total = 0u32;
        for code in codes {
            total += u32::from(standard14_metrics::width(base, code)?);
        }
        Some(f64::from(total) * size / 1000.0)
    }
}

struct Case {
    label: String,
    search: String,
    replace: String,
    restyle: Restyle,
    expect: bool,
    input: String,
    output: String,
}

fn corpus_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("SPECDEV_CORPUS_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("content_text_replace")
}

fn parse_case(label: &str, text: &str) -> Case {
    let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
    let i = lines.iter().position(|l| *l == "--- input ---").expect("input marker");
    let j = lines.iter().position(|l| *l == "--- output ---").expect("output marker");

    let mut head = std::collections::HashMap::new();
    for line in &lines[..i] {
        let (k, v) = line.split_once(':').unwrap_or_else(|| panic!("{label}: bad header {line:?}"));
        head.insert(k.trim().to_string(), v.trim().to_string());
    }
    let field = |k: &str| head.get(k).cloned().unwrap_or_default();

    // `restyle` is '-' for none, else "<font|-> <size|->".
    let mut restyle = Restyle::default();
    let raw = field("restyle");
    if raw != "-" {
        let mut parts = raw.split_whitespace();
        if let Some(f) = parts.next() {
            if f != "-" {
                // The corpus names the base font; the stream names the
                // resource, and the only restyle target it uses is F0.
                restyle.font = Some(b"F0".to_vec());
                assert_eq!(f, "Courier", "{label}: unexpected restyle font {f}");
            }
        }
        if let Some(s) = parts.next() {
            if s != "-" {
                restyle.size = Some(s.parse().expect("restyle size"));
            }
        }
    }

    Case {
        label: label.to_string(),
        search: field("search"),
        replace: field("replace"),
        restyle,
        expect: field("expect") == "true",
        input: lines[i + 1..j].join("\n"),
        output: lines[j + 1..].join("\n"),
    }
}

fn cases() -> Vec<Case> {
    let dir = corpus_dir();
    let mut out = Vec::new();
    for entry in fs::read_dir(&dir).unwrap_or_else(|e| panic!("corpus at {dir:?}: {e}")) {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("case") {
            continue;
        }
        let label = path.file_stem().unwrap().to_string_lossy().to_string();
        let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{label}: {e}"));
        out.push(parse_case(&label, &text));
    }
    out.sort_by(|a, b| a.label.cmp(&b.label));
    assert!(out.len() >= 23, "the corpus shrank to {} cases", out.len());
    out
}

#[test]
fn every_case_produces_exactly_the_pinned_stream() {
    let services = CorpusFonts;
    let mut ran = 0usize;
    for case in cases() {
        let got = replace_first(
            case.input.as_bytes(),
            &case.search,
            &case.replace,
            &case.restyle,
            &services,
        );

        if !case.expect {
            // Either no match, or a refusal the font forced. Both must
            // leave the stream exactly as it was — the case's output is
            // its input, so a mutation on the way to a refusal shows up
            // here rather than passing as "returned false".
            match got {
                Ok(None) => {}
                Err(_) => {}
                Ok(Some(bytes)) => panic!(
                    "{}: expected no replacement, got\n  {}",
                    case.label,
                    String::from_utf8_lossy(&bytes)
                ),
            }
            assert_eq!(
                case.input, case.output,
                "{}: an expect-false case must pin its input as its output",
                case.label
            );
            ran += 1;
            continue;
        }

        let bytes = got
            .unwrap_or_else(|e| panic!("{}: {e}", case.label))
            .unwrap_or_else(|| panic!("{}: expected a replacement, got none", case.label));
        let produced = String::from_utf8_lossy(&bytes);
        assert_eq!(
            produced, case.output,
            "{}: stream differs\n  produced: {}\n  pinned:   {}",
            case.label, produced, case.output
        );
        ran += 1;
    }
    assert!(ran >= 23, "only {ran} case(s) ran");
}

/// The corpus must keep covering what the anchor's fixture_format
/// requires, so a future trim is caught here rather than silently.
#[test]
fn the_corpus_still_covers_what_the_anchor_requires() {
    let labels: Vec<String> = cases().into_iter().map(|c| c.label).collect();
    for required in [
        "inside_one_tj",
        "across_two_tj",
        "across_tj_array",
        "across_kerned_tj_array",
        "across_horizontal_td",
        "across_tm_same_line",
        "broken_by_vertical_td",
        "shorter_with_tail",
        "longer_with_tail",
        "at_end_of_text_object",
        "three_following_runs",
        "tail_behind_horizontal_td",
        "tail_behind_vertical_td",
        "first_occurrence_only",
        "case_sensitive",
        "empty_replacement",
        "empty_search",
        "second_text_object_untouched",
        "restyled_with_tail",
        "resized_with_tail",
        "unencodable_replacement",
        "suffix_in_same_operand",
        "match_spans_with_prefix_and_suffix",
    ] {
        assert!(labels.iter().any(|l| l == required), "the corpus lost {required}");
    }
}

/// The declared divergence of trap 4, asserted directly rather than
/// left to the byte comparison: the trailing anchor must be measured in
/// the state the replacement is DRAWN in, not the pre-call state the
/// canonical uses. One number tells the two apart.
#[test]
fn the_trailing_anchor_is_measured_in_the_state_the_run_is_drawn_in() {
    let services = CorpusFonts;
    let input = "BT /F1 12 Tf 20 100 Td (Hello) Tj ( tail) Tj ET";

    for (label, restyle, want, canonical) in [
        (
            "Courier 20",
            Restyle { font: Some(b"F0".to_vec()), size: Some(20.0) },
            "44",
            "31.328",
        ),
        ("Helvetica 24", Restyle { font: None, size: Some(24.0) }, "42.656", "31.328"),
    ] {
        let bytes = replace_first(input.as_bytes(), "Hello", "Hi", &restyle, &services)
            .expect("reads")
            .expect("replaces");
        let got = String::from_utf8_lossy(&bytes);
        assert!(
            got.contains(&format!("1 0 0 1 {want} 100 Tm")),
            "{label}: expected the tail anchored at {want}, got\n  {got}"
        );
        assert!(
            !got.contains(&format!("1 0 0 1 {canonical} 100 Tm")),
            "{label}: {canonical} is the canonical's figure, measured in the \
             pre-call state — reproducing it draws the tail under the run\n  {got}"
        );
    }
}

/// INDEPENDENT OF THE BYTE COMPARISON, and the reason it exists: the
/// corpus and the primitive were written by the same hand from the same
/// anchor, so a shared misreading of the STRUCTURE — which operator
/// disappears, where the `Tf` goes, how the operand collapses — would
/// pass the byte check without either side noticing.
///
/// The eight position figures are protected by the generator's
/// cross-check against the canonical. This protects the rest, by
/// asserting a property neither file states: the text the output DRAWS
/// must be the text the input drew with the replacement applied. It
/// decodes the produced stream's show operators from scratch and
/// ignores the layout entirely.
#[test]
fn the_output_draws_the_expected_text_whatever_its_layout() {
    let services = CorpusFonts;
    let mut checked = 0usize;
    for case in cases() {
        if !case.expect {
            continue;
        }
        let bytes = replace_first(
            case.input.as_bytes(),
            &case.search,
            &case.replace,
            &case.restyle,
            &services,
        )
        .unwrap_or_else(|e| panic!("{}: {e}", case.label))
        .unwrap_or_else(|| panic!("{}: no replacement", case.label));

        let before = shown_text_of(&case.input, &services);
        let after = shown_text_of(&String::from_utf8_lossy(&bytes), &services);

        // What the replacement should have done to the drawn text,
        // derived here rather than taken from the fixture.
        let want = if case.search.is_empty() {
            // An empty search swallows the whole run, so only the first
            // run's text is replaced wholesale.
            case.replace.clone()
        } else {
            before.replacen(&case.search, &case.replace, 1)
        };

        assert_eq!(
            after, want,
            "{}: the output draws {after:?}, expected {want:?} (input drew {before:?})",
            case.label
        );
        checked += 1;
    }
    assert!(checked >= 19, "only {checked} replacing case(s) checked");
}

/// Every character every show operator in `stream` draws, concatenated.
/// A second, deliberately naive reader: it finds string operands by
/// lexing and decodes them, with no notion of runs, lines or layout.
fn shown_text_of(stream: &str, services: &CorpusFonts) -> String {
    let tokens = lexer::lex(stream.as_bytes());
    let mut out = String::new();
    let mut pending: Vec<Vec<u8>> = Vec::new();
    for token in &tokens {
        match token.kind {
            lexer::TokenKind::StringLiteral | lexer::TokenKind::StringHex => {
                pending.push(decoded_operand(token));
            }
            lexer::TokenKind::Keyword => {
                let shows = matches!(token.bytes, b"Tj" | b"TJ" | b"'" | b"\"");
                if shows {
                    for raw in &pending {
                        let mut at = 0;
                        while at < raw.len() {
                            let Some((chunk, used)) = services.decode_one(b"F1", raw, at) else {
                                break;
                            };
                            out.push_str(&chunk);
                            at += used.max(1);
                        }
                    }
                }
                pending.clear();
            }
            _ => {}
        }
    }
    out
}

fn decoded_operand(token: &lexer::Token<'_>) -> Vec<u8> {
    let bytes = token.bytes;
    if token.kind == lexer::TokenKind::StringHex {
        let hex: Vec<u8> = bytes.iter().copied().filter(|b| b.is_ascii_hexdigit()).collect();
        return hex
            .chunks(2)
            .map(|p| {
                let hi = (p[0] as char).to_digit(16).unwrap_or(0) as u8;
                let lo = p.get(1).map(|c| (*c as char).to_digit(16).unwrap_or(0) as u8).unwrap_or(0);
                hi << 4 | lo
            })
            .collect();
    }
    let inner = bytes.strip_prefix(b"(").and_then(|b| b.strip_suffix(b")")).unwrap_or(bytes);
    let mut out = Vec::new();
    let mut i = 0;
    while i < inner.len() {
        if inner[i] == b'\\' && i + 1 < inner.len() {
            i += 1;
            out.push(match inner[i] {
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                other => other,
            });
        } else {
            out.push(inner[i]);
        }
        i += 1;
    }
    out
}
