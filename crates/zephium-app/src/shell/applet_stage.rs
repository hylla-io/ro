//! Fork: an applet is a web app the desktop hosts in a view of its own (see
//! `desktop/src/applet`). It can take the whole window, like a space that
//! takes over the screen, or stand in panes around the page area. The
//! desktop places and shows each applet's view; the shell only gives up the
//! room they need.
//!
//! - `Whole`: every engine page view leaves the stage, hidden and not just
//!   covered, so neither keyboard focus nor VoiceOver can reach a page
//!   behind the applet. Pages keep their state.
//! - `Panes`: up to three applets stand at the left, right or bottom edge
//!   of the content region, each in its own pane with its own divider. The
//!   panes nest as a split tree (`zephium_core::split`), the first one
//!   outermost; the web split tree lays out in the innermost leaf, so pages
//!   and applets together split the window like tmux. The privileged chrome
//!   fills the window under all of them, so it can draw each divider in its
//!   gap and each applet's own bar.
//!
//! A window too small for every pane gives the whole region to one applet
//! (the desktop picks the focused one) and takes the pages off the stage
//! until it is wide enough again. The same least sizes decide at which edges
//! one more pane is offered.
//!
//! While panes stand, every layout tells the desktop's watch where each
//! applet, its divider and the pages are, once per change.

use std::sync::{Arc, Mutex};

use zephium_core::split;

use super::*;

/// How much of the window applets take.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum AppletStage {
    /// No applet shows; pages have the stage.
    #[default]
    None,
    /// One applet takes the whole window under the desktop's band.
    Whole,
    /// Applets stand in panes around the pages, the first one outermost.
    Panes(Vec<AppletPane>),
}

/// One applet standing beside the pages.
#[derive(Clone, Debug, PartialEq)]
pub struct AppletPane {
    /// The applet's name; the shell only hands it back to the desktop.
    pub name: String,
    pub edge: AppletEdge,
    /// The applet's share of the region its pane splits.
    pub ratio: f64,
}

/// The edge of the content region an applet's pane stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppletEdge {
    Left,
    Right,
    Bottom,
}

impl AppletEdge {
    /// Every edge, in the order a new pane is offered at.
    pub const ALL: [Self; 3] = [Self::Right, Self::Left, Self::Bottom];

    /// The edge's name for a host that cannot name this type.
    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Bottom => "bottom",
        }
    }

    /// The edge a host names, if it is one.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|edge| edge.name() == name)
    }

    fn axis(self) -> split::Axis {
        match self {
            Self::Left | Self::Right => split::Axis::Row,
            Self::Bottom => split::Axis::Col,
        }
    }
}

/// Applets standing beside the pages at once, at most.
pub const MAX_APPLET_PANES: usize = 3;
/// An applet's share of the region its pane splits, at least.
pub(super) const MIN_SIDE_RATIO: f64 = 0.2;
/// An applet's share of the region its pane splits, at most.
pub(super) const MAX_SIDE_RATIO: f64 = 0.8;
/// The narrowest an applet pane at the left or right, or the pages, may be.
pub(super) const MIN_SIDE_WIDTH: f64 = 240.0;
/// The lowest an applet pane at the bottom, or the pages, may be: the
/// applet's 44 point bar and room for its page under it.
pub(super) const MIN_PANE_HEIGHT: f64 = 160.0;
/// The gap between an applet and what stands beside it, at least: the
/// divider's whole target, which no native view covers.
pub(super) const APPLET_GAP: f64 = 16.0;

/// One applet pane laid out.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PaneRegion {
    /// The pane's place in the stage's list.
    pub(super) index: usize,
    pub(super) applet: Rect,
    /// The gap between the applet and the rest, which the chrome draws as
    /// a divider.
    pub(super) divider: Rect,
    /// The region the pane splits: its divider's ratio math runs on it.
    pub(super) level: Rect,
    /// The share of `level` the applet shows now, after the least sizes.
    pub(super) share: f64,
}

/// Where pages and applets go inside the content region.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct StageRegions {
    /// The room for the web split tree; none when pages leave the stage.
    pub(super) pages: Option<Rect>,
    /// The applet panes, in the stage's order.
    pub(super) panes: Vec<PaneRegion>,
    /// One applet takes the whole region: `Whole`, or panes in a region too
    /// small for all of them.
    pub(super) whole: Option<Rect>,
    /// Focus order through the layout: pane indexes, `None` for the pages.
    pub(super) order: Vec<Option<usize>>,
}

/// Where one applet beside the pages stands, for the desktop: window points
/// from the top left, as the chrome's CSS pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct AppletPlacement {
    pub name: String,
    pub edge: AppletEdge,
    /// The applet's whole pane.
    pub applet: Rect,
    /// The gap between the applet and the rest.
    pub divider: Rect,
    /// The region the pane splits.
    pub level: Rect,
    pub gap: f64,
    /// The applet's share of `level`, as the shell keeps it.
    pub ratio: f64,
    /// The share the applet's pane shows now, after the least sizes.
    pub share: f64,
    /// The other edges this pane could move to with every pane still
    /// fitting, in the order they are offered; empty when none.
    pub moves: Vec<AppletEdge>,
}

impl AppletPlacement {
    /// The edge's name, for a host that cannot name `AppletEdge`.
    pub fn edge_name(&self) -> &'static str {
        self.edge.name()
    }

    /// The names of the edges it could move to, for a host that cannot
    /// name `AppletEdge`.
    pub fn move_names(&self) -> Vec<&'static str> {
        self.moves.iter().map(|edge| edge.name()).collect()
    }

    /// The applet's share when its divider's middle is at window `x`, `y`:
    /// the split's own pointer rule, held between the stage's bounds.
    pub fn ratio_at(&self, x: f64, y: f64) -> f64 {
        let half = self.gap / 2.0;
        let at = split::ratio_for(self.edge.axis(), self.level, self.gap, x - half, y - half);
        let share = match self.edge {
            AppletEdge::Left => at,
            AppletEdge::Right | AppletEdge::Bottom => 1.0 - at,
        };
        share.clamp(MIN_SIDE_RATIO, MAX_SIDE_RATIO)
    }
}

/// Where every applet beside the pages stands, for the desktop.
#[derive(Clone, Debug, PartialEq)]
pub struct AppletLayout {
    /// Each pane, in the stage's order; empty when one applet takes the
    /// whole region.
    pub panes: Vec<AppletPlacement>,
    /// The region is too small for every pane: the desktop puts one applet
    /// over all of it, and the pages wait off the stage.
    pub whole: Option<Rect>,
    /// The room the web split tree has; none while one applet takes the
    /// whole region.
    pub pages: Option<Rect>,
    /// Focus order through the layout (F6): applet names, `None` for the
    /// pages.
    pub order: Vec<Option<String>>,
    /// The edges one more pane fits at now, in the order to offer them.
    pub offers: Vec<AppletEdge>,
}

impl AppletLayout {
    /// The offered edges' names, for a host that cannot name `AppletEdge`.
    pub fn offer_names(&self) -> Vec<&'static str> {
        self.offers.iter().map(|edge| edge.name()).collect()
    }
}

/// The desktop's ear for where applets beside the pages stand; `None` when
/// none stands beside them.
#[derive(Clone)]
pub struct AppletWatch(Arc<dyn Fn(Option<AppletLayout>) + Send + Sync>);

impl std::fmt::Debug for AppletWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AppletWatch")
    }
}

/// The watch and what it last heard: a layout that moves nothing says
/// nothing.
#[derive(Debug, Default)]
pub(super) struct SideWatch {
    watch: Option<AppletWatch>,
    told: Mutex<Option<AppletLayout>>,
}

/// The least room panes `panes` and the pages inside them need: width and
/// height.
fn need(panes: &[AppletPane], gap: f64) -> (f64, f64) {
    let Some((pane, inner)) = panes.split_first() else {
        return (MIN_SIDE_WIDTH, MIN_PANE_HEIGHT);
    };
    let (width, height) = need(inner, gap);
    match pane.edge {
        AppletEdge::Left | AppletEdge::Right => {
            (MIN_SIDE_WIDTH + gap + width, height.max(MIN_PANE_HEIGHT))
        }
        AppletEdge::Bottom => (width.max(MIN_SIDE_WIDTH), MIN_PANE_HEIGHT + gap + height),
    }
}

fn fits(panes: &[AppletPane], region: Rect, gap: f64) -> bool {
    let (width, height) = need(panes, gap);
    region.width.is_finite()
        && region.height.is_finite()
        && region.width >= width
        && region.height >= height
}

fn admitted_ratio(ratio: f64) -> f64 {
    if ratio.is_finite() {
        ratio.clamp(MIN_SIDE_RATIO, MAX_SIDE_RATIO)
    } else {
        0.5
    }
}

/// The focus order of panes from `index` inward: the split tree's own order,
/// left before right and top before bottom.
fn order_from(panes: &[AppletPane], index: usize) -> Vec<Option<usize>> {
    let Some(pane) = panes.get(index) else {
        return vec![None];
    };
    let inner = order_from(panes, index + 1);
    match pane.edge {
        AppletEdge::Left => std::iter::once(Some(index)).chain(inner).collect(),
        AppletEdge::Right | AppletEdge::Bottom => inner
            .into_iter()
            .chain(std::iter::once(Some(index)))
            .collect(),
    }
}

impl AppletStage {
    /// Every page view leaves the stage.
    pub(super) fn hides_pages(&self) -> bool {
        matches!(self, Self::Whole)
    }

    /// Applets stand beside the pages.
    pub(super) fn is_side(&self) -> bool {
        matches!(self, Self::Panes(_))
    }

    /// The stage as the shell keeps it: a ratio that is not a number is the
    /// middle and any other is held between the bounds; a pane past the
    /// most, a second pane of one applet, or a nameless one is left out;
    /// panes with none left are no stage.
    pub(super) fn admitted(&self) -> Self {
        match self {
            Self::Panes(panes) => {
                let mut kept: Vec<AppletPane> = Vec::new();
                for pane in panes {
                    if kept.len() == MAX_APPLET_PANES
                        || pane.name.is_empty()
                        || kept.iter().any(|k| k.name == pane.name)
                    {
                        continue;
                    }
                    kept.push(AppletPane {
                        name: pane.name.clone(),
                        edge: pane.edge,
                        ratio: admitted_ratio(pane.ratio),
                    });
                }
                if kept.is_empty() {
                    Self::None
                } else {
                    Self::Panes(kept)
                }
            }
            other => other.clone(),
        }
    }

    /// One pane at the level of `rest`: a two-leaf split of it with the
    /// applet at its edge, at least its least size and leaving the inner
    /// panes theirs. Returns the applet, the divider and the rest. Its two
    /// leaves name no tab: the tree never leaves this module.
    fn split_level(
        pane: &AppletPane,
        inner: (f64, f64),
        rest: Rect,
        gap: f64,
    ) -> (Rect, Rect, Rect) {
        let axis = pane.edge.axis();
        let (room, least, inner_least) = match axis {
            split::Axis::Row => (rest.width - gap, MIN_SIDE_WIDTH, inner.0),
            split::Axis::Col => (rest.height - gap, MIN_PANE_HEIGHT, inner.1),
        };
        let applet = (room * pane.ratio).clamp(least, (room - inner_least).max(least));
        let applet_leaf = Box::new(split::Pane::Leaf(ItemId::from(1u128)));
        let rest_leaf = Box::new(split::Pane::Leaf(ItemId::from(2u128)));
        let (a, b, first) = match pane.edge {
            AppletEdge::Left => (applet_leaf, rest_leaf, applet),
            AppletEdge::Right | AppletEdge::Bottom => (rest_leaf, applet_leaf, room - applet),
        };
        let tree = split::Pane::Branch {
            axis,
            ratio: first / room,
            a,
            b,
        };
        let divider = split::dividers(&tree, rest, gap)
            .first()
            .map_or(Rect::default(), |divider| divider.strip);
        let mut out = (Rect::default(), divider, Rect::default());
        for (leaf, rect) in split::layout(&tree, rest, gap) {
            if leaf == ItemId::from(1u128) {
                out.0 = rect;
            } else {
                out.2 = rect;
            }
        }
        out
    }

    /// Splits `region`, the room pages would have with no applet, with
    /// `gap` between the parts.
    pub(super) fn regions(&self, region: Rect, gap: f64) -> StageRegions {
        let whole = StageRegions {
            pages: None,
            panes: Vec::new(),
            whole: Some(region),
            order: Vec::new(),
        };
        match self.admitted() {
            Self::None => StageRegions {
                pages: Some(region),
                panes: Vec::new(),
                whole: None,
                order: vec![None],
            },
            Self::Whole => whole,
            Self::Panes(panes) => {
                let gap = if gap.is_finite() { gap.max(0.0) } else { 0.0 };
                if !fits(&panes, region, gap) {
                    return whole;
                }
                let mut rest = region;
                let mut out = Vec::with_capacity(panes.len());
                for (index, pane) in panes.iter().enumerate() {
                    let level = rest;
                    let inner = need(&panes[index + 1..], gap);
                    let (applet, divider, next) = Self::split_level(pane, inner, level, gap);
                    let room = match pane.edge.axis() {
                        split::Axis::Row => (level.width - gap, applet.width),
                        split::Axis::Col => (level.height - gap, applet.height),
                    };
                    out.push(PaneRegion {
                        index,
                        applet,
                        divider,
                        level,
                        share: if room.0 > 0.0 { room.1 / room.0 } else { 1.0 },
                    });
                    rest = next;
                }
                StageRegions {
                    pages: Some(rest),
                    panes: out,
                    whole: None,
                    order: order_from(&panes, 0),
                }
            }
        }
    }

    /// The edges one more pane fits at in `region`, in the order to offer
    /// them: none past the most, and none where the least sizes leave no
    /// room. A new pane stands innermost, next to the pages.
    pub(super) fn offers(&self, region: Rect, gap: f64) -> Vec<AppletEdge> {
        let panes = match self.admitted() {
            Self::Panes(panes) => panes,
            Self::None => Vec::new(),
            Self::Whole => return Vec::new(),
        };
        if panes.len() >= MAX_APPLET_PANES {
            return Vec::new();
        }
        let gap = if gap.is_finite() { gap.max(0.0) } else { 0.0 };
        AppletEdge::ALL
            .into_iter()
            .filter(|edge| {
                let mut more = panes.clone();
                more.push(AppletPane {
                    name: String::new(),
                    edge: *edge,
                    ratio: MIN_SIDE_RATIO,
                });
                fits(&more, region, gap)
            })
            .collect()
    }

    /// The other edges pane `index` of `panes` could move to with every
    /// pane still fitting in `region`, in the order edges are offered.
    fn moves(panes: &[AppletPane], index: usize, region: Rect, gap: f64) -> Vec<AppletEdge> {
        let Some(own) = panes.get(index).map(|pane| pane.edge) else {
            return Vec::new();
        };
        AppletEdge::ALL
            .into_iter()
            .filter(|edge| *edge != own)
            .filter(|edge| {
                let mut moved = panes.to_vec();
                moved[index].edge = *edge;
                fits(&moved, region, gap)
            })
            .collect()
    }

    /// Where the applets beside the pages stand in `region`, if any do: in a
    /// region too small for all of them, the whole region with no pane, so
    /// the desktop still places one applet and the chrome still draws its
    /// bar.
    pub(super) fn placement(&self, region: Rect, gap: f64) -> Option<AppletLayout> {
        let Self::Panes(panes) = self.admitted() else {
            return None;
        };
        let parts = self.regions(region, gap);
        let gap = if gap.is_finite() { gap.max(0.0) } else { 0.0 };
        let placed = parts
            .panes
            .iter()
            .map(|part| {
                let pane = &panes[part.index];
                AppletPlacement {
                    name: pane.name.clone(),
                    edge: pane.edge,
                    applet: part.applet,
                    divider: part.divider,
                    level: part.level,
                    gap,
                    ratio: pane.ratio,
                    share: part.share,
                    moves: Self::moves(&panes, part.index, region, gap),
                }
            })
            .collect();
        Some(AppletLayout {
            panes: placed,
            whole: parts.whole,
            pages: parts.pages,
            order: parts
                .order
                .iter()
                .map(|stop| stop.map(|index| panes[index].name.clone()))
                .collect(),
            offers: if parts.whole.is_some() {
                Vec::new()
            } else {
                self.offers(region, gap)
            },
        })
    }
}

impl Command {
    /// The stage command, for a host that cannot name `AppletStage`: no
    /// applet shows. `focus_page` gives the page in front the keyboard once
    /// it is back on the stage, when the person came to the applet from it.
    pub fn applet_stage_none(focus_page: bool) -> Self {
        Self::AppletStageSet {
            stage: AppletStage::None,
            focus_page,
        }
    }

    /// The stage command: one applet takes the whole window.
    pub fn applet_stage_whole() -> Self {
        Self::AppletStageSet {
            stage: AppletStage::Whole,
            focus_page: false,
        }
    }

    /// The stage command: applets stand in panes around the pages, the
    /// first one outermost, each as (name, edge name, ratio). An unknown
    /// edge name leaves its pane out. `focus_page` gives the page in front the
    /// keyboard, also when the stage does not change.
    pub fn applet_stage_panes<'a>(
        panes: impl IntoIterator<Item = (String, &'a str, f64)>,
        focus_page: bool,
    ) -> Self {
        let panes = panes
            .into_iter()
            .filter_map(|(name, edge, ratio)| {
                Some(AppletPane {
                    name,
                    edge: AppletEdge::from_name(edge)?,
                    ratio,
                })
            })
            .collect();
        Self::AppletStageSet {
            stage: AppletStage::Panes(panes),
            focus_page,
        }
    }

    /// Hands the shell the desktop's watch for applets beside the pages. It
    /// hears where they stand after each layout that moves them, on the
    /// shell's thread, so it must return at once.
    pub fn applet_place_watch(
        watch: impl Fn(Option<AppletLayout>) + Send + Sync + 'static,
    ) -> Self {
        Self::AppletPlaceWatch {
            watch: AppletWatch(Arc::new(watch)),
        }
    }
}

impl Shell {
    /// The gap between applets and what stands beside them in the focused
    /// window.
    fn applet_gap(&self) -> f64 {
        self.windows
            .focused()
            .map_or(APPLET_GAP, |win| win.metrics.gap.max(APPLET_GAP))
    }

    /// The room the web split tree has in `region` while the applet stage
    /// holds.
    pub(super) fn applet_pages_region(&self, region: Option<Rect>) -> Option<Rect> {
        let gap = self.applet_gap();
        region.and_then(|region| self.applet_stage.regions(region, gap).pages)
    }

    /// After a layout: tells the watch where the applets beside the pages
    /// stand in `region`, the whole content region, when that changed.
    pub(super) fn applet_placed(&self, region: Option<Rect>) {
        let Some(watch) = self.applet_side.watch.as_ref() else {
            return;
        };
        let gap = self.applet_gap();
        let now = region.and_then(|region| self.applet_stage.placement(region, gap));
        let mut told = self
            .applet_side
            .told
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if *told == now {
            return;
        }
        *told = now.clone();
        drop(told);
        (watch.0)(now);
    }

    pub(super) fn set_applet_watch(&mut self, watch: AppletWatch) {
        self.applet_side.watch = Some(watch);
        // The new watch hears the present place at the next layout.
        *self
            .applet_side
            .told
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = None;
        let _ = self.relayout();
    }

    pub(super) fn set_applet_stage(&mut self, stage: AppletStage, focus_page: bool) {
        let stage = stage.admitted();
        if self.applet_stage != stage {
            self.applet_stage = stage;
            // A divider held across the change names a layout that is gone.
            self.drop_divider();
            let _ = self.relayout();
            self.maintain_views();
        }
        if !focus_page {
            return;
        }
        // Dispatched after the layout that puts the page back, so the engine
        // gives the keyboard to a view that shows.
        let front = self.windows.focused().and_then(|win| win.active);
        if let Some(id) = front.filter(|id| self.visible_tree().is_some_and(|t| t.contains(*id))) {
            let _ = self.engine.focus_page(id);
        }
    }
}
