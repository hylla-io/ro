use super::*;
use ro_core::addresses::{Identity, RoomChoice};
use std::collections::BTreeMap;

const SCRIPT_SOURCE: &str = include_str!("../address_fill.js");

fn code() -> String {
    SCRIPT_SOURCE
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn report(token: u32, fields: &str, focused: usize, boxed: &str) -> String {
    format!(
        r#"{token} {{"origin":"https://shop.example","focused":{focused},"fields":[{fields}],"box":{boxed}}}"#
    )
}

const CITY: &str = r#"{"tag":"input","type":"text","name":"city","autocomplete":"address-level2","visible":true,"editable":true,"form":0,"frameOrigin":"https://shop.example"}"#;
const PASSWORD: &str = r#"{"tag":"input","type":"password","name":"password","visible":true,"editable":true,"form":0,"frameOrigin":"https://shop.example"}"#;

#[test]
fn a_description_is_read_only_around_a_field_an_address_fills() {
    let read_one = read(&report(7, CITY, 0, "[10,20,200,24]")).expect("a city field");
    assert_eq!(read_one.token, 7);
    assert_eq!(read_one.kinds, [FieldKind::City]);
    assert_eq!(
        read_one.field,
        FieldBox {
            x: 10.0,
            y: 20.0,
            width: 200.0,
            height: 24.0
        }
    );
    for (at, text) in [
        // A password field is never one.
        report(1, PASSWORD, 0, "[0,0,10,10]"),
        // No box, a box of three, a negative or huge size.
        format!(r#"1 {{"origin":"https://shop.example","focused":0,"fields":[{CITY}]}}"#),
        report(1, CITY, 0, "[0,0,10]"),
        report(1, CITY, 0, "[0,0,-1,10]"),
        report(1, CITY, 0, "[0,0,1e9,10]"),
        report(1, CITY, 0, r#"["a",0,1,1]"#),
        // No token, a token that is not a number, no focus.
        format!(r#"{{"origin":"x","focused":0,"fields":[{CITY}],"box":[0,0,1,1]}}"#),
        report(1, CITY, 0, "[0,0,1,1]").replacen('1', "x", 1),
        format!(r#"1 {{"origin":"https://shop.example","fields":[{CITY}],"box":[0,0,1,1]}}"#),
        String::new(),
        format!("1 {}", "x".repeat(MAX_REPORT)),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(read(&text).is_none(), "case {at}");
    }
}

fn identity(id: &str, label: &str) -> Identity {
    Identity {
        id: id.into(),
        label: label.into(),
        source: Source::Me,
    }
}

#[test]
fn the_menu_lists_the_room_s_first_marked_and_nothing_when_off() {
    let room = "01JFZ8Q2K3M4N5P6Q7R8S9T0V1";
    let book = AddressBook {
        identities: vec![identity("home", "Home"), identity("work", "Work")],
        default: Some("home".into()),
        rooms: BTreeMap::from([(room.to_owned(), RoomChoice::Identity("work".into()))]),
    };
    let titles = |room: Option<&str>, strict: bool, offered: bool| -> Vec<String> {
        entries(&book, room, strict, offered, "this room")
            .into_iter()
            .map(|entry| format!("{}={}", entry.id, entry.title))
            .collect()
    };
    assert_eq!(
        titles(Some(room), false, true),
        ["work=Work (this room)", "home=Home"]
    );
    assert_eq!(
        titles(None, false, true),
        ["home=Home (this room)", "work=Work"]
    );
    assert!(titles(None, true, true).is_empty());
    assert!(titles(Some(room), false, false).is_empty());
}

#[test]
fn a_typed_card_is_read_from_the_book_and_a_missing_one_is_nothing() {
    let card = Card {
        city: "Lund".into(),
        ..Card::default()
    };
    let book = AddressBook {
        identities: vec![
            Identity {
                id: "typed".into(),
                label: "Typed".into(),
                source: Source::Typed {
                    card: Box::new(card.clone()),
                },
            },
            Identity {
                id: "empty".into(),
                label: "Empty".into(),
                source: Source::Typed {
                    card: Box::default(),
                },
            },
        ],
        ..AddressBook::default()
    };
    assert_eq!(card_of(&book, "typed"), Some(card));
    assert_eq!(card_of(&book, "empty"), None);
    assert_eq!(card_of(&book, "gone"), None);
}

#[test]
fn the_fill_script_carries_the_token_and_the_plan_as_json() {
    let plan = [addresses::Fill {
        field: 3,
        text: "O'Brien \"Jr\" </script>".into(),
        choices: vec![],
    }];
    let script = fill_script(9, &plan).unwrap();
    assert!(script.starts_with("globalThis.__roAddressFill?.fill(9, [{"));
    assert!(script.contains(r#""field":3"#));
    assert!(script.contains(r#"O'Brien \"Jr\" </script>"#));
    assert!(script.ends_with(") ?? 0"));
}

#[test]
fn the_page_side_runs_in_the_top_document_and_posts_only_a_box() {
    let code = code();
    assert!(code.contains("window === top && handler"));
    assert!(code.contains(&format!("messageHandlers?.{HANDLER}")));
    assert_eq!(code.matches("postMessage(").count(), 1);
    assert!(code.contains("handler.postMessage(body)"));
    assert_eq!(code.matches("post(").count(), 3);
    assert!(code.contains(r#"post("hide")"#));
    assert!(code.contains(r#"post(["show", ...at].join(" "))"#));
    for idle in ["MutationObserver", "setTimeout", "setInterval"] {
        assert!(!code.contains(idle), "{idle}");
    }
}

#[test]
fn the_page_side_never_reads_what_a_field_holds() {
    let code = code();
    // The one ".value" is a write in write(); option values are read to
    // match a list's choices, never an input's.
    let reads: Vec<&str> = code
        .lines()
        .filter(|line| line.contains(".value"))
        .map(str::trim)
        .collect();
    assert_eq!(
        reads,
        [
            "wanted.includes(option.value.trim().toLowerCase()) ||",
            "target.value = entry.text;"
        ]
    );
    for leak in [
        "cookie",
        "localStorage",
        "innerText",
        "textContent = ",
        "fetch(",
    ] {
        assert!(!code.contains(leak), "{leak}");
    }
}

#[test]
fn the_page_side_fills_only_described_visible_editable_fields_of_its_kind() {
    let code = code();
    let fill = code
        .split("const fill = (token, plan) =>")
        .nth(1)
        .unwrap()
        .split("// The focus reporter.")
        .next()
        .unwrap();
    for guard in [
        "now.token !== token",
        "focusedNow() !== field",
        "now.fields[entry.field]?.deref()",
        "!target.isConnected",
        "!visible(target) || !editable(target)",
        "!write(target, entry)",
    ] {
        assert!(fill.contains(guard), "{guard}");
    }
    let write = code
        .split("const write = (target, entry) =>")
        .nth(1)
        .unwrap()
        .split("const fill =")
        .next()
        .unwrap();
    assert!(write.contains("!TYPES.has(target.type)"));
    assert!(code.contains(r#"new Set(["", "text", "email", "tel", "number"])"#));
    // Only the two events a person's typing ends with.
    assert_eq!(code.matches("dispatchEvent(").count(), 2);
    assert!(code.contains(r#"new InputEvent("input""#));
    assert!(code.contains(r#"new Event("change""#));
}

#[test]
fn the_native_side_fills_only_after_a_pick_on_an_encrypted_page() {
    let source = include_str!("../address_fill.rs");
    let body = source.split("#[cfg(test)]").next().unwrap();
    // The fill script is built in one place, after a pick, from the plan.
    assert_eq!(body.matches("fill_script(").count(), 2);
    let fill = body.split("fn fill(&self").nth(1).unwrap();
    let at = |text: &str| fill.find(text).unwrap_or_else(|| panic!("{text}"));
    assert!(at("secure_origin(page)") < at("card_of("));
    assert!(at("typing_here(page)") < at("card_of("));
    assert!(at("card_of(") < at("addresses::plan("));
    assert!(body.contains(r#".starts_with("https://")"#));
    // The menu is the only way to a fill.
    let menu = body.split("fn menu(&self").nth(1).unwrap();
    assert!(menu.contains("popUpMenuPositioningItem_atLocation_inView"));
    assert!(menu.contains("handler.fill("));
    assert_eq!(body.matches("handler.fill(").count(), 1);
    // Every message is checked for world, view and top frame.
    let admit = body.split("fn admit(").nth(1).unwrap();
    for check in ["std::ptr::eq(&*sent_in, world)", "frame.isMainFrame()"] {
        assert!(admit.contains(check), "{check}");
    }
    // No private AppKit or WebKit call.
    for private in ["NSAutoFill", "_webView", "performSelector"] {
        assert!(!body.contains(private), "{private}");
    }
}
