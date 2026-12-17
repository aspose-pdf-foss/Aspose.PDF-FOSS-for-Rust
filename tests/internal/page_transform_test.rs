// Hand-authored gate driver — parse_serialize_roundtrip gate.
// Primitive: page_transform
// Freeze gate: for each `tests/fixtures/page_transform/*.case`, asserts
// the composed content stream, the Form XObject's /BBox and the page's
// dictionary entries are exactly what the case pins.
//
// The corpus was authored in closed form from the anchor and
// cross-checked against the nineteen results measured from the
// canonical implementation before a single fixture was written. The
// canonical does not run here.
//
// The content stream is compared BYTE FOR BYTE. It is generated rather
// than spliced, so there is no original formatting to preserve — but
// pinning the bytes pins the number formatting with them, and
// `1.0 0.0 0.0 1.0 30.0 40.0` draws the same page as `1 0 0 1 30 40`
// while being a different file.
//
// Mounts the primitive alone: `page_transform` has `depends_on: []`
// and imports nothing from the crate.

#[path = "../../src/internal/page_transform.rs"]
mod page_transform;

use page_transform::{apply, Horizontal, Settings, TransValue, Vertical};
use std::fs;
use std::path::PathBuf;

struct Case {
    label: String,
    page_box: [f64; 4],
    settings: Settings,
    content: String,
    bbox: String,
    entries: Vec<String>,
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
        .join("page_transform")
}

fn numbers(text: &str) -> Vec<f64> {
    text.split_whitespace().filter_map(|t| t.parse().ok()).collect()
}

fn parse_case(label: &str, text: &str) -> Case {
    let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
    let find = |marker: &str| {
        lines
            .iter()
            .position(|l| *l == marker)
            .unwrap_or_else(|| panic!("{label}: no {marker}"))
    };
    let i = find("--- content ---");
    let j = find("--- bbox ---");
    let k = find("--- entries ---");

    let mut head = std::collections::HashMap::new();
    for line in &lines[..i] {
        let (key, value) =
            line.split_once(':').unwrap_or_else(|| panic!("{label}: bad header {line:?}"));
        head.insert(key.trim().to_string(), value.trim().to_string());
    }
    let field = |key: &str| {
        head.get(key).cloned().unwrap_or_else(|| panic!("{label}: missing {key}"))
    };
    let optional_int = |key: &str| -> Option<i32> {
        let raw = field(key);
        if raw == "-" {
            None
        } else {
            Some(raw.parse().unwrap_or_else(|_| panic!("{label}: {key} = {raw:?}")))
        }
    };

    let box_values = numbers(&field("box"));
    assert_eq!(box_values.len(), 4, "{label}: box needs four numbers");
    let move_values = numbers(&field("move"));
    assert_eq!(move_values.len(), 2, "{label}: move needs two numbers");

    let page_size = {
        let raw = field("page_size");
        if raw == "-" {
            None
        } else {
            let v = numbers(&raw);
            assert_eq!(v.len(), 2, "{label}: page_size needs two numbers");
            Some((v[0], v[1]))
        }
    };

    let horizontal = match field("horizontal").as_str() {
        "left" => Horizontal::Left,
        "centre" => Horizontal::Centre,
        "right" => Horizontal::Right,
        other => panic!("{label}: horizontal = {other:?}"),
    };
    let vertical = match field("vertical").as_str() {
        "bottom" => Vertical::Bottom,
        "centre" => Vertical::Centre,
        "top" => Vertical::Top,
        other => panic!("{label}: vertical = {other:?}"),
    };

    Case {
        label: label.to_string(),
        page_box: [box_values[0], box_values[1], box_values[2], box_values[3]],
        settings: Settings {
            move_by: (move_values[0], move_values[1]),
            zoom: field("zoom").parse().unwrap_or_else(|_| panic!("{label}: zoom")),
            rotation: field("rotation").parse().unwrap_or_else(|_| panic!("{label}: rotation")),
            page_size,
            horizontal,
            vertical,
            display_duration: optional_int("display_duration"),
            transition_type: optional_int("transition_type"),
            transition_duration: optional_int("transition_duration"),
        },
        content: lines[i + 1..j].join("\n"),
        bbox: lines[j + 1..k].join("\n"),
        entries: lines[k + 1..]
            .iter()
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.to_string())
            .collect(),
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
    assert!(out.len() >= 27, "the corpus shrank to {} cases", out.len());
    out
}

/// The entries section as the primitive's output spells them.
fn entries_of(applied: &page_transform::Applied) -> Vec<String> {
    let num = page_transform::number;
    let mut out = vec![format!(
        "MediaBox: {} {} {} {}",
        num(applied.media_box[0]),
        num(applied.media_box[1]),
        num(applied.media_box[2]),
        num(applied.media_box[3])
    )];
    if let Some(entries) = &applied.transition {
        let rendered: Vec<String> = entries
            .iter()
            .map(|(key, value)| match value {
                TransValue::Name(n) => format!("/{key} /{n}"),
                TransValue::Int(i) => format!("/{key} {i}"),
            })
            .collect();
        out.push(format!("Trans: << {} >>", rendered.join(" ")));
    }
    if let Some(duration) = applied.duration {
        out.push(format!("Dur: {duration}"));
    }
    out
}

#[test]
fn every_case_composes_exactly_what_the_corpus_pins() {
    let mut ran = 0usize;
    for case in cases() {
        let applied = apply(case.page_box, &case.settings, "Fm0")
            .unwrap_or_else(|e| panic!("{}: {e}", case.label));

        assert_eq!(
            String::from_utf8_lossy(&applied.content),
            case.content,
            "{}: content stream",
            case.label
        );

        let num = page_transform::number;
        let bbox = format!(
            "{} {} {} {}",
            num(applied.bbox[0]),
            num(applied.bbox[1]),
            num(applied.bbox[2]),
            num(applied.bbox[3])
        );
        assert_eq!(bbox, case.bbox, "{}: bbox", case.label);
        assert_eq!(entries_of(&applied), case.entries, "{}: entries", case.label);
        ran += 1;
    }
    assert!(ran >= 27, "only {ran} case(s) ran");
}

/// The corpus must keep covering what the anchor's fixture_format
/// requires, so a future trim is caught here and not silently.
#[test]
fn the_corpus_still_covers_what_the_anchor_requires() {
    let labels: Vec<String> = cases().into_iter().map(|c| c.label).collect();
    for required in [
        "nothing_staged",
        "move_positive",
        "move_negative",
        "zoom_above_one",
        "zoom_below_one",
        "rotate_90",
        "rotate_180",
        "rotate_270",
        "rotate_negative_90",
        "page_size_alone",
        "page_size_h_left",
        "page_size_h_centre",
        "page_size_h_right",
        "page_size_v_bottom",
        "page_size_v_centre",
        "page_size_v_top",
        "zoom_with_centre",
        "zoom_with_page_size",
        "rotate_with_zoom",
        "rotate_with_move",
        "rotate_with_alignment",
        "transition_split",
        "transition_with_duration",
        "transition_dissolve",
        "transition_unknown",
        "display_duration",
        "zoom_with_move",
    ] {
        assert!(labels.iter().any(|l| l == required), "the corpus lost {required}");
    }
}

/// The three cases whose figures tell one composition order from
/// another, asserted directly so a reader does not have to infer which
/// of the twenty-six carry the weight.
#[test]
fn the_order_telling_figures_are_what_the_canonical_produced() {
    let page_box = [0.0, 0.0, 300.0, 200.0];
    let a4 = Some((595.0, 842.0));

    // Aligning before scaling would give 0, not 75.
    let scaled = apply(
        page_box,
        &Settings { zoom: 0.5, horizontal: Horizontal::Centre, ..Settings::default() },
        "Fm0",
    )
    .expect("composes");
    assert_eq!(String::from_utf8_lossy(&scaled.content), "q 0.5 0 0 0.5 75 0 cm /Fm0 Do Q");

    // Scaling only a, b, c, d would leave the translation at 300.
    let rotated = apply(
        page_box,
        &Settings { rotation: 90, zoom: 2.0, ..Settings::default() },
        "Fm0",
    )
    .expect("composes");
    assert_eq!(String::from_utf8_lossy(&rotated.content), "q 0 -2 2 0 0 600 cm /Fm0 Do Q");

    // A staged page size wins over the rotation's box swap.
    let sized = apply(
        page_box,
        &Settings {
            rotation: 90,
            page_size: a4,
            horizontal: Horizontal::Centre,
            ..Settings::default()
        },
        "Fm0",
    )
    .expect("composes");
    assert_eq!(String::from_utf8_lossy(&sized.content), "q 0 -1 1 0 197.5 300 cm /Fm0 Do Q");
    assert_eq!(sized.media_box, [0.0, 0.0, 595.0, 842.0], "the box is NOT swapped");
}
