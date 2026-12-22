//! `cargo xtask check-privacy-surface`: what the apps ask the system for,
//! held against `xtask/privacy-surface.toml`. It compares the Mac app's
//! usage-description keys (`desktop/Info.plist`) and entitlements
//! (`desktop/Entitlements.plist`), and the phone app's usage-description keys
//! (its Info.plist and the `project.yml` that regenerates it), entitlements
//! and privacy manifest (`PrivacyInfo.xcprivacy`). A change to any of them
//! fails with a diff until the expected file changes with it, in the same
//! review. It reads only files in the tree, so it runs on every change.
//!
//! Only the keys of the usage descriptions are compared: the sentences are
//! person-facing copy, reviewed as copy.

use std::collections::BTreeMap;
use std::path::Path;

pub(crate) const EXPECTED: &str = "xtask/privacy-surface.toml";
const MAC_INFO: &str = "desktop/Info.plist";
const MAC_ENTITLEMENTS: &str = "desktop/Entitlements.plist";
const MAC_TAURI_CONFIG: &str = "desktop/tauri.macos.conf.json";
const IOS_INFO: &str = "crates/ro-mobile/gen/apple/ro-mobile_iOS/Info.plist";
const IOS_PROJECT: &str = "crates/ro-mobile/gen/apple/project.yml";
const IOS_ENTITLEMENTS: &str =
    "crates/ro-mobile/gen/apple/ro-mobile_iOS/ro-mobile_iOS.entitlements";
const IOS_PRIVACY_MANIFEST: &str = "crates/ro-mobile/gen/apple/ro-mobile_iOS/PrivacyInfo.xcprivacy";

/// A property-list value, or the same shape read from TOML.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Bool(bool),
    Integer(i64),
    String(String),
    Array(Vec<Value>),
    Dict(BTreeMap<String, Value>),
}

pub(crate) fn check(repository: &Path) -> Result<(), String> {
    let read = |relative: &str| {
        std::fs::read_to_string(repository.join(relative))
            .map_err(|error| format!("cannot read {relative}: {error}"))
    };
    let expected = from_toml(&read(EXPECTED)?)?;
    let found = surface(&Files {
        mac_info: &read(MAC_INFO)?,
        mac_entitlements: &read(MAC_ENTITLEMENTS)?,
        mac_tauri_config: &read(MAC_TAURI_CONFIG)?,
        ios_info: &read(IOS_INFO)?,
        ios_project: &read(IOS_PROJECT)?,
        ios_entitlements: &read(IOS_ENTITLEMENTS)?,
        ios_privacy_manifest: &read(IOS_PRIVACY_MANIFEST)?,
    })?;
    let diff = diff(&expected, &found);
    if diff.is_empty() {
        return Ok(());
    }
    Err(format!(
        "what the apps ask the system for changed:\n{}\n\
         (- expected in {EXPECTED}, + found in the app files)\n\
         Fix: if the change is meant, update {EXPECTED} in the same change, so \
         the review sees it. Then check that the privacy page still tells the \
         truth.",
        diff.join("\n")
    ))
}

pub(crate) struct Files<'a> {
    pub mac_info: &'a str,
    pub mac_entitlements: &'a str,
    pub mac_tauri_config: &'a str,
    pub ios_info: &'a str,
    pub ios_project: &'a str,
    pub ios_entitlements: &'a str,
    pub ios_privacy_manifest: &'a str,
}

/// The surface as one tree, shaped like the expected file.
pub(crate) fn surface(files: &Files<'_>) -> Result<BTreeMap<String, Value>, String> {
    let config: serde_json::Value = serde_json::from_str(files.mac_tauri_config)
        .map_err(|error| format!("{MAC_TAURI_CONFIG} is not valid JSON: {error}"))?;
    let named = config
        .pointer("/bundle/macOS/entitlements")
        .and_then(serde_json::Value::as_str);
    if named != Some("Entitlements.plist") {
        return Err(format!(
            "{MAC_TAURI_CONFIG} must sign the app with Entitlements.plist (the file this check reads); it names {named:?}"
        ));
    }
    let ios_info = parse_plist(files.ios_info).map_err(|error| format!("{IOS_INFO}: {error}"))?;
    let ios_keys = usage_keys(&ios_info);
    let project_keys = project_usage_keys(files.ios_project);
    if ios_keys != project_keys {
        return Err(format!(
            "{IOS_PROJECT} and {IOS_INFO} name different usage descriptions: {project_keys:?} and {ios_keys:?}; regenerate the project so they match"
        ));
    }
    let mac_info = parse_plist(files.mac_info).map_err(|error| format!("{MAC_INFO}: {error}"))?;
    let mac = BTreeMap::from([
        (
            "usage_descriptions".to_owned(),
            keys_value(usage_keys(&mac_info)),
        ),
        (
            "entitlements".to_owned(),
            parse_plist(files.mac_entitlements)
                .map_err(|error| format!("{MAC_ENTITLEMENTS}: {error}"))?,
        ),
    ]);
    let ios = BTreeMap::from([
        ("usage_descriptions".to_owned(), keys_value(ios_keys)),
        (
            "entitlements".to_owned(),
            parse_plist(files.ios_entitlements)
                .map_err(|error| format!("{IOS_ENTITLEMENTS}: {error}"))?,
        ),
        (
            "privacy_manifest".to_owned(),
            parse_plist(files.ios_privacy_manifest)
                .map_err(|error| format!("{IOS_PRIVACY_MANIFEST}: {error}"))?,
        ),
    ]);
    Ok(BTreeMap::from([
        ("mac".to_owned(), Value::Dict(mac)),
        ("ios".to_owned(), Value::Dict(ios)),
    ]))
}

fn keys_value(keys: Vec<String>) -> Value {
    Value::Array(keys.into_iter().map(Value::String).collect())
}

fn usage_keys(info: &Value) -> Vec<String> {
    let Value::Dict(map) = info else {
        return Vec::new();
    };
    map.keys()
        .filter(|key| is_usage_key(key))
        .cloned()
        .collect()
}

fn is_usage_key(key: &str) -> bool {
    key.starts_with("NS") && key.ends_with("UsageDescription")
}

/// The usage-description keys XcodeGen writes into the Info.plist, as
/// `NSCameraUsageDescription: text` lines.
fn project_usage_keys(project: &str) -> Vec<String> {
    let mut keys: Vec<String> = project
        .lines()
        .filter_map(|line| line.trim_start().split_once(':'))
        .map(|(key, _)| key.trim())
        .filter(|key| is_usage_key(key))
        .map(str::to_owned)
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

pub(crate) fn from_toml(source: &str) -> Result<BTreeMap<String, Value>, String> {
    let table: toml::Table =
        toml::from_str(source).map_err(|error| format!("{EXPECTED} is not valid: {error}"))?;
    match toml_value(toml::Value::Table(table))? {
        Value::Dict(map) => Ok(map),
        _ => Err(format!("{EXPECTED} must be a table")),
    }
}

fn toml_value(value: toml::Value) -> Result<Value, String> {
    Ok(match value {
        toml::Value::Boolean(value) => Value::Bool(value),
        toml::Value::Integer(value) => Value::Integer(value),
        toml::Value::String(value) => Value::String(value),
        toml::Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(toml_value)
                .collect::<Result<_, _>>()?,
        ),
        toml::Value::Table(table) => Value::Dict(
            table
                .into_iter()
                .map(|(key, value)| Ok((key, toml_value(value)?)))
                .collect::<Result<_, String>>()?,
        ),
        other => {
            return Err(format!(
                "{EXPECTED}: {other} has a type a plist check cannot hold"
            ))
        }
    })
}

/// Both trees as `path = value` lines; the lines only one side has, marked
/// `-` (expected) and `+` (found), in path order.
pub(crate) fn diff(
    expected: &BTreeMap<String, Value>,
    found: &BTreeMap<String, Value>,
) -> Vec<String> {
    let mut left = Vec::new();
    let mut right = Vec::new();
    flatten("", &Value::Dict(expected.clone()), &mut left);
    flatten("", &Value::Dict(found.clone()), &mut right);
    let mut lines: Vec<(String, char)> = Vec::new();
    for line in &left {
        if !right.contains(line) {
            lines.push((line.clone(), '-'));
        }
    }
    for line in &right {
        if !left.contains(line) {
            lines.push((line.clone(), '+'));
        }
    }
    lines.sort();
    lines
        .into_iter()
        .map(|(line, mark)| format!("  {mark} {line}"))
        .collect()
}

fn flatten(path: &str, value: &Value, out: &mut Vec<String>) {
    let join = |key: &str| {
        if path.is_empty() {
            key.to_owned()
        } else {
            format!("{path}.{key}")
        }
    };
    match value {
        Value::Dict(map) if map.is_empty() => out.push(format!("{path} = {{}}")),
        Value::Dict(map) => {
            for (key, value) in map {
                flatten(&join(key), value, out);
            }
        }
        Value::Array(items) if items.is_empty() => out.push(format!("{path} = []")),
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                flatten(&format!("{path}[{index}]"), item, out);
            }
        }
        Value::Bool(value) => out.push(format!("{path} = {value}")),
        Value::Integer(value) => out.push(format!("{path} = {value}")),
        Value::String(value) => out.push(format!("{path} = {value:?}")),
    }
}

/// An XML property list: the `<plist>` element's one value. Dates, reals
/// and data are kept as their text.
pub(crate) fn parse_plist(source: &str) -> Result<Value, String> {
    let mut reader = Reader { rest: source };
    reader.skip_prolog()?;
    reader.expect_open("plist")?;
    let value = reader.value()?;
    reader.skip_misc();
    reader.expect_close("plist")?;
    reader.skip_misc();
    if !reader.rest.is_empty() {
        return Err("text after </plist>".into());
    }
    Ok(value)
}

struct Reader<'a> {
    rest: &'a str,
}

enum Tag<'a> {
    Open(&'a str),
    Empty(&'a str),
    Close(&'a str),
}

impl<'a> Reader<'a> {
    fn skip_misc(&mut self) {
        loop {
            self.rest = self.rest.trim_start();
            if let Some(after) = self.rest.strip_prefix("<!--") {
                self.rest = after.split_once("-->").map_or("", |(_, rest)| rest);
            } else {
                return;
            }
        }
    }

    fn skip_prolog(&mut self) -> Result<(), String> {
        loop {
            self.skip_misc();
            if self.rest.starts_with("<?") {
                self.rest = self.rest.split_once("?>").ok_or("unclosed <?")?.1;
            } else if self.rest.starts_with("<!DOCTYPE") {
                self.rest = self.rest.split_once('>').ok_or("unclosed <!DOCTYPE")?.1;
            } else {
                return Ok(());
            }
        }
    }

    fn tag(&mut self) -> Result<Tag<'a>, String> {
        self.skip_misc();
        let body = self.rest.strip_prefix('<').ok_or_else(|| {
            format!(
                "expected a tag at {:?}",
                self.rest.chars().take(20).collect::<String>()
            )
        })?;
        let (inside, rest) = body.split_once('>').ok_or("unclosed tag")?;
        self.rest = rest;
        let name = |text: &'a str| text.split_whitespace().next().unwrap_or("");
        Ok(if let Some(closing) = inside.strip_prefix('/') {
            Tag::Close(name(closing))
        } else if let Some(empty) = inside.strip_suffix('/') {
            Tag::Empty(name(empty))
        } else {
            Tag::Open(name(inside))
        })
    }

    fn expect_open(&mut self, want: &str) -> Result<(), String> {
        match self.tag()? {
            Tag::Open(name) if name == want => Ok(()),
            _ => Err(format!("expected <{want}>")),
        }
    }

    fn expect_close(&mut self, want: &str) -> Result<(), String> {
        match self.tag()? {
            Tag::Close(name) if name == want => Ok(()),
            _ => Err(format!("expected </{want}>")),
        }
    }

    fn text(&mut self, element: &str) -> Result<String, String> {
        let (text, rest) = self
            .rest
            .split_once('<')
            .ok_or_else(|| format!("unclosed <{element}>"))?;
        self.rest = rest;
        let close = format!("/{element}>");
        self.rest = self
            .rest
            .strip_prefix(close.as_str())
            .ok_or_else(|| format!("<{element}> holds markup"))?;
        Ok(unescape(text))
    }

    fn value(&mut self) -> Result<Value, String> {
        match self.tag()? {
            Tag::Empty("true") => Ok(Value::Bool(true)),
            Tag::Empty("false") => Ok(Value::Bool(false)),
            Tag::Empty("dict") => Ok(Value::Dict(BTreeMap::new())),
            Tag::Empty("array") => Ok(Value::Array(Vec::new())),
            Tag::Empty("string") => Ok(Value::String(String::new())),
            Tag::Open("string") => Ok(Value::String(self.text("string")?)),
            Tag::Open(kind @ ("date" | "real" | "data")) => Ok(Value::String(self.text(kind)?)),
            Tag::Open("integer") => {
                let text = self.text("integer")?;
                text.trim()
                    .parse()
                    .map(Value::Integer)
                    .map_err(|_| format!("{text:?} is not an integer"))
            }
            Tag::Open("array") => {
                let mut items = Vec::new();
                loop {
                    self.skip_misc();
                    if self.rest.starts_with("</") {
                        self.expect_close("array")?;
                        return Ok(Value::Array(items));
                    }
                    items.push(self.value()?);
                }
            }
            Tag::Open("dict") => {
                let mut map = BTreeMap::new();
                loop {
                    match self.tag()? {
                        Tag::Close("dict") => return Ok(Value::Dict(map)),
                        Tag::Open("key") => {
                            let key = self.text("key")?;
                            let value = self.value()?;
                            if map.insert(key.clone(), value).is_some() {
                                return Err(format!("key {key} appears twice"));
                            }
                        }
                        _ => {
                            return Err(
                                "a <dict> holds something other than <key> and a value".into()
                            )
                        }
                    }
                }
            }
            Tag::Open(name) | Tag::Empty(name) => Err(format!("unknown element <{name}>")),
            Tag::Close(name) => Err(format!("unexpected </{name}>")),
        }
    }
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let replaced = [
            ("&amp;", '&'),
            ("&lt;", '<'),
            ("&gt;", '>'),
            ("&quot;", '"'),
            ("&apos;", '\''),
        ]
        .into_iter()
        .find(|(entity, _)| rest.starts_with(entity));
        match replaced {
            Some((entity, character)) => {
                out.push(character);
                rest = &rest[entity.len()..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The diff lines as one block, for a test's failure message.
#[cfg(test)]
fn block(lines: &[String]) -> String {
    use std::fmt::Write as _;
    let mut text = String::new();
    for line in lines {
        let _ = writeln!(text, "{line}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n";

    fn plist(body: &str) -> String {
        format!("{HEAD}<plist version=\"1.0\">\n{body}\n</plist>\n")
    }

    const MAC_INFO_FIXTURE: &str = "<dict>\n  <!-- a comment -->\n  <key>NSCameraUsageDescription</key>\n  <string>ro uses the camera &amp; more.</string>\n  <key>LSEnvironment</key>\n  <dict><key>MallocLargeCache</key><string>0</string></dict>\n</dict>";
    const ENTITLEMENTS_FIXTURE: &str =
        "<dict>\n\t<key>com.apple.security.device.camera</key>\n\t<true/>\n</dict>";
    const MANIFEST_FIXTURE: &str = "<dict>\n\t<key>NSPrivacyTracking</key>\n\t<false/>\n\t<key>NSPrivacyTrackingDomains</key>\n\t<array/>\n\t<key>NSPrivacyAccessedAPITypes</key>\n\t<array>\n\t\t<dict>\n\t\t\t<key>NSPrivacyAccessedAPIType</key>\n\t\t\t<string>NSPrivacyAccessedAPICategoryFileTimestamp</string>\n\t\t\t<key>NSPrivacyAccessedAPITypeReasons</key>\n\t\t\t<array>\n\t\t\t\t<string>C617.1</string>\n\t\t\t</array>\n\t\t</dict>\n\t</array>\n</dict>";
    const IOS_INFO_FIXTURE: &str = "<dict>\n\t<key>NSMicrophoneUsageDescription</key>\n\t<string>A website wants the microphone.</string>\n\t<key>CFBundleVersion</key>\n\t<string>0.1.0</string>\n</dict>";
    const PROJECT_FIXTURE: &str = "targets:\n  app:\n    info:\n      properties:\n        NSMicrophoneUsageDescription: A website wants the microphone.\n        CFBundleVersion: 0.1.0\n";
    const TAURI_FIXTURE: &str = r#"{"bundle": {"macOS": {"entitlements": "Entitlements.plist"}}}"#;

    const EXPECTED_FIXTURE: &str = r#"
[mac]
usage_descriptions = ["NSCameraUsageDescription"]
[mac.entitlements]
"com.apple.security.device.camera" = true

[ios]
usage_descriptions = ["NSMicrophoneUsageDescription"]
entitlements = {}
[ios.privacy_manifest]
NSPrivacyTracking = false
NSPrivacyTrackingDomains = []
[[ios.privacy_manifest.NSPrivacyAccessedAPITypes]]
NSPrivacyAccessedAPIType = "NSPrivacyAccessedAPICategoryFileTimestamp"
NSPrivacyAccessedAPITypeReasons = ["C617.1"]
"#;

    struct Owned {
        mac_info: String,
        mac_entitlements: String,
        ios_info: String,
        ios_entitlements: String,
        manifest: String,
        project: String,
        tauri: String,
    }

    impl Owned {
        fn fixture() -> Self {
            Owned {
                mac_info: plist(MAC_INFO_FIXTURE),
                mac_entitlements: plist(ENTITLEMENTS_FIXTURE),
                ios_info: plist(IOS_INFO_FIXTURE),
                ios_entitlements: plist("<dict/>"),
                manifest: plist(MANIFEST_FIXTURE),
                project: PROJECT_FIXTURE.into(),
                tauri: TAURI_FIXTURE.into(),
            }
        }

        fn surface(&self) -> Result<BTreeMap<String, Value>, String> {
            surface(&Files {
                mac_info: &self.mac_info,
                mac_entitlements: &self.mac_entitlements,
                mac_tauri_config: &self.tauri,
                ios_info: &self.ios_info,
                ios_project: &self.project,
                ios_entitlements: &self.ios_entitlements,
                ios_privacy_manifest: &self.manifest,
            })
        }

        fn diff(&self) -> Vec<String> {
            diff(
                &from_toml(EXPECTED_FIXTURE).unwrap(),
                &self.surface().unwrap(),
            )
        }
    }

    #[test]
    fn the_fixture_matches_its_expected_file() {
        let lines = Owned::fixture().diff();
        assert!(lines.is_empty(), "{}", block(&lines));
    }

    /// A name, a change to the fixture files, and the diff lines it gives.
    type Case = (&'static str, fn(&mut Owned), &'static [&'static str]);

    #[test]
    fn each_kind_of_change_shows_as_a_readable_diff() {
        let cases: [Case; 5] = [
            (
                "a new usage description",
                |files| {
                    files.mac_info = plist(&MAC_INFO_FIXTURE.replace(
                        "</dict>\n</dict>",
                        "</dict>\n<key>NSContactsUsageDescription</key><string>x</string>\n</dict>",
                    ));
                },
                &["  + mac.usage_descriptions[1] = \"NSContactsUsageDescription\""],
            ),
            (
                "an entitlement turned off",
                |files| files.mac_entitlements = plist(&ENTITLEMENTS_FIXTURE.replace("<true/>", "<false/>")),
                &["  + mac.entitlements.com.apple.security.device.camera = false", "  - mac.entitlements.com.apple.security.device.camera = true"],
            ),
            (
                "a new phone entitlement",
                |files| files.ios_entitlements = plist("<dict><key>com.apple.developer.networking.wifi-info</key><true/></dict>"),
                &["  + ios.entitlements.com.apple.developer.networking.wifi-info = true", "  - ios.entitlements = {}"],
            ),
            (
                "tracking turned on in the privacy manifest",
                |files| files.manifest = plist(&MANIFEST_FIXTURE.replacen("<false/>", "<true/>", 1)),
                &["  + ios.privacy_manifest.NSPrivacyTracking = true", "  - ios.privacy_manifest.NSPrivacyTracking = false"],
            ),
            (
                "a new reason for a required-reason API",
                |files| files.manifest = plist(&MANIFEST_FIXTURE.replace("<string>C617.1</string>", "<string>C617.1</string><string>3B52.1</string>")),
                &["  + ios.privacy_manifest.NSPrivacyAccessedAPITypes[0].NSPrivacyAccessedAPITypeReasons[1] = \"3B52.1\""],
            ),
        ];
        for (name, change, want) in cases {
            let mut files = Owned::fixture();
            change(&mut files);
            let mut got = files.diff();
            got.sort();
            let mut want: Vec<String> = want.iter().map(|line| (*line).to_owned()).collect();
            want.sort();
            assert_eq!(got, want, "{name}");
        }
    }

    #[test]
    fn the_phone_project_and_its_info_plist_must_agree() {
        let mut files = Owned::fixture();
        files.project = files
            .project
            .replace("NSMicrophoneUsageDescription", "NSCameraUsageDescription");
        let error = files.surface().unwrap_err();
        assert!(
            error.contains("name different usage descriptions"),
            "{error}"
        );
    }

    #[test]
    fn the_mac_app_must_be_signed_with_the_file_checked() {
        let mut files = Owned::fixture();
        files.tauri = r#"{"bundle": {"macOS": {"entitlements": "Other.plist"}}}"#.into();
        let error = files.surface().unwrap_err();
        assert!(error.contains("Entitlements.plist"), "{error}");
    }

    #[test]
    fn plists_parse_values_and_refuse_bad_markup() {
        let value = parse_plist(&plist(
            "<dict><key>a</key><integer> 42 </integer><key>b</key><string>x &lt;y&gt; &quot;z&quot;</string><key>c</key><array><date>2026-01-01T00:00:00Z</date><string/></array></dict>",
        ))
        .unwrap();
        let Value::Dict(map) = value else {
            panic!("not a dict")
        };
        assert_eq!(map["a"], Value::Integer(42));
        assert_eq!(map["b"], Value::String("x <y> \"z\"".into()));
        assert_eq!(
            map["c"],
            Value::Array(vec![
                Value::String("2026-01-01T00:00:00Z".into()),
                Value::String(String::new())
            ])
        );
        for bad in [
            plist("<dict><key>a</key></dict>"),
            plist("<dict><key>a</key><true/><key>a</key><true/></dict>"),
            plist("<dict><string>no key</string></dict>"),
            plist("<thing/>"),
            plist("<string>a<b/>c</string>"),
            format!("{}trailing", plist("<true/>")),
            "<plist><true/>".into(),
        ] {
            assert!(parse_plist(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_checked_in_apps_match_the_expected_file() {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        check(&repository).unwrap();
    }
}
