use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::time::Duration;

use hushall::{DeviceField, DeviceId, Hlc, Household, Key, Live, Unavailable};
use serde_json::{json, Value};

use super::*;
use crate::household::agent_work::{self, Heard, Overview, WorkNow};
use crate::sidecar::Sidecar;

fn id(text: &str) -> DeviceId {
    DeviceId::new(text).unwrap()
}

fn me() -> Me {
    Me {
        name: "my-mac".into(),
        kind: "mac".into(),
    }
}

/// Writes records as `by`, at a time that only grows.
struct Book {
    household: Household,
    hlc: Hlc,
    at: u64,
}

impl Book {
    fn new() -> Self {
        Self {
            household: Household::new(),
            hlc: Hlc::default(),
            at: 1_000,
        }
    }

    fn put(&mut self, by: &str, key: Key, value: Value) -> &mut Self {
        self.at += 1;
        self.household
            .write(&id(by), &mut self.hlc, self.at, key, value)
            .unwrap();
        self
    }

    fn device(&mut self, who: &str, name: &str, kind: &str) -> &mut Self {
        self.put(who, Key::Device(id(who), DeviceField::Joined), json!(true))
            .put(who, Key::Device(id(who), DeviceField::Name), json!(name))
            .put(who, Key::Device(id(who), DeviceField::Kind), json!(kind))
    }

    fn set(&mut self, by: &str, set: &str, name: &str, providers: Value) -> &mut Self {
        self.put(by, set_key(set, "name"), json!(name)).put(
            by,
            set_key(set, "providers"),
            providers,
        )
    }

    fn holds(&mut self, who: &str, words: &[&str]) -> &mut Self {
        self.put(
            who,
            Key::Device(id(who), DeviceField::Abilities),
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
                    "local": "air"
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
        assert_eq!(standing(&book.household, &id("mac"), &set), want, "{case}");
        let holding: Vec<DeviceId> = holding.into_iter().map(id).collect();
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
            json!({ "providers": [{ "provider": "compatible", "endpoint": "http://127.0.0.1:1234/v1" }], "local": "air" }),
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
        json!({ "providers": [{ "provider": "compatible", "endpoint": "http://localhost:1/v1" }], "local": "air" }),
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
        .put("mac", Key::Runner(thing.clone()), json!("air"))
        .put("mac", Key::Fallback(thing), json!("usual"))
        .put("mac", Key::Usual, json!(["air", "mac"]))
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
        .put("mac", Key::Runner(thing.clone()), json!("air"))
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

    fn clock() -> Fixed {
        Fixed(Cell::new(1_800_000_000_000))
    }

    /// A sidecar whose household lists this computer and my-air.
    fn two() -> (Sidecar, DeviceId) {
        let sidecar = Sidecar::in_memory().unwrap();
        let own = id(&sidecar.member_id().unwrap());
        let mut book = Book::new();
        book.device("air", "my-air", "mac")
            .device(own.as_str(), "my-mac", "mac");
        hushall::Store::keep(
            &sidecar,
            &book.household.records().cloned().collect::<Vec<_>>(),
        )
        .unwrap();
        (sidecar, own)
    }

    fn household(sidecar: &Sidecar) -> Household {
        Household::load(sidecar).unwrap()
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
        let (sidecar, own) = two();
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
        let (sidecar, _) = two();
        let clock = clock();
        let mut book = Book::new();
        book.at = 1_900_000_000_000;
        book.set(
            "air",
            "s1",
            "On my-air",
            json!({ "providers": [{ "provider": "compatible", "endpoint": "http://localhost:1/v1" }], "local": "air" }),
        );
        hushall::Store::keep(
            &sidecar,
            &book.household.records().cloned().collect::<Vec<_>>(),
        )
        .unwrap();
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
        let (sidecar, own) = two();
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
        let mut book = Book::new();
        book.at = 1_900_000_000_000;
        book.holds(own.as_str(), &["voice"]);
        hushall::Store::keep(
            &sidecar,
            &book.household.records().cloned().collect::<Vec<_>>(),
        )
        .unwrap();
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
        assert!(every[0].contains("Work keys"), "the name does travel");
        assert!(
            every[1].contains(&format!("keys:{work}")),
            "so does who holds it"
        );
    }
}
