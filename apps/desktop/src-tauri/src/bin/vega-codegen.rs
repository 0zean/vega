//! Writes, or with `--check` verifies, the files generated from the shell.

use std::process::ExitCode;

fn main() -> ExitCode {
    let check = match std::env::args().nth(1).as_deref() {
        None => false,
        Some("--check") => true,
        Some(other) => {
            eprintln!("vega-codegen: unknown argument {other}; usage: vega-codegen [--check]");
            return ExitCode::FAILURE;
        }
    };
    if check {
        let stale = vega_desktop::codegen::stale();
        if stale.is_empty() {
            eprintln!("vega-codegen: generated files are current");
            return ExitCode::SUCCESS;
        }
        for path in stale {
            eprintln!("vega-codegen: {path} is out of date");
        }
        eprintln!("vega-codegen: run `cargo xtask bindings` and review the diff");
        return ExitCode::FAILURE;
    }
    match vega_desktop::codegen::write() {
        Ok(paths) => {
            for path in paths {
                eprintln!("vega-codegen: wrote {path}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("vega-codegen: {e}");
            ExitCode::FAILURE
        }
    }
}
