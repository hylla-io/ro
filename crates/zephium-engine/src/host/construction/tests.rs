use super::*;

#[test]
fn wry_document_start_selection_preserves_protected_order_and_frame_policy() {
    use zephium_core::ids::ScriptId;
    use zephium_core::injection::MatchSet;
    use zephium_core::ports::engine::ScriptOwner;

    let script = |id, run_at, all_frames| UserScript {
        id: ScriptId::from(id),
        owner: ScriptOwner::Builtin,
        source: format!("/* {id} */").into(),
        world: World::Page,
        matches: MatchSet::all_urls(),
        run_at,
        all_frames,
    };
    let scripts = vec![
        script(1, RunAt::DocumentStart, false),
        script(2, RunAt::DocumentStart, false),
        script(3, RunAt::DocumentStart, true),
        script(4, RunAt::DocumentEnd, false),
    ];

    let selected = wry_document_start_scripts(&scripts).collect::<Vec<_>>();
    assert_eq!(
        selected.iter().map(|script| script.id).collect::<Vec<_>>(),
        vec![ScriptId::from(1), ScriptId::from(2), ScriptId::from(3)]
    );
    assert!(!selected[0].all_frames);
    assert!(!selected[1].all_frames);
    assert!(selected[2].all_frames);
}

#[test]
fn windows_construction_settlement_rejects_every_unproven_native_result() {
    let proven = WindowsConstructionSettlement {
        built_view_exists: true,
        native_cleanup_debts: 0,
        native_cleanup_overflowed: false,
        host_cleanup_invariant_failed: false,
        native_accounting_failed: false,
        profile_is_quarantined: false,
    };
    assert!(proven.admits_view());

    for rejected in [
        WindowsConstructionSettlement {
            built_view_exists: false,
            ..proven
        },
        WindowsConstructionSettlement {
            native_cleanup_debts: 1,
            ..proven
        },
        WindowsConstructionSettlement {
            native_cleanup_overflowed: true,
            ..proven
        },
        WindowsConstructionSettlement {
            host_cleanup_invariant_failed: true,
            ..proven
        },
        WindowsConstructionSettlement {
            native_accounting_failed: true,
            ..proven
        },
        WindowsConstructionSettlement {
            profile_is_quarantined: true,
            ..proven
        },
    ] {
        assert!(!rejected.admits_view());
    }
}

#[test]
fn windows_cleanup_barrier_is_collected_before_warm_spare_adoption() {
    let source = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/host/construction.rs"
    ));
    let create_view = source.find("pub(crate) fn create_view(").unwrap();
    let source = &source[create_view..];
    let collection = source
        .find("self.collect_pending_windows_cleanup_debts();")
        .unwrap();
    let spare_adoption = source
        .find("if let Some(mut spare) = self.spare.take_if")
        .unwrap();
    assert!(collection < spare_adoption);
}

#[test]
fn rejected_windows_construction_transfers_lease_before_drop_and_recollection() {
    let source = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/host/construction.rs"
    ));
    let branch = source
        .split_once("if built.is_some() && !settlement.admits_view()")
        .expect("construction lost the terminal settlement branch")
        .1;
    let lease_transfer = branch
        .find("view.native_resource = native_resource.take();")
        .expect("rejected view lost its exact lease transfer");
    let local_drop = branch
        .find("drop(built.take());")
        .expect("rejected native view is no longer dropped");
    let debt_import = branch
        .find("self.collect_pending_windows_cleanup_debts();")
        .expect("rejected native view debt is no longer reimported");
    let terminal_return = branch
        .find("return None;")
        .expect("rejected native view can escape its terminal branch");
    assert!(lease_transfer < local_drop);
    assert!(local_drop < debt_import);
    assert!(debt_import < terminal_return);
}

#[test]
fn explicit_content_policy_brackets_every_first_native_navigation() {
    let file = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/host/construction.rs"
    ));
    let source = file
        .split_once("fn build_view_inner(")
        .expect("construction lost build_view_inner")
        .1
        .split_once("/// Why a profile's WebView2 environment could not be established.")
        .expect("construction lost build_view_inner's end")
        .0;
    let policy_gate = source
        .find("let Some(content_policy) = self.applied_content_policy")
        .expect("construction lost the explicit profile-policy gate");
    let builder = source
        .find("WebViewBuilder::new")
        .expect("construction lost its native builder");
    assert!(
        policy_gate < builder,
        "policy absence must reject before allocating a native view"
    );

    let last_native_hardening = source
        .rfind("crate::platform::imp::configure(")
        .expect("construction lost platform hardening");
    let policy_install = source
        .find("install_scoped_content_policy_on_view(")
        .expect("construction lost native content-policy installation");
    let first_load = source
        .find("view.load_url(url)")
        .expect("construction lost its explicit first navigation");
    assert!(
        last_native_hardening < policy_install && policy_install < first_load,
        "native policy must install after hardening and before first navigation"
    );
}

#[test]
fn only_tabs_a_person_reads_sign_in_or_get_certificate_exceptions() {
    let file = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/host/construction.rs"
    ));
    let (tabs, rest) = file
        .split_once("fn build_view_inner(")
        .expect("construction lost build_view_inner")
        .1
        .split_once("/// Why a profile's WebView2 environment could not be established.")
        .expect("construction lost build_view_inner's end");
    for routed in [
        ".with_http_auth_handler(",
        ".route_basic_authentication(",
        ".with_server_trust_exceptions(",
        ".route_certificate_errors(",
    ] {
        assert!(tabs.contains(routed), "tabs lost {routed}");
    }
    // Agent, extension and bootstrap views keep cancelling every challenge.
    for (name, source) in [
        ("profile bootstrap", rest),
        (
            "macOS agent",
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/platform/macos/agent_context.rs"
            )),
        ),
        (
            "Windows agent",
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/platform/windows/agent_context.rs"
            )),
        ),
        (
            "macOS extension",
            include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/host/webext.rs")),
        ),
        (
            "Windows extension",
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/host/webext_windows.rs"
            )),
        ),
        (
            "Windows extension popup",
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/host/webext_windows_popup.rs"
            )),
        ),
    ] {
        assert!(
            !source.contains("with_http_auth_handler")
                && !source.contains("route_basic_authentication"),
            "{name} views must never route a sign-in challenge"
        );
        assert!(
            !source.contains("with_server_trust_exceptions")
                && !source.contains("route_certificate_errors")
                && !source.contains("certificate_exceptions"),
            "{name} views must never get a certificate exception"
        );
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[test]
fn an_app_link_from_another_site_is_heard_only_after_a_click() {
    use zephium_core::navigation::AppLinkSource;
    let tab = zephium_core::permissions::PageOrigin::parse_exact("https://news.example").unwrap();
    let ad = zephium_core::permissions::PageOrigin::parse_exact("https://ads.example").unwrap();
    assert_eq!(
        heard_app_link_source(AppLinkSource::Frame(tab.clone()), Some(&tab), false),
        Some(AppLinkSource::Page)
    );
    assert_eq!(
        heard_app_link_source(AppLinkSource::Frame(ad.clone()), Some(&tab), false),
        None
    );
    assert_eq!(
        heard_app_link_source(AppLinkSource::Frame(ad.clone()), Some(&tab), true),
        Some(AppLinkSource::Frame(ad))
    );
    assert_eq!(
        heard_app_link_source(AppLinkSource::Unknown, Some(&tab), false),
        Some(AppLinkSource::Unknown)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn webkits_navigation_facts_decide_which_navigations_lose_their_tracking_codes() {
    use wry::AppleNavigationType::*;
    use zephium_core::link_privacy::TrackingCodeState;
    let target = "https://shop.example/p?utm_source=news&k=v";
    let clean = Some("https://shop.example/p?k=v");
    let action = |navigation_type, is_get, target_is_main_frame, source_host: Option<&str>| {
        wry::AppleNavigationAction {
            navigation_type,
            is_get,
            user_initiated: true,
            target_is_main_frame,
            source: source_host.map(|host| wry::AppleNavigationSource {
                is_main_frame: true,
                scheme: "https".into(),
                host: host.into(),
                port: 0,
            }),
        }
    };
    // (WebKit's cause, GET, main frame, source host, paused, expected)
    let cases = [
        (
            LinkActivated,
            true,
            Some(true),
            Some("news.example"),
            false,
            clean,
        ),
        (Other, true, Some(true), Some("news.example"), false, clean),
        (Other, true, Some(true), None, false, clean),
        (
            LinkActivated,
            true,
            Some(true),
            Some("www.shop.example"),
            false,
            None,
        ),
        (
            LinkActivated,
            true,
            Some(true),
            Some("news.example"),
            true,
            None,
        ),
        (
            LinkActivated,
            false,
            Some(true),
            Some("news.example"),
            false,
            None,
        ),
        (
            LinkActivated,
            true,
            Some(false),
            Some("news.example"),
            false,
            None,
        ),
        (LinkActivated, true, None, Some("news.example"), false, None),
        (
            FormSubmitted,
            true,
            Some(true),
            Some("news.example"),
            false,
            None,
        ),
        (
            FormResubmitted,
            true,
            Some(true),
            Some("news.example"),
            false,
            None,
        ),
        (
            BackForward,
            true,
            Some(true),
            Some("news.example"),
            false,
            None,
        ),
        (Reload, true, Some(true), Some("news.example"), false, None),
    ];
    for (kind, is_get, main_frame, source, paused, expected) in cases {
        let action = action(kind, is_get, main_frame, source);
        let facts = apple_navigation_facts(target, &action);
        let mut state = TrackingCodeState::default();
        assert_eq!(
            state
                .replacement(&facts, true, || paused, std::time::Instant::now())
                .as_deref(),
            expected,
            "{kind:?} get={is_get} main={main_frame:?} source={source:?} paused={paused}"
        );
    }
}

#[test]
fn only_page_views_built_here_replace_a_navigation_and_a_popup_keeps_its_first_request() {
    let construction = include_str!("../construction.rs");
    assert!(construction.contains("TrackingCodeState::for_popup()"));
    assert!(construction.contains("if native_popup {"));
    // Work's own views, extension views and the probes never stop a
    // navigation for tracking codes: the shell would not reopen it there.
    for (name, source) in [
        (
            "agent_context",
            include_str!("../../platform/macos/agent_context.rs"),
        ),
        (
            "page_reader_probe",
            include_str!("../../platform/macos/page_reader_probe.rs"),
        ),
    ] {
        assert!(!source.contains("TrackingCodesRemoved"), "{name}");
        assert!(!source.contains("link_privacy"), "{name}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_frame_whose_site_cannot_be_named_never_speaks_for_the_tab() {
    use zephium_core::navigation::AppLinkSource;
    let source = |is_main_frame, scheme: &str, host: &str| wry::AppleNavigationSource {
        is_main_frame,
        scheme: scheme.into(),
        host: host.into(),
        port: 0,
    };
    assert_eq!(apple_app_link_source(None), Some(AppLinkSource::Unknown));
    assert_eq!(
        apple_app_link_source(Some(&source(false, "", ""))),
        None,
        "an opaque or oversized frame origin is refused"
    );
    assert_eq!(
        apple_app_link_source(Some(&source(false, "file", ""))),
        None
    );
    assert_eq!(
        apple_app_link_source(Some(&source(true, "", ""))),
        Some(AppLinkSource::Page)
    );
    assert_eq!(
        apple_app_link_source(Some(&source(false, "https", "widget.example"))),
        Some(AppLinkSource::Frame(
            zephium_core::permissions::PageOrigin::parse_exact("https://widget.example").unwrap()
        ))
    );
}

#[cfg(target_os = "macos")]
#[test]
fn only_a_click_in_the_tab_itself_sends_a_pairing_link_to_the_pairing_question() {
    use zephium_core::navigation::{PairingLink, PairingLinkRoute};
    let action = |navigation_type, target_is_main_frame, source_is_main_frame: Option<bool>| {
        wry::AppleNavigationAction {
            navigation_type,
            is_get: true,
            user_initiated: true,
            target_is_main_frame,
            source: source_is_main_frame.map(|is_main_frame| wry::AppleNavigationSource {
                is_main_frame,
                scheme: "https".into(),
                host: "news.example".into(),
                port: 0,
            }),
        }
    };
    let click = wry::AppleNavigationType::LinkActivated;
    let link = "ro-applet://pair?v=1&name=lara";
    let old = "zephium-applet://pair?v=1&name=lara";
    let pair = |link| Some(PairingLinkRoute::Pair(PairingLink::new(link).unwrap()));

    assert_eq!(
        apple_pairing_link_route(link, &action(click, Some(true), Some(true))),
        pair(link)
    );
    assert_eq!(
        apple_pairing_link_route(old, &action(click, Some(true), Some(true))),
        pair(old),
        "a link under the old name pairs too"
    );
    assert_eq!(
        apple_pairing_link_route(link, &action(click, None, Some(true))),
        pair(link),
        "a target=_blank link clicked in the tab itself"
    );
    for (navigation_type, target, source, why) in [
        (
            wry::AppleNavigationType::Other,
            Some(true),
            Some(true),
            "a script navigated",
        ),
        (
            wry::AppleNavigationType::FormSubmitted,
            Some(true),
            Some(true),
            "a form",
        ),
        (click, Some(true), Some(false), "a frame asked for the tab"),
        (click, Some(false), Some(true), "a link loaded into a frame"),
        (click, Some(false), Some(false), "a click inside a frame"),
        (click, None, Some(false), "a frame opened a new tab"),
        (click, Some(true), None, "no frame is named"),
    ] {
        assert_eq!(
            apple_pairing_link_route(link, &action(navigation_type, target, source)),
            Some(PairingLinkRoute::Drop),
            "{why}"
        );
    }
    // A script's `anchor.click()`, or a click event it dispatched, is
    // `LinkActivated` too; WebKit says no real click was being handled.
    for (target, why) in [
        (Some(true), "a script clicked a link in the tab"),
        (None, "a script clicked a target=_blank link"),
    ] {
        let scripted = wry::AppleNavigationAction {
            user_initiated: false,
            ..action(click, target, Some(true))
        };
        assert_eq!(
            apple_pairing_link_route(link, &scripted),
            Some(PairingLinkRoute::Drop),
            "{why}"
        );
    }
    for other in [
        "https://example.com/",
        "zoommtg://zoom.us/join",
        "ro-sync://pair?v=1",
    ] {
        assert_eq!(
            apple_pairing_link_route(other, &action(click, Some(true), Some(true))),
            None,
            "{other} goes on as before"
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_command_click_on_a_pairing_link_pairs_and_window_open_does_not() {
    use zephium_core::navigation::{PairingLink, PairingLinkRoute};
    let click = |user_initiated, source_is_main_frame| wry::AppleNavigationAction {
        navigation_type: wry::AppleNavigationType::LinkActivated,
        is_get: true,
        user_initiated,
        target_is_main_frame: Some(true),
        source: Some(wry::AppleNavigationSource {
            is_main_frame: source_is_main_frame,
            scheme: "https".into(),
            host: "news.example".into(),
            port: 0,
        }),
    };
    let link = "ro-applet://pair?v=1&name=lara";
    let old = "zephium-applet://pair?v=1&name=lara";
    for link in [link, old] {
        assert_eq!(
            apple_new_window_pairing_link_route(link, Some(&click(true, true))),
            Some(PairingLinkRoute::Pair(PairingLink::new(link).unwrap())),
            "a Command-click in the tab itself: {link}"
        );
    }
    for (replaced, why) in [
        (None, "window.open, or a web view WebKit asked for"),
        (Some(click(false, true)), "a script's click"),
        (Some(click(true, false)), "a Command-click inside a frame"),
    ] {
        assert_eq!(
            apple_new_window_pairing_link_route(link, replaced.as_ref()),
            Some(PairingLinkRoute::Drop),
            "{why}"
        );
    }
    for other in [
        "https://example.com/",
        "zoommtg://zoom.us/join",
        "ro-sync://pair?v=1",
    ] {
        assert_eq!(
            apple_new_window_pairing_link_route(other, None),
            None,
            "{other}"
        );
        assert_eq!(
            apple_new_window_pairing_link_route(other, Some(&click(true, true))),
            None,
            "{other}"
        );
    }
}

#[test]
fn a_webview2_origin_that_is_no_site_is_unknown_rather_than_the_tab() {
    use zephium_core::navigation::AppLinkSource;
    assert_eq!(webview2_app_link_source(None), AppLinkSource::Unknown);
    assert_eq!(
        webview2_app_link_source(Some("zoommtg://")),
        AppLinkSource::Unknown
    );
    assert_eq!(
        webview2_app_link_source(Some("not an origin")),
        AppLinkSource::Unknown
    );
    assert_eq!(
        webview2_app_link_source(Some("https://widget.example")),
        AppLinkSource::Frame(
            zephium_core::permissions::PageOrigin::parse_exact("https://widget.example").unwrap()
        )
    );
}

#[test]
fn a_new_browser_keeps_its_bootstrap_until_the_first_controller_is_proven() {
    let construction = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/host/construction.rs"
    ));
    // The environment hands back a built bootstrap; it closes it itself only
    // on failure or a missed deadline. Dropping the bootstrap closes it.
    let ensure = construction
        .split_once("fn ensure_windows_profile_environment_impl(")
        .expect("construction lost the environment bootstrap")
        .1;
    let hand_back = ensure
        .find(
            "if failure.is_none() && std::time::Instant::now() < deadline {
                let view = built",
        )
        .expect("every caller must get the built bootstrap back, not only Work");
    let close = ensure
        .find("wry::WebViewExtWindows::close(view)")
        .expect("construction lost the failed bootstrap close");
    assert!(hand_back < close);
    let drop_impl = construction
        .split_once("impl Drop for WindowsEnvironmentBootstrap {")
        .expect("the bootstrap lost its closing Drop")
        .1;
    assert!(drop_impl[..drop_impl
        .find(
            "
}"
        )
        .unwrap()]
        .contains("WebViewExtWindows::close(&mut self.view)"));

    // A tab or spare holds it in a local through every early return, and lets
    // it go only after its own controller is built and cross-checked.
    let tabs = construction
        .split_once("fn build_view_inner(")
        .expect("construction lost build_view_inner")
        .1
        .split_once("/// Why a profile's WebView2 environment could not be established.")
        .expect("construction lost build_view_inner's end")
        .0;
    assert_eq!(tabs.matches("environment_bootstrap").count(), 3);
    let held = tabs
        .find("Ok(bootstrap) => environment_bootstrap = bootstrap")
        .expect("tabs must keep the bootstrap the environment hands back");
    let built = tabs
        .find("builder.build_as_child(")
        .expect("construction lost its native build");
    let proven = tabs
        .find("controller process did not match its captured environment")
        .expect("construction lost its controller cross-check");
    let released = tabs
        .find("drop(environment_bootstrap);")
        .expect("tabs must release the bootstrap");
    assert!(held < built && built < proven && proven < released);

    // Extension management and agent controllers do the same.
    for (name, source, controller, count) in [
        (
            "extensions",
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/host/webext_windows.rs"
            )),
            "self.extension_view(",
            2,
        ),
        (
            "agent contexts",
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/host/agent_context.rs"
            )),
            "browser_process(view.view())",
            1,
        ),
    ] {
        let holds: Vec<_> = source
            .match_indices("let environment_bootstrap = self")
            .collect();
        assert_eq!(holds.len(), count, "{name} must keep every bootstrap");
        for (held, _) in holds {
            let rest = &source[held..];
            let built = rest.find(controller).expect(name);
            let released = rest.find("drop(environment_bootstrap);").expect(name);
            assert!(
                built < released,
                "{name} released its bootstrap before its controller"
            );
        }
    }
}

#[test]
fn refused_child_frames_cannot_consume_main_frame_feedback_rate_limit() {
    let clocks = [Cell::new(None), Cell::new(None)];
    let now = std::time::Instant::now();
    assert!(admit_native_url_refusal(
        wry::NativeUrlTarget::Subframe,
        &clocks,
        now
    ));
    assert!(admit_native_url_refusal(
        wry::NativeUrlTarget::MainFrame,
        &clocks,
        now
    ));
    assert!(!admit_native_url_refusal(
        wry::NativeUrlTarget::Subframe,
        &clocks,
        now
    ));
    assert!(!admit_native_url_refusal(
        wry::NativeUrlTarget::NewWindow,
        &clocks,
        now
    ));
    assert!(admit_native_url_refusal(
        wry::NativeUrlTarget::NewWindow,
        &clocks,
        now + std::time::Duration::from_secs(1)
    ));
}

#[test]
fn notification_grant_source_exists_only_for_windows_human_views() {
    assert!(matches!(
        raw_content_permission_on(wry::PermissionKind::Notifications, false),
        wry::PermissionResponse::Deny
    ));
    assert!(matches!(
        raw_content_permission_on(wry::PermissionKind::Notifications, true),
        wry::PermissionResponse::Prompt
    ));
    assert!(zephium_core::permissions::SitePermissionKind::Notifications
        .page()
        .is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn a_link_opened_in_a_new_tab_is_judged_by_its_opener_and_a_new_views_own_load_is_not() {
    use wry::AppleNavigationType::{FormSubmitted, LinkActivated, Other};
    use zephium_core::protection::{resolve, ProtectionDefaults, RoomProtection};
    let room = |strict| {
        resolve(
            &RoomProtection {
                strict: if strict {
                    zephium_core::protection::Choice::On
                } else {
                    zephium_core::protection::Choice::Inherit
                },
                ..RoomProtection::default()
            },
            &ProtectionDefaults::default(),
            None,
        )
    };
    let action = |navigation_type, is_get, source: Option<&str>| wry::AppleNavigationAction {
        navigation_type,
        is_get,
        user_initiated: true,
        target_is_main_frame: Some(true),
        source: source.map(|host| wry::AppleNavigationSource {
            is_main_frame: true,
            scheme: "https".into(),
            host: host.into(),
            port: 0,
        }),
    };
    let shop = "https://shop.example/b";
    // (protection, the action, load without referrer, override referrer)
    let cases = [
        // A Command-click or middle click: wry asks with the opener's click,
        // whose frame is the opener's page. A strict room to another site
        // cuts the request (Request) ...
        (
            Some(room(true)),
            action(LinkActivated, true, Some("news.example")),
            true,
            None,
        ),
        // ... a form's post keeps its body and gets an empty Referer (Header) ...
        (
            Some(room(true)),
            action(FormSubmitted, false, Some("news.example")),
            false,
            Some(""),
        ),
        // ... and the same site, or an ordinary room, keeps WebKit's own (Keep).
        (
            Some(room(true)),
            action(LinkActivated, true, Some("www.shop.example")),
            false,
            None,
        ),
        (
            Some(room(false)),
            action(LinkActivated, true, Some("news.example")),
            false,
            None,
        ),
        (
            None,
            action(LinkActivated, true, Some("news.example")),
            false,
            None,
        ),
        // The new view's own, app-started load names no asking frame: Keep.
        // That is why the opener's click decides the copy (wry
        // `opened_copy_cuts_referrer`).
        (Some(room(true)), action(Other, true, None), false, None),
    ];
    for (protection, action, without, header) in cases {
        let preferences = navigation_preferences(protection, shop, &action);
        assert_eq!(
            (
                preferences.load_without_referrer,
                preferences.override_referrer.as_deref()
            ),
            (without, header),
            "{action:?} strict {:?}",
            protection.map(|p| p.strict)
        );
    }
}
