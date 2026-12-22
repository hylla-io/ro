//! The hushåll crates (crates/hushall*) are meant to leave this repository
//! for their own, and to serve other applications than ro. This check keeps
//! them able to: no dependency on an ro crate, no ro type or word in their
//! code, every outside dependency on its crate's allowed list and pinned
//! exactly, and their own package facts rather than the workspace's.

use std::path::{Path, PathBuf};

use regex::Regex;
use toml::Value;

/// Each hushåll crate, with the dependencies it may have. A sibling
/// hushåll crate is listed by name like any other. A new crate under
/// crates/hushall* fails the check until it is listed here.
const CRATES: &[(&str, &[&str])] = &[
    ("hushall-auth", &["base64", "ring", "thiserror", "zeroize"]),
    ("hushall", &["serde", "serde_json", "thiserror"]),
];

const DEPENDENCY_TABLES: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];

/// Words a hushåll source may not hold: an ro crate path, ro's name or its
/// old one, and the platform and storage it must not know.
const FORBIDDEN: [(&str, &str); 4] = [
    (r"\bro_[a-z0-9_]+", "an ro crate path"),
    (r"(?i)\bro\b", "the word ro"),
    (r"(?i)zephium", "the old project name"),
    (
        r"(?i)\b(tauri|wry|rusqlite|sqlite|webkit|keychain|appkit|uikit)\b",
        "a platform or storage it must not know",
    ),
];

pub(crate) fn check(repository: &Path) -> Result<(), String> {
    let crates = repository.join("crates");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&crates).map_err(|e| format!("cannot read crates: {e}"))? {
        let entry = entry.map_err(|e| format!("cannot read crates: {e}"))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("hushall") && entry.path().is_dir() {
            found.push(name);
        }
    }
    for name in &found {
        if !CRATES.iter().any(|(listed, _)| listed == name) {
            return Err(format!(
                "crates/{name} has no allowed dependency list in xtask/src/hushall_boundary.rs"
            ));
        }
    }
    for (name, allowed) in CRATES {
        let root = crates.join(name);
        let manifest = std::fs::read_to_string(root.join("Cargo.toml"))
            .map_err(|e| format!("cannot read crates/{name}/Cargo.toml: {e}"))?;
        validate_manifest(name, allowed, &manifest).map_err(|e| format!("crates/{name}: {e}"))?;
        if !root.join("README.md").is_file() {
            return Err(format!("crates/{name} has no README.md"));
        }
        let mut sources = Vec::new();
        collect_rust_sources(&root, &mut sources)?;
        if sources.is_empty() {
            return Err(format!("crates/{name} has no Rust sources"));
        }
        for path in sources {
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            validate_source(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

fn validate_manifest(name: &str, allowed: &[&str], source: &str) -> Result<(), String> {
    let manifest: Value =
        toml::from_str(source).map_err(|e| format!("Cargo.toml is not valid TOML: {e}"))?;
    let package = manifest
        .get("package")
        .and_then(Value::as_table)
        .ok_or("Cargo.toml has no [package]")?;
    if package.get("name").and_then(Value::as_str) != Some(name) {
        return Err(format!("the package is not named {name}"));
    }
    for field in ["version", "edition", "license", "rust-version"] {
        if !package.get(field).is_some_and(Value::is_str) {
            return Err(format!(
                "package.{field} must be written here, not inherited from the workspace"
            ));
        }
    }
    if package.get("license").and_then(Value::as_str) != Some("MPL-2.0") {
        return Err("the licence is not MPL-2.0, the repository's".to_owned());
    }
    let mut tables: Vec<(String, &toml::Table)> = Vec::new();
    for table in DEPENDENCY_TABLES {
        if let Some(deps) = manifest.get(table).and_then(Value::as_table) {
            tables.push((table.to_owned(), deps));
        }
    }
    if let Some(targets) = manifest.get("target").and_then(Value::as_table) {
        for (cfg, target) in targets {
            for table in DEPENDENCY_TABLES {
                if let Some(deps) = target.get(table).and_then(Value::as_table) {
                    tables.push((format!("target.{cfg}.{table}"), deps));
                }
            }
        }
    }
    for (table, deps) in tables {
        for (key, spec) in deps {
            let package = spec
                .get("package")
                .and_then(Value::as_str)
                .unwrap_or(key.as_str());
            for named in [key.as_str(), package] {
                if named.starts_with("ro-") || named.starts_with("ro_") {
                    return Err(format!("[{table}] depends on the ro crate {named}"));
                }
            }
            if !allowed.contains(&package) || package != key {
                return Err(format!(
                    "[{table}] {key} is not on the crate's allowed list (or is renamed)"
                ));
            }
            validate_spec(&table, key, spec)?;
        }
    }
    Ok(())
}

fn validate_spec(table: &str, key: &str, spec: &Value) -> Result<(), String> {
    let version = match spec {
        Value::String(version) => Some(version.as_str()),
        Value::Table(spec) => {
            for refused in ["workspace", "git", "registry", "branch", "rev", "tag"] {
                if spec.contains_key(refused) {
                    return Err(format!("[{table}] {key} may not use '{refused}'"));
                }
            }
            if let Some(path) = spec.get("path") {
                let path = path.as_str().unwrap_or_default();
                if !key.starts_with("hushall") || !path.starts_with("../hushall") {
                    return Err(format!(
                        "[{table}] {key} is a path dependency outside crates/hushall*"
                    ));
                }
            }
            spec.get("version").and_then(Value::as_str)
        }
        _ => None,
    };
    match version {
        Some(version) if version.starts_with('=') => Ok(()),
        _ => Err(format!(
            "[{table}] {key} must be pinned exactly (version = \"=x.y.z\")"
        )),
    }
}

fn validate_source(text: &str) -> Result<(), String> {
    for (pattern, what) in FORBIDDEN {
        let pattern = Regex::new(pattern).map_err(|e| e.to_string())?;
        if let Some(found) = pattern.find(text) {
            return Err(format!("names {what}: '{}'", found.as_str()));
        }
    }
    Ok(())
}

fn collect_rust_sources(directory: &Path, paths: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in std::fs::read_dir(directory)
        .map_err(|e| format!("cannot read {}: {e}", directory.display()))?
    {
        let entry = entry.map_err(|e| format!("cannot read {}: {e}", directory.display()))?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|e| format!("cannot inspect {}: {e}", path.display()))?;
        if kind.is_symlink() {
            return Err(format!("{} is a symlink", path.display()));
        }
        if kind.is_dir() && entry.file_name() != "target" {
            collect_rust_sources(&path, paths)?;
        } else if kind.is_file() && path.extension().and_then(|e| e.to_str()) == Some("rs") {
            paths.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTH: &str = include_str!("../../crates/hushall-auth/Cargo.toml");
    const CORE: &str = include_str!("../../crates/hushall/Cargo.toml");

    fn allowed(name: &str) -> &'static [&'static str] {
        CRATES.iter().find(|(n, _)| *n == name).unwrap().1
    }

    #[test]
    fn the_tree_keeps_the_boundary() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        check(root).unwrap();
    }

    #[test]
    fn a_manifest_that_reaches_outside_is_refused() {
        validate_manifest("hushall", allowed("hushall"), CORE).unwrap();
        validate_manifest("hushall-auth", allowed("hushall-auth"), AUTH).unwrap();
        let deps = "[dependencies]\n";
        let json = "serde_json = \"=1.0.157\"";
        let cases = [
            ("an ro crate", CORE.replace(deps, "[dependencies]\nro-sync = { path = \"../ro-sync\", version = \"=0.1.0\" }\n")),
            ("an ro crate under another name", CORE.replace(deps, "[dependencies]\nsync = { package = \"ro-sync\", version = \"=0.1.0\" }\n")),
            ("an ro crate for tests", format!("{CORE}\n[dev-dependencies]\nro-core = {{ path = \"../ro-core\", version = \"=0.1.0\" }}\n")),
            ("an ro crate on one target", format!("{CORE}\n[target.'cfg(unix)'.dependencies]\nro-store = \"=0.1.0\"\n")),
            ("a dependency off the list", CORE.replace(deps, "[dependencies]\nregex = \"=1.12.4\"\n")),
            ("a range, not a pin", CORE.replace("\"=1.0.157\"", "\"1\"")),
            ("the workspace's version", CORE.replace(json, "serde_json = { workspace = true }")),
            ("a git source", CORE.replace(json, "serde_json = { git = \"https://example.com/x\", rev = \"1\" }")),
            ("a path outside", CORE.replace(json, "serde_json = { path = \"../../vendor/x\", version = \"=1.0.157\" }")),
            ("the workspace's licence", CORE.replace("license = \"MPL-2.0\"", "license.workspace = true")),
            ("another licence", CORE.replace("license = \"MPL-2.0\"", "license = \"MIT\"")),
            ("the workspace's version number", CORE.replace("version = \"0.1.0\"", "version.workspace = true")),
            ("another name", CORE.replace("name = \"hushall\"", "name = \"hushall-x\"")),
        ];
        for (name, manifest) in cases {
            assert_ne!(manifest, CORE, "{name}: the case changed nothing");
            assert!(
                validate_manifest("hushall", allowed("hushall"), &manifest).is_err(),
                "{name}"
            );
        }
    }

    #[test]
    fn a_source_that_names_ro_or_a_platform_is_refused() {
        validate_source(
            "use crate::DeviceId;\nlet zero = 0; // macro_rules! and Zeroizing are fine\n",
        )
        .unwrap();
        for text in [
            "use ro_sync::auth;",
            "let x: ro_core::Id;",
            "// what ro calls a room",
            "// Ro keeps rooms",
            "// credit: Zephium",
            "// stored in SQLite",
            "use tauri::State;",
            "// the Keychain",
            "// WebKit",
        ] {
            assert!(validate_source(text).is_err(), "{text}");
        }
    }
}
