//! Plan unit M6-07: Python bindings. Check numbers refer to docs/PLAN.md.
//!
//! The Rust side of the boundary runs in every `verify`. The two checks
//! themselves need Python and maturin, so they are release checks, run by
//! `verify --full` (ignored tests named `…_release_…`): they build the
//! wheel with maturin into `target/m6_07/`, install it into a fresh virtual
//! environment there, and run `tests/python/test_m6_07.py` in it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use serde_json::{Value, json};
use vega_testkit::fixtures::{anchors, fixtures_dir};

/// F1 as `vega.F1` writes it.
fn f1() -> Value {
    let leg = |strike: &str, right: &str, quantity: i32| json!({"expiry": "2026-12-18", "strike": strike, "right": right, "quantity": quantity});
    json!({
        "underlying": "TEST",
        "as_of": "2026-11-18T21:00:00Z",
        "spot": "100",
        "legs": [leg("90", "put", 1), leg("95", "put", -1), leg("105", "call", -1), leg("110", "call", 1)],
        "entry_cost": "-150",
        "vol": 0.2,
        "rate": 0.0,
        "carry_yield": 0.0,
    })
}

fn analysis_of(request: &Value) -> Value {
    serde_json::from_str(&_vega::analyze_json(&request.to_string()).unwrap()).unwrap()
}

/// Within 1e-12, relative above 1.
fn assert_close(ours: f64, golden: f64, name: &str) {
    assert!(
        (ours - golden).abs() <= 1e-12 * golden.abs().max(1.0),
        "{name}: {ours} against {golden}"
    );
}

#[test]
fn m6_07_the_engine_behind_the_bindings_gives_f1s_goldens() {
    let a = anchors();
    let result = analysis_of(&f1());
    assert_eq!(result["max_profit"]["bounded"]["amount"], "150");
    assert_eq!(result["max_loss"]["bounded"]["amount"], "-350");
    assert_eq!(result["breakevens"], json!(["93.50", "106.50"]));
    let table = [
        ("pop", "f1.pop_l0"),
        ("pnl_at_spot", "f1.pnl_today_at_spot"),
        ("greeks.delta_shares", "f1.greeks.delta_shares"),
        (
            "greeks.gamma_shares_per_dollar",
            "f1.greeks.gamma_shares_per_dollar",
        ),
        ("greeks.vega_per_point", "f1.greeks.vega_dollars_per_point"),
        ("greeks.theta_per_day", "f1.greeks.theta_dollars_per_day"),
        ("percentiles.low", "f1.percentile_15_87"),
        ("percentiles.median", "f1.percentile_50"),
        ("percentiles.high", "f1.percentile_84_13"),
    ];
    for (field, golden) in table {
        let ours = field
            .split('.')
            .fold(&result, |v, key| &v[key])
            .as_f64()
            .unwrap();
        assert_close(ours, a.number(golden), field);
    }
    // L1 needs quotes and L2 history, which the request does not carry.
    assert_eq!(result["comparison"][1]["pop"]["unavailable"], "no_surface");

    // A request that is not one is refused with a reason, not a panic.
    let mut bad = f1();
    bad["legs"][0]["quantity"] = json!(0);
    assert!(_vega::analyze_json(&bad.to_string()).is_err());
    assert!(_vega::analyze_json("{}").unwrap_err().contains("malformed"));
}

// --- Release checks: Python and maturin --------------------------------------

fn work() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/m6_07")
}

/// The interpreter to build and test with: `VEGA_PYTHON` if set, else the
/// real executable behind `python` as the shell resolves it. On Windows that
/// means asking `cmd`, which honours a version manager's `.bat` shim (pyenv-win)
/// where a direct lookup of `python.exe` would find the Microsoft Store's
/// stub instead.
fn python() -> PathBuf {
    static PYTHON: OnceLock<PathBuf> = OnceLock::new();
    PYTHON
        .get_or_init(|| {
            if let Some(path) = std::env::var_os("VEGA_PYTHON") {
                return PathBuf::from(path);
            }
            let probe = "import sys; print(sys.executable)";
            let mut candidates: Vec<Command> = Vec::new();
            if cfg!(windows) {
                let mut shell = Command::new("cmd");
                shell.args(["/C", "python", "-I", "-c", probe]);
                candidates.push(shell);
            }
            for name in ["python", "python3"] {
                let mut direct = Command::new(name);
                direct.args(["-I", "-c", probe]);
                candidates.push(direct);
            }
            candidates
                .into_iter()
                .find_map(|mut command| {
                    let output = command.stderr(Stdio::null()).output().ok()?;
                    let path = PathBuf::from(String::from_utf8(output.stdout).ok()?.trim());
                    (output.status.success() && path.is_file()).then_some(path)
                })
                .expect("a Python 3 on PATH, or VEGA_PYTHON")
        })
        .clone()
}

fn run(command: &mut Command) -> String {
    let output = command.output().expect("the command starts");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{command:?} failed:\n{text}");
    text
}

/// The wheel, built once per run by maturin, in its own target directory
/// so it never waits on the workspace's.
fn wheel() -> &'static Path {
    static WHEEL: OnceLock<PathBuf> = OnceLock::new();
    WHEEL.get_or_init(|| {
        let out = work().join("wheels");
        let _ = std::fs::remove_dir_all(&out);
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        run(Command::new(python())
            .args(["-m", "maturin", "build", "--release", "--manifest-path"])
            .arg(&manifest)
            .arg("--out")
            .arg(&out)
            .arg("--target-dir")
            .arg(work().join("cargo"))
            .arg("--interpreter")
            .arg(python()));
        let wheels: Vec<PathBuf> = std::fs::read_dir(&out)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "whl"))
            .collect();
        assert_eq!(wheels.len(), 1, "{wheels:?}");
        wheels[0].clone()
    })
}

// Check 2

#[test]
#[ignore = "release check: needs Python and maturin; run by `cargo xtask verify --full`"]
fn m6_07_release_the_wheel_builds_on_windows() {
    let wheel = wheel();
    let name = wheel.file_name().unwrap().to_string_lossy().to_string();
    let version = env!("CARGO_PKG_VERSION");
    assert!(
        name.starts_with(&format!("vega-{version}-cp310-abi3-")),
        "{name}"
    );
    if cfg!(windows) {
        assert!(name.ends_with("-win_amd64.whl"), "{name}");
    }
    let listing = run(Command::new(python())
        .arg("-I")
        .arg("-c")
        .arg("import sys, zipfile; print('\\n'.join(zipfile.ZipFile(sys.argv[1]).namelist()))")
        .arg(wheel));
    let files: Vec<&str> = listing.lines().collect();
    assert!(files.contains(&"vega/__init__.py"), "{files:?}");
    let native = if cfg!(windows) {
        "vega/_vega.pyd"
    } else {
        "vega/_vega.abi3.so"
    };
    assert!(files.contains(&native), "{files:?}");
}

// Check 1

#[test]
#[ignore = "release check: needs Python and maturin; run by `cargo xtask verify --full`"]
fn m6_07_release_analyze_f1_from_python_equals_the_rust_goldens() {
    let wheel = wheel();
    let venv = work().join("venv");
    run(Command::new(python())
        .args(["-I", "-m", "venv", "--clear"])
        .arg(&venv));
    let venv_python = if cfg!(windows) {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    };
    run(Command::new(&venv_python)
        .args([
            "-I",
            "-m",
            "pip",
            "install",
            "--no-index",
            "--no-deps",
            "--disable-pip-version-check",
        ])
        .arg(wheel));

    let request = f1();
    let expected = json!({"request": request, "analysis": analysis_of(&request)});
    let expected_path = work().join("expected_f1.json");
    std::fs::write(&expected_path, expected.to_string()).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/python/test_m6_07.py");
    let output = run(Command::new(&venv_python)
        .arg("-I")
        .arg(&script)
        .arg(&expected_path)
        .arg(fixtures_dir().join("goldens/anchors.json")));
    eprintln!("{output}");
    assert!(output.contains("3 passed"), "{output}");
}
