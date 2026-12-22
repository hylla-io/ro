//! The warning before a page without https: the shell's part. The engine
//! stops the page (`EngineEvent::NavigationBlocked` with `NotPrivate`); the
//! shell tries https once, or shows the notice, and opens a host anyway in
//! one room until quit.

use super::*;
use crate::SpaceCommand;
use ro_core::ports::engine::{NavigationBlockReason, NavigationFailureReason};
use ro_core::preferences::HTTPS_WARNING_KEY;
use ro_core::protection::{Choice, ProtectionOption};
use ro_ipc::{TabBlockReason, TabFailure, TabFailureReason};

fn loads(engine: &FakeEngine, id: ItemId) -> Vec<String> {
    engine
        .calls()
        .into_iter()
        .filter_map(|call| {
            call.strip_prefix(&format!("navigate {id} "))
                .or_else(|| call.strip_prefix(&format!("create {id} ")))
                .and_then(|rest| rest.split(' ').next())
                .map(str::to_owned)
        })
        .collect()
}

fn last_load(engine: &FakeEngine, id: ItemId) -> Option<String> {
    loads(engine, id).pop()
}

fn failure(screen: &Screen, id: ItemId) -> Option<TabFailure> {
    last(screen)
        .tabs
        .into_iter()
        .find(|tab| tab.id == id.to_string())
        .and_then(|tab| tab.failure)
}

fn stopped(id: ItemId, url: &str) -> Command {
    Command::Engine(EngineEvent::NavigationBlocked {
        id,
        url: url.into(),
        reason: NavigationBlockReason::NotPrivate,
        request: None,
        can_continue: true,
    })
}

fn failed(id: ItemId, url: &str) -> Command {
    Command::Engine(EngineEvent::NavigationFailureReported {
        id,
        reason: NavigationFailureReason::Unreachable,
        url: Some(url.into()),
        replaced_page: true,
    })
}

fn warned() -> (Shell, Arc<FakeEngine>, Screen) {
    let (mut shell, engine, screen) = setup();
    shell.handle(Command::Bootstrap);
    shell.operation_set_app_setting(HTTPS_WARNING_KEY.into(), "true".into());
    (shell, engine, screen)
}

fn assert_notice(screen: &Screen, id: ItemId, url: &str) {
    let shown = failure(screen, id).expect("the notice shows");
    assert_eq!(shown.reason, TabFailureReason::Blocked);
    assert_eq!(shown.blocked, Some(TabBlockReason::NotPrivate));
    assert_eq!(shown.url, url);
    assert!(shown.can_continue, "it can be opened anyway");
    assert!(shown.covers_page);
}

#[test]
fn a_page_without_https_is_tried_over_https_once_then_the_notice_shows() {
    let (mut shell, engine, screen) = warned();
    let id = active_id(&screen);
    navigate_and_commit(&mut shell, id, "https://news.example/");

    // The shell no longer tries https itself: the view stops the page.
    shell.handle(Command::Navigate {
        id,
        input: "http://plain.example/news".into(),
    });
    assert_eq!(
        last_load(&engine, id).as_deref(),
        Some("http://plain.example/news")
    );
    shell.handle(stopped(id, "http://plain.example/news"));
    assert_eq!(failure(&screen, id), None, "the try shows no notice yet");
    assert_eq!(
        last_load(&engine, id).as_deref(),
        Some("https://plain.example/news")
    );

    // The try fails: the notice names the address asked for, and nothing
    // loads over http.
    shell.handle(failed(id, "https://plain.example/news"));
    assert_notice(&screen, id, "http://plain.example/news");
    assert_eq!(
        last_load(&engine, id).as_deref(),
        Some("https://plain.example/news")
    );

    // Go back: the page that was showing is there again.
    shell.handle(Command::LeaveBlockedPage(id));
    assert_eq!(failure(&screen, id), None);
    let shown = last(&screen)
        .tabs
        .into_iter()
        .find(|tab| tab.id == id.to_string())
        .unwrap();
    assert_eq!(shown.url.as_deref(), Some("https://news.example/"));

    // The same host again: https failed for it, so the notice comes at once.
    shell.handle(Command::Navigate {
        id,
        input: "http://plain.example/other".into(),
    });
    shell.handle(stopped(id, "http://plain.example/other"));
    assert_notice(&screen, id, "http://plain.example/other");
    assert_eq!(
        last_load(&engine, id).as_deref(),
        Some("http://plain.example/other"),
        "no second try"
    );
}

#[test]
fn a_site_whose_https_sends_the_tab_back_to_http_shows_the_notice() {
    let (mut shell, engine, screen) = warned();
    let id = active_id(&screen);
    shell.handle(Command::Navigate {
        id,
        input: "http://loop.example/".into(),
    });
    shell.handle(stopped(id, "http://loop.example/"));
    assert_eq!(
        last_load(&engine, id).as_deref(),
        Some("https://loop.example/")
    );
    // The https page redirects to http, which the view stops too.
    shell.handle(stopped(id, "http://loop.example/"));
    assert_notice(&screen, id, "http://loop.example/");
    assert_eq!(
        loads(&engine, id)
            .iter()
            .filter(|load| load.as_str() == "https://loop.example/")
            .count(),
        1,
        "https is tried once"
    );
}

#[test]
fn an_address_that_cannot_be_tried_over_https_shows_the_notice_at_once() {
    let (mut shell, engine, screen) = warned();
    let id = active_id(&screen);
    for address in ["http://93.184.216.34/", "http://plain.example:8080/"] {
        shell.handle(Command::Navigate {
            id,
            input: address.into(),
        });
        shell.handle(stopped(id, address));
        assert_notice(&screen, id, address);
        assert_eq!(last_load(&engine, id).as_deref(), Some(address));
        shell.handle(Command::LeaveBlockedPage(id));
    }
}

#[test]
fn opened_anyway_a_host_opens_in_that_room_only_until_quit() {
    let (mut shell, engine, screen) = warned();
    let id = active_id(&screen);
    let address = "http://93.184.216.34/page";
    shell.handle(Command::Navigate {
        id,
        input: address.into(),
    });
    shell.handle(stopped(id, address));
    assert_notice(&screen, id, address);

    shell.handle(Command::ContinuePastBlock {
        id,
        url: address.into(),
    });
    let calls = engine.calls();
    assert!(
        calls.contains(&format!("insecure-hosts {id} 93.184.216.34")),
        "{calls:?}"
    );
    assert!(
        !calls.iter().any(|call| call.starts_with("allow-blocked")),
        "the lists' own allowance is not touched"
    );
    assert_eq!(last_load(&engine, id).as_deref(), Some(address));
    commit_url(&mut shell, id, address);
    present_committed(&mut shell, id, address);
    assert_eq!(failure(&screen, id), None);

    // Another tab of the same room whose view did not know yet: it opens.
    shell.handle(Command::OpenUrl {
        input: "http://93.184.216.34/other".into(),
        new_tab: true,
    });
    let sibling = active_id(&screen);
    assert_ne!(sibling, id);
    shell.handle(stopped(sibling, "http://93.184.216.34/other"));
    assert_eq!(failure(&screen, sibling), None);
    assert!(engine
        .calls()
        .contains(&format!("insecure-hosts {sibling} 93.184.216.34")));
    assert_eq!(
        last_load(&engine, sibling).as_deref(),
        Some("http://93.184.216.34/other")
    );

    // Another room: still warned about.
    let made = shell.handle_operation(Command::Space(Box::new(SpaceCommand::Create {
        name: "Bank".into(),
        look: ro_core::spaces::SpaceLook::default(),
        jar: crate::JarChoice::Main,
    })));
    assert_ne!(made.outcome, OperationOutcome::Rejected);
    let elsewhere = active_id(&screen);
    shell.handle(Command::Navigate {
        id: elsewhere,
        input: address.into(),
    });
    shell.handle(stopped(elsewhere, address));
    assert_notice(&screen, elsewhere, address);
    assert!(!engine
        .calls()
        .iter()
        .any(|call| call.starts_with(&format!("insecure-hosts {elsewhere} 93."))));
}

#[test]
fn a_room_can_warn_with_the_app_setting_off_and_the_rest_still_upgrade_quietly() {
    let (mut shell, engine, screen) = setup();
    shell.handle(Command::Bootstrap);
    let home_tab = active_id(&screen);
    // A room that follows the app setting, off: tried quietly.
    shell.handle(Command::Navigate {
        id: home_tab,
        input: "http://plain.example/".into(),
    });
    assert_eq!(
        last_load(&engine, home_tab).as_deref(),
        Some("https://plain.example/")
    );
    let made = shell.handle_operation(Command::Space(Box::new(SpaceCommand::Create {
        name: "Bank".into(),
        look: ro_core::spaces::SpaceLook::default(),
        jar: crate::JarChoice::Main,
    })));
    assert_ne!(made.outcome, OperationOutcome::Rejected);
    let bank_tab = active_id(&screen);
    navigate_and_commit(&mut shell, bank_tab, "https://bank.example/");
    let bank = shell.windows.focused().unwrap().space;
    let set = shell.handle_operation(Command::Space(Box::new(SpaceCommand::SetProtection {
        id: bank,
        option: ProtectionOption::HttpsWarning,
        choice: Choice::On,
    })));
    assert_eq!(set.outcome, OperationOutcome::Applied);
    assert!(engine
        .set_protection
        .lock()
        .unwrap()
        .iter()
        .any(|(id, eff)| *id == bank_tab && eff.https_warning));

    shell.handle(Command::Navigate {
        id: bank_tab,
        input: "http://plain.example/".into(),
    });
    assert_eq!(
        last_load(&engine, bank_tab).as_deref(),
        Some("http://plain.example/"),
        "the view stops it"
    );
}

#[test]
fn a_new_tab_opened_at_a_page_without_https_tries_https_in_its_blank_view() {
    let (mut shell, engine, screen) = warned();
    shell.handle(Command::OpenUrl {
        input: "http://plain.example/".into(),
        new_tab: true,
    });
    let id = active_id(&screen);
    assert_eq!(
        last_load(&engine, id).as_deref(),
        Some("http://plain.example/"),
        "the view is asked for at the address"
    );
    // The engine names the stop before it builds the view on a blank page.
    shell.handle(stopped(id, "http://plain.example/"));
    assert_eq!(
        last_load(&engine, id).as_deref(),
        Some("https://plain.example/")
    );
    commit_url(&mut shell, id, "about:blank");
    commit_url(&mut shell, id, "https://plain.example/");
    present_committed(&mut shell, id, "https://plain.example/");
    let shown = last(&screen)
        .tabs
        .into_iter()
        .find(|tab| tab.id == id.to_string())
        .unwrap();
    assert_eq!(shown.failure, None);
    assert_eq!(shown.url.as_deref(), Some("https://plain.example/"));
}

#[test]
fn a_new_tab_opened_at_an_address_https_cannot_reach_shows_the_notice_over_its_blank_view() {
    let (mut shell, _engine, screen) = warned();
    shell.handle(Command::OpenUrl {
        input: "http://93.184.216.34/".into(),
        new_tab: true,
    });
    let id = active_id(&screen);
    shell.handle(stopped(id, "http://93.184.216.34/"));
    commit_url(&mut shell, id, "about:blank");
    present_committed(&mut shell, id, "about:blank");
    assert_notice(&screen, id, "http://93.184.216.34/");
    let shown = last(&screen)
        .tabs
        .into_iter()
        .find(|tab| tab.id == id.to_string())
        .unwrap();
    assert_eq!(
        shown.url, None,
        "the stand-in blank page is not the tab's page"
    );
    assert!(!shown.loading);
}

#[test]
fn where_the_engine_keeps_no_room_protection_nothing_changes() {
    let (mut shell, engine, screen) = warned();
    engine
        .no_room_protection
        .store(true, std::sync::atomic::Ordering::Release);
    let id = active_id(&screen);
    shell.handle(Command::Navigate {
        id,
        input: "http://plain.example/".into(),
    });
    assert_eq!(
        last_load(&engine, id).as_deref(),
        Some("https://plain.example/"),
        "the quiet https try stands"
    );
}
