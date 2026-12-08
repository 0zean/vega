//! Developer tasks for the workspace.
//!
//! - `cargo xtask verify [--full]` runs the gate described in `docs/PLAN.md`.
//! - `cargo xtask unit <ID>` runs only the checks of one plan unit, e.g. `M0-08`.
//! - `cargo xtask check-deps` checks that dependencies point inward.
//! - `cargo xtask goldens [--check]` regenerates, or checks, the files under `fixtures/`.
//! - `cargo xtask bindings [--check]` regenerates, or checks, the TypeScript
//!   bindings and IPC payload fixtures generated from the desktop shell.
//! - `cargo xtask icons [--check]` makes, or checks, every icon file from the
//!   one source image.
//! - `cargo xtask package` builds this platform's installer. It is not part
//!   of the gate.

mod deps;
mod goldens;
mod icons;
mod package;

use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};

const USAGE: &str = "usage: cargo xtask verify [--full] | unit <ID, e.g. M0-08> | check-deps | goldens [--check] | bindings [--check] | icons [--check] | package";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["verify"] => verify(false),
        ["verify", "--full"] => verify(true),
        ["unit", id] => unit(id),
        ["check-deps"] => check_deps(),
        ["goldens"] => goldens::run(false),
        ["goldens", "--check"] => goldens::run(true),
        ["bindings"] => bindings(false),
        ["bindings", "--check"] => bindings(true),
        ["icons"] => icons::run(false),
        ["icons", "--check"] => icons::run(true),
        ["package"] => package::run(),
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("xtask: {message}");
            ExitCode::FAILURE
        }
    }
}

/// The workspace root: the parent of this crate's manifest directory.
fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives one level below the workspace root")
        .to_path_buf()
}

fn cargo() -> Command {
    let mut command = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    command.current_dir(workspace_root());
    command
}

/// What a step of the gate does.
enum Action {
    Cargo(&'static [&'static str]),
    CheckDeps,
    Bindings,
    /// An npm script in the UI package.
    Npm(&'static str),
}

/// One named step of the gate.
struct Step {
    name: &'static str,
    action: Action,
}

/// Steps of `verify`, in order. Later plan units append to this list.
const VERIFY_STEPS: &[Step] = &[
    Step {
        name: "format",
        action: Action::Cargo(&["fmt", "--all", "--", "--check"]),
    },
    Step {
        name: "clippy",
        action: Action::Cargo(&[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ]),
    },
    Step {
        name: "test",
        action: Action::Cargo(&["test", "--workspace", "--no-fail-fast"]),
    },
    Step {
        name: "check-deps",
        action: Action::CheckDeps,
    },
    Step {
        name: "bindings",
        action: Action::Bindings,
    },
    Step {
        name: "desktop-build",
        action: Action::Cargo(&["build", "-p", "vega-desktop"]),
    },
    Step {
        name: "ui-typecheck",
        action: Action::Npm("typecheck"),
    },
    Step {
        name: "ui-test",
        action: Action::Npm("test"),
    },
];

/// The UI package, relative to the workspace root.
const UI_DIR: &str = "apps/desktop/ui";

/// `npm`, which is a batch file on Windows.
fn npm() -> Command {
    let mut command = Command::new(if cfg!(windows) { "npm.cmd" } else { "npm" });
    command.current_dir(workspace_root().join(UI_DIR));
    // Vitest writes no new snapshots under CI, so a missing one fails.
    command.env("CI", "true");
    command
}

/// Installs the UI's locked dependencies if they are not there yet.
fn ensure_ui_dependencies() -> Result<(), String> {
    if workspace_root().join(UI_DIR).join("node_modules").is_dir() {
        return Ok(());
    }
    eprintln!("xtask: installing UI dependencies (npm ci)");
    let status = npm()
        .arg("ci")
        .status()
        .map_err(|e| format!("could not run npm: {e}"))?;
    if !status.success() {
        return Err("npm ci failed".to_string());
    }
    Ok(())
}

/// Clippy over `vega-py` with its `python` feature, the PyO3 module that
/// the workspace build leaves out so plain `verify` needs no Python.
fn python_lint() -> Result<(), String> {
    let status = cargo()
        .args([
            "clippy",
            "-p",
            "vega-py",
            "--features",
            "python",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ])
        .status()
        .map_err(|e| format!("could not run cargo clippy for vega-py: {e}"))?;
    if !status.success() {
        return Err("verify failed at step `python`".to_string());
    }
    Ok(())
}

/// Checks that only mean something in a release build: ignored tests named
/// `…_budget_…` (speed budgets) or `…_release_…` (release-only behaviour),
/// run in release mode.
fn release_checks() -> Result<(), String> {
    let status = cargo()
        .args([
            "test",
            "--release",
            "--workspace",
            "--",
            "--ignored",
            "_budget_",
            "_release_",
        ])
        .status()
        .map_err(|e| format!("could not run the release checks: {e}"))?;
    if !status.success() {
        return Err("a release check failed (speed budget or release-only behaviour)".to_string());
    }
    Ok(())
}

/// Runs the desktop shell's code generator.
fn bindings(check: bool) -> Result<(), String> {
    let mut command = cargo();
    command.args([
        "run",
        "--quiet",
        "-p",
        "vega-desktop",
        "--bin",
        "vega-codegen",
    ]);
    if check {
        command.args(["--", "--check"]);
    }
    let status = command
        .status()
        .map_err(|e| format!("could not run the code generator: {e}"))?;
    if !status.success() {
        return Err(if check {
            "generated bindings or payload fixtures are out of date".to_string()
        } else {
            "the code generator failed".to_string()
        });
    }
    Ok(())
}

fn verify(full: bool) -> Result<(), String> {
    for step in VERIFY_STEPS {
        eprintln!("xtask: verify › {}", step.name);
        match step.action {
            Action::Cargo(args) => {
                let status = cargo()
                    .args(args)
                    .status()
                    .map_err(|e| format!("could not run cargo for step `{}`: {e}", step.name))?;
                if !status.success() {
                    return Err(format!("verify failed at step `{}`", step.name));
                }
            }
            Action::CheckDeps => check_deps()?,
            Action::Bindings => bindings(true)?,
            Action::Npm(script) => {
                ensure_ui_dependencies()?;
                let status = npm()
                    .args(["run", script])
                    .status()
                    .map_err(|e| format!("could not run npm for step `{}`: {e}", step.name))?;
                if !status.success() {
                    return Err(format!("verify failed at step `{}`", step.name));
                }
            }
        }
    }
    if full {
        eprintln!("xtask: verify › goldens");
        goldens::run(true)?;
        eprintln!("xtask: verify › python (vega-py's Python module, linted)");
        python_lint()?;
        eprintln!("xtask: verify › release (budgets and release-only checks)");
        release_checks()?;
    }
    eprintln!("xtask: verify passed");
    Ok(())
}

/// Raw output of `cargo metadata` for the workspace's own crates.
fn workspace_metadata() -> Result<String, String> {
    let output = cargo()
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("could not run cargo metadata: {e}"))?;
    if !output.status.success() {
        return Err("cargo metadata failed".to_string());
    }
    String::from_utf8(output.stdout).map_err(|e| format!("cargo metadata is not UTF-8: {e}"))
}

fn check_deps() -> Result<(), String> {
    let packages = deps::parse_metadata(&workspace_metadata()?)?;
    let found = deps::violations(&packages);
    if found.is_empty() {
        eprintln!(
            "xtask: check-deps: {} crates, dependencies point inward",
            packages.len()
        );
        return Ok(());
    }
    for violation in &found {
        eprintln!("xtask: check-deps: {violation}");
    }
    Err(format!("check-deps found {} violation(s)", found.len()))
}

fn unit(id: &str) -> Result<(), String> {
    let filter = unit_filter(id)?;
    let output = cargo()
        .args(["test", "--workspace", "--no-fail-fast", "--", &filter])
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("could not run cargo test: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    print!("{stdout}");

    let mut counts = count_tests(&stdout);
    let ui = ui_unit(id)?;
    counts.passed += ui.passed;
    counts.failed += ui.failed;
    if counts.passed + counts.failed == 0 {
        return Err(format!("no checks found for {id}"));
    }
    if !output.status.success() || counts.failed > 0 {
        return Err(format!(
            "{id}: {} passed, {} failed",
            counts.passed, counts.failed
        ));
    }
    eprintln!("xtask: {id}: {} checks passed", counts.passed);
    Ok(())
}

/// Runs the Vitest tests whose names contain the unit ID, e.g. `M0-15 …`.
fn ui_unit(id: &str) -> Result<TestCounts, String> {
    ensure_ui_dependencies()?;
    let report = workspace_root()
        .join("target")
        .join("xtask-vitest-unit.json");
    let _ = std::fs::remove_file(&report);
    let status = npm()
        .args(["exec", "--", "vitest", "run", "-t"])
        .arg(format!("{id} "))
        .arg("--reporter=json")
        .arg(format!("--outputFile={}", report.display()))
        .stdout(Stdio::null())
        .status()
        .map_err(|e| format!("could not run vitest: {e}"))?;
    let text = std::fs::read_to_string(&report)
        .map_err(|e| format!("vitest wrote no report ({status}): {e}"))?;
    let json: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("vitest report is not JSON: {e}"))?;
    let number = |key: &str| json[key].as_u64().unwrap_or(0) as u32;
    let counts = TestCounts {
        passed: number("numPassedTests"),
        failed: number("numFailedTests"),
    };
    if counts.passed + counts.failed > 0 {
        eprintln!(
            "xtask: {id}: vitest {} passed, {} failed",
            counts.passed, counts.failed
        );
    }
    Ok(counts)
}

/// Turns a plan unit ID such as `M0-08` or `M10-01` into the test-name
/// prefix `m0_08_` or `m10_01_`: a milestone of one or two digits with no
/// leading zero, then a two-digit unit.
fn unit_filter(id: &str) -> Result<String, String> {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    id.strip_prefix('M')
        .and_then(|rest| rest.split_once('-'))
        .filter(|(milestone, unit)| {
            digits(milestone)
                && digits(unit)
                && unit.len() == 2
                && (milestone.len() == 1 || (milestone.len() == 2 && !milestone.starts_with('0')))
        })
        .map(|(milestone, unit)| format!("m{milestone}_{unit}_"))
        .ok_or_else(|| format!("`{id}` is not a unit ID; expected the form M0-08"))
}

#[derive(Debug, Default, PartialEq, Eq)]
struct TestCounts {
    passed: u32,
    failed: u32,
}

/// Sums the `test result:` lines that `cargo test` prints, one per test binary.
fn count_tests(cargo_stdout: &str) -> TestCounts {
    let mut counts = TestCounts::default();
    for line in cargo_stdout.lines() {
        let Some(summary) = line.trim().strip_prefix("test result:") else {
            continue;
        };
        for part in summary.split(';') {
            let mut words = part.split_whitespace().rev();
            let (Some(label), Some(number)) = (words.next(), words.next()) else {
                continue;
            };
            let Ok(n) = number.parse::<u32>() else {
                continue;
            };
            match label {
                "passed" => counts.passed += n,
                "failed" => counts.failed += n,
                _ => {}
            }
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git_ignores(path: &str) -> bool {
        Command::new("git")
            .args(["check-ignore", "--quiet", path])
            .current_dir(workspace_root())
            .status()
            .expect("git is on PATH")
            .success()
    }

    #[test]
    fn m0_01_env_file_is_gitignored() {
        assert!(git_ignores(".env"));
    }

    #[test]
    fn m0_01_build_outputs_and_databases_are_gitignored() {
        assert!(git_ignores("target/debug/x"));
        assert!(git_ignores("apps/desktop/ui/node_modules/x"));
        assert!(git_ignores("vega.sqlite"));
        assert!(!git_ignores("docs/PLAN.md"));
    }

    #[test]
    fn m0_01_unit_id_becomes_test_name_prefix() {
        assert_eq!(unit_filter("M0-01").unwrap(), "m0_01_");
        assert_eq!(unit_filter("M9-99").unwrap(), "m9_99_");
        // Milestones from M10 on have two digits.
        assert_eq!(unit_filter("M10-01").unwrap(), "m10_01_");
        assert_eq!(unit_filter("M11-09").unwrap(), "m11_09_");
    }

    #[test]
    fn m0_01_malformed_unit_ids_are_rejected() {
        for bad in [
            "", "M0-8", "m0-08", "M0_08", "M010-01", "M100-01", "M-01", "M1-001", "M1-0a", "verify",
        ] {
            assert!(unit_filter(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn m0_01_counts_are_summed_across_test_binaries() {
        let out = "\
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 5 filtered out; finished in 0.00s

running 3 tests
test result: FAILED. 1 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
";
        assert_eq!(
            count_tests(out),
            TestCounts {
                passed: 3,
                failed: 2
            }
        );
    }

    #[test]
    fn m0_01_no_matching_tests_counts_as_zero() {
        let out = "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 0.00s\n";
        assert_eq!(count_tests(out), TestCounts::default());
    }

    // M12-01 check 6
    #[test]
    fn m12_01_6_packaging_is_not_part_of_the_gate() {
        // The gate's steps are the ones they were, in the same order.
        let names: Vec<&str> = VERIFY_STEPS.iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            [
                "format",
                "clippy",
                "test",
                "check-deps",
                "bindings",
                "desktop-build",
                "ui-typecheck",
                "ui-test",
            ]
        );
        // None of them builds a release, runs the bundler or makes icons:
        // the only build is the debug one that was always there.
        for step in VERIFY_STEPS {
            match &step.action {
                Action::Cargo(args) => {
                    assert!(!args.contains(&"--release"), "{}", step.name);
                    assert!(!args.contains(&"xtask"), "{}", step.name);
                    if args.contains(&"build") {
                        assert_eq!(*args, ["build", "-p", "vega-desktop"]);
                    }
                }
                Action::Npm(script) => {
                    assert!(matches!(*script, "typecheck" | "test"), "{script}");
                }
                Action::CheckDeps | Action::Bindings => {}
            }
        }
        // And the installer is asked for by its own command only.
        assert!(USAGE.contains("| package"));
        assert_eq!(
            package::build_args(package::installer_for("windows").unwrap())[3],
            "build"
        );
    }

    #[test]
    fn m0_01_verify_runs_its_steps_in_the_documented_order() {
        let names: Vec<&str> = VERIFY_STEPS.iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            [
                "format",
                "clippy",
                "test",
                "check-deps",
                "bindings",
                "desktop-build",
                "ui-typecheck",
                "ui-test",
            ]
        );
    }
}
