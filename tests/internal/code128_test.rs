// Hand-authored gate driver — two_oracle_agreement gate.
// Primitive: code128
// Freeze gate: for each `tests/fixtures/code128/*.case`, asserts the
// encoder reproduces the pinned symbol values and element widths
// exactly, or refuses the input when the case says it must.
//
// The corpus was authored by two oracles agreeing at authoring time —
// the canonical implementation's drawn output and a closed-form
// encoder computed from the anchor — so a .case file is the agreed
// answer and this driver reads nothing else. Neither oracle runs here.
//
// Unlike the xfdf and bookmark_export drivers this one mounts the
// primitive directly with `#[path]`, the way the other foundation
// drivers do: the encoder is pure (a string in, module widths out) and
// touches no PDF structure, so there is nothing to compose.
//
// Expected output is PINNED, not merely constrained, and that matters
// here: using one subset threshold instead of two yields a valid,
// scannable, correctly decoding barcode that satisfies every
// structural invariant while differing from the canonical element for
// element. The invariants are a second layer that says WHICH rule
// broke; the pinned list is the test.

#[path = "../../src/internal/code128_data.rs"]
mod code128_data;

#[path = "../../src/internal/code128.rs"]
mod code128;

use std::fs;
use std::path::PathBuf;

fn corpus_dir() -> PathBuf {
    if let Ok(env_dir) = std::env::var("SPECDEV_CORPUS_DIR") {
        if !env_dir.is_empty() {
            return PathBuf::from(env_dir);
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("code128")
}

/// One `.case` file: comment lines dropped, the rest `key value`.
struct Case {
    name: String,
    data: String,
    expected_symbols: Option<Vec<u8>>,
    expected_elements: Option<Vec<u8>>,
    expects_error: bool,
}

fn parse_case(path: &PathBuf) -> Case {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let mut data_hex = String::new();
    let mut symbols = None;
    let mut elements = None;
    let mut expects_error = false;
    for line in text.lines() {
        let line = line.trim_end();
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let (key, rest) = line.split_once(' ').unwrap_or((line, ""));
        match key {
            "op" => assert_eq!(rest.trim(), "encode", "{}", path.display()),
            "data_hex" => data_hex = rest.trim().to_string(),
            "expected_symbols" => {
                symbols = Some(rest.split_whitespace().map(|t| t.parse().unwrap()).collect())
            }
            "expected_elements" => {
                elements = Some(rest.split_whitespace().map(|t| t.parse().unwrap()).collect())
            }
            "expected_error" => {
                assert_eq!(rest.trim(), "unsupported_character", "{}", path.display());
                expects_error = true;
            }
            other => panic!("{}: unknown key {other:?}", path.display()),
        }
    }
    let bytes: Vec<u8> = (0..data_hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&data_hex[i..i + 2], 16).expect("hex"))
        .collect();
    Case {
        name: path.file_stem().unwrap().to_string_lossy().into_owned(),
        data: String::from_utf8(bytes).expect("case data is UTF-8"),
        expected_symbols: symbols,
        expected_elements: elements,
        expects_error,
    }
}

fn cases() -> Vec<Case> {
    let dir = corpus_dir();
    assert!(
        dir.is_dir(),
        "corpus dir not found: {} (set SPECDEV_CORPUS_DIR or vendor tests/fixtures/code128/)",
        dir.display()
    );
    let mut paths: Vec<PathBuf> = fs::read_dir(&dir)
        .expect("read corpus dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "case"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "corpus is empty: {}", dir.display());
    paths.iter().map(parse_case).collect()
}

#[test]
fn every_case_reproduces_its_pinned_symbols_and_elements() {
    let all = cases();
    let mut encoded = 0;
    let mut refused = 0;
    for case in &all {
        if case.expects_error {
            let got = code128::encode(&case.data);
            assert!(
                got.is_err(),
                "{}: expected a refusal for {:?}, got {} elements",
                case.name,
                case.data,
                got.map(|v| v.len()).unwrap_or(0)
            );
            refused += 1;
            continue;
        }
        let values = code128::symbol_values(&case.data)
            .unwrap_or_else(|e| panic!("{}: {e}", case.name));
        let elements =
            code128::encode(&case.data).unwrap_or_else(|e| panic!("{}: {e}", case.name));

        // Symbol values first: they say whether the subset choice or
        // the checksum is wrong, which the element list cannot.
        assert_eq!(
            values,
            *case.expected_symbols.as_ref().unwrap(),
            "{}: symbol values for {:?}",
            case.name,
            case.data
        );
        assert_eq!(
            elements,
            *case.expected_elements.as_ref().unwrap(),
            "{}: element widths for {:?}",
            case.name,
            case.data
        );
        encoded += 1;
    }
    assert!(encoded >= 15, "corpus shrank: only {encoded} encoding cases");
    assert!(refused >= 2, "corpus lost its refusal cases: only {refused}");
}

#[test]
fn every_case_satisfies_the_structural_invariants() {
    for case in &cases() {
        if case.expects_error {
            continue;
        }
        let values = code128::symbol_values(&case.data).expect("encodes");
        let elements = code128::encode(&case.data).expect("encodes");
        let n = values.len() - 2;
        assert_eq!(elements.len(), 6 * n + 19, "{}: element count", case.name);
        assert_eq!(
            elements.iter().map(|e| *e as usize).sum::<usize>(),
            11 * n + 35,
            "{}: module sum",
            case.name
        );
        for (index, group) in elements[..elements.len() - 7].chunks(6).enumerate() {
            assert_eq!(
                group.iter().map(|e| *e as usize).sum::<usize>(),
                11,
                "{}: symbol {index} does not sum to eleven modules",
                case.name
            );
        }
        assert_eq!(
            &elements[elements.len() - 7..],
            &[2, 3, 3, 1, 1, 1, 2],
            "{}: the last seven elements must be the stop character",
            case.name
        );
        assert!(
            elements.iter().all(|e| (1..=4).contains(e)),
            "{}: every element is one to four modules",
            case.name
        );
    }
}

/// The corpus is meant to exercise every row of the table, because a
/// data table's rows are in-scope items and "present in the anchor" is
/// not "regressed by a fixture". This is the assertion that keeps it
/// that way as cases come and go.
#[test]
fn the_corpus_exercises_every_symbol_value() {
    let mut seen = [false; 106];
    for case in &cases() {
        if case.expects_error {
            continue;
        }
        for value in code128::symbol_values(&case.data).expect("encodes") {
            seen[value as usize] = true;
        }
    }
    let missing: Vec<usize> = (0..=102).filter(|v| !seen[*v]).collect();
    assert!(missing.is_empty(), "symbol values never exercised: {missing:?}");
    assert!(seen[104] && seen[105], "both start characters must be exercised");
}
