use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::Mutex;

use serde_json::{json, Value};

use super::*;

/// Runs one recorded stream through the wire's decoder, split into odd-sized
/// chunks so framing across reads is exercised too.
fn decode(
    wire: WorkModelWire,
    fixture: &str,
) -> (Vec<WorkModelEvent>, Result<Decoded, WorkModelError>) {
    let mut decoder = WireDecoder::new(wire);
    let mut framer = sse::SseFramer::default();
    let mut frames = Vec::new();
    let mut out = Vec::new();
    for chunk in fixture.as_bytes().chunks(37) {
        framer.push(chunk, &mut frames).unwrap();
    }
    framer.finish(&mut frames).unwrap();
    for frame in frames.drain(..) {
        match decoder.event(&frame, &mut out) {
            Ok(Flow::Continue) => {}
            Ok(Flow::Done) => break,
            Err(error) => return (out, Err(error)),
        }
    }
    let decoded = decoder.finish(&mut out);
    (out, decoded)
}

fn sse(events: &[(&str, Value)]) -> String {
    events
        .iter()
        .map(|(name, data)| format!("event: {name}\ndata: {data}\n\n"))
        .collect()
}

pub(super) fn request(wire: WorkModelWire, model: &str) -> WorkModelRequest {
    WorkModelRequest {
        one_try: None,
        image_fence: ModelImageGate::new(Some(true)).fence(),
        model: WorkModelRef {
            provider: WorkModelProvider::OpenAi,
            wire,
            model: model.into(),
        },
        system: vec![
            WorkModelSystemBlock {
                text: "Core prompt.".into(),
                cache: true,
            },
            WorkModelSystemBlock {
                text: "Work context.".into(),
                cache: false,
            },
        ],
        tools: vec![WorkModelTool {
            name: "web_fetch".into(),
            description: "Read a page.".into(),
            schema: json!({"type": "object", "properties": {"url": {"type": "string"}}, "required": ["url"]}),
            strict: false,
        }],
        messages: vec![WorkModelMessage::User(vec![
            WorkModelPart::Text("Plan my trip".into()),
            WorkModelPart::Image {
                media_type: "image/png".into(),
                bytes: vec![1, 2, 3],
            },
        ])],
        max_output_tokens: 4_096,
        reasoning: Some(WorkModelReasoning::Medium),
        native_search: true,
        parallel_tools: true,
        tool_choice: WorkModelToolChoice::Auto,
        volatile_tail: 0,
        cache_key: None,
    }
}

fn texts(events: &[WorkModelEvent]) -> String {
    events
        .iter()
        .filter_map(|event| match event {
            WorkModelEvent::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn calls(parts: &[WorkModelPart]) -> Vec<(String, String, Value)> {
    parts
        .iter()
        .filter_map(|part| match part {
            WorkModelPart::ToolCall(call) => {
                Some((call.id.clone(), call.name.clone(), call.arguments.clone()))
            }
            _ => None,
        })
        .collect()
}

type Hits = Vec<(String, String, String)>;

fn searches(events: &[WorkModelEvent]) -> Vec<(String, Hits)> {
    events
        .iter()
        .filter_map(|event| match event {
            WorkModelEvent::Search { query, hits } => Some((
                query.clone(),
                hits.iter()
                    .map(|hit| (hit.url.clone(), hit.title.clone(), hit.snippet.clone()))
                    .collect(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn openai_streams_text_parallel_calls_reasoning_and_search() {
    let reasoning =
        json!({"type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "gAAA"});
    let search = json!({"type": "web_search_call", "id": "ws_1", "status": "completed",
        "action": {"type": "search", "query": "YC batch dates 2027",
            "sources": [{"type": "url", "url": "https://www.ycombinator.com/apply"}]}});
    let fixture = sse(&[
        (
            "response.created",
            json!({"type": "response.created", "response": {"status": "in_progress"}}),
        ),
        (
            "response.output_item.done",
            json!({"type": "response.output_item.done", "output_index": 0, "item": reasoning}),
        ),
        (
            "response.output_item.done",
            json!({"type": "response.output_item.done", "output_index": 1, "item": search}),
        ),
        (
            "response.output_text.delta",
            json!({"type": "response.output_text.delta", "delta": "Batch starts "}),
        ),
        (
            "response.output_text.delta",
            json!({"type": "response.output_text.delta", "delta": "in January."}),
        ),
        (
            "response.output_item.done",
            json!({"type": "response.output_item.done", "output_index": 2, "item": {
            "type": "message", "role": "assistant", "content": [{"type": "output_text",
            "text": "Batch starts in January.", "annotations": [{"type": "url_citation",
            "url": "https://www.ycombinator.com/apply", "title": "Apply to Y Combinator",
            "start_index": 0, "end_index": 24}]}]}}),
        ),
        (
            "response.function_call_arguments.delta",
            json!({"type": "response.function_call_arguments.delta", "delta": "{\"url\""}),
        ),
        (
            "response.output_item.done",
            json!({"type": "response.output_item.done", "output_index": 3, "item": {
            "type": "function_call", "call_id": "call_a", "name": "web_fetch", "arguments": "{\"url\":\"https://a.example\"}"}}),
        ),
        (
            "response.output_item.done",
            json!({"type": "response.output_item.done", "output_index": 4, "item": {
            "type": "function_call", "call_id": "call_b", "name": "web_fetch", "arguments": "{\"url\":\"https://b.example\"}"}}),
        ),
        (
            "response.completed",
            json!({"type": "response.completed", "response": {"status": "completed", "usage": {
            "input_tokens": 12000, "input_tokens_details": {"cached_tokens": 10000},
            "output_tokens": 900, "output_tokens_details": {"reasoning_tokens": 600}}}}),
        ),
    ]);
    let (events, decoded) = decode(WorkModelWire::OpenAiResponses, &fixture);
    let decoded = decoded.unwrap();
    assert_eq!(texts(&events), "Batch starts in January.");
    assert_eq!(
        searches(&events),
        vec![(
            "YC batch dates 2027".to_owned(),
            vec![(
                "https://www.ycombinator.com/apply".to_owned(),
                "Apply to Y Combinator".to_owned(),
                "Batch starts in January.".to_owned()
            )]
        )]
    );
    assert_eq!(decoded.stop, DecodedStop::End(WorkModelStop::ToolUse));
    assert_eq!(decoded.searches, 1);
    assert_eq!(
        calls(&decoded.assistant),
        vec![
            (
                "call_a".into(),
                "web_fetch".into(),
                json!({"url": "https://a.example"})
            ),
            (
                "call_b".into(),
                "web_fetch".into(),
                json!({"url": "https://b.example"})
            ),
        ]
    );
    let tool_events = events
        .iter()
        .filter(|event| matches!(event, WorkModelEvent::ToolCall(_)))
        .count();
    assert_eq!(tool_events, 2);
    assert_eq!(decoded.usage.input_tokens, 12_000);
    assert_eq!(decoded.usage.cached_input_tokens, 10_000);
    assert_eq!(decoded.usage.reasoning_tokens, 600);
    // The reasoning and search items come back first, verbatim, on the next call.
    assert!(matches!(&decoded.assistant[0], part if replayed(part, "openai") == Some(&reasoning)));
    let mut next = request(WorkModelWire::OpenAiResponses, "gpt-6-sol");
    next.messages
        .push(WorkModelMessage::Assistant(decoded.assistant.clone()));
    next.messages.push(WorkModelMessage::ToolResults(vec![
        WorkModelToolResult {
            call: "call_a".into(),
            content: "A".into(),
            is_error: false,
        },
        WorkModelToolResult {
            call: "call_b".into(),
            content: "gone".into(),
            is_error: true,
        },
    ]));
    let target = LeadTarget::direct(WorkModelProvider::OpenAi).unwrap();
    let body = openai::body(&next, &target).unwrap();
    let input = body["input"].as_array().unwrap();
    let kinds: Vec<&str> = input
        .iter()
        .map(|item| item["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "message",
            "reasoning",
            "web_search_call",
            "message",
            "function_call",
            "function_call",
            "function_call_output",
            "function_call_output"
        ]
    );
    assert_eq!(input[1]["encrypted_content"], "gAAA");
    assert_eq!(
        input[0]["content"][1]["image_url"],
        "data:image/png;base64,AQID"
    );
    assert_eq!(input[7]["output"], "Error: gone");
    assert_eq!(body["store"], false);
    assert_eq!(body["instructions"], "Core prompt.\n\nWork context.");
    assert_eq!(body["reasoning"]["effort"], "medium");
    assert_eq!(body["tools"][1]["type"], "web_search");
    assert_eq!(
        body["include"],
        json!([
            "reasoning.encrypted_content",
            "web_search_call.action.sources"
        ])
    );
}

#[test]
fn openai_limits_and_failures_close() {
    let incomplete = sse(&[(
        "response.incomplete",
        json!({"type": "response.incomplete", "response": {"incomplete_details": {"reason": "max_output_tokens"},
            "usage": {"input_tokens": 5, "output_tokens": 9}}}),
    )]);
    let (_, decoded) = decode(WorkModelWire::OpenAiResponses, &incomplete);
    assert_eq!(
        decoded.unwrap().stop,
        DecodedStop::End(WorkModelStop::MaxTokens)
    );

    let failed = sse(&[(
        "response.failed",
        json!({"type": "response.failed", "response": {"error": {"code": "server_error", "message": "secret words"}}}),
    )]);
    let (_, decoded) = decode(WorkModelWire::OpenAiResponses, &failed);
    assert_eq!(decoded.err(), Some(WorkModelError::Overloaded));

    let refused = sse(&[
        (
            "response.output_item.done",
            json!({"type": "response.output_item.done", "item": {
            "type": "message", "content": [{"type": "refusal", "refusal": "no"}]}}),
        ),
        (
            "response.completed",
            json!({"type": "response.completed", "response": {"usage": {}}}),
        ),
    ]);
    let (_, decoded) = decode(WorkModelWire::OpenAiResponses, &refused);
    assert_eq!(
        decoded.unwrap().stop,
        DecodedStop::End(WorkModelStop::Refused)
    );

    let truncated = sse(&[(
        "response.output_text.delta",
        json!({"type": "response.output_text.delta", "delta": "half"}),
    )]);
    let (_, decoded) = decode(WorkModelWire::OpenAiResponses, &truncated);
    assert_eq!(decoded.err(), Some(WorkModelError::Protocol));

    let malformed = sse(&[
        (
            "response.output_item.done",
            json!({"type": "response.output_item.done", "item": {"type": "function_call",
            "call_id": "c", "name": "web_fetch", "arguments": "{\"url\": "}}),
        ),
        (
            "response.completed",
            json!({"type": "response.completed", "response": {}}),
        ),
    ]);
    let (_, decoded) = decode(WorkModelWire::OpenAiResponses, &malformed);
    // The loop's schema check hands the model a fault it can correct.
    assert_eq!(calls(&decoded.unwrap().assistant)[0].2, json!("{\"url\": "));
}

#[test]
fn http_failures_classify_without_provider_text() {
    let body = br#"{"error":{"type":"invalid_request_error","message":"prompt is too long: 1200000 tokens"}}"#;
    assert_eq!(
        classify(StatusCode::BAD_REQUEST, body),
        WorkModelError::ContextTooLong
    );
    assert_eq!(
        classify(StatusCode::BAD_REQUEST, b"{}"),
        WorkModelError::BadRequest
    );
    assert_eq!(
        classify(StatusCode::UNAUTHORIZED, b""),
        WorkModelError::Unauthorized
    );
    assert_eq!(
        classify(StatusCode::from_u16(529).unwrap(), b""),
        WorkModelError::Overloaded
    );
    let quota = br#"{"error":{"code":"insufficient_quota"}}"#;
    assert_eq!(
        classify(StatusCode::TOO_MANY_REQUESTS, quota),
        WorkModelError::OverBudget
    );
    let credit = br#"{"error":{"type":"invalid_request_error","message":"Your credit balance is too low to access the API."}}"#;
    assert_eq!(
        classify(StatusCode::BAD_REQUEST, credit),
        WorkModelError::OverBudget
    );
    assert_eq!(
        stream_error("credit_balance_exhausted"),
        WorkModelError::OverBudget
    );
    let groq_plan = br#"{"error":{"message":"Request too large for model `openai/gpt-oss-120b` in organization `org_x` service tier `on_demand` on tokens per minute (TPM): Limit 8000, Requested 15847, please reduce your message size and try again.","type":"tokens","code":"rate_limit_exceeded"}}"#;
    assert_eq!(
        classify(StatusCode::PAYLOAD_TOO_LARGE, groq_plan),
        WorkModelError::PlanLimit
    );
    let openai_plan = br#"{"error":{"message":"Request too large for gpt-5 in organization org-x on tokens per min (TPM): Limit 30000, Requested 52000.","type":"tokens","code":"rate_limit_exceeded"}}"#;
    assert_eq!(
        classify(StatusCode::TOO_MANY_REQUESTS, openai_plan),
        WorkModelError::PlanLimit
    );
    let reached = br#"{"error":{"message":"Rate limit reached for gpt-5 on tokens per min (TPM): Limit 30000, Used 29000, Requested 2000.","type":"tokens","code":"rate_limit_exceeded"}}"#;
    assert_eq!(
        classify(StatusCode::TOO_MANY_REQUESTS, reached),
        WorkModelError::RateLimited {
            retry_after_ms: None
        }
    );
    assert_eq!(
        classify(StatusCode::PAYLOAD_TOO_LARGE, b"{}"),
        WorkModelError::ContextTooLong
    );
    let mut headers = HeaderMap::new();
    headers.insert(RETRY_AFTER, HeaderValue::from_static("7"));
    assert_eq!(retry_after(&headers), Some(Duration::from_secs(7)));
    headers.insert("retry-after-ms", HeaderValue::from_static("250"));
    assert_eq!(retry_after(&headers), Some(Duration::from_millis(250)));
}

#[test]
fn a_request_timeout_is_a_retryable_provider_wait_not_a_bad_request() {
    // A 408 says the server gave up waiting, not that the request was
    // malformed: the retry loop repeats only a rate limit or an overload.
    let error = classify(StatusCode::REQUEST_TIMEOUT, b"");
    assert_eq!(error, WorkModelError::Overloaded);
    let mut headers = HeaderMap::new();
    headers.insert(RETRY_AFTER, HeaderValue::from_static("7"));
    let failed = Failure {
        error,
        retry_after: retry_after(&headers),
    };
    assert_eq!(failed.retry_wait(0), Some(Duration::from_secs(7)));
    assert_eq!(
        Failure::retryable(classify(StatusCode::BAD_REQUEST, b"")).retry_wait(0),
        None
    );
}

#[test]
fn cost_follows_the_catalog_price_and_search_fees() {
    let client = LeadClient::new(
        LeadTarget::direct(WorkModelProvider::Anthropic).unwrap(),
        Arc::new(LeadStaticCredential::new(
            LeadSecret::new("k".into()).unwrap(),
        )),
        models::builtin_price(WorkModelProvider::Anthropic, "claude-opus-5-5"),
    );
    let decoded = Decoded {
        usage: WorkModelUsage {
            input_tokens: 1_000_000,
            cached_input_tokens: 500_000,
            cache_write_input_tokens: 0,
            output_tokens: 100_000,
            ..Default::default()
        },
        cache_write_tokens: 100_000,
        searches: 2,
        ..Default::default()
    };
    // 400k fresh × $4 + 500k cached × $0.20 + 100k written × $5 + 100k out × $20 + 2 × $0.01
    let expected = 1_600_000 + 100_000 + 500_000 + 2_000_000 + 20_000;
    let usage = client.usage(&decoded);
    assert_eq!(usage.cost_micros, Some(expected));
    assert_eq!(usage.cache_write_input_tokens, 100_000);
}

#[test]
fn targets_build_exact_urls_for_each_endpoint() {
    let gemini = LeadTarget::direct(WorkModelProvider::Google).unwrap();
    assert_eq!(
        gemini.call_url("gemini-3.8-flash", false).unwrap().as_str(),
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.8-flash:streamGenerateContent?alt=sse"
    );
    assert!(gemini.call_url("../../x", false).is_err());
    let deepseek = LeadTarget::direct(WorkModelProvider::DeepSeek).unwrap();
    assert_eq!(
        deepseek.call_url("deepseek-flash", false).unwrap().as_str(),
        "https://api.deepseek.com/chat/completions"
    );
    let openai = LeadTarget::direct(WorkModelProvider::OpenAi).unwrap();
    assert_eq!(
        openai.call_url("gpt-6-sol", false).unwrap().as_str(),
        "https://api.openai.com/v1/responses"
    );
    assert!(LeadTarget::compatible("http://example.com/v1").is_err());
    assert!(LeadTarget::compatible("http://localhost:11434/v1").is_ok());
    assert!(LeadTarget::compatible("https://user:pw@example.com/v1").is_err());
    let mut headers = HeaderMap::new();
    openai
        .authorize(&mut headers, &LeadSecret::new("tok".into()).unwrap())
        .unwrap();
    assert_eq!(headers["authorization"], "Bearer tok");
    assert!(headers["authorization"].is_sensitive());
}

/// A loopback server answering each connection with the next canned reply.
pub(super) fn serve(replies: Vec<String>) -> (String, std::sync::Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for reply in replies {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0_u8; 65_536];
            loop {
                let read = stream.read(&mut buffer).unwrap();
                request.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&request).to_string();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let length = head
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if body.len() >= length {
                        log.lock().unwrap().push(text);
                        break;
                    }
                }
            }
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    (address, seen)
}

pub(super) fn http_reply(status: &str, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n{headers}\r\n{body}",
        body.len()
    )
}

#[tokio::test]
async fn a_rate_limited_call_retries_after_the_hint_then_streams() {
    let stream = sse(&[
        (
            "response.output_text.delta",
            json!({"type": "response.output_text.delta", "delta": "Hi"}),
        ),
        (
            "response.output_item.done",
            json!({"type": "response.output_item.done", "item": {
            "type": "message", "content": [{"type": "output_text", "text": "Hi", "annotations": []}]}}),
        ),
        (
            "response.completed",
            json!({"type": "response.completed", "response": {"usage": {
            "input_tokens": 1000, "output_tokens": 10}}}),
        ),
    ]);
    let (base, seen) = serve(vec![
        http_reply(
            "429 Too Many Requests",
            "retry-after: 1\r\n",
            "{\"error\":{\"message\":\"slow\"}}",
        ),
        http_reply("200 OK", "content-type: text/event-stream\r\n", &stream),
    ]);
    let target = LeadTarget {
        wire: WorkModelWire::OpenAiResponses,
        upstream: WorkModelProvider::OpenAi,
        base: Url::parse(&base).unwrap(),
        go: false,
    };
    let client = LeadClient::new(
        target,
        Arc::new(LeadStaticCredential::new(
            LeadSecret::new("sk-test".into()).unwrap(),
        )),
        models::builtin_price(WorkModelProvider::OpenAi, "gpt-6-sol"),
    );
    let events = Mutex::new(Vec::new());
    let sink = |event: WorkModelEvent| {
        if let WorkModelEvent::Text(text) = event {
            events.lock().unwrap().push(text);
        }
    };
    let outcome = client
        .call(request(WorkModelWire::OpenAiResponses, "gpt-6-sol"), &sink)
        .await
        .unwrap();
    assert_eq!(outcome.stop, WorkModelStop::EndTurn);
    assert_eq!(*events.lock().unwrap(), vec!["Hi".to_owned()]);
    // 1,000 in × $2 + 10 out × $10, rounded up to whole micro-dollars.
    assert_eq!(outcome.usage.cost_micros, Some(2_100));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert!(seen[1].starts_with("POST /v1/responses "));
    assert!(seen[1]
        .to_ascii_lowercase()
        .contains("authorization: bearer sk-test"));
}

/// One call to the server at `base`, and how it failed.
async fn fails_at(base: &str, wire: WorkModelWire, upstream: WorkModelProvider) -> WorkModelError {
    match asks_at(base, wire, upstream, None).await {
        Ok(_) => panic!("it answered"),
        Err(error) => error,
    }
}

/// One call to the server at `base`, sent once only with `one_try`.
async fn asks_at(
    base: &str,
    wire: WorkModelWire,
    upstream: WorkModelProvider,
    one_try: Option<WorkModelTry>,
) -> Result<WorkModelOutcome, WorkModelError> {
    let target = LeadTarget {
        wire,
        upstream,
        base: Url::parse(base).unwrap(),
        go: false,
    };
    let secret = LeadSecret::new("sk-test".into()).unwrap();
    let client = LeadClient::new(target, Arc::new(LeadStaticCredential::new(secret)), None);
    let mut asked = request(wire, "a-model");
    asked.one_try = one_try;
    client.call(asked, &|_| {}).await
}

/// A caller that decides on each send itself gets one, whatever the provider
/// says, and hears whether an answer had begun. Any other call is sent again.
#[tokio::test]
async fn a_call_of_one_try_is_sent_once_and_says_whether_its_answer_began() {
    let stream = "content-type: text/event-stream\r\n";
    let begun = |code: &str| {
        let events = sse(&[
            (
                "message_start",
                json!({"type": "message_start", "message": {"usage": {"input_tokens": 9, "output_tokens": 1}}}),
            ),
            ("error", json!({"type": "error", "error": {"type": code}})),
        ]);
        http_reply("200 OK", stream, &events)
    };
    let refused = |status: &str| http_reply(status, "retry-after: 0\r\n", "{}");
    let slow = |retry_after_ms| WorkModelError::RateLimited { retry_after_ms };
    for (reply, error, began) in [
        (begun("overloaded_error"), WorkModelError::Overloaded, true),
        (begun("api_error"), WorkModelError::Overloaded, true),
        (begun("rate_limit_error"), slow(None), true),
        (refused("429 Too Many Requests"), slow(Some(0)), false),
        (refused("529 Overloaded"), WorkModelError::Overloaded, false),
    ] {
        for one_try in [Some(WorkModelTry::default()), None] {
            let (base, seen) = serve(vec![reply.clone(); 3]);
            let (wire, upstream) = (
                WorkModelWire::AnthropicMessages,
                WorkModelProvider::Anthropic,
            );
            let failed = asks_at(&base, wire, upstream, one_try.clone()).await;
            assert_eq!(failed.err(), Some(error), "{reply}");
            let sends = if one_try.is_some() { 1 } else { 3 };
            assert_eq!(seen.lock().unwrap().len(), sends, "{reply}");
            if let Some(one_try) = one_try {
                assert_eq!(one_try.has_begun(), began, "{reply}");
            }
        }
    }
}

#[tokio::test]
async fn an_answer_that_paused_goes_on_only_when_the_client_may_send_again() {
    let paused = sse(&[
        (
            "message_start",
            json!({"type": "message_start", "message": {"usage": {"input_tokens": 9, "output_tokens": 1}}}),
        ),
        (
            "message_delta",
            json!({"type": "message_delta", "delta": {"stop_reason": "pause_turn"}, "usage": {"output_tokens": 1}}),
        ),
        ("message_stop", json!({"type": "message_stop"})),
    ]);
    let stream = "content-type: text/event-stream\r\n";
    for (one_try, sends) in [(Some(WorkModelTry::default()), 1), (None, 4)] {
        let (base, seen) = serve(vec![http_reply("200 OK", stream, &paused); 4]);
        let (wire, upstream) = (
            WorkModelWire::AnthropicMessages,
            WorkModelProvider::Anthropic,
        );
        let outcome = asks_at(&base, wire, upstream, one_try).await.unwrap();
        // As one that paused too often: what there is, cut short, at its cost.
        assert_eq!(outcome.stop, WorkModelStop::MaxTokens);
        assert_eq!(outcome.usage.input_tokens, 9 * sends);
        assert_eq!(seen.lock().unwrap().len() as u64, sends);
    }
}

#[tokio::test]
async fn a_call_that_reached_nobody_says_that_nothing_was_sent() {
    let (wire, upstream) = (WorkModelWire::OpenAiResponses, WorkModelProvider::OpenAi);
    let closed = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}/v1", listener.local_addr().unwrap())
    };
    let unsent = fails_at(&closed, wire, upstream).await;
    assert_eq!(unsent, WorkModelError::Unsent);
    // Once it was sent, nobody can tell what came of it.
    let (base, seen) = serve(vec![String::new()]);
    let broke = fails_at(&base, wire, upstream).await;
    assert_eq!(broke, WorkModelError::Network);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn an_answer_that_paused_and_reached_nobody_after_that_was_sent() {
    let paused = sse(&[
        (
            "message_start",
            json!({"type": "message_start", "message": {"usage": {"input_tokens": 9, "output_tokens": 1}}}),
        ),
        (
            "message_delta",
            json!({"type": "message_delta", "delta": {"stop_reason": "pause_turn"}, "usage": {"output_tokens": 1}}),
        ),
        ("message_stop", json!({"type": "message_stop"})),
    ]);
    // The server is gone after its first reply.
    let stream = "content-type: text/event-stream\r\n";
    let (base, seen) = serve(vec![http_reply("200 OK", stream, &paused)]);
    let (wire, upstream) = (
        WorkModelWire::AnthropicMessages,
        WorkModelProvider::Anthropic,
    );
    let failed = fails_at(&base, wire, upstream).await;
    assert_eq!(failed, WorkModelError::Network);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn an_unauthorized_call_fails_closed_without_retrying() {
    let (base, seen) = serve(vec![http_reply("401 Unauthorized", "", "{}")]);
    let target = LeadTarget {
        wire: WorkModelWire::OpenAiResponses,
        upstream: WorkModelProvider::OpenAi,
        base: Url::parse(&base).unwrap(),
        go: false,
    };
    let client = LeadClient::new(
        target,
        Arc::new(LeadStaticCredential::new(
            LeadSecret::new("sk-test".into()).unwrap(),
        )),
        None,
    );
    let error = client
        .call(
            request(WorkModelWire::OpenAiResponses, "gpt-6-sol"),
            &|_| {},
        )
        .await
        .err();
    assert_eq!(error, Some(WorkModelError::Unauthorized));
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn another_providers_reasoning_is_never_replayed() {
    let mut request = request(WorkModelWire::ChatCompletions, "deepseek-flash");
    let from = |origin: Option<&str>| {
        let mut part = json!({"wire": "chat", "value": {"reasoning_content": "thought"}});
        if let Some(origin) = origin {
            part["origin"] = json!(origin);
        }
        WorkModelPart::Replay(part)
    };
    request.messages.push(WorkModelMessage::Assistant(vec![
        from(Some("deepseek")),
        from(Some("groq")),
        from(Some("deepseek@ro")),
        from(None),
        WorkModelPart::Text("answer".into()),
    ]));
    strip_foreign_replays(&mut request, "deepseek");
    let Some(WorkModelMessage::Assistant(parts)) = request.messages.last() else {
        panic!("assistant turn kept");
    };
    let origins: Vec<Option<&str>> = parts
        .iter()
        .filter_map(|part| match part {
            WorkModelPart::Replay(value) => Some(value.get("origin").and_then(Value::as_str)),
            _ => None,
        })
        .collect();
    assert_eq!(origins, vec![Some("deepseek"), None]);
    assert_eq!(parts.len(), 3);
}

fn search_tools(body: &Value, tool_type: &str) -> Vec<Value> {
    body["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|tool| tool["type"] == tool_type)
        .cloned()
        .collect()
}

#[test]
fn direct_native_search_sends_each_providers_own_tool_uncapped() {
    let openai_call = request(WorkModelWire::OpenAiResponses, "gpt-6-luna");
    let direct = openai::body(
        &openai_call,
        &LeadTarget::direct(WorkModelProvider::OpenAi).unwrap(),
    )
    .unwrap();
    assert_eq!(search_tools(&direct, "web_search").len(), 1);
    assert!(direct.get("max_tool_calls").is_none());

    let anthropic_call = request(WorkModelWire::AnthropicMessages, "claude-sonnet-5");
    let body = anthropic::body(
        &anthropic_call,
        &LeadTarget::direct(WorkModelProvider::Anthropic).unwrap(),
    )
    .unwrap();
    assert_eq!(
        search_tools(&body, "web_search_20250305")
            .first()
            .map(|tool| tool["max_uses"].clone()),
        Some(json!(8)),
        "the local ceiling"
    );

    let call = request(WorkModelWire::Gemini, "gemini-3.5-flash");
    assert!(gemini::body(
        &call,
        &LeadTarget::direct(WorkModelProvider::Google).unwrap()
    )
    .unwrap()["tools"]
        .to_string()
        .contains("googleSearch"));
}

#[test]
fn local_endpoint_usage_preserves_explicit_rates_and_keeps_tokens() {
    for base in ["http://localhost:11434/v1", "https://192.168.1.2/v1"] {
        let client = LeadClient::new(
            LeadTarget::compatible(base).unwrap(),
            Arc::new(LeadStaticCredential::new(
                LeadSecret::new("fixture".into()).unwrap(),
            )),
            Some(WorkModelPrice {
                input: 1000,
                cached_input: 100,
                output: 5000,
            }),
        );
        let result = client.usage(&Decoded {
            usage: WorkModelUsage {
                input_tokens: 100,
                output_tokens: 10,
                ..Default::default()
            },
            provider_cost_micros: Some(9000),
            searches: 1,
            ..Default::default()
        });
        assert_eq!(result.cost_micros, Some(9000));
        assert_eq!(result.input_tokens, 100);
        assert_eq!(
            client
                .usage(&Decoded {
                    usage: WorkModelUsage {
                        input_tokens: 1_000_000,
                        output_tokens: 100_000,
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .cost_micros,
            Some(1500)
        );
        let free = LeadClient::new(
            LeadTarget::compatible(base).unwrap(),
            Arc::new(LeadStaticCredential::new(
                LeadSecret::new("fixture".into()).unwrap(),
            )),
            None,
        );
        assert_eq!(
            free.usage(&Decoded {
                usage: WorkModelUsage {
                    input_tokens: 100,
                    output_tokens: 10,
                    ..Default::default()
                },
                ..Default::default()
            })
            .cost_micros,
            Some(0)
        );
    }
}
