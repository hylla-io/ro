//! The rename guard: the old project name stays out of every tracked path and
//! line, except the licence notices, credits and guard strings that
//! `xtask/name-guard.toml` keeps, each with its reason. The word itself is
//! data in that file, so this check can be tested with any word.

use std::collections::BTreeSet;
use std::path::Path;

use serde::Deserialize;

/// The keep list, relative to the repository root. It is the one file the
/// scan skips: it has to hold the word to name the lines it keeps.
pub(crate) const KEEP_LIST: &str = "xtask/name-guard.toml";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct KeepList {
    word: String,
    #[serde(default)]
    keep: Vec<Keep>,
}

/// One line the word may stay on: in `path`, a line exactly `line`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Keep {
    path: String,
    line: String,
    reason: String,
}

/// A tracked file: its path from the root and what it holds (for a
/// symbolic link, its target).
pub(crate) struct Tracked {
    pub path: String,
    pub bytes: Vec<u8>,
}

pub(crate) fn check(repository: &Path) -> Result<(), String> {
    let source = std::fs::read_to_string(repository.join(KEEP_LIST))
        .map_err(|error| format!("cannot read {KEEP_LIST}: {error}"))?;
    let keep = parse(&source)?;
    let files = tracked_files(repository)?;
    let problems = scan(&keep, &files);
    if problems.is_empty() {
        return Ok(());
    }
    Err(format!(
        "the old name \"{}\" is still in the tree:\n{}\n\
         Fix: say ro instead, and rename a path that holds the word. Only a \
         licence notice, a credit or a guard string may keep it: add its path, \
         its exact line and the reason to {KEEP_LIST}. An entry that no longer \
         matches a line is removed from {KEEP_LIST}.",
        keep.word,
        problems
            .iter()
            .map(|problem| format!("  {problem}"))
            .collect::<Vec<_>>()
            .join("\n")
    ))
}

pub(crate) fn parse(source: &str) -> Result<KeepList, String> {
    let list: KeepList =
        toml::from_str(source).map_err(|error| format!("{KEEP_LIST} is not valid: {error}"))?;
    let word = list.word.to_ascii_lowercase();
    if word.len() < 3 || !word.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return Err(format!(
            "{KEEP_LIST}: the word must be at least three ASCII letters or digits"
        ));
    }
    let mut seen = BTreeSet::new();
    for entry in &list.keep {
        let at = format!("{KEEP_LIST} entry {}: {:?}", entry.path, entry.line);
        if entry.reason.trim().is_empty() {
            return Err(format!("{at} gives no reason"));
        }
        if !contains_word(entry.line.as_bytes(), &word) {
            return Err(format!("{at} does not hold the word, so it keeps nothing"));
        }
        if !seen.insert((entry.path.as_str(), entry.line.as_str())) {
            return Err(format!("{at} is listed twice"));
        }
    }
    Ok(KeepList {
        word,
        keep: list.keep,
    })
}

/// Every place the word is that the list does not keep, and every entry that
/// keeps nothing, in file order.
pub(crate) fn scan(list: &KeepList, files: &[Tracked]) -> Vec<String> {
    let mut used = vec![false; list.keep.len()];
    let mut problems = Vec::new();
    for file in files {
        if file.path == KEEP_LIST {
            continue;
        }
        if contains_word(file.path.as_bytes(), &list.word) {
            problems.push(format!("{}: the path holds the word", file.path));
        }
        for (index, raw) in file.bytes.split(|&byte| byte == b'\n').enumerate() {
            if !contains_word(raw, &list.word) {
                continue;
            }
            let line = String::from_utf8_lossy(raw.strip_suffix(b"\r").unwrap_or(raw));
            let kept = list
                .keep
                .iter()
                .position(|entry| entry.path == file.path && entry.line == line);
            match kept {
                Some(entry) => used[entry] = true,
                None => problems.push(format!("{}:{}: {}", file.path, index + 1, line.trim())),
            }
        }
    }
    for (entry, used) in list.keep.iter().zip(used) {
        if !used {
            problems.push(format!(
                "{KEEP_LIST} keeps {:?} in {}, but no such line is there",
                entry.line, entry.path
            ));
        }
    }
    problems
}

fn contains_word(haystack: &[u8], lower_word: &str) -> bool {
    let word = lower_word.as_bytes();
    haystack
        .windows(word.len())
        .any(|window| window.eq_ignore_ascii_case(word))
}

/// The files git tracks, as they are in the working tree. A tracked file that
/// is gone, or a submodule, holds nothing to read.
fn tracked_files(repository: &Path) -> Result<Vec<Tracked>, String> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(repository)
        .args(["ls-files", "--cached", "-z"])
        .output()
        .map_err(|error| format!("the name check cannot run git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "the name check cannot list the tracked files: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let mut files = Vec::new();
    for path in output.stdout.split(|&byte| byte == 0) {
        if path.is_empty() {
            continue;
        }
        let path = String::from_utf8(path.to_vec())
            .map_err(|_| "the name check got a path that is not UTF-8".to_owned())?;
        let full = repository.join(&path);
        let Ok(metadata) = std::fs::symlink_metadata(&full) else {
            files.push(Tracked {
                path,
                bytes: Vec::new(),
            });
            continue;
        };
        let bytes = if metadata.file_type().is_symlink() {
            std::fs::read_link(&full)
                .map_err(|error| format!("cannot read the link {path}: {error}"))?
                .to_string_lossy()
                .into_owned()
                .into_bytes()
        } else if metadata.is_file() {
            std::fs::read(&full).map_err(|error| format!("cannot read {path}: {error}"))?
        } else {
            Vec::new()
        };
        files.push(Tracked { path, bytes });
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(entries: &str) -> KeepList {
        parse(&format!("word = \"Oldname\"\n{entries}")).unwrap()
    }

    fn file(path: &str, text: &str) -> Tracked {
        Tracked {
            path: path.into(),
            bytes: text.as_bytes().to_vec(),
        }
    }

    const CREDIT: &str = r#"
[[keep]]
path = "NOTICE"
line = "ro is a fork of Oldname."
reason = "credit"
"#;

    #[test]
    fn a_tree_without_the_word_or_with_only_kept_lines_passes() {
        let files = [
            file("README.md", "ro\nNo old names here.\n"),
            file("NOTICE", "ro\r\nro is a fork of Oldname.\r\n"),
        ];
        assert_eq!(scan(&list(CREDIT), &files), Vec::<String>::new());
    }

    #[test]
    fn a_planted_word_in_any_case_fails_with_its_file_and_line() {
        let files = [
            file("NOTICE", "ro is a fork of Oldname."),
            file(
                "src/lib.rs",
                "fn a() {}\n// the OLDNAME way\nlet x = \"oldname-sync\";\n",
            ),
            file("docs/a.md", "said oLdNaMe once"),
        ];
        assert_eq!(
            scan(&list(CREDIT), &files),
            [
                "src/lib.rs:2: // the OLDNAME way",
                "src/lib.rs:3: let x = \"oldname-sync\";",
                "docs/a.md:1: said oLdNaMe once",
            ]
        );
    }

    #[test]
    fn a_kept_line_is_kept_only_in_its_own_file_and_only_word_for_word() {
        let files = [
            file(
                "NOTICE",
                "ro is a fork of Oldname.\nro is a fork of Oldname!",
            ),
            file("README.md", "ro is a fork of Oldname."),
        ];
        assert_eq!(
            scan(&list(CREDIT), &files),
            [
                "NOTICE:2: ro is a fork of Oldname!",
                "README.md:1: ro is a fork of Oldname.",
            ]
        );
    }

    #[test]
    fn a_path_that_holds_the_word_fails() {
        let files = [file("crates/oldname-core/src/lib.rs", "")];
        assert_eq!(
            scan(&list(""), &files),
            ["crates/oldname-core/src/lib.rs: the path holds the word"]
        );
    }

    #[test]
    fn an_entry_that_matches_no_line_fails_so_the_list_cannot_rot() {
        let problems = scan(&list(CREDIT), &[file("NOTICE", "ro is its own.")]);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("no such line"), "{problems:?}");
        assert_eq!(scan(&list(CREDIT), &[]).len(), 1, "a file that is gone too");
    }

    #[test]
    fn the_keep_list_itself_is_not_scanned() {
        let files = [file(KEEP_LIST, "word = \"oldname\"")];
        assert!(scan(&list(""), &files).is_empty());
    }

    #[test]
    fn a_bad_keep_list_is_refused() {
        for (source, expected) in [
            ("word = \"ro\"", "three"),
            ("word = \"old name\"", "three"),
            (
                "word = \"oldname\"\n[[keep]]\npath = \"a\"\nline = \"Oldname\"\nreason = \" \"",
                "no reason",
            ),
            (
                "word = \"oldname\"\n[[keep]]\npath = \"a\"\nline = \"ro\"\nreason = \"x\"",
                "keeps nothing",
            ),
            (
                "word = \"oldname\"\n[[keep]]\npath = \"a\"\nline = \"Oldname\"\nreason = \"x\"\n[[keep]]\npath = \"a\"\nline = \"Oldname\"\nreason = \"y\"",
                "twice",
            ),
            ("word = \"oldname\"\nother = 1", "not valid"),
        ] {
            let error = parse(source).unwrap_err();
            assert!(error.contains(expected), "{source}: {error}");
        }
    }

    #[test]
    fn a_scratch_repository_passes_clean_and_fails_once_the_word_is_planted() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .arg("-C")
                .arg(root)
                .args(args)
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?}");
        };
        git(&["init", "--quiet"]);
        std::fs::create_dir_all(root.join("xtask")).unwrap();
        std::fs::write(
            root.join(KEEP_LIST),
            format!("word = \"oldname\"\n{CREDIT}"),
        )
        .unwrap();
        std::fs::write(root.join("NOTICE"), "ro is a fork of Oldname.\n").unwrap();
        std::fs::write(root.join("README.md"), "ro\n").unwrap();
        git(&["add", "."]);
        assert_eq!(check(root), Ok(()));

        std::fs::write(root.join("README.md"), "ro, once Oldname\n").unwrap();
        let error = check(root).unwrap_err();
        assert!(error.contains("README.md:1: ro, once Oldname"), "{error}");
        assert!(error.contains(KEEP_LIST), "the message says how to fix it");

        std::fs::write(root.join("README.md"), "ro\n").unwrap();
        std::fs::write(root.join("NOTICE"), "ro\n").unwrap();
        let error = check(root).unwrap_err();
        assert!(error.contains("no such line"), "{error}");
    }
}
