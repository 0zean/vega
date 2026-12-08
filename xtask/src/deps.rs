//! Dependency-direction check (plan unit M0-02).
//!
//! Reads `cargo metadata --no-deps` and compares every workspace crate's
//! declared dependencies with the rules in `docs/DESIGN.md` section 4.

use serde_json::Value;

/// Which workspace crates each workspace crate may depend on.
///
/// A crate missing from this table is itself a violation, so a new crate has
/// to be given a place in the architecture before it can build.
const ALLOWED: &[(&str, &[&str])] = &[
    ("vega-domain", &[]),
    ("vega-quant", &["vega-domain"]),
    ("vega-analytics", &["vega-domain", "vega-quant"]),
    ("vega-app", &["vega-domain", "vega-analytics"]),
    ("vega-alpaca", &["vega-domain", "vega-app"]),
    ("vega-fred", &["vega-domain", "vega-app"]),
    (
        "vega-testkit",
        &["vega-domain", "vega-quant", "vega-analytics", "vega-app"],
    ),
    (
        "vega-desktop",
        &[
            "vega-domain",
            "vega-quant",
            "vega-analytics",
            "vega-app",
            "vega-alpaca",
            "vega-fred",
        ],
    ),
    (
        "vega-py",
        &["vega-domain", "vega-quant", "vega-analytics", "vega-app"],
    ),
    ("xtask", &[]),
];

/// Crates that must stay free of I/O and runtimes.
const PURE: &[&str] = &["vega-domain", "vega-quant", "vega-analytics"];

/// External crates a pure crate may not depend on directly, in any role.
const BANNED_IN_PURE: &[&str] = &["tokio", "reqwest", "tauri", "rusqlite"];

/// The one crate that exists only for tests.
const TESTKIT: &str = "vega-testkit";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepKind {
    Normal,
    Dev,
    Build,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dep {
    pub name: String,
    pub kind: DepKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub deps: Vec<Dep>,
}

/// Parses the output of `cargo metadata --format-version 1 --no-deps`.
pub fn parse_metadata(json: &str) -> Result<Vec<Package>, String> {
    let root: Value =
        serde_json::from_str(json).map_err(|e| format!("cargo metadata is not JSON: {e}"))?;
    let packages = root
        .get("packages")
        .and_then(Value::as_array)
        .ok_or("cargo metadata has no `packages` array")?;

    packages
        .iter()
        .map(|package| {
            let name = package
                .get("name")
                .and_then(Value::as_str)
                .ok_or("a package has no `name`")?
                .to_string();
            let deps = package
                .get("dependencies")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("package `{name}` has no `dependencies` array"))?
                .iter()
                .map(|dep| {
                    let dep_name = dep
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or_else(|| format!("a dependency of `{name}` has no `name`"))?;
                    let kind = match dep.get("kind").and_then(Value::as_str) {
                        None => DepKind::Normal,
                        Some("dev") => DepKind::Dev,
                        Some("build") => DepKind::Build,
                        Some(other) => {
                            return Err(format!(
                                "dependency `{dep_name}` of `{name}` has unknown kind `{other}`"
                            ));
                        }
                    };
                    Ok(Dep {
                        name: dep_name.to_string(),
                        kind,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(Package { name, deps })
        })
        .collect()
}

/// Returns one message per broken rule; empty means the graph is sound.
pub fn violations(packages: &[Package]) -> Vec<String> {
    let is_member = |name: &str| packages.iter().any(|p| p.name == name);
    let mut found = Vec::new();

    for package in packages {
        let Some((_, allowed)) = ALLOWED.iter().find(|(name, _)| *name == package.name) else {
            found.push(format!(
                "{} is not in the dependency table; add it to ALLOWED in xtask/src/deps.rs",
                package.name
            ));
            continue;
        };
        let pure = PURE.contains(&package.name.as_str());

        for dep in &package.deps {
            let edge = format!("{} → {}", package.name, dep.name);

            if dep.name == TESTKIT {
                if dep.kind != DepKind::Dev {
                    found.push(format!(
                        "{edge} must be a dev-dependency: {TESTKIT} is for tests only"
                    ));
                }
                continue;
            }
            if is_member(&dep.name) && !allowed.contains(&dep.name.as_str()) {
                found.push(format!("{edge} is not allowed: dependencies point inward"));
            }
            if pure && BANNED_IN_PURE.contains(&dep.name.as_str()) {
                found.push(format!(
                    "{edge} is not allowed: {} must stay free of I/O and runtimes",
                    package.name
                ));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dependency as `(name, kind)`, where kind is cargo's `null`, `dev` or `build`.
    type DepSpec<'a> = (&'a str, Option<&'a str>);
    /// A package as `(name, dependencies)`.
    type PackageSpec<'a> = (&'a str, &'a [DepSpec<'a>]);

    /// Builds metadata JSON in cargo's shape from `(package, [(dep, kind)])`.
    fn metadata(packages: &[PackageSpec]) -> String {
        let packages: Vec<Value> = packages
            .iter()
            .map(|(name, deps)| {
                let deps: Vec<Value> = deps
                    .iter()
                    .map(|(dep, kind)| serde_json::json!({ "name": dep, "kind": kind }))
                    .collect();
                serde_json::json!({ "name": name, "dependencies": deps })
            })
            .collect();
        serde_json::json!({ "packages": packages, "version": 1 }).to_string()
    }

    fn check(packages: &[PackageSpec]) -> Vec<String> {
        violations(&parse_metadata(&metadata(packages)).unwrap())
    }

    #[test]
    fn m0_02_real_workspace_passes() {
        let json = crate::workspace_metadata().unwrap();
        let packages = parse_metadata(&json).unwrap();
        assert!(
            packages.iter().any(|p| p.name == "vega-domain"),
            "metadata should list the workspace crates"
        );
        assert_eq!(violations(&packages), Vec::<String>::new());
    }

    #[test]
    fn m0_02_domain_depending_on_alpaca_fails_and_names_the_edge() {
        let found = check(&[
            ("vega-domain", &[("vega-alpaca", None)]),
            ("vega-alpaca", &[]),
        ]);
        assert_eq!(found.len(), 1);
        assert!(
            found[0].contains("vega-domain → vega-alpaca"),
            "message was: {}",
            found[0]
        );
    }

    #[test]
    fn m0_02_quant_depending_on_tokio_fails() {
        let found = check(&[("vega-quant", &[("tokio", None)])]);
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("vega-quant → tokio"));
    }

    #[test]
    fn m0_02_banned_crates_fail_in_every_pure_crate_and_every_role() {
        for pure in PURE {
            for banned in BANNED_IN_PURE {
                for kind in [None, Some("dev"), Some("build")] {
                    let found = check(&[(pure, &[(banned, kind)])]);
                    assert_eq!(found.len(), 1, "{pure} → {banned} ({kind:?})");
                }
            }
        }
    }

    #[test]
    fn m0_02_outer_crates_may_use_runtimes() {
        let found = check(&[
            ("vega-app", &[("tokio", None)]),
            ("vega-alpaca", &[("tokio", None), ("reqwest", None)]),
            (
                "vega-desktop",
                &[("tauri", None), ("rusqlite", None), ("tokio", None)],
            ),
        ]);
        assert_eq!(found, Vec::<String>::new());
    }

    #[test]
    fn m0_02_every_allowed_edge_together_passes() {
        let owned: Vec<(&str, Vec<DepSpec>)> = ALLOWED
            .iter()
            .map(|(name, allowed)| {
                let mut deps: Vec<DepSpec> = allowed.iter().map(|dep| (*dep, None)).collect();
                if *name != TESTKIT && *name != "xtask" {
                    deps.push((TESTKIT, Some("dev")));
                }
                (*name, deps)
            })
            .collect();
        let borrowed: Vec<PackageSpec> = owned
            .iter()
            .map(|(name, deps)| (*name, deps.as_slice()))
            .collect();
        assert_eq!(check(&borrowed), Vec::<String>::new());
    }

    #[test]
    fn m0_02_testkit_as_a_normal_or_build_dependency_fails() {
        for (name, _) in ALLOWED.iter().filter(|(name, _)| *name != TESTKIT) {
            for kind in [None, Some("build")] {
                let found = check(&[(name, &[(TESTKIT, kind)]), (TESTKIT, &[])]);
                assert_eq!(found.len(), 1, "{name} → {TESTKIT} ({kind:?})");
                assert!(found[0].contains("dev-dependency"));
            }
        }
    }

    #[test]
    fn m0_02_inward_rule_applies_to_dev_dependencies_too() {
        let found = check(&[
            ("vega-quant", &[("vega-app", Some("dev"))]),
            ("vega-app", &[]),
        ]);
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("vega-quant → vega-app"));
    }

    #[test]
    fn m0_02_a_crate_missing_from_the_table_fails() {
        let found = check(&[("vega-mystery", &[])]);
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("vega-mystery"));
    }

    #[test]
    fn m0_02_unrelated_external_crates_are_ignored() {
        let found = check(&[("vega-domain", &[("rust_decimal", None), ("chrono", None)])]);
        assert_eq!(found, Vec::<String>::new());
    }

    #[test]
    fn m0_02_malformed_metadata_is_an_error_not_a_pass() {
        assert!(parse_metadata("not json").is_err());
        assert!(parse_metadata("{}").is_err());
        assert!(parse_metadata(r#"{"packages":[{"name":"vega-domain"}]}"#).is_err());
    }
}
