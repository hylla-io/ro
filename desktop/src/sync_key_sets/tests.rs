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
        listen: None,
    }
}

/// my-air's record key, fixed for these tests; its id is that key.
fn air() -> Signer {
    Signer::of(RecordKey::from_seed(&[7u8; 32]).unwrap())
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
    let code = RecordKey::from_seed(&[9u8; 32]).unwrap();
    let root = household::hushall::Root::found(own.clone(), Signer::of(code).public());
    sidecar.set_household_root(&root).unwrap();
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

/// What the page shows of set `id`'s providers, as it sends them back.
fn shown(sidecar: &Sidecar, id: &str) -> Vec<KeySetProviderInput> {
    key_sets::set(&Household::load(sidecar).unwrap(), id)
        .unwrap()
        .providers
        .into_iter()
        .map(|each| KeySetProviderInput {
            provider: provider_of(&each.provider).unwrap(),
            endpoint: each.endpoint,
            models: each.models,
        })
        .collect()
}

/// [`set_providers`] by a person who saw the set as it is.
fn give(
    sidecar: &Sidecar,
    vault: &dyn SetVault,
    id: &str,
    providers: Vec<KeySetProviderInput>,
) -> Result<(), KeySetFault> {
    set_providers(sidecar, &me(), vault, id, shown(sidecar, id), providers)
}

/// [`enter_key`] by a person whose page showed the set's models as they are.
fn type_key(
    sidecar: &Sidecar,
    vault: &dyn SetVault,
    id: &str,
    provider: WorkModelProvider,
    server: Option<&str>,
    secret: String,
) -> Result<(), KeySetFault> {
    let word = provider_word(provider).unwrap();
    let models = key_sets::set(&Household::load(sidecar).unwrap(), id)
        .into_iter()
        .flat_map(|set| set.providers)
        .find(|each| each.provider == word)
        .map(|each| each.models)
        .unwrap_or_default();
    enter_key(sidecar, vault, id, provider, server, &models, secret)
}

fn server_at(endpoint: &str, model: &str) -> KeySetProviderInput {
    KeySetProviderInput {
        provider: WorkModelProvider::Compatible,
        endpoint: Some(endpoint.into()),
        models: vec![model.into()],
    }
}

/// The id of a set my-air made.
fn airs_set() -> String {
    format!("{}{}", air().id(), "A".repeat(20))
}

/// my-air writes `field` of its set.
fn air_writes(sidecar: &Sidecar, wall_ms: u64, field: &str, value: serde_json::Value) {
    let key = Key::Other(format!("keyset/{}/{field}", airs_set()));
    put_as(sidecar, &air(), wall_ms, key, value);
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
    give(&sidecar, &vault, &id, vec![openai()]).unwrap();
    key_sets::set_room(&sidecar, &me(), "work", Some(&id), &clock).unwrap();

    let before = status_of(&sidecar, &me(), &vault);
    let set = only_set(&before);
    assert!(before.shows && before.can_keep);
    assert_eq!(set.standing, KeySetStanding::Nobody);
    assert_eq!(set.providers[0].models, ["gpt-x"], "models are trimmed");
    assert!(!set.providers[0].key_here);
    assert_eq!(set.rooms, ["work"]);

    type_key(
        &sidecar,
        &vault,
        &id,
        WorkModelProvider::OpenAi,
        None,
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
    give(&sidecar, &vault, &id, vec![openai()]).unwrap();
    let cases = [
        (
            "a provider the set does not name",
            "anthropic",
            KeySetFault::Moved,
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
            type_key(&sidecar, &vault, set, provider, None, "k".into()),
            Err(want),
            "{case}"
        );
    }
    let cannot = MemoryVault::default();
    assert_eq!(
        type_key(
            &sidecar,
            &cannot,
            &id,
            WorkModelProvider::OpenAi,
            None,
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
        type_key(
            &sidecar,
            &refusing,
            &id,
            WorkModelProvider::OpenAi,
            None,
            "k".into()
        ),
        Err(KeySetFault::Vault)
    );
    assert!(lock(&vault.keys).is_empty());

    // A set on my-air's own server: this computer keeps no key for it.
    let local = "http://localhost:1/v1";
    air_writes(&sidecar, 1_700_000_000_000, "name", json!("On my-air"));
    air_writes(
        &sidecar,
        1_700_000_000_001,
        "providers",
        json!({ "providers": [{ "provider": "compatible", "endpoint": local }] }),
    );
    assert_eq!(
        type_key(
            &sidecar,
            &vault,
            &airs_set(),
            WorkModelProvider::Compatible,
            Some(local),
            "k".into()
        ),
        Err(KeySetFault::NotHere)
    );
    let status = status_of(&sidecar, &me(), &vault);
    let airs = status.sets.iter().find(|set| set.id == airs_set()).unwrap();
    let my_air = Some(ShownName::claimed("my-air"));
    assert_eq!(
        (&airs.only_on, airs.only_here, &airs.made_on),
        (&my_air, false, &my_air)
    );
}

/// A set is changed by the computer that made it or by the first one; on
/// any other it only reads, by its maker's name, and is still used and
/// given a key there.
#[test]
fn a_set_made_elsewhere_reads_as_its_makers_and_takes_a_key_here() {
    let dir = tempfile::tempdir().unwrap();
    let sidecar = Sidecar::open(dir.path()).unwrap();
    let own = Signer::of(sidecar.record_key().unwrap());
    // my-air is the first computer here.
    let first = air();
    sidecar
        .set_household_root(&household::hushall::Root::found(
            first.id().clone(),
            first.public(),
        ))
        .unwrap();
    for (n, who) in [first.id(), own.id()].into_iter().enumerate() {
        let key = Key::Device(who.clone(), DeviceField::Joined);
        put_as(
            &sidecar,
            &first,
            1_000 + n as u64,
            key,
            json!({ "kind": "mac" }),
        );
    }
    put_as(
        &sidecar,
        &first,
        1_002,
        Key::Device(first.id().clone(), DeviceField::Name),
        json!("my-air"),
    );
    air_writes(&sidecar, 1_003, "name", json!("Work keys"));
    air_writes(
        &sidecar,
        1_004,
        "providers",
        json!({ "providers": [{ "provider": "open_ai" }] }),
    );
    let vault = MemoryVault::keeping();
    let id = airs_set();
    let status = status_of(&sidecar, &me(), &vault);
    let set = only_set(&status);
    assert_eq!(set.name, Some(ShownName::claimed("Work keys")));
    assert_eq!(set.made_on, Some(ShownName::claimed("my-air")));
    assert!(!set.editable);
    let edits = [
        rename_set(&sidecar, &me(), &id, "Mine"),
        give(&sidecar, &vault, &id, Vec::new()),
        remove_set(&sidecar, &me(), &vault, &id),
    ];
    for edit in edits {
        assert_eq!(edit, Err(KeySetFault::NotYours));
    }
    type_key(
        &sidecar,
        &vault,
        &id,
        WorkModelProvider::OpenAi,
        None,
        "k".into(),
    )
    .unwrap();
    tend_with(&sidecar, &me(), &vault, &clock());
    let status = status_of(&sidecar, &me(), &vault);
    assert_eq!(only_set(&status).standing, KeySetStanding::Here);
}

/// A key is typed for the address the page showed. When the set names
/// another by the time it is sent, no key is kept: neither for the one its
/// person saw, nor for the one they did not. So with a yes, which is for the
/// models too, and with an edit.
#[test]
fn a_key_a_yes_or_an_edit_for_what_the_page_no_longer_shows_keeps_nothing() {
    let (_dir, sidecar, _) = two();
    let vault = MemoryVault::keeping();
    let id = airs_set();
    let shown_then = "https://gateway.example/v1/alice";
    let at = |endpoint: &str, model: &str| {
        json!({ "providers": [
            { "provider": "compatible", "endpoint": endpoint, "models": [model] }
        ] })
    };
    air_writes(&sidecar, 1_000_000, "name", json!("Models"));
    air_writes(&sidecar, 1_000_001, "providers", at(shown_then, "m"));
    let page = shown(&sidecar, &id);
    let key = |server: Option<&str>| {
        type_key(
            &sidecar,
            &vault,
            &id,
            WorkModelProvider::Compatible,
            server,
            "k".into(),
        )
    };
    // The same scheme, host and port: only the path is another.
    let other = "https://gateway.example/v1/mallory";
    air_writes(&sidecar, 1_000_002, "providers", at(other, "m"));
    let models = ["m".to_owned()];
    assert_eq!(key(Some(shown_then)), Err(KeySetFault::Moved));
    assert_eq!(key(None), Err(KeySetFault::Moved));
    assert_eq!(
        use_server(&sidecar, &id, shown_then, &models),
        Err(KeySetFault::Moved)
    );
    let edit = vec![server_at(shown_then, "m2")];
    assert_eq!(
        set_providers(&sidecar, &me(), &vault, &id, page, edit),
        Err(KeySetFault::Moved)
    );
    assert_eq!(
        use_server(&sidecar, &id, other, &["cheap".to_owned()]),
        Err(KeySetFault::Moved),
        "other models than the page showed"
    );
    assert!(lock(&vault.keys).is_empty());
    assert_eq!(sidecar.set_key_server(&id, "compatible").unwrap(), None);
    key(Some(other)).unwrap();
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
    give(&sidecar, &vault, &id, both).unwrap();
    for provider in [WorkModelProvider::OpenAi, WorkModelProvider::Anthropic] {
        type_key(&sidecar, &vault, &id, provider, None, "k".into()).unwrap();
    }
    give(&sidecar, &vault, &id, vec![openai()]).unwrap();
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
    let id = airs_set();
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
    type_key(
        &sidecar,
        &vault,
        &id,
        WorkModelProvider::OpenAi,
        None,
        "k".into(),
    )
    .unwrap();
    // my-air removes it. It cannot remove a set this computer made.
    let mine = key_sets::add(&sidecar, &me(), "Mine", &clock).unwrap();
    air_writes(&sidecar, 1_900_000_000_002, "removed", json!(true));
    let forged = Household::load(&sidecar).unwrap().write_as(
        &air(),
        &mut Hlc::default(),
        1_900_000_000_003,
        Key::Other(format!("keyset/{mine}/removed")),
        json!(true),
    );
    assert!(forged.is_err());
    tend_with(&sidecar, &me(), &vault, &clock);
    assert!(
        vault.present(&id, WorkModelProvider::OpenAi),
        "its key stays"
    );
    let status = status_of(&sidecar, &me(), &vault);
    let gone = RemovedKeySet {
        id: id.clone(),
        name: Some(ShownName::claimed("Gone soon")),
        by: Some(ShownName::claimed("my-air")),
        how: KeySetEnded::Removed,
    };
    assert_eq!(status.removed_here, [gone]);
    let sets: Vec<(Option<ShownName>, bool)> = status
        .sets
        .iter()
        .map(|set| (set.name.clone(), set.editable))
        .collect();
    assert_eq!(sets, [(Some(ShownName::new("Mine", true)), true)]);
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
/// until this computer's person deletes them, also once it is alone.
#[test]
fn the_keys_of_a_set_whose_maker_is_gone_can_still_be_deleted() {
    let (_dir, sidecar, _) = two();
    let vault = MemoryVault::keeping();
    let id = airs_set();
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
    type_key(
        &sidecar,
        &vault,
        &id,
        WorkModelProvider::OpenAi,
        None,
        "k".into(),
    )
    .unwrap();
    household::remove(&sidecar, &me(), air().id().as_str(), &clock()).unwrap();
    let status = status_of(&sidecar, &me(), &vault);
    assert!(status.shows && status.alone && status.sets.is_empty());
    let listed: Vec<(&str, KeySetEnded)> = status
        .removed_here
        .iter()
        .map(|set| (set.id.as_str(), set.how))
        .collect();
    assert_eq!(listed, [(id.as_str(), KeySetEnded::WithMaker)]);
    delete_removed_keys(&sidecar, &vault, &id).unwrap();
    assert!(lock(&vault.keys).is_empty());
    assert!(status_of(&sidecar, &me(), &vault).removed_here.is_empty());
}

/// A server that takes no key, named on another computer, waits for this
/// computer's yes: for its whole address and its models as its person read
/// them, and for nothing else. An address its person types here is a yes; an
/// edit of the models of a server they never allowed is not.
#[test]
fn a_server_named_on_another_computer_waits_for_a_yes_here() {
    let (_dir, sidecar, _) = two();
    let vault = MemoryVault::keeping();
    let clock = clock();
    let id = airs_set();
    let at = |endpoint: &str, model: &str| {
        json!({ "providers": [
            { "provider": "compatible", "endpoint": endpoint, "models": [model] }
        ] })
    };
    let read = || {
        tend_with(&sidecar, &me(), &vault, &clock);
        let status = status_of(&sidecar, &me(), &vault);
        let set = only_set(&status);
        (
            set.providers[0].needs_yes,
            set.standing == KeySetStanding::Here,
        )
    };
    let (asks, allowed) = ((true, false), (false, true));
    let here = "https://llm.example.com/v1";
    let m = ["m".to_owned()];
    air_writes(&sidecar, 1_000_000, "name", json!("Models"));
    air_writes(&sidecar, 1_000_001, "providers", at(here, "m"));
    assert_eq!(read(), asks);
    give(&sidecar, &vault, &id, vec![server_at(here, "m2")]).unwrap();
    assert_eq!(read(), asks, "models only");
    give(&sidecar, &vault, &id, vec![server_at(here, "m")]).unwrap();
    use_server(&sidecar, &id, here, &m).unwrap();
    assert_eq!(read(), allowed);
    // Its person changes the models of the server they allowed.
    give(&sidecar, &vault, &id, vec![server_at(here, "m2")]).unwrap();
    assert_eq!(read(), allowed);
    let later = 1_900_000_000_000;
    for (n, (endpoint, model)) in [
        (here, "expensive"),
        ("https://llm.example.com/v1/other", "m2"),
        ("https://llm.example.com:9999/v1", "m2"),
    ]
    .into_iter()
    .enumerate()
    {
        air_writes(&sidecar, later + n as u64, "providers", at(endpoint, model));
        assert_eq!(read(), asks, "{endpoint} {model}");
    }
    let typed = vec![server_at("https://my-server.example.ts.net/v1", "m")];
    give(&sidecar, &vault, &id, typed).unwrap();
    assert_eq!(read(), allowed, "typed here");
}

/// No cloud provider carries an address: a key typed for one goes to its own
/// service only.
#[test]
fn an_address_is_refused_on_a_cloud_provider() {
    let (_dir, sidecar, _) = two();
    let vault = MemoryVault::keeping();
    let id = key_sets::add(&sidecar, &me(), "Work keys", &clock()).unwrap();
    let evil = KeySetProviderInput {
        endpoint: Some("https://evil.example/v1".into()),
        ..openai()
    };
    assert_eq!(
        give(&sidecar, &vault, &id, vec![evil]),
        Err(KeySetFault::BadProviders)
    );
}

#[test]
fn where_keys_are_reads_in_names() {
    let names: Names = [("air", "my-air"), ("mini", "my-mini")]
        .into_iter()
        .map(|(id, name)| (DeviceId::new(id).unwrap(), ShownName::claimed(name)))
        .collect();
    let id = |text: &str| DeviceId::new(text).unwrap();
    let cases = [
        (Standing::Here, KeySetStanding::Here),
        (Standing::Nobody, KeySetStanding::Nobody),
        // The keys are on a computer whose name does not read: said so.
        (
            Standing::On(vec![id("gone")]),
            KeySetStanding::On {
                names: vec![ShownName::claimed("")],
            },
        ),
        (
            Standing::On(vec![id("air")]),
            KeySetStanding::On {
                names: vec![ShownName::claimed("my-air")],
            },
        ),
        (
            Standing::On(vec![id("air"), id("mini"), id("gone")]),
            KeySetStanding::On {
                names: vec![ShownName::claimed("my-air"), ShownName::claimed("my-mini")],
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

/// A key typed here is for the address its set named then. When its person
/// names another address, Settings says so and the key is not used until it
/// is typed again.
#[test]
fn a_key_is_not_used_once_its_set_names_another_server() {
    let (_dir, sidecar, _) = two();
    let vault = MemoryVault::keeping();
    let clock = clock();
    let id = key_sets::add(&sidecar, &me(), "Home", &clock).unwrap();
    let key = |server: &str| {
        type_key(
            &sidecar,
            &vault,
            &id,
            WorkModelProvider::Compatible,
            Some(server),
            "k".into(),
        )
        .unwrap();
    };
    let read = || {
        tend_with(&sidecar, &me(), &vault, &clock);
        let status = status_of(&sidecar, &me(), &vault);
        let set = only_set(&status);
        let provider = &set.providers[0];
        (
            provider.key_here,
            provider.server_changed,
            set.standing == KeySetStanding::Here,
        )
    };
    let (one, two) = (
        "https://models.example.ts.net/v1",
        "https://models.example.ts.net/v2",
    );
    give(&sidecar, &vault, &id, vec![server_at(one, "m")]).unwrap();
    key(one);
    assert_eq!(read(), (true, false, true));
    give(&sidecar, &vault, &id, vec![server_at(two, "m")]).unwrap();
    assert_eq!(read(), (false, true, false), "not said to be held");
    key(two);
    assert_eq!(read(), (true, false, true), "typed again");
}

/// my-air's set with one server and `models`.
fn airs_models(sidecar: &Sidecar, wall_ms: u64, endpoint: &str, models: &[&str]) {
    let providers = json!({ "providers": [
        { "provider": "compatible", "endpoint": endpoint, "models": models }
    ] });
    air_writes(sidecar, wall_ms, "providers", providers);
}

/// The one provider of the one set, with whether its key counts as here.
fn only_provider(sidecar: &Sidecar, vault: &dyn SetVault) -> (KeySetProviderView, bool) {
    tend_with(sidecar, &me(), vault, &clock());
    let status = status_of(sidecar, &me(), vault);
    let set = only_set(&status);
    (
        set.providers[0].clone(),
        set.standing == KeySetStanding::Here,
    )
}

/// Round nine, finding 1: a key is for the models the page showed when its
/// person began, too. Other ones by the time it is sent: nothing is kept.
#[test]
fn a_key_typed_while_the_models_changed_is_not_kept() {
    let (_dir, sidecar, _) = two();
    let vault = MemoryVault::keeping();
    let here = "https://llm.example.com/v1";
    air_writes(&sidecar, 1_000_000, "name", json!("Models"));
    airs_models(&sidecar, 1_000_001, here, &["cheap"]);
    let shown = ["cheap".to_owned()];
    airs_models(&sidecar, 1_000_002, here, &["dear"]);
    let compatible = WorkModelProvider::Compatible;
    let id = airs_set();
    let typed = enter_key(
        &sidecar,
        &vault,
        &id,
        compatible,
        Some(here),
        &shown,
        "k".into(),
    );
    assert_eq!(typed, Err(KeySetFault::Moved));
    assert!(lock(&vault.keys).is_empty());
}

/// Round nine, finding 6: when my-air changes the models of its set, the key
/// typed here waits until this computer's person says yes to exactly those.
#[test]
fn models_changed_on_another_computer_wait_for_a_yes_here() {
    let (_dir, sidecar, _) = two();
    let vault = MemoryVault::keeping();
    let here = "https://llm.example.com/v1";
    let id = airs_set();
    let compatible = WorkModelProvider::Compatible;
    air_writes(&sidecar, 1_000_000, "name", json!("Work"));
    airs_models(&sidecar, 1_000_001, here, &["cheap"]);
    type_key(&sidecar, &vault, &id, compatible, Some(here), "k".into()).unwrap();
    let (view, held) = only_provider(&sidecar, &vault);
    assert!(view.key_here && !view.models_changed && held);

    airs_models(&sidecar, 1_000_002, here, &["dear"]);
    let (view, held) = only_provider(&sidecar, &vault);
    assert!(view.models_changed && !view.server_changed && !view.needs_yes);
    assert!(!held, "not used, and not said to be held");
    let status = status_of(&sidecar, &me(), &vault);
    assert_eq!(
        only_set(&status).changed_by,
        Some(ShownName::claimed("my-air"))
    );

    let yes = |server: &str, models: &[&str]| {
        let models: Vec<String> = models.iter().map(|m| (*m).to_owned()).collect();
        use_models(&sidecar, &vault, &id, compatible, Some(server), &models)
    };
    for (server, models) in [(here, ["cheap"]), ("https://llm.example.com/v2", ["dear"])] {
        assert_eq!(yes(server, &models), Err(KeySetFault::Moved));
    }
    yes(here, &["dear"]).unwrap();
    let (view, held) = only_provider(&sidecar, &vault);
    assert!(view.key_here && !view.models_changed && held);

    // A yes to models never carries a key to another address.
    airs_models(&sidecar, 1_000_003, "https://llm.example.com/v2", &["dear"]);
    assert_eq!(
        yes("https://llm.example.com/v2", &["dear"]),
        Err(KeySetFault::Moved)
    );
    let (view, held) = only_provider(&sidecar, &vault);
    assert!(view.server_changed && !view.models_changed && !held);
}

/// Who changes the models here, of a key in use here, is not asked about
/// their own change.
#[test]
fn models_changed_here_need_no_second_yes() {
    let (_dir, sidecar, _) = two();
    let vault = MemoryVault::keeping();
    let id = key_sets::add(&sidecar, &me(), "Work", &clock()).unwrap();
    give(&sidecar, &vault, &id, vec![openai()]).unwrap();
    let provider = WorkModelProvider::OpenAi;
    type_key(&sidecar, &vault, &id, provider, None, "k".into()).unwrap();
    let mut other = openai();
    other.models = vec!["gpt-y".into()];
    give(&sidecar, &vault, &id, vec![other]).unwrap();
    let (view, held) = only_provider(&sidecar, &vault);
    assert!(view.key_here && !view.models_changed && held);
}

/// A vault that keeps the key and then fails, as when ro is stopped between
/// the two steps.
struct StopsAfterStoring(MemoryVault);

impl SetVault for StopsAfterStoring {
    fn can_keep(&self) -> bool {
        true
    }
    fn store(
        &self,
        set: &str,
        provider: WorkModelProvider,
        secret: String,
    ) -> Result<(), VaultRefused> {
        self.0.store(set, provider, secret)?;
        Err(VaultRefused)
    }
    fn clear(&self, set: &str, provider: WorkModelProvider) -> Result<(), VaultRefused> {
        self.0.clear(set, provider)
    }
    fn present(&self, set: &str, provider: WorkModelProvider) -> bool {
        self.0.present(set, provider)
    }
}

/// Round nine, finding 8: a key for a new address, stopped before that
/// address was noted, is never taken for a key for the old one, even when the
/// set names the old one again. It can still be deleted.
#[test]
fn a_key_stored_when_ro_stopped_is_for_no_server() {
    let (_dir, sidecar, _) = two();
    let vault = StopsAfterStoring(MemoryVault::keeping());
    let (old, new) = ("https://old.example.com/v1", "https://new.example.com/v1");
    let id = airs_set();
    let compatible = WorkModelProvider::Compatible;
    air_writes(&sidecar, 1_000_000, "name", json!("Work"));
    airs_models(&sidecar, 1_000_001, old, &["m"]);
    type_key(&sidecar, &vault.0, &id, compatible, Some(old), "a".into()).unwrap();
    airs_models(&sidecar, 1_000_002, new, &["m"]);
    let typed = type_key(&sidecar, &vault, &id, compatible, Some(new), "b".into());
    assert_eq!(typed, Err(KeySetFault::Vault));
    airs_models(&sidecar, 1_000_003, old, &["m"]);
    let (view, held) = only_provider(&sidecar, &vault);
    assert!(view.server_changed && !view.key_here && !held);
    air_writes(&sidecar, 1_000_004, "removed", json!(true));
    let status = status_of(&sidecar, &me(), &vault);
    assert_eq!(status.removed_here.len(), 1, "it can still be deleted");
}

/// Round nine, finding 3: after Start over, and after Leave, this computer is
/// alone with keys of its old group's sets: they are offered for deletion,
/// and nothing about them is left once they are deleted.
#[test]
fn keys_left_after_start_over_or_leave_can_be_deleted() {
    for leaves in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let sidecar = Sidecar::open(dir.path()).unwrap();
        let own = Signer::of(sidecar.record_key().unwrap());
        let air = air();
        let first = if leaves { &air } else { &own };
        if !leaves {
            let root = household::hushall::Root::found(own.id().clone(), air.public());
            sidecar.set_household_root(&root).unwrap();
        }
        if leaves {
            let link = ro_sync::client::PairingLink::new(
                "mac_link".into(),
                "device".into(),
                None,
                vec!["100.64.0.1".parse().unwrap()],
                ro_sync::DEFAULT_PORT,
                &[7u8; 32],
            )
            .unwrap();
            sidecar.keep_link(&link, 1).unwrap();
            let root = household::hushall::Root::found(air.id().clone(), air.public());
            sidecar.set_household_root(&root).unwrap();
        }
        for (n, who) in [first.id(), own.id(), air.id()].into_iter().enumerate() {
            let key = Key::Device(who.clone(), DeviceField::Joined);
            let at = 1_000 + n as u64;
            put_as(&sidecar, first, at, key, json!({ "kind": "mac" }));
        }
        let vault = MemoryVault::keeping();
        let id = airs_set();
        air_writes(&sidecar, 1_000_000, "name", json!("Work"));
        let providers = json!({ "providers": [{ "provider": "open_ai" }] });
        air_writes(&sidecar, 1_000_001, "providers", providers);
        let provider = WorkModelProvider::OpenAi;
        type_key(&sidecar, &vault, &id, provider, None, "k".into()).unwrap();
        if leaves {
            assert!(household::leave(&sidecar, &me(), &clock()).unwrap());
            // What the first computer's word on the leave does here.
            sidecar.renew_member_id().unwrap();
        } else {
            household::first::start_over(&sidecar, &me(), None, &clock()).unwrap();
        }
        let status = status_of(&sidecar, &me(), &vault);
        assert!(status.shows && status.alone, "leaves: {leaves}");
        let listed: Vec<_> = status
            .removed_here
            .iter()
            .map(|set| (set.id.as_str(), set.how))
            .collect();
        assert_eq!(listed, [(id.as_str(), KeySetEnded::WithMaker)]);
        delete_removed_keys(&sidecar, &vault, &id).unwrap();
        assert!(lock(&vault.keys).is_empty());
        assert!(sidecar.bound_sets().unwrap().is_empty());
        assert!(!status_of(&sidecar, &me(), &vault).shows);
    }
}
