use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use ro_core::protection::{Choice, ProtectionOption, RoomProtection};
use ro_core::spaces::SpaceLook;

use super::*;
use crate::library::tests::id;
use crate::library::{LibLoginSet, LibraryHost, QueuedOp};

fn item(n: u32, url: &str) -> LibItem {
    LibItem {
        id: id(n),
        url: url.into(),
        title: format!("Title {n}"),
        folder: None,
    }
}

fn room(n: u32, name: &str, essentials: Vec<LibItem>, pinned: Vec<LibItem>) -> LibSpace {
    LibSpace {
        id: id(n),
        name: name.into(),
        look: SpaceLook::default(),
        login: None,
        protection: RoomProtection::default(),
        essentials,
        pinned,
    }
}

fn names(library: &Library) -> Vec<&str> {
    library
        .spaces
        .iter()
        .map(|space| space.name.as_str())
        .collect()
}

/// The keeper's rooms: Work (Essentials 11, 12; kept 13) and Home
/// (Essential 21), with sign-in sets taken.
fn keeper_rooms() -> Library {
    Library {
        logins: Some(Vec::new()),
        protection_options: Some(
            ProtectionOption::ALL
                .iter()
                .map(|option| option.as_str().to_owned())
                .collect(),
        ),
        ..crate::library::tests::library()
    }
}

/// This computer's own rooms: Desk (Essential 51) and Garden (kept 61).
fn own_rooms() -> Library {
    Library {
        spaces: vec![
            room(50, "Desk", vec![item(51, "https://desk.example/")], vec![]),
            room(
                60,
                "Garden",
                vec![],
                vec![item(61, "https://garden.example/")],
            ),
        ],
        logins: Some(Vec::new()),
        ..Library::default()
    }
}

/// Applies `ops` to `library` one by one, as the keeper would.
fn applied(mut library: Library, ops: &[Op]) -> Library {
    for op in ops {
        let careful = library.settings.careful_deletes;
        assert_eq!(
            apply(&mut library, op, careful, None).outcome,
            Outcome::Applied,
            "{op:?}"
        );
    }
    library
}

fn same_rooms(a: &Library, b: &Library) -> bool {
    a.spaces == b.spaces && a.login_sets() == b.login_sets()
}

#[test]
fn the_edits_between_two_libraries_turn_one_into_the_other() {
    let was = keeper_rooms();
    let none = HashSet::new();
    let mut cases: Vec<(&str, Library, usize)> = Vec::new();
    let mut renamed = was.clone();
    renamed.spaces[0].name = "Office".into();
    cases.push(("rename", renamed, 1));
    let mut looked = was.clone();
    looked.spaces[1].look = SpaceLook {
        color: 3,
        ..SpaceLook::default()
    };
    cases.push(("look", looked, 1));
    let mut added = was.clone();
    added.spaces.insert(
        1,
        room(3, "Trips", vec![item(31, "https://trips.example/")], vec![]),
    );
    cases.push(("new room with a page, between", added, 3));
    let mut reordered = was.clone();
    reordered.spaces.reverse();
    cases.push(("order", reordered, 1));
    let mut deleted = was.clone();
    deleted.spaces.remove(1);
    cases.push(("room deleted", deleted, 1));
    let mut page = was.clone();
    page.spaces[1]
        .pinned
        .push(item(22, "https://recipes.example/"));
    cases.push(("page kept", page, 1));
    let mut gone = was.clone();
    gone.spaces[0].essentials.remove(0);
    cases.push(("page closed", gone, 1));
    let mut moved = was.clone();
    let wiki = moved.spaces[0].pinned.remove(0);
    moved.spaces[1].essentials.insert(0, wiki);
    cases.push(("page moved to another room", moved, 1));
    let mut swapped = was.clone();
    swapped.spaces[0].essentials.reverse();
    cases.push(("pages swapped", swapped, 1));
    let mut sets = was.clone();
    sets.logins = Some(vec![LibLoginSet {
        id: id(90),
        name: "Bank".into(),
    }]);
    sets.spaces[1].login = Some(id(90));
    cases.push(("a set made and used", sets.clone(), 2));
    let mut protected = was.clone();
    protected.spaces[0]
        .protection
        .set(ProtectionOption::Strict, Choice::On);
    cases.push(("protection", protected, 1));
    for (name, now, count) in cases {
        let ops = ops_between(&was, &now, &none);
        assert_eq!(ops.len(), count, "{name}: {ops:?}");
        assert!(
            same_rooms(&applied(was.clone(), &ops), &now),
            "{name}: {ops:?}"
        );
        assert!(ops_between(&now, &now, &none).is_empty(), "{name}: nothing");
    }
    // A set renamed, then deleted once no room uses it.
    let mut renamed_set = sets.clone();
    renamed_set.logins = Some(vec![LibLoginSet {
        id: id(90),
        name: "Money".into(),
    }]);
    let ops = ops_between(&sets, &renamed_set, &none);
    assert!(matches!(ops.as_slice(), [Op::LoginSetRename { .. }]));
    let ops = ops_between(&sets, &was, &none);
    assert!(same_rooms(&applied(sets.clone(), &ops), &was), "{ops:?}");
    assert!(matches!(ops.last(), Some(Op::LoginSetDelete { .. })));
}

#[test]
fn a_page_that_became_an_open_tab_leaves_as_the_phone_sends_it() {
    let was = keeper_rooms();
    let mut now = was.clone();
    now.spaces[0].essentials.remove(0);
    let mail = id(11);
    let open = HashSet::from([mail.as_str()]);
    let ops = ops_between(&was, &now, &open);
    assert_eq!(
        ops,
        [Op::ItemMove {
            id: id(11),
            space: id(1),
            section: Section::Open,
            before: None,
            expect_space: id(1),
        }]
    );
}

/// A tiny seeded generator: the same seed, the same edits.
struct Seeded(u64);

impl Seeded {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(n.max(1)).unwrap()).unwrap()
    }
}

#[test]
fn any_mix_of_moves_adds_closes_and_renames_round_trips() {
    let urls = |n: u32| format!("https://page{n}.example/");
    for seed in 1..=300u64 {
        let mut rng = Seeded(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let was = keeper_rooms();
        let mut now = was.clone();
        let mut next = 100u32;
        for _ in 0..1 + rng.below(8) {
            let rooms = now.spaces.len();
            match rng.below(6) {
                0 if rooms > 1 => {
                    let from = rng.below(rooms);
                    let space = now.spaces.remove(from);
                    let to = rng.below(rooms);
                    now.spaces.insert(to, space);
                }
                1 => {
                    let at = rng.below(rooms);
                    next += 1;
                    let list = if rng.below(2) == 0 {
                        &mut now.spaces[at].essentials
                    } else {
                        &mut now.spaces[at].pinned
                    };
                    let place = rng.below(list.len() + 1);
                    list.insert(place, item(next, &urls(next)));
                }
                2 => {
                    let at = rng.below(rooms);
                    let list = &mut now.spaces[at].essentials;
                    if !list.is_empty() {
                        let gone = rng.below(list.len());
                        list.remove(gone);
                    }
                }
                3 => {
                    let (from, to) = (rng.below(rooms), rng.below(rooms));
                    if let Some(page) = now.spaces[from].essentials.pop() {
                        let place = rng.below(now.spaces[to].pinned.len() + 1);
                        now.spaces[to].pinned.insert(place, page);
                    }
                }
                4 => {
                    let at = rng.below(rooms);
                    now.spaces[at].name = format!("Room {seed}");
                }
                _ => {
                    next += 1;
                    let place = rng.below(rooms + 1);
                    now.spaces.insert(
                        place,
                        room(next, "New", vec![item(next + 500, &urls(next))], vec![]),
                    );
                }
            }
        }
        let ops = ops_between(&was, &now, &HashSet::new());
        assert!(
            same_rooms(&applied(was.clone(), &ops), &now),
            "seed {seed}: {ops:?}"
        );
    }
}

/// The browser of the computer that follows: its rooms and open tabs.
struct Browser {
    shows: Mutex<(Library, Vec<OpenTab>)>,
}

impl Browser {
    fn new(rooms: Library, open: Vec<OpenTab>) -> Self {
        Self {
            shows: Mutex::new((rooms, open)),
        }
    }

    fn rooms(&self) -> Library {
        self.shows.lock().unwrap().0.clone()
    }

    fn open(&self) -> Vec<OpenTab> {
        self.shows.lock().unwrap().1.clone()
    }

    /// The person changes the rooms here.
    fn change(&self, change: impl FnOnce(&mut Library)) {
        change(&mut self.shows.lock().unwrap().0);
    }
}

impl FollowHost for Browser {
    fn read(&self) -> Result<(Library, Vec<OpenTab>), HostError> {
        Ok(self.shows.lock().unwrap().clone())
    }

    fn show(&self, settle: Settle) -> Result<bool, HostError> {
        let mut shows = self.shows.lock().unwrap();
        let next = settle(&shows.0, &shows.1);
        *shows = next;
        Ok(true)
    }
}

/// The keeper, in process: its browser and its sync file, answered by the
/// hub as the listener would.
struct Keeper {
    _dir: tempfile::TempDir,
    sidecar: crate::sidecar::Sidecar,
    host: crate::test_support::MemoryHost,
    device: String,
    asleep: bool,
}

const NOW: i64 = 1_800_000_000;

impl Keeper {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let sidecar = crate::sidecar::Sidecar::open(dir.path()).unwrap();
        let device = sidecar.add_device("Air", 1).unwrap().id;
        Self {
            _dir: dir,
            sidecar,
            host: crate::test_support::MemoryHost::new(keeper_rooms(), Vec::new()),
            device,
            asleep: false,
        }
    }

    fn exchange(&self, state: &Arc<Mutex<Following>>) -> Result<(), SyncError> {
        exchange_by(state, NOW, 0, |library, _| self.answer(library))
    }

    /// The keeper's answer to one state request, in process.
    fn answer(&self, library: &mut PhoneLibrary) -> Result<StateSync, SyncError> {
        if self.asleep {
            return Err(SyncError::Unreachable);
        }
        let mut transport = InProcess { keeper: self };
        client::run_state(
            &self.sidecar.mac_id().unwrap(),
            &self.device,
            library,
            None,
            Introduction {
                kind: Some("Mac"),
                name: None,
            },
            &[],
            &mut transport,
        )
    }

    fn round(&self, state: &Arc<Mutex<Following>>, browser: &Browser) -> Result<(), SyncError> {
        settle(state, browser).unwrap();
        let exchanged = self.exchange(state);
        settle(state, browser).unwrap();
        exchanged
    }
}

struct InProcess<'a> {
    keeper: &'a Keeper,
}

impl client::StateTransport for InProcess<'_> {
    fn state(
        &mut self,
        request: &crate::wire::StateRequest,
    ) -> Result<Option<crate::wire::StateResponse>, SyncError> {
        let request = crate::wire::decode(&crate::wire::encode(request)?)?;
        let exchange = crate::hub::handle_state(
            &self.keeper.host,
            &self.keeper.sidecar,
            &self.keeper.device,
            request,
            NOW,
        )
        .map_err(|_| SyncError::MacFailed(500))?;
        Ok(Some(crate::wire::decode(&crate::wire::encode(
            &exchange.response,
        )?)?))
    }
}

fn following(keeper: &Keeper, browser: &Browser) -> Arc<Mutex<Following>> {
    let state = Arc::new(Mutex::new(Following::default()));
    start(&state, browser, &keeper.sidecar.mac_id().unwrap()).unwrap();
    state
}

#[test]
fn the_keepers_rooms_show_first_and_this_computers_own_stay_as_they_are() {
    let keeper = Keeper::new();
    let browser = Browser::new(own_rooms(), Vec::new());
    let state = following(&keeper, &browser);
    assert_eq!(names(&browser.rooms()), ["Desk", "Garden"], "nothing yet");
    keeper.round(&state, &browser).unwrap();
    assert_eq!(names(&browser.rooms()), ["Work", "Home", "Desk", "Garden"]);
    assert_eq!(
        browser.rooms().spaces[2],
        own_rooms().spaces[0],
        "untouched"
    );
    assert_eq!(state.lock().unwrap().own_rooms, [id(50), id(60)]);
    // An own room the person moves first stays first; the keeper's rooms
    // keep their place after it.
    browser.change(|rooms| {
        let garden = rooms.spaces.remove(3);
        rooms.spaces.insert(0, garden);
    });
    keeper.round(&state, &browser).unwrap();
    assert_eq!(names(&browser.rooms()), ["Garden", "Work", "Home", "Desk"]);
    assert_eq!(
        names(&keeper.host.library()),
        ["Work", "Home"],
        "never sent"
    );
    assert_eq!(state.lock().unwrap().pending(), 0);
}

#[test]
fn edits_here_wait_while_the_keeper_sleeps_and_go_when_it_wakes() {
    let mut keeper = Keeper::new();
    let browser = Browser::new(own_rooms(), Vec::new());
    let state = following(&keeper, &browser);
    keeper.round(&state, &browser).unwrap();

    keeper.asleep = true;
    browser.change(|rooms| {
        rooms.spaces[0].name = "Office".into();
        rooms.spaces[1]
            .pinned
            .push(item(23, "https://recipes.example/"));
        rooms.spaces[0].essentials.remove(1);
    });
    assert!(matches!(
        keeper.round(&state, &browser),
        Err(SyncError::Unreachable)
    ));
    {
        let following = state.lock().unwrap();
        assert_eq!(following.pending(), 3, "three changes wait");
        assert_eq!(following.reach, Reach::Unreachable);
    }
    assert_eq!(
        names(&browser.rooms()),
        ["Office", "Home", "Desk", "Garden"],
        "the edits show here at once"
    );
    // Meanwhile the keeper's own person adds a page.
    keeper
        .host
        .apply(
            &Op::ItemAdd {
                id: id(14),
                space: id(1),
                section: Section::Pinned,
                url: "https://plan.example/".into(),
                title: "Plan".into(),
                before: None,
                folder: None,
            },
            false,
        )
        .unwrap();

    keeper.asleep = false;
    keeper.round(&state, &browser).unwrap();
    let theirs = keeper.host.library();
    assert_eq!(names(&theirs), ["Office", "Home"]);
    assert_eq!(state.lock().unwrap().pending(), 0);
    assert_eq!(state.lock().unwrap().reach, Reach::Ok);
    let here = browser.rooms();
    assert_eq!(&here.spaces[..2], theirs.spaces.as_slice(), "converged");
    assert_eq!(&here.spaces[2..], own_rooms().spaces.as_slice());
}

#[test]
fn a_room_of_this_computer_is_shared_as_a_copy_and_goes_here_only_once_taken() {
    let mut keeper = Keeper::new();
    let open = vec![OpenTab {
        space: id(50),
        item: item(55, "https://reading.example/"),
    }];
    let browser = Browser::new(own_rooms(), open);
    let state = following(&keeper, &browser);
    keeper.round(&state, &browser).unwrap();

    keeper.asleep = true;
    let copy = share(&state, &browser, &id(50)).unwrap();
    assert_ne!(copy, id(50), "the copy has an id of its own");
    assert_eq!(share(&state, &browser, &id(50)), Err(ShareError::Waiting));
    assert_eq!(
        share(&state, &browser, &id(1)),
        Err(ShareError::NotOwn),
        "a room of the keeper's is not this computer's to share"
    );
    let _ = keeper.round(&state, &browser);
    assert_eq!(
        names(&browser.rooms()),
        ["Work", "Home", "Desk", "Garden"],
        "while the keeper sleeps the room stays, and no copy shows"
    );
    {
        let following = state.lock().unwrap();
        let ops: Vec<&Op> = following.library.queue.iter().map(|q| &q.op).collect();
        assert!(
            matches!(ops.as_slice(), [Op::SpaceCreate { id, name, .. }] if *id == copy && name == "Desk"),
            "the room goes first: {ops:?}"
        );
        let [Op::ItemAdd {
            id: page,
            url,
            space,
            ..
        }] = following.shares[0].pages.as_slice()
        else {
            panic!("its page waits for the room");
        };
        assert_ne!(*page, id(51), "under an id of its own");
        assert_eq!((url.as_str(), space), ("https://desk.example/", &copy));
        assert_eq!(following.shares[0].state, ShareState::Waiting);
    }

    keeper.asleep = false;
    keeper.round(&state, &browser).unwrap();
    assert_eq!(
        names(&browser.rooms()),
        ["Work", "Home", "Desk", "Garden"],
        "the room is in; its page goes next, and the room here waits for it"
    );
    assert_eq!(state.lock().unwrap().shares[0].state, ShareState::Waiting);
    keeper.round(&state, &browser).unwrap();
    let theirs = keeper.host.library();
    assert_eq!(names(&theirs), ["Work", "Home", "Desk"]);
    assert!(
        keeper.host.open().is_empty(),
        "open tabs stay on this computer"
    );
    assert_eq!(names(&browser.rooms()), ["Work", "Home", "Desk", "Garden"]);
    assert_eq!(
        browser.rooms().spaces[2].id,
        copy,
        "the copy took its place"
    );
    assert_eq!(browser.open()[0].space, copy, "its open tab went with it");
    let following = state.lock().unwrap();
    assert_eq!(following.shares[0].state, ShareState::Shared);
    assert_eq!(following.own_rooms, [id(60)]);
}

#[test]
fn a_copy_the_keeper_does_not_take_leaves_the_room_here() {
    let keeper = Keeper::new();
    let browser = Browser::new(own_rooms(), Vec::new());
    let state = following(&keeper, &browser);
    keeper.round(&state, &browser).unwrap();
    share(&state, &browser, &id(60)).unwrap();
    // The keeper fills up before the copy arrives.
    {
        let mut held = keeper.host.state.lock().unwrap();
        let mut n = 1000;
        while held.0.spaces.len() < crate::library::MAX_LIBRARY_SPACES {
            n += 1;
            held.0.spaces.push(room(n, "Full", Vec::new(), Vec::new()));
        }
    }
    keeper.round(&state, &browser).unwrap();
    let following = state.lock().unwrap();
    assert_eq!(following.shares[0].state, ShareState::Declined);
    assert!(following.own_rooms.contains(&id(60)));
    assert!(browser
        .rooms()
        .spaces
        .iter()
        .any(|space| space.id == id(60)));
}

#[test]
fn turning_it_off_returns_to_this_computers_rooms_with_nothing_lost() {
    let mut keeper = Keeper::new();
    let browser = Browser::new(own_rooms(), Vec::new());
    let state = following(&keeper, &browser);
    keeper.round(&state, &browser).unwrap();
    browser.change(|rooms| {
        rooms.logins = Some(vec![LibLoginSet {
            id: id(91),
            name: "Bank".into(),
        }]);
    });
    keeper.round(&state, &browser).unwrap();
    {
        let mut shows = browser.shows.lock().unwrap();
        shows.1.push(OpenTab {
            space: id(1),
            item: item(70, "https://open.example/"),
        });
    }
    keeper.asleep = true;
    browser.change(|rooms| rooms.spaces[1].name = "House".into());
    stop(&state, &browser).unwrap();
    assert_eq!(names(&browser.rooms()), ["Desk", "Garden"]);
    assert_eq!(browser.rooms().spaces, own_rooms().spaces, "untouched");
    assert_eq!(
        browser.open()[0].space,
        id(50),
        "an open tab moves to this computer's first room"
    );
    assert_eq!(browser.rooms().login_sets().len(), 1, "no set signs out");
    let following = state.lock().unwrap().clone();
    assert!(!following.on);
    assert_eq!(following.pending(), 1, "the rename waits for next time");
    drop(following);

    // Off: nothing is sent, and the browser is left alone.
    keeper.asleep = false;
    keeper.round(&state, &browser).unwrap();
    assert_eq!(names(&keeper.host.library()), ["Work", "Home"]);
    assert_eq!(names(&browser.rooms()), ["Desk", "Garden"]);

    // On again: the waiting rename goes, and the rooms come back.
    start(&state, &browser, &keeper.sidecar.mac_id().unwrap()).unwrap();
    keeper.round(&state, &browser).unwrap();
    assert_eq!(names(&keeper.host.library()), ["Work", "House"]);
    assert_eq!(names(&browser.rooms()), ["Work", "House", "Desk", "Garden"]);
}

#[test]
fn a_keeper_whose_clock_is_off_is_asked_again_by_its_signed_time() {
    let keeper = Keeper::new();
    let browser = Browser::new(own_rooms(), Vec::new());
    let state = following(&keeper, &browser);
    // The keeper's clock is ten minutes ahead: it refuses the first request
    // with its time, signed, and takes the one stamped by it.
    let mut stamped = Vec::new();
    exchange_by(&state, NOW, 0, |library, offset| {
        stamped.push(offset);
        if offset == 600 {
            keeper.answer(library)
        } else {
            Err(SyncError::Clock { now: NOW + 600 })
        }
    })
    .unwrap();
    assert_eq!(stamped, [0, 600]);
    assert_eq!(state.lock().unwrap().reach, Reach::Ok);
    settle(&state, &browser).unwrap();
    assert_eq!(names(&browser.rooms()), ["Work", "Home", "Desk", "Garden"]);

    // Refused twice: the clock is the matter, not this computer. It never
    // reads as "no longer lets this computer in".
    let mut asked = 0;
    let answer = exchange_by(&state, NOW, 0, |_, _| {
        asked += 1;
        Err(SyncError::Clock { now: NOW + 600 })
    });
    assert!(matches!(answer, Err(SyncError::Clock { .. })));
    assert_eq!(asked, 2, "asked once more, then not again");
    assert_eq!(state.lock().unwrap().reach, Reach::Failed);
}

#[test]
fn a_page_the_keepers_rooms_cannot_hold_stays_only_on_this_computer() {
    let keeper = Keeper::new();
    let browser = Browser::new(own_rooms(), Vec::new());
    let state = following(&keeper, &browser);
    keeper.round(&state, &browser).unwrap();
    // The person keeps a file of this computer as an Essential in Work,
    // between Mail and Docs, and a web page after it.
    let file = item(70, "file:///Users/me/notes.html");
    browser.change(|rooms| {
        rooms.spaces[0].essentials.insert(1, file.clone());
        rooms.spaces[0]
            .essentials
            .push(item(71, "https://later.example/"));
    });
    keeper.round(&state, &browser).unwrap();
    let work = |library: &Library| {
        library.spaces[0]
            .essentials
            .iter()
            .map(|page| page.url.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        work(&browser.rooms()),
        [
            "https://mail.example/",
            "file:///Users/me/notes.html",
            "https://docs.example/",
            "https://later.example/"
        ],
        "it stays where the person put it"
    );
    assert_eq!(
        work(&keeper.host.library()),
        [
            "https://mail.example/",
            "https://docs.example/",
            "https://later.example/"
        ],
        "the web page goes; the file never does"
    );
    assert_eq!(state.lock().unwrap().pending(), 0, "nothing waits for it");
    assert_eq!(state.lock().unwrap().pages_only_here(&browser.rooms()), 1);

    // The keeper changes the room: the page here stays.
    keeper.host.state.lock().unwrap().0.spaces[0].name = "Job".into();
    keeper.round(&state, &browser).unwrap();
    assert_eq!(names(&browser.rooms())[0], "Job");
    assert!(browser.rooms().spaces[0].essentials.contains(&file));

    // Off: the keeper's rooms leave, and the page is not lost: it is open
    // in this computer's first room.
    stop(&state, &browser).unwrap();
    assert_eq!(names(&browser.rooms()), ["Desk", "Garden"]);
    assert!(browser
        .open()
        .iter()
        .any(|tab| tab.space == id(50) && tab.item == file));
}

#[test]
fn turning_it_off_with_no_room_of_its_own_keeps_the_rooms_as_its_own() {
    let keeper = Keeper::new();
    let browser = Browser::new(
        Library {
            logins: Some(Vec::new()),
            ..Library::default()
        },
        Vec::new(),
    );
    let state = following(&keeper, &browser);
    keeper.round(&state, &browser).unwrap();
    browser.change(|rooms| rooms.spaces[1].name = "House".into());
    let mut keeper = keeper;
    keeper.asleep = true;
    let _ = keeper.round(&state, &browser);
    assert_eq!(state.lock().unwrap().pending(), 1);

    // As Start over does: what shows stays, now this computer's own, and
    // the keeper is forgotten here, with what waited for it.
    stop(&state, &browser).unwrap();
    assert_eq!(names(&browser.rooms()), ["Work", "House"]);
    assert_eq!(*state.lock().unwrap(), Following::default());

    // On again later: each room shows once, never twice under one id.
    keeper.asleep = false;
    start(&state, &browser, &keeper.sidecar.mac_id().unwrap()).unwrap();
    keeper.round(&state, &browser).unwrap();
    let shown = browser.rooms();
    assert_eq!(names(&shown), ["Work", "Home"], "the keeper's rooms");
    let ids: HashSet<&str> = shown.spaces.iter().map(|space| space.id.as_str()).collect();
    assert_eq!(ids.len(), shown.spaces.len());
}

#[test]
fn what_is_kept_reads_back_and_a_file_that_does_not_read_starts_over() {
    let mut following = Following {
        on: true,
        keeper: Some("studio".into()),
        own_rooms: vec![id(50)],
        ..Following::default()
    };
    following.library.queue.push(QueuedOp {
        id: id(1),
        op: Op::SetCarefulDeletes { careful: true },
    });
    let json = following.to_json().unwrap();
    assert_eq!(Following::from_json(Some(&json)), following);
    assert_eq!(Following::from_json(Some("{}")), Following::default());
    assert_eq!(Following::from_json(Some("not json")), Following::default());
    assert_eq!(Following::from_json(None), Following::default());
    // A newer build's field is read past.
    let newer = json.replacen('{', r#"{"later":1,"#, 1);
    assert_eq!(Following::from_json(Some(&newer)), following);
}

#[test]
fn an_answer_taken_after_an_exchange_keeps_the_edits_made_meanwhile() {
    let mut library = PhoneLibrary::default();
    library
        .edit(Op::SetCarefulDeletes { careful: true })
        .unwrap();
    let sent = library.queued_ids();
    let mut answered = library.clone();
    answered.queue.clear();
    answered.version = Some("v2".into());
    library
        .edit(Op::SpaceCreate {
            id: id(9),
            name: "Trips".into(),
            look: SpaceLook::default(),
            before: None,
            login: None,
        })
        .unwrap();
    library.take_answer(answered, &sent, &[]);
    assert_eq!(library.version.as_deref(), Some("v2"));
    assert_eq!(library.queue.len(), 1, "only the edit made meanwhile");
    assert!(matches!(library.queue[0].op, Op::SpaceCreate { .. }));
}

/// Two computers on loopback: Studio keeps the rooms behind the real
/// listener; Air joins it by link and code, then follows its rooms.
#[cfg(target_os = "macos")]
mod loopback {
    use super::*;
    use crate::household::{check_join, model_word, JoinCheck};
    use crate::server::{serve_fixed_household, FixedServer};
    use crate::sidecar::Sidecar;
    use crate::test_support::{store_with_profile, MemoryHost};
    use crate::SharedStore;

    struct Studio {
        dir: tempfile::TempDir,
        store: SharedStore,
        host: Arc<MemoryHost>,
        sidecar: Sidecar,
    }

    impl Studio {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            Self {
                sidecar: Sidecar::open(dir.path()).unwrap(),
                store: store_with_profile().0,
                host: Arc::new(MemoryHost::new(keeper_rooms(), Vec::new())),
                dir,
            }
        }

        /// Its listener, on a new loopback port each time it wakes.
        fn listen(&self) -> FixedServer {
            serve_fixed_household(
                Arc::clone(&self.store),
                self.dir.path(),
                "127.0.0.1:0".parse().unwrap(),
                Some(Arc::clone(&self.host) as Arc<dyn crate::library::LibraryHost>),
            )
            .unwrap()
        }

        fn link_to(&self, server: &FixedServer, device: &str, secret: &[u8]) -> PairingLink {
            PairingLink::new(
                self.sidecar.mac_id().unwrap(),
                device.to_owned(),
                None,
                vec![server.local_addr().ip()],
                server.local_addr().port(),
                secret,
            )
            .unwrap()
        }
    }

    /// Air joins Studio as piece 3 built it: a link, one code on both
    /// screens, Allow on Studio. Gives the link Air keeps.
    fn join(studio: &Studio, server: &FixedServer, air: &Sidecar) -> PairingLink {
        let now = crate::auth::now_unix();
        let made = studio.sidecar.add_pending_device("Air", now).unwrap();
        let link = studio.link_to(server, &made.id, &made.secret);
        let share = client::new_share().unwrap();
        let asked = client::ask_to_link(&link, &share, Some(model_word("mac"))).unwrap();
        studio.sidecar.approve(&made.id, now).unwrap();
        let linked = link.linked(&share, &asked.value);
        assert!(matches!(
            check_join(air, &linked, now, false).unwrap(),
            JoinCheck::Joined { .. }
        ));
        air.kept_links().unwrap().remove(0).link
    }

    fn round(
        state: &Arc<Mutex<Following>>,
        browser: &Browser,
        link: &PairingLink,
    ) -> Result<(), SyncError> {
        super::super::round(
            state,
            browser,
            link,
            0,
            Some("Mac"),
            crate::auth::now_unix(),
        )
    }

    #[test]
    fn a_computer_whose_clock_is_ten_minutes_off_still_uses_the_keepers_rooms() {
        let studio = Studio::new();
        let server = studio.listen();
        let air_dir = tempfile::tempdir().unwrap();
        let air = Sidecar::open(air_dir.path()).unwrap();
        let kept = join(&studio, &server, &air);
        let browser = Browser::new(own_rooms(), Vec::new());
        let state = Arc::new(Mutex::new(Following::default()));
        start(&state, &browser, &kept.mac_id).unwrap();
        // Air stamps ten minutes behind Studio and has not learned it yet.
        super::super::round(
            &state,
            &browser,
            &kept,
            -600,
            Some("Mac"),
            crate::auth::now_unix(),
        )
        .unwrap();
        assert_eq!(state.lock().unwrap().reach, Reach::Ok);
        assert_eq!(names(&browser.rooms()), ["Work", "Home", "Desk", "Garden"]);
    }

    #[test]
    fn a_computer_that_joined_uses_the_keepers_rooms_edits_while_it_sleeps_shares_and_turns_off() {
        let studio = Studio::new();
        let server = studio.listen();
        let air_dir = tempfile::tempdir().unwrap();
        let air = Sidecar::open(air_dir.path()).unwrap();
        let kept = join(&studio, &server, &air);

        // Air keeps its own rooms until its person chooses Studio's.
        let browser = Browser::new(own_rooms(), Vec::new());
        let state = Arc::new(Mutex::new(Following::from_json(
            air.followed().unwrap().as_deref(),
        )));
        start(&state, &browser, &kept.mac_id).unwrap();
        round(&state, &browser, &kept).unwrap();
        assert_eq!(names(&browser.rooms()), ["Work", "Home", "Desk", "Garden"]);
        air.set_followed(&state.lock().unwrap().to_json().unwrap())
            .unwrap();

        // Studio sleeps: Air's edit waits, and shows at once.
        drop(server);
        browser.change(|rooms| rooms.spaces[0].name = "Office".into());
        assert!(matches!(
            round(&state, &browser, &kept),
            Err(SyncError::Unreachable)
        ));
        assert_eq!(state.lock().unwrap().pending(), 1);
        assert_eq!(names(&studio.host.library()), ["Work", "Home"]);

        // Studio wakes (here on another port): the edit goes, both agree.
        let server = studio.listen();
        let kept = studio.link_to(&server, &kept.device_id, kept.secret());
        round(&state, &browser, &kept).unwrap();
        assert_eq!(names(&studio.host.library()), ["Office", "Home"]);
        assert_eq!(state.lock().unwrap().pending(), 0);
        assert_eq!(
            &browser.rooms().spaces[..2],
            studio.host.library().spaces.as_slice()
        );

        // Air shares its Desk: a copy goes; the Desk here goes once it is in.
        let copy = share(&state, &browser, &id(50)).unwrap();
        round(&state, &browser, &kept).unwrap();
        round(&state, &browser, &kept).unwrap();
        let theirs = studio.host.library();
        assert_eq!(names(&theirs), ["Office", "Home", "Desk"]);
        assert_eq!(theirs.spaces[2].id, copy);
        assert_eq!(theirs.spaces[2].essentials[0].url, "https://desk.example/");
        assert_eq!(
            names(&browser.rooms()),
            ["Office", "Home", "Desk", "Garden"]
        );
        assert!(browser
            .rooms()
            .spaces
            .iter()
            .all(|space| space.id != id(50)));

        // Off: Air shows its own rooms again; Studio keeps everything.
        stop(&state, &browser).unwrap();
        assert_eq!(names(&browser.rooms()), ["Garden"]);
        assert_eq!(names(&studio.host.library()), ["Office", "Home", "Desk"]);
        air.set_followed(&state.lock().unwrap().to_json().unwrap())
            .unwrap();
        let saved = Following::from_json(air.followed().unwrap().as_deref());
        assert!(!saved.on);
        assert_eq!(saved.keeper.as_deref(), Some(kept.mac_id.as_str()));
    }
}
