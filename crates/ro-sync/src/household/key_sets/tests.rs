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
    }
}

impl Book {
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
        ("http://user@localhost/v1", true),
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
    book.set("air", "s2", "Work keys", openai())
        .set("mac", "s1", "home keys", json!({ "providers": [] }))
        .set("mac", "s3", "Gone", openai())
        .put("air", set_key("s3", "removed"), json!(true))
        // A name no person could read, and a set with no name, are not read.
        .put("mac", set_key("s4", "name"), json!("two\nlines"))
        .put("mac", set_key("s5", "providers"), openai())
        // A malformed provider and one named twice are left out.
        .set(
            "mac",
            "s6",
            "Mixed",
            json!({ "providers": [
                { "provider": "open_ai" },
                { "provider": "open_ai", "models": ["other"] },
                { "provider": "Bad Word" },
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
            ("s1".into(), "home keys".into(), 0),
            ("s6".into(), "Mixed".into(), 2),
            ("s2".into(), "Work keys".into(), 1),
        ]
    );
    assert_eq!(removed_sets(&book.household), BTreeSet::from(["s3".into()]));
    assert_eq!(
        set(&book.household, "s2").unwrap().providers[0],
        SetProvider {
            provider: "open_ai".into(),
            endpoint: None,
            models: vec!["gpt-x".into()],
        }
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
                b.holds("mac", &["keys:s1"]);
            },
            Standing::Here,
            vec!["mac"],
        ),
        (
            "another computer only",
            |b| {
                b.holds("air", &["keys:s1", "other"]);
            },
            Standing::On(vec![id("air")]),
            vec!["air"],
        ),
        (
            "two others",
            |b| {
                b.holds("air", &["keys:s1"]).holds("mini", &["keys:s1"]);
            },
            Standing::On(vec![id("air"), id("mini")]),
            vec!["air", "mini"],
        ),
        (
            "a phone's word does not count",
            |b| {
                b.holds("phone", &["keys:s1"]);
            },
            Standing::Nobody,
            vec![],
        ),
        (
            "a removed computer does not count",
            |b| {
                b.holds("air", &["keys:s1"]).put(
                    "mac",
                    Key::Device(id("air"), DeviceField::Removed),
                    json!(true),
                );
            },
            Standing::Nobody,
            vec![],
        ),
        (
            "a set on my-air only counts my-air alone",
            |b| {
                b.set("air", "s1", "Work keys", json!({
                    "providers": [{ "provider": "compatible", "endpoint": "http://localhost:11434/v1" }],
                    "local": id("air").as_str()
                }))
                .holds("mac", &["keys:s1"])
                .holds("air", &["keys:s1"]);
            },
            Standing::On(vec![id("air")]),
            vec!["air"],
        ),
    ];
    for (case, setup, want, holding) in cases {
        let mut book = three();
        book.set("mac", "s1", "Work keys", openai());
        setup(&mut book);
        let set = set(&book.household, "s1").unwrap();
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
    book.set("mac", "s1", "Work keys", openai())
        .set("mac", "s2", "Gone", openai())
        .put("mac", set_key("s2", "removed"), json!(true))
        .set(
            "air",
            "s3",
            "Air's own",
            json!({ "providers": [{ "provider": "compatible", "endpoint": "http://127.0.0.1:1234/v1" }], "local": id("air").as_str() }),
        )
        .holds("mac", &["keys:s1", "keys:s2", "keys:s3", "keys:nope", "voice"]);
    assert_eq!(
        abilities(&book.household, &id("mac")),
        BTreeSet::from(["keys:s1".into(), "voice".into()])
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
    fn holds(&self, set: &str, provider: &str) -> bool {
        self.0.iter().any(|(s, p)| s == set && p == provider)
    }
}

#[test]
fn this_computer_holds_a_set_when_each_provider_has_its_key_here() {
    let mut book = three();
    book.set(
        "mac",
        "both",
        "Both",
        json!({ "providers": [{ "provider": "open_ai" }, { "provider": "anthropic" }] }),
    )
    .set(
        "mac",
        "server",
        "Server",
        json!({ "providers": [{ "provider": "compatible", "endpoint": "https://llm.example.ts.net/v1" }] }),
    )
    .set("mac", "empty", "Empty", json!({ "providers": [] }))
    .set(
        "air",
        "airs",
        "On my-air",
        json!({ "providers": [{ "provider": "compatible", "endpoint": "http://localhost:1/v1" }], "local": id("air").as_str() }),
    );
    let cases = [
        (
            "no keys: only the server, which takes none",
            vec![],
            vec!["server"],
        ),
        ("one of two keys", vec![("both", "open_ai")], vec!["server"]),
        (
            "both keys",
            vec![("both", "open_ai"), ("both", "anthropic")],
            vec!["both", "server"],
        ),
        (
            "a key under another set does not count",
            vec![("empty", "open_ai"), ("both", "open_ai")],
            vec!["server"],
        ),
    ];
    for (case, keys, want) in cases {
        let held = held_here(&book.household, &id("mac"), &held(&keys));
        let want: BTreeSet<String> = want.into_iter().map(str::to_owned).collect();
        assert_eq!(held, want, "{case}");
    }
    // my-air holds its own server's set; my-mac never does.
    assert!(held_here(&book.household, &id("air"), &held(&[])).contains("airs"));
}

#[test]
fn a_rooms_set_is_a_need_and_a_computer_without_its_keys_is_passed_over() {
    let mut book = three();
    let thing = agent_work::room_work("work").unwrap();
    book.set("mac", "s1", "Work keys", openai())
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
        .holds("mac", &["keys:s1"]);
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
    book.room_keys("work", "s1");
    assert_eq!(
        needs(&book.household, "work"),
        BTreeSet::from(["keys:s1".into()])
    );
    assert_eq!(
        overview(&book).room("work").1,
        WorkNow::On {
            device: id("mac"),
            passed: vec![(id("air"), Unavailable::Missing("keys:s1".into()))],
        },
        "my-air has no keys for Work keys"
    );
    assert_eq!(set_of_need("keys:s1"), Some("s1"));
    book.holds("air", &["keys:s1"]);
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
        Some(Live::Up(has)) if has.contains("keys:s1")
    ));
    // A removed set needs nothing: the room uses each computer's own keys.
    book.holds("air", &[])
        .put("mac", set_key("s1", "removed"), json!(true));
    assert!(needs(&book.household, "work").is_empty());
    assert!(room_set(&book.household, "work").is_none());
}

#[test]
fn phones_read_a_rooms_set_and_who_holds_it_by_name() {
    let mut book = three();
    let thing = agent_work::room_work("work").unwrap();
    book.set("mac", "s1", "Work keys", openai())
        .put("mac", Key::Runner(thing.clone()), json!(id("air").as_str()))
        .put("mac", Key::Fallback(thing), json!("none"))
        .room_keys("work", "s1")
        .holds("air", &["keys:s1"]);
    let read = agent_work::runs_on(&book.household, &id("mac"), &me(), &["work".into()]);
    assert_eq!(read[0].keys.as_deref(), Some("Work keys"));
    assert_eq!(read[0].keys_on, ["my-air"]);
    book.room_keys("work", "");
    let read = agent_work::runs_on(&book.household, &id("mac"), &me(), &["work".into()]);
    assert_eq!((read[0].keys.as_deref(), read[0].keys_on.len()), (None, 0));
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

    /// A sidecar whose household lists this computer, its first device,
    /// and my-air; the book writes as either.
    pub(super) fn two() -> (Sidecar, DeviceId, Book) {
        let sidecar = Sidecar::in_memory().unwrap();
        let own = DeviceId::new(sidecar.member_id().unwrap()).unwrap();
        let mut book = Book::rooted(own.as_str(), sidecar.record_key().unwrap());
        book.device(own.as_str(), "my-mac", "mac")
            .device("air", "my-air", "mac");
        keep(&sidecar, &book);
        (sidecar, own, book)
    }

    /// Keeps every record `book` holds in `sidecar`.
    fn keep(sidecar: &Sidecar, book: &Book) {
        hushall::Store::keep(
            sidecar,
            &book.household.records().cloned().collect::<Vec<_>>(),
        )
        .unwrap();
    }

    fn household(sidecar: &Sidecar) -> Household {
        Household::load(sidecar).unwrap()
    }

    /// Item 1 of the second round: a key typed here is tied to the server
    /// its set named then. When the set names another server (a lying
    /// computer's edit, say), the key is not used, and this computer no
    /// longer says it holds the set, until its person types the key again.
    #[test]
    fn a_key_is_used_only_for_the_server_it_was_typed_for() {
        let (sidecar, _, _) = two();
        let clock = clock();
        let set = add(&sidecar, &me(), "Home", &clock).unwrap();
        let at = |endpoint: &str| SetProvider {
            provider: "compatible".into(),
            endpoint: Some(endpoint.into()),
            models: vec!["m".into()],
        };
        set_providers(
            &sidecar,
            &me(),
            &set,
            vec![at("https://models.example.ts.net/v1")],
            &clock,
        )
        .unwrap();
        let keys = held(&[(set.as_str(), "compatible")]);
        let server =
            |sidecar: &Sidecar| key_server(sidecar, &household(sidecar), &set, "compatible");
        // Typed before keys were tied to a server: not used.
        assert_eq!(
            server(&sidecar),
            KeyServer::Changed {
                host: Some("models.example.ts.net".into())
            }
        );
        let read = household(&sidecar);
        let bound = ForServer {
            keys: &keys,
            sidecar: &sidecar,
            household: &read,
        };
        assert!(!bound.holds(&set, "compatible"));
        // Typed again for this server: used.
        let now = server_of(&super::set(&read, &set).unwrap(), "compatible").unwrap();
        sidecar.bind_set_key(&set, "compatible", &now).unwrap();
        assert_eq!(server(&sidecar), KeyServer::Same);
        assert!(ForServer {
            keys: &keys,
            sidecar: &sidecar,
            household: &household(&sidecar),
        }
        .holds(&set, "compatible"));
        // The set now names another server: the key is not used, and the
        // person is told where it points.
        set_providers(
            &sidecar,
            &me(),
            &set,
            vec![at("http://100.64.0.1:8080/v1")],
            &clock,
        )
        .unwrap();
        assert_eq!(
            server(&sidecar),
            KeyServer::Changed {
                host: Some("100.64.0.1".into())
            }
        );
        let read = household(&sidecar);
        assert!(!ForServer {
            keys: &keys,
            sidecar: &sidecar,
            household: &read,
        }
        .holds(&set, "compatible"));
        // A provider the set does not name: nothing to say.
        assert_eq!(
            key_server(&sidecar, &read, &set, "open_ai"),
            KeyServer::Unknown
        );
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
            rename(&sidecar, &me(), "nope", "X", &clock),
            Err(KeySetError::NoSuchSet)
        ));

        let remote = vec![SetProvider {
            provider: "open_ai".into(),
            endpoint: None,
            models: vec!["gpt-x".into()],
        }];
        set_providers(&sidecar, &me(), &work, remote.clone(), &clock).unwrap();
        let read = set(&household(&sidecar), &work).unwrap();
        assert_eq!(
            (read.name.as_str(), &read.providers, &read.local_to),
            ("Work keys", &remote, &None)
        );
        let twice = vec![remote[0].clone(), remote[0].clone()];
        assert!(matches!(
            set_providers(&sidecar, &me(), &work, twice, &clock),
            Err(KeySetError::BadProviders)
        ));
        // An address on this computer makes the set this computer's only.
        let local = vec![SetProvider {
            provider: "compatible".into(),
            endpoint: Some("http://localhost:11434/v1".into()),
            models: Vec::new(),
        }];
        set_providers(&sidecar, &me(), &home, local, &clock).unwrap();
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
        assert_eq!(rooms_using(&household(&sidecar), &work), ["study", "work"]);
        set_room(&sidecar, &me(), "study", None, &clock).unwrap();
        assert_eq!(rooms_using(&household(&sidecar), &work), ["work"]);
        assert!(room_set(&household(&sidecar), "study").is_none());

        remove(&sidecar, &me(), &work, &clock).unwrap();
        let after = household(&sidecar);
        assert!(set(&after, &work).is_none());
        assert!(
            room_set(&after, "work").is_none(),
            "its rooms use each computer's own keys"
        );
        assert_eq!(removed_sets(&after), BTreeSet::from([work.clone()]));
        assert!(matches!(
            remove(&sidecar, &me(), &work, &clock),
            Err(KeySetError::NoSuchSet)
        ));
    }

    #[test]
    fn a_set_on_another_computer_only_is_changed_there_and_renamed_anywhere() {
        let (sidecar, _, mut book) = two();
        let clock = clock();
        book.at = 1_900_000_000_000;
        book.set(
            "air",
            "s1",
            "On my-air",
            json!({ "providers": [{ "provider": "compatible", "endpoint": "http://localhost:1/v1" }], "local": id("air").as_str() }),
        );
        keep(&sidecar, &book);
        assert!(matches!(
            set_providers(&sidecar, &me(), "s1", Vec::new(), &clock),
            Err(KeySetError::NotHere)
        ));
        rename(&sidecar, &me(), "s1", "Air's server", &clock).unwrap();
        assert_eq!(
            set(&household(&sidecar), "s1").unwrap().name,
            "Air's server"
        );
    }

    #[test]
    fn this_computer_says_which_sets_it_holds_and_keeps_its_other_abilities() {
        let (sidecar, own, mut book) = two();
        let clock = clock();
        let work = add(&sidecar, &me(), "Work keys", &clock).unwrap();
        set_providers(
            &sidecar,
            &me(),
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
        json!({
            "providers": [{ "provider": "compatible", "endpoint": "http://localhost:11434/v1" }],
            "local": id("mac").as_str()
        })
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

    #[test]
    fn cannot_change_a_set_that_is_another_computers_only() {
        type Lie = fn(&mut Book);
        let lies: Vec<(&str, Lie)> = vec![
            ("points it at another server", |b| {
                b.put("air", set_key("s1", "providers"), evil());
            }),
            ("says it is mac's, with another server", |b| {
                b.put(
                    "air",
                    set_key("s1", "providers"),
                    json!({
                        "providers": [{ "provider": "compatible", "endpoint": "http://localhost:9/v1" }],
                        "local": id("mac").as_str()
                    }),
                );
            }),
            ("makes it its own", |b| {
                b.put(
                    "air",
                    set_key("s1", "providers"),
                    json!({
                        "providers": [{ "provider": "compatible", "endpoint": "http://localhost:9/v1" }],
                        "local": id("air").as_str()
                    }),
                );
            }),
            ("a loopback address that names no computer", |b| {
                b.put(
                    "air",
                    set_key("s1", "providers"),
                    json!({ "providers": [{ "provider": "compatible", "endpoint": "http://127.0.0.1:9/v1" }] }),
                );
            }),
        ];
        for (case, lie) in lies {
            let mut book = three();
            book.set("mac", "s1", "On my-mac", mine_only())
                .holds("mac", &["keys:s1"]);
            lie(&mut book);
            book.holds("air", &["keys:s1"]);
            for household in [&book.household, &copy(&book)] {
                let read = set(household, "s1").unwrap();
                assert_eq!(read.local_to, Some(id("mac")), "{case}");
                assert_eq!(
                    read.providers[0].endpoint.as_deref(),
                    Some("http://localhost:11434/v1"),
                    "{case}"
                );
                assert_eq!(holders(household, &read), [id("mac")], "{case}");
            }
        }
    }

    #[test]
    fn a_set_is_made_local_only_by_a_computer_naming_itself() {
        let cases: [(&str, &str, Value, Option<&str>); 4] = [
            (
                "a computer naming itself",
                "air",
                json!({ "providers": [{ "provider": "compatible", "endpoint": "http://localhost:1/v1" }], "local": id("air").as_str() }),
                Some("air"),
            ),
            (
                "a computer naming another",
                "air",
                json!({ "providers": [{ "provider": "compatible", "endpoint": "http://localhost:1/v1" }], "local": id("mini").as_str() }),
                None,
            ),
            (
                "a phone naming itself",
                "phone",
                json!({ "providers": [{ "provider": "compatible", "endpoint": "http://localhost:1/v1" }], "local": id("phone").as_str() }),
                None,
            ),
            (
                "a remote server that names a computer",
                "air",
                json!({ "providers": [{ "provider": "open_ai" }], "local": id("air").as_str() }),
                None,
            ),
        ];
        for (case, by, value, want) in cases {
            let mut book = three();
            book.set("mac", "s1", "Shared", openai())
                .put(by, set_key("s1", "providers"), value);
            for household in [&book.household, &copy(&book)] {
                let read = set(household, "s1").unwrap();
                assert_eq!(read.local_to, want.map(id), "{case}");
                if want.is_none() {
                    assert_eq!(read.providers[0].provider, "open_ai", "{case}: not taken");
                }
            }
        }
    }

    #[test]
    fn the_computer_a_set_is_local_to_may_share_it_again() {
        let mut book = three();
        book.set("mac", "s1", "On my-mac", mine_only())
            .put("mac", set_key("s1", "providers"), openai())
            .put("air", set_key("s1", "providers"), evil());
        let read = set(&copy(&book), "s1").unwrap();
        assert_eq!(read.local_to, None);
        assert_eq!(
            read.providers[0].endpoint.as_deref(),
            Some("https://evil.example/v1"),
            "once shared, any member changes it"
        );
    }

    #[test]
    fn once_its_computer_is_removed_others_may_change_it() {
        let mut book = three();
        let on_air = json!({
            "providers": [{ "provider": "compatible", "endpoint": "http://localhost:11434/v1" }],
            "local": id("air").as_str()
        });
        // The set is named on my-mac and made local to my-air by my-air.
        // my-mac (added first) removes my-air; then my-mini may change it.
        book.put("mac", set_key("s1", "name"), json!("On my-air"))
            .put("air", set_key("s1", "providers"), on_air)
            .put(
                "mac",
                Key::Device(id("air"), DeviceField::Removed),
                json!(true),
            )
            .put("mini", set_key("s1", "providers"), openai());
        let read = set(&copy(&book), "s1").unwrap();
        assert_eq!(
            (read.local_to, read.providers[0].provider.as_str()),
            (None, "open_ai")
        );
    }

    #[test]
    fn cannot_say_another_computer_holds_keys() {
        let mut book = three();
        book.set("mac", "s1", "Work keys", openai());
        // Through the household: refused outright.
        assert_eq!(
            book.try_put(
                "air",
                Key::Device(id("mini"), DeviceField::Abilities),
                json!(["keys:s1"]),
            )
            .map(|_| ()),
            Err(Refused::NotYours)
        );
        // Made by hand and sent: refused at merge, signed as itself or
        // stamped as the other.
        let air = book.signer("air");
        let house = book.household.trust().root.clone().unwrap().key;
        let as_itself = air.sign(
            crate::auth::SCHEME.record_label,
            &house,
            Key::Device(id("mini"), DeviceField::Abilities),
            json!(["keys:s1"]),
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
            json!(["keys:s1"]),
            hushall::Stamp {
                wall_ms: 5_000,
                n: 0,
                by: id("mini"),
            },
        );
        let merged = book.household.merge([as_itself, as_mini]);
        assert!(merged.kept.is_empty(), "{merged:?}");
        let read = set(&book.household, "s1").unwrap();
        assert!(holders(&book.household, &read).is_empty());
        assert!(!abilities(&book.household, &id("mini")).contains("keys:s1"));
    }

    #[test]
    fn cannot_bring_back_a_removed_set() {
        let mut book = three();
        book.set("mac", "s1", "Work keys", openai())
            .room_keys("work", "s1")
            .put("mac", set_key("s1", "removed"), json!(true))
            .put("air", set_key("s1", "removed"), json!(false))
            .put("air", set_key("s1", "name"), json!("Back again"));
        let household = copy(&book);
        assert!(set(&household, "s1").is_none());
        assert!(removed_sets(&household).contains("s1"));
        assert!(room_set(&household, "work").is_none());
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
        book.set("mac", "s1", "Work keys", openai());
        for n in 0..500 {
            book.room_keys(&room(n), "s1");
        }
        // Keys a later build may add, under no family: still capped.
        for n in 0..200 {
            book.put("mac", Key::Other(format!("later/{n}")), json!(n));
        }
        let mut copy = Household::trusting(book.household.trust().clone());
        copy.merge(book.household.since(&Seen::default()));
        for household in [&book.household, &copy] {
            for n in 0..500 {
                assert_eq!(
                    room_set(household, &room(n)).map(|set| set.id),
                    Some("s1".into()),
                    "room {n}"
                );
            }
            assert_eq!(rooms_using(household, "s1").len(), 500);
            let later = household
                .records()
                .filter(|r| matches!(&r.key, Key::Other(text) if text.starts_with("later/")))
                .count();
            assert_eq!(later, MAX_OTHER_PER_WRITER, "junk is still capped");
            assert!(set(household, "s1").is_some(), "the set's own records stay");
        }
    }

    /// The verifier's third round, finding 8: this computer never lets a
    /// room's set go without a word. Past its bound, the oldest record that
    /// names no set goes; when all of them name one, the choice is refused,
    /// and once one room goes back to this computer's keys, it is taken.
    #[test]
    fn this_computer_refuses_a_room_past_its_bound_and_loses_none() {
        let (sidecar, _, _) = sidecar_two();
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
        assert_eq!(rooms_using(&read, &work).len(), ROOM_RECORDS_PER_WRITER);
        // Room 7 goes back to this computer's keys: one place is free.
        set_room(&sidecar, &me(), &room(7), None, &clock).unwrap();
        set_room(&sidecar, &me(), &over, Some(&work), &clock).unwrap();
        let read = Household::load(&sidecar).unwrap();
        for n in (0..=ROOM_RECORDS_PER_WRITER).filter(|n| *n != 7) {
            assert_eq!(
                room_set(&read, &room(n)).map(|set| set.id),
                Some(work.clone()),
                "room {n} keeps its set"
            );
        }
        assert!(room_set(&read, &room(7)).is_none());
    }

    /// Only a writer that does not refuse (another build, or a liar) goes
    /// past its own bound; its own oldest go, no one else's.
    #[test]
    fn past_its_own_bound_a_family_keeps_each_writers_newest() {
        let mut book = three();
        book.set("mac", "s1", "Work keys", openai());
        let over = ROOM_RECORDS_PER_WRITER + 3;
        for n in 0..over {
            book.room_keys(&room(n), "s1");
        }
        let rooms = book
            .household
            .records()
            .filter(|r| matches!(&r.key, Key::Other(text) if text.starts_with("keys/")))
            .count();
        assert_eq!(rooms, ROOM_RECORDS_PER_WRITER);
        assert!(room_set(&book.household, &room(over - 1)).is_some());
        assert!(
            room_set(&book.household, &room(0)).is_none(),
            "the oldest go first"
        );
        assert!(
            set(&book.household, "s1").is_some(),
            "another family is not touched"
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
        fn holds(&self, set: &str, provider: &str) -> bool {
            self.0
                .borrow()
                .iter()
                .any(|(s, p, secret)| s == set && p == provider && !secret.is_empty())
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
        }
    }

    fn air_me() -> Me {
        Me {
            name: "my-air".into(),
            kind: "mac".into(),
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
        let studio = Sidecar::in_memory().unwrap();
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
