//! `cargo xtask check-app-hosts --binary PATH`: every host name the shipped
//! desktop app carries must be on `xtask/app-hosts.toml`, with what ro does
//! with it and why. The scan reads the release binary, the built interface in
//! `frame/dist` (Tauri stores it compressed inside the binary, so it is read
//! from where it was built) and the files the bundle copies in
//! (`bundle.resources` in `desktop/tauri.conf.json`).
//!
//! It finds a host in two ways: after a URL scheme (`https://`, `http://`,
//! `wss://`, `ws://`, `ftp://`), and, for names reserved for tests and
//! examples (`.test`, `.example`, `.invalid`, `example.com`), anywhere.
//! A host it cannot see: one built at run time from parts, or one stored
//! without a scheme and outside the reserved names.
//!
//! The list also says which hosts ro contacts by itself, with no action from
//! the person. That set must be the one the nightly quiet-at-rest run allows
//! (`scripts/quiet-at-rest/allowed-hosts.json`); `check_lists` compares
//! them on every change, without a build.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde::Deserialize;

pub(crate) const ALLOW_LIST: &str = "xtask/app-hosts.toml";
pub(crate) const AT_REST_LIST: &str = "scripts/quiet-at-rest/allowed-hosts.json";
const FRAME_DIST: &str = "frame/dist";
const TAURI_CONFIG: &str = "desktop/tauri.conf.json";
/// Top labels that never resolve on the internet, so the public suffix list
/// does not hold them (RFC 2606, RFC 6761, RFC 6762).
const RESERVED_TOP_LABELS: [&str; 5] = ["test", "example", "invalid", "localhost", "local"];
/// Printable runs shorter than this hold no URL worth reading.
const MIN_RUN: usize = 6;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AllowFile {
    #[serde(default)]
    host: Vec<Entry>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub host: String,
    #[serde(rename = "use")]
    pub usage: Use,
    pub reason: String,
}

/// What ro does with a host.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Use {
    /// ro contacts it by itself, with no action from the person.
    AtRest,
    /// ro contacts it only after the person acts: turns a feature on, adds a
    /// key, installs an extension, types with suggestions on.
    OnAction,
    /// A page the person may open in a tab, or text they read. ro never
    /// fetches it by itself.
    Link,
    /// Not an address ro reaches: an XML namespace, a reserved or example
    /// name, a word in a compression dictionary.
    Inert,
    /// A test or QA host. It must not be in the shipped app at all.
    NeverShipped,
}

impl Use {
    fn label(self) -> &'static str {
        match self {
            Use::AtRest => "at rest",
            Use::OnAction => "on action",
            Use::Link => "link",
            Use::Inert => "inert",
            Use::NeverShipped => "never shipped",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AtRestFile {
    #[serde(rename = "$comment", default)]
    _comment: Option<String>,
    hosts: Vec<AtRestHost>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AtRestHost {
    host: String,
    ports: Vec<u16>,
    reason: String,
}

/// The allow-list, checked for shape: a reason on every entry, each host once
/// and written as the scan writes it.
pub(crate) fn parse(source: &str) -> Result<Vec<Entry>, String> {
    let file: AllowFile =
        toml::from_str(source).map_err(|error| format!("{ALLOW_LIST} is not valid: {error}"))?;
    let mut seen = BTreeSet::new();
    for entry in &file.host {
        if entry.reason.trim().is_empty() {
            return Err(format!("{ALLOW_LIST}: {} gives no reason", entry.host));
        }
        if normalize(&entry.host).as_deref() != Some(entry.host.as_str()) {
            return Err(format!(
                "{ALLOW_LIST}: {:?} is not a host as the scan writes it (lower case, no scheme, no path)",
                entry.host
            ));
        }
        if !seen.insert(entry.host.as_str()) {
            return Err(format!("{ALLOW_LIST}: {} is listed twice", entry.host));
        }
    }
    Ok(file.host)
}

/// The hosts the quiet-at-rest run allows, from its own data file.
pub(crate) fn parse_at_rest(source: &str) -> Result<BTreeSet<String>, String> {
    let file: AtRestFile = serde_json::from_str(source)
        .map_err(|error| format!("{AT_REST_LIST} is not valid: {error}"))?;
    let mut hosts = BTreeSet::new();
    for entry in file.hosts {
        if entry.reason.trim().is_empty() || entry.ports.is_empty() {
            return Err(format!(
                "{AT_REST_LIST}: {} needs a reason and at least one port",
                entry.host
            ));
        }
        if !hosts.insert(entry.host.clone()) {
            return Err(format!("{AT_REST_LIST}: {} is listed twice", entry.host));
        }
    }
    Ok(hosts)
}

/// Every host the list says ro contacts at rest must be one the quiet-at-rest
/// run allows, and the other way round.
pub(crate) fn compare_at_rest(entries: &[Entry], at_rest: &BTreeSet<String>) -> Vec<String> {
    let listed: BTreeSet<String> = entries
        .iter()
        .filter(|entry| entry.usage == Use::AtRest)
        .map(|entry| entry.host.clone())
        .collect();
    let mut problems = Vec::new();
    for host in listed.difference(at_rest) {
        problems.push(format!(
            "{host} is \"at-rest\" in {ALLOW_LIST} but the quiet-at-rest run does not allow it ({AT_REST_LIST})"
        ));
    }
    for host in at_rest.difference(&listed) {
        problems.push(format!(
            "the quiet-at-rest run allows {host} ({AT_REST_LIST}), but {ALLOW_LIST} does not list it as \"at-rest\""
        ));
    }
    problems
}

/// Where the cookie-banner list's download address is written.
const OPTIONAL_LIST_SOURCE: &str = "crates/ro-update-transport/src/official_filters.rs";
/// The page that must name every host ro contacts by itself or for a switch.
const PRIVACY_PAGE: &str = "docs/privacy.html";
/// The apps' composition code: the only places that may start the
/// cookie-banner list's updater.
const COMPOSITION_ROOTS: [&str; 2] = ["desktop/src", "crates/ro-mobile/src"];

/// The cookie-banner list's download host, from its fixed address.
fn optional_list_host(source: &str) -> Option<String> {
    static ADDRESS: OnceLock<Regex> = OnceLock::new();
    ADDRESS
        .get_or_init(|| {
            Regex::new(r#"Self::EasyListCookie\s*=>\s*"https://([a-z0-9.-]+)/"#)
                .expect("the address pattern is valid")
        })
        .captures(source)
        .map(|found| found[1].to_owned())
}

/// Whether `source` starts the cookie-banner list's own updater
/// (`ManagedBlocker::with_optional_updates`). A comment does not.
fn starts_optional_updater(source: &str) -> bool {
    source.lines().any(|line| {
        let line = line.trim_start();
        !line.starts_with("//") && line.contains("with_optional_updates(")
    })
}

/// The cookie-banner list ships with a download address that nothing uses
/// today: the app compiles the copy bundled with the release. The day its
/// updater is started, ro contacts that host after a person switches the
/// list on, so the privacy page must name it and the host list must say
/// "on-action". Until then the host list must not say ro contacts it.
fn optional_list_problems(started: bool, host: &str, page: &str, entries: &[Entry]) -> Vec<String> {
    let Some(entry) = entries.iter().find(|entry| entry.host == host) else {
        return vec![format!(
            "{ALLOW_LIST} does not list {host}, the cookie-banner list's address in {OPTIONAL_LIST_SOURCE}"
        )];
    };
    let mut problems = Vec::new();
    if started {
        if !page.contains(host) {
            problems.push(format!(
                "the cookie-banner list's updater is started, so ro can contact {host}, but {PRIVACY_PAGE} does not name it"
            ));
        }
        if entry.usage != Use::OnAction {
            problems.push(format!(
                "the cookie-banner list's updater is started: {host} must be \"on-action\" in {ALLOW_LIST}"
            ));
        }
    } else if matches!(entry.usage, Use::AtRest | Use::OnAction) {
        problems.push(format!(
            "{ALLOW_LIST} says ro contacts {host}, but nothing starts the cookie-banner list's updater; say \"inert\""
        ));
    }
    problems
}

fn composition_sources(directory: &Path, sources: &mut Vec<String>) -> Result<(), String> {
    let listing = std::fs::read_dir(directory)
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))?;
    for item in listing {
        let path = item
            .map_err(|error| format!("cannot read {}: {error}", directory.display()))?
            .path();
        if path.is_dir() {
            composition_sources(&path, sources)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            sources.push(read(&path)?);
        }
    }
    Ok(())
}

/// The two lists, without a build: run on every change.
pub(crate) fn check_lists(repository: &Path) -> Result<(), String> {
    let entries = parse(&read(&repository.join(ALLOW_LIST))?)?;
    let at_rest = parse_at_rest(&read(&repository.join(AT_REST_LIST))?)?;
    let mut problems = compare_at_rest(&entries, &at_rest);
    let host = optional_list_host(&read(&repository.join(OPTIONAL_LIST_SOURCE))?)
        .ok_or_else(|| format!("no cookie-banner list address found in {OPTIONAL_LIST_SOURCE}"))?;
    let mut sources = Vec::new();
    for root in COMPOSITION_ROOTS {
        composition_sources(&repository.join(root), &mut sources)?;
    }
    let started = sources.iter().any(|source| starts_optional_updater(source));
    let page = read(&repository.join(PRIVACY_PAGE))?;
    problems.extend(optional_list_problems(started, &host, &page, &entries));
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))
}

pub(crate) fn run(arguments: &[String]) -> Result<(), String> {
    let (binary, report) = match arguments {
        [flag, binary] if flag == "--binary" => (PathBuf::from(binary), None),
        [flag, binary, report_flag, report] if flag == "--binary" && report_flag == "--report" => {
            (PathBuf::from(binary), Some(PathBuf::from(report)))
        }
        _ => return Err("usage: cargo xtask check-app-hosts --binary PATH [--report PATH]".into()),
    };
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let entries = parse(&read(&repository.join(ALLOW_LIST))?)?;
    let mut sources = vec![(binary.display().to_string(), binary.clone())];
    let dist = repository.join(FRAME_DIST);
    if !dist.is_dir() {
        return Err(format!(
            "{FRAME_DIST} is missing: build the interface first (pnpm --dir frame run build)"
        ));
    }
    for file in walk(&dist)? {
        let label = file
            .strip_prefix(&repository)
            .unwrap_or(&file)
            .display()
            .to_string();
        sources.push((label, file));
    }
    for resource in bundle_resources(&read(&repository.join(TAURI_CONFIG))?)? {
        let path = repository.join("desktop").join(&resource);
        let label = format!("bundle resource {resource}");
        sources.push((label, path));
    }
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (label, path) in &sources {
        let bytes = std::fs::read(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        for host in extract(&bytes) {
            found.entry(host).or_default().insert(label.clone());
        }
    }
    let verdict = judge(&entries, &found);
    if let Some(report) = report {
        std::fs::write(&report, verdict.report(&found))
            .map_err(|error| format!("cannot write {}: {error}", report.display()))?;
    }
    println!("{}", verdict.summary(sources.len()));
    if verdict.problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "the shipped app's hosts differ from {ALLOW_LIST}:\n{}\n\
             Fix: a new host gets an entry with its use and a reason. A test \
             host leaves the shipped code. An entry for a host the app no \
             longer holds is removed.",
            verdict
                .problems
                .iter()
                .map(|problem| format!("  {problem}"))
                .collect::<Vec<_>>()
                .join("\n")
        ))
    }
}

/// The files `bundle.resources` copies into the app, relative to `desktop/`.
fn bundle_resources(config: &str) -> Result<Vec<String>, String> {
    let config: serde_json::Value = serde_json::from_str(config)
        .map_err(|error| format!("{TAURI_CONFIG} is not valid JSON: {error}"))?;
    match config.pointer("/bundle/resources") {
        None => Ok(Vec::new()),
        Some(serde_json::Value::Object(map)) => Ok(map.keys().cloned().collect()),
        Some(serde_json::Value::Array(list)) => list
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("{TAURI_CONFIG}: a bundle resource is not a path"))
            })
            .collect(),
        Some(_) => Err(format!(
            "{TAURI_CONFIG}: bundle.resources has an unknown shape"
        )),
    }
}

fn walk(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        let entries = std::fs::read_dir(&folder)
            .map_err(|error| format!("cannot list {}: {error}", folder.display()))?;
        for entry in entries {
            let entry =
                entry.map_err(|error| format!("cannot list {}: {error}", folder.display()))?;
            let kind = entry
                .file_type()
                .map_err(|error| format!("cannot read {}: {error}", entry.path().display()))?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    Ok(files)
}

pub(crate) struct Verdict {
    pub problems: Vec<String>,
    counts: BTreeMap<Use, usize>,
    reserved: Vec<String>,
}

impl Verdict {
    fn summary(&self, files: usize) -> String {
        let counts = self
            .counts
            .iter()
            .map(|(usage, count)| format!("{count} {}", usage.label()))
            .collect::<Vec<_>>()
            .join(", ");
        let mut text = format!(
            "app hosts: read {files} files; hosts on the list by use: {}",
            if counts.is_empty() {
                "none".into()
            } else {
                counts
            }
        );
        if !self.reserved.is_empty() {
            text.push_str(&format!(
                "\nnames reserved for tests and examples in the shipped app (each listed with its reason): {}",
                self.reserved.join(", ")
            ));
        }
        text
    }

    fn report(&self, found: &BTreeMap<String, BTreeSet<String>>) -> String {
        let mut text = String::from("host\twhere\n");
        for (host, sources) in found {
            let sources = sources.iter().cloned().collect::<Vec<_>>().join(", ");
            text.push_str(&format!("{host}\t{sources}\n"));
        }
        if !self.problems.is_empty() {
            text.push_str("\nproblems\n");
            for problem in &self.problems {
                text.push_str(&format!("{problem}\n"));
            }
        }
        text
    }
}

/// Compares what the scan found with the list.
pub(crate) fn judge(entries: &[Entry], found: &BTreeMap<String, BTreeSet<String>>) -> Verdict {
    let listed: BTreeMap<&str, &Entry> = entries
        .iter()
        .map(|entry| (entry.host.as_str(), entry))
        .collect();
    let mut problems = Vec::new();
    let mut counts = BTreeMap::new();
    let mut reserved = Vec::new();
    for (host, sources) in found {
        let sources = sources.iter().cloned().collect::<Vec<_>>().join(", ");
        match listed.get(host.as_str()) {
            None => problems.push(format!("{host}: not on the list (in {sources})")),
            Some(entry) if entry.usage == Use::NeverShipped => problems.push(format!(
                "{host}: a test or QA host is in the shipped app (in {sources})"
            )),
            Some(entry) => {
                *counts.entry(entry.usage).or_insert(0) += 1;
                if is_reserved(host) {
                    reserved.push(host.clone());
                }
            }
        }
    }
    for entry in entries {
        if entry.usage != Use::NeverShipped && !found.contains_key(&entry.host) {
            problems.push(format!(
                "{}: listed as {}, but the shipped app no longer holds it",
                entry.host,
                entry.usage.label()
            ));
        }
    }
    Verdict {
        problems,
        counts,
        reserved,
    }
}

fn is_reserved(host: &str) -> bool {
    let top = host.rsplit('.').next().unwrap_or(host);
    matches!(top, "test" | "example" | "invalid")
        || host == "example.com"
        || host == "example.net"
        || host == "example.org"
        || host.ends_with(".example.com")
        || host.ends_with(".example.net")
        || host.ends_with(".example.org")
}

fn url_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?i)(?:https?|wss?|ftp)://(\[[0-9a-f:]+\]|[a-z0-9.\-]+)")
            .expect("the URL pattern is valid")
    })
}

fn reserved_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(concat!(
            r"(?:^|[^A-Za-z0-9.\-_/$])",
            r"((?:[a-z0-9\-]+\.)+(?:test|example|invalid)|(?:[a-z0-9\-]+\.)*example\.(?:com|net|org))",
            r"(?:$|[^A-Za-z0-9.\-_(])"
        ))
        .expect("the reserved-name pattern is valid")
    })
}

/// The hosts in `bytes`, read as runs of printable ASCII.
pub(crate) fn extract(bytes: &[u8]) -> BTreeSet<String> {
    let mut hosts = BTreeSet::new();
    for run in bytes
        .split(|byte| !(0x20..=0x7e).contains(byte))
        .filter(|run| run.len() >= MIN_RUN)
    {
        let Ok(text) = std::str::from_utf8(run) else {
            continue;
        };
        // A host can run on into the next constant's scheme, so the search
        // goes on from inside the host, not from the end of the match.
        let mut at = 0;
        while let Some(capture) = url_pattern().captures_at(text, at) {
            let host = capture.get(1).expect("the pattern has one group");
            if let Some(host) = url_host(host.as_str()) {
                hosts.insert(host);
            }
            at = host.start() + 1;
        }
        for capture in reserved_pattern().captures_iter(text) {
            if let Some(host) = normalize(&capture[1]) {
                hosts.insert(host);
            }
        }
    }
    hosts
}

/// The host after a scheme. A binary packs string constants with nothing
/// between them, so a host can run on into the next constant; the last label
/// is then cut back to a top-level name, but only where what follows starts a
/// new URL, or where the name is a reserved one.
pub(crate) fn url_host(raw: &str) -> Option<String> {
    if raw.starts_with('[') {
        return Some(raw.to_ascii_lowercase());
    }
    let raw = raw.trim_end_matches(['.', '-']);
    if let Some(host) = normalize(raw) {
        return Some(host);
    }
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("localhost") && !lower.contains('.') {
        return Some("localhost".into());
    }
    let (head, last) = lower.rsplit_once('.')?;
    let original_last = &raw[raw.len() - last.len()..];
    for cut in (1..last.len()).rev() {
        let top = &last[..cut];
        let rest = &original_last[cut..];
        let next_url = rest.to_ascii_lowercase().starts_with("http")
            || rest.to_ascii_lowercase().starts_with("ws");
        if !(RESERVED_TOP_LABELS.contains(&top) || next_url) {
            continue;
        }
        if let Some(host) = normalize(&format!("{head}.{top}")) {
            return Some(host);
        }
    }
    None
}

/// `host` in lower case when it is a well-formed name under a real or a
/// reserved top-level name, or an IPv4 address; else `None`.
pub(crate) fn normalize(host: &str) -> Option<String> {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host == "localhost" {
        return Some(host);
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() == 4 && labels.iter().all(|label| label.parse::<u8>().is_ok()) {
        return Some(host);
    }
    let well_formed = labels.len() >= 2
        && labels.iter().all(|label| {
            (1..=63).contains(&label.len())
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        });
    if !well_formed {
        return None;
    }
    let top = labels[labels.len() - 1];
    if top.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let known = RESERVED_TOP_LABELS.contains(&top)
        || psl::suffix(host.as_bytes()).is_some_and(|suffix| suffix.is_known());
    known.then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(host: &str, usage: Use) -> Entry {
        Entry {
            host: host.into(),
            usage,
            reason: "a reason".into(),
        }
    }

    fn found(hosts: &[&str]) -> BTreeMap<String, BTreeSet<String>> {
        hosts
            .iter()
            .map(|host| ((*host).to_owned(), BTreeSet::from(["bin".to_owned()])))
            .collect()
    }

    fn hosts(text: &[u8]) -> Vec<String> {
        extract(text).into_iter().collect()
    }

    #[test]
    fn urls_give_their_host() {
        for (text, want) in [
            (
                &b"\0\0https://easylist.to/easylist/easylist.txt\0"[..],
                vec!["easylist.to"],
            ),
            (b"see HTTPS://Api.GitHub.com/repos", vec!["api.github.com"]),
            (b"wss://relay.example.org:443/x", vec!["relay.example.org"]),
            (b"http://127.0.0.1:1420/", vec!["127.0.0.1"]),
            (b"http://[::1]:80/", vec!["[::1]"]),
            (b"ftp://files.example.com/a", vec!["files.example.com"]),
            (b"http://localhost:1420", vec!["localhost"]),
            (
                b"http://www.w3.org/2000/svg\0http://www.w3.org/1999/xlink",
                vec!["www.w3.org"],
            ),
        ] {
            assert_eq!(hosts(text), want, "{}", String::from_utf8_lossy(text));
        }
    }

    #[test]
    fn constants_packed_together_are_cut_apart() {
        assert_eq!(
            hosts(b"https://api.deepseek.comhttps://api.x.ai/v1"),
            vec!["api.deepseek.com", "api.x.ai"]
        );
        assert_eq!(
            hosts(b"connect-src ipc: http://ipc.localhostdefault-src"),
            vec!["ipc.localhost"]
        );
        assert_eq!(hosts(b"http://dummy.testdummy"), vec!["dummy.test"]);
        assert_eq!(
            hosts(b"https://api.x.aihttps://openrouter.ai/api/v1"),
            vec!["api.x.ai", "openrouter.ai"]
        );
        assert_eq!(hosts(b"http://localhostapplication"), vec!["localhost"]);
    }

    #[test]
    fn words_that_only_look_like_hosts_are_dropped() {
        for text in [
            &b"http://www.years and more"[..],
            b"http://www.recent",
            b"http://www.",
            b"http://12.34",
            b"https://-bad-.com",
            b"short",
            b"a plain sentence with no address in it",
        ] {
            assert!(hosts(text).is_empty(), "{}", String::from_utf8_lossy(text));
        }
    }

    #[test]
    fn reserved_names_are_found_without_a_scheme() {
        assert_eq!(hosts(b"\"blocked-ads.test\""), vec!["blocked-ads.test"]);
        assert_eq!(
            hosts(b"||blocked-badware.test^"),
            vec!["blocked-badware.test"]
        );
        assert_eq!(
            hosts(b"origin proxy.example.com:8080"),
            vec!["proxy.example.com"]
        );
        assert_eq!(hosts(b" fixture.invalid "), vec!["fixture.invalid"]);
        // Sentences packed together are not hosts.
        assert!(hosts(b"could not be read or its contents.Invalid bookmark").is_empty());
        assert!(hosts(b"see the Example.Test page").is_empty());
        // A JavaScript call or a path is not a host.
        assert!(hosts(b"return re.test(value) && x").is_empty());
        assert!(hosts(b"open src/fixtures/page.test ").is_empty());
    }

    #[test]
    fn normalize_accepts_hosts_under_real_or_reserved_names() {
        for (host, want) in [
            ("EasyList.to", Some("easylist.to")),
            ("ublockorigin.github.io.", Some("ublockorigin.github.io")),
            ("a.test", Some("a.test")),
            ("router.local", Some("router.local")),
            ("10.0.0.1", Some("10.0.0.1")),
            ("localhost", Some("localhost")),
            ("main.rsx", None),
            ("noperiod", None),
            ("a..b.com", None),
            ("1.2.3", None),
        ] {
            assert_eq!(normalize(host).as_deref(), want, "{host}");
        }
    }

    #[test]
    fn the_verdict_names_new_test_and_stale_hosts() {
        let entries = vec![
            entry("easylist.to", Use::AtRest),
            entry("www.w3.org", Use::Inert),
            entry("gone.example.com", Use::Link),
            entry("blocked-ads.test", Use::NeverShipped),
            entry("not-built.test", Use::NeverShipped),
        ];
        let verdict = judge(
            &entries,
            &found(&[
                "easylist.to",
                "www.w3.org",
                "blocked-ads.test",
                "new.example.org",
            ]),
        );
        assert_eq!(
            verdict.problems,
            vec![
                "blocked-ads.test: a test or QA host is in the shipped app (in bin)",
                "new.example.org: not on the list (in bin)",
                "gone.example.com: listed as link, but the shipped app no longer holds it",
            ]
        );
        assert_eq!(verdict.counts.get(&Use::AtRest), Some(&1));
    }

    #[test]
    fn a_clean_scan_passes_and_names_reserved_hosts() {
        let entries = vec![
            entry("easylist.to", Use::AtRest),
            entry("native-origin.invalid", Use::Inert),
        ];
        let verdict = judge(&entries, &found(&["easylist.to", "native-origin.invalid"]));
        assert!(verdict.problems.is_empty());
        assert_eq!(verdict.reserved, vec!["native-origin.invalid"]);
    }

    #[test]
    fn the_list_needs_reasons_and_plain_hosts_once() {
        let ok = "[[host]]\nhost = \"easylist.to\"\nuse = \"at-rest\"\nreason = \"lists\"\n";
        assert_eq!(parse(ok).unwrap().len(), 1);
        for (bad, want) in [
            (ok.replace("\"lists\"", "\" \""), "gives no reason"),
            (
                ok.replace("easylist.to", "https://easylist.to"),
                "not a host",
            ),
            (ok.replace("easylist.to", "EasyList.to"), "not a host"),
            (format!("{ok}{ok}"), "listed twice"),
            (ok.replace("at-rest", "sometimes"), "not valid"),
            (format!("{ok}extra = 1\n"), "not valid"),
        ] {
            let error = parse(&bad).unwrap_err();
            assert!(error.contains(want), "{error}");
        }
    }

    #[test]
    fn the_at_rest_hosts_match_the_quiet_run() {
        let at_rest = parse_at_rest(
            r#"{"$comment": "x", "hosts": [{"host": "easylist.to", "ports": [443], "reason": "lists"}]}"#,
        )
        .unwrap();
        assert!(compare_at_rest(&[entry("easylist.to", Use::AtRest)], &at_rest).is_empty());
        let problems = compare_at_rest(
            &[
                entry("easylist.to", Use::Link),
                entry("ads.example.com", Use::AtRest),
            ],
            &at_rest,
        );
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(
            parse_at_rest(r#"{"hosts": [{"host": "a.com", "ports": [], "reason": "r"}]}"#).is_err()
        );
    }

    #[test]
    fn bundle_resources_are_read_in_both_shapes() {
        assert_eq!(
            bundle_resources(r#"{"bundle": {"resources": {"../LICENSE": "licenses/MPL.txt"}}}"#)
                .unwrap(),
            vec!["../LICENSE"]
        );
        assert_eq!(
            bundle_resources(r#"{"bundle": {"resources": ["../NOTICE"]}}"#).unwrap(),
            vec!["../NOTICE"]
        );
        assert!(bundle_resources(r#"{"bundle": {}}"#).unwrap().is_empty());
    }

    #[test]
    fn the_cookie_list_host_is_named_on_the_page_once_its_updater_runs() {
        let host = "secure.fanboy.co.nz";
        let page_naming = "<code>secure.fanboy.co.nz</code>";
        // (case, updater started, page text, the host's use, problem expected)
        let cases = [
            (
                "today: not started, listed as inert",
                false,
                "",
                Use::Inert,
                None,
            ),
            (
                "not started, but listed as contacted",
                false,
                "",
                Use::OnAction,
                Some("nothing starts"),
            ),
            (
                "started, named on the page, on action",
                true,
                page_naming,
                Use::OnAction,
                None,
            ),
            (
                "started without the page naming it",
                true,
                "",
                Use::OnAction,
                Some("docs/privacy.html"),
            ),
            (
                "started, named, but still listed as inert",
                true,
                page_naming,
                Use::Inert,
                Some("on-action"),
            ),
        ];
        for (case, started, page, usage, want) in cases {
            let problems = optional_list_problems(started, host, page, &[entry(host, usage)]);
            match want {
                None => assert!(problems.is_empty(), "{case}: {problems:?}"),
                Some(want) => assert!(
                    problems.iter().any(|problem| problem.contains(want)),
                    "{case}: {problems:?}"
                ),
            }
        }
        // A host missing from the list is a problem too.
        assert!(!optional_list_problems(false, host, "", &[]).is_empty());
    }

    #[test]
    fn the_cookie_list_host_and_its_updater_are_read_from_the_code() {
        assert_eq!(
            optional_list_host(
                r#"Self::EasyListCookie => "https://secure.fanboy.co.nz/fanboy-cookiemonster.txt","#
            )
            .as_deref(),
            Some("secure.fanboy.co.nz")
        );
        assert_eq!(optional_list_host("no address here"), None);
        assert!(starts_optional_updater(
            "    let service = ManagedBlocker::with_optional_updates(\n"
        ));
        assert!(!starts_optional_updater(
            "//! (`ManagedBlocker::with_optional_updates`) is not started here yet.\n"
        ));
        assert!(!starts_optional_updater(
            "// ManagedBlocker::with_optional_updates(seed)\n"
        ));
    }

    #[test]
    fn the_checked_in_lists_agree() {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        check_lists(&repository).unwrap();
    }
}
