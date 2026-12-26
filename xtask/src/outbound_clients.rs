//! ro's own HTTP clients start from one builder, `ro_public_fetch::outbound`,
//! so the person's proxy setting covers everything ro sends, or nothing is
//! sent. This check fails on any other place that makes a reqwest client:
//! `Client::builder()`, `Client::new()`, `Client::default()`,
//! `ClientBuilder::new()`, `reqwest::get(` or `reqwest::blocking`.
//! `xtask/outbound-clients.toml` names each file that may, with its reason.
//!
//! An applet's requests do not go through reqwest: they end their sockets
//! themselves. Their sockets are made in one file, which dials an outside
//! server only by a route its host chose from the same setting. So in the
//! applets' code ([`dial_scanned`]) this check also fails on a raw dial, a
//! name looked up, a TLS session started, or a direct route chosen, except
//! where a `[[dial]]` entry names the file, what it may do and how many
//! times. The count is exact, so a second dial or a direct fallback added to
//! a listed file fails until a person changes the number. Raw dials and the
//! choice of a route are looked for in all of `desktop/src` too ([`DIALS`]).
//!
//! An honest edit of the applets' code writes the shell's command out as
//! `ro_app::Command` and the setting as `Outbound::app()`, and needs nothing
//! here. One that adds a listed word, an import included, changes that
//! file's count, or adds an entry with its reason, in the same change.
//! The words are matched as Rust reads them, across lines and without
//! comments and strings, so an import under another name still counts: its
//! own line holds the word. It is a guard against a mistake, not against a
//! person who means to pass it.
//!
//! Scanned: tracked and new (not ignored) Rust files under `crates/` and `desktop/`. Not
//! scanned: test code (`#[cfg(test)]` items, `tests/` folders and files
//! named `tests.rs` or `*_tests.rs`), examples, and `xtask/` and
//! `vendor/`, which are tools and reviewed forks outside ro's own code.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Deserialize;

pub(crate) const ALLOW_LIST: &str = "xtask/outbound-clients.toml";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AllowList {
    #[serde(default)]
    allow: Vec<Allow>,
    #[serde(default)]
    dial: Vec<Dial>,
}

/// One file that may make a client of its own, and why.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Allow {
    path: String,
    reason: String,
}

/// One applet file that may dial, what it may do, and why.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Dial {
    path: String,
    /// Entries of [`DIALS`], each with how often the file's shipping code
    /// holds it, exactly.
    may: BTreeMap<String, usize>,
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

/// What reaches a server without the shared builder: a socket, a name looked
/// up, a TLS session, and the choice of an applet's route. Bare words where
/// they can be, so an import counts too. ro's desktop does none of these
/// itself, so they are looked for in all of it: a helper elsewhere that an
/// applet could call is found too.
const DIALS: [&str; 11] = [
    "TcpStream",
    "TcpSocket",
    "UdpSocket",
    "socket2",
    "ToSocketAddrs",
    "to_socket_addrs",
    "lookup_host",
    "ClientConnection",
    "libc::connect",
    "OutsideRoute",
    "OutsideRoute::Direct",
];

/// What the rest of the desktop has good uses for and the applets' code has
/// not: another program, the shared rule's answer taken apart, the client
/// that never uses a proxy, a setting that is not the app's, and an import
/// that hides one of these.
const APPLET_DIALS: [&str; 8] = [
    "Command",
    "Tunnel",
    "::loopback",
    "Outbound::new",
    "Outbound::default",
    "Outbound as",
    "libc::{",
    "libc as",
];

/// Types named `Command` that start no program, by the word before `::`.
const OTHER_COMMANDS: [&str; 2] = ["ro_app", "NSEventModifierFlags"];

pub(crate) fn check(repository: &Path) -> Result<(), String> {
    let source = std::fs::read_to_string(repository.join(ALLOW_LIST))
        .map_err(|error| format!("cannot read {ALLOW_LIST}: {error}"))?;
    let list = parse(&source)?;
    let files = sources(repository)?;
    let dials = scan_dials(&list, &files);
    if !dials.is_empty() {
        return Err(format!(
            "an applet's request is dialed outside the one place that follows the \
             person's proxy setting:\n{}\n\
             Fix: send it with ro_applet::net (Https to the applet's own server; \
             OutsideHttps from the host's outbound rule to any other), so the \
             proxy applies and a SOCKS proxy pauses it. Sockets are made in \
             crates/ro-applet/src/dial.rs. The counts in {ALLOW_LIST} are \
             exact: change one only when the new use follows the setting.",
            listed(&dials)
        ));
    }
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
        listed(&problems)
    ))
}

fn listed(problems: &[String]) -> String {
    problems
        .iter()
        .map(|problem| format!("  {problem}"))
        .collect::<Vec<_>>()
        .join("\n")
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
    let mut seen = BTreeSet::new();
    for entry in &list.dial {
        let path = &entry.path;
        if entry.reason.trim().is_empty() {
            return Err(format!("{ALLOW_LIST} dial entry {path} gives no reason"));
        }
        if !dial_scanned(path) {
            return Err(format!(
                "{ALLOW_LIST} dial entry {path} is not a file this check scans"
            ));
        }
        if !seen.insert(path.as_str()) {
            return Err(format!("{ALLOW_LIST} dial entry {path} is listed twice"));
        }
        for (may, count) in &entry.may {
            if !dials_in(path).contains(&may.as_str()) {
                return Err(format!(
                    "{ALLOW_LIST} dial entry {path} may {may:?}, which this check does not look for there"
                ));
            }
            if *count == 0 {
                return Err(format!(
                    "{ALLOW_LIST} dial entry {path} counts no {may}; leave it out"
                ));
            }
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

/// Whether a path is the applets' shipping code: the shared crate, and each
/// app's glue. On the desktop that is every file or folder named for them.
fn applet_code(path: &str) -> bool {
    scanned(path)
        && (path.starts_with("crates/ro-applet/")
            || path.starts_with("crates/ro-mobile/")
            || path.starts_with("desktop/src/applet")
            || path == "desktop/src/outbound.rs")
}

/// What is looked for in a path.
fn dials_in(path: &str) -> Vec<&'static str> {
    if applet_code(path) {
        [&DIALS[..], &APPLET_DIALS[..]].concat()
    } else if scanned(path) && path.starts_with("desktop/src/") {
        DIALS.to_vec()
    } else {
        Vec::new()
    }
}

/// Whether anything is looked for in a path.
pub(crate) fn dial_scanned(path: &str) -> bool {
    !dials_in(path).is_empty()
}

/// Every dial in the applets' code that the list does not count, and every
/// one the list counts that is not there.
pub(crate) fn scan_dials(list: &AllowList, files: &[Source]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut seen = BTreeSet::new();
    for file in files.iter().filter(|file| dial_scanned(&file.path)) {
        seen.insert(file.path.as_str());
        let code = production(&file.text);
        let entry = list.dial.iter().find(|entry| entry.path == file.path);
        for pattern in dials_in(&file.path) {
            let found = if pattern == "Command" {
                programs(&code)
            } else {
                uses(&code, pattern)
            };
            let allowed = entry
                .and_then(|entry| entry.may.get(pattern))
                .copied()
                .unwrap_or(0);
            if found.len() == allowed {
                continue;
            }
            let lines: BTreeSet<usize> = found.iter().copied().collect();
            let lines: Vec<String> = lines.iter().map(usize::to_string).collect();
            let place = if lines.is_empty() {
                String::new()
            } else {
                format!(" (line {})", lines.join(", "))
            };
            problems.push(format!(
                "{}: {pattern} is there {} times, and {ALLOW_LIST} counts {allowed}{place}",
                file.path,
                found.len()
            ));
        }
    }
    for entry in &list.dial {
        if !seen.contains(entry.path.as_str()) {
            problems.push(format!(
                "{ALLOW_LIST} has a dial entry for {}, which is not there",
                entry.path
            ));
        }
    }
    problems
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
    let code = production(text);
    let lines: BTreeSet<usize> = PATTERNS
        .iter()
        .flat_map(|pattern| uses(&code, pattern))
        .collect();
    text.lines()
        .enumerate()
        .filter(|(index, _)| lines.contains(&(index + 1)))
        .map(|(index, line)| (index + 1, line.trim().to_owned()))
        .collect()
}

/// The line of each use of `pattern` in `code`: the same words and signs in
/// a row, so not the end of a longer name such as `LeadClient::new(`.
fn uses(code: &[Token<'_>], pattern: &str) -> Vec<usize> {
    let pattern = tokens(pattern);
    code.windows(pattern.len())
        .filter(|part| part.iter().zip(&pattern).all(|(a, b)| a.text == b.text))
        .map(|part| part[0].line)
        .collect()
}

/// The line of each `Command` that may be another program's: every one but
/// those written out as one of [`OTHER_COMMANDS`].
fn programs(code: &[Token<'_>]) -> Vec<usize> {
    let other = |at: usize| {
        at >= 2 && code[at - 1].text == "::" && OTHER_COMMANDS.contains(&code[at - 2].text)
    };
    code.iter()
        .enumerate()
        .filter(|(at, token)| token.text == "Command" && !other(*at))
        .map(|(_, token)| token.line)
        .collect()
}

/// One word or sign of Rust code: a name, a number, `::`, or one character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Token<'a> {
    line: usize,
    text: &'a str,
}

/// The words and signs of `text` without its comments, strings and
/// character literals. `r#name` is `name`.
fn tokens(text: &str) -> Vec<Token<'_>> {
    let bytes = text.as_bytes();
    let word = |at: usize| {
        bytes
            .get(at)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_' || !byte.is_ascii())
    };
    let mut found = Vec::new();
    let mut line = 1;
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        let end = match bytes[at] {
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                text[at..].find('\n').map_or(bytes.len(), |end| at + end)
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => comment_end(bytes, at),
            b'"' => string_end(bytes, at),
            b'\'' => character_end(text, at),
            _ if word(at) => {
                while word(at) {
                    at += 1;
                }
                let hashes = bytes[at..].iter().take_while(|byte| **byte == b'#').count();
                let raw = matches!(&text[start..at], "r" | "br" | "cr");
                if raw && bytes.get(at + hashes) == Some(&b'"') {
                    let close = format!("\"{}", "#".repeat(hashes));
                    let body = at + hashes + 1;
                    text[body..]
                        .find(&close)
                        .map_or(bytes.len(), |end| body + end + close.len())
                } else if raw && hashes == 1 && word(at + 1) {
                    // `r#name`: the name comes next.
                    at + 1
                } else {
                    found.push(Token {
                        line,
                        text: &text[start..at],
                    });
                    at
                }
            }
            byte if byte.is_ascii_whitespace() => at + 1,
            _ => {
                let end = if text[at..].starts_with("::") {
                    at + 2
                } else {
                    at + 1
                };
                found.push(Token {
                    line,
                    text: &text[at..end],
                });
                end
            }
        };
        line += bytes[start..end]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count();
        at = end;
    }
    found
}

/// The end of the block comment at `at`; they nest.
fn comment_end(bytes: &[u8], mut at: usize) -> usize {
    let mut depth = 0;
    while at < bytes.len() {
        match (bytes[at], bytes.get(at + 1)) {
            (b'/', Some(b'*')) => {
                depth += 1;
                at += 2;
            }
            (b'*', Some(b'/')) => {
                depth -= 1;
                at += 2;
                if depth == 0 {
                    return at;
                }
            }
            _ => at += 1,
        }
    }
    bytes.len()
}

/// The end of the string that opens at `at`.
fn string_end(bytes: &[u8], at: usize) -> usize {
    let mut at = at + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'"' => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

/// The end of the character literal at `at`, or of the quote alone when it
/// opens a lifetime.
fn character_end(text: &str, at: usize) -> usize {
    let mut characters = text[at + 1..].char_indices();
    match characters.next() {
        // The escaped character is never the end: `'\''`.
        Some((_, '\\')) => {
            characters.next();
            characters
                .find(|(_, character)| *character == '\'')
                .map_or(text.len(), |(end, _)| at + 1 + end + 1)
        }
        Some(_) => match characters.next() {
            Some((end, '\'')) => at + 1 + end + 1,
            _ => at + 1,
        },
        None => at + 1,
    }
}

/// [`tokens`] without the items only a test build has.
fn production(text: &str) -> Vec<Token<'_>> {
    let all = tokens(text);
    let mut kept = Vec::new();
    let mut at = 0;
    while at < all.len() {
        if test_only(&all[at..]) {
            at = item_end(&all, at);
        } else {
            kept.push(all[at]);
            at += 1;
        }
    }
    kept
}

fn starts_with(code: &[Token<'_>], words: &[&str]) -> bool {
    code.len() >= words.len()
        && code
            .iter()
            .zip(words)
            .all(|(token, word)| token.text == *word)
}

/// Whether `#[cfg(test)]` or `#[cfg(all(test, …))]` comes next.
fn test_only(code: &[Token<'_>]) -> bool {
    starts_with(code, &["#", "[", "cfg", "(", "test", ")", "]"])
        || starts_with(code, &["#", "[", "cfg", "(", "all", "(", "test"])
}

/// The end of what the attribute at `at` gates: after its closing brace, its
/// `;` or its `,` (a field, a variant or an arm), or where the code around
/// it ends. When in doubt it ends early, and the rest is looked at.
fn item_end(all: &[Token<'_>], mut at: usize) -> usize {
    while starts_with(&all[at..], &["#", "["]) {
        at = group_end(all, at + 1);
    }
    // `pub` or `pub(crate)` says nothing: a field may have it, and an item.
    let mut named = at;
    if all.get(named).is_some_and(|token| token.text == "pub") {
        named += 1;
        if all.get(named).is_some_and(|token| token.text == "(") {
            named = group_end(all, named);
        }
    }
    // `union: u8,` is a field, whatever its name.
    let field = all.get(named + 1).is_some_and(|token| token.text == ":");
    let listed = all.get(named).is_some_and(|first| {
        field
            || !matches!(
                first.text,
                "async"
                    | "const"
                    | "enum"
                    | "extern"
                    | "fn"
                    | "impl"
                    | "macro_rules"
                    | "mod"
                    | "static"
                    | "struct"
                    | "trait"
                    | "type"
                    | "union"
                    | "unsafe"
                    | "use"
            )
    });
    while let Some(token) = all.get(at) {
        match token.text {
            "{" => return group_end(all, at),
            "(" | "[" => at = group_end(all, at),
            ")" | "]" | "}" => return at,
            ";" => return at + 1,
            "," if listed => return at + 1,
            _ => at += 1,
        }
    }
    at
}

/// After the bracket that closes the one at `at`.
fn group_end(all: &[Token<'_>], mut at: usize) -> usize {
    let mut depth = 0;
    while let Some(token) = all.get(at) {
        at += 1;
        match token.text {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth -= 1;
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
    }
    at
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
