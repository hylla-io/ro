//! Fork: the applet stage. The shell gives the desktop's applet views the
//! room they ask for: `Whole` takes every page off the stage, `Panes` lays
//! the web split tree out inside up to three applet panes.

use super::*;
use crate::shell::applet_stage::{
    AppletEdge, AppletLayout, AppletPane, AppletStage, APPLET_GAP, MAX_APPLET_PANES,
    MAX_SIDE_RATIO, MIN_PANE_HEIGHT, MIN_SIDE_RATIO, MIN_SIDE_WIDTH,
};

fn last_region(engine: &FakeEngine) -> Option<Rect> {
    engine
        .layout_regions
        .lock()
        .unwrap()
        .last()
        .copied()
        .flatten()
}

fn stage(shell: &mut Shell, stage: AppletStage) {
    shell.handle(Command::AppletStageSet {
        stage,
        focus_page: false,
    });
}

fn focus_calls(engine: &FakeEngine) -> Vec<String> {
    engine
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|call| call.starts_with("focus "))
        .cloned()
        .collect()
}

fn region() -> Rect {
    Rect::new(100.0, 10.0, 1000.0, 700.0)
}

fn pane(name: &str, edge: AppletEdge, ratio: f64) -> AppletPane {
    AppletPane {
        name: name.into(),
        edge,
        ratio,
    }
}

fn panes(list: &[(&str, AppletEdge, f64)]) -> AppletStage {
    AppletStage::Panes(
        list.iter()
            .map(|(name, edge, ratio)| pane(name, *edge, *ratio))
            .collect(),
    )
}

fn one(edge: AppletEdge, ratio: f64) -> AppletStage {
    panes(&[("lara", edge, ratio)])
}

fn side(right: bool, ratio: f64, focus_page: bool) -> Command {
    let edge = if right { "right" } else { "left" };
    Command::applet_stage_panes([("lara".to_owned(), edge, ratio)], focus_page)
}

#[test]
fn no_stage_leaves_the_content_region_to_pages() {
    let regions = AppletStage::None.regions(region(), 8.0);
    assert_eq!(regions.pages, Some(region()));
    assert!(regions.panes.is_empty());
    assert_eq!(regions.whole, None);
}

#[test]
fn the_whole_stage_gives_the_applet_everything() {
    let regions = AppletStage::Whole.regions(region(), 8.0);
    assert_eq!(regions.pages, None);
    assert_eq!(regions.whole, Some(region()));
    assert!(AppletStage::Whole.hides_pages());
    assert!(!AppletStage::None.hides_pages());
    assert!(!one(AppletEdge::Left, 0.5).hides_pages());
}

#[test]
fn one_pane_splits_the_region_at_any_edge() {
    // (edge, ratio, applet rect, pages rect) in a 1000 by 700 region with an
    // 8 point gap: 992 points to share across, 692 down.
    let cases = [
        (
            AppletEdge::Left,
            0.5,
            Rect::new(100.0, 10.0, 496.0, 700.0),
            Rect::new(604.0, 10.0, 496.0, 700.0),
        ),
        (
            AppletEdge::Right,
            0.5,
            Rect::new(604.0, 10.0, 496.0, 700.0),
            Rect::new(100.0, 10.0, 496.0, 700.0),
        ),
        (
            AppletEdge::Left,
            0.25,
            Rect::new(100.0, 10.0, 248.0, 700.0),
            Rect::new(356.0, 10.0, 744.0, 700.0),
        ),
        (
            AppletEdge::Right,
            0.25,
            Rect::new(852.0, 10.0, 248.0, 700.0),
            Rect::new(100.0, 10.0, 744.0, 700.0),
        ),
        (
            AppletEdge::Bottom,
            0.25,
            Rect::new(100.0, 537.0, 1000.0, 173.0),
            Rect::new(100.0, 10.0, 1000.0, 519.0),
        ),
    ];
    for (edge, ratio, applet, pages) in cases {
        let regions = one(edge, ratio).regions(region(), 8.0);
        assert_eq!(regions.panes.len(), 1, "{edge:?} {ratio}");
        assert_eq!(regions.panes[0].applet, applet, "{edge:?} {ratio}");
        assert_eq!(regions.pages, Some(pages), "{edge:?} {ratio}");
        assert_eq!(regions.panes[0].level, region(), "{edge:?}");
    }
}

#[test]
fn each_pane_has_its_divider_in_its_own_gap() {
    for edge in [AppletEdge::Left, AppletEdge::Right, AppletEdge::Bottom] {
        let regions = one(edge, 0.3).regions(region(), 8.0);
        let (applet, pages) = (regions.panes[0].applet, regions.pages.unwrap());
        let divider = regions.panes[0].divider;
        let (first, second) = match edge {
            AppletEdge::Left => (applet, pages),
            AppletEdge::Right | AppletEdge::Bottom => (pages, applet),
        };
        if edge == AppletEdge::Bottom {
            assert_eq!(divider.height, 8.0);
            assert_eq!((divider.x, divider.width), (region().x, region().width));
            assert_eq!(divider.y, first.y + first.height);
            assert_eq!(second.y, divider.y + divider.height);
        } else {
            assert_eq!(divider.width, 8.0, "{edge:?}");
            assert_eq!((divider.y, divider.height), (region().y, region().height));
            assert_eq!(divider.x, first.x + first.width, "{edge:?}");
            assert_eq!(second.x, divider.x + divider.width, "{edge:?}");
        }
    }
}

#[test]
fn several_panes_nest_around_the_pages_the_first_outermost() {
    let stage = panes(&[
        ("lara", AppletEdge::Left, 0.25),
        ("notes", AppletEdge::Right, 0.25),
        ("clock", AppletEdge::Bottom, 0.25),
    ]);
    let wide = Rect::new(0.0, 0.0, 2008.0, 908.0);
    let regions = stage.regions(wide, 8.0);
    let [lara, notes, clock] = &regions.panes[..] else {
        panic!("three panes: {regions:?}");
    };
    // The first splits the whole region and spans its height.
    assert_eq!(lara.level, wide);
    assert_eq!(lara.applet, Rect::new(0.0, 0.0, 500.0, 908.0));
    // The second splits what the first left.
    assert_eq!(notes.level, Rect::new(508.0, 0.0, 1500.0, 908.0));
    assert_eq!(notes.applet.x + notes.applet.width, 2008.0);
    assert_eq!(notes.applet.height, 908.0);
    // The third splits what is left again, under the pages alone.
    assert_eq!(clock.level.x, 508.0);
    assert_eq!(clock.level.x + clock.level.width, notes.divider.x);
    assert_eq!(clock.applet.y + clock.applet.height, 908.0);
    let pages = regions.pages.unwrap();
    assert_eq!((pages.x, pages.width), (clock.level.x, clock.level.width));
    assert_eq!(pages.y, 0.0);
    assert_eq!(pages.y + pages.height, clock.divider.y);
    // Focus follows the layout: left, the pages, the bottom under them, right.
    assert_eq!(regions.order, vec![Some(0), None, Some(2), Some(1)]);
}

#[test]
fn a_pane_ratio_is_held_between_its_bounds_and_each_part_keeps_room() {
    let wide = Rect::new(0.0, 0.0, 2000.0, 700.0);
    let share = |ratio: f64| {
        one(AppletEdge::Left, ratio).regions(wide, 8.0).panes[0]
            .applet
            .width
    };
    assert_eq!(share(0.0), 1992.0 * MIN_SIDE_RATIO);
    assert_eq!(share(1.0), 1992.0 * MAX_SIDE_RATIO);
    assert_eq!(share(f64::NAN), 996.0, "not a number is the middle");
    assert_eq!(share(f64::INFINITY), 996.0);

    // In a region where the bounded share would leave either part too
    // small, the small part keeps its least size.
    let narrow = Rect::new(0.0, 0.0, 600.0, 400.0);
    let left = one(AppletEdge::Left, 0.2).regions(narrow, 8.0);
    assert_eq!(left.panes[0].applet.width, MIN_SIDE_WIDTH);
    assert_eq!(left.pages.unwrap().width, 592.0 - MIN_SIDE_WIDTH);
    let right = one(AppletEdge::Right, 0.8).regions(narrow, 8.0);
    assert_eq!(right.pages.unwrap().width, MIN_SIDE_WIDTH);
    let low = one(AppletEdge::Bottom, 0.2).regions(narrow, 8.0);
    assert_eq!(low.panes[0].applet.height, MIN_PANE_HEIGHT);
    // An outer pane leaves the inner ones their least sizes too.
    let two = panes(&[
        ("lara", AppletEdge::Left, 0.8),
        ("notes", AppletEdge::Left, 0.5),
    ])
    .regions(Rect::new(0.0, 0.0, 800.0, 400.0), 8.0);
    assert_eq!(two.panes[1].applet.width, MIN_SIDE_WIDTH);
    assert_eq!(two.pages.unwrap().width, MIN_SIDE_WIDTH);
}

#[test]
fn a_region_too_small_for_every_pane_goes_to_one_applet() {
    let narrow = Rect::new(0.0, 0.0, MIN_SIDE_WIDTH * 2.0, 400.0);
    let regions = one(AppletEdge::Right, 0.5).regions(narrow, 8.0);
    assert_eq!(regions.pages, None);
    assert!(regions.panes.is_empty());
    assert_eq!(regions.whole, Some(narrow));
    // Wide enough for one, not for two.
    let fits_one = Rect::new(0.0, 0.0, MIN_SIDE_WIDTH * 2.0 + 8.0, 400.0);
    assert!(one(AppletEdge::Left, 0.5)
        .regions(fits_one, 8.0)
        .whole
        .is_none());
    let two = panes(&[
        ("lara", AppletEdge::Left, 0.5),
        ("notes", AppletEdge::Right, 0.5),
    ]);
    assert_eq!(two.regions(fits_one, 8.0).whole, Some(fits_one));
    // Too low for a pane at the bottom.
    let low = Rect::new(0.0, 0.0, 1000.0, MIN_PANE_HEIGHT * 2.0);
    assert_eq!(
        one(AppletEdge::Bottom, 0.5).regions(low, 8.0).whole,
        Some(low)
    );
}

#[test]
fn another_pane_is_offered_only_where_the_least_sizes_leave_room() {
    let gap = 8.0;
    // Room across and down for one more anywhere.
    let big = Rect::new(0.0, 0.0, 1600.0, 900.0);
    assert_eq!(
        AppletStage::None.offers(big, gap),
        vec![AppletEdge::Right, AppletEdge::Left, AppletEdge::Bottom]
    );
    assert_eq!(
        one(AppletEdge::Left, 0.3).offers(big, gap),
        vec![AppletEdge::Right, AppletEdge::Left, AppletEdge::Bottom]
    );
    // Room for two across but not three: only down.
    let two_across = Rect::new(0.0, 0.0, MIN_SIDE_WIDTH * 3.0 + gap * 2.0 - 1.0, 900.0);
    assert_eq!(
        one(AppletEdge::Left, 0.3).offers(two_across, gap),
        vec![AppletEdge::Bottom]
    );
    // Too low for one more down, too narrow for one more across.
    let tight = Rect::new(0.0, 0.0, MIN_SIDE_WIDTH * 2.0 + gap, MIN_PANE_HEIGHT * 2.0);
    assert!(one(AppletEdge::Left, 0.3).offers(tight, gap).is_empty());
    // Never past the most, never over a whole applet.
    let three = panes(&[
        ("a", AppletEdge::Left, 0.2),
        ("b", AppletEdge::Right, 0.2),
        ("c", AppletEdge::Bottom, 0.2),
    ]);
    assert!(three
        .offers(Rect::new(0.0, 0.0, 5000.0, 5000.0), gap)
        .is_empty());
    assert!(AppletStage::Whole.offers(big, gap).is_empty());
}

#[test]
fn the_stage_keeps_at_most_three_panes_one_each_and_named() {
    let four = panes(&[
        ("a", AppletEdge::Left, 0.3),
        ("b", AppletEdge::Right, 0.3),
        ("a", AppletEdge::Bottom, 0.3),
        ("", AppletEdge::Bottom, 0.3),
        ("c", AppletEdge::Bottom, f64::NAN),
        ("d", AppletEdge::Bottom, 0.3),
    ]);
    assert_eq!(
        four.admitted(),
        panes(&[
            ("a", AppletEdge::Left, 0.3),
            ("b", AppletEdge::Right, 0.3),
            ("c", AppletEdge::Bottom, 0.5),
        ])
    );
    assert_eq!(MAX_APPLET_PANES, 3);
    assert_eq!(AppletStage::Panes(Vec::new()).admitted(), AppletStage::None);
    // An edge the shell does not know leaves its pane out.
    let command = Command::applet_stage_panes(
        [
            ("lara".to_owned(), "top", 0.3),
            ("notes".to_owned(), "bottom", 0.3),
        ],
        false,
    );
    let Command::AppletStageSet { stage, .. } = command else {
        panic!("a stage command");
    };
    assert_eq!(stage, panes(&[("notes", AppletEdge::Bottom, 0.3)]));
}

#[test]
fn the_whole_stage_hides_every_page_view_and_keeps_its_page() {
    let (mut shell, engine, screen) = setup();
    shell.handle(Command::Bootstrap);
    let first = active_id(&screen);
    navigate_and_commit(&mut shell, first, "example.com");
    assert_eq!(engine.last_layout(), vec![first.to_string()]);

    stage(&mut shell, AppletStage::Whole);
    assert_eq!(engine.last_layout(), Vec::<String>::new());
    assert_eq!(last_region(&engine), None, "no page view has a place");
    assert_eq!(shell.visible_tree(), None);
    assert_eq!(shell.content_region(), Rect::default());
    assert!(
        shell.items.tab(first).is_some_and(TabState::has_view),
        "the page stays alive behind the applet"
    );

    stage(&mut shell, AppletStage::None);
    assert_eq!(engine.last_layout(), vec![first.to_string()]);
    assert!(last_region(&engine).is_some());
    assert_eq!(shell.visible_tree(), Some(Pane::Leaf(first)));
}

#[test]
fn the_whole_stage_hides_both_panes_of_a_split() {
    let (mut shell, engine, screen) = setup();
    shell.handle(Command::Bootstrap);
    let first = active_id(&screen);
    navigate_and_commit(&mut shell, first, "example.com");
    shell.handle(Command::Open);
    let second = active_id(&screen);
    navigate_and_commit(&mut shell, second, "github.com");
    shell.handle(Command::SplitWith {
        other: first,
        axis: Axis::Row,
    });
    assert_eq!(engine.last_layout().len(), 2);

    stage(&mut shell, AppletStage::Whole);
    assert_eq!(engine.last_layout(), Vec::<String>::new());
    // A tab opened while the applet holds the window stays off the stage.
    shell.handle(Command::Activate(first));
    assert_eq!(engine.last_layout(), Vec::<String>::new());

    stage(&mut shell, AppletStage::None);
    assert_eq!(engine.last_layout().len(), 2, "the split comes back whole");
}

#[test]
fn applet_panes_lay_the_web_split_out_in_the_rest() {
    let (mut shell, engine, screen) = setup();
    shell.handle(Command::Bootstrap);
    let first = active_id(&screen);
    navigate_and_commit(&mut shell, first, "example.com");
    shell.handle(Command::Open);
    let second = active_id(&screen);
    navigate_and_commit(&mut shell, second, "github.com");
    shell.handle(Command::SplitWith {
        other: first,
        axis: Axis::Row,
    });
    shell.handle(Command::SetWindowSize(Size::new(1800.0, 1000.0)));
    let full = last_region(&engine).expect("the pages have a place");
    let gap = shell.windows.focused().unwrap().metrics.gap.max(APPLET_GAP);

    let two = panes(&[
        ("lara", AppletEdge::Left, 0.25),
        ("clock", AppletEdge::Bottom, 0.3),
    ]);
    stage(&mut shell, two.clone());
    let want = two.regions(full, gap);
    assert!(want.whole.is_none(), "the window holds both panes");
    assert_eq!(last_region(&engine), want.pages);
    assert_eq!(shell.content_region(), want.pages.unwrap());
    assert_eq!(
        engine.last_layout().len(),
        2,
        "both pages of the split show"
    );
    let pages = want.pages.unwrap();
    assert_eq!(pages.x, full.x + want.panes[0].applet.width + gap);
    assert!(pages.y + pages.height < full.y + full.height);

    stage(&mut shell, AppletStage::None);
    assert_eq!(last_region(&engine), Some(full));
}

#[test]
fn the_same_stage_again_lays_nothing_out() {
    let (mut shell, engine, screen) = setup();
    shell.handle(Command::Bootstrap);
    let first = active_id(&screen);
    navigate_and_commit(&mut shell, first, "example.com");
    stage(&mut shell, AppletStage::Whole);
    let layouts = engine.layout_regions.lock().unwrap().len();
    stage(&mut shell, AppletStage::Whole);
    assert_eq!(engine.layout_regions.lock().unwrap().len(), layouts);
    // A ratio that is not a number is kept as the middle, not refused.
    stage(&mut shell, one(AppletEdge::Right, f64::NAN));
    assert_eq!(shell.applet_stage, one(AppletEdge::Right, 0.5));
}

#[test]
fn the_desktop_can_ask_for_a_stage_without_naming_its_type() {
    assert!(matches!(
        Command::applet_stage_whole(),
        Command::AppletStageSet {
            stage: AppletStage::Whole,
            focus_page: false
        }
    ));
    assert!(matches!(
        Command::applet_stage_none(true),
        Command::AppletStageSet {
            stage: AppletStage::None,
            focus_page: true
        }
    ));
    for edge in AppletEdge::ALL {
        assert_eq!(AppletEdge::from_name(edge.name()), Some(edge));
    }
}

#[test]
fn leaving_for_a_page_gives_it_the_keyboard_after_it_shows_again() {
    let (mut shell, engine, screen) = setup();
    shell.handle(Command::Bootstrap);
    let first = active_id(&screen);
    navigate_and_commit(&mut shell, first, "example.com");
    shell.handle(Command::applet_stage_whole());
    assert!(focus_calls(&engine).is_empty());

    shell.handle(Command::applet_stage_none(true));
    assert_eq!(focus_calls(&engine), vec![format!("focus {first}")]);
    let calls = engine.calls.lock().unwrap().clone();
    let shown = calls
        .iter()
        .rposition(|call| call.starts_with("layout@") && call.ends_with(&first.to_string()))
        .expect("the page is laid out again");
    let focused = calls
        .iter()
        .rposition(|call| call.starts_with("focus "))
        .unwrap();
    assert!(shown < focused, "the layout comes before the focus");

    // Leaving for the chrome leaves the keyboard where the desktop puts it.
    shell.handle(Command::applet_stage_whole());
    shell.handle(Command::applet_stage_none(false));
    assert_eq!(focus_calls(&engine).len(), 1);
}

#[test]
fn a_pointer_on_a_divider_names_its_applets_share() {
    for edge in [AppletEdge::Left, AppletEdge::Right, AppletEdge::Bottom] {
        let layout = one(edge, 0.3).placement(region(), 8.0).unwrap();
        let placement = &layout.panes[0];
        assert_eq!(placement.edge, edge);
        let divider = placement.divider;
        let (mx, my) = (
            divider.x + divider.width / 2.0,
            divider.y + divider.height / 2.0,
        );
        assert!(
            (placement.ratio_at(mx, my) - 0.3).abs() < 1e-9,
            "{edge:?}: {}",
            placement.ratio_at(mx, my)
        );
        // Dragged toward the applet's own edge, it narrows.
        let (tx, ty) = match edge {
            AppletEdge::Left => (-100.0, 0.0),
            AppletEdge::Right => (100.0, 0.0),
            AppletEdge::Bottom => (0.0, 100.0),
        };
        assert!(placement.ratio_at(mx + tx, my + ty) < 0.3, "{edge:?}");
        // Far past either end, the share is held between its bounds.
        assert_eq!(
            placement.ratio_at(mx + tx * 100.0, my + ty * 100.0),
            MIN_SIDE_RATIO,
            "{edge:?}"
        );
        assert_eq!(
            placement.ratio_at(mx - tx * 100.0, my - ty * 100.0),
            MAX_SIDE_RATIO,
            "{edge:?}"
        );
        assert_eq!(
            placement.ratio_at(f64::NAN, f64::NAN),
            0.5,
            "not a number is the middle"
        );
    }
    assert_eq!(AppletStage::Whole.placement(region(), 8.0), None);
    let narrow = Rect::new(0.0, 0.0, MIN_SIDE_WIDTH * 2.0, 400.0);
    let fallback = one(AppletEdge::Left, 0.5)
        .placement(narrow, 8.0)
        .expect("a narrow region still places an applet");
    assert_eq!(
        fallback.whole,
        Some(narrow),
        "no room for a pane: one takes all"
    );
    assert!(fallback.panes.is_empty());
    assert_eq!(fallback.pages, None);
    assert!(fallback.offers.is_empty());
}

#[test]
fn the_shown_share_is_the_pane_not_the_kept_ratio() {
    // 600 points to share: a kept 0.2 is held to 240 points, 40% shown.
    let tight = Rect::new(0.0, 0.0, 608.0, 400.0);
    let layout = one(AppletEdge::Right, 0.2).placement(tight, 8.0).unwrap();
    assert_eq!(layout.panes[0].ratio, 0.2);
    assert!(
        (layout.panes[0].share - 0.4).abs() < 1e-9,
        "{}",
        layout.panes[0].share
    );
}

#[test]
fn the_desktop_hears_names_order_and_offers() {
    let stage = panes(&[
        ("lara", AppletEdge::Right, 0.3),
        ("notes", AppletEdge::Left, 0.3),
    ]);
    let layout = stage
        .placement(Rect::new(0.0, 0.0, 1600.0, 900.0), 8.0)
        .unwrap();
    let names: Vec<&str> = layout.panes.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["lara", "notes"]);
    assert_eq!(
        layout.order,
        vec![Some("notes".to_owned()), None, Some("lara".to_owned())]
    );
    assert_eq!(layout.offer_names(), ["right", "left", "bottom"]);
    assert_eq!(layout.panes[0].edge_name(), "right");
    assert!(layout.pages.is_some());
}

fn watched(shell: &mut Shell) -> Arc<Mutex<Vec<Option<AppletLayout>>>> {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let ear = heard.clone();
    shell.handle(Command::applet_place_watch(move |layout| {
        ear.lock().unwrap().push(layout);
    }));
    heard
}

fn last_heard(heard: &Arc<Mutex<Vec<Option<AppletLayout>>>>) -> Option<Option<AppletLayout>> {
    heard.lock().unwrap().last().cloned()
}

#[test]
fn the_desktop_hears_where_the_applets_beside_the_pages_stand_once_per_change() {
    let (mut shell, engine, screen) = setup();
    shell.handle(Command::Bootstrap);
    let first = active_id(&screen);
    navigate_and_commit(&mut shell, first, "example.com");
    let full = last_region(&engine).expect("the page has a place");
    let gap = shell.windows.focused().unwrap().metrics.gap.max(APPLET_GAP);
    let heard = watched(&mut shell);
    assert!(
        heard.lock().unwrap().is_empty(),
        "nothing stands beside yet"
    );

    shell.handle(side(true, 0.4, false));
    let want = one(AppletEdge::Right, 0.4).placement(full, gap);
    assert!(want.is_some());
    assert_eq!(*heard.lock().unwrap(), vec![want.clone()]);
    assert_eq!(
        last_region(&engine),
        one(AppletEdge::Right, 0.4).regions(full, gap).pages
    );

    // A layout that moves nothing says nothing.
    let _ = shell.relayout();
    assert_eq!(heard.lock().unwrap().len(), 1);

    // The window narrows: the applet moves with it.
    shell.handle(Command::SetWindowSize(Size::new(1000.0, 800.0)));
    assert_eq!(heard.lock().unwrap().len(), 2);
    let moved = last_heard(&heard).flatten().unwrap();
    assert!(moved.panes[0].level.width < full.width);

    shell.handle(Command::applet_stage_whole());
    assert_eq!(last_heard(&heard), Some(None));
    shell.handle(Command::applet_stage_none(false));
    assert_eq!(heard.lock().unwrap().len(), 3);
}

#[test]
fn a_second_pane_moves_the_first_and_the_desktop_hears_both() {
    let (mut shell, _engine, screen) = setup();
    shell.handle(Command::Bootstrap);
    let first = active_id(&screen);
    navigate_and_commit(&mut shell, first, "example.com");
    shell.handle(Command::SetWindowSize(Size::new(1800.0, 1000.0)));
    let heard = watched(&mut shell);
    shell.handle(side(true, 0.3, false));
    let alone = last_heard(&heard).flatten().unwrap();
    shell.handle(Command::applet_stage_panes(
        [
            ("lara".to_owned(), "right", 0.3),
            ("notes".to_owned(), "left", 0.3),
        ],
        false,
    ));
    let both = last_heard(&heard).flatten().unwrap();
    assert_eq!(both.panes.len(), 2);
    assert_eq!(
        both.panes[0].applet, alone.panes[0].applet,
        "the outer pane stays"
    );
    assert_eq!(both.panes[1].name, "notes");
    assert!(both.pages.unwrap().width < alone.pages.unwrap().width);
}

#[test]
fn a_chrome_overlay_takes_the_applets_off_the_stage_until_it_closes() {
    let (mut shell, _engine, screen) = setup();
    shell.handle(Command::Bootstrap);
    let first = active_id(&screen);
    navigate_and_commit(&mut shell, first, "example.com");
    let heard = watched(&mut shell);
    shell.handle(side(false, 0.3, false));
    let before = last_heard(&heard).flatten();
    assert!(before.is_some());
    shell.handle(Command::SetChromeModal(true));
    assert_eq!(
        last_heard(&heard),
        Some(None),
        "no native view stays over a chrome overlay"
    );
    shell.handle(Command::SetChromeModal(false));
    assert_eq!(last_heard(&heard).flatten(), before);
}

#[test]
fn a_small_window_gives_one_applet_the_whole_region_and_back() {
    let (mut shell, _engine, screen) = setup();
    shell.handle(Command::Bootstrap);
    let first = active_id(&screen);
    navigate_and_commit(&mut shell, first, "example.com");
    let heard = watched(&mut shell);
    shell.handle(side(true, 0.4, false));
    let wide = last_heard(&heard).flatten().unwrap();
    assert_eq!(wide.panes.len(), 1);

    // Too narrow for both parts: one applet takes the whole region, with no
    // divider, and the desktop still hears where it stands.
    shell.handle(Command::SetWindowSize(Size::new(
        MIN_SIDE_WIDTH * 2.0,
        600.0,
    )));
    let narrow = last_heard(&heard)
        .flatten()
        .expect("the narrow applet still has a place");
    assert!(narrow.panes.is_empty());
    assert!(narrow.whole.is_some());
    assert!(narrow.offers.is_empty());

    // Wide again: the pane and its divider come back at the kept share.
    shell.handle(Command::SetWindowSize(Size::new(1400.0, 800.0)));
    let back = last_heard(&heard).flatten().unwrap();
    assert_eq!(back.panes.len(), 1);
    assert_eq!(back.panes[0].ratio, 0.4);
    assert!(back.whole.is_none());
}

#[test]
fn an_applet_divider_is_a_wider_target_than_the_page_gap() {
    let (mut shell, _engine, screen) = setup();
    shell.handle(Command::Bootstrap);
    let first = active_id(&screen);
    navigate_and_commit(&mut shell, first, "example.com");
    let page_gap = shell.windows.focused().unwrap().metrics.gap;
    assert!(page_gap < APPLET_GAP, "the pages keep their own gap");
    let heard = watched(&mut shell);
    shell.handle(side(false, 0.3, false));
    let layout = last_heard(&heard).flatten().unwrap();
    assert_eq!(layout.panes[0].divider.width, APPLET_GAP);
    assert_eq!(layout.panes[0].gap, APPLET_GAP);
}

/// A chrome that shows every page at once and keeps each frame it is given.
#[derive(Default)]
struct FrameChrome(Mutex<Vec<ChromeFrame>>);

impl GeometryChrome for FrameChrome {
    fn position(&self, frame: ChromeFrame) -> bool {
        self.0.lock().unwrap().push(frame);
        true
    }
}

impl PresentationChrome for FrameChrome {
    fn restore_browser_chrome(
        &self,
        _revision: u64,
        _items: ItemsState,
        _done: ChromePresentationCallback,
    ) -> ChromePresentationDispatch {
        ChromePresentationDispatch::Applied
    }

    fn apply_tab_for_presentation(
        &self,
        _presentation: ChromePresentation,
        _done: ChromePresentationCallback,
    ) -> ChromePresentationDispatch {
        ChromePresentationDispatch::Applied
    }
}

#[test]
fn beside_an_applet_the_chrome_fills_the_window_and_the_pages_stay_on_the_stage() {
    let engine = Arc::new(FakeEngine::default());
    let chrome = Arc::new(FrameChrome::default());
    let screen: Screen = Arc::new(Mutex::new(ItemsState {
        projection_revision: String::new(),
        profile: None,
        spaces: Vec::new(),
        active_space_id: None,
        nodes: Vec::new(),
        tabs: Vec::new(),
        active: None,
        split_group: None,
        login_sets: Vec::new(),
        login_sets_available: true,
        protection_available: true,
        store_ask: None,
    }));
    let sink = screen.clone();
    let mut shell = Shell::new_with_failure(
        engine.clone(),
        Arc::new(FakeStore::default()),
        Arc::new(ImmediateAllowAllCompiler),
        Box::new(|_| {}),
        chrome.clone(),
        Box::new(move |p| apply_projection(&mut sink.lock().unwrap(), p)),
    );
    shell.disable_native_notification_source_for_test();
    shell.handle(Command::SetWindowSize(Size::new(1200.0, 800.0)));
    shell.handle(Command::Bootstrap);
    let first = active_id(&screen);
    navigate_and_commit(&mut shell, first, "example.com");
    let last = || chrome.0.lock().unwrap().last().copied();
    assert!(
        last().is_some_and(|frame| !frame.fill_width),
        "with no applet the chrome is the column"
    );
    shell.handle(side(false, 0.3, false));
    assert!(last().is_some_and(|frame| frame.fill_width));
    assert!(shell
        .visible_tree()
        .is_some_and(|tree| tree.contains(first)));
    shell.handle(Command::applet_stage_none(false));
    assert!(last().is_some_and(|frame| !frame.fill_width));
}

#[test]
fn the_page_beside_an_applet_takes_the_keyboard_without_a_new_layout() {
    let (mut shell, engine, screen) = setup();
    shell.handle(Command::Bootstrap);
    let first = active_id(&screen);
    navigate_and_commit(&mut shell, first, "example.com");
    shell.handle(side(false, 0.3, false));
    let layouts = engine.layout_regions.lock().unwrap().len();
    shell.handle(side(false, 0.3, true));
    assert_eq!(engine.layout_regions.lock().unwrap().len(), layouts);
    assert_eq!(focus_calls(&engine), vec![format!("focus {first}")]);
}

#[test]
fn each_pane_is_offered_only_the_edges_it_still_fits_at() {
    let gap = 16.0;
    // 720 wide: lara at the right and notes at the bottom need 496 and fit;
    // notes at the left would need 240 + 16 + 240 + 16 + 240 = 752.
    let narrow = Rect::new(0.0, 0.0, 720.0, 700.0);
    let stage = panes(&[
        ("lara", AppletEdge::Right, 0.3),
        ("notes", AppletEdge::Bottom, 0.3),
    ]);
    let layout = stage.placement(narrow, gap).unwrap();
    assert_eq!(layout.whole, None, "both fit as they stand");
    let moves = |name: &str| {
        layout
            .panes
            .iter()
            .find(|p| p.name == name)
            .unwrap()
            .moves
            .clone()
    };
    assert_eq!(
        moves("notes"),
        Vec::<AppletEdge>::new(),
        "left would hide the pages"
    );
    // Lara at the left needs 496 across; at the bottom both stack in 512
    // of 700. Never its own edge.
    assert_eq!(moves("lara"), vec![AppletEdge::Left, AppletEdge::Bottom]);
    // Wide enough for all three across: every other edge.
    let wide = Rect::new(0.0, 0.0, 1200.0, 700.0);
    let layout = stage.placement(wide, gap).unwrap();
    let notes = layout.panes.iter().find(|p| p.name == "notes").unwrap();
    assert_eq!(notes.moves, vec![AppletEdge::Right, AppletEdge::Left]);
    // Every edge it is offered still fits when it moves there.
    for pane in &layout.panes {
        for edge in &pane.moves {
            let AppletStage::Panes(mut moved) = stage.clone() else {
                unreachable!()
            };
            moved.iter_mut().find(|p| p.name == pane.name).unwrap().edge = *edge;
            let after = AppletStage::Panes(moved).placement(wide, gap).unwrap();
            assert_eq!(after.whole, None, "{} to {edge:?}", pane.name);
        }
    }
}
