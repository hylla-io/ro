use super::*;
use ro_sync::household;
use ro_sync::household::hushall::{Clock, DeviceField, Hlc, Key, RecordKey, Signer, Store};
use serde_json::json;
use std::cell::Cell;
use std::time::Duration;

const MARKER: &str = "sk-MARKER-4b1d-typed-on-my-mac-only";

/// A vault in memory that really holds the keys, as the Keychain would.
#[derive(Default)]
struct MemoryVault {
    keys: Mutex<HashMap<(String, WorkModelProvider), String>>,
    refuse: bool,
    keeps: bool,
}

impl MemoryVault {
    fn keeping() -> Self {
        Self {
            keeps: true,
            ..Self::default()
        }
    }
}

impl SetVault for MemoryVault {
    fn can_keep(&self) -> bool {
        self.keeps
    }
    fn store(
        &self,
        set: &str,
        provider: WorkModelProvider,
        secret: String,
    ) -> Result<(), VaultRefused> {
        if self.refuse {
            return Err(VaultRefused);
        }
        lock(&self.keys).insert((set.to_owned(), provider), secret);
        Ok(())
    }
    fn clear(&self, set: &str, provider: WorkModelProvider) -> Result<(), VaultRefused> {
        if self.refuse {
            return Err(VaultRefused);
        }
        lock(&self.keys).remove(&(set.to_owned(), provider));
        Ok(())
    }
    fn present(&self, set: &str, provider: WorkModelProvider) -> bool {
        lock(&self.keys).contains_key(&(set.to_owned(), provider))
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

fn me() -> Me {
    Me {
        name: "my-mac".into(),
        kind: "mac".into(),
    }
}

/// my-air's record key, fixed for these tests; its id is that key.
fn air() -> Signer {
    Signer::of(RecordKey::from_seed(&[7u8; 32]).unwrap())
}

/// my-mini's record key.
fn mini() -> Signer {
    Signer::of(RecordKey::from_seed(&[8u8; 32]).unwrap())
}

/// Writes `key` = `value` as `signer`, signed by it, into the sync file,
/// through a copy that trusts what the sync file trusts.
fn put_as(sidecar: &Sidecar, signer: &Signer, wall_ms: u64, key: Key, value: serde_json::Value) {
    let mut household = Household::load(sidecar).unwrap();
    let record = household
        .write_as(signer, &mut Hlc::default(), wall_ms, key, value)
        .unwrap();
    sidecar.keep(&[record]).unwrap();
}

/// A sync folder whose household lists this computer, its first device,
/// and my-air, which it admitted.
fn two() -> (tempfile::TempDir, Sidecar, DeviceId) {
    let dir = tempfile::tempdir().unwrap();
    let sidecar = Sidecar::open(dir.path()).unwrap();
    let own = DeviceId::new(sidecar.member_id().unwrap()).unwrap();
    let me = Signer::of(sidecar.record_key().unwrap());
    let air = air();
    for (n, who) in [&own, air.id()].into_iter().enumerate() {
        put_as(
            &sidecar,
            &me,
            1_000 + n as u64,
            Key::Device(who.clone(), DeviceField::Joined),
            json!({ "kind": "mac" }),
        );
    }
    for (signer, name) in [(&me, "my-mac"), (&air, "my-air")] {
        put_as(
            &sidecar,
            signer,
            1_002,
            Key::Device(signer.id().clone(), DeviceField::Name),
            json!(name),
        );
    }
    (dir, sidecar, own)
}

fn clock() -> Fixed {
    Fixed(Cell::new(1_800_000_000_000))
}

fn openai() -> KeySetProviderInput {
    KeySetProviderInput {
        provider: WorkModelProvider::OpenAi,
        endpoint: None,
        models: vec![" gpt-x ".into(), String::new()],
    }
}

fn only_set(status: &KeySetsStatus) -> &KeySetView {
    assert_eq!(status.sets.len(), 1);
    &status.sets[0]
}

#[test]
fn every_provider_goes_by_the_word_the_frame_uses() {
    for provider in PROVIDERS {
        let word = provider_word(provider).unwrap();
        assert_eq!(provider_of(&word), Some(provider), "{word}");
    }
    assert_eq!(provider_of("open_ai"), Some(WorkModelProvider::OpenAi));
    assert_eq!(provider_of("nope"), None);
}

#[test]
fn a_key_typed_here_stays_in_the_vault_and_the_household_says_only_that_it_is_here() {
    let (dir, sidecar, own) = two();
    let vault = MemoryVault::keeping();
    let clock = clock();
    let id = key_sets::add(&sidecar, &me(), "Work keys", &clock).unwrap();
    set_providers(&sidecar, &me(), &vault, &id, vec![openai()]).unwrap();
    key_sets::set_room(&sidecar, &me(), "work", Some(&id), &clock).unwrap();

    let before = status_of(&sidecar, &me(), &vault);
    let set = only_set(&before);
    assert!(before.shows && before.can_keep);
    assert_eq!(set.standing, KeySetStanding::Nobody);
    assert_eq!(set.providers[0].models, ["gpt-x"], "models are trimmed");
    assert!(!set.providers[0].key_here);
    assert_eq!(set.rooms, ["work"]);

    enter_key(
        &sidecar,
        &vault,
        &id,
        WorkModelProvider::OpenAi,
        MARKER.into(),
    )
    .unwrap();
    tend_with(&sidecar, &me(), &vault, &clock);
    let after = status_of(&sidecar, &me(), &vault);
    let set = only_set(&after);
    assert_eq!(set.standing, KeySetStanding::Here);
    assert!(set.providers[0].key_here);
    assert_eq!(
        lock(&vault.keys)
            .get(&(id.clone(), WorkModelProvider::OpenAi))
            .map(String::as_str),
        Some(MARKER),
        "the vault holds it"
    );

    // Nothing built from the set carries the key: not the records, not
    // what the frame reads, not the sync file itself.
    let household = Household::load(&sidecar).unwrap();
    let computers = agent_work::computers(&household, &own, &me());
    let room = room_keys(&household, &own, &computers, "work");
    assert!(dir.path().join(ro_sync::SIDECAR_FILE).exists());
    let mut file = Vec::new();
    for entry in std::fs::read_dir(dir.path()).unwrap() {
        file.extend(std::fs::read(entry.unwrap().path()).unwrap());
    }
    let texts = [
        serde_json::to_string(&household.records().collect::<Vec<_>>()).unwrap(),
        serde_json::to_string(&after).unwrap(),
        serde_json::to_string(&room.1).unwrap(),
        String::from_utf8_lossy(&file).into_owned(),
    ];
    for (n, text) in texts.iter().enumerate() {
        assert!(!text.contains("MARKER"), "item {n} carries the key");
    }
    // This computer's own record key stays in the sync file: no record and
    // nothing the frame reads carries it.
    let key = sidecar.record_key().unwrap();
    let hex: String = key.seed().iter().map(|b| format!("{b:02x}")).collect();
    for form in [ro_sync::auth::b64(key.seed()), hex] {
        for (n, text) in texts[..3].iter().enumerate() {
            assert!(!text.contains(&form), "item {n} carries the record key");
        }
    }
    assert!(texts[0].contains(&format!("keys:{id}")));
    assert_eq!(room.0.as_deref(), Some(id.as_str()));
}

#[test]
fn a_key_is_kept_only_for_a_provider_of_the_set_and_where_it_can_be_used() {
    let (_dir, sidecar, _) = two();
    let vault = MemoryVault::keeping();
    let clock = clock();
    let id = key_sets::add(&sidecar, &me(), "Work keys", &clock).unwrap();
    set_providers(&sidecar, &me(), &vault, &id, vec![openai()]).unwrap();
    let cases = [
        (
            "a provider the set does not name",
            "anthropic",
            KeySetFault::Failed,
        ),
        ("a set that does not exist", "open_ai", KeySetFault::Failed),
    ];
    for (case, provider, want) in cases {
        let set = if case.contains("not exist") {
            "nope"
        } else {
            id.as_str()
        };
        let provider = provider_of(provider).unwrap();
        assert_eq!(
            enter_key(&sidecar, &vault, set, provider, "k".into()),
            Err(want),
            "{case}"
        );
    }
    let cannot = MemoryVault::default();
    assert_eq!(
        enter_key(
            &sidecar,
            &cannot,
            &id,
            WorkModelProvider::OpenAi,
            "k".into()
        ),
        Err(KeySetFault::Failed),
        "a computer that cannot keep keys keeps none"
    );
    let refusing = MemoryVault {
        refuse: true,
        keeps: true,
        ..MemoryVault::default()
    };
    assert_eq!(
        enter_key(
            &sidecar,
            &refusing,
            &id,
            WorkModelProvider::OpenAi,
            "k".into()
        ),
        Err(KeySetFault::Vault)
    );
    assert!(lock(&vault.keys).is_empty());

    // A set on my-air's own server: this computer keeps no key for it.
    put_as(
        &sidecar,
        &air(),
        1_900_000_000_000,
        Key::Other("keyset/airs/name".into()),
        json!("On my-air"),
    );
    put_as(
        &sidecar,
        &air(),
        1_900_000_000_000,
        Key::Other("keyset/airs/providers".into()),
        json!({ "providers": [{ "provider": "compatible", "endpoint": "http://localhost:1/v1" }], "local": air().id().as_str() }),
    );
    assert_eq!(
        enter_key(
            &sidecar,
            &vault,
            "airs",
            WorkModelProvider::Compatible,
            "k".into()
        ),
        Err(KeySetFault::NotHere)
    );
    let status = status_of(&sidecar, &me(), &vault);
    let airs = status.sets.iter().find(|set| set.id == "airs").unwrap();
    assert_eq!(
        (airs.only_on.as_deref(), airs.only_here),
        (Some("my-air"), false)
    );
}

#[test]
fn removing_a_set_or_one_of_its_providers_drops_their_keys_here() {
    let (_dir, sidecar, _) = two();
    let vault = MemoryVault::keeping();
    let clock = clock();
    let id = key_sets::add(&sidecar, &me(), "Work keys", &clock).unwrap();
    let both = vec![
        openai(),
        KeySetProviderInput {
            provider: WorkModelProvider::Anthropic,
            endpoint: None,
            models: Vec::new(),
        },
    ];
    set_providers(&sidecar, &me(), &vault, &id, both).unwrap();
    for provider in [WorkModelProvider::OpenAi, WorkModelProvider::Anthropic] {
        enter_key(&sidecar, &vault, &id, provider, "k".into()).unwrap();
    }
    set_providers(&sidecar, &me(), &vault, &id, vec![openai()]).unwrap();
    assert!(vault.present(&id, WorkModelProvider::OpenAi));
    assert!(!vault.present(&id, WorkModelProvider::Anthropic));
    remove_set(&sidecar, &me(), &vault, &id).unwrap();
    assert!(lock(&vault.keys).is_empty());
    assert!(status_of(&sidecar, &me(), &vault).sets.is_empty());
}

/// A set removed on another computer keeps its keys here: they are listed,
/// and go only when this computer's person deletes them. Only the set's
/// maker or the first computer removes it.
#[test]
fn a_set_removed_on_another_computer_keeps_its_keys_here_until_deleted() {
    let (_dir, sidecar, _) = two();
    let vault = MemoryVault::keeping();
    let clock = clock();
    // my-air made "Gone soon"; this computer holds its key.
    let id = format!("{}{}", air().id(), "A".repeat(20));
    let word = provider_word(WorkModelProvider::OpenAi).unwrap();
    put_as(
        &sidecar,
        &air(),
        1_900_000_000_000,
        Key::Other(format!("keyset/{id}/name")),
        json!("Gone soon"),
    );
    put_as(
        &sidecar,
        &air(),
        1_900_000_000_001,
        Key::Other(format!("keyset/{id}/providers")),
        json!({ "providers": [SetProvider { provider: word, endpoint: None, models: Vec::new() }] }),
    );
    enter_key(&sidecar, &vault, &id, WorkModelProvider::OpenAi, "k".into()).unwrap();
    // my-air removes it, and tries to remove a set this computer made.
    let mine = key_sets::add(&sidecar, &me(), "Mine", &clock).unwrap();
    for (n, set) in [&id, &mine].into_iter().enumerate() {
        put_as(
            &sidecar,
            &air(),
            1_900_000_000_002 + n as u64,
            Key::Other(format!("keyset/{set}/removed")),
            json!(true),
        );
    }
    tend_with(&sidecar, &me(), &vault, &clock);
    assert!(
        vault.present(&id, WorkModelProvider::OpenAi),
        "its key stays"
    );
    let status = status_of(&sidecar, &me(), &vault);
    let listed: Vec<(&str, Option<&str>)> = status
        .removed_here
        .iter()
        .map(|set| (set.id.as_str(), set.name.as_deref()))
        .collect();
    assert_eq!(listed, [(id.as_str(), Some("Gone soon"))]);
    // my-air could not remove this computer's set.
    let sets: Vec<(&str, bool)> = status
        .sets
        .iter()
        .map(|set| (set.name.as_str(), set.removable))
        .collect();
    assert_eq!(sets, [("Mine", true)]);
    // Its person deletes the keys: they go, and so does the line.
    delete_removed_keys(&sidecar, &vault, &id).unwrap();
    assert!(lock(&vault.keys).is_empty());
    assert!(status_of(&sidecar, &me(), &vault).removed_here.is_empty());
    // A set that was not removed keeps its keys whatever is asked.
    assert_eq!(
        delete_removed_keys(&sidecar, &vault, &mine),
        Err(KeySetFault::Failed)
    );
}

/// A set whose maker is gone ended with it: its keys are still listed here
/// until this computer's person deletes them.
#[test]
fn the_keys_of_a_set_whose_maker_is_gone_can_still_be_deleted() {
    let (_dir, sidecar, _) = two();
    let vault = MemoryVault::keeping();
    let id = format!("{}{}", air().id(), "A".repeat(20));
    let openai = json!({ "providers": [{ "provider": "open_ai" }] });
    for (n, (field, value)) in [("name", json!("Air's")), ("providers", openai)]
        .into_iter()
        .enumerate()
    {
        put_as(
            &sidecar,
            &air(),
            1_900_000_000_000 + n as u64,
            Key::Other(format!("keyset/{id}/{field}")),
            value,
        );
    }
    enter_key(&sidecar, &vault, &id, WorkModelProvider::OpenAi, "k".into()).unwrap();
    household::remove(&sidecar, &me(), air().id().as_str(), &clock()).unwrap();
    let status = status_of(&sidecar, &me(), &vault);
    assert!(status.sets.is_empty());
    // Alone again: Settings lists no key set, and no key either.
    put_as(
        &sidecar,
        &Signer::of(sidecar.record_key().unwrap()),
        1_900_000_000_009,
        Key::Device(mini().id().clone(), DeviceField::Joined),
        json!({ "kind": "mac" }),
    );
    let status = status_of(&sidecar, &me(), &vault);
    let listed: Vec<(&str, bool)> = status
        .removed_here
        .iter()
        .map(|set| (set.id.as_str(), set.with_maker))
        .collect();
    assert_eq!(listed, [(id.as_str(), true)]);
    delete_removed_keys(&sidecar, &vault, &id).unwrap();
    assert!(lock(&vault.keys).is_empty());
    assert!(status_of(&sidecar, &me(), &vault).removed_here.is_empty());
}

/// A server that takes no key, named on another computer, waits for this
/// computer's yes; the yes is for the server its person read, and for no
/// other. An address its person types here is a yes; an edit of the models
/// alone is not.
#[test]
fn a_server_named_on_another_computer_waits_for_a_yes_here() {
    let (_dir, sidecar, _) = two();
    let vault = MemoryVault::keeping();
    let clock = clock();
    let id = format!("{}{}", air().id(), "A".repeat(20));
    let at = |endpoint: &str| json!({ "providers": [{ "provider": "compatible", "endpoint": endpoint }] });
    let put = |wall_ms: u64, field: &str, value: serde_json::Value| {
        put_as(
            &sidecar,
            &air(),
            wall_ms,
            Key::Other(format!("keyset/{id}/{field}")),
            value,
        );
    };
    let read = || {
        tend_with(&sidecar, &me(), &vault, &clock);
        let status = status_of(&sidecar, &me(), &vault);
        let set = only_set(&status);
        let provider = &set.providers[0];
        (
            provider.needs_yes,
            provider.server_now.clone(),
            set.standing == KeySetStanding::Here,
        )
    };
    let bound = "https://llm.example.com";
    put(1_700_000_000_000, "name", json!("Models"));
    put(
        1_700_000_000_001,
        "providers",
        at("https://llm.example.com/v1"),
    );
    assert_eq!(read(), (true, Some(bound.into()), false));
    let mine = |endpoint: &str, model: &str| KeySetProviderInput {
        provider: WorkModelProvider::Compatible,
        endpoint: Some(endpoint.into()),
        models: vec![model.into()],
    };
    let same = vec![mine("https://llm.example.com/v1", "m")];
    set_providers(&sidecar, &me(), &vault, &id, same).unwrap();
    assert_eq!(read(), (true, Some(bound.into()), false), "models only");
    assert_eq!(
        use_server(&sidecar, &id, "https://other.example.com"),
        Err(KeySetFault::Failed),
        "not the one it names now"
    );
    use_server(&sidecar, &id, bound).unwrap();
    assert_eq!(read(), (false, None, true));
    put(
        1_800_000_000_900,
        "providers",
        at("https://llm.example.com:9999/v1"),
    );
    let (needs_yes, now, here) = read();
    assert!(needs_yes && !here, "another port is another server");
    assert_eq!(now.as_deref(), Some("https://llm.example.com:9999"));
    let typed = vec![mine("https://my-server.example.ts.net/v1", "m")];
    set_providers(&sidecar, &me(), &vault, &id, typed).unwrap();
    assert_eq!(read(), (false, None, true), "typed here");
}

#[test]
fn where_keys_are_reads_in_names() {
    let names: HashMap<DeviceId, String> = [("air", "my-air"), ("mini", "my-mini")]
        .into_iter()
        .map(|(id, name)| (DeviceId::new(id).unwrap(), name.to_owned()))
        .collect();
    let id = |text: &str| DeviceId::new(text).unwrap();
    let cases = [
        (Standing::Here, KeySetStanding::Here),
        (Standing::Nobody, KeySetStanding::Nobody),
        (
            Standing::On(vec![id("air")]),
            KeySetStanding::On {
                names: vec!["my-air".into()],
            },
        ),
        (
            Standing::On(vec![id("air"), id("mini"), id("gone")]),
            KeySetStanding::On {
                names: vec!["my-air".into(), "my-mini".into()],
            },
        ),
    ];
    for (standing, want) in cases {
        assert_eq!(standing_of(standing, &names), want);
    }
}

#[test]
fn without_sync_state_no_key_set_shows() {
    // Tests never start sync, so no data folder is set.
    let status = change(&MemoryVault::keeping(), |_, _| Ok(()));
    assert!(!status.shows && status.sets.is_empty());
    assert_eq!(status.fault, Some(KeySetFault::Failed));
    assert!(!vault().can_keep() || cfg!(any(target_os = "macos", target_os = "windows")));
}

/// Item 1 of the second round: a key typed here is for the server its set
/// named then. When the set names another server, Settings says so and the
/// key is not used until it is typed again.
#[test]
fn a_key_is_not_used_once_its_set_names_another_server() {
    let (_dir, sidecar, _) = two();
    let vault = MemoryVault::keeping();
    let clock = clock();
    let id = key_sets::add(&sidecar, &me(), "Home", &clock).unwrap();
    let at = |endpoint: &str| KeySetProviderInput {
        provider: WorkModelProvider::OpenAi,
        endpoint: Some(endpoint.into()),
        models: vec!["gpt-x".into()],
    };
    set_providers(
        &sidecar,
        &me(),
        &vault,
        &id,
        vec![at("https://models.example.ts.net/v1")],
    )
    .unwrap();
    enter_key(&sidecar, &vault, &id, WorkModelProvider::OpenAi, "k".into()).unwrap();
    tend_with(&sidecar, &me(), &vault, &clock);
    let set = only_set(&status_of(&sidecar, &me(), &vault)).clone();
    assert_eq!(
        (set.providers[0].key_here, set.providers[0].server_changed),
        (true, false)
    );
    assert_eq!(set.standing, KeySetStanding::Here);

    set_providers(
        &sidecar,
        &me(),
        &vault,
        &id,
        vec![at("https://100.64.0.1:8443/v1")],
    )
    .unwrap();
    tend_with(&sidecar, &me(), &vault, &clock);
    let status = status_of(&sidecar, &me(), &vault);
    let set = only_set(&status);
    assert_eq!(
        (
            set.providers[0].key_here,
            set.providers[0].server_changed,
            set.providers[0].server_now.as_deref()
        ),
        (false, true, Some("https://100.64.0.1:8443"))
    );
    assert_eq!(set.standing, KeySetStanding::Nobody, "not said to be held");

    // Typed again: used for the new server.
    enter_key(
        &sidecar,
        &vault,
        &id,
        WorkModelProvider::OpenAi,
        "k2".into(),
    )
    .unwrap();
    let status = status_of(&sidecar, &me(), &vault);
    assert!(only_set(&status).providers[0].key_here);
}
