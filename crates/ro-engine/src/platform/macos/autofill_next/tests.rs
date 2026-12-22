use super::*;

const SOURCE: &str = include_str!("../autofill_next.rs");

fn body() -> &'static str {
    SOURCE.split("#[cfg(test)]").next().unwrap()
}

fn site() -> Origin {
    Origin::of_address("https://shop.example/login").unwrap()
}

/// A reporter's description: (type, name, visible) in one form of the top
/// document of shop.example.
fn report(token: u32, focused: usize, fields: &[(&str, &str, bool)]) -> String {
    let fields: Vec<String> = fields
        .iter()
        .map(|(kind, name, visible)| {
            format!(
                r#"{{"tag":"input","type":"{kind}","name":"{name}","visible":{visible},"editable":true,"form":0,"frameOrigin":"https://shop.example"}}"#
            )
        })
        .collect();
    format!(
        r#"{token} {{"origin":"https://shop.example","focused":{focused},"fields":[{}]}}"#,
        fields.join(",")
    )
}

#[test]
fn only_a_user_name_leads_on_and_only_to_its_password() {
    let login = [("email", "email", true), ("password", "password", true)];
    let cases = [
        (
            "user name, then password",
            report(4, 0, &login),
            Some((4, 1)),
        ),
        ("from the password", report(4, 1, &login), None),
        (
            "a honeypot password first",
            report(
                2,
                0,
                &[
                    ("text", "username", true),
                    ("password", "trap", false),
                    ("password", "password", true),
                ],
            ),
            Some((2, 2)),
        ),
        (
            "sign-up: never to a new password",
            report(
                1,
                0,
                &[
                    ("email", "email", true),
                    ("password", "password", true),
                    ("password", "password2", true),
                ],
            ),
            None,
        ),
        (
            "step one of a two-step sign-in",
            report(1, 0, &[("text", "username", true)]),
            None,
        ),
        (
            "a search box",
            report(
                1,
                0,
                &[("search", "q", true), ("password", "password", true)],
            ),
            None,
        ),
        ("no field in focus", r#"1 {"fields":[]}"#.to_owned(), None),
        ("no token", r#"{"fields":[]}"#.to_owned(), None),
        ("not a number", r#"x {"fields":[]}"#.to_owned(), None),
        ("nothing", String::new(), None),
    ];
    for (shape, report, expected) in cases {
        assert_eq!(plan(&report), expected, "{shape}");
    }
    // A password in a frame of another origin is never chosen.
    let framed = report(3, 0, &login).replacen(
        r#""name":"password","visible":true,"editable":true,"form":0,"frameOrigin":"https://shop.example""#,
        r#""name":"password","visible":true,"editable":true,"form":0,"frameOrigin":"https://pay.example""#,
        1,
    );
    assert_ne!(framed, report(3, 0, &login));
    assert_eq!(plan(&framed), None);
}

#[test]
fn a_fill_moves_focus_once_for_the_field_and_origin_described() {
    let login = report(7, 0, &[("email", "email", true), ("password", "pw", true)]);
    let other = Origin::of_address("https://shop.example.evil/").unwrap();
    // (body, current origin, setting on, jump)
    let cases = [
        ("filled 7", Some(site()), true, Some((7, 1))),
        ("filled 8", Some(site()), true, None),
        ("filled 7 ", Some(site()), true, None),
        ("filled", Some(site()), true, None),
        ("hide", Some(site()), true, None),
        ("filled 7", Some(other), true, None),
        ("filled 7", None, true, None),
        ("filled 7", Some(site()), false, None),
    ];
    for (body, current, enabled, expected) in cases {
        let mut helper = Helper::default();
        helper.described(&login, Some(site()));
        assert_eq!(
            helper.filled(body, current.as_ref(), enabled, true),
            expected,
            "{body:?} {current:?} {enabled}"
        );
        // Whatever happened, the wait is over: a second message does
        // nothing, so focus moves at most once for each pick.
        assert_eq!(helper.filled("filled 7", Some(&site()), true, true), None);
    }
}

#[test]
fn a_fill_waits_for_the_keyboard_to_come_back() {
    let login = report(7, 0, &[("email", "email", true), ("password", "pw", true)]);
    let mut helper = Helper::default();
    helper.described(&login, Some(site()));
    assert_eq!(helper.filled("filled 7", Some(&site()), true, false), None);
    assert_eq!(
        helper.filled("filled 7", Some(&site()), true, true),
        Some((7, 1))
    );
}

#[test]
fn opening_the_panel_again_forgets_the_last_form() {
    let login = report(7, 0, &[("email", "email", true), ("password", "pw", true)]);
    let mut helper = Helper::default();
    helper.described(&login, Some(site()));
    helper.opened();
    assert_eq!(helper.filled("filled 7", Some(&site()), true, true), None);
    // A page with no origin ro can name arms nothing.
    helper.described(&login, None);
    assert_eq!(helper.filled("filled 7", Some(&site()), true, true), None);
}

#[test]
fn the_page_side_lives_only_in_the_top_document_of_the_autofill_world() {
    let body = body();
    assert!(body.contains("let world = super::autofill::autofill_world()?;"));
    assert!(body.contains("super::autofill::add_script(page, &world, SCRIPT, true);"));
    assert!(body.contains("if !unsafe { frame.isMainFrame() }"));
    assert!(body.contains("!std::ptr::eq(&*sent_in, world)"));
    assert_eq!(
        body.matches("evaluateJavaScript_inFrame_inContentWorld_completionHandler(")
            .count(),
        2
    );
    for other_world in ["pageWorld", "defaultClientWorld", "worldWithName"] {
        assert!(!body.contains(other_world), "{other_world}");
    }
}

#[test]
fn the_page_side_never_reads_a_value_and_marks_nothing() {
    let script = include_str!("../autofill_next.js");
    let code: String = script
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    for leak in [
        ".value",
        "selectionStart",
        "innerText",
        "setAttribute",
        "removeAttribute",
        "classList",
        "className",
        ".style",
        "dispatchEvent",
        "new Event",
        "appendChild",
        "append(",
        "insertBefore",
        "autofilled",
        "autofillButtonType",
        "submit",
        "click(",
        "setTimeout",
        "setInterval",
        "MutationObserver",
        "localStorage",
        "cookie",
    ] {
        assert!(!code.contains(leak), "{leak}");
    }
    assert_eq!(code.matches("postMessage(").count(), 1);
    assert!(code.contains("handler.postMessage(`filled ${armed.token}`)"));
    assert_eq!(code.matches(".focus()").count(), 1);
    assert!(code.contains("window === top && handler"));
    assert!(code.contains(&format!("messageHandlers?.{HANDLER}")));
    // Escape is a key like any other: it ends the watch.
    assert!(
        code.contains(r#"["keydown", "pointerdown", "paste", "drop", "cut", "compositionstart"]"#)
    );
}

#[test]
fn only_the_encrypted_path_arms_the_helper() {
    let page_ops = include_str!("../../../host/page_ops.rs");
    let (secure, rest) = page_ops
        .split_once("pub(crate) fn autofill_password(")
        .and_then(|(_, rest)| rest.split_once("pub(crate) fn autofill_insecure_password("))
        .unwrap();
    assert!(secure.contains("next.opened(&page)"));
    let insecure = rest.split("pub(crate) fn focus_page(").next().unwrap();
    assert!(!insecure.contains("opened("));
}
