fn main() {
    // `mobile`/`desktop` are set by tauri-build; declare them on every host so
    // the cfgs stay known when the app half is not compiled.
    println!("cargo::rustc-check-cfg=cfg(mobile)");
    println!("cargo::rustc-check-cfg=cfg(desktop)");
    // The bundle id is set in one place, `identifier` in tauri.conf.json; the
    // code takes it from there as RO_BUNDLE_ID.
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=tauri.conf.json");
    let config = std::fs::read_to_string("tauri.conf.json").expect("tauri.conf.json reads");
    let identifier = bundle_identifier(&config).expect("tauri.conf.json names its identifier");
    println!("cargo::rustc-env=RO_BUNDLE_ID={identifier}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        tauri_build::build();
    }
}

/// The value of the top-level `"identifier"` key: the only key of that name
/// in the file, a plain reverse-DNS name with no escapes.
fn bundle_identifier(config: &str) -> Option<&str> {
    let (_, after) = config.split_once("\"identifier\"")?;
    let (_, value) = after.trim_start().strip_prefix(':')?.split_once('"')?;
    let (identifier, _) = value.split_once('"')?;
    let plain = !identifier.is_empty()
        && identifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    plain.then_some(identifier)
}
