//! Work another of the owner's computers asked this one for: what such a run
//! may use, and the gate every act of it goes through.
//!
//! Nobody sits in front of it. So it reads public pages only, in empty storage
//! of its own, asks nobody, and sees nothing of the person whose computer does
//! the work: no memory, skill, folder, earlier work or signed-in page. Whether
//! it may take a step is another's to say ([`RemoteHold`]), and it is asked
//! before each one.
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use ro_core::work::{model::*, runtime::*, WorkError};
use tokio::sync::{mpsc, watch};
use zeroize::Zeroizing;

use super::call::{usage, LeadModel, WorkLeadModels};
use super::lead::Stall;
pub use super::remote_result::MAX_RESULT_BYTES;
use crate::work_agent::{WorkAgentBrowseRequest, WorkBrowserOutcome};
use crate::work_runtime::{WorkAttemptProbe, WorkCancelCause};

/// Said to the model about an address a remote run does not open.
pub(super) const NOT_PUBLIC: &str = "This run reads only public https pages by their public name";

/// Which pages a remote run may open.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemotePages {
    /// Pages anyone on the internet can open, by their public name.
    PublicOnly,
}
pub const REMOTE_PAGES: RemotePages = RemotePages::PublicOnly;

/// The least money a run can do anything with: with less the lead does not
/// begin a turn.
pub const LEAST_MICRO_USD: u64 = super::lead::FLOOR_COST as u64;

/// How long the look where a name leads may take.
const LOOK_WITHIN: Duration = Duration::from_secs(5);

pub type RemoteLook<'a> = Pin<Box<dyn Future<Output = bool> + Send + 'a>>;
/// Says where the names of pages lead.
pub trait RemoteNames: Send + Sync {
    /// Whether `host` leads out to the internet now, by every address it has.
    /// False when nobody can tell.
    fn outside<'a>(&'a self, host: &'a str) -> RemoteLook<'a>;
}

/// The names as this computer resolves them. Under a proxy it cannot tell, and
/// asks nobody.
pub struct ResolvedNames(pub ro_agentic::public_asset::RouteSource);
impl ResolvedNames {
    /// Whether it can tell at all, by the route this computer has now.
    pub async fn can_tell(&self) -> bool {
        ro_agentic::public_asset::goes_out_directly(&self.0).await
    }
}
impl RemoteNames for ResolvedNames {
    fn outside<'a>(&'a self, host: &'a str) -> RemoteLook<'a> {
        Box::pin(async move {
            ro_agentic::public_asset::leads_outside(&self.0, host)
                .await
                .is_ok()
        })
    }
}

/// How long a step waits before it asks again, while nobody can tell whether
/// the run may go on.
const ASK_AGAIN: Duration = Duration::from_secs(2);

/// Why a step may not be taken.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteNo {
    /// The run is over, for good.
    Stopped,
    /// Nobody can tell now. The next look may.
    Unread,
}

/// What a remote run works under.
pub trait RemoteHold: Send + Sync {
    /// Does `act` only if the run may go on right now. It may wait for the
    /// disk, so it is never called on an async worker. `act` returns at once.
    fn act(&self, act: Box<dyn FnOnce() + Send>) -> Result<(), RemoteNo>;
}

/// Whether a tool is offered to a remote run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteUse {
    Offer,
    Never,
}

/// Every tool of the application, with the decision for remote runs. A name
/// that is not here is refused, and a test fails until it is.
pub const TOOLS: &[(&str, RemoteUse)] = &[
    ("web_search", RemoteUse::Offer),
    ("web_fetch", RemoteUse::Offer),
    ("create", RemoteUse::Offer),
    ("revise", RemoteUse::Offer),
    ("read_canvas", RemoteUse::Offer),
    ("finish", RemoteUse::Offer),
    // Nobody is there to answer.
    ("ask", RemoteUse::Never),
    ("ask_folder", RemoteUse::Never),
    // Parts could browse, sign in, and reach files and connections.
    ("start_part", RemoteUse::Never),
    // Skills may be the person's own.
    ("load_skill", RemoteUse::Never),
    // Helpers' tools.
    ("read", RemoteUse::Never),
    ("browse", RemoteUse::Never),
    // Files and commands of this computer.
    ("list", RemoteUse::Never),
    ("read_file", RemoteUse::Never),
    ("search_files", RemoteUse::Never),
    ("write_file", RemoteUse::Never),
    ("edit_file", RemoteUse::Never),
    ("run_command", RemoteUse::Never),
    // The person's own canvas, memory, history, notes, tasks and tabs.
    ("read_block", RemoteUse::Never),
    ("revise_block", RemoteUse::Never),
    ("describe_project", RemoteUse::Never),
    ("remember", RemoteUse::Never),
    ("recall", RemoteUse::Never),
    ("search_history", RemoteUse::Never),
    ("search_notes", RemoteUse::Never),
    ("read_note", RemoteUse::Never),
    ("list_tasks", RemoteUse::Never),
    ("day_sources", RemoteUse::Never),
    ("list_tabs", RemoteUse::Never),
    // The computer helper.
    ("move_file", RemoteUse::Never),
    ("trash", RemoteUse::Never),
    ("recoveries", RemoteUse::Never),
    ("restore_saved", RemoteUse::Never),
    ("glob", RemoteUse::Never),
    ("grep", RemoteUse::Never),
    ("edit", RemoteUse::Never),
    ("write", RemoteUse::Never),
    ("python_tests", RemoteUse::Never),
    ("git_changes", RemoteUse::Never),
    ("review_changes", RemoteUse::Never),
    ("bash", RemoteUse::Never),
    ("delegate", RemoteUse::Never),
    // The person's connections. A connected server's own tools have names of
    // their own, so they are refused as unknown.
    ("github_cli_repository", RemoteUse::Never),
    ("github_cli_issue", RemoteUse::Never),
    ("github_cli_pr", RemoteUse::Never),
    ("github_issue", RemoteUse::Never),
    ("github_issues", RemoteUse::Never),
    ("github_pr", RemoteUse::Never),
    ("github_prs", RemoteUse::Never),
    ("github_checks", RemoteUse::Never),
    ("github_pr_diff", RemoteUse::Never),
    ("github_mine", RemoteUse::Never),
    ("github_api", RemoteUse::Never),
    ("github_comment", RemoteUse::Never),
    ("github_create_pr", RemoteUse::Never),
    ("github_merge_pr", RemoteUse::Never),
];

/// Whether a remote run may call the tool `name`.
pub(crate) fn offered(name: &str) -> bool {
    TOOLS
        .iter()
        .any(|(known, decided)| *known == name && *decided == RemoteUse::Offer)
}

/// Whether a remote run may open `url`: https, by a public name, on the usual
/// port, and no name of a tailnet, which only its own devices can open.
/// Where the name leads is looked at right before the page opens
/// ([`RemoteRun::page`]).
pub(crate) fn public_page(url: &str) -> bool {
    public_host(url).is_some()
}
/// The host of `url`, when it is a [`public_page`].
fn public_host(url: &str) -> Option<String> {
    let RemotePages::PublicOnly = REMOTE_PAGES;
    let url = url::Url::parse(url)
        .ok()
        .filter(ro_agentic::public_asset::public_target)?;
    let host = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    (host != "ts.net" && !host.ends_with(".ts.net")).then_some(host)
}

/// Why a remote run takes no more steps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteStop {
    /// Its hold, or the application, said so.
    Told,
    /// The money set aside for it is gone.
    Spent,
}

/// How a remote run ended, in closed words.
#[derive(Clone, Eq, PartialEq)]
pub enum RemoteEnd {
    /// The lead finished; what it found, as plain text of at most
    /// [`MAX_RESULT_BYTES`].
    Finished { text: Zeroizing<String> },
    /// The money ran out.
    Spent,
    /// It was told to stop.
    Stopped,
    /// The model refused or stopped answering.
    ModelFailed,
    /// It closed without its own finish.
    Unfinished,
    /// The run could not be started or kept.
    Failed,
}
impl std::fmt::Debug for RemoteEnd {
    /// Never what was found.
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::Finished { .. } => "Finished([text redacted])",
            Self::Spent => "Spent",
            Self::Stopped => "Stopped",
            Self::ModelFailed => "ModelFailed",
            Self::Unfinished => "Unfinished",
            Self::Failed => "Failed",
        })
    }
}

/// What a remote run spends, in millionths of a US dollar.
struct Meter {
    limit: u64,
    spent: Mutex<Spent>,
    /// Woken when a call settles.
    settled: tokio::sync::Notify,
}
#[derive(Clone, Copy, Default)]
struct Spent {
    settled: u64,
    /// The upper estimates of the calls on their way.
    open: u64,
    /// A call got less output than it asked for, as the rest paid for no more.
    short: bool,
}

/// One call on the meter. Once it was sent it costs its estimate, until its
/// real cost is known: a call that is dropped may still be billed.
struct Charge {
    run: Arc<Inner>,
    estimate: u64,
    sent: bool,
    cost: Option<u64>,
}
impl Drop for Charge {
    fn drop(&mut self) {
        let meter = &self.run.meter;
        {
            let mut spent = lock(&meter.spent);
            spent.open = spent.open.saturating_sub(self.estimate);
            if self.sent {
                let cost = self.cost.unwrap_or(self.estimate);
                spent.settled = spent.settled.saturating_add(cost);
            }
        }
        meter.settled.notify_waiters();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Inner {
    hold: Arc<dyn RemoteHold>,
    ask_again: Duration,
    meter: Meter,
    stopped: watch::Sender<Option<RemoteStop>>,
    /// No act begins any more. Read and set under its lock, inside the act.
    sealed: Mutex<bool>,
    /// The acts whose future is still there.
    open: watch::Sender<usize>,
    /// The attempt to revoke once the run is stopped.
    attempt: Mutex<Option<WorkAttemptProbe>>,
    stall: Mutex<Option<Stall>>,
}

/// The gate of one remote run. Clones are the same run.
#[derive(Clone)]
pub struct RemoteRun(Arc<Inner>);

impl std::fmt::Debug for RemoteRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteRun")
            .field("spent", &self.total())
            .field("stopped", &self.stopped())
            .finish_non_exhaustive()
    }
}

/// A spawned act: ended when this is dropped.
struct Aborts<T>(tokio::task::JoinHandle<T>);
impl<T> Drop for Aborts<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}
impl<T> Future for Aborts<T> {
    type Output = Result<T, tokio::task::JoinError>;
    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0).poll(context)
    }
}

/// Counts an act as open for as long as its future is there.
struct Open(Arc<Inner>);
impl Open {
    fn new(run: &Arc<Inner>) -> Self {
        run.open.send_modify(|open| *open += 1);
        Self(run.clone())
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        self.0.open.send_modify(|open| *open -= 1);
    }
}

/// What a stop does to an act on its way.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum OnStop {
    /// Drops it at once.
    Drop,
    /// Lets it end by itself: a page closes by the attempt's own revocation.
    Settle,
}

impl RemoteRun {
    /// A run under `hold` that may spend `micro_usd` millionths of a US dollar.
    pub fn new(hold: Arc<dyn RemoteHold>, micro_usd: u64) -> Self {
        Self::asking_again(hold, micro_usd, ASK_AGAIN)
    }
    fn asking_again(hold: Arc<dyn RemoteHold>, micro_usd: u64, ask_again: Duration) -> Self {
        Self(Arc::new(Inner {
            hold,
            ask_again,
            meter: Meter {
                limit: micro_usd,
                spent: Mutex::default(),
                settled: tokio::sync::Notify::new(),
            },
            stopped: watch::channel(None).0,
            sealed: Mutex::new(false),
            open: watch::channel(0).0,
            attempt: Mutex::new(None),
            stall: Mutex::new(None),
        }))
    }

    /// What it may spend in all.
    pub fn limit(&self) -> u64 {
        self.0.meter.limit
    }
    /// What it cost so far, never cut to its limit. A call whose cost is not
    /// known counts at its upper estimate.
    pub fn total(&self) -> u64 {
        let spent = lock(&self.0.meter.spent);
        spent.settled.saturating_add(spent.open)
    }
    pub fn stopped(&self) -> Option<RemoteStop> {
        *self.0.stopped.borrow()
    }

    /// Ends the run: no step begins any more, a model call on its way is
    /// dropped, and its pages close.
    pub fn stop(&self) {
        self.end(RemoteStop::Told);
    }
    fn end(&self, why: RemoteStop) {
        self.0.stopped.send_if_modified(|stopped| {
            let first = stopped.is_none();
            if first {
                *stopped = Some(why);
            }
            first
        });
        // Said after the word above, as `bind` reads it after the attempt is
        // there: one of the two always revokes.
        let attempt = lock(&self.0.attempt).clone();
        if let Some(attempt) = attempt {
            attempt.revoke(WorkCancelCause::Remote);
        }
    }
    /// Ties the run to its attempt, which a stop revokes from now on.
    pub(super) fn bind(&self, attempt: &WorkAttemptProbe) {
        attempt.set_remote();
        *lock(&self.0.attempt) = Some(attempt.clone());
        if self.stopped().is_some() {
            attempt.revoke(WorkCancelCause::Remote);
        }
    }
    /// Comes back once the run was stopped, by its hold, by [`Self::stop`] or
    /// because its money is gone.
    pub async fn wait_stopped(&self) {
        let mut stopped = self.0.stopped.subscribe();
        // The sender lives as long as this run.
        let _ = stopped.wait_for(Option::is_some).await;
    }

    /// Lets no act begin from now on, and waits until every one that did is
    /// gone. Called once the run's own future is.
    pub async fn close(&self) {
        self.stop();
        *lock(&self.0.sealed) = true;
        let mut open = self.0.open.subscribe();
        let _ = open.wait_for(|open| *open == 0).await;
        // The probe holds the attempt's store.
        lock(&self.0.attempt).take();
    }

    pub(super) fn note_stall(&self, stall: Stall) {
        *lock(&self.0.stall) = Some(stall);
    }

    /// Hands `work` over inside the hold, and waits for it.
    async fn hand_over<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
        on_stop: OnStop,
    ) -> Result<T, RemoteNo> {
        let work = Arc::new(Mutex::new(Some(work)));
        let runtime = tokio::runtime::Handle::current();
        let mut started = loop {
            if self.stopped().is_some() {
                return Err(RemoteNo::Stopped);
            }
            let (run, work, runtime) = (self.0.clone(), work.clone(), runtime.clone());
            // Dropped with this future, the answer ends what it started.
            let asked = tokio::task::spawn_blocking(move || {
                let started = Arc::new(Mutex::new(None));
                let begin = {
                    let (run, started) = (run.clone(), started.clone());
                    Box::new(move || {
                        let sealed = lock(&run.sealed);
                        if *sealed || run.stopped.borrow().is_some() {
                            return;
                        }
                        let Some(work) = lock(&work).take() else {
                            return;
                        };
                        let open = Open::new(&run);
                        *lock(&started) = Some(Aborts(runtime.spawn(async move {
                            let _open = open;
                            work.await
                        })));
                    })
                };
                run.hold.act(begin)?;
                let started = lock(&started).take();
                started.ok_or(RemoteNo::Stopped)
            });
            match asked.await {
                Ok(Ok(started)) => break started,
                Ok(Err(RemoteNo::Unread)) => {
                    tokio::select! {
                        biased;
                        () = self.wait_stopped() => return Err(RemoteNo::Stopped),
                        () = tokio::time::sleep(self.0.ask_again) => {}
                    }
                }
                Ok(Err(RemoteNo::Stopped)) => {
                    self.stop();
                    return Err(RemoteNo::Stopped);
                }
                Err(error) => resume(error)?,
            }
        };
        let done = match on_stop {
            OnStop::Settle => (&mut started).await,
            OnStop::Drop => tokio::select! {
                biased;
                () = self.wait_stopped() => return Err(RemoteNo::Stopped),
                done = &mut started => done,
            },
        };
        match done {
            Ok(done) => Ok(done),
            Err(error) => resume(error).and(Err(RemoteNo::Stopped)),
        }
    }

    /// `request` as a remote run may open it, if it may: a public page, in
    /// empty storage, with no goal to act on. With the name of its host.
    pub(super) fn admit(
        &self,
        mut request: WorkAgentBrowseRequest,
    ) -> Option<(WorkAgentBrowseRequest, String)> {
        let host = match (&request.step, &request.results) {
            (WorkStepKindV1::Search { .. }, Some(results)) => public_host(results.url.as_str()),
            (
                WorkStepKindV1::Read {
                    url,
                    goal: None,
                    verbatim: None,
                    ..
                },
                None,
            ) => public_host(url),
            _ => None,
        }?;
        if request.session != crate::work_sites::SiteSession::Private {
            return None;
        }
        // No picture of a page leaves for a model, nothing on it is saved, and
        // nobody is asked about it.
        request.image_entry_blocked = true;
        request.confirm = None;
        request.allow_edits = false;
        request.private_run = true;
        Some((request, host))
    }

    /// Opens an admitted page of `host` by `open`, a future nobody polled yet,
    /// when the name leads outside right before. The look and the page are an act
    /// each: the look takes a while, and the run may be over by its end. A stop
    /// ends the look, and lets the page close by itself.
    pub(super) async fn page(
        &self,
        names: Arc<dyn RemoteNames>,
        host: String,
        open: impl Future<Output = Result<WorkBrowserOutcome, WorkError>> + Send + 'static,
    ) -> Result<WorkBrowserOutcome, WorkError> {
        let look = async move {
            let look = tokio::time::timeout(LOOK_WITHIN, names.outside(&host));
            look.await.unwrap_or(false)
        };
        let opened = match self.hand_over(look, OnStop::Drop).await {
            Ok(true) => self.hand_over(open, OnStop::Settle).await,
            Ok(false) => return Ok(super::hands::not_opened(NOT_PUBLIC.into())),
            Err(no) => Err(no),
        };
        opened.unwrap_or_else(|_| Ok(super::hands::not_opened("The run was stopped".into())))
    }

    /// Asks the hold before a tool call. False: the run is over.
    pub(super) async fn step(&self) -> bool {
        self.hand_over(async {}, OnStop::Drop).await.is_ok()
    }

    /// What is left of the money, never less than nothing.
    pub(super) fn left(&self) -> u64 {
        self.limit().saturating_sub(self.total())
    }

    /// How the run ended, from its settled execution.
    pub(super) fn ended(&self, execution: &WorkExecutionFact) -> RemoteEnd {
        let stopped = self.stopped();
        if stopped == Some(RemoteStop::Told) {
            return RemoteEnd::Stopped;
        }
        let finished = matches!(
            execution.status,
            WorkExecutionStatus::Completed | WorkExecutionStatus::NeedsReview
        );
        match (*lock(&self.0.stall), finished) {
            (Some(Stall::Budget), _) => RemoteEnd::Spent,
            // Its answers were cut because the rest paid for no more.
            (Some(Stall::OutputLimit), _) if lock(&self.0.meter.spent).short => RemoteEnd::Spent,
            (Some(Stall::Model(_)), _) => RemoteEnd::ModelFailed,
            (Some(Stall::NoProgress | Stall::Turns | Stall::OutputLimit), _) => {
                RemoteEnd::Unfinished
            }
            (None, true) => match super::remote_result::text(execution) {
                Some(text) => RemoteEnd::Finished { text },
                None => RemoteEnd::Unfinished,
            },
            (None, false) if stopped == Some(RemoteStop::Spent) => RemoteEnd::Spent,
            (None, false) => {
                let model = execution.steps.iter().rev().any(|step| {
                    matches!(step.kind, WorkStepKindV1::Turn)
                        && (step.model_fault.is_some()
                            || step.status == WorkStepStatus::OutcomeUnknown)
                });
                if model {
                    RemoteEnd::ModelFailed
                } else {
                    RemoteEnd::Failed
                }
            }
        }
    }

    /// Puts a call that sends `input` tokens on the meter, and says how much
    /// output it may ask for: `most`, or what the rest pays for. None once the
    /// rest pays for no useful answer. While the calls on their way could take
    /// what it needs, it waits for one of them to say what it cost.
    async fn charge(&self, entry: &WorkModelEntry, input: u64, most: u32) -> Option<(Charge, u32)> {
        let limit = self.0.meter.limit;
        loop {
            let settled = self.0.meter.settled.notified();
            tokio::pin!(settled);
            settled.as_mut().enable();
            {
                let mut spent = lock(&self.0.meter.spent);
                let left = limit.saturating_sub(spent.settled);
                if left == 0 || fits(entry, input, most, left).is_none() {
                    drop(spent);
                    self.end(RemoteStop::Spent);
                    return None;
                }
                if let Some(output) = fits(entry, input, most, left.saturating_sub(spent.open)) {
                    // Less only because of calls on their way: it can wait too.
                    if output == most || spent.open == 0 {
                        let estimate = price(entry, input, output);
                        spent.open = spent.open.saturating_add(estimate);
                        spent.short |= output < most;
                        let charge = Charge {
                            run: self.0.clone(),
                            estimate,
                            sent: false,
                            cost: None,
                        };
                        return Some((charge, output));
                    }
                }
            }
            tokio::select! {
                biased;
                () = self.wait_stopped() => return None,
                () = settled => {}
            }
        }
    }

    /// The same models, each call of them through this gate and on its meter.
    pub fn gate(&self, models: &WorkLeadModels) -> RemoteModels {
        let gate = |model: &LeadModel| LeadModel {
            entry: model.entry.clone(),
            client: Arc::new(GatedModel {
                inner: model.client.clone(),
                entry: model.entry.clone(),
                run: self.clone(),
            }),
        };
        RemoteModels(WorkLeadModels {
            lead: gate(&models.lead),
            page: gate(&models.page),
            light: gate(&models.light),
        })
    }
}

/// Models that ask the hold before each call and are counted. Only
/// [`RemoteRun::gate`] makes them, so a remote run takes no others.
#[derive(Clone)]
pub struct RemoteModels(WorkLeadModels);
impl RemoteModels {
    pub fn models(&self) -> &WorkLeadModels {
        &self.0
    }
    pub(super) fn into_inner(self) -> WorkLeadModels {
        self.0
    }
}

/// A panic of an act goes on in the run; one that was ended is a stop.
fn resume(error: tokio::task::JoinError) -> Result<(), RemoteNo> {
    match error.try_into_panic() {
        Ok(panic) => std::panic::resume_unwind(panic),
        Err(_) => Err(RemoteNo::Stopped),
    }
}

/// A model client whose every call asks the hold and is counted.
struct GatedModel {
    inner: Arc<dyn WorkModelClient>,
    entry: WorkModelEntry,
    run: RemoteRun,
}
impl WorkModelClient for GatedModel {
    fn call<'a>(
        &'a self,
        mut request: WorkModelRequest,
        events: &'a (dyn Fn(WorkModelEvent) + Send + Sync),
    ) -> WorkModelFuture<'a> {
        Box::pin(async move {
            // The provider's own search would be a tool nobody decided on, and
            // its fee is not in the estimate.
            request.native_search = false;
            // The lead tries again by itself. For the reading of a page nobody
            // else does.
            let tries_again = request.one_try.is_none();
            let mut tries = 0;
            loop {
                let mut asked = request.clone();
                // Each send is an act of its own, so the client does no second.
                let one_try = asked.one_try.get_or_insert_default().clone();
                let result = self.send(asked, one_try.clone(), events).await;
                let wait = match &result {
                    Err(error) if tries_again && !one_try.has_begun() => again_after(*error, tries),
                    _ => None,
                };
                let Some(wait) = wait else {
                    return result;
                };
                tries += 1;
                tokio::select! {
                    biased;
                    () = self.run.wait_stopped() => return Err(WorkModelError::Cancelled),
                    () = tokio::time::sleep(wait) => {}
                }
            }
        })
    }
}
impl GatedModel {
    /// Sends `request` once, on the meter and inside the hold.
    async fn send(
        &self,
        mut request: WorkModelRequest,
        one_try: WorkModelTry,
        events: &(dyn Fn(WorkModelEvent) + Send + Sync),
    ) -> Result<WorkModelOutcome, WorkModelError> {
        let (input, most) = (
            input_tokens(&self.entry, &request),
            request.max_output_tokens,
        );
        let Some((mut charge, output)) = self.run.charge(&self.entry, input, most).await else {
            return Err(WorkModelError::Cancelled);
        };
        request.max_output_tokens = output;
        let (send, mut receive) = mpsc::unbounded_channel();
        let (inner, entry) = (self.inner.clone(), self.entry.clone());
        let call = async move {
            charge.sent = true;
            one_try.note_sent();
            let result = inner
                .call(request, &|event| {
                    one_try.note_began();
                    let _ = send.send(event);
                })
                .await;
            charge.cost = match &result {
                // Without a report it keeps its estimate; that of a free model is 0.
                Ok(outcome) => reports_use(&entry, &outcome.usage)
                    .then(|| u64::from(usage(&entry, outcome.usage).cost_micro_usd)),
                Err(error) => (!one_try.has_begun() && refused(*error)).then_some(0),
            };
            drop(charge);
            result
        };
        let handed = self.run.hand_over(call, OnStop::Drop);
        tokio::pin!(handed);
        let result = loop {
            tokio::select! {
                biased;
                Some(event) = receive.recv() => events(event),
                result = &mut handed => break result,
            }
        };
        while let Ok(event) = receive.try_recv() {
            events(event);
        }
        result.unwrap_or(Err(WorkModelError::Cancelled))
    }
}

/// The waits before a call of a busy provider is sent again, when it names none.
const AGAIN: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];
/// A longer wait goes back to the caller.
const LONGEST_WAIT: Duration = Duration::from_secs(20);

/// How long to wait before a call is sent again that failed by `error` and was
/// sent again `tries` times. None when it is not.
fn again_after(error: WorkModelError, tries: usize) -> Option<Duration> {
    let usual = *AGAIN.get(tries)?;
    let wait = match error {
        WorkModelError::Overloaded => usual,
        WorkModelError::RateLimited { retry_after_ms } => {
            retry_after_ms.map_or(usual, Duration::from_millis)
        }
        _ => return None,
    };
    (wait <= LONGEST_WAIT).then_some(wait)
}

/// Whether `used` says what a call took. An endpoint may leave that out, and the
/// client then works out a cost of 0 from the price and no tokens. Without a price
/// a cost of 0 is one somebody named.
fn reports_use(entry: &WorkModelEntry, used: &WorkModelUsage) -> bool {
    used.input_tokens > 0
        || used.output_tokens > 0
        || match used.cost_micros {
            Some(0) => entry.price.is_none(),
            cost => cost.is_some(),
        }
}

/// Whether `error`, before any answer began, says that the provider did no work,
/// so that it billed nothing. For everything else nobody can tell.
fn refused(error: WorkModelError) -> bool {
    match error {
        WorkModelError::MissingKey
        | WorkModelError::Unauthorized
        | WorkModelError::RateLimited { .. }
        | WorkModelError::Overloaded
        | WorkModelError::ContextTooLong
        | WorkModelError::BadRequest
        | WorkModelError::OverBudget
        | WorkModelError::PlanLimit
        | WorkModelError::Unsent
        | WorkModelError::ProxyPaused => true,
        WorkModelError::Network | WorkModelError::Protocol | WorkModelError::Cancelled => false,
    }
}

/// How many bytes of what is sent make a token at least. Dense text, such as
/// JSON or Chinese, has more in each.
const BYTES_A_TOKEN: usize = 2;
/// The least output worth a call.
const LEAST_OUTPUT: u32 = 1_024;

/// The most output, up to `most`, that `money` pays for beside `input`. None
/// when that is too little for an answer.
fn fits(entry: &WorkModelEntry, input: u64, most: u32, money: u64) -> Option<u32> {
    let pays = |output: u32| price(entry, input, output) <= money;
    if pays(most) {
        return Some(most);
    }
    let (mut fits, mut over) = (LEAST_OUTPUT.min(most), most);
    if !pays(fits) {
        return None;
    }
    while over - fits > 1 {
        let half = fits + (over - fits) / 2;
        if pays(half) {
            fits = half;
        } else {
            over = half;
        }
    }
    Some(fits)
}

/// What a call costs at most that sends `input` tokens and gets `output`.
fn price(entry: &WorkModelEntry, input: u64, output: u32) -> u64 {
    let most = WorkModelUsage {
        input_tokens: input,
        output_tokens: u64::from(output),
        ..WorkModelUsage::default()
    };
    u64::from(usage(entry, most).cost_micro_usd)
}

/// An upper estimate of the tokens `request` sends, within what the model takes.
fn input_tokens(entry: &WorkModelEntry, request: &WorkModelRequest) -> u64 {
    let part = |part: &WorkModelPart| match part {
        WorkModelPart::Text(text) => text.len(),
        WorkModelPart::Image { bytes, .. } => bytes.len(),
        WorkModelPart::ToolCall(call) => {
            call.id.len() + call.name.len() + call.arguments.to_string().len()
        }
        WorkModelPart::Replay(value) => value.to_string().len(),
    };
    let message = |message: &WorkModelMessage| match message {
        WorkModelMessage::User(parts) | WorkModelMessage::Assistant(parts) => {
            parts.iter().map(part).sum::<usize>()
        }
        WorkModelMessage::ToolResults(results) => results
            .iter()
            .map(|result| result.call.len() + result.content.len())
            .sum(),
    };
    let sent: usize = request
        .system
        .iter()
        .map(|block| block.text.len())
        .sum::<usize>()
        + request
            .tools
            .iter()
            .map(|tool| tool.name.len() + tool.description.len() + tool.schema.to_string().len())
            .sum::<usize>()
        + request.messages.iter().map(message).sum::<usize>();
    u64::try_from(sent.div_ceil(BYTES_A_TOKEN))
        .unwrap_or(u64::MAX)
        .min(u64::from(entry.context_window))
}

#[cfg(test)]
#[path = "remote_tests.rs"]
pub(crate) mod tests;
