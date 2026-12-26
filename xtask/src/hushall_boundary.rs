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
    (
        "hushall",
        &["hushall-auth", "serde", "serde_json", "thiserror"],
    ),
    (
        "hushall-http",
        &["hushall", "hushall-auth", "serde_json", "zeroize"],
    ),
    (
        "hushall-node",
        &[
            "hushall",
            "hushall-auth",
            "hushall-http",
            // One system call each: the clock that goes on through sleep.
            "libc",
            "serde",
            "serde_json",
            "windows-sys",
            "zeroize",
        ],
    ),
];

/// The bench node: a test program that no application may build in or ship.
const NODE: &str = "hushall-node";

const DEPENDENCY_TABLES: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];

/// Words a hushåll source may not hold: an ro crate path, ro's name, and the
/// platform and storage it must not know. The name check guards the old
/// project name for the whole tree.
const FORBIDDEN: [(&str, &str); 3] = [
    (r"\bro_[a-z0-9_]+", "an ro crate path"),
    (r"(?i)\bro\b", "the word ro"),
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
    node_never_ships(repository)
}

/// hushall-node is never published, no other manifest depends on it, and
/// no app bundle names it.
fn node_never_ships(repository: &Path) -> Result<(), String> {
    let manifest = std::fs::read_to_string(repository.join("crates").join(NODE).join("Cargo.toml"))
        .map_err(|e| format!("cannot read crates/{NODE}/Cargo.toml: {e}"))?;
    validate_node_unpublished(&manifest)?;
    let mut manifests = vec![
        repository.join("Cargo.toml"),
        repository.join("desktop/Cargo.toml"),
        repository.join("xtask/Cargo.toml"),
    ];
    for entry in std::fs::read_dir(repository.join("crates"))
        .map_err(|e| format!("cannot read crates: {e}"))?
    {
        let entry = entry.map_err(|e| format!("cannot read crates: {e}"))?;
        if !entry.file_name().to_string_lossy().starts_with("hushall") {
            manifests.push(entry.path().join("Cargo.toml"));
        }
    }
    for path in manifests.iter().filter(|path| path.is_file()) {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        validate_not_depending_on_node(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    for entry in std::fs::read_dir(repository.join("desktop"))
        .map_err(|e| format!("cannot read desktop: {e}"))?
    {
        let path = entry
            .map_err(|e| format!("cannot read desktop: {e}"))?
            .path();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with("tauri") && name.ends_with(".json") {
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            if text.contains(NODE) {
                return Err(format!(
                    "{} bundles {NODE}, a bench program",
                    path.display()
                ));
            }
        }
    }
    Ok(())
}

fn validate_node_unpublished(source: &str) -> Result<(), String> {
    let manifest: Value = toml::from_str(source)
        .map_err(|e| format!("crates/{NODE}/Cargo.toml is not valid TOML: {e}"))?;
    match manifest.get("package").and_then(|p| p.get("publish")) {
        Some(Value::Boolean(false)) => Ok(()),
        _ => Err(format!("crates/{NODE} must say publish = false")),
    }
}

fn validate_not_depending_on_node(source: &str) -> Result<(), String> {
    let manifest: Value = toml::from_str(source).map_err(|e| format!("not valid TOML: {e}"))?;
    fn collect<'a>(holder: &'a Value, tables: &mut Vec<&'a toml::Table>) {
        for table in DEPENDENCY_TABLES {
            if let Some(deps) = holder.get(table).and_then(Value::as_table) {
                tables.push(deps);
            }
        }
    }
    let mut tables: Vec<&toml::Table> = Vec::new();
    collect(&manifest, &mut tables);
    if let Some(workspace) = manifest.get("workspace") {
        collect(workspace, &mut tables);
    }
    if let Some(targets) = manifest.get("target").and_then(Value::as_table) {
        for target in targets.values() {
            collect(target, &mut tables);
        }
    }
    for deps in tables {
        for (key, spec) in deps {
            let package = spec
                .get("package")
                .and_then(Value::as_str)
                .unwrap_or(key.as_str());
            if key == NODE || package == NODE {
                return Err(format!("depends on {NODE}, a bench program"));
            }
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
    const HTTP: &str = include_str!("../../crates/hushall-http/Cargo.toml");
    const NODE_MANIFEST: &str = include_str!("../../crates/hushall-node/Cargo.toml");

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
        validate_manifest("hushall-http", allowed("hushall-http"), HTTP).unwrap();
        validate_manifest("hushall-node", allowed("hushall-node"), NODE_MANIFEST).unwrap();
        let outside = HTTP.replace("path = \"../hushall\",", "path = \"../ro-sync\",");
        assert_ne!(outside, HTTP);
        assert!(validate_manifest("hushall-http", allowed("hushall-http"), &outside).is_err());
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
    fn the_bench_node_is_never_published_built_in_or_bundled() {
        validate_node_unpublished(NODE_MANIFEST).unwrap();
        assert!(
            validate_node_unpublished(&NODE_MANIFEST.replace("publish = false\n", "")).is_err()
        );
        assert!(validate_node_unpublished(
            &NODE_MANIFEST.replace("publish = false", "publish = true")
        )
        .is_err());
        let app = "[package]\nname = \"app\"\n[dependencies]\nhushall-http = \"=0.1.0\"\n";
        validate_not_depending_on_node(app).unwrap();
        for manifest in [
            format!("{app}hushall-node = {{ path = \"../hushall-node\" }}\n"),
            format!("{app}node = {{ package = \"hushall-node\", version = \"=0.1.0\" }}\n"),
            format!("{app}[dev-dependencies]\nhushall-node = \"=0.1.0\"\n"),
            format!("{app}[target.'cfg(unix)'.dependencies]\nhushall-node = \"=0.1.0\"\n"),
            "[workspace]\n[workspace.dependencies]\nhushall-node = { path = \"crates/hushall-node\" }\n".to_owned(),
        ] {
            assert!(validate_not_depending_on_node(&manifest).is_err(), "{manifest}");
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
            "// stored in SQLite",
            "use tauri::State;",
            "// the Keychain",
            "// WebKit",
        ] {
            assert!(validate_source(text).is_err(), "{text}");
        }
    }
}
