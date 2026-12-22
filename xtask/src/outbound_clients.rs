//! ro's own HTTP clients start from one builder, `ro_public_fetch::outbound`,
//! so the person's proxy setting covers everything ro sends, or nothing is
//! sent. This check fails on any other place that makes a reqwest client:
//! `Client::builder()`, `Client::new()`, `Client::default()`,
//! `ClientBuilder::new()`, `reqwest::get(` or `reqwest::blocking`.
//! `xtask/outbound-clients.toml` names each file that may, with its reason.
//!
//! Scanned: tracked and new (not ignored) Rust files under `crates/` and `desktop/`. Not
//! scanned: test code (`#[cfg(test)]` items, `tests/` folders and files
//! named `tests.rs` or `*_tests.rs`), examples, and `xtask/` and
//! `vendor/`, which are tools and reviewed forks outside ro's own code.

use std::collections::BTreeSet;
use std::path::Path;

use serde::Deserialize;

pub(crate) const ALLOW_LIST: &str = "xtask/outbound-clients.toml";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AllowList {
    #[serde(default)]
    allow: Vec<Allow>,
}

/// One file that may make a client of its own, and why.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Allow {
    path: String,
    reason: String,
}

pub(crate) struct Source {
    pub path: String,
    pub text: String,
}

const PATTERNS: [&str; 6] = [
    "Client::builder(",
    "Client::new(",
    "Client::default(",
    "ClientBuilder::new(",
    "reqwest::get(",
    "reqwest::blocking",
];

pub(crate) fn check(repository: &Path) -> Result<(), String> {
    let source = std::fs::read_to_string(repository.join(ALLOW_LIST))
        .map_err(|error| format!("cannot read {ALLOW_LIST}: {error}"))?;
    let list = parse(&source)?;
    let files = sources(repository)?;
    let problems = scan(&list, &files);
    if problems.is_empty() {
        return Ok(());
    }
    Err(format!(
        "an HTTP client is made outside the shared builder:\n{}\n\
         Fix: start the client from ro_public_fetch::outbound (Outbound::builder, \
         OwnClient, or a ClientBase handed down from the shell), so the person's \
         proxy setting applies and a SOCKS proxy pauses it. Only a client that must \
         connect directly and refuses while a proxy is in use may stay: add its \
         path and the reason to {ALLOW_LIST}. An entry that no longer makes a \
         client is removed from {ALLOW_LIST}.",
        problems
            .iter()
            .map(|problem| format!("  {problem}"))
            .collect::<Vec<_>>()
            .join("\n")
    ))
}

pub(crate) fn parse(source: &str) -> Result<AllowList, String> {
    let list: AllowList =
        toml::from_str(source).map_err(|error| format!("{ALLOW_LIST} is not valid: {error}"))?;
    let mut seen = BTreeSet::new();
    for entry in &list.allow {
        if entry.reason.trim().is_empty() {
            return Err(format!("{ALLOW_LIST} entry {} gives no reason", entry.path));
        }
        if !scanned(&entry.path) {
            return Err(format!(
                "{ALLOW_LIST} entry {} is not a file this check scans",
                entry.path
            ));
        }
        if !seen.insert(entry.path.as_str()) {
            return Err(format!("{ALLOW_LIST} entry {} is listed twice", entry.path));
        }
    }
    Ok(list)
}

/// Whether a tracked path is ro's own code that ships, not a test or a tool.
pub(crate) fn scanned(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    (path.starts_with("crates/") || path.starts_with("desktop/"))
        && path.ends_with(".rs")
        && !path
            .split('/')
            .any(|part| matches!(part, "tests" | "examples" | "benches"))
        && name != "tests.rs"
        && !name.ends_with("_tests.rs")
}

/// Every client made outside the list, and every entry that makes none.
pub(crate) fn scan(list: &AllowList, files: &[Source]) -> Vec<String> {
    let mut used = vec![false; list.allow.len()];
    let mut problems = Vec::new();
    for file in files.iter().filter(|file| scanned(&file.path)) {
        let found = clients(&file.text);
        if found.is_empty() {
            continue;
        }
        match list.allow.iter().position(|entry| entry.path == file.path) {
            Some(entry) => used[entry] = true,
            None => problems.extend(
                found
                    .into_iter()
                    .map(|(line, text)| format!("{}:{line}: {text}", file.path)),
            ),
        }
    }
    for (entry, used) in list.allow.iter().zip(used) {
        if !used {
            problems.push(format!(
                "{ALLOW_LIST} allows {}, but it makes no client",
                entry.path
            ));
        }
    }
    problems
}

/// The lines (1-based) of production code that make a client.
pub(crate) fn clients(text: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    let mut skip: Option<Skip> = None;
    for (index, raw) in text.lines().enumerate() {
        let code = code_of(raw);
        if let Some(state) = skip.as_mut() {
            if state.step(code) {
                skip = None;
            }
            continue;
        }
        let trimmed = code.trim_start();
        if test_only(trimmed) {
            // The attribute may share its line with the item it gates.
            let rest = trimmed.split_once(")]").map_or("", |(_, rest)| rest);
            let mut state = Skip::default();
            if !state.step(rest) {
                skip = Some(state);
            }
            continue;
        }
        if PATTERNS.iter().any(|pattern| makes(code, pattern)) {
            found.push((index + 1, raw.trim().to_owned()));
        }
    }
    found
}

fn test_only(line: &str) -> bool {
    line.starts_with("#[cfg(test)]") || line.starts_with("#[cfg(all(test")
}

/// The pattern as a path of its own, not the end of a longer name such as
/// `LeadClient::new(`.
fn makes(code: &str, pattern: &str) -> bool {
    code.match_indices(pattern).any(|(at, _)| {
        !code[..at]
            .chars()
            .next_back()
            .is_some_and(|before| before.is_alphanumeric() || before == '_')
    })
}

/// The line without a trailing `//` comment. A `//` right after a
/// non-space, as in `https://`, is part of the code.
fn code_of(line: &str) -> &str {
    let bytes = line.as_bytes();
    for (at, pair) in bytes.windows(2).enumerate() {
        if pair == b"//" && (at == 0 || bytes[at - 1].is_ascii_whitespace()) {
            return &line[..at];
        }
    }
    line
}

/// Skips one item: to its closing brace, or to its `;` when it opens none.
#[derive(Default)]
struct Skip {
    depth: usize,
    opened: bool,
}

impl Skip {
    /// Whether the item ends on this line.
    fn step(&mut self, code: &str) -> bool {
        let mut in_string = false;
        let mut escaped = false;
        for character in code.chars() {
            if in_string {
                match character {
                    _ if escaped => escaped = false,
                    '\\' => escaped = true,
                    '"' => in_string = false,
                    _ => {}
                }
                continue;
            }
            match character {
                '"' => in_string = true,
                '{' => {
                    self.depth += 1;
                    self.opened = true;
                }
                '}' => {
                    self.depth = self.depth.saturating_sub(1);
                    if self.opened && self.depth == 0 {
                        return true;
                    }
                }
                ';' if !self.opened => return true,
                _ => {}
            }
        }
        false
    }
}

fn sources(repository: &Path) -> Result<Vec<Source>, String> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(repository)
        // New files not yet added count too, so a new client is caught
        // before it is committed.
        .args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            "crates",
            "desktop",
        ])
        .output()
        .map_err(|error| format!("the client check cannot run git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "the client check cannot list the tracked files: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let mut files = Vec::new();
    for path in output.stdout.split(|&byte| byte == 0) {
        let Ok(path) = std::str::from_utf8(path) else {
            continue;
        };
        if !scanned(path) {
            continue;
        }
        // A tracked file deleted in the working tree makes no client.
        let Ok(text) = std::fs::read_to_string(repository.join(path)) else {
            continue;
        };
        files.push(Source {
            path: path.to_owned(),
            text,
        });
    }
    Ok(files)
}

#[cfg(test)]
mod tests;
