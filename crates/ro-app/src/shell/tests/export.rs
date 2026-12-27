use super::*;
use ro_core::bookmarks::BookmarkNode;
use ro_core::export::{ExportKind, ExportRefusal};

fn exporting(
    shell: &mut Shell,
    kind: ExportKind,
) -> std::sync::mpsc::Receiver<Result<String, ExportRefusal>> {
    let (send, receive) = std::sync::mpsc::channel();
    shell.handle(Command::Export {
        kind,
        done: crate::ExportCompletion::new(move |reply| {
            let _ = send.send(reply);
        }),
    });
    receive
}

/// Runs the real read worker, as the actor's reader thread would, and hands its
/// answer back to the shell.
fn drive(shell: &mut Shell, store: &Arc<FakeStore>, queue: &crate::store_reads::StoreReadQueue) {
    let mut answers = 0;
    crate::store_reads::drain_for_test(store.clone(), queue, |result| {
        answers += 1;
        shell.handle(Command::StoreRead(result));
    });
    assert_eq!(answers, 1, "the reader must answer an export");
}

fn exporter(store: FakeStore) -> (Shell, Arc<FakeStore>, crate::store_reads::StoreReadQueue) {
    let store = Arc::new(store);
    let (mut shell, _engine, _screen) = setup_with(store.clone());
    shell.handle(Command::Bootstrap);
    let queue = crate::store_reads::StoreReadQueue::new();
    shell.store_reads = Some(queue.clone());
    (shell, store, queue)
}

#[test]
fn bookmarks_leave_as_a_netscape_file_with_their_folders() {
    let node = |id, parent, url: Option<&str>, title: &str, children| BookmarkNode {
        id,
        parent,
        url: url.map(str::to_owned),
        title: title.into(),
        children,
    };
    let (mut shell, store, queue) = exporter(FakeStore {
        bookmark_tree: vec![
            node(1, None, None, "Reading & news", 1),
            node(2, Some(1), Some("https://www.rust-lang.org/"), "Rust", 0),
        ],
        ..Default::default()
    });
    let profile = shell.windows.focused().unwrap().profile;

    let reply = exporting(&mut shell, ExportKind::Bookmarks);
    drive(&mut shell, &store, &queue);
    assert_eq!(*store.whole_reads.lock().unwrap(), [profile]);

    let html = reply.recv().unwrap().unwrap();
    assert!(html.starts_with("<!DOCTYPE NETSCAPE-Bookmark-file-1>"));
    assert!(html.contains("<DT><H3>Reading &amp; news</H3>"));
    assert!(html.contains("<DT><A HREF=\"https://www.rust-lang.org/\">Rust</A>"));
}

#[test]
fn history_leaves_as_a_csv_with_every_visit_across_pages() {
    let (mut shell, store, queue) = exporter(FakeStore::default());
    let profile = shell.windows.focused().unwrap().profile;
    for at in 0..450 {
        store.record_visit(
            profile,
            format!("https://site{at}.example/"),
            if at == 0 {
                "=SUM(A1)".into()
            } else {
                format!("Page {at}")
            },
            ro_core::logins::Jar::Main,
        );
    }

    let reply = exporting(&mut shell, ExportKind::History);
    drive(&mut shell, &store, &queue);
    assert_eq!(
        *store.whole_reads.lock().unwrap(),
        [profile; 3],
        "200, 200 and 50 visits, all of the focused profile"
    );
    let csv = reply.recv().unwrap().unwrap();
    let lines: Vec<&str> = csv.split("\r\n").filter(|line| !line.is_empty()).collect();
    assert_eq!(lines[0], "date,title,url");
    assert_eq!(lines.len(), 451, "every visit, beyond one page of 200");
    let urls: std::collections::HashSet<&str> = lines[1..]
        .iter()
        .map(|line| line.rsplit(',').next().unwrap())
        .collect();
    assert_eq!(urls.len(), 450);
    assert!(lines[1..]
        .iter()
        .any(|line| line.ends_with(",\"'=SUM(A1)\",https://site0.example/")));
}

#[test]
fn a_private_window_has_nothing_to_export_and_never_reads_the_store() {
    let (mut shell, _store, queue) = exporter(FakeStore::default());
    shell.handle(Command::Run("window.newPrivate".into()));

    for kind in [ExportKind::Bookmarks, ExportKind::History] {
        let reply = exporting(&mut shell, kind);
        assert_eq!(reply.recv().unwrap(), Err(ExportRefusal::Private));
    }
    assert_eq!(queue.pending_surface_calls_for_test(), 0);
}

#[test]
fn only_one_export_runs_at_a_time_and_a_shutdown_answers_the_one_waiting() {
    let (mut shell, _store, queue) = exporter(FakeStore::default());
    let first = exporting(&mut shell, ExportKind::History);
    let second = exporting(&mut shell, ExportKind::Bookmarks);
    assert_eq!(second.recv().unwrap(), Err(ExportRefusal::Unavailable));
    assert!(first.try_recv().is_err());
    assert_eq!(queue.pending_surface_calls_for_test(), 1);

    shell.fail_pending_bookmark_calls();
    assert_eq!(first.recv().unwrap(), Err(ExportRefusal::Unavailable));
}

#[test]
fn a_history_read_failure_refuses_export_instead_of_claiming_an_empty_backup() {
    let (mut shell, store, queue) = exporter(FakeStore::default());
    // The store refuses a profile it cannot read; it never says it is empty.
    store
        .history_unreadable
        .store(true, std::sync::atomic::Ordering::Release);
    let reply = exporting(&mut shell, ExportKind::History);
    drive(&mut shell, &store, &queue);
    assert_eq!(reply.recv().unwrap(), Err(ExportRefusal::Unavailable));
}
