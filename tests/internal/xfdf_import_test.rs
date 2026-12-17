// Hand-authored gate driver — two_oracle_agreement gate.
// Primitive: xfdf_import
// Freeze gate: for each `tests/fixtures/xfdf_import/*.xfdf`, asserts
// the reader produces exactly the records pinned in the sidecar, or
// refuses the document when the sidecar says `!refused`.
//
// The corpus was authored by two oracles agreeing at authoring time —
// lxml for structure and the canonical implementation's own import for
// behaviour — so a sidecar is the agreed answer and this driver reads
// nothing else. Neither oracle runs here.
//
// Mounts the primitive directly with `#[path]`, as code128 does: the
// reader is pure, bytes in and records out, and touches no PDF
// structure, so there is nothing to compose. That is also why the
// primitive's own `subtype_of`/`element_name` inverse check lives in
// `xfdf::tests` instead of here — under the mount there is no sibling
// `xfdf` module to reach.
//
// NINE OF THE TWENTY-ONE CASES ARE THE `xfdf` EXPORT CORPUS FED BACK
// IN, which makes this a round trip across two anchors; the other
// twelve are hand-written. Three cases carry a
// DECLARED DIVERGENCE, named in the sidecar's commentary: a prefixed
// namespace reads as nothing, a literal tab in an attribute survives,
// and our own fileattachment output is one the canonical refuses.

#[path = "../../src/internal/xfdf_import.rs"]
mod xfdf_import;

use std::fs;
use std::path::PathBuf;
use xfdf_import::Record;

fn corpus_dir() -> PathBuf {
    if let Ok(env_dir) = std::env::var("SPECDEV_CORPUS_DIR") {
        if !env_dir.is_empty() {
            return PathBuf::from(env_dir);
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("xfdf_import")
}

/// A value's own tab, newline or backslash, as the sidecar writes them.
fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out
}

/// One record as the sidecar states it: attributes sorted and prefixed
/// `a:`, then child-derived fields sorted and prefixed `c:`.
///
/// CHILDREN ARE SORTED BY FIELD NAME, NOT LEFT IN DOCUMENT ORDER. They
/// are named fields of the record and not an ordered list — a
/// `<contents>` before or after a `<defaultstyle>` is the same
/// annotation, and `Record` keeps no document order between two
/// different children. Pinning that order would make the gate assert
/// something the model does not represent, and would fail a document
/// that happens to write them the other way round. Several `<gesture>`
/// elements share the one field name `c:points`, so the sort is stable
/// and keeps THEIR order, which does matter — they are the strokes of
/// one ink annotation.
fn line_for(record: &Record) -> String {
    let mut fields = vec![record.element.clone(), record.page_index.to_string()];

    let mut attributes = record.attributes.clone();
    attributes.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, value) in &attributes {
        fields.push(format!("a:{name}={}", escape(value)));
    }

    let mut children: Vec<(&str, String)> = Vec::new();
    if let Some(text) = &record.contents {
        children.push(("c:contents", escape(text)));
    }
    if let Some(text) = &record.rich_text {
        children.push(("c:contents-richtext", escape(text)));
    }
    for points in &record.point_lists {
        let joined = points
            .iter()
            .map(|(x, y)| format!("{},{}", trim_number(*x), trim_number(*y)))
            .collect::<Vec<_>>()
            .join(";");
        children.push(("c:points", joined));
    }
    if let Some(text) = &record.default_style {
        children.push(("c:defaultstyle", escape(text)));
    }
    if let Some(text) = &record.default_appearance {
        children.push(("c:defaultappearance", escape(text)));
    }
    if let Some(attrs) = &record.popup {
        let mut sorted = attrs.clone();
        sorted.sort_by(|a, b| a.0.cmp(&b.0));
        children.push((
            "c:popup",
            sorted
                .iter()
                .map(|(k, v)| format!("{k}={}", escape(v)))
                .collect::<Vec<_>>()
                .join(","),
        ));
    }
    children.sort_by_key(|(name, _)| *name);
    for (name, value) in children {
        fields.push(format!("{name}={value}"));
    }
    fields.join("\t")
}

/// Coordinates print as the corpus writes them — integral values with
/// no trailing `.0`.
fn trim_number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

/// The sidecar's data lines, commentary dropped.
fn expected_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|line| !line.starts_with('#') && !line.trim().is_empty()).collect()
}

struct Case {
    label: String,
    input: Vec<u8>,
    expected: String,
}

fn cases() -> Vec<Case> {
    let dir = corpus_dir();
    let mut out = Vec::new();
    let entries = fs::read_dir(&dir).unwrap_or_else(|e| panic!("corpus at {dir:?}: {e}"));
    for entry in entries {
        let path = entry.expect("readable entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("xfdf") {
            continue;
        }
        let label = path.file_stem().unwrap().to_string_lossy().to_string();
        let sidecar = path.with_extension("canonical");
        out.push(Case {
            input: fs::read(&path).unwrap_or_else(|e| panic!("{label}: {e}")),
            expected: fs::read_to_string(&sidecar)
                .unwrap_or_else(|e| panic!("{label} has no sidecar: {e}")),
            label,
        });
    }
    out.sort_by(|a, b| a.label.cmp(&b.label));
    assert!(out.len() >= 20, "corpus shrank to {} cases", out.len());
    out
}

#[test]
fn every_fixture_reads_exactly_as_the_corpus_pins_it() {
    let mut checked = 0usize;
    for case in cases() {
        let want = expected_lines(&case.expected);

        if want == ["!refused"] {
            let got = xfdf_import::parse(&case.input);
            assert!(got.is_err(), "{}: must be refused, read {:?}", case.label, got.map(|r| r.len()));
            checked += 1;
            continue;
        }

        let records = xfdf_import::parse(&case.input)
            .unwrap_or_else(|e| panic!("{}: must read, but {e}", case.label));
        let got: Vec<String> = records.iter().map(line_for).collect();

        assert_eq!(
            got.len(),
            want.len(),
            "{}: read {} record(s), corpus pins {}",
            case.label,
            got.len(),
            want.len()
        );
        for (index, (mine, theirs)) in got.iter().zip(want.iter()).enumerate() {
            assert_eq!(
                mine, theirs,
                "{}: record {index} differs\n  read:   {mine}\n  corpus: {theirs}",
                case.label
            );
        }
        checked += 1;
    }
    assert!(checked >= 20, "only {checked} case(s) ran");
}

/// The three divergences are DECLARED in the corpus, so the driver can
/// assert they are still there rather than trusting the commentary.
#[test]
fn the_declared_divergences_are_still_the_measured_behaviour() {
    let by_label: std::collections::HashMap<String, Case> =
        cases().into_iter().map(|c| (c.label.clone(), c)).collect();

    let prefixed = &by_label["prefixed_namespace"];
    assert!(
        xfdf_import::parse(&prefixed.input).expect("reads").is_empty(),
        "a namespace prefix must read as nothing — a namespace-aware reader fails here"
    );

    let tabbed = &by_label["literal_tab"];
    let records = xfdf_import::parse(&tabbed.input).expect("reads");
    let title = records[0].attributes.iter().find(|(k, _)| k == "title").expect("title");
    assert!(
        title.1.contains('\t'),
        "the literal tab must survive — XML 1.0 3.3.3 would fold it, the canonical does not"
    );

    // Our own fileattachment output carries no <data>, which the
    // canonical refuses outright. This reader accepts it, symmetric
    // with the writer's v1 scope, and the whole document reads.
    let all = &by_label["exported_all_elements"];
    let records = xfdf_import::parse(&all.input).expect("reads");
    assert_eq!(records.len(), 16, "all sixteen elements read");
    assert!(
        records.iter().any(|r| r.element == "fileattachment"),
        "a fileattachment with no <data> must still read"
    );
}

/// The corpus must keep covering what the anchor's fixture_format
/// requires, so a future trim is caught here and not silently.
#[test]
fn the_corpus_still_covers_what_the_anchor_requires() {
    let labels: Vec<String> = cases().into_iter().map(|c| c.label).collect();
    for required in [
        "no_namespace",
        "wrong_namespace",
        "prefixed_namespace",
        "no_annots_wrapper",
        "no_declaration",
        "unknown_element",
        "references",
        "literal_tab",
        "colour_components",
        "malformed",
        "ignored_head",
        "empty_annots",
    ] {
        assert!(labels.iter().any(|l| l == required), "the corpus lost {required}");
    }
    let exported = labels.iter().filter(|l| l.starts_with("exported_")).count();
    assert_eq!(exported, 9, "the cross-anchor round trip has {exported} case(s), not 9");
    assert_eq!(labels.len() - exported, 12, "the hand-written case count changed");

    // Every one of the sixteen elements must appear somewhere.
    let mut seen = std::collections::BTreeSet::new();
    for case in cases() {
        if let Ok(records) = xfdf_import::parse(&case.input) {
            for record in records {
                seen.insert(record.element);
            }
        }
    }
    assert_eq!(seen.len(), 16, "the corpus covers {} element(s), not 16: {seen:?}", seen.len());
}
