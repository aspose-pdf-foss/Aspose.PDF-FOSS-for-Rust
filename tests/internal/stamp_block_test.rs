// Hand-authored gate driver — parse_serialize_roundtrip gate.
// Primitive: stamp_block
// Freeze gate: for each `tests/fixtures/stamp_block/*.case`, asserts
// the rewritten content stream is exactly what the case pins, and that
// the stamp enumeration before and after is too — half this
// primitive's rules are about what COUNTS as a stamp rather than about
// bytes.
//
// The block forms were measured from the canonical implementation and
// reproduced by the corpus generator, which refuses to write when they
// do not match; the canonical does not run here.
//
// Mounts the primitive and the lexer it splices over.

#[path = "../../src/internal/lexer.rs"]
mod lexer;
#[path = "../../src/internal/stamp_block.rs"]
mod stamp_block;

use stamp_block::{blocks, move_to, rewrite, Block, Op};
use std::fs;
use std::path::PathBuf;

struct Case {
    label: String,
    op: String,
    target: String,
    ids: Vec<(Vec<u8>, i32)>,
    input: String,
    output: String,
    before: Vec<String>,
    after: Vec<String>,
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
        .join("stamp_block")
}

fn parse_case(label: &str, text: &str) -> Case {
    let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
    let at = |marker: &str| {
        lines
            .iter()
            .position(|l| *l == marker)
            .unwrap_or_else(|| panic!("{label}: no {marker}"))
    };
    let i = at("--- input ---");
    let j = at("--- output ---");
    let k = at("--- stamps before ---");
    let m = at("--- stamps after ---");

    let mut head = std::collections::HashMap::new();
    for line in &lines[..i] {
        let (key, value) =
            line.split_once(':').unwrap_or_else(|| panic!("{label}: bad header {line:?}"));
        head.insert(key.trim().to_string(), value.trim().to_string());
    }
    let field = |k: &str| head.get(k).cloned().unwrap_or_else(|| panic!("{label}: no {k}"));

    // `forms: Fm0=101 Fm1=202` → the identifier map.
    let ids: Vec<(Vec<u8>, i32)> = field("forms")
        .split_whitespace()
        .filter_map(|pair| {
            let (name, id) = pair.split_once('=')?;
            Some((name.as_bytes().to_vec(), id.parse().ok()?))
        })
        .collect();

    Case {
        label: label.to_string(),
        op: field("op"),
        target: field("target"),
        ids,
        input: lines[i + 1..j].join("\n"),
        output: lines[j + 1..k].join("\n"),
        before: lines[k + 1..m].iter().map(|l| l.to_string()).collect(),
        after: lines[m + 1..].iter().filter(|l| !l.trim().is_empty()).map(|l| l.to_string()).collect(),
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
    assert!(out.len() >= 14, "the corpus shrank to {} cases", out.len());
    out
}

/// The enumeration as the corpus spells it:
/// `<index> <id> <visible|hidden> <form> <x>,<y>`.
fn enumeration(found: &[Block]) -> Vec<String> {
    found
        .iter()
        .map(|b| {
            format!(
                "{} {} {} {} {},{}",
                b.index,
                b.id,
                if b.visible { "visible" } else { "hidden" },
                String::from_utf8_lossy(&b.form),
                stamp_block::number(b.origin.0),
                stamp_block::number(b.origin.1),
            )
        })
        .collect()
}

/// The blocks a case's `target` names, resolved against the
/// enumeration BEFORE anything is applied — the anchor's index-array
/// rule.
fn targets(case: &Case, found: &[Block]) -> Vec<Block> {
    let rest = case.target.trim();
    if rest == "-" {
        return Vec::new();
    }
    if let Some(ids) = rest.strip_prefix("id ") {
        let wanted: Vec<i32> = ids.split(',').filter_map(|t| t.trim().parse().ok()).collect();
        return found.iter().filter(|b| wanted.contains(&b.id)).cloned().collect();
    }
    if let Some(indices) = rest.strip_prefix("index ") {
        let wanted: Vec<usize> =
            indices.split(',').filter_map(|t| t.trim().parse().ok()).collect();
        return found.iter().filter(|b| wanted.contains(&b.index)).cloned().collect();
    }
    panic!("{}: cannot read target {rest:?}", case.label);
}

fn apply_case(case: &Case) -> (Vec<String>, String, Vec<String>) {
    let found = blocks(case.input.as_bytes(), &case.ids);
    let before = enumeration(&found);
    let chosen = targets(case, &found);

    let produced = match case.op.as_str() {
        "none" => case.input.clone().into_bytes(),
        "delete" => rewrite(case.input.as_bytes(), &chosen, Op::Delete),
        "hide" => rewrite(case.input.as_bytes(), &chosen, Op::Hide),
        "show" => rewrite(case.input.as_bytes(), &chosen, Op::Show),
        "hide+show" => {
            let hidden = rewrite(case.input.as_bytes(), &chosen, Op::Hide);
            // The second step must re-enumerate: hiding moved bytes.
            let again = blocks(&hidden, &case.ids);
            let chosen_again: Vec<Block> =
                again.iter().filter(|b| chosen.iter().any(|c| c.id == b.id)).cloned().collect();
            rewrite(&hidden, &chosen_again, Op::Show)
        }
        other if other.starts_with("move ") => {
            let parts: Vec<f64> =
                other[5..].split_whitespace().filter_map(|t| t.parse().ok()).collect();
            assert_eq!(parts.len(), 2, "{}: move needs two numbers", case.label);
            match chosen.first() {
                Some(block) => move_to(case.input.as_bytes(), block, parts[0], parts[1]),
                None => case.input.clone().into_bytes(),
            }
        }
        other => panic!("{}: unknown op {other:?}", case.label),
    };

    let produced = String::from_utf8_lossy(&produced).into_owned();
    let after = enumeration(&blocks(produced.as_bytes(), &case.ids));
    (before, produced, after)
}

#[test]
fn every_case_rewrites_and_enumerates_exactly_as_the_corpus_pins() {
    let mut ran = 0usize;
    for case in cases() {
        let (before, produced, after) = apply_case(&case);
        assert_eq!(before, case.before, "{}: enumeration BEFORE", case.label);
        assert_eq!(produced, case.output, "{}: content stream", case.label);
        assert_eq!(after, case.after, "{}: enumeration AFTER", case.label);
        ran += 1;
    }
    assert!(ran >= 14, "only {ran} case(s) ran");
}

#[test]
fn the_corpus_still_covers_what_the_anchor_requires() {
    let labels: Vec<String> = cases().into_iter().map(|c| c.label).collect();
    for required in [
        "delete_single",
        "hide_single",
        "show_hidden",
        "hide_then_show",
        "move_single",
        "move_rotated",
        "three_delete_middle",
        "delete_non_adjacent",
        "enumerate_emptied",
        "enumerate_hidden",
        "missing_id",
        "index_out_of_range",
        "hide_missing_id",
        "other_artifact_untouched",
    ] {
        assert!(labels.iter().any(|l| l == required), "the corpus lost {required}");
    }
}

/// The three rules a reader is most likely to get wrong, asserted
/// directly rather than left to be inferred from fourteen cases.
#[test]
fn the_rules_that_separate_a_right_reader_from_a_plausible_one() {
    let ids: Vec<(Vec<u8>, i32)> = vec![
        (b"Fm0".to_vec(), 101),
        (b"Fm1".to_vec(), 202),
        (b"Fm2".to_vec(), 303),
    ];

    // An emptied block is not a stamp; a hidden one is.
    let mixed = "/Artifact <<>> BDC q /GS0 gs 1 0 0 1 20 150 cm /Fm0 Do Q EMC\n\
                 /Artifact <<>> BDC q /GS0 gs 1 0 0 1 20 100 cm Q EMC\n\
                 /Artifact <<>> BDC q /GS0 gs 1 0 0 1 20 50 cm \
                 /HiddenStamp << /Name /Fm2 >> BDC EMC";
    let found = blocks(mixed.as_bytes(), &ids);
    assert_eq!(found.len(), 2, "the emptied block is not counted: {found:?}");
    assert_eq!((found[0].id, found[0].visible), (101, true));
    assert_eq!((found[1].id, found[1].visible), (303, false), "hidden still counts");
    assert_eq!(found[1].index, 1, "and the indices close up around the emptied one");

    // An artifact that draws no form is not a stamp block.
    let pagination = "/Artifact << /Subtype /Pagination >> BDC \
                      BT /F1 9 Tf 10 10 Td (p 1) Tj ET EMC";
    assert!(blocks(pagination.as_bytes(), &ids).is_empty(), "a page number is not a stamp");

    // A form the caller does not know is not a stamp either.
    let unknown = "/Artifact <<>> BDC q 1 0 0 1 0 0 cm /Fm9 Do Q EMC";
    assert!(blocks(unknown.as_bytes(), &ids).is_empty(), "an unmapped form is not a stamp");

    // A move rewrites the translation and nothing else.
    let rotated = "/Artifact <<>> BDC q /GS0 gs 0.866 0.5 -0.5 0.866 65.5 120 cm /Fm0 Do Q EMC";
    let found = blocks(rotated.as_bytes(), &ids);
    let moved = String::from_utf8_lossy(&move_to(rotated.as_bytes(), &found[0], 200.0, 40.0))
        .into_owned();
    assert!(moved.contains("0.866 0.5 -0.5 0.866 200 40 cm"), "only the translation: {moved}");
}
