//! Runs every example program the way `examples/README.md` tells a reader
//! to, and checks what it wrote.
//!
//! The README's run block is the script: each `cargo run --example NAME --
//! ARGS` line is executed in order (a later line may read what an earlier
//! one wrote), with `$SAMPLES` pointing at `examples/pdfs`, `/tmp/` at a
//! fresh directory, and the placeholder certificate `my.p12 my_password` at
//! a test PFX. So a README command that no longer works fails here, and an
//! example the README never runs fails here too.
//!
//! The binaries are the ones `cargo test` builds beside the test binaries
//! (examples are built, not run, by default). Running this test alone
//! with `--test examples_run_test` does not build them: build them with
//! `cargo build --examples` first, or the test says so. A binary older
//! than its source is refused for the same reason — it would test the
//! previous version.

use std::path::{Path, PathBuf};
use std::process::Command;

use aspose_pdf_foss::PdfFileInfo;

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The directory cargo put the example binaries in —
/// `<target>/<profile>/examples` — found by walking up from this test
/// binary to the first directory whose `examples/` holds `probe`. The
/// test binary sits at `<target>/<profile>/deps/<name>` in cargo's
/// classic layout and deeper, under `<profile>/build/<package>/<hash>/`,
/// in the newer one; the examples stay where they were in both.
fn examples_bin_dir(probe: &str) -> PathBuf {
    let exe = std::env::current_exe().expect("test binary path");
    let binary = format!("{probe}{}", std::env::consts::EXE_SUFFIX);
    exe.ancestors()
        .skip(1)
        .map(|dir| dir.join("examples"))
        .find(|dir| dir.join(&binary).is_file())
        .unwrap_or_else(|| exe.parent().and_then(Path::parent).expect("target profile dir").join("examples"))
}

/// The README's `cargo run --example` commands in order, as
/// `(example, arguments)`, with `\` continuations joined and
/// double-quoted words unquoted.
fn readme_commands(readme: &str) -> Vec<(String, Vec<String>)> {
    let mut joined: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    for line in readme.lines() {
        let line = line.trim();
        let current = match pending.take() {
            Some(prefix) => format!("{prefix} {line}"),
            None if line.starts_with("cargo run --example ") => line.to_string(),
            None => continue,
        };
        match current.strip_suffix('\\') {
            Some(head) => pending = Some(head.trim_end().to_string()),
            None => joined.push(current),
        }
    }
    joined
        .iter()
        .map(|command| {
            let words: Vec<String> = command.split_whitespace().map(|w| w.trim_matches('"').to_string()).collect();
            // cargo run --example NAME [-- ARGS...]
            let name = words[3].clone();
            let args = match words.iter().position(|w| w == "--") {
                Some(at) => words[at + 1..].to_vec(),
                None => Vec::new(),
            };
            (name, args)
        })
        .collect()
}

/// Rewrite one README argument for this run.
fn argument(word: &str, scratch: &Path) -> String {
    let samples = manifest_dir().join("examples/pdfs");
    match word {
        "my.p12" => manifest_dir().join("tests/fixtures/pkcs12/chain_leaf_first.p12").to_string_lossy().into_owned(),
        "my_password" => "pass123".to_string(),
        _ => {
            if let Some(rest) = word.strip_prefix("$SAMPLES/") {
                samples.join(rest).to_string_lossy().into_owned()
            } else if let Some(rest) = word.strip_prefix("/tmp/") {
                scratch.join(rest).to_string_lossy().into_owned()
            } else {
                word.to_string()
            }
        }
    }
}

fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn every_example_runs_as_its_readme_says() {
    let readme = std::fs::read_to_string(manifest_dir().join("examples/README.md")).unwrap();
    let commands = readme_commands(&readme);
    assert!(!commands.is_empty(), "no run commands found in examples/README.md");

    // Every example is run by at least one README command.
    let mut sources: Vec<String> = std::fs::read_dir(manifest_dir().join("examples"))
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".rs")).map(str::to_string))
        .collect();
    sources.sort();
    for name in &sources {
        assert!(commands.iter().any(|(n, _)| n == name), "examples/{name}.rs is not run by examples/README.md");
    }

    let bin_dir = examples_bin_dir(&commands[0].0);
    let scratch = std::env::temp_dir().join(format!("aspose_rust_examples_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();

    for (name, words) in &commands {
        assert!(sources.contains(name), "examples/README.md runs {name}, which is not an example");
        let binary = bin_dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        assert!(
            binary.is_file(),
            "{} is not built — `cargo test` builds the examples; with a target filter, run `cargo build --examples` first",
            binary.display()
        );
        let source = manifest_dir().join(format!("examples/{name}.rs"));
        let built = std::fs::metadata(&binary).and_then(|m| m.modified()).unwrap();
        let edited = std::fs::metadata(&source).and_then(|m| m.modified()).unwrap();
        assert!(built >= edited, "{} is older than its source — rebuild with `cargo build --examples`", binary.display());

        let args: Vec<String> = words.iter().map(|w| argument(w, &scratch)).collect();
        let output = Command::new(&binary).args(&args).current_dir(&scratch).output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "{name} {words:?} exited with {}\n--- stdout\n{stdout}\n--- stderr\n{stderr}",
            output.status
        );
        assert!(!stdout.contains("unexpected"), "{name} {words:?} reported something unexpected:\n{stdout}");
    }

    // What the examples wrote: every PDF opens (or is known to be an
    // encrypted PDF), every image is non-empty.
    let mut written = Vec::new();
    files_under(&scratch, &mut written);
    assert!(!written.is_empty(), "the examples wrote nothing");
    for file in &written {
        match file.extension().and_then(|e| e.to_str()) {
            Some("pdf") => {
                let info = PdfFileInfo::with_file(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
                assert!(info.is_pdf_file() || info.is_encrypted(), "{} does not open", file.display());
            }
            Some("png" | "tiff") => {
                assert!(std::fs::metadata(file).unwrap().len() > 0, "{} is empty", file.display());
            }
            _ => {}
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
}
