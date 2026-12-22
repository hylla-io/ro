use super::*;

fn source(path: &str, text: &str) -> Source {
    Source {
        path: path.into(),
        text: text.into(),
    }
}

fn list(entries: &str) -> AllowList {
    parse(entries).unwrap()
}

#[test]
fn every_way_to_make_a_client_is_found() {
    for (line, found) in [
        ("let client = reqwest::Client::builder()", true),
        ("    Client::builder().no_proxy()", true),
        ("let client = Client::new();", true),
        ("let client = reqwest::Client::default();", true),
        ("let builder = reqwest::ClientBuilder::new();", true),
        ("let body = reqwest::get(url).await?;", true),
        ("let client = reqwest::blocking::Client::new();", true),
        (
            "let mut request = ClientBuilder::new().user_agent(AGENT);",
            true,
        ),
        ("let client = LeadClient::new(target, key, price);", false),
        ("AuthClient::new(http, manager)", false),
        ("OwnClient::new(Outbound::app(), configure)", false),
        ("let builder = outbound.builder()?;", false),
        ("// Client::builder() is the old way", false),
        ("let url = \"https://example.com\"; // Client::new()", false),
    ] {
        assert_eq!(!clients(line).is_empty(), found, "{line}");
    }
}

#[test]
fn test_code_is_not_scanned() {
    let text = "\
fn product() -> Client {
    outbound()
}

#[cfg(test)]
mod tests {
    fn fixture() {
        let client = reqwest::Client::builder().no_proxy();
        let text = \"}\";
    }
}

#[cfg(test)]
fn helper() { Client::new(); }

#[cfg(all(test, feature = \"x\"))]
mod more;

fn later() {
    let client = Client::new();
}
";
    assert_eq!(
        clients(text),
        [(20, String::from("let client = Client::new();"))]
    );
}

#[test]
fn only_shipping_code_in_crates_and_desktop_is_scanned() {
    for (path, scanned_) in [
        ("crates/ro-mcp/src/oauth.rs", true),
        ("desktop/src/search_providers.rs", true),
        ("crates/ro-agentic/src/bin/review.rs", true),
        ("crates/ro-mcp/tests/http.rs", false),
        (
            "crates/ro-agentic/src/provider_transport/lead/tests.rs",
            false,
        ),
        ("crates/ro-app/src/shell/work_lead_tests.rs", false),
        ("crates/ro-public-fetch/src/tests/reads.rs", false),
        ("crates/ro-blocker-service/examples/probe.rs", false),
        ("xtask/src/main.rs", false),
        ("vendor/tauri/src/protocol/tauri.rs", false),
        ("crates/ro-core/Cargo.toml", false),
    ] {
        assert_eq!(scanned(path), scanned_, "{path}");
    }
}

#[test]
fn a_client_outside_the_list_fails_and_a_listed_one_passes() {
    let files = [
        source(
            "desktop/src/favicon_probe.rs",
            "let builder = Client::builder().no_proxy();",
        ),
        source(
            "desktop/src/search_providers.rs",
            "reqwest::Client::builder()",
        ),
        source("desktop/src/menu.rs", "fn menu() {}"),
    ];
    let allowed = list(
        "[[allow]]\npath = \"desktop/src/favicon_probe.rs\"\nreason = \"direct only; paused under any proxy\"\n",
    );
    assert_eq!(
        scan(&allowed, &files),
        ["desktop/src/search_providers.rs:1: reqwest::Client::builder()"]
    );
}

#[test]
fn an_entry_that_makes_no_client_fails() {
    let allowed = list("[[allow]]\npath = \"desktop/src/menu.rs\"\nreason = \"old\"\n");
    assert_eq!(
        scan(&allowed, &[source("desktop/src/menu.rs", "fn menu() {}")]),
        [format!(
            "{ALLOW_LIST} allows desktop/src/menu.rs, but it makes no client"
        )]
    );
}

#[test]
fn entries_need_a_reason_a_scanned_path_and_no_twin() {
    for (entries, error) in [
        ("[[allow]]\npath = \"desktop/src/a.rs\"\nreason = \" \"\n", "gives no reason"),
        ("[[allow]]\npath = \"xtask/src/a.rs\"\nreason = \"tool\"\n", "is not a file this check scans"),
        (
            "[[allow]]\npath = \"desktop/src/a.rs\"\nreason = \"x\"\n[[allow]]\npath = \"desktop/src/a.rs\"\nreason = \"y\"\n",
            "is listed twice",
        ),
        ("[[allow]]\npath = \"desktop/src/a.rs\"\n", "is not valid"),
    ] {
        let message = parse(entries).unwrap_err();
        assert!(message.contains(error), "{message}");
    }
}

#[test]
fn the_tree_passes() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    check(&repository).unwrap();
}
