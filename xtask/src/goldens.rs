//! Fixture and golden generation (plan unit M0-07).
//!
//! `cargo xtask goldens` rewrites the generated files under `fixtures/`.
//! `cargo xtask goldens --check` regenerates into a scratch directory and
//! fails if any byte differs from what is committed.
//!
//! The files are generated, and checked, on Windows only. They are
//! floating-point output, and another platform's maths library (`exp`,
//! `log`) gives different last bits, which a minimiser's argmin or a
//! finite difference magnifies past any useful tolerance. Whether the
//! committed files are current is a property of the commit, which the
//! Windows check settles; other platforms test against those files.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

use crate::workspace_root;

const GENERATOR: &str = "tools/goldens/generate.py";

/// Whether this platform checks the committed files against the generator.
pub const CHECKED_HERE: bool = cfg!(windows);

/// The real executable of the first Python 3 interpreter on PATH, found
/// once per process.
///
/// What is on PATH may be a version-manager shim (pyenv-win's is a batch
/// file that consults `cscript` on every call); under parallel tests a shim
/// can fail intermittently, so it is consulted once and the interpreter it
/// points to is run directly after that.
fn python() -> Result<&'static Path, String> {
    static PYTHON: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    PYTHON
        .get_or_init(|| {
            ["python", "python3"]
                .into_iter()
                .find_map(|name| {
                    let output = Command::new(name)
                        .args(["-I", "-c", "import sys; print(sys.executable)"])
                        .stderr(Stdio::null())
                        .output()
                        .ok()?;
                    let path = PathBuf::from(String::from_utf8(output.stdout).ok()?.trim());
                    (output.status.success() && path.is_file()).then_some(path)
                })
                .ok_or_else(|| {
                    "no `python` or `python3` on PATH; the golden generator needs one".into()
                })
        })
        .as_ref()
        .map(PathBuf::as_path)
        .map_err(Clone::clone)
}

/// Runs the generator into `out` and returns the files it wrote, relative to
/// `out`, with forward slashes.
///
/// One run at a time per process: on the development machine, copies of
/// the interpreter running at once crash (access violations, impossible
/// `TypeError`s) while sequential runs never do, so the goldens tests,
/// which would otherwise run the generator in parallel, wait their turn.
pub fn generate(out: &Path) -> Result<Vec<String>, String> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    // A run that panicked holds nothing that needs repair.
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
    let output = Command::new(python()?)
        // -I: isolated mode, so nothing in the environment or the current
        // directory can change what the script imports.
        .arg("-I")
        .arg(workspace_root().join(GENERATOR))
        .arg("--out")
        .arg(out)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("could not run the golden generator: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "the golden generator failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stdout).trim()
        ));
    }
    let listing = String::from_utf8(output.stdout)
        .map_err(|e| format!("generator output is not UTF-8: {e}"))?;
    Ok(listing
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}

/// Describes each of `files` that is missing from, or differs between,
/// `committed` and `fresh`. Empty means byte-identical.
pub fn differences(
    committed: &Path,
    fresh: &Path,
    files: &[String],
) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    for relative in files {
        let expected = fs::read(fresh.join(relative))
            .map_err(|e| format!("generator did not produce {relative}: {e}"))?;
        match fs::read(committed.join(relative)) {
            Err(_) => found.push(format!("{relative} is missing")),
            Ok(actual) if actual != expected => {
                let at = actual
                    .iter()
                    .zip(&expected)
                    .position(|(a, b)| a != b)
                    .unwrap_or(actual.len().min(expected.len()));
                found.push(format!(
                    "{relative} differs from the generator at byte {at}"
                ));
            }
            Ok(_) => {}
        }
    }
    Ok(found)
}

/// A scratch directory that is removed when dropped.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new(tag: &str) -> Result<Self, String> {
        let path = std::env::temp_dir().join(format!("vega-goldens-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path)
            .map_err(|e| format!("could not create {}: {e}", path.display()))?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn fixtures_dir() -> PathBuf {
    workspace_root().join("fixtures")
}

pub fn run(check: bool) -> Result<(), String> {
    if !check {
        let files = generate(&fixtures_dir())?;
        eprintln!(
            "xtask: goldens: wrote {} files under fixtures/",
            files.len()
        );
        return Ok(());
    }
    if !CHECKED_HERE {
        eprintln!("xtask: goldens: check skipped; goldens are generated and checked on Windows");
        return Ok(());
    }
    let scratch = Scratch::new("check")?;
    let files = generate(scratch.path())?;
    let found = differences(&fixtures_dir(), scratch.path(), &files)?;
    if found.is_empty() {
        eprintln!("xtask: goldens: {} files match the generator", files.len());
        return Ok(());
    }
    for difference in &found {
        eprintln!("xtask: goldens: {difference}");
    }
    Err(format!(
        "goldens are out of date ({} file(s)); run `cargo xtask goldens` and review the diff",
        found.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANCHORS: &str = "goldens/anchors.json";

    #[test]
    fn m0_07_generator_is_byte_stable_across_runs() {
        let first = Scratch::new("stable-a").unwrap();
        let second = Scratch::new("stable-b").unwrap();
        let files = generate(first.path()).unwrap();
        assert_eq!(generate(second.path()).unwrap(), files);
        assert_eq!(
            files,
            [
                "chains/test_synthetic.json",
                "chains/uvxy_synthetic.json",
                ANCHORS,
                "goldens/essvi_noisy.json",
                "goldens/etp_synthetic.json",
                "goldens/slope_synthetic.json"
            ]
        );
        assert_eq!(
            differences(first.path(), second.path(), &files).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    #[cfg_attr(
        not(windows),
        ignore = "goldens are generated and checked on Windows; see the module docs"
    )]
    fn m0_07_committed_files_match_the_generator() {
        let fresh = Scratch::new("committed").unwrap();
        let files = generate(fresh.path()).unwrap();
        assert_eq!(
            differences(&fixtures_dir(), fresh.path(), &files).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn m0_07_one_altered_digit_is_detected() {
        let fresh = Scratch::new("altered-a").unwrap();
        let copy = Scratch::new("altered-b").unwrap();
        let files = generate(fresh.path()).unwrap();
        generate(copy.path()).unwrap();

        let path = copy.path().join(ANCHORS);
        let text = fs::read_to_string(&path).unwrap();
        // F4's net debit, about 113.853768501257, with its last digit
        // changed. Found by key: off Windows the digits can differ.
        let key = "\"net_debit\": ";
        let start = text.find(key).expect("F4's net debit") + key.len();
        let end = start + text[start..].find([',', '\n']).unwrap();
        let debit = &text[start..end];
        assert!(debit.starts_with("113.8537685"), "{debit}");
        let last = debit.chars().last().unwrap().to_digit(10).unwrap();
        let altered = format!("{}{}", &debit[..debit.len() - 1], (last + 1) % 10);
        fs::write(
            &path,
            format!("{}{altered}{}", &text[..start], &text[end..]),
        )
        .unwrap();

        let found = differences(copy.path(), fresh.path(), &files).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with(ANCHORS), "{found:?}");
        assert!(found[0].contains("differs"));
    }

    #[test]
    fn m0_07_a_missing_file_is_detected() {
        let fresh = Scratch::new("missing-a").unwrap();
        let copy = Scratch::new("missing-b").unwrap();
        let files = generate(fresh.path()).unwrap();
        generate(copy.path()).unwrap();
        fs::remove_file(copy.path().join(ANCHORS)).unwrap();

        let found = differences(copy.path(), fresh.path(), &files).unwrap();
        assert_eq!(found, [format!("{ANCHORS} is missing")]);
    }

    #[test]
    fn m0_07_generated_files_use_lf_line_endings() {
        let fresh = Scratch::new("lf").unwrap();
        for relative in generate(fresh.path()).unwrap() {
            let bytes = fs::read(fresh.path().join(&relative)).unwrap();
            assert!(
                !bytes.contains(&b'\r'),
                "{relative} contains a carriage return"
            );
            assert_eq!(bytes.last(), Some(&b'\n'), "{relative} ends with a newline");
        }
    }
}
