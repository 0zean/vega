//! Installers (plan unit M12-01): `cargo xtask package` builds the
//! platform's installer with the Tauri bundler, an NSIS setup program on
//! Windows and a disk image on macOS.
//!
//! Packaging is not part of the gate: `verify` neither builds nor needs an
//! installer. What the gate does check is everything about a bundle that
//! can be read without building one: the configuration, the icons it
//! names, the version, and what is bundled.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// The desktop shell, relative to the workspace root.
pub const SHELL_DIR: &str = "apps/desktop/src-tauri";

/// The bundle's identifier. The operating system names the app's data
/// folder after it, so the journal, the archive, the settings and the rate
/// tables are found again by every later version: changing it would leave
/// them behind.
pub const IDENTIFIER: &str = "app.vega.desktop";

/// An installer the bundler makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Installer {
    /// What the Tauri CLI calls it.
    pub bundle: &'static str,
    /// The file it makes, by extension.
    pub extension: &'static str,
}

/// The installer for an operating system, by its `std::env::consts::OS`
/// name; `None` where there is none.
pub fn installer_for(os: &str) -> Option<Installer> {
    match os {
        "windows" => Some(Installer {
            bundle: "nsis",
            extension: "exe",
        }),
        "macos" => Some(Installer {
            bundle: "dmg",
            extension: "dmg",
        }),
        _ => None,
    }
}

/// Where the bundler leaves `installer`, relative to the workspace root.
pub fn output_dir(installer: Installer) -> String {
    format!("target/release/bundle/{}", installer.bundle)
}

/// The arguments `npm` is run with, in the UI package, to build
/// `installer` and nothing else.
pub fn build_args(installer: Installer) -> Vec<&'static str> {
    vec!["run", "tauri", "--", "build", "--bundles", installer.bundle]
}

/// The shell's Tauri configuration.
pub fn config() -> Result<Value, String> {
    let path = crate::workspace_root()
        .join(SHELL_DIR)
        .join("tauri.conf.json");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{} is not JSON: {e}", path.display()))
}

/// The version every crate of the workspace has, from the root manifest.
pub fn workspace_version() -> Result<String, String> {
    let path = crate::workspace_root().join("Cargo.toml");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let mut in_package = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[workspace.package]";
        } else if in_package && let Some(rest) = line.strip_prefix("version") {
            let value = rest.trim_start().strip_prefix('=').unwrap_or("").trim();
            return Ok(value.trim_matches('"').to_string());
        }
    }
    Err("the root Cargo.toml gives no [workspace.package] version".to_string())
}

/// Why a file must not be bundled, if it must not: API keys, payloads
/// recorded from a real account, and test fixtures stay out of what is
/// installed. `path` is relative, with either kind of separator.
pub fn forbidden(path: &str) -> Option<&'static str> {
    let parts: Vec<String> = path
        .split(['/', '\\'])
        .map(str::to_ascii_lowercase)
        .collect();
    let name = parts.last().map(String::as_str).unwrap_or("");
    if name == ".env" || name.starts_with(".env.") {
        return Some("a .env file");
    }
    if parts.iter().any(|p| p == "recorded") || name.contains("recorded") {
        return Some("a recorded payload");
    }
    if parts.iter().any(|p| p == "fixtures" || p == "fixture") {
        return Some("a fixture");
    }
    None
}

/// The files the configuration bundles beside the program, as it names
/// them: its resources, the programs it carries along, and its icons. The
/// built UI is listed by [`built_ui`] once there is one.
pub fn configured_resources(config: &Value) -> Vec<String> {
    let bundle = &config["bundle"];
    let mut files = Vec::new();
    match &bundle["resources"] {
        Value::Array(list) => files.extend(list.iter().filter_map(Value::as_str).map(String::from)),
        Value::Object(map) => files.extend(map.keys().cloned()),
        _ => {}
    }
    for key in ["externalBin", "icon"] {
        if let Value::Array(list) = &bundle[key] {
            files.extend(list.iter().filter_map(Value::as_str).map(String::from));
        }
    }
    files
}

/// Every file under `dir`, relative to it, with `/` between the parts,
/// sorted. Empty when there is no such folder.
pub fn files_under(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, found: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, found);
            } else if let Ok(relative) = path.strip_prefix(root) {
                found.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut found = Vec::new();
    walk(dir, dir, &mut found);
    found.sort();
    found
}

/// The built UI, which the bundle carries whole: the folder the
/// configuration's `frontendDist` names.
pub fn built_ui(config: &Value) -> PathBuf {
    let dist = config["build"]["frontendDist"]
        .as_str()
        .unwrap_or("../ui/dist");
    crate::workspace_root().join(SHELL_DIR).join(dist)
}

/// The first of `files` that must not be bundled, with why.
pub fn first_forbidden(files: &[String]) -> Option<(String, &'static str)> {
    files
        .iter()
        .find_map(|file| forbidden(file).map(|why| (file.clone(), why)))
}

/// Builds the installer for this operating system and says where it is.
pub fn run() -> Result<(), String> {
    let os = std::env::consts::OS;
    let installer = installer_for(os).ok_or_else(|| format!("there is no installer for {os}"))?;
    let config = config()?;
    if config["identifier"] != IDENTIFIER {
        return Err(format!(
            "the bundle's identifier is not {IDENTIFIER}: the app's data would be left behind"
        ));
    }
    if let Some((file, why)) = first_forbidden(&configured_resources(&config)) {
        return Err(format!("the bundle names {file}, {why}"));
    }
    // An installer left by an earlier run would pass for this one's.
    let out = crate::workspace_root().join(output_dir(installer));
    if out.is_dir() {
        std::fs::remove_dir_all(&out)
            .map_err(|e| format!("could not clear {}: {e}", out.display()))?;
    }

    crate::ensure_ui_dependencies()?;
    eprintln!("xtask: building the {} installer", installer.bundle);
    let status = crate::npm()
        .args(build_args(installer))
        .status()
        .map_err(|e| format!("could not run npm: {e}"))?;
    if !status.success() {
        return Err("the Tauri build failed".to_string());
    }

    // The UI just built is what was bundled: nothing in it may be a key,
    // a recorded payload or a fixture.
    if let Some((file, why)) = first_forbidden(&files_under(&built_ui(&config))) {
        return Err(format!("the built UI holds {file}, {why}"));
    }
    let version = workspace_version()?;
    let made: Vec<String> = files_under(&out)
        .into_iter()
        .filter(|file| file.ends_with(&format!(".{}", installer.extension)))
        .collect();
    let [file] = made.as_slice() else {
        return Err(format!(
            "expected one .{} in {}, found {}",
            installer.extension,
            out.display(),
            made.len()
        ));
    };
    if !file.contains(&version) {
        return Err(format!(
            "the installer {file} does not carry the workspace version {version}"
        ));
    }
    println!("{}", out.join(file).display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons;

    fn shell_dir() -> PathBuf {
        crate::workspace_root().join(SHELL_DIR)
    }

    fn strings(value: &Value) -> Vec<&str> {
        value
            .as_array()
            .map(|list| list.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    }

    // Check 1

    #[test]
    fn m12_01_1_bundling_is_on_and_names_an_ico_and_an_icns_that_are_there() {
        let config = config().unwrap();
        let bundle = &config["bundle"];
        assert_eq!(bundle["active"], Value::Bool(true));
        let named = strings(&bundle["icon"]);
        assert!(named.contains(&"icons/icon.ico"), "{named:?}");
        assert!(named.contains(&"icons/icon.icns"), "{named:?}");
        // Every icon named is there, and is one the source image makes:
        // `icons::tests` checks each of those byte for byte.
        let made: Vec<String> = icons::PNGS
            .iter()
            .map(|(name, _)| *name)
            .chain([icons::ICO, icons::ICNS])
            .map(|name| format!("icons/{name}"))
            .collect();
        for icon in &named {
            assert!(shell_dir().join(icon).is_file(), "{icon} is missing");
            assert!(
                made.iter().any(|m| m == icon),
                "{icon} is not made from the source"
            );
        }
        // And nothing the source makes is left unnamed.
        for icon in &made {
            assert!(
                named.contains(&icon.as_str()),
                "{icon} is not in the bundle"
            );
        }
        // The source image itself is not an icon of the bundle.
        assert!(!named.iter().any(|icon| icon.ends_with(icons::SOURCE)));
        assert!(shell_dir().join("icons").join(icons::SOURCE).is_file());
    }

    #[test]
    fn m12_01_1_the_bundle_is_an_nsis_installer_and_a_disk_image() {
        let config = config().unwrap();
        assert_eq!(strings(&config["bundle"]["targets"]), ["nsis", "dmg"]);
        assert_eq!(config["productName"], "Vega");
    }

    // Check 2

    #[test]
    fn m12_01_2_the_installers_version_is_the_workspace_version() {
        let version = workspace_version().unwrap();
        // xtask takes the workspace's version, so this is it.
        assert_eq!(version, env!("CARGO_PKG_VERSION"));
        assert_eq!(version.split('.').count(), 3, "{version}");
        // The configuration states none of its own: Tauri then takes the
        // shell crate's, and the shell crate takes the workspace's.
        let config = config().unwrap();
        assert!(
            config.get("version").is_none(),
            "tauri.conf.json states a version"
        );
        let manifest = std::fs::read_to_string(shell_dir().join("Cargo.toml")).unwrap();
        assert!(
            manifest
                .lines()
                .any(|l| l.trim() == "version.workspace = true")
        );
        assert!(
            !manifest
                .lines()
                .any(|l| l.trim_start().starts_with("version ="))
        );
        // The UI package's version is not what an installer is given.
        assert!(config["build"].get("version").is_none());
    }

    // Check 3

    #[test]
    fn m12_01_3_nothing_bundled_is_a_env_a_recorded_payload_or_a_fixture() {
        let config = config().unwrap();
        // The bundle's resources, as configured: the icons and nothing else.
        let resources = configured_resources(&config);
        let mut expected: Vec<String> = strings(&config["bundle"]["icon"])
            .into_iter()
            .map(String::from)
            .collect();
        expected.sort();
        let mut listed = resources.clone();
        listed.sort();
        assert_eq!(listed, expected);
        assert!(config["bundle"].get("resources").is_none());
        assert!(config["bundle"].get("externalBin").is_none());
        assert_eq!(first_forbidden(&resources), None);

        // The UI is bundled whole, as built from its sources: none of them
        // is a key, a recorded payload or a fixture, and it has no folder
        // of files copied in as they are.
        let ui = crate::workspace_root().join(crate::UI_DIR);
        let mut sources = files_under(&ui.join("src"));
        sources.push("index.html".to_string());
        assert!(sources.len() > 20);
        assert_eq!(first_forbidden(&sources), None);
        assert!(!ui.join("public").exists());
        assert_eq!(config["build"]["frontendDist"], "../ui/dist");
        // If a built UI is lying there, it is clean too.
        assert_eq!(first_forbidden(&files_under(&built_ui(&config))), None);

        // What the rule refuses.
        for path in [
            ".env",
            "apps/desktop/.env",
            "config\\.env.local",
            "fixtures/alpaca/account.json",
            "fixtures\\ipc\\chain.json",
            "fixtures/alpaca/recorded/UVXY_summary.json",
            "data/recorded/fill.json",
            "payloads/recorded_fill.json",
        ] {
            assert!(forbidden(path).is_some(), "{path}");
        }
        for path in [
            "icons/icon.ico",
            "assets/index-abc123.js",
            "index.html",
            "environment.js",
        ] {
            assert_eq!(forbidden(path), None, "{path}");
        }
        assert_eq!(forbidden(".env"), Some("a .env file"));
        assert_eq!(
            forbidden("fixtures/alpaca/recorded/x.json"),
            Some("a recorded payload")
        );
        assert_eq!(forbidden("fixtures/ipc/chain.json"), Some("a fixture"));
    }

    // Check 4

    #[test]
    fn m12_01_4_package_builds_the_platforms_installer() {
        let nsis = installer_for("windows").unwrap();
        assert_eq!((nsis.bundle, nsis.extension), ("nsis", "exe"));
        assert_eq!(output_dir(nsis), "target/release/bundle/nsis");
        assert_eq!(
            build_args(nsis),
            ["run", "tauri", "--", "build", "--bundles", "nsis"]
        );
        let dmg = installer_for("macos").unwrap();
        assert_eq!((dmg.bundle, dmg.extension), ("dmg", "dmg"));
        assert_eq!(output_dir(dmg), "target/release/bundle/dmg");
        assert_eq!(
            build_args(dmg),
            ["run", "tauri", "--", "build", "--bundles", "dmg"]
        );
        assert_eq!(installer_for("linux"), None);
        // Each is one of the configuration's targets.
        let config = config().unwrap();
        let targets = strings(&config["bundle"]["targets"]);
        assert!(targets.contains(&nsis.bundle) && targets.contains(&dmg.bundle));
        // This machine has one.
        if cfg!(any(windows, target_os = "macos")) {
            assert!(installer_for(std::env::consts::OS).is_some());
        }
        // The UI package has the script the build is run through.
        let package = std::fs::read_to_string(
            crate::workspace_root()
                .join(crate::UI_DIR)
                .join("package.json"),
        )
        .unwrap();
        let package: Value = serde_json::from_str(&package).unwrap();
        assert!(package["scripts"]["tauri"].is_string());
        assert!(package["devDependencies"]["@tauri-apps/cli"].is_string());
    }

    #[test]
    fn m12_01_4_the_ci_job_builds_and_uploads_an_installer_from_windows_and_macos() {
        let path = crate::workspace_root().join(".github/workflows/ci.yml");
        let text = std::fs::read_to_string(path).unwrap();
        let job = text
            .split("\n  package:\n")
            .nth(1)
            .expect("ci.yml has a `package` job");
        // The job runs to the end of the file or the next job.
        let job: String = job
            .lines()
            .take_while(|line| line.is_empty() || line.starts_with("    "))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(job.contains("os: [windows-latest, macos-latest]"), "{job}");
        assert!(job.contains("runs-on: ${{ matrix.os }}"));
        assert!(job.contains("run: cargo xtask package"));
        assert!(job.contains("uses: actions/upload-artifact@"));
        // One of each kind is kept, and a run that made none fails.
        for installer in ["windows", "macos"].map(|os| installer_for(os).unwrap()) {
            let kept = format!("{}/*.{}", output_dir(installer), installer.extension);
            assert!(job.contains(&kept), "{kept}");
        }
        assert!(job.contains("if-no-files-found: error"));
    }

    // Check 5

    #[test]
    fn m12_01_5_the_data_folder_is_named_by_the_identifier_and_the_installer_writes_nothing_there()
    {
        let config = config().unwrap();
        // The operating system's app-data folder is named after the
        // identifier and nothing else: not the version, and not where the
        // program is installed. So a reinstall finds the same folder.
        assert_eq!(config["identifier"], IDENTIFIER);
        assert_eq!(IDENTIFIER, "app.vega.desktop");
        // The program is installed under its product name, which is not
        // the identifier: the two folders are never one.
        assert_ne!(config["productName"], IDENTIFIER);
        // The installer carries the program and its icons: no resource
        // that it would write beside the data, no hook that runs anything
        // of ours at install time, and no template of its own.
        let bundle = &config["bundle"];
        assert!(bundle.get("resources").is_none());
        let nsis = &bundle["windows"]["nsis"];
        assert!(nsis.get("installerHooks").is_none());
        assert!(nsis.get("template").is_none());
        // Installed for one user, so it needs no administrator and writes
        // nowhere that is shared.
        assert_eq!(nsis["installMode"], "currentUser");
        assert!(bundle["macOS"].get("files").is_none());

        // The shell writes its data only where the operating system says:
        // every file it opens hangs off the app-data or app-config folder.
        let lib = std::fs::read_to_string(shell_dir().join("src/lib.rs")).unwrap();
        assert!(lib.contains(".app_data_dir()"));
        assert!(lib.contains(".app_config_dir()"));
        for elsewhere in ["resource_dir()", "current_exe()", "current_dir()"] {
            assert!(!lib.contains(elsewhere), "{elsewhere}");
        }
        // Nothing of the data is in the repository to be bundled by
        // mistake: journals and archives are ignored outright.
        let ignored = std::fs::read_to_string(crate::workspace_root().join(".gitignore")).unwrap();
        assert!(ignored.lines().any(|l| l.trim() == "*.sqlite"));
        assert!(ignored.lines().any(|l| l.trim() == ".env"));
    }
}
