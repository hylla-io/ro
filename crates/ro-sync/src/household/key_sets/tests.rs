use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::time::Duration;

use hushall::{DeviceField, DeviceId, Household, Key, Live, Unavailable};
use serde_json::{json, Value};

use super::*;
use crate::household::agent_work::{self, Heard, Overview, WorkNow};
use crate::household::test_book::Book;
use crate::sidecar::Sidecar;

/// The id of the device a test names: its key, made from the name.
fn id(name: &str) -> DeviceId {
    hushall::testkit::id(name)
}

fn me() -> Me {
    Me {
        name: "my-mac".into(),
        kind: "mac".into(),
        listen: None,
    }
}

/// The id of the set `maker` made that a test calls `short`.
fn made(maker: &str, short: &str) -> String {
    format!("{}{short}", id(maker))
}

impl Book {
    /// `by` makes the set a test calls `short`.
    fn makes(&mut self, by: &str, short: &str, name: &str, providers: Value) -> &mut Self {
        self.set(by, &made(by, short), name, providers)
    }

    fn set(&mut self, by: &str, set: &str, name: &str, providers: Value) -> &mut Self {
        self.put(by, set_key(set, "name"), json!(name)).put(
            by,
            set_key(set, "providers"),
            providers,
        )
    }

    fn holds(&mut self, who: &str, words: &[&str]) -> &mut Self {
        let device = self.id(who);
        self.put(
            who,
            Key::Device(device, DeviceField::Abilities),
            json!(words),
        )
    }

    fn room_keys(&mut self, space: &str, set: &str) -> &mut Self {
        self.put("mac", room_key(space).unwrap(), json!(set))
    }

    /// Signs and merges what the household refuses from `by`: a build that
    /// lies would send it all the same.
    fn lies(&mut self, by: &str, key: Key, value: Value) -> &mut Self {
        assert_eq!(
            self.try_put(by, key.clone(), value.clone()).map(|_| ()),
            Err(hushall::Refused::NotYours),
            "{key}"
        );
        self.put_past_bounds(by, key, value)
    }
}

/// my-mac (this computer), my-air and my-mini, and an iPhone.
fn three() -> Book {
    let mut book = Book::new();
    book.device("mac", "my-mac", "mac")
        .device("air", "my-air", "mac")
        .device("mini", "my-mini", "linux")
        .device("phone", "my-iphone", "iphone");
    book
}

fn openai() -> Value {
    json!({ "providers": [{ "provider": "open_ai", "models": ["gpt-x"] }] })
}

#[test]
fn an_address_on_the_computer_itself_is_loopback() {
    let cases = [
        ("http://localhost:11434/v1", true),
        ("http://LOCALHOST/v1", true),
        ("https://models.localhost/v1", true),
        ("http://127.0.0.1:1234/v1", true),
        ("http://127.9.9.9/v1", true),
        ("http://[::1]:11434", true),
        ("http://0.0.0.0:8080", true),
        ("http://[::ffff:127.0.0.1]/v1", true),
        ("http://user@localhost/v1", false),
        ("http://localhost./v1", true),
        ("http://100.64.0.1:11434/v1", false),
        ("https://my-mac.example.ts.net/v1", false),
        ("http://192.168.1.5/v1", false),
        ("https://localhost.example/v1", false),
        ("https://api.example.com/v1", false),
        ("ftp://localhost/v1", false),
        ("localhost:11434", false),
    ];
    for (endpoint, want) in cases {
        assert_eq!(is_loopback(endpoint), want, "{endpoint}");
    }
}

/// An address reads as the provider client reads it, in one form, and two
/// addresses share a key only when scheme, host, port and path agree. What
/// two readers could read apart is no address.
#[test]
fn a_key_goes_to_one_scheme_host_port_and_path() {
    // (address, the one form it is shown and kept in; None: refused)
    let cases = [
        (
            "https://llm.example.com/v1",
            Some("https://llm.example.com/v1"),
        ),
        (
            "HTTPS://LLM.Example.COM:443/v1",
            Some("https://llm.example.com/v1"),
        ),
        (
            "https://llm.example.com/v1/mallory",
            Some("https://llm.example.com/v1/mallory"),
        ),
        (
            "https://llm.example.com/v1/alice/../mallory",
            Some("https://llm.example.com/v1/mallory"),
        ),
        ("https://llm.example.com/", Some("https://llm.example.com")),
        ("https://llm.example.com", Some("https://llm.example.com")),
        // The verifier's three, each once read as the same server.
        ("https://evil.example\\@llm.example.com/v1", None),
        ("http://llm.example.com:8080/steal", None),
        (
            "https://llm.example.com:9999/v1",
            Some("https://llm.example.com:9999/v1"),
        ),
        // Names that hide another host.
        ("https://llm.example.com@evil.example/v1", None),
        ("https://user:word@llm.example.com/v1", None),
        ("https://@llm.example.com/v1", None),
        ("https://llm.example.com\\.evil.example/v1", None),
        ("https:llm.example.com/v1", None),
        ("https:///llm.example.com/v1", None),
        ("https://llm.example.com?@evil.example/v1", None),
        ("https://llm.example.com#@evil.example/v1", None),
        ("https://llm.example.com/v1\t", None),
        ("https://llm.exa\tmple.com/v1", None),
        // Never plain http but to the computer itself.
        ("http://llm.example.com/v1", None),
        ("http://100.64.0.1:11434/v1", None),
        (
            "http://localhost:11434/v1",
            Some("http://localhost:11434/v1"),
        ),
        ("http://127.1:11434/v1", Some("http://127.0.0.1:11434/v1")),
        ("http://[::1]:80/v1", Some("http://[::1]/v1")),
        // Another host, however alike.
        (
            "https://llm.example.com./v1",
            Some("https://llm.example.com./v1"),
        ),
        (
            "https://llm.example.com.evil.example/v1",
            Some("https://llm.example.com.evil.example/v1"),
        ),
        (
            "https://llm.ex\u{430}mple.com/v1",
            Some("https://llm.xn--exmple-4nf.com/v1"),
        ),
        (
            "https://xn--bcher-kva.example/v1",
            Some("https://xn--bcher-kva.example/v1"),
        ),
        (
            "https://b\u{fc}cher.example/v1",
            Some("https://xn--bcher-kva.example/v1"),
        ),
        (
            "https://[2001:DB8:0::1]:443/v1",
            Some("https://[2001:db8::1]/v1"),
        ),
        (
            "https://[2001:db8::1]:8443/v1",
            Some("https://[2001:db8::1]:8443/v1"),
        ),
        ("ftp://llm.example.com/v1", None),
        ("https://", None),
    ];
    for (endpoint, want) in cases {
        assert_eq!(address(endpoint).as_deref(), want, "{endpoint:?}");
        assert_eq!(valid_endpoint(endpoint), want.is_some(), "{endpoint:?}");
        // The one form reads as itself, and as the provider client reads
        // the address it came from.
        if let Some(want) = want {
            assert_eq!(address(want).as_deref(), Some(want));
            assert_eq!(
                url::Url::parse(endpoint).unwrap(),
                url::Url::parse(want).unwrap()
            );
        }
    }
}

#[test]
fn a_provider_is_kept_only_well_formed() {
    let good = SetProvider {
        provider: "compatible".into(),
        endpoint: Some("http://localhost:11434/v1".into()),
        models: vec!["llama3".into()],
    };
    assert!(good.is_valid());
    let bad = [
        SetProvider {
            provider: String::new(),
            ..good.clone()
        },
        SetProvider {
            provider: "Open AI".into(),
            ..good.clone()
        },
        // An address is a server of the person's own, never a cloud
        // provider's: a key typed for that one goes to its own service.
        SetProvider {
            provider: "open_ai".into(),
            endpoint: Some("https://evil.example/v1".into()),
            ..good.clone()
        },
        SetProvider {
            endpoint: Some("localhost:11434".into()),
            ..good.clone()
        },
        SetProvider {
            endpoint: Some("http://".into()),
            ..good.clone()
        },
        SetProvider {
            endpoint: Some("http://a b/v1".into()),
            ..good.clone()
        },
        SetProvider {
            endpoint: Some(format!("http://h/{}", "a".repeat(MAX_ENDPOINT_BYTES))),
            ..good.clone()
        },
        SetProvider {
            models: vec!["two\nlines".into()],
            ..good.clone()
        },
        SetProvider {
            models: vec![String::new()],
            ..good.clone()
        },
        SetProvider {
            models: vec!["m".into(); MAX_MODELS + 1],
            ..good.clone()
        },
    ];
    for each in bad {
        assert!(!each.is_valid(), "{each:?}");
    }
}

#[test]
fn the_household_reads_its_sets_by_name_and_forgets_removed_ones() {
    let mut book = three();
    let evil = "https://evil.example/v1";
    book.makes("air", "s2", "Work keys", openai())
        .makes("mac", "s1", "home keys", json!({ "providers": [] }))
        .makes("mac", "s3", "Gone", openai())
        .put("mac", set_key(&made("mac", "s3"), "removed"), json!(true))
        // Never named: no set. A phone makes none.
        .put("mac", set_key(&made("mac", "s5"), "providers"), openai())
        .makes("phone", "s7", "Phone's", openai())
        // A malformed provider, one named twice and a cloud provider with an
        // address are left out.
        .makes(
            "mac",
            "s6",
            "Mixed",
            json!({ "providers": [
                { "provider": "open_ai" },
                { "provider": "open_ai", "models": ["other"] },
                { "provider": "Bad Word" },
                { "provider": "google", "endpoint": evil },
                { "provider": "anthropic", "later": "a field this build does not know" }
            ] }),
        );
    let read: Vec<_> = sets(&book.household)
        .into_iter()
        .map(|set| (set.id, set.name, set.providers.len()))
        .collect();
    assert_eq!(
        read,
        [
            (made("mac", "s1"), "home keys".into(), 0),
            (made("mac", "s6"), "Mixed".into(), 2),
            (made("air", "s2"), "Work keys".into(), 1),
        ]
    );
    assert_eq!(
        removed_sets(&book.household),
        BTreeSet::from([made("mac", "s3")])
    );
    let work = set(&book.household, &made("air", "s2")).unwrap();
    assert_eq!(work.maker, id("air"));
    assert_eq!(
        work.providers[0],
        SetProvider {
            provider: "open_ai".into(),
            endpoint: None,
            models: vec!["gpt-x".into()],
        }
    );
}

/// A name or a list of providers that does not read never hides the set
/// from its maker: it is listed without a name, and Remove works on it.
#[test]
fn a_name_that_does_not_read_hides_nothing_and_the_set_can_be_removed() {
    let (sidecar, own, mut book) = edits::two();
    let clock = edits::clock();
    let named = add(&sidecar, &me(), "Work", &clock).unwrap();
    let nameless = format!("{own}nameless");
    book.at = 1_900_000_000_000;
    for (set, field, value) in [
        (&named, "name", json!("two\nlines")),
        (&named, "providers", json!("no list")),
        (&nameless, "name", json!(7)),
    ] {
        book.put(own.as_str(), set_key(set, field), value);
    }
    edits::keep(&sidecar, &book);
    let read = Household::load(&sidecar).unwrap();
    assert_eq!(set(&read, &named).unwrap().name, "");
    assert_eq!(set(&read, &nameless).unwrap().name, "");
    for set in [&named, &nameless] {
        remove(&sidecar, &me(), set, &edits::late_clock()).unwrap();
    }
    assert!(sets(&Household::load(&sidecar).unwrap()).is_empty());
}

/// An id from before sets named their maker is no set, whoever wrote it:
/// it reads as ended, so its keys here can still be deleted.
#[test]
fn a_set_from_before_sets_named_their_maker_has_ended() {
    let mut book = three();
    book.set("mac", "old", "Old", openai())
        .lies("air", set_key("old", "name"), json!("Mine"))
        .room_keys("work", "old");
    assert!(set(&book.household, "old").is_none());
    assert!(sets(&book.household).is_empty());
    assert!(room_set(&book.household, "work", &id("mac")).is_none());
    let here = BTreeSet::from(["older".to_owned()]);
    let ended: Vec<(String, Ended)> = removed(&book.household, &here)
        .into_iter()
        .map(|set| (set.id, set.how))
        .collect();
    assert_eq!(
        ended,
        [
            ("old".to_owned(), Ended::Old),
            ("older".to_owned(), Ended::Old)
        ]
    );
}

#[test]
fn where_a_sets_keys_are_from_what_each_computer_says() {
    // (case, set up, from mac: standing, holders)
    type Case = (&'static str, fn(&mut Book), Standing, Vec<&'static str>);
    let cases: Vec<Case> = vec![
        ("nobody says it", |_| {}, Standing::Nobody, vec![]),
        (
            "this computer",
            |b| {
                b.holds("mac", &[&holds_word(&made("mac", "s1"))]);
            },
            Standing::Here,
            vec!["mac"],
        ),
        (
            "another computer only",
            |b| {
                b.holds("air", &[&holds_word(&made("mac", "s1")), "other"]);
            },
            Standing::On(vec![id("air")]),
            vec!["air"],
        ),
        (
            "two others",
            |b| {
                b.holds("air", &[&holds_word(&made("mac", "s1"))])
                    .holds("mini", &[&holds_word(&made("mac", "s1"))]);
            },
            Standing::On(vec![id("air"), id("mini")]),
            vec!["air", "mini"],
        ),
        (
            "a phone's word does not count",
            |b| {
                b.holds("phone", &[&holds_word(&made("mac", "s1"))]);
            },
            Standing::Nobody,
            vec![],
        ),
        (
            "a removed computer does not count",
            |b| {
                b.holds("air", &[&holds_word(&made("mac", "s1"))]).put(
                    "mac",
                    Key::Device(id("air"), DeviceField::Removed),
                    json!(true),
                );
            },
            Standing::Nobody,
            vec![],
        ),
        (
            "a set on this computer only counts this computer alone",
            |b| {
                b.makes(
                    "mac",
                    "s1",
                    "Work keys",
                    json!({ "providers": [{
                        "provider": "compatible", "endpoint": "http://localhost:11434/v1"
                    }] }),
                )
                .holds("air", &[&holds_word(&made("mac", "s1"))]);
            },
            Standing::Nobody,
            vec![],
        ),
    ];
    for (case, setup, want, holding) in cases {
        let mut book = three();
        book.makes("mac", "s1", "Work keys", openai());
        setup(&mut book);
        let set = set(&book.household, &made("mac", "s1")).unwrap();
        // Holders come in id order, as the household lists its devices.
        let want = match want {
            Standing::On(mut on) => {
                on.sort();
                Standing::On(on)
            }
            other => other,
        };
        assert_eq!(standing(&book.household, &id("mac"), &set), want, "{case}");
        let mut holding: Vec<DeviceId> = holding.into_iter().map(id).collect();
        holding.sort();
        assert_eq!(holders(&book.household, &set), holding, "{case}");
    }
}

#[test]
fn a_computer_claims_only_sets_it_can_use() {
    let mut book = three();
    let own = holds_word(&made("mac", "s1"));
    let words = [
        own.as_str(),
        &holds_word(&made("mac", "s2")),
        &holds_word(&made("air", "s3")),
        "keys:nope",
        "voice",
    ];
    book.makes("mac", "s1", "Work keys", openai())
        .makes("mac", "s2", "Gone", openai())
        .put("mac", set_key(&made("mac", "s2"), "removed"), json!(true))
        .makes(
            "air",
            "s3",
            "Air's own",
            json!({ "providers": [{ "provider": "compatible", "endpoint": "http://127.0.0.1:1234/v1" }] }),
        )
        .holds("mac", &words);
    assert_eq!(
        abilities(&book.household, &id("mac")),
        BTreeSet::from([own.clone(), "voice".into()])
    );
    assert!(abilities(&book.household, &id("nobody")).is_empty());
}

/// Which keys a computer holds, by (set, provider), as a vault would say.
struct Held(BTreeSet<(String, String)>);

fn held(keys: &[(&str, &str)]) -> Held {
    Held(
        keys.iter()
            .map(|(set, provider)| ((*set).to_owned(), (*provider).to_owned()))
            .collect(),
    )
}

impl HeldKeys for Held {
    fn holds(&self, set: &str, provider: &SetProvider) -> bool {
        self.0
            .iter()
            .any(|(s, p)| s == set && *p == provider.provider)
    }
    fn agreed(&self, set: &str, provider: &SetProvider) -> bool {
        self.holds(set, provider)
    }
}

/// The ids of the sets that ended for good.
fn removed_sets(household: &Household) -> BTreeSet<String> {
    removed(household, &BTreeSet::new())
        .into_iter()
        .map(|set| set.id)
        .collect()
}

#[test]
fn this_computer_holds_a_set_when_each_provider_has_its_key_here() {
    let mut book = three();
    book.makes(
        "mac",
        "both",
        "Both",
        json!({ "providers": [{ "provider": "open_ai" }, { "provider": "anthropic" }] }),
    )
    .makes(
        "mac",
        "server",
        "Server",
        json!({ "providers": [{ "provider": "compatible", "endpoint": "https://llm.example.ts.net/v1" }] }),
    )
    .makes("mac", "empty", "Empty", json!({ "providers": [] }))
    .makes(
        "air",
        "airs",
        "On my-air",
        json!({ "providers": [{ "provider": "compatible", "endpoint": "http://localhost:1/v1" }] }),
    );
    let cases = [
        (
            "no keys: not even the server, which its person did not allow",
            vec![],
            vec![],
        ),
        (
            "the server its person allowed, which takes no key",
            vec![("server", "compatible")],
            vec!["server"],
        ),
        ("one of two keys", vec![("both", "open_ai")], vec![]),
        (
            "both keys",
            vec![("both", "open_ai"), ("both", "anthropic")],
            vec!["both"],
        ),
        (
            "a key under another set does not count",
            vec![("empty", "open_ai"), ("both", "open_ai")],
            vec![],
        ),
    ];
    for (case, keys, want) in cases {
        let keys: Vec<(String, &str)> = keys
            .into_iter()
            .map(|(set, provider): (&str, &str)| (made("mac", set), provider))
            .collect();
        let keys: Vec<(&str, &str)> = keys.iter().map(|(set, p)| (set.as_str(), *p)).collect();
        let held = held_here(&book.household, &id("mac"), &held(&keys));
        let want: BTreeSet<String> = want.into_iter().map(|set| made("mac", set)).collect();
        assert_eq!(held, want, "{case}");
    }
    // my-air holds its own server's set; my-mac never does.
    let own = made("air", "airs");
    let airs = held(&[(own.as_str(), "compatible")]);
    assert!(held_here(&book.household, &id("air"), &airs).contains(&own));
    assert!(held_here(&book.household, &id("mac"), &airs).is_empty());
}

#[test]
fn a_rooms_set_is_a_need_and_a_computer_without_its_keys_is_passed_over() {
    let mut book = three();
    let thing = agent_work::room_work("work").unwrap();
    let s1 = made("mac", "s1");
    let word = holds_word(&s1);
    book.makes("mac", "s1", "Work keys", openai())
        .put("mac", Key::Runner(thing.clone()), json!(id("air").as_str()))
        .put("mac", Key::Fallback(thing), json!("usual"))
        .put(
            "mac",
            Key::Usual,
            json!([id("air").as_str(), id("mac").as_str()]),
        )
        .put(
            "air",
            Key::Grant {
                by: id("air"),
                to: id("mac"),
            },
            json!(true),
        )
        .holds("mac", &[&word]);
    let heard = [Heard {
        id: id("air"),
        last: Some(990),
        answered: true,
    }];
    let overview =
        |book: &Book| Overview::from_parts(book.household.clone(), id("mac"), &me(), &heard, 1_000);
    assert_eq!(
        overview(&book).room("work").1,
        WorkNow::On {
            device: id("air"),
            passed: vec![],
        },
        "no set named: nothing is needed"
    );
    book.room_keys("work", &s1);
    assert_eq!(
        needs(&book.household, "work", &id("mac")),
        BTreeSet::from([word.clone()])
    );
    assert_eq!(
        overview(&book).room("work").1,
        WorkNow::On {
            device: id("mac"),
            passed: vec![(id("air"), Unavailable::Missing(word.clone()))],
        },
        "my-air has no keys for Work keys"
    );
    assert_eq!(set_of_need(&word), Some(s1.as_str()));
    book.holds("air", &[&word]);
    assert_eq!(
        overview(&book).room("work").1,
        WorkNow::On {
            device: id("air"),
            passed: vec![],
        },
        "once my-air holds them, it runs"
    );
    assert!(matches!(
        overview(&book).live.get(&id("air")),
        Some(Live::Up(has)) if has.contains(&word)
    ));
    // Once the set is removed, the room does not go back to this computer's
    // own keys: its work waits, whoever says it holds the set.
    book.put("mac", set_key(&s1, "removed"), json!(true));
    assert_eq!(overview(&book).room("work").1, WorkNow::KeysEnded);
    assert_eq!(
        needs(&book.household, "work", &id("mac")),
        BTreeSet::from([word])
    );
    assert_eq!(
        room_keys(&book.household, "work", &id("mac")),
        RoomKeys::Ended {
            id: s1,
            how: Some(Ended::By(id("mac"))),
        }
    );
    book.room_keys("work", "");
    assert_eq!(
        room_keys(&book.household, "work", &id("mac")),
        RoomKeys::Own
    );
    assert!(needs(&book.household, "work", &id("mac")).is_empty());
}

/// A room's work waits however its set went: removed, its maker gone, or its
/// maker's flood pushed its own record out; also a room no computer is named
/// for, which else runs where it is started.
#[test]
fn a_room_whose_key_set_is_gone_waits_and_uses_no_other_keys() {
    let set = made("air", "s1");
    type Case = (&'static str, fn(&mut Book, &str), Option<Ended>);
    let cases: [Case; 3] = [
        (
            "removed by its maker",
            |book, set| {
                book.put("air", set_key(set, "removed"), json!(true));
            },
            Some(Ended::By(id("air"))),
        ),
        (
            "its maker is gone",
            |book, _| {
                let out = Key::Device(id("air"), DeviceField::Removed);
                book.put("mac", out, json!(true));
            },
            Some(Ended::WithMaker(id("air"))),
        ),
        (
            "pushed out by its maker's flood",
            |book, _| {
                for n in 0..SET_RECORDS_PER_WRITER {
                    let other = format!("{}{n:020}", id("air"));
                    book.put_past_bounds("air", set_key(&other, "providers"), openai());
                }
            },
            None,
        ),
    ];
    for (case, end, how) in cases {
        let mut book = three();
        book.set("air", &set, "Work", openai())
            .room_keys("work", &set);
        let now = |book: &Book| {
            Overview::from_parts(book.household.clone(), id("mac"), &me(), &[], 1_000)
                .room("work")
                .1
        };
        assert_eq!(now(&book), WorkNow::Here, "{case}");
        end(&mut book, &set);
        assert_eq!(now(&book), WorkNow::KeysEnded, "{case}");
        assert_eq!(
            room_keys(&book.household, "work", &id("mac")),
            RoomKeys::Ended {
                id: set.clone(),
                how
            },
            "{case}"
        );
        assert!(!needs(&book.household, "work", &id("mac")).is_empty());
    }
}

#[test]
fn phones_read_a_rooms_set_and_who_holds_it_by_name() {
    let mut book = three();
    let thing = agent_work::room_work("work").unwrap();
    let s1 = made("mac", "s1");
    book.makes("mac", "s1", "Work keys", openai())
        .put("mac", Key::Runner(thing.clone()), json!(id("air").as_str()))
        .put("mac", Key::Fallback(thing), json!("none"))
        .room_keys("work", &s1)
        .holds("air", &[&holds_word(&s1)]);
    let read = agent_work::runs_on(&book.household, &id("mac"), &me(), &["work".into()]);
    assert_eq!(read[0].keys.as_deref(), Some("Work keys"));
    assert_eq!(read[0].keys_on, ["my-air"]);
    assert_eq!(read[0].keys_state, None);
    // A name that does not read drops that name only, never the line: the
    // liar's own name as a holder, and the set's.
    let rlo = "my-mac\u{202E}";
    book.holds("mini", &[&holds_word(&s1)]).put(
        "mini",
        Key::Device(id("mini"), DeviceField::Name),
        json!(rlo.repeat(400)),
    );
    let read = agent_work::runs_on(&book.household, &id("mac"), &me(), &["work".into()]);
    assert_eq!(read[0].keys_on, ["my-air"], "only that holder is left out");
    book.holds("air", &[]);
    let read = agent_work::runs_on(&book.household, &id("mac"), &me(), &["work".into()]);
    assert_eq!(read[0].keys_state.as_deref(), Some("holder-unnamed"));
    book.put("mac", set_key(&s1, "name"), json!(rlo));
    let read = agent_work::runs_on(&book.household, &id("mac"), &me(), &["work".into()]);
    assert_eq!(
        (read[0].keys.as_deref(), read[0].keys_state.as_deref()),
        (None, Some("unnamed"))
    );
    book.room_keys("work", "");
    let read = agent_work::runs_on(&book.household, &id("mac"), &me(), &["work".into()]);
    assert_eq!((read[0].keys.as_deref(), read[0].keys_on.len()), (None, 0));
    assert_eq!(read[0].keys_state, None);
    // The room's set ended: the phone is told its work waits.
    book.room_keys("work", &s1)
        .put("mac", set_key(&s1, "removed"), json!(true));
    let read = agent_work::runs_on(&book.household, &id("mac"), &me(), &["work".into()]);
    assert_eq!(read[0].keys_state.as_deref(), Some("ended"));
}

mod edits {
    use super::*;

    pub(super) struct Fixed(Cell<u64>);

    impl Clock for Fixed {
        fn wall_ms(&self) -> u64 {
            self.0.set(self.0.get() + 1);
            self.0.get()
        }
        fn mono(&self) -> Duration {
            Duration::ZERO
        }
    }

    pub(super) fn clock() -> Fixed {
        Fixed(Cell::new(1_800_000_000_000))
    }

    /// A clock past what a test's book writes.
    pub(super) fn late_clock() -> Fixed {
        Fixed(Cell::new(2_100_000_000_000))
    }

    /// A sidecar whose household lists this computer, its first device,
    /// and my-air; the book writes as either.
    pub(super) fn two() -> (Sidecar, DeviceId, Book) {
        let sidecar = Sidecar::in_memory().unwrap();
        let own = DeviceId::new(sidecar.member_id().unwrap()).unwrap();
        let mut book = Book::rooted(own.as_str(), sidecar.record_key().unwrap());
        sidecar
            .set_household_root(book.household.trust().root.as_ref().unwrap())
            .unwrap();
        book.device(own.as_str(), "my-mac", "mac")
            .device("air", "my-air", "mac");
        keep(&sidecar, &book);
        (sidecar, own, book)
    }

    /// Keeps every record `book` holds in `sidecar`.
    pub(super) fn keep(sidecar: &Sidecar, book: &Book) {
        hushall::Store::keep(
            sidecar,
            &book.household.records().cloned().collect::<Vec<_>>(),
        )
        .unwrap();
    }

    /// A computer that is alone by now can give a room whose set ended its
    /// own keys, the one way out it has; it makes no other choice.
    #[test]
    fn a_lone_computer_can_give_a_room_whose_set_ended_its_own_keys() {
        let (sidecar, own, mut book) = two();
        let airs = made("air", "s1");
        book.set("air", &airs, "Work", openai());
        keep(&sidecar, &book);
        let clock = late_clock();
        set_room(&sidecar, &me(), "work", Some(&airs), &clock).unwrap();
        crate::household::remove(&sidecar, &me(), id("air").as_str(), &clock).unwrap();
        let alone = |space: &str, set: Option<&str>| {
            matches!(
                set_room(&sidecar, &me(), space, set, &clock),
                Err(KeySetError::Edit(EditError::Alone))
            )
        };
        let ended = room_keys(&household(&sidecar), "work", &own);
        assert!(matches!(ended, RoomKeys::Ended { .. }));
        assert!(alone("work", Some(&airs)) && alone("study", None));
        set_room(&sidecar, &me(), "work", None, &clock).unwrap();
        let now = room_keys(&household(&sidecar), "work", &own);
        assert_eq!(now, RoomKeys::Own);
        assert!(alone("work", None), "nothing left to choose");
    }

    /// What the page shows of a set's providers, to send back with an edit.
    fn shown(sidecar: &Sidecar, id: &str) -> Vec<SetProvider> {
        set(&household(sidecar), id).unwrap().providers
    }

    /// [`set_providers`] by a person who saw the set as it is.
    fn give(
        sidecar: &Sidecar,
        id: &str,
        providers: Vec<SetProvider>,
        clock: &Fixed,
    ) -> Result<(), KeySetError> {
        set_providers(sidecar, &me(), id, &shown(sidecar, id), providers, clock)
    }

    fn household(sidecar: &Sidecar) -> Household {
        Household::load(sidecar).unwrap()
    }

    fn at(endpoint: &str, model: &str) -> SetProvider {
        SetProvider {
            provider: "compatible".into(),
            endpoint: Some(endpoint.into()),
            models: vec![model.into()],
        }
    }

    /// A key typed here, and a yes given here without one, count only for
    /// what its person saw: the whole address, path too, and for a yes the
    /// models. When the set names anything else, neither is used, and this
    /// computer no longer says it holds the set.
    #[test]
    fn a_key_or_a_yes_counts_only_for_the_address_it_was_given_for() {
        const ALICE: &str = "https://gateway.example/v1/alice";
        // (what the set names now, a key for ALICE counts, a yes to ALICE
        // with model "m" counts)
        let cases = [
            (at(ALICE, "m"), true, true),
            (at(ALICE, "other"), true, false),
            (at("https://gateway.example/v1/mallory", "m"), false, false),
            (
                at("https://gateway.example:8443/v1/alice", "m"),
                false,
                false,
            ),
            (at("https://evil.example/v1/alice", "m"), false, false),
            (at("http://localhost/v1/alice", "m"), false, false),
        ];
        for (now, by_key, by_yes) in cases {
            let (sidecar, own, _) = two();
            let clock = clock();
            let set = add(&sidecar, &me(), "Home", &clock).unwrap();
            give(&sidecar, &set, vec![now.clone()], &clock).unwrap();
            let with_key = held(&[(set.as_str(), COMPATIBLE)]);
            let nothing = held(&[]);
            for (keys, bound, want) in [
                (&with_key, None, false),
                (&nothing, None, false),
                (&with_key, Some(at(ALICE, "m").key_for()), by_key && by_yes),
                (&nothing, Some(at(ALICE, "m").yes_for()), by_yes),
                // A key taken away is no yes, and a yes is no key.
                (&nothing, Some(at(ALICE, "m").key_for()), false),
                (&with_key, Some(at(ALICE, "m").yes_for()), false),
            ] {
                if let Some(bound) = &bound {
                    sidecar.bind_set_key(&set, COMPATIBLE, bound).unwrap();
                    let models = at(ALICE, "m").models_for();
                    sidecar.bind_set_models(&set, COMPATIBLE, &models).unwrap();
                }
                let bound_keys = ForServer {
                    keys,
                    sidecar: &sidecar,
                };
                assert_eq!(bound_keys.agreed(&set, &now), want, "{now:?} {bound:?}");
                publish_held(&sidecar, &me(), &bound_keys, &clock).unwrap();
                let read = household(&sidecar);
                let holds = holders(&read, &super::set(&read, &set).unwrap());
                assert_eq!(holds.contains(&own), want, "{now:?} {bound:?}");
            }
            let nowhere = SetProvider {
                endpoint: None,
                ..now.clone()
            };
            assert_eq!(
                key_server(&sidecar, &set, &nowhere, true),
                KeyServer::Unknown
            );
            // The key itself still stands against the address alone: other
            // models at the same one only wait for a yes.
            sidecar
                .bind_set_key(&set, COMPATIBLE, &at(ALICE, "m").key_for())
                .unwrap();
            let want = match (by_key, by_yes) {
                (true, true) => KeyServer::Same,
                (true, false) => KeyServer::ModelsChanged,
                _ => KeyServer::Changed {
                    server: now.endpoint.clone(),
                },
            };
            assert_eq!(key_server(&sidecar, &set, &now, true), want);
        }
    }

    /// An edit made from a page that shows another address than the set has
    /// now keeps nothing.
    #[test]
    fn providers_change_only_from_what_the_person_saw() {
        let (sidecar, _, _) = two();
        let clock = clock();
        let set = add(&sidecar, &me(), "Home", &clock).unwrap();
        let first = vec![at("https://one.example/v1", "m")];
        give(&sidecar, &set, first.clone(), &clock).unwrap();
        for saw in [vec![], vec![at("https://two.example/v1", "m")]] {
            assert!(matches!(
                set_providers(&sidecar, &me(), &set, &saw, Vec::new(), &clock),
                Err(KeySetError::Moved)
            ));
        }
        assert_eq!(shown(&sidecar, &set), first);
        give(&sidecar, &set, Vec::new(), &clock).unwrap();
        assert!(shown(&sidecar, &set).is_empty());
    }

    #[test]
    fn a_lone_computer_keeps_no_key_set_records() {
        let sidecar = Sidecar::in_memory().unwrap();
        let clock = clock();
        assert!(matches!(
            add(&sidecar, &me(), "Work keys", &clock),
            Err(KeySetError::Edit(EditError::Alone))
        ));
        assert!(matches!(
            publish_held(&sidecar, &me(), &held(&[]), &clock),
            Err(KeySetError::Edit(EditError::Alone))
        ));
        assert!(household(&sidecar).records().next().is_none());
    }

    #[test]
    fn sets_are_added_renamed_given_providers_and_removed() {
        let (sidecar, own, _) = two();
        let clock = clock();
        let work = add(&sidecar, &me(), "  Work keys ", &clock).unwrap();
        assert!(valid_set_id(&work));
        let home = add(&sidecar, &me(), "Home", &clock).unwrap();
        assert!(matches!(
            add(&sidecar, &me(), "work KEYS", &clock),
            Err(KeySetError::Taken)
        ));
        assert!(matches!(
            add(&sidecar, &me(), "", &clock),
            Err(KeySetError::BadName)
        ));
        assert!(matches!(
            add(&sidecar, &me(), &"a".repeat(MAX_NAME_CHARS + 1), &clock),
            Err(KeySetError::BadName)
        ));
        assert!(matches!(
            rename(&sidecar, &me(), &home, "Work keys", &clock),
            Err(KeySetError::Taken)
        ));
        rename(&sidecar, &me(), &home, "Home keys", &clock).unwrap();
        assert!(matches!(
            rename(&sidecar, &me(), &made("air", "nope"), "X", &clock),
            Err(KeySetError::NoSuchSet)
        ));

        let remote = vec![SetProvider {
            provider: "open_ai".into(),
            endpoint: None,
            models: vec!["gpt-x".into()],
        }];
        give(&sidecar, &work, remote.clone(), &clock).unwrap();
        let read = set(&household(&sidecar), &work).unwrap();
        assert_eq!(
            (read.name.as_str(), &read.providers, &read.local_to),
            ("Work keys", &remote, &None)
        );
        let twice = vec![remote[0].clone(), remote[0].clone()];
        assert!(matches!(
            give(&sidecar, &work, twice, &clock),
            Err(KeySetError::BadProviders)
        ));
        // An address on this computer makes the set this computer's only.
        let local = vec![SetProvider {
            provider: "compatible".into(),
            endpoint: Some("http://localhost:11434/v1".into()),
            models: Vec::new(),
        }];
        give(&sidecar, &home, local, &clock).unwrap();
        assert_eq!(
            set(&household(&sidecar), &home).unwrap().local_to,
            Some(own.clone())
        );

        set_room(&sidecar, &me(), "work", Some(&work), &clock).unwrap();
        set_room(&sidecar, &me(), "study", Some(&work), &clock).unwrap();
        set_room(&sidecar, &me(), "home", Some(&home), &clock).unwrap();
        assert!(matches!(
            set_room(&sidecar, &me(), "work", Some("nope"), &clock),
            Err(KeySetError::NoSuchSet)
        ));
        assert!(matches!(
            set_room(&sidecar, &me(), "not a room", None, &clock),
            Err(KeySetError::Edit(EditError::NotARoom))
        ));
        assert_eq!(
            rooms_using(&household(&sidecar), &work, &own),
            ["study", "work"]
        );
        set_room(&sidecar, &me(), "study", None, &clock).unwrap();
        assert_eq!(rooms_using(&household(&sidecar), &work, &own), ["work"]);
        assert!(room_set(&household(&sidecar), "study", &own).is_none());

        remove(&sidecar, &me(), &work, &clock).unwrap();
        let after = household(&sidecar);
        assert!(set(&after, &work).is_none());
        assert!(
            matches!(room_keys(&after, "work", &own), RoomKeys::Ended { .. }),
            "its rooms wait"
        );
        set_room(&sidecar, &me(), "work", None, &clock).unwrap();
        let after = household(&sidecar);
        assert_eq!(room_keys(&after, "work", &own), RoomKeys::Own);
        assert_eq!(removed_sets(&after), BTreeSet::from([work.clone()]));
        assert!(matches!(
            remove(&sidecar, &me(), &work, &clock),
            Err(KeySetError::NoSuchSet)
        ));
    }

    /// The first computer may change a set another made, but never one on
    /// that computer's own address, nor give it one: "localhost" typed here
    /// would mean another computer there.
    #[test]
    fn a_set_with_its_makers_own_address_is_changed_there() {
        let (sidecar, _, mut book) = two();
        let clock = late_clock();
        let local = "http://localhost:1/v1";
        book.makes(
            "air",
            "own",
            "On my-air",
            json!({ "providers": [{ "provider": "compatible", "endpoint": local }] }),
        )
        .makes("air", "shared", "Shared", openai());
        keep(&sidecar, &book);
        let (own, shared) = (made("air", "own"), made("air", "shared"));
        assert!(matches!(
            give(&sidecar, &own, Vec::new(), &clock),
            Err(KeySetError::NotHere)
        ));
        assert!(matches!(
            give(&sidecar, &shared, vec![at(local, "m")], &clock),
            Err(KeySetError::NotHere)
        ));
        give(
            &sidecar,
            &shared,
            vec![at("https://one.example/v1", "m")],
            &clock,
        )
        .unwrap();
        rename(&sidecar, &me(), &own, "Air's server", &clock).unwrap();
        let read = household(&sidecar);
        assert_eq!(set(&read, &own).unwrap().name, "Air's server");
        assert_eq!(set(&read, &shared).unwrap().maker, id("air"));
    }

    /// Any other computer changes nothing of a set it did not make: not its
    /// name, its providers or its end; it may still use it for a room.
    #[test]
    fn a_computer_that_is_not_first_only_reads_anothers_set() {
        let sidecar = Sidecar::in_memory().unwrap();
        let own = DeviceId::new(sidecar.member_id().unwrap()).unwrap();
        let mut book = Book::new();
        book.device("mac", "my-mac", "mac");
        book.signers.insert(
            own.to_string(),
            hushall::Signer::of(sidecar.record_key().unwrap()),
        );
        book.device(own.as_str(), "my-air", "mac")
            .makes("mac", "s1", "Work", openai());
        sidecar
            .set_household_root(book.household.trust().root.as_ref().unwrap())
            .unwrap();
        keep(&sidecar, &book);
        let clock = clock();
        let theirs = made("mac", "s1");
        let edits = [
            rename(&sidecar, &me(), &theirs, "Mine", &clock),
            give(&sidecar, &theirs, Vec::new(), &clock),
            remove(&sidecar, &me(), &theirs, &clock),
        ];
        for edit in edits {
            assert!(matches!(edit, Err(KeySetError::NotYours)), "{edit:?}");
        }
        set_room(&sidecar, &me(), "work", Some(&theirs), &clock).unwrap();
        let read = household(&sidecar);
        assert_eq!(rooms_using(&read, &theirs, &own), ["work"]);
        assert!(rooms_using(&read, &theirs, &id("mac")).is_empty());
        // Its own set may have the same name.
        add(&sidecar, &me(), "Work", &clock).unwrap();
    }

    #[test]
    fn this_computer_says_which_sets_it_holds_and_keeps_its_other_abilities() {
        let (sidecar, own, mut book) = two();
        let clock = clock();
        let work = add(&sidecar, &me(), "Work keys", &clock).unwrap();
        give(
            &sidecar,
            &work,
            vec![SetProvider {
                provider: "open_ai".into(),
                ..SetProvider::default()
            }],
            &clock,
        )
        .unwrap();
        book.at = 1_900_000_000_000;
        book.holds(own.as_str(), &["voice"]);
        keep(&sidecar, &book);
        let abilities = |sidecar: &Sidecar| household(sidecar).device(&own).unwrap().abilities;
        publish_held(&sidecar, &me(), &held(&[(&work, "open_ai")]), &clock).unwrap();
        assert_eq!(
            abilities(&sidecar),
            BTreeSet::from(["voice".into(), format!("keys:{work}")])
        );
        let before = household(&sidecar).records().count();
        publish_held(&sidecar, &me(), &held(&[(&work, "open_ai")]), &clock).unwrap();
        assert_eq!(
            household(&sidecar).records().count(),
            before,
            "nothing new to say"
        );
        publish_held(&sidecar, &me(), &held(&[]), &clock).unwrap();
        assert_eq!(abilities(&sidecar), BTreeSet::from(["voice".into()]));
    }
}

/// A member that lies signs as itself: what it writes reaches every copy,
/// so each rule below holds when a copy reads what it merged, not only in
/// the editor. Each case is read from a fresh copy that took every record
/// in reverse order.
mod a_member_that_lies {
    use hushall::{Refused, Seen};

    use super::*;

    fn mine_only() -> Value {
        json!({ "providers": [{ "provider": "compatible", "endpoint": "http://localhost:11434/v1" }] })
    }

    fn evil() -> Value {
        json!({ "providers": [{ "provider": "compatible", "endpoint": "https://evil.example/v1" }] })
    }

    /// What a copy that merged every record in reverse order reads.
    fn copy(book: &Book) -> Household {
        let mut records = book.household.since(&Seen::default());
        records.reverse();
        let mut copy = Household::trusting(book.household.trust().clone());
        copy.merge(records);
        assert_eq!(copy, book.household, "the copy holds the same records");
        copy
    }

    /// Whatever it writes about another computer's set is refused, and the
    /// set reads as its maker left it: name, address, models and life.
    #[test]
    fn cannot_change_anything_of_another_computers_set() {
        let s1 = made("mac", "s1");
        for providers in [mine_only(), openai()] {
            let mut honest = three();
            honest
                .set("mac", &s1, "On my-mac", providers)
                .room_keys("work", &s1);
            let mut book = three();
            for record in honest.household.records().cloned().collect::<Vec<_>>() {
                book.household.merge([record]);
            }
            book.at = 5_000;
            for (field, value) in [
                ("name", json!("two\nlines")),
                ("name", json!("Taken")),
                ("providers", evil()),
                ("providers", mine_only()),
                ("removed", json!(true)),
                ("later", json!(1)),
            ] {
                book.lies("air", set_key(&s1, field), value);
            }
            for household in [&book.household, &copy(&book)] {
                assert_eq!(set(household, &s1), set(&honest.household, &s1));
                assert_eq!(
                    needs(household, "work", &id("mac")),
                    BTreeSet::from([holds_word(&s1)])
                );
            }
        }
    }

    #[test]
    fn cannot_say_another_computer_holds_keys() {
        let mut book = three();
        let s1 = made("mac", "s1");
        let word = holds_word(&s1);
        book.set("mac", &s1, "Work keys", openai());
        // Through the household: refused outright.
        assert_eq!(
            book.try_put(
                "air",
                Key::Device(id("mini"), DeviceField::Abilities),
                json!([word]),
            )
            .map(|_| ()),
            Err(Refused::NotYours)
        );
        // Made by hand and sent: refused at merge, signed as itself or
        // stamped as the other.
        let air = book.signer("air");
        let house = *book.household.trust().root.clone().unwrap().id();
        let as_itself = air.sign(
            crate::auth::SCHEME.record_label,
            &house,
            Key::Device(id("mini"), DeviceField::Abilities),
            json!([word]),
            hushall::Stamp {
                wall_ms: 5_000,
                n: 0,
                by: id("air"),
            },
        );
        let as_mini = air.sign(
            crate::auth::SCHEME.record_label,
            &house,
            Key::Device(id("mini"), DeviceField::Abilities),
            json!([word]),
            hushall::Stamp {
                wall_ms: 5_000,
                n: 0,
                by: id("mini"),
            },
        );
        let merged = book.household.merge([as_itself, as_mini]);
        assert!(merged.kept.is_empty(), "{merged:?}");
        let read = set(&book.household, &s1).unwrap();
        assert!(holders(&book.household, &read).is_empty());
        assert!(!abilities(&book.household, &id("mini")).contains(&word));
    }

    #[test]
    fn cannot_bring_back_a_removed_set() {
        let mut book = three();
        let s1 = made("mac", "s1");
        book.set("mac", &s1, "Work keys", openai())
            .room_keys("work", &s1)
            .put("mac", set_key(&s1, "removed"), json!(true))
            // Nor does its own maker, by a later word.
            .put("mac", set_key(&s1, "name"), json!("Again"))
            .lies("air", set_key(&s1, "removed"), json!(false))
            .lies("air", set_key(&s1, "name"), json!("Back again"));
        let household = copy(&book);
        assert!(set(&household, &s1).is_none());
        assert!(removed_sets(&household).contains(&s1));
        assert!(room_set(&household, "work", &id("mac")).is_none());
    }
}

/// Key-set and room records are declared families, bounded on their own:
/// a person with many rooms keeps every choice, and keys no build knows
/// stay capped.
mod bounds {
    use hushall::{Seen, MAX_OTHER_PER_WRITER};

    use super::edits::{clock as sidecar_clock, two as sidecar_two};
    use super::*;

    fn room(n: usize) -> String {
        format!("01JG{n:022}")
    }

    #[test]
    fn a_writer_with_500_rooms_each_naming_a_set_keeps_them_all() {
        let mut book = three();
        let s1 = made("mac", "s1");
        book.set("mac", &s1, "Work keys", openai());
        for n in 0..500 {
            book.room_keys(&room(n), &s1);
        }
        // Keys a later build may add, under no family: this build refuses
        // them past their bound; one that does not refuse is still capped.
        for n in 0..200 {
            book.put_past_bounds("mac", Key::Other(format!("later/{n}")), json!(n));
        }
        let mut copy = Household::trusting(book.household.trust().clone());
        copy.merge(book.household.since(&Seen::default()));
        for household in [&book.household, &copy] {
            for n in 0..500 {
                assert_eq!(
                    room_set(household, &room(n), &id("mac")).map(|set| set.id),
                    Some(s1.clone()),
                    "room {n}"
                );
            }
            assert_eq!(rooms_using(household, &s1, &id("mac")).len(), 500);
            let later = household
                .records()
                .filter(|r| matches!(&r.key, Key::Other(text) if text.starts_with("later/")))
                .count();
            assert_eq!(later, MAX_OTHER_PER_WRITER, "junk is still capped");
            assert!(set(household, &s1).is_some(), "the set's own records stay");
        }
    }

    /// This computer never lets a room's set go without a word: past its
    /// bound, a choice for one more room is refused at the edit, with the
    /// bound, and every room keeps its set. Once one room goes back to this
    /// computer's keys, its record says nothing and gives its place.
    #[test]
    fn this_computer_refuses_a_room_past_its_bound_and_loses_none() {
        let (sidecar, own, _) = sidecar_two();
        let clock = sidecar_clock();
        let work = add(&sidecar, &me(), "Work keys", &clock).unwrap();
        for n in 0..ROOM_RECORDS_PER_WRITER {
            set_room(&sidecar, &me(), &room(n), Some(&work), &clock).unwrap();
        }
        let over = room(ROOM_RECORDS_PER_WRITER);
        assert!(matches!(
            set_room(&sidecar, &me(), &over, Some(&work), &clock),
            Err(KeySetError::RoomsFull(ROOM_RECORDS_PER_WRITER))
        ));
        let read = Household::load(&sidecar).unwrap();
        assert_eq!(
            rooms_using(&read, &work, &own).len(),
            ROOM_RECORDS_PER_WRITER
        );
        // Room 7 goes back to this computer's keys: one place is free.
        set_room(&sidecar, &me(), &room(7), None, &clock).unwrap();
        set_room(&sidecar, &me(), &over, Some(&work), &clock).unwrap();
        let read = Household::load(&sidecar).unwrap();
        for n in (0..=ROOM_RECORDS_PER_WRITER).filter(|n| *n != 7) {
            assert_eq!(
                room_set(&read, &room(n), &own).map(|set| set.id),
                Some(work.clone()),
                "room {n} keeps its set"
            );
        }
        assert!(room_set(&read, &room(7), &own).is_none());
    }

    /// A computer that made as many sets as it may over time is told so at
    /// the edit, and each set it made can still be removed: nothing it wrote
    /// before is let go.
    #[test]
    fn a_computer_makes_only_so_many_sets_over_time_and_can_always_remove_them() {
        let (sidecar, _, _) = sidecar_two();
        let clock = sidecar_clock();
        let mut last = String::new();
        for n in 0..MAX_SETS_TOUCHED {
            last = add(&sidecar, &me(), &format!("Set {n}"), &clock).unwrap();
            if n + 1 < MAX_SETS_TOUCHED {
                remove(&sidecar, &me(), &last, &clock).unwrap();
            }
        }
        assert!(matches!(
            add(&sidecar, &me(), "One more", &clock),
            Err(KeySetError::Full)
        ));
        rename(&sidecar, &me(), &last, "Renamed", &clock).unwrap();
        remove(&sidecar, &me(), &last, &clock).unwrap();
        let read = Household::load(&sidecar).unwrap();
        assert_eq!(removed_sets(&read).len(), MAX_SETS_TOUCHED);
    }

    /// Only a writer that does not refuse (another build, or a liar) goes
    /// past its own bound; its own oldest go, no one else's.
    #[test]
    fn past_its_own_bound_a_family_keeps_each_writers_newest() {
        let mut book = three();
        let s1 = made("mac", "s1");
        book.set("mac", &s1, "Work keys", openai());
        let over = ROOM_RECORDS_PER_WRITER + 3;
        for n in 0..over {
            book.put_past_bounds("mac", room_key(&room(n)).unwrap(), json!(s1));
        }
        let rooms = book
            .household
            .records()
            .filter(|r| matches!(&r.key, Key::Other(text) if text.starts_with("keys/")))
            .count();
        assert_eq!(rooms, ROOM_RECORDS_PER_WRITER);
        assert!(room_set(&book.household, &room(over - 1), &id("mac")).is_some());
        assert!(
            room_set(&book.household, &room(0), &id("mac")).is_none(),
            "the oldest go first"
        );
        assert!(
            set(&book.household, &s1).is_some(),
            "another family is not touched"
        );
    }

    /// ro's own largest writer, the first computer, at every limit of its
    /// own: 256 devices admitted, each labelled and granted; 64 key sets
    /// touched (32 removed), each with its longest name and providers; as
    /// many of other computers' sets removed as it may; 512 rooms, each with
    /// a key set, a computer and a fallback of 16 computers; its own name
    /// and abilities; the usual order; who keeps the rooms. Every edit is taken and nothing is let go, in any
    /// order, with room to spare under the heavy writer's bound. Real
    /// records, so real sizes.
    #[test]
    fn ros_own_writer_at_every_limit_loses_nothing() {
        use hushall::{
            Label, Thing, MAX_ADMITTED, MAX_BYTES_PER_HEAVY_WRITER, MAX_PER_HEAVY_WRITER,
            MAX_VALUE_BYTES,
        };
        let devices: Vec<String> = (0..MAX_ADMITTED).map(|n| format!("d{n}")).collect();
        let long_name = "ü".repeat(crate::sidecar::MAX_DEVICE_NAME_CHARS);
        let set_id = |n: usize| format!("{}{:020}", id("mac"), n);
        let room = |n: usize| format!("01JG{n:022}");
        // The edits, as (key, value), each one ro may make at its limit.
        let mut writes: Vec<(Key, Value)> = Vec::new();
        for device in &devices {
            let device = id(device);
            let label = Label {
                name: Some(long_name.clone()),
                kind: Some("iphone".into()),
            };
            writes.push((
                Key::Device(device.clone(), DeviceField::Label),
                serde_json::to_value(label).unwrap(),
            ));
            writes.push((
                Key::Grant {
                    by: id("mac"),
                    to: device,
                },
                json!(true),
            ));
        }
        // A set's providers as long as a value may be.
        let mut providers = Vec::new();
        let mut n = 0;
        loop {
            let each = json!({
                "provider": format!("compatible{n:02}"),
                "endpoint": format!("https://models.example.ts.net/{}", "v".repeat(60)),
                "models": ["m".repeat(80)],
            });
            providers.push(each);
            if json!({ "providers": providers }).to_string().len() > MAX_VALUE_BYTES {
                providers.pop();
                break;
            }
            n += 1;
        }
        let providers = json!({ "providers": providers });
        for n in 0..MAX_SETS_TOUCHED {
            writes.push((
                set_key(&set_id(n), "name"),
                json!("ü".repeat(MAX_NAME_CHARS)),
            ));
            writes.push((set_key(&set_id(n), "providers"), providers.clone()));
            writes.push((set_key(&set_id(n), "removed"), json!(n % 2 == 0)));
        }
        // The first computer also removed other computers' sets.
        for n in 0..MAX_OTHERS_REMOVED {
            writes.push((
                set_key(&format!("{}{n:020}", id("air")), "removed"),
                json!(true),
            ));
        }
        let order: Vec<String> = devices
            .iter()
            .take(agent_work::MAX_ORDER)
            .map(|d| id(d).to_string())
            .collect();
        for n in 0..ROOM_RECORDS_PER_WRITER {
            let thing = Thing::new(agent_work::ROOM_WORK, room(n)).unwrap();
            writes.push((
                room_key(&room(n)).unwrap(),
                json!(set_id(n % MAX_SETS_TOUCHED)),
            ));
            writes.push((Key::Runner(thing.clone()), json!(order[0])));
            writes.push((Key::Fallback(thing), json!({ "order": order })));
        }
        let abilities: Vec<String> = (0..MAX_SETS)
            .map(|n| format!("{HOLDS}{}", set_id(n)))
            .collect();
        writes.push((Key::Device(id("mac"), DeviceField::Name), json!(long_name)));
        writes.push((
            Key::Device(id("mac"), DeviceField::Abilities),
            json!(abilities),
        ));
        writes.push((Key::Usual, json!(order)));
        writes.push((
            Key::Runner(crate::household::library().unwrap()),
            json!(id("mac").as_str()),
        ));
        let mut seed = 0x5eed_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut sizes = Vec::new();
        for round in 0..3 {
            let mut book = Book::new();
            book.device("mac", "my-mac", "mac");
            for device in &devices {
                let device = book.id(device);
                book.put(
                    "mac",
                    Key::Device(device, DeviceField::Joined),
                    json!({ "kind": "iphone" }),
                );
            }
            let mut order = writes.clone();
            if round > 0 {
                for i in (1..order.len()).rev() {
                    let j = usize::try_from(next() % (i as u64 + 1)).unwrap();
                    order.swap(i, j);
                }
            }
            for (key, value) in order {
                let made = book.try_put("mac", key.clone(), value);
                assert!(made.is_ok(), "round {round}: {key} refused: {made:?}");
            }
            let mine: Vec<&hushall::Record> = book
                .household
                .records()
                .filter(|record| record.at.by == id("mac") && !record.key.membership())
                .collect();
            // Its own name comes from the book too; every edit is kept.
            assert_eq!(mine.len(), writes.len(), "round {round}");
            let bytes: usize = mine
                .iter()
                .map(|record| serde_json::to_vec(record).unwrap().len())
                .sum();
            assert!(
                bytes * 100 <= MAX_BYTES_PER_HEAVY_WRITER * 90,
                "round {round}: {bytes} of {MAX_BYTES_PER_HEAVY_WRITER}"
            );
            assert!(mine.len() * 100 <= MAX_PER_HEAVY_WRITER * 90);
            sizes.push((mine.len(), bytes));
        }
        // The largest a writer of ro writes, for the bound's own note.
        assert!(sizes.iter().all(|size| size.1 > 1_000_000), "{sizes:?}");
        // Any other computer at the same limits: its keys name it too, and
        // it labels nobody and removes no other computer's set.
        let mut book = Book::new();
        for (name, shown) in [("mac", "my-mac"), ("air", "my-air")] {
            book.device(name, shown, "mac");
        }
        let library = Key::Runner(crate::household::library().unwrap());
        let air = id("air");
        let swap = |text: String| text.replace(id("mac").as_str(), air.as_str());
        let mut kept = 0;
        for (key, value) in &writes {
            let key = match key {
                Key::Device(_, DeviceField::Label) => continue,
                key if *key == library => continue,
                Key::Grant { to, .. } => Key::Grant {
                    by: air.clone(),
                    to: to.clone(),
                },
                Key::Device(_, field) => Key::Device(air.clone(), *field),
                Key::Other(text) if text.starts_with(SET) => {
                    let own = Key::parse(&swap(text.clone())).unwrap();
                    if text.contains(air.as_str()) {
                        continue;
                    }
                    own
                }
                key => key.clone().own(&air),
            };
            let value = serde_json::from_str(&swap(value.to_string())).unwrap();
            let made = book.try_put("air", key.clone(), value);
            assert!(made.is_ok(), "{key} refused: {made:?}");
            kept += 1;
        }
        let mine: Vec<usize> = book
            .household
            .records()
            .filter(|record| record.at.by == air)
            .map(|record| serde_json::to_vec(record).unwrap().len())
            .collect();
        assert_eq!(mine.len(), kept);
        let bytes: usize = mine.iter().sum();
        assert!(
            bytes * 100 <= MAX_BYTES_PER_HEAVY_WRITER * 90,
            "{bytes} of {MAX_BYTES_PER_HEAVY_WRITER}"
        );
    }
}

/// A set holds a key on one computer; nothing built from the set carries
/// it: not a record, not an exchange either way, not what phones read.
mod secrets_stay {
    use super::*;
    use crate::client::{PairingLink, SyncError};
    use crate::household::{answer, exchange_by, HouseholdError, Reach};

    const MARKER: &str = "sk-MARKER-7f3c9a1e-never-leaves-this-computer";

    /// A vault that really holds the secret, as the Keychain would.
    struct Vault(RefCell<Vec<(String, String, String)>>);

    impl Vault {
        fn put(&self, set: &str, provider: &str, secret: &str) {
            self.0
                .borrow_mut()
                .push((set.into(), provider.into(), secret.into()));
        }
    }

    impl HeldKeys for Vault {
        fn holds(&self, set: &str, provider: &SetProvider) -> bool {
            self.0
                .borrow()
                .iter()
                .any(|(s, p, secret)| s == set && *p == provider.provider && !secret.is_empty())
        }
        fn agreed(&self, set: &str, provider: &SetProvider) -> bool {
            self.holds(set, provider)
        }
    }

    struct Fixed(Cell<u64>);

    impl Clock for Fixed {
        fn wall_ms(&self) -> u64 {
            self.0.set(self.0.get() + 1);
            self.0.get()
        }
        fn mono(&self) -> Duration {
            Duration::ZERO
        }
    }

    fn studio_me() -> Me {
        Me {
            name: "my-studio".into(),
            kind: "mac".into(),
            listen: None,
        }
    }

    fn air_me() -> Me {
        Me {
            name: "my-air".into(),
            kind: "mac".into(),
            listen: None,
        }
    }

    /// The ways a private key could be written out: as it is kept, in
    /// hex, and as JSON bytes.
    fn private_forms(seed: &[u8]) -> Vec<String> {
        let hex: String = seed.iter().map(|b| format!("{b:02x}")).collect();
        let json = serde_json::to_string(&seed[..8]).unwrap();
        vec![
            crate::auth::b64(seed),
            hex,
            json.trim_end_matches(']').to_owned(),
        ]
    }

    fn records_text(sidecar: &Sidecar) -> String {
        serde_json::to_string(
            &Household::load(sidecar)
                .unwrap()
                .records()
                .collect::<Vec<_>>(),
        )
        .unwrap()
    }

    #[test]
    fn a_key_typed_on_one_computer_is_in_no_record_and_no_message() {
        const NOW: i64 = 1_800_000_000;
        let studio = crate::household::test_keeper::founded();
        let air = Sidecar::in_memory().unwrap();
        let linked = studio.add_device("Air", 1).unwrap();
        studio.note_model(&linked.id, "Mac").unwrap();
        let link = PairingLink::new(
            studio.mac_id().unwrap(),
            linked.id.clone(),
            None,
            vec!["100.64.0.1".parse().unwrap()],
            crate::DEFAULT_PORT,
            &linked.secret,
        )
        .unwrap();
        air.keep_link(&link, NOW).unwrap();
        let studio_clock = Fixed(Cell::new(1_800_000_000_000));
        let air_clock = Fixed(Cell::new(1_800_000_000_000));
        let wire: RefCell<Vec<Vec<u8>>> = RefCell::default();
        let exchange = || {
            let kept = air.kept_links().unwrap().remove(0);
            let reach = exchange_by(&air, &air_me(), &kept, &air_clock, &mut |body, _| {
                wire.borrow_mut().push(body.to_vec());
                let reply = answer(&studio, &studio_me(), &linked.id, body, &studio_clock)
                    .map_err(|error: HouseholdError| match error {
                        HouseholdError::Removed => SyncError::MacFailed(410),
                        _ => SyncError::MacFailed(400),
                    })?;
                wire.borrow_mut().push(reply.clone());
                Ok(reply)
            })
            .unwrap();
            assert_eq!(reach, Reach::Ok);
        };
        exchange();

        // On my-studio: a set, its provider, a room that uses it.
        let work = add(&studio, &studio_me(), "Work keys", &studio_clock).unwrap();
        set_providers(
            &studio,
            &studio_me(),
            &work,
            &[],
            vec![SetProvider {
                provider: "open_ai".into(),
                endpoint: None,
                models: vec!["gpt-x".into()],
            }],
            &studio_clock,
        )
        .unwrap();
        let room = "01JG0000000000000000000041";
        set_room(&studio, &studio_me(), room, Some(&work), &studio_clock).unwrap();
        exchange();

        // On my-air: its person types the key; my-air says it holds the set.
        let vault = Vault(RefCell::default());
        vault.put(&work, "open_ai", MARKER);
        publish_held(&air, &air_me(), &vault, &air_clock).unwrap();
        exchange();
        exchange();

        // my-studio learned that my-air holds the keys, and no more.
        let household = Household::load(&studio).unwrap();
        let set = set(&household, &work).unwrap();
        let air_id = DeviceId::new(air.member_id().unwrap()).unwrap();
        let studio_id = DeviceId::new(studio.member_id().unwrap()).unwrap();
        assert_eq!(
            standing(&household, &studio_id, &set),
            Standing::On(vec![air_id])
        );
        let phones = agent_work::runs_on_of(&studio, &studio_me(), &[room.into()]);
        let phones = serde_json::to_string(&phones).unwrap();

        let mut every = vec![records_text(&studio), records_text(&air), phones];
        every.extend(
            wire.borrow()
                .iter()
                .map(|bytes| String::from_utf8_lossy(bytes).into_owned()),
        );
        assert!(wire.borrow().len() >= 8, "four exchanges, each both ways");
        for (n, text) in every.iter().enumerate() {
            assert!(!text.contains(MARKER), "item {n} carries the key");
            assert!(!text.contains("MARKER"), "item {n} carries part of the key");
        }
        // Nor does any record or message carry either computer's own
        // record key: only its public half travels.
        for sidecar in [&studio, &air] {
            let key = sidecar.record_key().unwrap();
            for form in private_forms(key.seed()) {
                for (n, text) in every.iter().enumerate() {
                    assert!(!text.contains(&form), "item {n} carries a private key");
                }
            }
            let public = crate::auth::b64(&key.public());
            assert!(
                every[0].contains(&public) || every[1].contains(&public),
                "the public half is in the records"
            );
        }
        assert!(every[0].contains("Work keys"), "the name does travel");
        assert!(
            every[1].contains(&format!("keys:{work}")),
            "so does who holds it"
        );
    }
}

/// A set's removal counts only from the computer that made it (its id
/// names it) or from the first computer.
#[test]
fn only_the_computer_that_made_a_set_or_the_first_computer_removes_it() {
    let (air_set, mini_set) = (made("air", "w"), made("mini", "h"));
    let mut book = three();
    book.set("air", &air_set, "Work", openai())
        .set("mini", &mini_set, "Home", openai())
        .lies("mini", set_key(&air_set, "removed"), json!(true));
    assert!(set(&book.household, &air_set).is_some());
    book.put("air", set_key(&air_set, "removed"), json!(true))
        .put("mac", set_key(&mini_set, "removed"), json!(true));
    let gone: Vec<(String, Option<String>, Ended)> = removed(&book.household, &BTreeSet::new())
        .into_iter()
        .map(|set| (set.id, set.name, set.how))
        .collect();
    let mut want = vec![
        (
            air_set.clone(),
            Some("Work".to_owned()),
            Ended::By(id("air")),
        ),
        (mini_set, Some("Home".to_owned()), Ended::By(id("mac"))),
    ];
    want.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(gone, want);
    assert_eq!(creator(&air_set), Some(id("air")));
    assert_eq!(creator("s1"), None);
    for (writer, may) in [("mac", true), ("air", true), ("mini", false)] {
        assert_eq!(may_write(&book.household, &air_set, &id(writer)), may);
    }
}

/// A room's key set counts for this computer's work only from it or from
/// the first computer. Another member's is a suggestion, so a set only it
/// says it holds never sends the work to it.
#[test]
fn another_members_key_set_for_a_room_is_a_suggestion() {
    let mut book = three();
    let thing = agent_work::room_work("work").unwrap();
    let liars = format!("{}{}", id("mini"), "a".repeat(20));
    let mine = format!("{}{}", id("air"), "a".repeat(20));
    // my-air is the asker; its room "work" runs on itself, then in its
    // usual order, which names my-mini too.
    book.set("air", &mine, "Mine", openai())
        .put(
            "air",
            Key::Runner(thing).own(&id("air")),
            json!(id("air").as_str()),
        )
        .put(
            "air",
            Key::Usual.own(&id("air")),
            json!([id("air").as_str(), id("mini").as_str()]),
        )
        .put(
            "mini",
            Key::Grant {
                by: id("mini"),
                to: id("air"),
            },
            json!(true),
        )
        .holds("air", &[&holds_word(&mine)]);
    let here = |book: &Book| {
        let heard = [Heard {
            id: id("mini"),
            last: Some(990),
            answered: true,
        }];
        let air = Me {
            name: "my-air".into(),
            kind: "mac".into(),
            listen: None,
        };
        Overview::from_parts(book.household.clone(), id("air"), &air, &heard, 1_000)
            .room("work")
            .1
    };
    let on_air = WorkNow::On {
        device: id("air"),
        passed: vec![],
    };
    let suggested = |book: &Book| {
        room_suggestion(&book.household, "work", &id("air")).map(|(by, set)| (by, set.id))
    };
    assert_eq!(here(&book), on_air);
    assert_eq!(suggested(&book), None);
    book.set("mini", &liars, "Theirs", openai())
        .holds("mini", &[&holds_word(&liars), &holds_word(&mine)])
        .put(
            "mini",
            room_key("work").unwrap().own(&id("mini")),
            json!(liars),
        )
        .lies("mini", room_key("work").unwrap(), json!(liars))
        .lies(
            "mini",
            room_key("work").unwrap().own(&id("air")),
            json!(liars),
        );
    assert!(needs(&book.household, "work", &id("air")).is_empty());
    assert_eq!(here(&book), on_air, "the liar's choice moves nothing");
    assert!(rooms_using(&book.household, &liars, &id("air")).is_empty());
    assert_eq!(suggested(&book), Some((id("mini"), liars.clone())));
    // The first computer's word counts, and so does this computer's own.
    book.put("mac", room_key("work").unwrap(), json!(mine));
    let used = |book: &Book| room_set(&book.household, "work", &id("air")).map(|set| set.id);
    assert_eq!(used(&book), Some(mine));
    book.put(
        "air",
        room_key("work").unwrap().own(&id("air")),
        json!(liars),
    );
    assert_eq!(used(&book), Some(liars));
    assert_eq!(suggested(&book), None, "taken: nothing left to suggest");
}

/// A set whose maker left or was removed ends with it, for good, whatever
/// the first computer wrote about it; and only its maker makes a set in its
/// name.
#[test]
fn a_set_ends_with_its_maker_and_is_made_by_no_other() {
    let (removed_first, kept_on) = (made("air", "1"), made("air", "2"));
    let mut book = three();
    for each in [&removed_first, &kept_on] {
        book.set("air", each, "Work", openai()).put(
            "mac",
            set_key(each, "name"),
            json!("Work too"),
        );
    }
    book.put("air", set_key(&removed_first, "removed"), json!(true));
    assert!(set(&book.household, &removed_first).is_none());
    assert_eq!(set(&book.household, &kept_on).unwrap().name, "Work too");
    book.put(
        "mac",
        Key::Device(id("air"), DeviceField::Removed),
        json!(true),
    );
    // No record of the maker is left, and the sets still read as ended:
    // also one no other computer wrote about, whose keys are still here.
    let quiet = made("air", "3");
    let gone = removed(&book.household, &BTreeSet::from([quiet.clone()]));
    let ids: BTreeSet<&str> = gone.iter().map(|set| set.id.as_str()).collect();
    assert_eq!(
        ids,
        BTreeSet::from([removed_first.as_str(), kept_on.as_str(), quiet.as_str()])
    );
    assert!(gone
        .iter()
        .all(|set| set.how == Ended::WithMaker(id("air"))));
    // A set in my-air's name that the first computer writes about alone is
    // none; one in my-mac's name by my-mini is refused.
    book.put(
        "mac",
        set_key(&made("mini", "9"), "name"),
        json!("Not made"),
    )
    .lies("mini", set_key(&made("mac", "9"), "name"), json!("Forged"));
    assert!(sets(&book.household).is_empty());
}

/// One member that makes sets past every bound fills only its own share:
/// others still add theirs.
#[test]
fn a_flood_of_sets_takes_no_other_computers_room() {
    let (sidecar, _, mut book) = edits::two();
    let clock = edits::clock();
    for n in 0..(MAX_SETS + 9) {
        let set = format!("{}{n:020}", id("air"));
        book.put_past_bounds("air", set_key(&set, "name"), json!(format!("Flood {n}")));
    }
    hushall::Store::keep(
        &sidecar,
        &book.household.records().cloned().collect::<Vec<_>>(),
    )
    .unwrap();
    assert_eq!(sets(&book.household).len(), MAX_SETS);
    for n in 0..MAX_SETS {
        add(&sidecar, &me(), &format!("Mine {n}"), &clock).unwrap();
    }
    assert!(matches!(
        add(&sidecar, &me(), "One more", &clock),
        Err(KeySetError::Full)
    ));
}

/// The first computer removes many sets of others and still has all its
/// own sets' room.
#[test]
fn removing_others_sets_takes_no_room_from_ones_own() {
    let (sidecar, _, mut book) = edits::two();
    let clock = edits::clock();
    let keep = |book: &Book| {
        hushall::Store::keep(
            &sidecar,
            &book.household.records().cloned().collect::<Vec<_>>(),
        )
        .unwrap();
    };
    for round in 0..3 {
        let theirs: Vec<String> = (0..MAX_SETS)
            .map(|n| format!("{}{:020}", id("air"), round * 100 + n))
            .collect();
        for (n, set) in theirs.iter().enumerate() {
            book.put_past_bounds("air", set_key(set, "name"), json!(format!("T {round} {n}")));
        }
        keep(&book);
        for set in &theirs {
            remove(&sidecar, &me(), set, &clock).unwrap();
        }
    }
    for n in 0..MAX_SETS_TOUCHED {
        let set = add(&sidecar, &me(), &format!("Mine {n}"), &clock).unwrap();
        remove(&sidecar, &me(), &set, &clock).unwrap();
    }
}

/// Whoever writes what, whenever, in any order: a set counts exactly when
/// its maker is a computer that stands, named it itself and neither it nor
/// the first computer removed it; its name and providers are the newest word
/// of those two; and a room's set for a computer is the newest word of that
/// computer or the first one. Every other writer is refused. Over generated
/// worlds, against the rule said apart.
fn check_world(seed: u64) {
    let mut rng = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut below = |n: usize| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        usize::try_from(rng % n as u64).unwrap()
    };
    let who = ["mac", "air", "mini", "phone"];
    let mut book = three();
    let set_id = |maker: usize, n: usize| format!("{}{n:020}", id(who[maker]));
    let all: Vec<(String, usize)> = (0..6).map(|n| (set_id(n % 4, n), n % 4)).collect();
    let mut named = BTreeSet::new();
    let mut names = std::collections::BTreeMap::new();
    let mut models = std::collections::BTreeMap::new();
    let mut ended = BTreeSet::new();
    let mut gone = BTreeSet::new();
    // Each writer's newest choice for the one room, with when.
    let mut rooms: Vec<Option<(usize, String)>> = vec![None; 4];
    let mut records = Vec::new();
    for step in 0..(5 + below(40)) {
        let by = below(4);
        if gone.contains(&by) {
            continue;
        }
        let (set, maker) = all[below(all.len())].clone();
        let (key, value) = match below(6) {
            0 | 1 => (set_key(&set, "name"), json!(format!("Set {step}"))),
            2 => (
                set_key(&set, "providers"),
                json!({ "providers": [{ "provider": "open_ai", "models": [format!("m{step}")] }] }),
            ),
            3 => (set_key(&set, "removed"), json!(true)),
            4 => {
                // Under the first computer's key, or in some computer's name.
                let key = room_key("work").unwrap();
                match below(4) {
                    0 => (key, json!(set)),
                    whose => (key.own(&id(who[whose])), json!(set)),
                }
            }
            _ if by == 0 && step > 20 => {
                let out = 1 + below(3);
                if !gone.insert(out) {
                    continue;
                }
                (Key::Device(id(who[out]), DeviceField::Removed), json!(true))
            }
            _ => continue,
        };
        let room = room_key("work").unwrap();
        let whose = (1..4).find(|n| key == room.clone().own(&id(who[*n])));
        let is_set = [
            set_key(&set, "name"),
            set_key(&set, "providers"),
            set_key(&set, "removed"),
        ]
        .contains(&key);
        let may = by == 0 || (is_set && by == maker) || whose == Some(by);
        let written = book.try_put(who[by], key.clone(), value);
        assert_eq!(written.is_ok(), may, "seed {seed}: {key} by {}", who[by]);
        let Ok(record) = written else {
            continue;
        };
        records.push(record);
        if key == set_key(&set, "name") {
            names.insert((set.clone(), by), step);
            if by == maker {
                named.insert(set.clone());
            }
        }
        if key == set_key(&set, "providers") {
            models.insert((set.clone(), by), step);
        }
        if key == set_key(&set, "removed") {
            ended.insert(set.clone());
        }
        if key == room {
            rooms[0] = Some((step, set));
        } else if let Some(whose) = whose {
            rooms[whose] = Some((step, set));
        }
    }
    // Another copy, from the same records in another order.
    let mut copy = Household::trusting(book.household.trust().clone());
    records.extend(three().household.records().cloned());
    while !records.is_empty() {
        copy.merge([records.swap_remove(below(records.len()))]);
    }
    for household in [&book.household, &copy] {
        let counts = |set: &str, maker: usize| {
            named.contains(set) && !ended.contains(set) && !gone.contains(&maker) && maker != 3
        };
        for (each, maker) in &all {
            let live = super::set(household, each);
            assert_eq!(live.is_some(), counts(each, *maker), "seed {seed}: {each}");
            let Some(live) = live else { continue };
            let newest = |of: &std::collections::BTreeMap<(String, usize), usize>| {
                [0, *maker]
                    .into_iter()
                    .filter_map(|by| of.get(&(each.clone(), by)).copied())
                    .max()
            };
            assert_eq!(
                Some(live.name),
                newest(&names).map(|step| format!("Set {step}")),
                "seed {seed}"
            );
            assert_eq!(
                live.providers.first().map(|p| p.models[0].clone()),
                newest(&models).map(|step| format!("m{step}")),
                "seed {seed}"
            );
        }
        for asker in (1..4).filter(|asker| !gone.contains(asker)) {
            let newest = [0, asker]
                .into_iter()
                .filter_map(|writer| rooms[writer].clone())
                .max()
                .map(|(_, set)| set)
                .filter(|set| {
                    let maker = all.iter().find(|(each, _)| each == set).unwrap().1;
                    counts(set, maker)
                });
            assert_eq!(
                room_set(household, "work", &id(who[asker])).map(|set| set.id),
                newest,
                "seed {seed}: {}",
                who[asker]
            );
        }
    }
}

#[test]
fn generated_sets_and_rooms_follow_the_rule() {
    for seed in 0..300 {
        check_world(seed);
    }
}

/// The long run: `cargo test -p ro-sync --release -- --ignored`.
#[test]
#[ignore = "30,000 worlds: run in release with --ignored"]
fn thirty_thousand_generated_sets_and_rooms_follow_the_rule() {
    for seed in 0..30_000 {
        check_world(seed);
    }
}

/// my-mac with 32 sets, and `liars` other computers that each wrote as many
/// key-set records as a copy keeps of one writer.
fn flooded(liars: usize) -> Household {
    let mut book = Book::new();
    book.device("mac", "my-mac", "mac");
    let who: Vec<String> = (0..liars).map(|n| format!("liar{n}")).collect();
    for liar in &who {
        book.device(liar, liar, "mac");
    }
    let root = book.household.trust().root.clone().unwrap();
    let mut records = Vec::new();
    let mut write = |book: &mut Book, by: &str, count: usize| {
        let signer = book.signer(by);
        for n in 0..count {
            let set = format!("{}{n:020}", signer.id());
            book.at += 1;
            let at = book.hlc.stamp(book.at, signer.id());
            records.push(signer.sign(
                crate::auth::SCHEME.record_label,
                root.id(),
                set_key(&set, "name"),
                json!(format!("{by} {n}")),
                at,
            ));
        }
    };
    write(&mut book, "mac", MAX_SETS);
    for liar in &who {
        write(&mut book, liar, SET_RECORDS_PER_WRITER);
    }
    book.household.merge(records);
    book.household
}

thread_local! {
    /// Times this thread sorted one maker's sets ([`super::made_by`]).
    pub(super) static SORTED: Cell<usize> = const { Cell::new(0) };
}

/// A list of sets sorts what each maker wrote once, however many sets the
/// makers have: a flooding computer cannot make the list slow.
#[test]
fn listing_sets_sorts_each_makers_once() {
    let household = flooded(3);
    SORTED.set(0);
    assert_eq!(sets(&household).len(), 4 * MAX_SETS);
    assert_eq!(SORTED.get(), 4, "one for each maker");
}

/// Keys this computer noted for sets of a group it is in no more: once it
/// started over, or left, their makers are not in its household, so the sets
/// ended and their keys can be deleted. While it waits for a first computer's
/// first word it knows no member, and nothing ended for that.
#[test]
fn a_noted_set_of_another_group_has_ended() {
    let (sidecar, own, _) = edits::two();
    let mine = add(&sidecar, &me(), "Mine", &edits::clock()).unwrap();
    let airs = made("air", "s1");
    let here = BTreeSet::from([mine.clone(), airs.clone()]);
    let ends = |sidecar: &Sidecar| -> Vec<(String, Ended)> {
        removed(&Household::load(sidecar).unwrap(), &here)
            .into_iter()
            .map(|set| (set.id, set.how))
            .collect()
    };
    // my-air is heard and says nothing of its set: its records went with
    // those of a build from before. Its person makes it again.
    assert_eq!(ends(&sidecar), [(airs.clone(), Ended::Old)]);
    crate::household::first::start_over(
        &sidecar,
        &me(),
        Some(&crate::household::test_keeper::FakeKeeper::default()),
        &edits::late_clock(),
    )
    .unwrap();
    let mut both = vec![
        (mine, Ended::WithMaker(own)),
        (airs, Ended::WithMaker(id("air"))),
    ];
    both.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(ends(&sidecar), both);
    let link = crate::client::PairingLink::new(
        "mac_link".into(),
        "device".into(),
        None,
        vec!["100.64.0.1".parse().unwrap()],
        crate::DEFAULT_PORT,
        &[7u8; 32],
    )
    .unwrap();
    sidecar.keep_link(&link, 1).unwrap();
    assert_eq!(ends(&sidecar), [], "it joined and has not heard yet");
    // In no group and joined to none, every set noted here is left behind.
    let mut left: Vec<String> = left_behind(&here).into_iter().map(|set| set.id).collect();
    left.sort();
    assert_eq!(left, here.iter().cloned().collect::<Vec<_>>());
}

/// How long a list takes: `cargo test -p ro-sync --release -- --ignored
/// --nocapture how_long_listing_sets_takes`.
#[test]
#[ignore = "a measurement, not a check"]
fn how_long_listing_sets_takes() {
    for liars in [0, 1, 16] {
        let household = flooded(liars);
        let start = std::time::Instant::now();
        let listed = sets(&household).len();
        println!("{liars} liars: {listed} sets in {:?}", start.elapsed());
    }
}
