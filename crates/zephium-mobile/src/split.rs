//! Panes on an iPad, like tmux: up to [`MAX_PANES`] tabs share the page
//! area, each pane split beside (side by side) or below (stacked). Which
//! tabs the panes show, how each divider shares its part, where each pane
//! and divider go, and which pane is next in each direction. Pure, so it is
//! tested on any host; `app/split_host.rs` draws the dividers and the focus
//! mark, and `app/pages.rs` places the page views.
//!
//! The panes are a `zephium_core::split::Pane` tree, the Mac's own split
//! math. Phone tab ids are strings, so each leaf's `ItemId` maps to one here.
//!
//! An iPhone never splits. A window too small for every pane at its least
//! size ([`MIN_PANE`] wide, [`MIN_PANE_HEIGHT`] tall), or narrower than
//! [`MIN_WINDOW`] (Split View, Stage Manager), shows only the focused pane
//! until it is big enough again. The window alone decides it, never the
//! bars, so showing or hiding the bars never flips a split on and off. The
//! same least sizes decide whether one more pane is offered.

use zephium_core::geometry::Rect;
use zephium_core::ids::ItemId;
use zephium_core::split::{self as tree, Axis, Pane};

use crate::layout::PageRect;

/// The gap between two panes, in points; a divider is drawn in it.
pub const GAP: f64 = 8.0;
/// The narrowest window, in points, that shows panes: an 11-inch iPad or an
/// iPad mini held upright does, half of a Split View does not.
pub const MIN_WINDOW: f64 = 700.0;
/// The narrowest a pane is made, in points, while the region has room.
pub const MIN_PANE: f64 = 280.0;
/// The shortest a pane is made, in points, while the region has room.
pub const MIN_PANE_HEIGHT: f64 = 200.0;
/// The most panes at once.
pub const MAX_PANES: usize = 4;
/// Each divider's ratio is kept in this range.
pub const RATIO_MIN: f64 = 0.2;
pub const RATIO_MAX: f64 = 0.8;
/// One step of a divider by keyboard or VoiceOver.
pub const STEP: f64 = 0.05;
/// A new pane shares its part evenly.
pub const EVEN: f64 = 0.5;
/// The side of a divider's touch target, in points.
pub const TARGET: f64 = crate::nav_button::TARGET;

/// Where a new pane goes beside the focused one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// To its right: side by side.
    Beside,
    /// Under it: stacked.
    Below,
}

impl Place {
    fn axis(self) -> Axis {
        match self {
            Self::Beside => Axis::Row,
            Self::Below => Axis::Col,
        }
    }
}

/// A direction from the focused pane, for the focus keys and the divider
/// keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    /// The axis a divider moved this way splits.
    pub fn axis(self) -> Axis {
        match self {
            Self::Left | Self::Right => Axis::Row,
            Self::Up | Self::Down => Axis::Col,
        }
    }

    /// A divider moved this way gives its first part more (+1) or less (-1).
    pub fn sign(self) -> f64 {
        match self {
            Self::Left | Self::Up => -1.0,
            Self::Right | Self::Down => 1.0,
        }
    }
}

/// The panes: a tree of up to [`MAX_PANES`] tabs.
#[derive(Debug, Clone, PartialEq)]
pub struct PaneSplit {
    tree: Pane,
    /// The tab of each leaf.
    tabs: Vec<(ItemId, String)>,
    /// The id the next leaf gets.
    next: u128,
}

/// What removing a pane left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removed {
    /// The tab is no pane; nothing changed.
    NotIn,
    /// Panes remain; `heir` took the removed pane's room (the first pane of
    /// the part beside it), and takes the focus if the removed one had it.
    Kept { heir: String },
    /// One tab was left, so the panes ended; it fills the page area.
    Ended { left: String },
}

/// A ratio made finite and kept in [`RATIO_MIN`] to [`RATIO_MAX`].
pub fn clamp_ratio(ratio: f64) -> f64 {
    if ratio.is_finite() {
        ratio.clamp(RATIO_MIN, RATIO_MAX)
    } else {
        EVEN
    }
}

/// A share as a whole percent, as VoiceOver reads it.
pub fn percent(ratio: f64) -> u32 {
    // Made finite and kept in 0 to 1 first, so the cast neither wraps nor
    // truncates.
    let ratio = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        EVEN
    };
    (ratio * 100.0).round() as u32
}

fn rect(r: PageRect) -> Rect {
    Rect::new(r.x, r.y, r.width, r.height)
}

fn page(r: Rect) -> PageRect {
    PageRect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    }
}

/// The least a part of the tree needs along `axis`, gaps included.
fn least(pane: &Pane, axis: Axis) -> f64 {
    match pane {
        Pane::Leaf(_) => match axis {
            Axis::Row => MIN_PANE,
            Axis::Col => MIN_PANE_HEIGHT,
        },
        Pane::Branch {
            axis: own, a, b, ..
        } if *own == axis => least(a, axis) + GAP + least(b, axis),
        Pane::Branch { a, b, .. } => least(a, axis).max(least(b, axis)),
    }
}

/// The child at `path` of `pane`.
fn at_path<'a>(pane: &'a Pane, path: &[usize]) -> Option<&'a Pane> {
    let mut node = pane;
    for &step in path {
        let Pane::Branch { a, b, .. } = node else {
            return None;
        };
        node = match step {
            0 => a,
            1 => b,
            _ => return None,
        };
    }
    Some(node)
}

/// The path of the leaf `id`.
fn path_of(pane: &Pane, id: ItemId) -> Option<Vec<usize>> {
    match pane {
        Pane::Leaf(leaf) => (*leaf == id).then(Vec::new),
        Pane::Branch { a, b, .. } => [a, b].into_iter().enumerate().find_map(|(step, child)| {
            path_of(child, id).map(|mut rest| {
                rest.insert(0, step);
                rest
            })
        }),
    }
}

/// The first leaf of `pane`, in reading order.
fn first_leaf(pane: &Pane) -> ItemId {
    match pane {
        Pane::Leaf(id) => *id,
        Pane::Branch { a, .. } => first_leaf(a),
    }
}

impl PaneSplit {
    /// `left` and `right` side by side; `None` for one tab twice.
    pub fn two(left: &str, right: &str, ratio: f64) -> Option<Self> {
        Self::pair(left, right, Place::Beside, ratio)
    }

    /// `first` and `second` `place`d after it; `None` for one tab twice.
    pub fn pair(first: &str, second: &str, place: Place, ratio: f64) -> Option<Self> {
        let mut split = Self {
            tree: Pane::leaf(ItemId::from(1)),
            tabs: vec![(ItemId::from(1), first.to_owned())],
            next: 2,
        };
        if !split.add(first, second, place) {
            return None;
        }
        split.set_ratio(&[], ratio);
        Some(split)
    }

    fn tab_of(&self, id: ItemId) -> Option<&str> {
        self.tabs
            .iter()
            .find(|(leaf, _)| *leaf == id)
            .map(|(_, tab)| tab.as_str())
    }

    fn id_of(&self, tab: &str) -> Option<ItemId> {
        self.tabs
            .iter()
            .find(|(_, each)| each == tab)
            .map(|(leaf, _)| *leaf)
    }

    /// The tabs in reading order: left before right, top before bottom.
    pub fn tabs(&self) -> Vec<&str> {
        self.tree
            .tabs()
            .into_iter()
            .filter_map(|id| self.tab_of(id))
            .collect()
    }

    /// How many panes there are.
    pub fn count(&self) -> usize {
        self.tabs.len()
    }

    pub fn contains(&self, id: &str) -> bool {
        self.id_of(id).is_some()
    }

    /// The tab before (`forward` false) or after `id` in reading order,
    /// wrapping around.
    pub fn cycle(&self, id: &str, forward: bool) -> Option<&str> {
        let tabs = self.tabs();
        let at = tabs.iter().position(|tab| *tab == id)?;
        let len = tabs.len();
        let next = if forward {
            (at + 1) % len
        } else {
            (at + len - 1) % len
        };
        (next != at).then(|| tabs[next])
    }

    /// The ratio of the divider at `path`, as kept.
    pub fn ratio(&self, path: &[usize]) -> Option<f64> {
        match at_path(&self.tree, path)? {
            Pane::Branch { ratio, .. } => Some(*ratio),
            Pane::Leaf(_) => None,
        }
    }

    /// Sets the ratio of the divider at `path`, clamped. Returns whether it
    /// changed.
    pub fn set_ratio(&mut self, path: &[usize], ratio: f64) -> bool {
        let Some(before) = self.ratio(path) else {
            return false;
        };
        self.tree.set_ratio(path, clamp_ratio(ratio));
        self.ratio(path)
            .is_some_and(|after| (after - before).abs() > f64::EPSILON)
    }

    /// Splits the pane of tab `at` and puts tab `new` after it, `place`d.
    /// Refused when `at` is no pane, `new` is one already, or
    /// [`MAX_PANES`] show.
    pub fn add(&mut self, at: &str, new: &str, place: Place) -> bool {
        let Some(target) = self.id_of(at) else {
            return false;
        };
        if self.contains(new) || self.count() >= MAX_PANES {
            return false;
        }
        let id = ItemId::from(self.next);
        if !self.tree.split(target, id, place.axis(), false) {
            return false;
        }
        self.next += 1;
        self.tabs.push((id, new.to_owned()));
        true
    }

    /// Whether one more tab could go `place`d of tab `at`'s pane, with
    /// every pane still at its least size in a window `window` (width,
    /// height); any window when it is not known.
    pub fn can_add(&self, at: &str, place: Place, window: Option<(f64, f64)>) -> bool {
        let mut more = self.clone();
        // A name no tab has: only the room is asked about.
        more.add(at, "\u{0}", place) && window.is_none_or(|(w, h)| more.fits(w, h))
    }

    /// Takes tab `id`'s pane out; the part beside it takes its room.
    pub fn remove(&mut self, id: &str) -> Removed {
        let Some(leaf) = self.id_of(id) else {
            return Removed::NotIn;
        };
        let heir = path_of(&self.tree, leaf).and_then(|path| {
            let (last, parent) = path.split_last()?;
            let Some(Pane::Branch { a, b, .. }) = at_path(&self.tree, parent) else {
                return None;
            };
            Some(first_leaf(if *last == 0 { b } else { a }))
        });
        let Some(rest) = self.tree.clone().remove(leaf) else {
            return Removed::NotIn;
        };
        self.tree = rest;
        self.tabs.retain(|(each, _)| *each != leaf);
        let heir = heir.and_then(|heir| self.tab_of(heir)).map(str::to_owned);
        match (self.count(), heir) {
            (1, _) => Removed::Ended {
                left: self.tabs[0].1.clone(),
            },
            (_, Some(heir)) => Removed::Kept { heir },
            _ => Removed::NotIn,
        }
    }

    /// Puts tab `new` in place of `old`. Refused when `old` is no pane or
    /// `new` already is.
    pub fn replace(&mut self, old: &str, new: &str) -> bool {
        if self.contains(new) {
            return false;
        }
        match self.tabs.iter_mut().find(|(_, tab)| tab == old) {
            Some((_, tab)) => {
                new.clone_into(tab);
                true
            }
            None => false,
        }
    }

    /// The path of the divider nearest tab `id`'s pane that splits `axis`:
    /// the one the divider keys move from that pane.
    pub fn divider_toward(&self, id: &str, axis: Axis) -> Option<Vec<usize>> {
        let mut path = path_of(&self.tree, self.id_of(id)?)?;
        while path.pop().is_some() {
            if let Some(Pane::Branch { axis: own, .. }) = at_path(&self.tree, &path) {
                if *own == axis {
                    return Some(path);
                }
            }
        }
        None
    }

    /// Whether every pane gets its least size in a window `width` by
    /// `height`, and the window is at least [`MIN_WINDOW`] wide.
    pub fn fits(&self, width: f64, height: f64) -> bool {
        width.is_finite()
            && height.is_finite()
            && width >= MIN_WINDOW
            && width >= least(&self.tree, Axis::Row)
            && height >= least(&self.tree, Axis::Col)
    }

    /// Where the panes go in `region`, the page area, in a window `window`
    /// (width, height); `None` when the window is too small for them, and
    /// the focused pane shows alone. A region smaller than the window (the
    /// bars show) squeezes the panes but never ends them.
    pub fn layout(&self, window: (f64, f64), region: PageRect) -> Option<SplitLayout> {
        let usable = region.x.is_finite()
            && region.y.is_finite()
            && region.width.is_finite()
            && region.height.is_finite()
            && region.width >= 1.0
            && region.height >= 1.0;
        if !usable || !self.fits(window.0, window.1) {
            return None;
        }
        let area = rect(region);
        let mut shown = self.tree.clone();
        // Each divider in turn, outermost first: its part's rect is known
        // once every divider above it is clamped.
        let mut bounds: Vec<(Vec<usize>, f64, f64)> = Vec::new();
        loop {
            let next = tree::dividers(&shown, area, GAP)
                .into_iter()
                .find(|divider| !bounds.iter().any(|(path, _, _)| *path == divider.path));
            let Some(divider) = next else {
                break;
            };
            let Some(Pane::Branch { a, b, ratio, .. }) = at_path(&shown, &divider.path) else {
                break;
            };
            let avail = match divider.axis {
                Axis::Row => divider.rect.width - GAP,
                Axis::Col => divider.rect.height - GAP,
            };
            let (lo, hi) = share_bounds(avail, least(a, divider.axis), least(b, divider.axis));
            let kept = clamp_ratio(*ratio).clamp(lo, hi);
            // The core keeps a ratio in 0.05 to 0.95; at the least sizes
            // used here no share falls outside it.
            shown.set_ratio(&divider.path, kept);
            bounds.push((divider.path, lo, hi));
        }
        let panes: Vec<(String, PageRect)> = tree::layout(&shown, area, GAP)
            .into_iter()
            .filter_map(|(id, at)| self.tab_of(id).map(|tab| (tab.to_owned(), page(at))))
            .collect();
        let slivers = panes
            .iter()
            .any(|(_, at)| at.width < 1.0 || at.height < 1.0);
        if panes.len() != self.count() || slivers {
            return None;
        }
        let names = |pane: &Pane| -> Vec<String> {
            pane.tabs()
                .into_iter()
                .filter_map(|id| self.tab_of(id).map(str::to_owned))
                .collect()
        };
        let dividers = tree::dividers(&shown, area, GAP)
            .into_iter()
            .filter_map(|divider| {
                let (_, lo, hi) = bounds.iter().find(|(path, _, _)| *path == divider.path)?;
                let Pane::Branch { a, b, ratio, .. } = at_path(&shown, &divider.path)? else {
                    return None;
                };
                Some(DividerAt {
                    path: divider.path,
                    axis: divider.axis,
                    rect: page(divider.rect),
                    strip: page(divider.strip),
                    ratio: *ratio,
                    lo: *lo,
                    hi: *hi,
                    first: names(a),
                    second: names(b),
                })
            })
            .collect();
        let tab = |id: ItemId| self.tab_of(id).map(str::to_owned);
        let order = reading_order(&self.tree, &[], &tab);
        Some(SplitLayout {
            region,
            panes,
            dividers,
            order,
        })
    }
}

/// The least and most share of a part `avail` long whose first child needs
/// `need_a` and second `need_b`. With room for both, each keeps its need
/// and the share stays in [`RATIO_MIN`] to [`RATIO_MAX`]; without, the
/// share is the needs' proportion.
fn share_bounds(avail: f64, need_a: f64, need_b: f64) -> (f64, f64) {
    if avail.is_nan() || avail <= 0.0 || need_a + need_b > avail {
        let even = need_a / (need_a + need_b);
        return (even, even);
    }
    let lo = RATIO_MIN.max(need_a / avail);
    let hi = RATIO_MAX.min(1.0 - need_b / avail);
    if lo <= hi {
        (lo, hi)
    } else {
        // The needs leave no share inside the range: they win.
        let (lo, hi) = (need_a / avail, 1.0 - need_b / avail);
        (lo.min(hi), lo.max(hi))
    }
}

/// One stop of VoiceOver's order through the panes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// The pane showing this tab.
    Pane(String),
    /// The divider at this path.
    Divider(Vec<usize>),
}

/// The panes and dividers in reading order: a divider between the two
/// parts it divides, left before right, top before bottom.
fn reading_order(pane: &Pane, path: &[usize], tab: &dyn Fn(ItemId) -> Option<String>) -> Vec<Stop> {
    match pane {
        Pane::Leaf(id) => tab(*id).map(Stop::Pane).into_iter().collect(),
        Pane::Branch { a, b, .. } => {
            let child = |step: usize| {
                let mut path = path.to_vec();
                path.push(step);
                path
            };
            let mut out = reading_order(a, &child(0), tab);
            out.push(Stop::Divider(path.to_vec()));
            out.extend(reading_order(b, &child(1), tab));
            out
        }
    }
}

/// One divider as it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct DividerAt {
    /// Where it is in the tree; its name while the tree keeps its shape.
    pub path: Vec<usize>,
    /// `Row`: it stands between a left and a right part; `Col`: between a
    /// top and a bottom one.
    pub axis: Axis,
    /// The part it divides.
    pub rect: PageRect,
    /// The gap it is drawn in.
    pub strip: PageRect,
    /// The first part's share as shown, after the clamps.
    pub ratio: f64,
    lo: f64,
    hi: f64,
    /// The tabs of the first part (left or top) and of the second.
    pub first: Vec<String>,
    pub second: Vec<String>,
}

impl DividerAt {
    /// Whether it stands upright, between a left and a right part.
    pub fn upright(&self) -> bool {
        self.axis == Axis::Row
    }

    /// The share the first part gets when the divider is dragged to
    /// `(x, y)`, clamped as [`PaneSplit::layout`] clamps it.
    pub fn ratio_at(&self, x: f64, y: f64) -> f64 {
        // The divider's middle follows the finger: the first part ends half
        // a gap before it.
        let raw = tree::ratio_for(
            self.axis,
            rect(self.rect),
            GAP,
            x - GAP / 2.0,
            y - GAP / 2.0,
        );
        self.clamp(raw)
    }

    /// `ratio` clamped to what this part shows.
    pub fn clamp(&self, ratio: f64) -> f64 {
        clamp_ratio(ratio).clamp(self.lo, self.hi)
    }

    /// Its touch target: [`TARGET`] across, centred on the gap, as long as
    /// the gap.
    pub fn target(&self) -> PageRect {
        let s = self.strip;
        match self.axis {
            Axis::Row => PageRect {
                x: s.x + s.width / 2.0 - TARGET / 2.0,
                y: s.y,
                width: TARGET,
                height: s.height,
            },
            Axis::Col => PageRect {
                x: s.x,
                y: s.y + s.height / 2.0 - TARGET / 2.0,
                width: s.width,
                height: TARGET,
            },
        }
    }
}

/// Where the panes and the dividers go.
#[derive(Debug, Clone, PartialEq)]
pub struct SplitLayout {
    /// The page area the panes share.
    pub region: PageRect,
    /// Each pane's tab and rect, in reading order.
    pub panes: Vec<(String, PageRect)>,
    /// Each divider, outermost first.
    pub dividers: Vec<DividerAt>,
    /// Panes and dividers in reading order.
    pub order: Vec<Stop>,
}

impl SplitLayout {
    /// The divider at `path`.
    pub fn divider(&self, path: &[usize]) -> Option<&DividerAt> {
        self.dividers.iter().find(|divider| divider.path == path)
    }

    /// The tab of the pane at `(x, y)`; none in a gap.
    pub fn pane_at(&self, x: f64, y: f64) -> Option<&str> {
        self.panes
            .iter()
            .find(|(_, at)| at.contains(x, y))
            .map(|(tab, _)| tab.as_str())
    }

    /// The rect of tab `id`'s pane.
    pub fn rect_of(&self, id: &str) -> Option<PageRect> {
        self.panes
            .iter()
            .find(|(tab, _)| tab == id)
            .map(|(_, at)| *at)
    }

    /// The pane next to tab `from`'s in direction `dir`: the nearest pane
    /// that way that shares some of its edge, and of those the one that
    /// shares the most. `None` at the edge of the page area.
    pub fn neighbour(&self, from: &str, dir: Dir) -> Option<&str> {
        let f = self.rect_of(from)?;
        // Float noise stays under a tenth of a point.
        const SLACK: f64 = 0.1;
        let overlap = |lo1: f64, hi1: f64, lo2: f64, hi2: f64| hi1.min(hi2) - lo1.max(lo2);
        self.panes
            .iter()
            .filter(|(tab, _)| tab != from)
            .filter_map(|(tab, c)| {
                let (distance, shared) = match dir {
                    Dir::Right => (c.x - f.right(), overlap(f.y, f.bottom(), c.y, c.bottom())),
                    Dir::Left => (f.x - c.right(), overlap(f.y, f.bottom(), c.y, c.bottom())),
                    Dir::Down => (c.y - f.bottom(), overlap(f.x, f.right(), c.x, c.right())),
                    Dir::Up => (f.y - c.bottom(), overlap(f.x, f.right(), c.x, c.right())),
                };
                (distance >= -SLACK && shared > SLACK).then_some((tab.as_str(), distance, shared))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.2.total_cmp(&a.2)))
            .map(|(tab, _, _)| tab)
    }
}

/// A split kept across a relaunch, as its tree: each leaf an index into the
/// kept tabs.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SavedPane {
    Leaf(usize),
    #[serde(rename_all = "camelCase")]
    Branch {
        /// Stacked, one below the other, rather than side by side.
        below: bool,
        ratio: f64,
        a: Box<SavedPane>,
        b: Box<SavedPane>,
    },
}

impl SavedPane {
    /// The first two leaves in reading order and the outer ratio: the
    /// split a build that knew only two panes reads.
    pub fn first_two(&self) -> (Option<usize>, Option<usize>, Option<f64>) {
        fn leaves(pane: &SavedPane, out: &mut Vec<usize>) {
            if out.len() >= 2 {
                return;
            }
            match pane {
                SavedPane::Leaf(index) => out.push(*index),
                SavedPane::Branch { a, b, .. } => {
                    leaves(a, out);
                    leaves(b, out);
                }
            }
        }
        let mut out = Vec::with_capacity(2);
        leaves(self, &mut out);
        let ratio = match self {
            SavedPane::Branch { ratio, .. } => Some(*ratio),
            SavedPane::Leaf(_) => None,
        };
        (out.first().copied(), out.get(1).copied(), ratio)
    }
}

impl PaneSplit {
    /// The tree to keep, each tab as `index` names it; a tab with no index
    /// (a private one) is left out and the part beside it takes its room.
    /// `None` when fewer than two panes would be kept.
    pub fn to_saved(&self, index: &dyn Fn(&str) -> Option<usize>) -> Option<SavedPane> {
        fn walk(
            split: &PaneSplit,
            pane: &Pane,
            index: &dyn Fn(&str) -> Option<usize>,
        ) -> Option<SavedPane> {
            match pane {
                Pane::Leaf(id) => split.tab_of(*id).and_then(index).map(SavedPane::Leaf),
                Pane::Branch { axis, ratio, a, b } => {
                    match (walk(split, a, index), walk(split, b, index)) {
                        (Some(a), Some(b)) => Some(SavedPane::Branch {
                            below: *axis == Axis::Col,
                            ratio: *ratio,
                            a: Box::new(a),
                            b: Box::new(b),
                        }),
                        (Some(only), None) | (None, Some(only)) => Some(only),
                        (None, None) => None,
                    }
                }
            }
        }
        let saved = walk(self, &self.tree, index)?;
        matches!(saved, SavedPane::Branch { .. }).then_some(saved)
    }

    /// The split a kept tree names, each index made a tab by `tab`. A lost
    /// tab is left out and the part beside it takes its room; a tab named
    /// twice, or more than [`MAX_PANES`] leaves, drops the whole split, as
    /// do fewer than two panes. A ratio that is not a number becomes even.
    pub fn from_saved(saved: &SavedPane, tab: &dyn Fn(usize) -> Option<String>) -> Option<Self> {
        fn leaves(saved: &SavedPane) -> usize {
            match saved {
                SavedPane::Leaf(_) => 1,
                SavedPane::Branch { a, b, .. } => leaves(a).saturating_add(leaves(b)),
            }
        }
        fn build(
            saved: &SavedPane,
            tab: &dyn Fn(usize) -> Option<String>,
            tabs: &mut Vec<(ItemId, String)>,
        ) -> Option<Pane> {
            match saved {
                SavedPane::Leaf(index) => {
                    let name = tab(*index)?;
                    let id = ItemId::from(tabs.len() as u128 + 1);
                    tabs.push((id, name));
                    Some(Pane::Leaf(id))
                }
                SavedPane::Branch { below, ratio, a, b } => {
                    match (build(a, tab, tabs), build(b, tab, tabs)) {
                        (Some(a), Some(b)) => Some(Pane::Branch {
                            axis: if *below { Axis::Col } else { Axis::Row },
                            ratio: clamp_ratio(*ratio),
                            a: Box::new(a),
                            b: Box::new(b),
                        }),
                        (Some(only), None) | (None, Some(only)) => Some(only),
                        (None, None) => None,
                    }
                }
            }
        }
        if leaves(saved) > MAX_PANES {
            return None;
        }
        let mut tabs = Vec::new();
        let tree = build(saved, tab, &mut tabs)?;
        let mut names: Vec<&str> = tabs.iter().map(|(_, name)| name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        if tabs.len() < 2 || names.len() != tabs.len() {
            return None;
        }
        let next = tabs.len() as u128 + 1;
        Some(Self { tree, tabs, next })
    }
}

/// Which shown page a pencil tap or squeeze goes to, and whether its hover
/// point goes with it. `under` is the tab whose shown page view holds the
/// pencil's point, when there is a point. The page under the pencil gets
/// it, with the point; with no page under the point, the active tab gets
/// it with no point, so one site never hears where the pencil is over
/// another.
pub fn pencil_target<'a>(active: &'a str, under: Option<&'a str>) -> (&'a str, bool) {
    match under {
        Some(tab) => (tab, true),
        None => (active, false),
    }
}

/// Whether two panes would show tabs of two spaces: both tabs are in a
/// space, and not the same one. An applet's tab is in no space, so it
/// stands beside a page of any space.
pub fn spaces_differ(a: Option<&str>, b: Option<&str>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a != b)
}

/// The longest pane name a label carries, in characters.
const MAX_NAME: usize = 60;

/// What a pane shows, in a few words, for VoiceOver: an applet's name, a
/// page's title, else its host; "New Tab" for the start page.
pub fn pane_name(url: &str, title: &str) -> String {
    if let Some(name) = crate::applet::applet_name_of(url) {
        return name;
    }
    if url.is_empty() || url == crate::model::NEW_TAB_URL {
        return "New Tab".into();
    }
    let title = title.trim();
    let name = if title.is_empty() {
        url::Url::parse(url)
            .ok()
            .and_then(|parsed| parsed.host_str().map(str::to_owned))
            .unwrap_or_else(|| url.to_owned())
    } else {
        title.to_owned()
    };
    match name.char_indices().nth(MAX_NAME) {
        Some((cut, _)) => format!("{}…", &name[..cut]),
        None => name,
    }
}

/// The names of one side of a divider: one pane's name, or several, by
/// commas.
pub fn side_name(names: &[String]) -> String {
    names.join(", ")
}

/// A divider's VoiceOver label: it names both sides and says where each is.
/// Between two single panes side by side, their names are enough.
pub fn divider_label(upright: bool, first: &[String], second: &[String]) -> String {
    let (a, b) = if upright {
        ("on the left", "on the right")
    } else {
        ("above", "below")
    };
    if upright && first.len() == 1 && second.len() == 1 {
        format!("Divider between {} and {}", first[0], second[0])
    } else {
        format!(
            "Divider between {} {a} and {} {b}",
            side_name(first),
            side_name(second)
        )
    }
}

/// A divider's VoiceOver value: each side's share, a side of several panes
/// named by where it is.
pub fn divider_value(ratio: f64, upright: bool, first: &[String], second: &[String]) -> String {
    let share = percent(ratio);
    let (a, b) = if upright {
        ("left", "right")
    } else {
        ("top", "bottom")
    };
    let name = |names: &[String], side: &str| match names {
        [one] => one.clone(),
        _ => format!("{side} side"),
    };
    format!(
        "{} {share} percent, {} {} percent",
        name(first, a),
        name(second, b),
        100 - share.min(100)
    )
}

/// What VoiceOver says when a shortcut moves the focus to a pane.
pub fn focused_text(name: &str) -> String {
    format!("Focused pane: {name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_panes_never_show_two_spaces() {
        // (name, space of one pane, space of the other, differ)
        let cases = [
            ("one space", Some("home"), Some("home"), false),
            ("two spaces", Some("home"), Some("work"), true),
            ("an applet is in no space", None, Some("work"), false),
            ("spaces are not open", None, None, false),
        ];
        for (name, a, b, differ) in cases {
            assert_eq!(spaces_differ(a, b), differ, "{name}");
            assert_eq!(spaces_differ(b, a), differ, "{name}, either way");
        }
    }

    #[test]
    fn a_pencil_event_goes_to_the_page_under_it_or_the_active_one_with_no_point() {
        // (name, active, under, expected target, hover kept)
        let cases = [
            ("over the focused pane", "a", Some("a"), "a", true),
            ("over the other pane", "a", Some("b"), "b", true),
            ("over no page: the gap or the bars", "a", None, "a", false),
        ];
        for (name, active, under, target, hover) in cases {
            assert_eq!(pencil_target(active, under), (target, hover), "{name}");
        }
    }

    #[test]
    fn pane_name_cases() {
        let long = "x".repeat(80);
        // (name, url, title, expected)
        let cases = [
            ("an applet", "applet://lara/", "Lära", "lara".to_owned()),
            ("the start page", "about:blank", "", "New Tab".to_owned()),
            (
                "a title",
                "https://example.com/a",
                " Example ",
                "Example".to_owned(),
            ),
            (
                "no title: the host",
                "https://example.com/a",
                "",
                "example.com".to_owned(),
            ),
            (
                "a long title is cut",
                "https://a.test/",
                &long,
                format!("{}…", "x".repeat(60)),
            ),
        ];
        for (name, url, title, expected) in cases {
            assert_eq!(pane_name(url, title), expected, "{name}");
        }
    }

    #[test]
    fn a_divider_names_both_sides_their_shares_and_which_way_it_stands() {
        let names = |list: &[&str]| list.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        let (lara, page, two) = (
            names(&["lara"]),
            names(&["example.com"]),
            names(&["a", "b"]),
        );
        // (name, upright, first, second, label, value at 0.4)
        let cases = [
            (
                "two panes side by side",
                true,
                &lara,
                &page,
                "Divider between lara and example.com",
                "lara 40 percent, example.com 60 percent",
            ),
            (
                "two stacked",
                false,
                &lara,
                &page,
                "Divider between lara above and example.com below",
                "lara 40 percent, example.com 60 percent",
            ),
            (
                "a stack beside a pane",
                true,
                &two,
                &page,
                "Divider between a, b on the left and example.com on the right",
                "left side 40 percent, example.com 60 percent",
            ),
            (
                "a pane over a row",
                false,
                &lara,
                &two,
                "Divider between lara above and a, b below",
                "lara 40 percent, bottom side 60 percent",
            ),
        ];
        for (name, upright, first, second, label, value) in cases {
            assert_eq!(divider_label(upright, first, second), label, "{name}");
            assert_eq!(divider_value(0.4, upright, first, second), value, "{name}");
        }
        assert_eq!(focused_text("lara"), "Focused pane: lara");
        assert_eq!(side_name(&names(&[])), "");
        assert_eq!(side_name(&names(&["a", "b", "c"])), "a, b, c");
    }

    fn area(x: f64, y: f64, width: f64, height: f64) -> PageRect {
        PageRect {
            x,
            y,
            width,
            height,
        }
    }

    /// An 11-inch iPad in landscape and upright.
    const LANDSCAPE: (f64, f64) = (1210.0, 834.0);
    const UPRIGHT: (f64, f64) = (834.0, 1210.0);

    fn whole(window: (f64, f64)) -> PageRect {
        area(0.0, 0.0, window.0, window.1)
    }

    /// a | (b over c): the tree most cases use.
    fn three() -> PaneSplit {
        let mut split = PaneSplit::two("a", "b", EVEN).unwrap();
        assert!(split.add("b", "c", Place::Below));
        split
    }

    #[test]
    fn two_refuses_one_tab_twice_and_keeps_its_order() {
        assert_eq!(PaneSplit::two("t1", "t1", EVEN), None);
        let split = PaneSplit::two("t1", "t2", EVEN).unwrap();
        assert_eq!(split.tabs(), ["t1", "t2"]);
        assert_eq!(split.count(), 2);
        assert!(split.contains("t2") && !split.contains("t3"));
        assert_eq!(split.cycle("t1", true), Some("t2"));
        assert_eq!(split.cycle("t2", true), Some("t1"), "wraps");
        assert_eq!(split.cycle("t1", false), Some("t2"), "wraps back");
        assert_eq!(split.cycle("t3", true), None);
    }

    #[test]
    fn add_cases() {
        let mut split = three();
        assert_eq!(split.tabs(), ["a", "b", "c"]);
        assert!(!split.add("a", "b", Place::Beside), "b is a pane already");
        assert!(!split.add("x", "d", Place::Beside), "x is no pane");
        assert!(split.add("a", "d", Place::Below));
        assert_eq!(split.tabs(), ["a", "d", "b", "c"], "reading order");
        assert_eq!(split.count(), MAX_PANES);
        assert!(!split.add("a", "e", Place::Beside), "four is the most");
        assert_eq!(split.cycle("d", true), Some("b"));
        assert_eq!(split.cycle("a", false), Some("c"));
    }

    #[test]
    fn remove_cases() {
        // (name, pane removed, what is left, the tabs after)
        let cases: [(&str, &str, Removed, &[&str]); 4] = [
            (
                "the left pane: the stack beside it takes its room",
                "a",
                Removed::Kept { heir: "b".into() },
                &["b", "c"],
            ),
            (
                "the top of the stack: the pane under it",
                "b",
                Removed::Kept { heir: "c".into() },
                &["a", "c"],
            ),
            (
                "the bottom of the stack: the pane above it",
                "c",
                Removed::Kept { heir: "b".into() },
                &["a", "b"],
            ),
            ("no pane", "x", Removed::NotIn, &["a", "b", "c"]),
        ];
        for (name, gone, left, after) in cases {
            let mut split = three();
            assert_eq!(split.remove(gone), left, "{name}");
            assert_eq!(split.tabs(), after, "{name}");
        }
        let mut split = PaneSplit::two("a", "b", EVEN).unwrap();
        assert_eq!(split.remove("b"), Removed::Ended { left: "a".into() });
        // A removed pane's room can take a new pane.
        let mut split = three();
        split.remove("c");
        assert!(split.add("b", "d", Place::Below));
        assert_eq!(split.tabs(), ["a", "b", "d"]);
    }

    #[test]
    fn ratio_cases() {
        // (name, asked, kept)
        let cases = [
            ("even", 0.5, 0.5),
            ("a third", 0.33, 0.33),
            ("too small", 0.01, RATIO_MIN),
            ("too big", 0.99, RATIO_MAX),
            ("not a number", f64::NAN, EVEN),
            ("infinite", f64::INFINITY, EVEN),
        ];
        for (name, asked, kept) in cases {
            let split = PaneSplit::two("a", "b", asked).unwrap();
            let ratio = split.ratio(&[]).unwrap();
            assert!((ratio - kept).abs() < 1e-9, "{name}: {ratio}");
        }
        let mut split = three();
        assert!(split.set_ratio(&[1], 0.6));
        assert!(!split.set_ratio(&[1], 0.6), "unchanged");
        assert!(split.set_ratio(&[1], 5.0));
        assert!((split.ratio(&[1]).unwrap() - RATIO_MAX).abs() < 1e-9);
        assert!(!split.set_ratio(&[0], 0.3), "a leaf has no divider");
        assert!(!split.set_ratio(&[7], 0.3), "no such path");
        assert_eq!(split.ratio(&[0]), None);
    }

    #[test]
    fn replace_cases() {
        let mut split = PaneSplit::two("a", "b", EVEN).unwrap();
        assert!(!split.replace("a", "b"), "b is shown already");
        assert!(!split.replace("x", "c"), "x is not shown");
        assert!(split.replace("b", "c"));
        assert_eq!(split.tabs(), ["a", "c"]);
        assert!(split.replace("a", "d"));
        assert_eq!(split.tabs(), ["d", "c"]);
    }

    #[test]
    fn percent_cases() {
        assert_eq!(percent(0.5), 50);
        assert_eq!(percent(0.333), 33);
        assert_eq!(percent(-1.0), 0, "kept in range");
        assert_eq!(percent(2.0), 100, "kept in range");
        assert_eq!(percent(f64::NAN), 50);
    }

    #[test]
    fn the_least_pane_sizes_decide_what_fits_and_what_is_offered() {
        // (name, window, whether two fit and how many more fit after them,
        // in a row and stacked)
        type Case = (&'static str, (f64, f64), (bool, usize), (bool, usize));
        let cases: [Case; 4] = [
            (
                "landscape: four in a row, four stacked",
                LANDSCAPE,
                (true, 2),
                (true, 2),
            ),
            (
                "upright: two in a row, four stacked",
                UPRIGHT,
                (true, 0),
                (true, 2),
            ),
            (
                "a Split View half: none",
                (605.0, 834.0),
                (false, 0),
                (false, 0),
            ),
            (
                "a short wide window: a row only",
                (1210.0, 400.0),
                (true, 2),
                (false, 0),
            ),
        ];
        for (name, window, beside, below) in cases {
            for (place, (two, more)) in [(Place::Beside, beside), (Place::Below, below)] {
                let mut split = PaneSplit::pair("a", "b", place, EVEN).unwrap();
                assert_eq!(
                    split.fits(window.0, window.1),
                    two,
                    "{name}: two fit, {place:?}"
                );
                let mut added = 0;
                // Each new pane goes after the last, in the same direction.
                while split.can_add(split.tabs().last().unwrap(), place, Some(window)) {
                    let last = split.tabs().last().map(|tab| (*tab).to_owned()).unwrap();
                    assert!(split.add(&last, &format!("n{added}"), place));
                    added += 1;
                }
                assert_eq!(added, more, "{name}: {place:?}");
            }
        }
        // An unknown window offers what the count allows.
        let split = three();
        assert!(split.can_add("a", Place::Beside, None));
        let mut full = three();
        full.add("a", "d", Place::Below);
        assert!(!full.can_add("a", Place::Beside, None), "four is the most");
    }

    #[test]
    fn two_pane_layout_cases() {
        // (name, window, region, ratio, expected left and right widths, or
        // None for the focused pane alone)
        type Case = (&'static str, (f64, f64), PageRect, f64, Option<(f64, f64)>);
        let cases: [Case; 9] = [
            (
                "landscape, even",
                LANDSCAPE,
                whole(LANDSCAPE),
                0.5,
                Some((601.0, 601.0)),
            ),
            (
                "landscape beside the sidebar",
                LANDSCAPE,
                area(320.0, 60.0, 890.0, 774.0),
                0.5,
                Some((441.0, 441.0)),
            ),
            (
                "upright fits",
                UPRIGHT,
                whole(UPRIGHT),
                0.5,
                Some((413.0, 413.0)),
            ),
            (
                "the narrow pane keeps its least width",
                UPRIGHT,
                whole(UPRIGHT),
                0.2,
                Some((280.0, 546.0)),
            ),
            (
                "a wide window lets the ratio reach its clamp",
                (1600.0, 1000.0),
                area(0.0, 0.0, 1600.0, 1000.0),
                0.1,
                Some((318.4, 1273.6)),
            ),
            (
                "half of a Split View is too narrow",
                (605.0, 834.0),
                area(0.0, 0.0, 605.0, 834.0),
                0.5,
                None,
            ),
            (
                "Stage Manager's small window is too narrow",
                (500.0, 600.0),
                area(0.0, 0.0, 500.0, 600.0),
                0.5,
                None,
            ),
            (
                "a region smaller than the panes' least: squeezed evenly",
                LANDSCAPE,
                area(0.0, 0.0, 408.0, 600.0),
                0.3,
                Some((200.0, 200.0)),
            ),
            (
                "an unknown window size",
                (f64::NAN, 834.0),
                area(0.0, 0.0, 900.0, 600.0),
                0.5,
                None,
            ),
        ];
        for (name, window, region, ratio, expected) in cases {
            let split = PaneSplit::two("left", "right", ratio).unwrap();
            let got = split.layout(window, region);
            match (got, expected) {
                (None, None) => {}
                (Some(got), Some((left, right))) => {
                    let (l, r) = (got.panes[0].1, got.panes[1].1);
                    assert_eq!(got.panes[0].0, "left", "{name}");
                    assert!((l.width - left).abs() < 0.01, "{name}: left {}", l.width);
                    assert!((r.width - right).abs() < 0.01, "{name}: right {}", r.width);
                    // Side by side with the gap between, filling the region.
                    assert!((l.x - region.x).abs() < 1e-9, "{name}");
                    assert!((r.x - (l.x + l.width + GAP)).abs() < 1e-9, "{name}");
                    assert!((r.x + r.width - (region.x + region.width)).abs() < 1e-9);
                    assert_eq!(l.height, region.height, "{name}");
                    let divider = &got.dividers[0];
                    assert!((divider.strip.x - (l.x + l.width)).abs() < 1e-9, "{name}");
                    assert!((divider.strip.width - GAP).abs() < 1e-9, "{name}");
                    assert!(divider.upright(), "{name}");
                }
                (got, expected) => panic!("{name}: {got:?} against {expected:?}"),
            }
        }
    }

    /// Every pane inside the region, none overlapping another, and each at
    /// least its least size.
    fn assert_tiled(name: &str, layout: &SplitLayout) {
        let r = layout.region;
        for (index, (tab, p)) in layout.panes.iter().enumerate() {
            assert!(
                p.x >= r.x - 1e-9 && p.y >= r.y - 1e-9,
                "{name}: {tab} starts outside"
            );
            assert!(
                p.right() <= r.right() + 1e-9 && p.bottom() <= r.bottom() + 1e-9,
                "{name}: {tab} ends outside"
            );
            assert!(
                p.width >= MIN_PANE - 1e-9,
                "{name}: {tab} is {} wide",
                p.width
            );
            assert!(
                p.height >= MIN_PANE_HEIGHT - 1e-9,
                "{name}: {tab} is {} tall",
                p.height
            );
            for (other, q) in &layout.panes[index + 1..] {
                assert!(p.intersect(*q).is_none(), "{name}: {tab} overlaps {other}");
            }
        }
    }

    #[test]
    fn four_panes_tile_the_page_area_with_a_divider_between_each_two_parts() {
        let mut split = three();
        assert!(split.add("a", "d", Place::Below));
        // (a over d) | (b over c), in landscape and with the bars showing.
        for (name, region) in [
            ("landscape", whole(LANDSCAPE)),
            (
                "beside the sidebar, under the bars",
                area(320.0, 60.0, 890.0, 774.0),
            ),
        ] {
            let layout = split.layout(LANDSCAPE, region).unwrap();
            assert_eq!(layout.panes.len(), 4, "{name}");
            assert_tiled(name, &layout);
            assert_eq!(layout.dividers.len(), 3, "{name}");
            let outer = layout.divider(&[]).unwrap();
            assert!(outer.upright(), "{name}");
            assert_eq!(outer.first, ["a", "d"], "{name}");
            assert_eq!(outer.second, ["b", "c"], "{name}");
            let left = layout.divider(&[0]).unwrap();
            assert!(!left.upright(), "{name}");
            assert_eq!(
                (left.first.as_slice(), left.second.as_slice()),
                (&["a".to_owned()][..], &["d".to_owned()][..])
            );
            // A stacked divider's target is 44 tall, centred on its gap, as
            // wide as its part.
            let target = left.target();
            assert!((target.height - TARGET).abs() < 1e-9, "{name}");
            assert!(
                (target.y + TARGET / 2.0 - (left.strip.y + GAP / 2.0)).abs() < 1e-9,
                "{name}"
            );
            assert!((target.width - left.strip.width).abs() < 1e-9, "{name}");
        }
    }

    #[test]
    fn a_stacked_divider_follows_a_drag_down() {
        let split = PaneSplit::pair("a", "b", Place::Below, EVEN).unwrap();
        let shown = split.layout(UPRIGHT, whole(UPRIGHT)).unwrap();
        let divider = &shown.dividers[0];
        let avail = UPRIGHT.1 - GAP;
        assert!((divider.ratio_at(10.0, 400.0 + GAP / 2.0) - 400.0 / avail).abs() < 1e-9);
        assert!((divider.ratio_at(10.0, 0.0) - RATIO_MIN).abs() < 1e-9);
        assert!((divider.ratio_at(10.0, 1e9) - RATIO_MAX).abs() < 1e-9);
        let (top, bottom) = (shown.panes[0].1, shown.panes[1].1);
        assert!((top.width - UPRIGHT.0).abs() < 1e-9);
        assert!((bottom.y - (top.bottom() + GAP)).abs() < 1e-9);
    }

    #[test]
    fn turning_keeps_the_ratio_kept_and_clamps_what_shows() {
        let split = PaneSplit::two("a", "b", 0.25).unwrap();
        let wide = split.layout(LANDSCAPE, whole(LANDSCAPE)).unwrap();
        assert!((wide.dividers[0].ratio - 0.25).abs() < 1e-9);
        let upright = split.layout(UPRIGHT, whole(UPRIGHT)).unwrap();
        assert!(
            upright.dividers[0].ratio > 0.25,
            "a narrower region clamps it"
        );
        assert!(
            (split.ratio(&[]).unwrap() - 0.25).abs() < 1e-9,
            "the kept ratio stays"
        );
    }

    #[test]
    fn the_divider_follows_a_drag_within_the_clamps() {
        let split = PaneSplit::two("a", "b", EVEN).unwrap();
        let shown = split.layout(LANDSCAPE, whole(LANDSCAPE)).unwrap();
        let divider = &shown.dividers[0];
        let avail = LANDSCAPE.0 - GAP;
        // The divider's middle at x: the left pane is x - GAP / 2 wide.
        let at = |x: f64| divider.ratio_at(x, 10.0);
        assert!((at(400.0 + GAP / 2.0) - 400.0 / avail).abs() < 1e-9);
        assert!((at(0.0) - RATIO_MIN.max(MIN_PANE / avail)).abs() < 1e-9);
        assert!((at(5000.0) - RATIO_MAX.min(1.0 - MIN_PANE / avail)).abs() < 1e-9);
        assert!((at(f64::NAN) - EVEN).abs() < 1e-9);
        // The target is 44 pt, centred on the gap, as tall as the panes.
        let target = divider.target();
        assert!((target.width - TARGET).abs() < 1e-9);
        assert!(
            (target.x + TARGET / 2.0 - (divider.strip.x + GAP / 2.0)).abs() < 1e-9,
            "centred"
        );
        assert_eq!(target.height, LANDSCAPE.1);
    }

    #[test]
    fn a_touch_finds_its_pane() {
        let split = PaneSplit::two("a", "b", EVEN).unwrap();
        let shown = split.layout(LANDSCAPE, whole(LANDSCAPE)).unwrap();
        assert_eq!(shown.pane_at(10.0, 10.0), Some("a"));
        assert_eq!(shown.pane_at(1200.0, 10.0), Some("b"));
        assert_eq!(shown.pane_at(604.0, 10.0), None, "the gap");
        assert_eq!(shown.rect_of("b").map(|r| r.x), Some(609.0));
        assert_eq!(shown.rect_of("c"), None);
    }

    #[test]
    fn focus_moves_to_the_next_pane_in_each_direction() {
        let shown = three().layout(LANDSCAPE, whole(LANDSCAPE)).unwrap();
        // (from, direction, to)
        let cases = [
            ("a", Dir::Right, Some("b")),
            ("a", Dir::Left, None),
            ("a", Dir::Up, None),
            ("a", Dir::Down, None),
            ("b", Dir::Left, Some("a")),
            ("c", Dir::Left, Some("a")),
            ("b", Dir::Down, Some("c")),
            ("c", Dir::Up, Some("b")),
            ("b", Dir::Up, None),
            ("c", Dir::Right, None),
            ("x", Dir::Right, None),
        ];
        for (from, dir, to) in cases {
            assert_eq!(shown.neighbour(from, dir), to, "{from} {dir:?}");
        }
        // Of two panes that way, the one sharing more of the edge.
        let mut split = three();
        split.set_ratio(&[1], 0.3);
        let shown = split.layout(LANDSCAPE, whole(LANDSCAPE)).unwrap();
        assert_eq!(shown.neighbour("a", Dir::Right), Some("c"));
    }

    #[test]
    fn the_divider_keys_move_the_nearest_divider_that_way() {
        let split = three();
        // (pane, axis, path)
        let cases: [(&str, Axis, Option<&[usize]>); 5] = [
            ("a", Axis::Row, Some(&[])),
            ("a", Axis::Col, None),
            ("b", Axis::Row, Some(&[])),
            ("b", Axis::Col, Some(&[1])),
            ("x", Axis::Row, None),
        ];
        for (pane, axis, path) in cases {
            assert_eq!(
                split.divider_toward(pane, axis).as_deref(),
                path,
                "{pane} {axis:?}"
            );
        }
        assert_eq!(Dir::Left.axis(), Axis::Row);
        assert_eq!(Dir::Down.axis(), Axis::Col);
        assert!(Dir::Up.sign() < 0.0 && Dir::Right.sign() > 0.0);
    }

    #[test]
    fn voiceover_reads_each_divider_between_the_parts_it_divides() {
        let shown = three().layout(LANDSCAPE, whole(LANDSCAPE)).unwrap();
        assert_eq!(
            shown.order,
            [
                Stop::Pane("a".into()),
                Stop::Divider(vec![]),
                Stop::Pane("b".into()),
                Stop::Divider(vec![1]),
                Stop::Pane("c".into()),
            ]
        );
    }

    #[test]
    fn a_kept_tree_comes_back_as_it_was() {
        let mut split = three();
        split.set_ratio(&[], 0.3);
        split.set_ratio(&[1], 0.7);
        let index = |tab: &str| ["a", "b", "c"].iter().position(|t| *t == tab);
        let saved = split.to_saved(&index).unwrap();
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedPane = serde_json::from_str(&json).unwrap();
        let tab = |at: usize| ["a", "b", "c"].get(at).map(|t| (*t).to_owned());
        let restored = PaneSplit::from_saved(&back, &tab).unwrap();
        assert_eq!(restored.tabs(), ["a", "b", "c"]);
        assert!((restored.ratio(&[]).unwrap() - 0.3).abs() < 1e-9);
        assert!((restored.ratio(&[1]).unwrap() - 0.7).abs() < 1e-9);
        let shown = restored.layout(LANDSCAPE, whole(LANDSCAPE)).unwrap();
        assert!(!shown.divider(&[1]).unwrap().upright(), "still stacked");
    }

    #[test]
    fn a_kept_tree_drops_what_it_cannot_show() {
        let leaf = |at: usize| Box::new(SavedPane::Leaf(at));
        let branch = |a: Box<SavedPane>, b: Box<SavedPane>| {
            Box::new(SavedPane::Branch {
                below: false,
                ratio: 0.5,
                a,
                b,
            })
        };
        let tab = |at: usize| (at < 9).then(|| format!("t{at}"));
        // (name, tree, the tabs back, or None for no split)
        let cases: [(&str, SavedPane, Option<&[&str]>); 6] = [
            ("two", *branch(leaf(0), leaf(1)), Some(&["t0", "t1"])),
            (
                "a lost tab: the part beside it takes its room",
                *branch(leaf(0), branch(leaf(1), leaf(99))),
                Some(&["t0", "t1"]),
            ),
            (
                "a lost tab of two: no split",
                *branch(leaf(0), leaf(99)),
                None,
            ),
            (
                "one tab twice",
                *branch(leaf(0), branch(leaf(1), leaf(0))),
                None,
            ),
            (
                "five leaves",
                *branch(
                    branch(leaf(0), leaf(1)),
                    branch(leaf(2), branch(leaf(3), leaf(4))),
                ),
                None,
            ),
            ("a leaf alone", SavedPane::Leaf(0), None),
        ];
        for (name, saved, expected) in cases {
            let back = PaneSplit::from_saved(&saved, &tab);
            assert_eq!(
                back.as_ref().map(PaneSplit::tabs).as_deref(),
                expected,
                "{name}"
            );
        }
        let odd = SavedPane::Branch {
            below: true,
            ratio: f64::NAN,
            a: leaf(0),
            b: leaf(1),
        };
        let back = PaneSplit::from_saved(&odd, &tab).unwrap();
        assert!(
            (back.ratio(&[]).unwrap() - EVEN).abs() < 1e-9,
            "not a number: even"
        );
        // A private pane is not kept; the part beside it takes its room.
        let split = three();
        let no_b = |tab: &str| match tab {
            "a" => Some(0),
            "c" => Some(1),
            _ => None,
        };
        assert_eq!(
            split.to_saved(&no_b),
            Some(*branch(leaf(0), Box::new(SavedPane::Leaf(1))))
        );
        let only_a = |tab: &str| (tab == "a").then_some(0);
        assert_eq!(split.to_saved(&only_a), None, "one pane is no split");
    }

    #[test]
    fn each_rounded_pane_sits_centred_in_its_own_rect() {
        use crate::layout::{Fit, Layout};
        let fit = Fit {
            safe: PageRect {
                x: 0.0,
                y: 24.0,
                width: 1210.0,
                height: 810.0,
            },
            scale: 2.0,
            phone: false,
        };
        let bars = Layout {
            top: 60.0,
            ..Layout::default()
        };
        // (name, ratio, each page's size, in reading order)
        let cases = [
            ("even", 0.5, [(600.0, 700.0), (600.0, 700.0)]),
            ("uneven", 0.3, [(350.0, 700.0), (800.0, 700.0)]),
            (
                "a pane too narrow to round keeps its rect",
                0.2,
                [(280.0, 774.0), (900.0, 700.0)],
            ),
        ];
        for (name, ratio, sizes) in cases {
            let base = bars.placement(1210.0, 834.0).unwrap();
            let split = PaneSplit::two("a", "b", ratio).unwrap();
            let layout = split.layout((1210.0, 834.0), base.frame).expect(name);
            let frames: Vec<PageRect> = layout
                .panes
                .iter()
                .map(|(_, rect)| base.pane(*rect).unwrap().rounded(fit, 1.0).frame)
                .collect();
            for (((_, rect), frame), (width, height)) in layout.panes.iter().zip(&frames).zip(sizes)
            {
                assert_eq!((frame.width, frame.height), (width, height), "{name}");
                assert_eq!(
                    frame.x - rect.x,
                    ((rect.width - width) / 2.0).floor(),
                    "{name}: centred across"
                );
                assert_eq!(
                    frame.y - rect.y,
                    ((rect.height - height) / 2.0).floor(),
                    "{name}: centred down"
                );
            }
            assert!(
                frames[1].x - frames[0].right() >= GAP,
                "{name}: the gap stays"
            );
        }
    }
}
