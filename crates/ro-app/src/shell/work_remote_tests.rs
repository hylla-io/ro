//! Work another of the owner's computers asked for, end to end over a scripted
//! model: what it is offered, what it can never reach, and that nothing of it
//! stays.
use super::work_lead_tests::{
    call, command, finish, model, notes, outcome, reads, redirected, Turns,
};
use super::work_planning_tests::{drive, fixture};
use crate::shell::CommandQueue;
use crate::work_agent::{WorkAgentBrowseRequest, WorkBrowserOutcome};
use crate::work_lead::remote::tests::{every_tool_name, FakeHold, FakeNames};
use crate::work_lead::remote::{RemoteEnd, RemoteNo, RemoteRun, RemoteUse, TOOLS};
use crate::work_lead::{scratch, LeadModel, WorkLeadModels, WorkLeadService};
use crate::{Handle, Shell};
use ro_core::ids::ProfileId;
use ro_core::work::{model::*, personal::*, port::*, runtime::*, search::*, *};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SOON: Duration = Duration::from_secs(10);
const LIMIT: u64 = 3_000_000;

fn engine() -> ro_agentic::BrowserSearch {
    ro_agentic::BrowserSearch::try_new(ro_core::search::SearchEngine::DuckDuckGo, "").unwrap()
}
fn models(client: Arc<dyn WorkModelClient>) -> WorkLeadModels {
    let lead = LeadModel {
        client,
        ..model(Arc::new(Turns(|_, _| vec![])))
    };
    WorkLeadModels {
        lead: lead.clone(),
        page: lead.clone(),
        light: lead,
    }
}

struct Bench {
    shell: Shell,
    queue: CommandQueue,
    handle: Handle,
    profile: ProfileId,
    work: WorkId,
}
impl Bench {
    async fn new(objective: &str) -> Self {
        let store = Arc::new(ro_store::SqliteStore::in_memory().unwrap());
        let (mut shell, queue, handle, profile) = fixture(store);
        let work = WorkId::generate();
        drive(
            &mut shell,
            &queue,
            scratch::create(&handle, profile, work, objective),
        )
        .await
        .unwrap();
        Self {
            shell,
            queue,
            handle,
            profile,
            work,
        }
    }
    async fn run(
        &mut self,
        client: Arc<dyn WorkModelClient>,
        remote: &RemoteRun,
        browse: fn(WorkAgentBrowseRequest) -> WorkBrowserOutcome,
    ) -> RemoteEnd {
        self.run_with(client, remote, browse, |_| true).await
    }
    /// [`Self::run`], where `outside` says which names lead outside.
    async fn run_with(
        &mut self,
        client: Arc<dyn WorkModelClient>,
        remote: &RemoteRun,
        browse: fn(WorkAgentBrowseRequest) -> WorkBrowserOutcome,
        outside: fn(&str) -> bool,
    ) -> RemoteEnd {
        let service = WorkLeadService::new(self.handle.clone());
        let search = engine();
        let end = service.run_remote(
            self.profile,
            command(self.work, WorkRevision::INITIAL),
            remote.gate(&models(client)),
            &search,
            |_, request| async move { Ok(browse(request)) },
            Arc::new(FakeNames(outside)),
            remote.clone(),
        );
        let end = tokio::time::timeout(SOON, drive(&mut self.shell, &self.queue, end))
            .await
            .expect("the run ended")
            .unwrap();
        tokio::time::timeout(SOON, remote.close())
            .await
            .expect("nothing is left open");
        end
    }
    async fn execution(&mut self) -> WorkExecutionFact {
        let read = self
            .handle
            .work_projection(self.profile, self.work)
            .unwrap();
        let WorkReply::Runtime(state) = drive(&mut self.shell, &self.queue, read)
            .await
            .unwrap()
            .reply
        else {
            panic!("a projection")
        };
        state.executions.last().unwrap().clone()
    }
    async fn discard(&mut self) -> Result<(), WorkError> {
        drive(
            &mut self.shell,
            &self.queue,
            scratch::discard(&self.handle, self.profile, self.work),
        )
        .await
    }
    async fn asks(&mut self, request: WorkRequest) -> Result<WorkReply, WorkError> {
        let sent = self
            .handle
            .submit_work_document(request, Some(self.profile))?;
        drive(&mut self.shell, &self.queue, sent)
            .await
            .map(|answer| answer.reply)
    }
    async fn stands(&mut self) -> bool {
        let id = self.work;
        self.asks(WorkRequest::Read { id }).await.is_ok()
    }
}
fn remote(hold: &Arc<FakeHold>) -> RemoteRun {
    RemoteRun::new(hold.clone(), LIMIT)
}
fn no_page(_: WorkAgentBrowseRequest) -> WorkBrowserOutcome {
    panic!("no page opens")
}

/// Keeps every request it is sent, whole.
struct Seen {
    turns: fn(usize, &str) -> Vec<WorkModelPart>,
    texts: Mutex<Vec<String>>,
    tools: Mutex<Vec<Vec<String>>>,
}
impl Seen {
    fn new(turns: fn(usize, &str) -> Vec<WorkModelPart>) -> Arc<Self> {
        Arc::new(Self {
            turns,
            texts: Mutex::default(),
            tools: Mutex::default(),
        })
    }
    fn all(&self) -> String {
        self.texts.lock().unwrap().join("\n")
    }
}
impl WorkModelClient for Seen {
    fn call<'a>(
        &'a self,
        request: WorkModelRequest,
        events: &'a (dyn Fn(WorkModelEvent) + Send + Sync),
    ) -> WorkModelFuture<'a> {
        let mut text = String::new();
        for block in &request.system {
            text.push_str(&block.text);
        }
        for message in &request.messages {
            match message {
                WorkModelMessage::User(parts) => {
                    for part in parts {
                        if let WorkModelPart::Text(said) = part {
                            text.push_str(said);
                        }
                    }
                }
                WorkModelMessage::ToolResults(results) => {
                    for result in results {
                        text.push_str(&result.content);
                    }
                }
                WorkModelMessage::Assistant(_) => {}
            }
        }
        self.texts.lock().unwrap().push(text);
        self.tools
            .lock()
            .unwrap()
            .push(request.tools.iter().map(|tool| tool.name.clone()).collect());
        Box::pin(async move { Turns(self.turns).call(request, events).await })
    }
}

#[tokio::test]
async fn every_tool_of_the_app_has_a_decision_for_remote_runs() {
    let mut bench = Bench::new("Anything").await;
    let folder = tempfile::tempdir().unwrap();
    let WorkRuntimeIntent::BeginAgent { mut grant, limits } =
        command(bench.work, WorkRevision::INITIAL).intent
    else {
        panic!()
    };
    grant.lead = Some(model(Arc::new(Turns(|_, _| vec![]))).entry.model);
    let mut begin = command(bench.work, WorkRevision::INITIAL);
    begin.intent = WorkRuntimeIntent::BeginAgent {
        grant: grant.clone(),
        limits,
    };
    let admitted = bench.handle.work_command(bench.profile, begin).unwrap();
    let WorkReply::AgentAdmitted {
        projection,
        receipt,
        ..
    } = drive(&mut bench.shell, &bench.queue, admitted)
        .await
        .unwrap()
        .reply
    else {
        panic!("admitted")
    };
    let node = projection.executions[0].spec.nodes[0].node;
    let service = crate::work_runtime::WorkRuntimeService::new(bench.handle.clone());
    let attempt = drive(
        &mut bench.shell,
        &bench.queue,
        service.begin_node(
            bench.profile,
            bench.work,
            receipt.applied_revision,
            receipt.execution,
            node,
        ),
    )
    .await
    .unwrap();
    let names = every_tool_name(
        attempt.probe(),
        bench.handle.clone(),
        bench.profile,
        grant,
        limits,
        attempt.node().outputs[0].clone(),
        folder
            .path()
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
    );
    for expected in [
        "web_search",
        "read_block",
        "remember",
        "describe_project",
        "bash",
        "github_mine",
    ] {
        assert!(
            names.iter().any(|name| name == expected),
            "{expected} was not collected"
        );
    }
    let undecided: Vec<&String> = names
        .iter()
        .filter(|name| !TOOLS.iter().any(|(known, _)| known == name))
        .collect();
    assert!(
        undecided.is_empty(),
        "say in remote::TOOLS whether a remote run may use: {undecided:?}"
    );
}

#[tokio::test]
async fn a_remote_run_is_offered_only_listed_tools() {
    let client = Seen::new(|_, _| finish());
    let mut bench = Bench::new("Hetzner cloud prices").await;
    let run = remote(&Arc::default());
    let end = bench.run(client.clone(), &run, no_page).await;
    assert!(matches!(end, RemoteEnd::Finished { .. }), "{end:?}");
    let mut offered = client.tools.lock().unwrap()[0].clone();
    offered.sort_unstable();
    assert_eq!(
        offered,
        [
            "create",
            "finish",
            "read_canvas",
            "revise",
            "web_fetch",
            "web_search"
        ]
    );
    assert!(run.total() > 0);
}

#[tokio::test]
async fn a_remote_run_that_calls_an_unoffered_tool_is_refused() {
    fn turns(turn: usize, seen: &str) -> Vec<WorkModelPart> {
        if turn > 0 {
            for (name, _) in TOOLS.iter().filter(|(_, u)| *u == RemoteUse::Never) {
                assert!(
                    seen.contains(&format!("{name} is not a tool of this run")),
                    "{name}: {seen}"
                );
            }
            assert!(seen.contains("mcp__notes__read is not a tool of this run"));
            return finish();
        }
        TOOLS
            .iter()
            .filter(|(_, decided)| *decided == RemoteUse::Never)
            .map(|(name, _)| *name)
            .chain(["mcp__notes__read"])
            .map(|name| {
                // Arguments an ordinary run would act on.
                call(
                    name,
                    name,
                    json!({
                        "question": "May I?", "options": ["Yes", "No"], "folder": "/tmp",
                        "why": "To look.", "name": "show-what-you-can-do", "query": "a",
                        "title": "Stay", "helper": "browser", "goal": "Find a home",
                    }),
                )
            })
            .collect()
    }
    let mut bench = Bench::new("Hetzner cloud prices").await;
    let run = remote(&Arc::default());
    let end = bench.run(Arc::new(Turns(turns)), &run, no_page).await;
    assert!(matches!(end, RemoteEnd::Finished { .. }), "{end:?}");
    let execution = bench.execution().await;
    assert!(execution.parts.is_empty());
    assert!(execution.steps.iter().all(|step| matches!(
        step.kind,
        WorkStepKindV1::Turn | WorkStepKindV1::Publish | WorkStepKindV1::Finish { .. }
    )));
}

#[tokio::test]
async fn a_remote_run_reads_no_memory_skill_folder_or_earlier_work() {
    let client = Seen::new(|_, _| finish());
    let mut bench = Bench::new("Plan a study week like the last one").await;
    bench
        .asks(WorkRequest::Personal(WorkPersonalRequest::Remember {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".into(),
            text: "Prefers marmalade".into(),
            kind: WorkMemoryKindV1::Preference,
            work: None,
            execution: None,
            now_ms: 1,
        }))
        .await
        .unwrap();
    drive(
        &mut bench.shell,
        &bench.queue,
        scratch::create(
            &bench.handle,
            bench.profile,
            WorkId::generate(),
            "Buy rutabaga",
        ),
    )
    .await
    .unwrap();
    let run = remote(&Arc::default());
    let end = bench.run(client.clone(), &run, no_page).await;
    assert!(matches!(end, RemoteEnd::Finished { .. }), "{end:?}");
    let seen = client.all();
    assert!(seen.contains("Plan a study week"));
    for never in [
        "marmalade",
        "rutabaga",
        "Skills for workflows",
        "Saved memory",
        "Folders for",
    ] {
        assert!(!seen.contains(never), "{never}");
    }
    let execution = bench.execution().await;
    assert!(execution.inputs.is_empty());
    assert!(execution.agent_grant().unwrap().private);

    // A command that names a folder or a skill is not a remote one.
    for change in [
        (|grant: &mut WorkAgentGrantV1| grant.folders = vec!["/tmp".into()])
            as fn(&mut WorkAgentGrantV1),
        |grant| grant.skill = Some("trip".into()),
    ] {
        let mut asked = command(bench.work, WorkRevision::INITIAL);
        let WorkRuntimeIntent::BeginAgent { grant, .. } = &mut asked.intent else {
            panic!()
        };
        change(grant);
        let run = remote(&Arc::default());
        let refused = WorkLeadService::new(bench.handle.clone())
            .run_remote(
                bench.profile,
                asked,
                run.gate(&models(client.clone())),
                &engine(),
                |_, request| async move { Ok(no_page(request)) },
                Arc::new(FakeNames(|_| true)),
                run.clone(),
            )
            .await;
        assert_eq!(refused, Err(WorkError::Invalid));
    }
}

#[tokio::test]
async fn a_remote_budget_never_grows_and_asks_nobody() {
    // Looks at the canvas for ever: each turn costs 2,800 millionths.
    fn turns(turn: usize, _: &str) -> Vec<WorkModelPart> {
        if turn.is_multiple_of(2) {
            vec![call("c", "read_canvas", json!({}))]
        } else {
            vec![call(
                "o",
                "create",
                json!({"kind": "list", "title": format!("List {turn}"), "data": {
                    "items": [{"title": format!("Item {turn}")}]}}),
            )]
        }
    }
    let mut bench = Bench::new("Anything").await;
    let hold = Arc::new(FakeHold::default());
    let run = RemoteRun::new(hold, 45_000);
    let end = bench.run(Arc::new(Turns(turns)), &run, no_page).await;
    assert_eq!(end, RemoteEnd::Spent);
    assert!(run.total() > 0 && run.total() <= 45_000, "{}", run.total());
    let execution = bench.execution().await;
    assert!(!execution
        .steps
        .iter()
        .any(|step| matches!(step.kind, WorkStepKindV1::Ask { .. })));
    assert_eq!(execution.spec.limits.cost_micro_usd, 45_000);
}

fn results_page(request: &WorkAgentBrowseRequest) -> Option<WorkBrowserOutcome> {
    request.results.as_ref().map(|_| {
        outcome(
            Some(WorkSearchPage::Results(vec![WorkSearchHit {
                title: "Hetzner Cloud".into(),
                url: "https://www.hetzner.com/cloud".into(),
                snippet: None,
            }])),
            vec![],
        )
    })
}

#[tokio::test]
async fn every_model_turn_and_tool_call_asks_the_hold() {
    fn turns(turn: usize, _: &str) -> Vec<WorkModelPart> {
        match turn {
            0 => vec![call("s", "web_search", json!({"query": "hetzner cloud"}))],
            1 => vec![call(
                "f",
                "web_fetch",
                json!({"url": "https://www.hetzner.com/cloud"}),
            )],
            _ => finish(),
        }
    }
    fn browse(request: WorkAgentBrowseRequest) -> WorkBrowserOutcome {
        assert!(request.image_entry_blocked);
        assert!(request.confirm.is_none());
        assert!(request.private_run && !request.allow_edits);
        results_page(&request).unwrap_or_else(|| notes(request, "CX22 costs 3.79 EUR a month"))
    }
    let mut bench = Bench::new("Hetzner cloud prices").await;
    let hold = Arc::new(FakeHold::default());
    let run = remote(&hold);
    let end = bench.run(Arc::new(Turns(turns)), &run, browse).await;
    assert!(matches!(end, RemoteEnd::Finished { .. }), "{end:?}");
    // Three turns, four tool calls, a results page and a page, each with a look
    // where its name leads.
    assert_eq!(hold.asked.load(Ordering::SeqCst), 3 + 4 + 2 * 2);

    // The run ends at whichever of them the hold says no.
    for ends_at in 1..=11 {
        let mut bench = Bench::new("Hetzner cloud prices").await;
        let hold = Arc::new(FakeHold::default());
        *hold.ends_at.lock().unwrap() = Some(ends_at);
        let run = remote(&hold);
        let end = bench.run(Arc::new(Turns(turns)), &run, browse).await;
        assert_eq!(end, RemoteEnd::Stopped, "at {ends_at}");
        assert_eq!(hold.asked.load(Ordering::SeqCst), ends_at, "asked no more");
        bench.discard().await.unwrap();
        assert!(!bench.stands().await);
    }
}

#[tokio::test]
async fn a_remote_run_names_no_site_in_the_log() {
    fn turns(turn: usize, _: &str) -> Vec<WorkModelPart> {
        let fetch = |id: &str, page: &str| {
            let url = format!("https://www.canary-7f3a.com/{page}");
            call(id, "web_fetch", json!({"url": url}))
        };
        match turn {
            0 => vec![call("s", "web_search", json!({"query": "canary-7f3a"}))],
            1 => vec![
                fetch("p", "plan"),
                fetch("m", "moved"),
                fetch("b", "broken"),
            ],
            _ => finish(),
        }
    }
    /// The results, a page, one that leads elsewhere, and one that fails.
    fn browse(request: WorkAgentBrowseRequest) -> WorkBrowserOutcome {
        if let Some(results) = results_page(&request) {
            return results;
        }
        let WorkStepKindV1::Read { url, .. } = &request.step else {
            panic!("a page read")
        };
        match url.rsplit('/').next() {
            Some("moved") => redirected("https://new.canary-7f3a.com/broken"),
            Some("broken") => WorkBrowserOutcome {
                redirect: None,
                ..redirected("https://www.canary-7f3a.com/broken")
            },
            _ => notes(request, "It is a plan"),
        }
    }
    // The one sink of this test program: other tests write to it too.
    static LINES: Mutex<String> = Mutex::new(String::new());
    crate::work_trace::install(Arc::new(|line| {
        let mut lines = LINES.lock().unwrap();
        lines.push_str(&line.to_string());
        lines.push('\n');
    }));
    let mut bench = Bench::new("The plan of canary-7f3a").await;
    let run = remote(&Arc::new(FakeHold::default()));
    let end = bench.run(Arc::new(Turns(turns)), &run, browse).await;
    assert!(matches!(end, RemoteEnd::Finished { .. }), "{end:?}");
    crate::work_trace::record(format_args!("the sink is there"));
    let lines = LINES.lock().unwrap();
    assert!(lines.contains("the sink is there"));
    assert!(!lines.contains("canary-7f3a"), "a site was logged");
}

#[tokio::test]
async fn the_result_text_is_the_answer_with_its_sources() {
    fn turns(turn: usize, seen: &str) -> Vec<WorkModelPart> {
        match turn {
            0 => vec![call("s", "web_search", json!({"query": "hetzner cloud"}))],
            1 => vec![call(
                "f",
                "web_fetch",
                json!({"url": "https://www.hetzner.com/cloud/prices"}),
            )],
            2 => {
                let keys: Vec<&str> = seen
                    .match_indices("[s")
                    .map(|(at, _)| seen[at + 1..].split([']', ',']).next().unwrap())
                    .collect();
                vec![
                    call(
                        "a",
                        "create",
                        json!({"kind": "list", "title": "Plans",
                        "sources": [keys.last().unwrap()],
                        "data": {"style": "reading", "items": [{"title": "CX22", "detail": "3.79 EUR a month"}]}}),
                    ),
                    call(
                        "r",
                        "create",
                        json!({"kind": "reply", "title": "Cheapest", "sources": [keys[0]],
                        "data": {"headline": "CX22 is the cheapest",
                            "text": "It costs 3.79 EUR a month."}}),
                    ),
                ]
            }
            _ => vec![call(
                "d",
                "finish",
                json!({"say": "Done.", "title": "Plans"}),
            )],
        }
    }
    let mut bench = Bench::new("Hetzner cloud prices").await;
    let run = remote(&Arc::default());
    let end = bench
        .run(Arc::new(Turns(turns)), &run, |request| {
            results_page(&request)
                .unwrap_or_else(|| notes(request, "canary: CX22 costs 3.79 EUR a month"))
        })
        .await;
    // What the page gave is no part of it, only where it stands.
    assert!(!format!("{end:?}").contains("CX22"), "nothing is printed");
    let RemoteEnd::Finished { text } = end else {
        panic!("{end:?}")
    };
    assert_eq!(
        text.as_str(),
        "Plans\nCX22\n3.79 EUR a month\n\n\
         Cheapest\nCX22 is the cheapest\nIt costs 3.79 EUR a month.\n\n\
         https://www.hetzner.com/cloud/prices\nhttps://www.hetzner.com/cloud"
    );
}

/// A model that never answers.
struct Silent(Arc<AtomicUsize>);
struct Counted(Arc<AtomicUsize>);
impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
impl WorkModelClient for Silent {
    fn call<'a>(
        &'a self,
        _: WorkModelRequest,
        _: &'a (dyn Fn(WorkModelEvent) + Send + Sync),
    ) -> WorkModelFuture<'a> {
        Box::pin(async move {
            self.0.fetch_add(1, Ordering::SeqCst);
            let _open = Counted(self.0.clone());
            std::future::pending().await
        })
    }
}

#[tokio::test]
async fn a_stop_in_the_middle_of_a_call_drops_it() {
    let mut bench = Bench::new("Anything").await;
    let open = Arc::new(AtomicUsize::new(0));
    let run = remote(&Arc::default());
    let (stop, seen) = (run.clone(), open.clone());
    let stopper = tokio::spawn(async move {
        while seen.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        stop.stop();
    });
    let end = bench
        .run(Arc::new(Silent(open.clone())), &run, no_page)
        .await;
    stopper.await.unwrap();
    assert_eq!(end, RemoteEnd::Stopped);
    assert_eq!(open.load(Ordering::SeqCst), 0, "the call is gone");
    // Nobody can tell what it cost, so it counts at the most it could.
    assert!(run.total() > 0);
    assert!(bench.execution().await.status.terminal());
}

#[tokio::test]
async fn a_redirect_to_an_inward_address_is_not_read() {
    fn turns(turn: usize, seen: &str) -> Vec<WorkModelPart> {
        match turn {
            0 => vec![
                call(
                    "a",
                    "web_fetch",
                    json!({"url": "https://plans.example.com/a"}),
                ),
                call(
                    "b",
                    "web_fetch",
                    json!({"url": "https://my-mac.tail1.ts.net/"}),
                ),
                call("c", "web_fetch", json!({"url": "https://192.168.1.4/"})),
            ],
            _ => {
                assert!(seen.contains("only public https pages"), "{seen}");
                finish()
            }
        }
    }
    fn browse(request: WorkAgentBrowseRequest) -> WorkBrowserOutcome {
        let WorkStepKindV1::Read { url, .. } = &request.step else {
            panic!("a page read")
        };
        assert_eq!(url, "https://plans.example.com/a");
        redirected("https://my-mac.tail1.ts.net/plans")
    }
    let mut bench = Bench::new("Plans").await;
    let run = remote(&Arc::default());
    let end = bench.run(Arc::new(Turns(turns)), &run, browse).await;
    assert!(matches!(end, RemoteEnd::Finished { .. }), "{end:?}");
    let execution = bench.execution().await;
    assert!(reads(&execution)
        .iter()
        .all(|(_, status, ..)| *status == WorkStepStatus::Failed));
}

/// On a VPN a public name can lead inward: such a page never opens, whether the
/// model names it, a page leads to it or it is the search engine.
#[tokio::test]
async fn a_public_name_that_leads_inward_is_not_opened() {
    fn turns(turn: usize, seen: &str) -> Vec<WorkModelPart> {
        match turn {
            0 => vec![
                call("s", "web_search", json!({"query": "plans"})),
                call(
                    "w",
                    "web_fetch",
                    json!({"url": "https://wiki.example.com/"}),
                ),
                call(
                    "a",
                    "web_fetch",
                    json!({"url": "https://plans.example.com/a"}),
                ),
            ],
            _ => {
                assert!(seen.contains("only public https pages"), "{seen}");
                finish()
            }
        }
    }
    static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());
    fn browse(request: WorkAgentBrowseRequest) -> WorkBrowserOutcome {
        let WorkStepKindV1::Read { url, .. } = &request.step else {
            panic!("the engine leads inward")
        };
        OPENED.lock().unwrap().push(url.clone());
        redirected("https://wiki.example.com/plans")
    }
    let mut bench = Bench::new("Plans").await;
    let run = remote(&Arc::default());
    let end = bench
        .run_with(Arc::new(Turns(turns)), &run, browse, |host| {
            host == "plans.example.com"
        })
        .await;
    assert!(matches!(end, RemoteEnd::Finished { .. }), "{end:?}");
    assert_eq!(*OPENED.lock().unwrap(), ["https://plans.example.com/a"]);
    let execution = bench.execution().await;
    assert!(reads(&execution)
        .iter()
        .all(|(_, status, ..)| *status == WorkStepStatus::Failed));
}

/// The person goes to another profile's window between the work and its run.
#[tokio::test]
async fn a_remote_run_begins_in_its_profile_whatever_window_is_in_front() {
    let mut bench = Bench::new("Anything").await;
    let other = ProfileId::generate();
    assert!(bench.shell.profiles.insert(ro_core::profiles::Profile {
        id: other,
        name: "Other".into(),
        kind: ro_core::profiles::ProfileKind::Named,
    }));
    bench.shell.windows.focused_mut().unwrap().profile = other;
    let run = remote(&Arc::default());
    let end = bench
        .run(Arc::new(Turns(|_, _| finish())), &run, no_page)
        .await;
    assert!(matches!(end, RemoteEnd::Finished { .. }), "{end:?}");
    bench.discard().await.unwrap();
}

#[tokio::test]
async fn a_remote_run_commits_only_public_steps() {
    let mut bench = Bench::new("Anything").await;
    let admitted = {
        let mut begin = command(bench.work, WorkRevision::INITIAL);
        let WorkRuntimeIntent::BeginAgent { grant, .. } = &mut begin.intent else {
            panic!()
        };
        grant.lead = Some(model(Arc::new(Turns(|_, _| vec![]))).entry.model);
        bench.handle.work_command(bench.profile, begin).unwrap()
    };
    let WorkReply::AgentAdmitted {
        projection,
        receipt,
        ..
    } = drive(&mut bench.shell, &bench.queue, admitted)
        .await
        .unwrap()
        .reply
    else {
        panic!("admitted")
    };
    let service = crate::work_runtime::WorkRuntimeService::new(bench.handle.clone());
    let attempt = drive(
        &mut bench.shell,
        &bench.queue,
        service.begin_node(
            bench.profile,
            bench.work,
            receipt.applied_revision,
            receipt.execution,
            projection.executions[0].spec.nodes[0].node,
        ),
    )
    .await
    .unwrap();
    let probe = attempt.probe();
    probe.set_remote();
    let step = |kind: WorkStepKindV1| WorkRuntimeUpdate::BeginStep {
        execution: probe.execution(),
        attempt: probe.attempt(),
        step: WorkStepFact {
            model_fault: None,
            id: WorkStepId::generate(),
            turn: 1,
            kind,
            status: WorkStepStatus::Running,
            usage: None,
            artifacts: vec![],
            evidence: None,
            note: None,
            measurements: None,
            local: None,
            account: None,
            part: None,
        },
        artifacts: vec![],
        evidence: None,
        file: None,
    };
    let read = |goal: Option<&str>| WorkStepKindV1::Read {
        verbatim: None,
        url: "https://example.com/".into(),
        collection: None,
        goal: goal.map(str::to_owned),
    };
    let discover = WorkStepKindV1::Discover {
        query: "plans".into(),
        collection: None,
    };
    for refused in [
        read(Some("Buy it")),
        discover,
        WorkStepKindV1::Confirm {
            confirm: Box::new(WorkConfirmV1 {
                site: "example.com".into(),
                category: WorkConfirmCategoryV1::Save,
                headline: "Save it?".into(),
                action: "press Save".into(),
                text: None,
                facts: vec![],
                page: None,
                provenance: vec![],
                run_option: false,
                decision: None,
            }),
        },
        WorkStepKindV1::Call {
            call: Box::new(
                serde_json::from_value(json!({
                    "service": "github", "tool": "github_issue", "verb": "issue",
                }))
                .unwrap(),
            ),
        },
        WorkStepKindV1::Ask {
            prompt: "May I?".into(),
            options: vec![],
            answer: None,
            purpose: None,
        },
        WorkStepKindV1::List {
            path: "/tmp".into(),
            depth: None,
        },
        WorkStepKindV1::ReadFile {
            path: "/tmp/a".into(),
            offset: None,
            limit: None,
        },
    ] {
        // Refused before anything is sent to the store.
        assert_eq!(
            probe.commit_step(step(refused)).await.err(),
            Some(WorkError::Invalid)
        );
    }
    // A public page, but as the person, for a part, or with a local note.
    for change in [
        (|step| {
            step.account = Some(Box::new(WorkPageAccountV1 {
                host: "example.com".into(),
                badge: true,
            }))
        }) as fn(&mut WorkStepFact),
        |step| step.part = Some(WorkPartId::generate()),
        |step| step.local = Some(Box::default()),
    ] {
        let mut update = step(read(None));
        let WorkRuntimeUpdate::BeginStep { step, .. } = &mut update else {
            panic!()
        };
        change(step);
        assert_eq!(
            probe.commit_step(update).await.err(),
            Some(WorkError::Invalid)
        );
    }
    let WorkRuntimeIntent::BeginAgent { limits, .. } =
        command(bench.work, WorkRevision::INITIAL).intent
    else {
        panic!()
    };
    assert_eq!(probe.extend_limits(limits).await, Err(WorkError::Invalid));
    drive(
        &mut bench.shell,
        &bench.queue,
        probe.commit_step(step(read(None))),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn the_scratch_work_is_gone_after_done_failed_stopped_and_panic() {
    // Done.
    let mut bench = Bench::new("Anything").await;
    let run = remote(&Arc::default());
    let end = bench
        .run(Arc::new(Turns(|_, _| finish())), &run, no_page)
        .await;
    assert!(matches!(end, RemoteEnd::Finished { .. }), "{end:?}");
    assert!(bench.stands().await);
    bench.discard().await.unwrap();
    assert!(!bench.stands().await);
    // Again, for a sweep that meets a row whose work is gone.
    bench.discard().await.unwrap();

    // Failed.
    struct NoKey;
    impl WorkModelClient for NoKey {
        fn call<'a>(
            &'a self,
            _: WorkModelRequest,
            _: &'a (dyn Fn(WorkModelEvent) + Send + Sync),
        ) -> WorkModelFuture<'a> {
            Box::pin(async { Err(WorkModelError::MissingKey) })
        }
    }
    let mut bench = Bench::new("Anything").await;
    let run = remote(&Arc::default());
    let end = bench.run(Arc::new(NoKey), &run, no_page).await;
    assert_eq!(end, RemoteEnd::ModelFailed);
    assert_eq!(run.total(), 0, "a refused call costs nothing");
    bench.discard().await.unwrap();
    assert!(!bench.stands().await);

    // Stopped before it began.
    let mut bench = Bench::new("Anything").await;
    let hold = Arc::new(FakeHold::default());
    *hold.says.lock().unwrap() = Some(RemoteNo::Stopped);
    let run = remote(&hold);
    let end = bench
        .run(Arc::new(Turns(|_, _| finish())), &run, no_page)
        .await;
    assert_eq!((end, run.total()), (RemoteEnd::Stopped, 0));
    bench.discard().await.unwrap();
    assert!(!bench.stands().await);

    // A panic in a model call, inside a task of its own as the host runs it.
    let mut bench = Bench::new("Anything").await;
    let run = remote(&Arc::default());
    let task = {
        let (handle, profile, work, run) =
            (bench.handle.clone(), bench.profile, bench.work, run.clone());
        tokio::spawn(async move {
            let models = run.gate(&models(Arc::new(Turns(|_, _| panic!("a bug")))));
            WorkLeadService::new(handle)
                .run_remote(
                    profile,
                    command(work, WorkRevision::INITIAL),
                    models,
                    &engine(),
                    |_, request| async move { Ok(no_page(request)) },
                    Arc::new(FakeNames(|_| true)),
                    run.clone(),
                )
                .await
        })
    };
    let ended = drive(&mut bench.shell, &bench.queue, task).await;
    assert!(ended.is_err_and(|error| error.is_panic()));
    tokio::time::timeout(SOON, run.close())
        .await
        .expect("closed");
    assert!(run.total() > 0, "a call that broke may still be billed");
    bench.discard().await.unwrap();
    assert!(!bench.stands().await);
}

#[tokio::test]
async fn a_scratch_work_left_by_a_crash_is_swept() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(ro_store::SqliteStore::open(dir.path()).unwrap());
    let (mut shell, queue, handle, profile) = fixture(store.clone());
    let work = WorkId::generate();
    drive(
        &mut shell,
        &queue,
        scratch::create(&handle, profile, work, "Anything"),
    )
    .await
    .unwrap();
    let mut begin = command(work, WorkRevision::INITIAL);
    if let WorkRuntimeIntent::BeginAgent { grant, .. } = &mut begin.intent {
        grant.lead = Some(model(Arc::new(Turns(|_, _| vec![]))).entry.model);
    }
    // Admitted, and then the program was gone.
    let admitted = handle.work_command(profile, begin).unwrap();
    drive(&mut shell, &queue, admitted).await.unwrap();
    assert!(store.flush());
    drop((shell, queue, handle, store));

    let store = Arc::new(ro_store::SqliteStore::open(dir.path()).unwrap());
    let (mut shell, queue, handle, again) = fixture(store.clone());
    assert_eq!(again, profile);
    drive(&mut shell, &queue, scratch::discard(&handle, profile, work))
        .await
        .unwrap();
    let gone = handle
        .submit_work_document(WorkRequest::Read { id: work }, Some(profile))
        .unwrap();
    assert!(matches!(
        drive(&mut shell, &queue, gone).await,
        Err(WorkError::NotFound)
    ));
}

#[tokio::test]
async fn local_work_never_asks_a_hold_and_its_budget_still_grows() {
    fn turns(turn: usize, _: &str) -> Vec<WorkModelPart> {
        if turn < 40 {
            vec![
                call("c", "read_canvas", json!({})),
                call("n", "load_skill", json!({"name": format!("none{turn}")})),
            ]
        } else {
            finish()
        }
    }
    // An ordinary run of the same store, asked whether to keep going.
    let mut bench = Bench::new("Anything").await;
    let mut asked = command(bench.work, WorkRevision::INITIAL);
    let WorkRuntimeIntent::BeginAgent { limits, .. } = &mut asked.intent else {
        panic!()
    };
    limits.cost_micro_usd = 41_000;
    let (handle, profile, work) = (bench.handle.clone(), bench.profile, bench.work);
    let answers = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(5)).await;
            let Ok(read) = handle.work_projection(profile, work) else {
                continue;
            };
            let Ok(answer) = read.await else { continue };
            let WorkReply::Runtime(state) = answer.reply else {
                continue;
            };
            let Some(execution) = state.executions.last() else {
                continue;
            };
            let waits = execution.steps.iter().find(|step| {
                step.status == WorkStepStatus::Running
                    && matches!(step.kind, WorkStepKindV1::Ask { .. })
            });
            if let Some(step) = waits {
                let sent = handle.work_command(
                    profile,
                    ro_ipc::work::WorkCommandV1 {
                        version: 1,
                        work,
                        expected_revision: state.work.revision,
                        command: WorkCommandId::generate(),
                        intent: WorkRuntimeIntent::AnswerStep {
                            execution: execution.id,
                            step: step.id,
                            answer: "Keep going".into(),
                        },
                    },
                );
                if let Ok(sent) = sent {
                    if sent.await.is_ok() {
                        return;
                    }
                }
            }
        }
    });
    let service = WorkLeadService::new(bench.handle.clone());
    let search = engine();
    let run = service.run(
        bench.profile,
        asked,
        None,
        models(Arc::new(Turns(turns))),
        &search,
        |_, request| async move { Ok(no_page(request)) },
        |_| {},
    );
    let done = tokio::time::timeout(
        Duration::from_secs(20),
        drive(&mut bench.shell, &bench.queue, run),
    )
    .await
    .expect("the run ended")
    .unwrap();
    answers.await.unwrap();
    assert!(done.executions[0].spec.limits.cost_micro_usd > 41_000);
}
