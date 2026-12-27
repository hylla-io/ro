use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const SOON: Duration = Duration::from_secs(5);

/// A hold that says what it is told to, and counts what it was asked.
#[derive(Default)]
pub(crate) struct FakeHold {
    pub(crate) says: Mutex<Option<RemoteNo>>,
    pub(crate) asked: AtomicUsize,
    /// Says that the run is over from this act on.
    pub(crate) ends_at: Mutex<Option<usize>>,
    inside: AtomicBool,
}
impl RemoteHold for FakeHold {
    fn act(&self, act: Box<dyn FnOnce() + Send>) -> Result<(), RemoteNo> {
        let asked = self.asked.fetch_add(1, Ordering::SeqCst) + 1;
        if lock(&self.ends_at).is_some_and(|end| asked >= end) {
            return Err(RemoteNo::Stopped);
        }
        if let Some(no) = *lock(&self.says) {
            return Err(no);
        }
        self.inside.store(true, Ordering::SeqCst);
        act();
        self.inside.store(false, Ordering::SeqCst);
        Ok(())
    }
}

fn run(hold: &Arc<FakeHold>, micro_usd: u64) -> RemoteRun {
    RemoteRun::asking_again(hold.clone(), micro_usd, Duration::from_millis(5))
}

/// Names that lead where it says.
pub(crate) struct FakeNames(pub(crate) fn(&str) -> bool);
impl RemoteNames for FakeNames {
    fn outside<'a>(&'a self, host: &'a str) -> RemoteLook<'a> {
        Box::pin(std::future::ready((self.0)(host)))
    }
}

/// A model that costs what it is told, or never answers.
struct Costs {
    micro_usd: Option<u64>,
    calls: AtomicUsize,
    /// The output each call might ask for.
    outputs: Mutex<Vec<u32>>,
}
impl Costs {
    fn new(micro_usd: Option<u64>) -> Arc<Self> {
        Arc::new(Self {
            micro_usd,
            calls: AtomicUsize::new(0),
            outputs: Mutex::default(),
        })
    }
}
impl WorkModelClient for Costs {
    fn call<'a>(
        &'a self,
        request: WorkModelRequest,
        events: &'a (dyn Fn(WorkModelEvent) + Send + Sync),
    ) -> WorkModelFuture<'a> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            lock(&self.outputs).push(request.max_output_tokens);
            events(WorkModelEvent::Text("one".into()));
            tokio::task::yield_now().await;
            events(WorkModelEvent::Text("two".into()));
            let Some(cost) = self.micro_usd else {
                return std::future::pending().await;
            };
            Ok(WorkModelOutcome {
                stop: WorkModelStop::EndTurn,
                usage: WorkModelUsage {
                    cost_micros: Some(cost),
                    ..WorkModelUsage::default()
                },
                assistant: Vec::new(),
            })
        })
    }
}

fn entry() -> WorkModelEntry {
    WorkModelEntry {
        id: "openai/gpt-6".into(),
        model: WorkModelRef {
            provider: WorkModelProvider::OpenAi,
            wire: WorkModelWire::OpenAiResponses,
            model: "gpt-6".into(),
        },
        display_name: "GPT-6".into(),
        roles: vec![],
        recommended: true,
        context_window: 400_000,
        max_output: 32_000,
        supports: WorkModelSupports {
            tools: true,
            vision: true,
            prompt_cache: true,
            reasoning: true,
            native_search: true,
        },
        price: Some(WorkModelPrice {
            input: 1_000_000,
            cached_input: 1_000_000,
            output: 1_000_000,
        }),
    }
}
/// Twenty bytes in and ninety tokens out: at most 100 millionths of a dollar.
fn request() -> WorkModelRequest {
    WorkModelRequest {
        one_try: None,
        image_fence: None,
        model: entry().model,
        system: vec![WorkModelSystemBlock {
            text: "0123456789".repeat(2),
            cache: false,
        }],
        tools: vec![],
        messages: vec![],
        max_output_tokens: 90,
        reasoning: None,
        native_search: true,
        parallel_tools: false,
        tool_choice: WorkModelToolChoice::Auto,
        volatile_tail: 0,
        cache_key: None,
    }
}
fn gated(run: &RemoteRun, client: Arc<dyn WorkModelClient>) -> LeadModel {
    gated_as(run, entry(), client)
}
fn gated_as(run: &RemoteRun, entry: WorkModelEntry, client: Arc<dyn WorkModelClient>) -> LeadModel {
    let model = LeadModel { entry, client };
    run.gate(&WorkLeadModels {
        lead: model.clone(),
        page: model.clone(),
        light: model,
    })
    .into_inner()
    .lead
}

#[tokio::test]
async fn a_call_is_handed_over_inside_the_hold_and_act_returns_at_once() {
    let hold = Arc::new(FakeHold::default());
    let run = run(&hold, 1_000);
    let seen = hold.clone();
    // The call takes longer than the act: it runs once the act is back.
    let inside = run
        .hand_over(
            async move {
                tokio::time::sleep(Duration::from_millis(20)).await;
                seen.inside.load(Ordering::SeqCst)
            },
            OnStop::Drop,
        )
        .await;
    assert_eq!(inside, Ok(false));
    assert_eq!(hold.asked.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_dropped_call_is_aborted_and_keeps_its_estimate() {
    let hold = Arc::new(FakeHold::default());
    let run = run(&hold, 1_000);
    let model = gated(&run, Costs::new(None));
    let texts = AtomicUsize::new(0);
    let events = |_: WorkModelEvent| {
        texts.fetch_add(1, Ordering::SeqCst);
    };
    tokio::select! {
        _ = model.client.call(request(), &events) => panic!("it never answers"),
        () = async { while texts.load(Ordering::SeqCst) < 2 { tokio::task::yield_now().await } } => {}
    }
    // The spawned call goes with the one that waited for it.
    tokio::time::timeout(SOON, run.close()).await.expect("gone");
    assert_eq!(run.total(), 100);
}

#[tokio::test]
async fn a_stop_drops_a_call_on_its_way_at_once() {
    let hold = Arc::new(FakeHold::default());
    let run = run(&hold, 1_000);
    let client = Costs::new(None);
    let model = gated(&run, client.clone());
    let stop = async {
        while client.calls.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
        run.stop();
    };
    let (answer, ()) = tokio::time::timeout(SOON, async {
        tokio::join!(model.client.call(request(), &|_| {}), stop)
    })
    .await
    .expect("dropped");
    assert_eq!(answer.err(), Some(WorkModelError::Cancelled));
    tokio::time::timeout(SOON, run.close()).await.expect("gone");
    assert_eq!(run.total(), 100);
}

#[tokio::test]
async fn spend_past_the_limit_is_counted_whole() {
    let hold = Arc::new(FakeHold::default());
    let run = run(&hold, 1_000);
    let model = gated(&run, Costs::new(Some(7_000)));
    let texts = AtomicUsize::new(0);
    let done = model
        .client
        .call(request(), &|_| {
            texts.fetch_add(1, Ordering::SeqCst);
        })
        .await;
    assert!(done.is_ok());
    assert_eq!(texts.load(Ordering::SeqCst), 2, "events cross in order");
    assert_eq!(run.total(), 7_000);
    assert_eq!(run.left(), 0);
}

#[tokio::test]
async fn no_call_starts_once_the_money_is_gone() {
    let hold = Arc::new(FakeHold::default());
    let run = run(&hold, 1_000);
    let client = Costs::new(Some(1_000));
    let model = gated(&run, client.clone());
    assert!(model.client.call(request(), &|_| {}).await.is_ok());
    let refused = model.client.call(request(), &|_| {}).await;
    assert_eq!(refused.err(), Some(WorkModelError::Cancelled));
    assert_eq!(client.calls.load(Ordering::SeqCst), 1);
    assert_eq!(run.stopped(), Some(RemoteStop::Spent));
    assert_eq!(run.total(), 1_000);
}

/// Answers each call well, and reports this use of it.
struct Reports(WorkModelUsage);
impl WorkModelClient for Reports {
    fn call<'a>(
        &'a self,
        _: WorkModelRequest,
        _: &'a (dyn Fn(WorkModelEvent) + Send + Sync),
    ) -> WorkModelFuture<'a> {
        Box::pin(std::future::ready(Ok(WorkModelOutcome {
            stop: WorkModelStop::EndTurn,
            usage: self.0,
            assistant: Vec::new(),
        })))
    }
}

#[tokio::test]
async fn fifty_answers_are_billed_by_their_report_or_else_by_the_estimate() {
    let price = |rate| WorkModelPrice {
        input: rate,
        cached_input: rate,
        output: rate,
    };
    let (priced, free) = (Some(price(1_000_000)), Some(price(0)));
    let nothing = WorkModelUsage::default();
    let cost = |micro_usd| WorkModelUsage {
        cost_micros: Some(micro_usd),
        ..nothing
    };
    let tokens = WorkModelUsage {
        input_tokens: 10,
        output_tokens: 20,
        ..nothing
    };
    // What each of fifty calls is billed, whose estimate is 100 when priced.
    for (case, price, reported, each) in [
        ("no report", priced.clone(), nothing, 100),
        // The client works out a cost from the price and no tokens.
        ("a cost made of no tokens", priced.clone(), cost(0), 100),
        ("tokens", priced.clone(), tokens, 30),
        ("a cost", priced, cost(7), 7),
        ("free, no report", free.clone(), nothing, 0),
        ("free, tokens", free, tokens, 0),
        // The client says so of an endpoint on this computer without a price.
        ("local without a price", None, cost(0), 0),
    ] {
        let mut model = entry();
        model.model.provider = WorkModelProvider::Compatible;
        // Without a price the estimate is far higher: room for fifty of them.
        let limit = if price.is_some() { 5_000 } else { 1_000_000 };
        model.price = price;
        let run = run(&Arc::new(FakeHold::default()), limit);
        let model = gated_as(&run, model, Arc::new(Reports(reported)));
        for _ in 0..50 {
            let answer = model.client.call(request(), &|_| {}).await;
            assert!(answer.is_ok(), "{case}");
        }
        assert_eq!(run.total(), 50 * each, "{case}");
        let next = model.client.call(request(), &|_| {}).await;
        let spent = each == 100;
        assert_eq!(next.is_err(), spent, "{case}");
        assert_eq!(run.stopped(), spent.then_some(RemoteStop::Spent), "{case}");
    }
}

#[tokio::test]
async fn a_call_waits_while_those_on_their_way_could_take_the_rest() {
    let hold = Arc::new(FakeHold::default());
    let run = run(&hold, 100);
    let model = entry();
    let first = run.charge(&model, 10, 90).await.expect("room");
    let second = run.charge(&model, 10, 90);
    tokio::pin!(second);
    assert!(tokio::time::timeout(Duration::from_millis(30), &mut second)
        .await
        .is_err());
    // It was never sent, so it costs nothing and the next one goes.
    drop(first);
    let second = tokio::time::timeout(SOON, second).await.expect("woken");
    assert!(second.is_some());
    assert_eq!(run.stopped(), None);
}

#[tokio::test]
async fn a_call_asks_for_no_more_output_than_the_rest_pays_for() {
    let hold = Arc::new(FakeHold::default());
    let run = run(&hold, 5_000);
    let client = Costs::new(Some(2_000));
    let model = gated(&run, client.clone());
    let mut asks = request();
    asks.max_output_tokens = 4_000;
    // 5,000 are left, and then 3,000, of which the input takes ten.
    for _ in 0..2 {
        assert!(model.client.call(asks.clone(), &|_| {}).await.is_ok());
    }
    assert_eq!(*lock(&client.outputs), [4_000, 2_990]);
    // A thousand pay for no useful answer: nothing is sent.
    let refused = model.client.call(asks, &|_| {}).await;
    assert_eq!(refused.err(), Some(WorkModelError::Cancelled));
    assert_eq!(run.stopped(), Some(RemoteStop::Spent));
    assert_eq!(
        (client.calls.load(Ordering::SeqCst), run.total()),
        (2, 4_000)
    );
}

#[tokio::test]
async fn a_call_whose_input_alone_is_too_dear_is_not_sent() {
    let hold = Arc::new(FakeHold::default());
    let run = run(&hold, 5_000);
    let client = Costs::new(Some(1));
    let model = gated(&run, client.clone());
    let mut asks = request();
    asks.system[0].text = "a".repeat(10_000);
    let refused = model.client.call(asks, &|_| {}).await;
    assert_eq!(refused.err(), Some(WorkModelError::Cancelled));
    assert_eq!(run.stopped(), Some(RemoteStop::Spent));
    assert_eq!((client.calls.load(Ordering::SeqCst), run.total()), (0, 0));
}

#[test]
fn what_fits_is_the_most_the_money_pays_for() {
    let mut dear = entry();
    dear.price = Some(WorkModelPrice {
        input: 5_000_000,
        cached_input: 500_000,
        output: 25_000_000,
    });
    // Input, the most output, money, and what fits.
    for (input, most, money, fit) in [
        (10_000, 8_000, 250_000, Some(8_000)),
        (10_000, 8_000, 249_999, Some(7_999)),
        (10_000, 8_000, 75_600, Some(1_024)),
        (10_000, 8_000, 75_599, None),
        (10_000, 8_000, 50_000, None),
        // A call that wants little gets it or nothing.
        (0, 100, 2_500, Some(100)),
        (0, 100, 2_499, None),
        (0, 0, 0, Some(0)),
    ] {
        let found = fits(&dear, input, most, money);
        assert_eq!(found, fit, "{input} {most} {money}");
        assert!(found.is_none_or(|output| price(&dear, input, output) <= money));
    }
}

/// How far an answer got before it broke.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Got {
    Nothing,
    /// It began, and no word of it came: the model was thinking.
    Began,
    AWord,
}
/// Fails each call the way it is told.
struct Fails(WorkModelError, Got);
impl WorkModelClient for Fails {
    fn call<'a>(
        &'a self,
        request: WorkModelRequest,
        events: &'a (dyn Fn(WorkModelEvent) + Send + Sync),
    ) -> WorkModelFuture<'a> {
        Box::pin(async move {
            let one_try = request.one_try.expect("each send asks the hold");
            assert!(one_try.was_sent());
            match self.1 {
                Got::Nothing => {}
                Got::Began => one_try.note_began(),
                Got::AWord => events(WorkModelEvent::Text("one".into())),
            }
            Err(self.0)
        })
    }
}

#[tokio::test]
async fn a_call_that_was_never_sent_costs_nothing_and_one_that_broke_its_estimate() {
    use WorkModelError as E;
    let limited = E::RateLimited {
        retry_after_ms: None,
    };
    for (error, got, cost) in [
        (E::Unsent, Got::Nothing, 0),
        (E::Overloaded, Got::Nothing, 0),
        (E::Overloaded, Got::Began, 100),
        (E::Overloaded, Got::AWord, 100),
        (limited, Got::Nothing, 0),
        (limited, Got::Began, 100),
        (E::Network, Got::Nothing, 100),
        (E::Protocol, Got::Nothing, 100),
    ] {
        let run = run(&Arc::default(), 1_000);
        let model = gated(&run, Arc::new(Fails(error, got)));
        let mut asked = request();
        asked.one_try = Some(WorkModelTry::default());
        let failed = model.client.call(asked, &|_| {}).await;
        assert_eq!(failed.err(), Some(error));
        assert_eq!(run.total(), cost, "{error:?} {got:?}");
    }
    // The Mac is offline: each of nine tries is free.
    let run = run(&Arc::default(), 1_000);
    let model = gated(&run, Arc::new(Fails(E::Unsent, Got::Nothing)));
    for _ in 0..9 {
        assert!(model.client.call(request(), &|_| {}).await.is_err());
    }
    assert_eq!((run.total(), run.stopped()), (0, None));
}

/// The reading of a page has no caller that tries again, so the gate does, and
/// the hold is asked for every send.
#[tokio::test]
async fn a_busy_provider_is_asked_again_only_through_the_hold() {
    let busy = WorkModelError::RateLimited {
        retry_after_ms: Some(1),
    };
    // Whether the caller tries again by itself, how far the answer got, when the
    // run ends, how often the hold is asked, and the failure.
    let over = Some(WorkModelError::Cancelled);
    for (own, got, ends_at, asked, failure) in [
        (false, Got::Nothing, None, 3, Some(busy)),
        (true, Got::Nothing, None, 1, Some(busy)),
        (false, Got::Began, None, 1, Some(busy)),
        (false, Got::Nothing, Some(2), 2, over),
    ] {
        let hold = Arc::new(FakeHold::default());
        *lock(&hold.ends_at) = ends_at;
        let run = run(&hold, 1_000);
        let model = gated(&run, Arc::new(Fails(busy, got)));
        let mut asks = request();
        asks.one_try = own.then(WorkModelTry::default);
        let failed = model.client.call(asks, &|_| {}).await;
        assert_eq!(failed.err(), failure, "{own} {got:?} {ends_at:?}");
        assert_eq!(hold.asked.load(Ordering::SeqCst), asked, "{own} {got:?}");
    }
}

#[test]
fn a_busy_provider_is_waited_for_twice_and_never_long() {
    use WorkModelError as E;
    let limited = |retry_after_ms| E::RateLimited { retry_after_ms };
    let secs = |secs| Some(Duration::from_secs(secs));
    for (error, tries, wait) in [
        (E::Overloaded, 0, secs(1)),
        (limited(None), 1, secs(3)),
        (limited(Some(20_000)), 0, secs(20)),
        (limited(Some(20_001)), 0, None),
        (limited(Some(1)), 2, None),
        (E::Overloaded, 2, None),
        (E::Network, 0, None),
        (E::Unsent, 0, None),
    ] {
        assert_eq!(again_after(error, tries), wait, "{error:?} {tries}");
    }
}

/// Opens a page of `wiki.example.com` and says whether it was opened.
async fn opens(run: &RemoteRun, names: Arc<dyn RemoteNames>) -> bool {
    let opened = Arc::new(AtomicBool::new(false));
    let seen = opened.clone();
    let page = run.page(names, "wiki.example.com".into(), async move {
        seen.store(true, Ordering::SeqCst);
        Err(WorkError::Unavailable)
    });
    let _ = tokio::time::timeout(SOON, page).await.expect("it ended");
    opened.load(Ordering::SeqCst)
}

#[tokio::test]
async fn a_page_opens_only_when_its_name_leads_outside() {
    let run = run(&Arc::default(), 1_000);
    let named = |host: &str| host == "wiki.example.com";
    assert!(opens(&run, Arc::new(FakeNames(named))).await);
    assert!(!opens(&run, Arc::new(FakeNames(|_| false))).await);
}

/// The Mac sleeps while a name is looked up, or the grant is taken back: the page
/// is an act of its own, and the hold is asked for it right before.
#[tokio::test]
async fn a_run_that_ended_while_a_name_was_looked_up_opens_no_page() {
    struct Sleeps(Arc<FakeHold>);
    impl RemoteNames for Sleeps {
        fn outside<'a>(&'a self, _: &'a str) -> RemoteLook<'a> {
            Box::pin(async {
                *lock(&self.0.says) = Some(RemoteNo::Stopped);
                true
            })
        }
    }
    let hold = Arc::new(FakeHold::default());
    let run = run(&hold, 1_000);
    assert!(!opens(&run, Arc::new(Sleeps(hold.clone()))).await);
    assert_eq!(hold.asked.load(Ordering::SeqCst), 2);
    assert_eq!(run.stopped(), Some(RemoteStop::Told));
}

#[tokio::test]
async fn a_call_that_waits_for_the_cost_of_others_says_it_was_not_sent() {
    let run = run(&Arc::default(), 100);
    let first = run.charge(&entry(), 10, 90).await.expect("room");
    let model = gated(&run, Costs::new(Some(1)));
    let one_try = WorkModelTry::default();
    let mut asked = request();
    asked.one_try = Some(one_try.clone());
    let second = model.client.call(asked, &|_| {});
    tokio::pin!(second);
    assert!(tokio::time::timeout(Duration::from_millis(30), &mut second)
        .await
        .is_err());
    assert!(!one_try.was_sent());
    drop(first);
    let second = tokio::time::timeout(SOON, second).await.expect("woken");
    assert!(second.is_ok() && one_try.was_sent());
}

#[tokio::test]
async fn a_stop_ends_the_look_where_a_name_leads() {
    struct Never(tokio::sync::Notify);
    impl RemoteNames for Never {
        fn outside<'a>(&'a self, _: &'a str) -> RemoteLook<'a> {
            self.0.notify_one();
            Box::pin(std::future::pending())
        }
    }
    let run = run(&Arc::default(), 1_000);
    let names = Arc::new(Never(tokio::sync::Notify::new()));
    let stop = async {
        names.0.notified().await;
        run.stop();
    };
    let (opened, ()) = tokio::join!(opens(&run, names.clone()), stop);
    assert!(!opened);
}

#[tokio::test]
async fn an_unread_household_waits_and_a_stop_ends_the_wait() {
    let hold = Arc::new(FakeHold::default());
    *lock(&hold.says) = Some(RemoteNo::Unread);
    let run = run(&hold, 1_000);
    let ran = Arc::new(AtomicBool::new(false));
    let work = |ran: &Arc<AtomicBool>| {
        let ran = ran.clone();
        async move { ran.store(true, Ordering::SeqCst) }
    };
    // It asks again, and goes on once somebody can tell.
    let waits = run.hand_over(work(&ran), OnStop::Drop);
    tokio::pin!(waits);
    assert!(tokio::time::timeout(Duration::from_millis(40), &mut waits)
        .await
        .is_err());
    assert!(hold.asked.load(Ordering::SeqCst) > 1);
    assert!(!ran.load(Ordering::SeqCst));
    *lock(&hold.says) = None;
    assert_eq!(tokio::time::timeout(SOON, waits).await, Ok(Ok(())));
    assert!(ran.load(Ordering::SeqCst));
    // A stop ends the wait, and nothing starts.
    *lock(&hold.says) = Some(RemoteNo::Unread);
    let ran = Arc::new(AtomicBool::new(false));
    let stop = async {
        tokio::time::sleep(Duration::from_millis(20)).await;
        run.stop();
    };
    let (ended, ()) = tokio::time::timeout(SOON, async {
        tokio::join!(run.hand_over(work(&ran), OnStop::Drop), stop)
    })
    .await
    .expect("the wait ended");
    assert_eq!(ended, Err(RemoteNo::Stopped));
    assert!(!ran.load(Ordering::SeqCst));
}

#[tokio::test]
async fn a_hold_that_says_stop_ends_the_run() {
    let hold = Arc::new(FakeHold::default());
    *lock(&hold.says) = Some(RemoteNo::Stopped);
    let run = run(&hold, 1_000);
    assert!(!run.step().await);
    assert_eq!(run.stopped(), Some(RemoteStop::Told));
    // The hold is not asked again.
    assert!(!run.step().await);
    assert_eq!(hold.asked.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn nothing_starts_once_the_run_is_closed() {
    /// A hold whose act comes late: after the run was closed.
    struct Late(
        std::sync::mpsc::Sender<()>,
        Mutex<std::sync::mpsc::Receiver<()>>,
    );
    impl RemoteHold for Late {
        fn act(&self, act: Box<dyn FnOnce() + Send>) -> Result<(), RemoteNo> {
            let _ = self.0.send(());
            let _ = lock(&self.1).recv_timeout(SOON);
            act();
            Ok(())
        }
    }
    let (asked, was_asked) = std::sync::mpsc::channel();
    let (go, goes) = std::sync::mpsc::channel();
    let run = RemoteRun::new(Arc::new(Late(asked, Mutex::new(goes))), 1_000);
    let ran = Arc::new(AtomicBool::new(false));
    let (late, seen) = (run.clone(), ran.clone());
    let step = tokio::spawn(async move {
        late.hand_over(
            async move { seen.store(true, Ordering::SeqCst) },
            OnStop::Settle,
        )
        .await
    });
    tokio::task::spawn_blocking(move || was_asked.recv_timeout(SOON))
        .await
        .unwrap()
        .unwrap();
    run.close().await;
    go.send(()).unwrap();
    assert_eq!(step.await.unwrap(), Err(RemoteNo::Stopped));
    assert!(!ran.load(Ordering::SeqCst));
}

#[test]
fn only_public_named_pages_open() {
    for page in [
        "https://example.com/",
        "https://www.example.co.uk/a?b=c",
        "https://notts.net/",
        "https://ts.net.example.com/",
    ] {
        assert!(public_page(page), "{page}");
    }
    for page in [
        "http://example.com/",
        "https://example.com:8443/",
        "https://localhost/",
        "https://my-mac.local/",
        "https://my-mac/",
        "https://192.168.1.4/",
        "https://10.0.0.1/",
        "https://100.64.0.1/",
        "https://127.0.0.1/",
        "https://[::1]/",
        "https://8.8.8.8/",
        "https://ts.net/",
        "https://my-mac.tail1.ts.net/",
        "https://MY-MAC.Tail1.TS.net./",
        "https://somebody:secret@example.com/",
        "file:///etc/hosts",
        "not an address",
    ] {
        assert!(!public_page(page), "{page}");
    }
}

#[test]
fn a_tool_nobody_decided_on_is_refused() {
    assert!(offered("web_search"));
    for name in [
        "",
        "Web_Search",
        "web_search ",
        "mcp__notes__read",
        "new_tool",
    ] {
        assert!(!offered(name), "{name}");
    }
    let mut names: Vec<&str> = TOOLS.iter().map(|(name, _)| *name).collect();
    names.sort_unstable();
    let all = names.len();
    names.dedup();
    assert_eq!(names.len(), all, "one decision for each name");
    let offers: Vec<&str> = TOOLS
        .iter()
        .filter(|(_, decided)| *decided == RemoteUse::Offer)
        .map(|(name, _)| *name)
        .collect();
    assert_eq!(
        offers,
        [
            "web_search",
            "web_fetch",
            "create",
            "revise",
            "read_canvas",
            "finish"
        ]
    );
}

#[test]
fn nothing_of_a_run_is_printed() {
    let run = RemoteRun::new(Arc::new(FakeHold::default()), 5);
    assert_eq!(
        format!("{run:?}"),
        "RemoteRun { spent: 0, stopped: None, .. }"
    );
}

/// Every name the application can offer to a model, in every scope. The run is
/// an ordinary one that holds everything a set asks for before it lists tools.
pub(crate) fn every_tool_name(
    probe: WorkAttemptProbe,
    handle: crate::Handle,
    profile: ro_core::ids::ProfileId,
    grant: WorkAgentGrantV1,
    limits: WorkExecutionLimits,
    output: ro_core::work::WorkExpectedOutput,
    folder: String,
) -> Vec<String> {
    use super::super::{prompt, registry, run::LeadRun, tools::*};
    use ro_core::work::parts::WorkHelperV1;
    let run = LeadRun::new(
        probe,
        handle,
        profile,
        grant,
        limits,
        (vec![folder], vec![]),
        output,
        None,
    );
    run.blocks.bind(
        Some(ro_core::work::context::WorkContextSelectionV1 {
            environment: ro_core::work::WorkEnvironmentId::generate(),
            items: vec![],
            tabs: false,
            blocks: true,
        }),
        "Tick off my checklist",
    );
    let mut tools = prompt::lead_tools();
    tools.extend(prompt::file_tools());
    tools.extend(prompt::helper_tools());
    tools.extend([
        prompt::search_tool(),
        prompt::read_tool(),
        prompt::browse_tool(),
    ]);
    let helpers = registry::helpers();
    let sets: Vec<Arc<dyn LeadToolSet>> = registry::tool_sets()
        .into_iter()
        .chain(helpers.iter().map(|helper| helper.tools()))
        .collect();
    let scopes = [
        LeadScope::Lead,
        LeadScope::Helper(WorkHelperV1::Browser),
        LeadScope::Helper(WorkHelperV1::Research),
        LeadScope::Helper(WorkHelperV1::Computer),
        LeadScope::Helper(WorkHelperV1::Connection),
    ];
    let view = LeadRunView {
        run: &run,
        service: None,
    };
    for set in &sets {
        assert_eq!(set.remote(), RemoteUse::Never);
        for scope in scopes {
            tools.extend(set.tools(scope, &view));
        }
    }
    for helper in &helpers {
        assert_eq!(helper.remote(), RemoteUse::Never);
    }
    // These depend on what is installed on the computer that runs the test.
    tools.extend(crate::work_computer::definitions());
    tools.extend(crate::work_connections::gh::definitions());
    tools.extend(crate::work_connections::github_broker::definitions());
    tools.into_iter().map(|tool| tool.name).collect()
}
