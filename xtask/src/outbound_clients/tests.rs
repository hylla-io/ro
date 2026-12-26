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
fn every_raw_dial_in_the_applets_code_is_found() {
    let nothing = list("");
    for (line, found) in [
        (
            "let s = TcpStream::connect(\"api.example.com:443\")?;",
            true,
        ),
        ("std::net::TcpStream::connect_timeout(&addr, wait)", true),
        ("tokio::net::TcpStream::connect(addr).await", true),
        ("let s = TcpStream::\n    connect(addr)?;", true),
        ("use std::net::TcpStream as Sock;", true),
        ("use std::net::r#TcpStream as Sock;", true),
        ("let s = socket2::Socket::new(domain, kind, None)?;", true),
        ("let s = tokio::net::TcpSocket::new_v4()?;", true),
        ("let s = UdpSocket::bind(\"0.0.0.0:0\")?;", true),
        ("unsafe { libc::connect(socket, address, length) };", true),
        ("let addrs = (host, 443).to_socket_addrs()?;", true),
        ("let addrs = ToSocketAddrs::to_socket_addrs(&pair)?;", true),
        ("tokio::net::lookup_host(name).await", true),
        ("rustls::ClientConnection::new(config, name)", true),
        ("send(&OutsideHttps(OutsideRoute::Direct), request)", true),
        ("use ro_applet::net::OutsideRoute as R;", true),
        ("use ro_applet::net::OutsideRoute::{self, *};", true),
        ("send(&transport, &connection, &key, &request)", false),
        ("fn read(stream: &MyTcpStream) {}", false),
        ("// TcpStream::connect(addr) went direct", false),
        ("/* TcpStream /* nested */ TcpStream */ fn a() {}", false),
        ("let words = \"TcpStream::connect\";", false),
        ("let words = r#\"a \"TcpStream\" b\"#;", false),
    ] {
        for path in [
            "crates/ro-applet/src/net.rs",
            "crates/ro-applet/src/connections.rs",
            "crates/ro-mobile/src/app/applet_host.rs",
            "desktop/src/applet/hub.rs",
            "desktop/src/applet_direct.rs",
            "desktop/src/outbound.rs",
        ] {
            assert_eq!(
                !scan_dials(&nothing, &[source(path, line)]).is_empty(),
                found,
                "{path}: {line}"
            );
        }
    }
    // Other code has its own rules; test code may dial its fixtures.
    for path in [
        "crates/ro-sync/src/client.rs",
        "crates/ro-applet/src/dial/tests.rs",
    ] {
        let file = source(path, "TcpStream::connect(addr)");
        assert_eq!(scan_dials(&nothing, &[file]), Vec::<String>::new());
    }
}

/// Words other code has good uses for, and the applets' code has not.
#[test]
fn a_way_past_the_setting_in_the_applets_code_is_found() {
    let nothing = list("");
    for (line, found) in [
        ("std::process::Command::new(\"curl\")", true),
        (
            "use std::process::Command as C; fn a() { C::new(\"curl\"); }",
            true,
        ),
        ("use tokio::process::{Command, Child};", true),
        (
            "use std::process as p; fn a() { p::Command::new(b); }",
            true,
        ),
        ("stage(app, ro_app::Command::applet_stage_whole())", false),
        ("flags.contains(NSEventModifierFlags::Command)", false),
        ("Ok(Tunnel::Direct) => Err(\"\".into()),", true),
        ("let client = Outbound::loopback().build()?;", true),
        ("fn a() { O::loopback() }", true),
        ("applet_transport(&Outbound::new(), &connection)", true),
        ("applet_transport(&Outbound::default(), &connection)", true),
        ("use ro_public_fetch::outbound::Outbound as O;", true),
        ("use libc::{connect, socket};", true),
        ("use libc as c;", true),
        ("applet_transport(&Outbound::app(), &connection)", false),
        ("if is_loopback(&url) {}", false),
        ("unsafe { libc::getpid() }", false),
    ] {
        for (path, applets) in [
            ("crates/ro-applet/src/sync.rs", true),
            ("crates/ro-mobile/src/app/applet_host.rs", true),
            ("desktop/src/applet/hub.rs", true),
            ("desktop/src/outbound.rs", true),
            ("desktop/src/media.rs", false),
        ] {
            assert_eq!(
                !scan_dials(&nothing, &[source(path, line)]).is_empty(),
                found && applets,
                "{path}: {line}"
            );
        }
    }
}

#[test]
fn a_raw_dial_or_a_route_is_looked_for_in_all_of_the_desktop() {
    let nothing = list("");
    for text in [
        "TcpStream::connect(addr)",
        "libc::connect(socket, address, length)",
        "OutsideHttps(OutsideRoute::Direct)",
        "use ro_applet::net::OutsideRoute as R;",
    ] {
        for (path, found) in [
            ("desktop/src/lib.rs", true),
            ("desktop/src/work/direct.rs", true),
            ("desktop/src/work/tests.rs", false),
            ("crates/ro-app/src/lib.rs", false),
        ] {
            assert_eq!(
                !scan_dials(&nothing, &[source(path, text)]).is_empty(),
                found,
                "{path}: {text}"
            );
        }
    }
}

const DIAL: &str = "crates/ro-applet/src/dial.rs";

#[test]
fn a_listed_file_does_exactly_what_its_entry_counts() {
    let entry = list(&format!(
        "[[dial]]\npath = \"{DIAL}\"\nmay = {{ TcpStream = 1 }}\nreason = \"the seam\"\n"
    ));
    let connect = "let stream = TcpStream::connect(addr)?;";
    let problems = |text: &str| scan_dials(&entry, &[source(DIAL, text)]);
    assert_eq!(problems(connect), Vec::<String>::new());
    // Something it does not name.
    assert_eq!(
        problems(&format!("{connect}\nlet addrs = host.to_socket_addrs()?;")),
        [format!(
            "{DIAL}: to_socket_addrs is there 1 times, and {ALLOW_LIST} counts 0 (line 2)"
        )]
    );
    // The same thing once more: a fallback after a failure.
    assert_eq!(
        problems(&format!("{connect}\n\nTcpStream::\n    connect(server)")),
        [format!(
            "{DIAL}: TcpStream is there 2 times, and {ALLOW_LIST} counts 1 (line 1, 3)"
        )]
    );
    // An entry that is out of date.
    assert_eq!(
        problems(""),
        [format!(
            "{DIAL}: TcpStream is there 0 times, and {ALLOW_LIST} counts 1"
        )]
    );
    assert_eq!(
        scan_dials(&entry, &[]),
        [format!(
            "{ALLOW_LIST} has a dial entry for {DIAL}, which is not there"
        )]
    );
}

/// Each way past the check a review found, tried on the real files.
#[test]
fn an_edit_to_the_real_files_that_goes_direct_fails() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let real = parse(&std::fs::read_to_string(repository.join(ALLOW_LIST)).unwrap()).unwrap();
    let files = sources(&repository).unwrap();
    let problems = |path: &str, edit: &dyn Fn(&str) -> String| {
        let mut files: Vec<Source> = files
            .iter()
            .map(|file| source(&file.path, &file.text))
            .collect();
        match files.iter_mut().find(|file| file.path == path) {
            Some(file) => file.text = edit(&file.text),
            None => files.push(source(path, &edit(""))),
        }
        scan_dials(&real, &files)
    };
    let adding = |more: &'static str| move |text: &str| format!("{text}\n{more}\n");
    assert_eq!(problems(DIAL, &adding("")), Vec::<String>::new());
    let direct = "Err(paused) => Err(message(paused).to_owned()),";
    let fallback = |text: &str| {
        assert!(text.contains(direct));
        text.replacen(direct, "Err(_) => Ok(OutsideRoute::Direct),", 1)
    };
    assert!(!problems("desktop/src/outbound.rs", &fallback).is_empty());
    let hub = "desktop/src/applet/hub.rs";
    let swapped = |from: &'static str, to: &'static str| {
        move |text: &str| {
            assert!(text.contains(from), "{from}");
            text.replacen(from, to, 1)
        }
    };
    let rule = "applet_route(outbound.tunnel_for(&url))";
    let around = "applet_route(Ok(outbound.tunnel_for(&url).unwrap_or(Tunnel::Direct)))";
    assert!(!problems("desktop/src/outbound.rs", &swapped(rule, around)).is_empty());
    let other = swapped("Outbound::app()", "Outbound::new()");
    assert!(!problems(hub, &other).is_empty());
    for (path, more) in [
        (hub, "fn a() { TcpStream::connect(b); }"),
        (hub, "use std::net::TcpStream as Sock;"),
        (
            hub,
            "use ro_applet::net::OutsideRoute as R; fn a() { R::Direct; }",
        ),
        (hub, "use ro_applet::net::OutsideRoute::{self, *};"),
        (hub, "fn a() { std::net::TcpStream::\nconnect(b); }"),
        (hub, "fn a() { socket2::Socket::new(b, c, None); }"),
        (hub, "fn a() { tokio::net::TcpSocket::new_v4(); }"),
        (hub, "fn a() { std::net::UdpSocket::bind(b); }"),
        (hub, "fn a() { std::process::Command::new(\"curl\"); }"),
        (
            hub,
            "use std::process::Command as C; fn a() { C::new(\"curl\"); }",
        ),
        (hub, "fn a() { Outbound::loopback().build(); }"),
        (hub, "fn a() { unsafe { libc::connect(b, c, d) }; }"),
        (
            "desktop/src/direct_help.rs",
            "fn a() { TcpStream::connect(b); }",
        ),
        (DIAL, "fn a() { TcpStream::connect(b); }"),
        (
            "desktop/src/applet_direct.rs",
            "fn a() { TcpStream::connect(b); }",
        ),
        (
            "desktop/src/elsewhere.rs",
            "fn a() { OutsideRoute::Direct; }",
        ),
        (
            hub,
            "#[cfg(test)]\nfn open() -> char { '{' }\nfn a() { TcpStream::connect(b); }",
        ),
    ] {
        assert!(!problems(path, &adding(more)).is_empty(), "{path}: {more}");
    }
}

#[test]
fn a_brace_or_a_field_in_test_code_hides_nothing_after_it() {
    for gated in [
        "#[cfg(test)]\nfn open() -> char { '{' }",
        "#[cfg(test)]\nfn open() -> u8 { b'{' }",
        "#[cfg(test)]\nfn quote() -> char { '\\'' }\n#[cfg(test)]\nfn open() -> char { '{' }",
        "#[cfg(test)]\nfn open() -> &'static str { \"{\" }",
        "#[cfg(test)]\nfn open() -> &'static str { r#\"\"{\"# }",
        "#[cfg(test)]\nfn open() { /* { */ } // {",
        "#[cfg(test)]\nfn lines() { \"\n{\n\"; }",
        "#[cfg(test)]\n#[allow(dead_code)]\nconst SIZE: [u8; 2] = [0; 2];",
        "struct A {\n    #[cfg(test)]\n    seen: u8,\n}",
        "struct A {\n    #[cfg(test)]\n    pub seen: u8,\n}",
        "#[cfg(all(test, unix))] mod more;",
        "#[cfg(test)]\npub(crate) struct Pair<A, B>(A, B);",
    ] {
        let text = format!("{gated}\nfn later() {{ Client::new(); }}");
        let line = text.lines().count();
        assert_eq!(
            clients(&text),
            [(line, String::from("fn later() { Client::new(); }"))],
            "{gated}"
        );
    }
    // A gated field ends at its comma, so the next field is looked at.
    for field in [
        "seen: u8",
        "pub seen: u8",
        "pub(crate) seen: u8",
        "pub(in crate::a) seen: [u8; 2]",
        "pub union: u8",
        "union: u8",
    ] {
        let text = format!(
            "struct A {{\n    #[cfg(test)]\n    {field},\n    b: reqwest::blocking::Client,\n}}"
        );
        assert_eq!(clients(&text).len(), 1, "{field}");
    }
    // And what is gated stays out.
    for gated in [
        "#[cfg(test)]\nfn a() { let b = '{'; Client::new(); }",
        "#[cfg(test)]\nfn a<A, B>() { Client::new(); }",
        "#[cfg(test)] use a::Client;",
    ] {
        assert_eq!(clients(gated), [], "{gated}");
    }
}

#[test]
fn dial_entries_need_a_reason_a_scanned_path_no_twin_and_known_words() {
    let entry = |path: &str, may: &str, reason: &str| {
        format!("[[dial]]\npath = \"{path}\"\nmay = {{ {may} }}\nreason = \"{reason}\"\n")
    };
    let qa = "desktop/src/applet/qa.rs";
    let good = entry(qa, "TcpStream = 2", "x");
    for (entries, error) in [
        (entry(qa, "TcpStream = 2", " "), "gives no reason"),
        (
            entry("crates/ro-sync/src/client.rs", "TcpStream = 1", "x"),
            "is not a file this check scans",
        ),
        (entry(qa, "anything = 1", "x"), "does not look for"),
        (
            entry("desktop/src/media.rs", "Tunnel = 1", "x"),
            "does not look for",
        ),
        (entry(qa, "TcpStream = 0", "x"), "counts no TcpStream"),
        (format!("{good}{good}"), "is listed twice"),
    ] {
        let message = parse(&entries).unwrap_err();
        assert!(message.contains(error), "{message}");
    }
}

#[test]
fn the_tree_passes() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    check(&repository).unwrap();
}
