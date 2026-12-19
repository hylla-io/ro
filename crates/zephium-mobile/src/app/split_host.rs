//! The panes' dividers and focus mark on an iPad, the touch that focuses a
//! pane, and the order VoiceOver reads the panes in. The panes themselves
//! are page views that `super::pages` places; the math is `crate::split`.
//!
//! Each divider is a native view in the page host, above the page views,
//! over the gap between two parts. Its touch target is 44 points across. A
//! finger, Apple Pencil or a pointer drags it; a hardware keyboard moves it
//! with its own arrows once it has the focus, and from any pane with
//! Shift-Option-Command-Arrow; VoiceOver adjusts it (swipe up or down) and
//! its label names both sides. The focus mark is a thick ring around the
//! focused pane: a shape, not only a colour. A touch in another pane
//! focuses it, and so does the keyboard focus or VoiceOver's cursor moving
//! into it. VoiceOver reads the panes in layout order, each divider
//! between the parts it divides.

use std::cell::{Cell, RefCell};
use std::ptr::null_mut;

use objc2::encode::{Encode, Encoding};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSObjectProtocol, NSString};
use objc2_ui_kit::{UIGestureRecognizer, UIGestureRecognizerDelegate, UIResponder, UIView};
use tauri::AppHandle;

use super::{ops, page_host, pages};
use crate::layout::PageRect;
use crate::split::{self, SplitLayout, Stop};

/// `UIGestureRecognizerState` values (UIGestureRecognizer.h).
const STATE_BEGAN: isize = 1;
const STATE_CHANGED: isize = 2;
/// `UIKeyboardHIDUsage` of the arrows, Home and End (UIKeyConstants.h).
const KEY_RIGHT: isize = 0x4F;
const KEY_LEFT: isize = 0x50;
const KEY_DOWN: isize = 0x51;
const KEY_UP: isize = 0x52;
const KEY_HOME: isize = 0x4A;
const KEY_END: isize = 0x4D;
/// The ring around the focused pane, in points, and its inner edge.
const RING: f64 = 3.0;
const RING_EDGE: f64 = 1.0;
/// The grip drawn in the middle of a divider, in points: long along the
/// gap, thin across it.
const GRIP_THIN: f64 = 5.0;
const GRIP_LONG: f64 = 44.0;
/// How many steps up VoiceOver's focused element may be from its view.
const MAX_CONTAINERS: usize = 32;

// SAFETY: UIKit's notification name and user-info key for a focus update
// (UIFocusSystem.h, iOS 11); both are constant strings that live as long as
// the app, and UIKit is linked.
extern "C" {
    static UIFocusDidUpdateNotification: &'static NSString;
    static UIFocusUpdateContextKey: &'static NSString;
}

/// A `CGColorRef`, as UIColor `CGColor` returns it and CALayer
/// `setBorderColor:` takes it. The colour belongs to its UIColor.
#[repr(transparent)]
#[derive(Clone, Copy)]
struct CgColor(*const std::ffi::c_void);

// SAFETY: a pointer to the opaque `CGColor` struct, as CoreGraphics
// declares `CGColorRef`.
unsafe impl Encode for CgColor {
    const ENCODING: Encoding = Encoding::Pointer(&Encoding::Struct("CGColor", &[]));
}

/// The panes as they show now.
pub(crate) struct Shown {
    pub(crate) layout: SplitLayout,
    /// The focused pane's tab, the tab in front.
    pub(crate) focused: String,
    /// What each pane shows, as VoiceOver names it, by tab.
    pub(crate) names: Vec<(String, String)>,
    /// Each shown pane's page view, by tab; a start page or a failed load
    /// has none.
    pub(crate) views: Vec<(String, Retained<UIView>)>,
    /// Where the page area shows: the dividers and the ring stay in it.
    pub(crate) bounds: PageRect,
    /// Touches reach the panes: no sheet is open over them.
    pub(crate) touches: bool,
}

impl Shown {
    fn name(&self, tab: &str) -> String {
        self.names
            .iter()
            .find(|(id, _)| id == tab)
            .map(|(_, name)| name.clone())
            .unwrap_or_default()
    }

    /// Whether the divider at `path` stands upright, and the names of the
    /// panes on each side of it.
    fn sides(&self, path: &[usize]) -> Option<(bool, Vec<String>, Vec<String>)> {
        let divider = self.layout.divider(path)?;
        let names = |tabs: &[String]| tabs.iter().map(|tab| self.name(tab)).collect();
        Some((
            divider.upright(),
            names(&divider.first),
            names(&divider.second),
        ))
    }
}

pub(crate) struct DividerIvars {
    app: AppHandle,
    /// The divider of the tree this view draws; empty paths name the root.
    path: RefCell<Vec<usize>>,
    /// It stands between a left and a right part.
    upright: Cell<bool>,
}

define_class!(
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ZephiumSplitDivider"]
    #[ivars = DividerIvars]
    /// One divider between two parts; see the module docs.
    pub(crate) struct Divider;

    impl Divider {
        #[unsafe(method(canBecomeFocused))]
        fn can_become_focused(&self) -> Bool {
            Bool::new(!self.isHidden())
        }

        #[unsafe(method(accessibilityIncrement))]
        fn accessibility_increment(&self) {
            self.step(split::STEP);
        }

        #[unsafe(method(accessibilityDecrement))]
        fn accessibility_decrement(&self) {
            self.step(-split::STEP);
        }

        #[unsafe(method(pressesBegan:withEvent:))]
        fn presses_began(&self, presses: &AnyObject, event: Option<&AnyObject>) {
            match self.key_step(key(presses)) {
                Some(by) => self.step(by),
                // SAFETY: UIResponder `pressesBegan:withEvent:`; what this
                // view does not handle goes on up the chain.
                None => unsafe {
                    let () = msg_send![super(self), pressesBegan: presses, withEvent: event];
                },
            }
        }

        #[unsafe(method(pressesEnded:withEvent:))]
        fn presses_ended(&self, presses: &AnyObject, event: Option<&AnyObject>) {
            if self.key_step(key(presses)).is_none() {
                // SAFETY: as above.
                unsafe {
                    let () = msg_send![super(self), pressesEnded: presses, withEvent: event];
                }
            }
        }
    }
);

impl Divider {
    /// How far a key moves this divider: its own arrows a step, Home and
    /// End to the ends; `None` for any other key.
    fn key_step(&self, key: Option<isize>) -> Option<f64> {
        let upright = self.ivars().upright.get();
        match key? {
            KEY_LEFT if upright => Some(-split::STEP),
            KEY_RIGHT if upright => Some(split::STEP),
            KEY_UP if !upright => Some(-split::STEP),
            KEY_DOWN if !upright => Some(split::STEP),
            KEY_HOME => Some(-1.0),
            KEY_END => Some(1.0),
            _ => None,
        }
    }

    /// Moves this divider by `by` and says the new shares at once, so
    /// VoiceOver reads them after an adjustment.
    fn step(&self, by: f64) {
        let path = self.ivars().path.borrow().clone();
        if let Ok(ratio) = ops::step_divider(&self.ivars().app, &path, by) {
            let value = with_split(|host| {
                let (upright, first, second) = host.shown.as_ref()?.sides(&path)?;
                Some(split::divider_value(ratio, upright, &first, &second))
            })
            .flatten();
            if let Some(value) = value {
                set_text(self, Spoken::Value, &value);
            }
        }
    }
}

pub(crate) struct ControlIvars {
    app: AppHandle,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ZephiumSplitControl"]
    #[ivars = ControlIvars]
    /// Target and delegate of the dividers' drags and the pane touch, and
    /// the watcher of the keyboard focus and VoiceOver's cursor.
    pub(crate) struct Control;

    impl Control {
        #[unsafe(method(drag:))]
        fn drag(&self, recognizer: &UIGestureRecognizer) {
            let phase = state(recognizer);
            let moved = with_split(|host| {
                let view = recognizer.view()?;
                let divider = host
                    .dividers
                    .iter()
                    .find(|divider| std::ptr::eq(Retained::as_ptr(divider).cast::<UIView>(), &*view))?;
                let path = divider.ivars().path.borrow().clone();
                let shown = host.shown.as_ref()?;
                let space = divider.superview();
                let at = recognizer.locationInView(space.as_deref());
                let ratio = shown.layout.divider(&path)?.ratio_at(at.x, at.y);
                Some((path, ratio))
            })
            .flatten();
            if let Some((path, ratio)) = moved {
                let done = !matches!(phase, STATE_BEGAN | STATE_CHANGED);
                ops::set_split_ratio(&self.ivars().app, &path, ratio, done);
            }
        }

        #[unsafe(method(paneTouch:))]
        fn pane_touch(&self, recognizer: &UIGestureRecognizer) {
            if state(recognizer) != STATE_BEGAN {
                return;
            }
            let tab = with_split(|host| {
                let shown = host.shown.as_ref()?;
                // A divider's 44 pt target reaches into the panes beside
                // it: a drag that starts there moves the divider and leaves
                // the focus where it is.
                let on_divider = host.dividers.iter().any(|divider| {
                    let at = recognizer.locationInView(Some(divider));
                    let size = divider.bounds().size;
                    !divider.isHidden()
                        && at.x >= 0.0
                        && at.x < size.width
                        && at.y >= 0.0
                        && at.y < size.height
                });
                if on_divider {
                    return None;
                }
                let space = recognizer.view();
                let at = recognizer.locationInView(space.as_deref());
                let tab = shown.layout.pane_at(at.x, at.y)?;
                (tab != shown.focused).then(|| tab.to_owned())
            })
            .flatten();
            if let Some(tab) = tab {
                let app = &self.ivars().app;
                match ops::activate(app, &tab) {
                    // A touch moved the focus: VoiceOver hears where.
                    Ok(()) => ops::announce_focused(app, &tab),
                    Err(error) => eprintln!("zephium-mobile: the pane was not focused: {error}"),
                }
            }
        }

        #[unsafe(method(focusUpdated:))]
        fn focus_updated(&self, note: &AnyObject) {
            // SAFETY: NSNotification `userInfo`, NSDictionary
            // `objectForKey:` and UIFocusUpdateContext `nextFocusedItem`
            // (nullable), on the main thread.
            let item = unsafe {
                let info: Option<Retained<AnyObject>> = msg_send![note, userInfo];
                info.and_then(|info| {
                    let context: Option<Retained<AnyObject>> =
                        msg_send![&*info, objectForKey: UIFocusUpdateContextKey];
                    context.and_then(|context| {
                        let item: Option<Retained<AnyObject>> =
                            msg_send![&*context, nextFocusedItem];
                        item
                    })
                })
            };
            if let Some(item) = item {
                entered(&self.ivars().app, &item);
            }
        }

        #[unsafe(method(elementFocused:))]
        fn element_focused(&self, note: &AnyObject) {
            // SAFETY: NSNotification `userInfo` and NSDictionary
            // `objectForKey:` with UIKit's focused-element key (iOS 9), on
            // the main thread.
            let element = unsafe {
                let info: Option<Retained<AnyObject>> = msg_send![note, userInfo];
                info.and_then(|info| {
                    let element: Option<Retained<AnyObject>> = msg_send![
                        &*info,
                        objectForKey: objc2_ui_kit::UIAccessibilityFocusedElementKey
                    ];
                    element
                })
            };
            if let Some(element) = element {
                entered(&self.ivars().app, &element);
            }
        }

        #[unsafe(method(gestureRecognizer:shouldRecognizeSimultaneouslyWithGestureRecognizer:))]
        fn simultaneous(&self, _recognizer: &AnyObject, _other: &AnyObject) -> Bool {
            // The pane touch only watches; the page keeps its own gestures.
            Bool::YES
        }
    }

    unsafe impl NSObjectProtocol for Control {}
    unsafe impl UIGestureRecognizerDelegate for Control {}
);

struct SplitHost {
    /// One view for each divider there can be, in the tree's order; those
    /// not needed now are hidden.
    dividers: Vec<Retained<Divider>>,
    mark: Retained<UIView>,
    /// Kept alive here: recognizers and the notification centre hold their
    /// target weakly.
    _control: Retained<Control>,
    pane_touch: Retained<UIGestureRecognizer>,
    shown: Option<Shown>,
    /// The panes VoiceOver last heard of, in order: a change tells it the
    /// layout changed.
    heard: Vec<Stop>,
}

thread_local! {
    static SPLIT: RefCell<Option<SplitHost>> = const { RefCell::new(None) };
}

/// Runs `work` on the split's views, if they exist and are not in use
/// further up the stack.
fn with_split<T>(work: impl FnOnce(&mut SplitHost) -> T) -> Option<T> {
    SPLIT
        .try_with(|host| {
            let mut host = host.try_borrow_mut().ok()?;
            host.as_mut().map(work)
        })
        .ok()
        .flatten()
}

/// Whether this is an iPad: an iPhone never splits.
pub(crate) fn is_pad() -> bool {
    super::device_model().is_some_and(|model| model.starts_with("iPad"))
}

/// The panes as they show now: their layout and the focused pane's tab. On
/// the main thread.
pub(crate) fn shown_layout() -> Option<(SplitLayout, String)> {
    with_split(|host| {
        host.shown
            .as_ref()
            .map(|shown| (shown.layout.clone(), shown.focused.clone()))
    })
    .flatten()
}

/// Whether a touch at `point` (window points) lands on a divider that
/// shows: the page host then lets it through to the divider. On the main
/// thread.
pub(crate) fn takes_touch(point: CGPoint) -> bool {
    with_split(|host| {
        host.dividers.iter().any(|divider| {
            let f = divider.frame();
            !divider.isHidden()
                && point.x >= f.origin.x
                && point.x < f.origin.x + f.size.width
                && point.y >= f.origin.y
                && point.y < f.origin.y + f.size.height
        })
    })
    .unwrap_or(false)
}

/// What VoiceOver reads in the page host while panes show: each shown
/// pane's page view and each divider, in layout order. `None` while no
/// panes show or a sheet is over them: the host's own order holds. On the
/// main thread.
pub(crate) fn reading_order() -> Option<Retained<NSArray<AnyObject>>> {
    with_split(|host| {
        let shown = host.shown.as_ref().filter(|shown| shown.touches)?;
        let items: Vec<Retained<AnyObject>> = shown
            .layout
            .order
            .iter()
            .filter_map(|stop| match stop {
                Stop::Pane(tab) => shown
                    .views
                    .iter()
                    .find(|(id, _)| id == tab)
                    .map(|(_, view)| view.clone().into_super().into_super().into_super()),
                Stop::Divider(path) => host
                    .dividers
                    .iter()
                    .find(|d| !d.isHidden() && *d.ivars().path.borrow() == *path)
                    .map(|d| {
                        d.clone()
                            .into_super()
                            .into_super()
                            .into_super()
                            .into_super()
                    }),
            })
            .collect();
        Some(NSArray::from_retained_slice(&items))
    })
    .flatten()
}

/// The keyboard focus or VoiceOver's cursor moved to `item`: when it is in
/// a pane that is not focused, that pane takes the focus, so the address
/// bar, the shortcuts and the ring follow it. Nothing is said: the person
/// already hears where they are.
fn entered(app: &AppHandle, item: &AnyObject) {
    let Some(view) = view_of(item) else {
        return;
    };
    let Some(tab) = pages::pane_holding(&view) else {
        return;
    };
    let other = with_split(|host| {
        host.shown
            .as_ref()
            .is_some_and(|shown| shown.focused != tab && shown.layout.rect_of(&tab).is_some())
    })
    .unwrap_or(false);
    if other {
        if let Err(error) = ops::activate(app, &tab) {
            eprintln!("zephium-mobile: the pane was not focused: {error}");
        }
    }
}

/// The view `item` is, or the nearest view among its accessibility
/// containers: a page's VoiceOver elements are not views themselves.
fn view_of(item: &AnyObject) -> Option<Retained<UIView>> {
    let view_class = class_named(c"UIView")?;
    let mut at: Retained<AnyObject> = item.retain();
    for _ in 0..MAX_CONTAINERS {
        // SAFETY: NSObject `isKindOfClass:` and `respondsToSelector:`, and
        // UIAccessibility `accessibilityContainer` (nullable), on the main
        // thread. A view is cast only once it is known to be one.
        unsafe {
            let is_view: bool = msg_send![&*at, isKindOfClass: view_class];
            if is_view {
                return Some(Retained::cast_unchecked(at));
            }
            let can: bool = msg_send![&*at, respondsToSelector: sel!(accessibilityContainer)];
            if !can {
                return None;
            }
            let up: Option<Retained<AnyObject>> = msg_send![&*at, accessibilityContainer];
            at = up?;
        }
    }
    None
}

fn state(recognizer: &AnyObject) -> isize {
    // SAFETY: UIGestureRecognizer `state` (NSInteger), on the main thread.
    unsafe { msg_send![recognizer, state] }
}

/// The key code of the first of `presses` that has a key.
fn key(presses: &AnyObject) -> Option<isize> {
    // SAFETY: NSSet `allObjects`, NSArray access, UIPress `key` (iOS 13.4,
    // nullable) and UIKey `keyCode`, on the main thread.
    unsafe {
        let list: Retained<AnyObject> = msg_send![presses, allObjects];
        let total: usize = msg_send![&*list, count];
        (0..total).find_map(|index| {
            let press: Retained<AnyObject> = msg_send![&*list, objectAtIndex: index];
            let key: Option<Retained<AnyObject>> = msg_send![&*press, key];
            key.map(|key| {
                let code: isize = msg_send![&*key, keyCode];
                code
            })
        })
    }
}

fn cg_rect(rect: PageRect) -> CGRect {
    CGRect {
        origin: CGPoint::new(rect.x, rect.y),
        size: CGSize::new(rect.width, rect.height),
    }
}

fn class_named(name: &std::ffi::CStr) -> Option<&'static AnyClass> {
    AnyClass::get(name)
}

/// A UIColor by its class getter (`labelColor`, `systemBlueColor`, ...).
fn color(getter: Sel) -> Option<Retained<AnyObject>> {
    let class = class_named(c"UIColor")?;
    // SAFETY: a UIColor class getter that takes nothing and returns a
    // colour, on the main thread; every getter used here is iOS 13.
    unsafe { msg_send![class, performSelector: getter] }
}

fn set_background(view: &AnyObject, color: Option<&AnyObject>) {
    // SAFETY: UIView `setBackgroundColor:` (nullable), on the main thread.
    unsafe {
        let () = msg_send![view, setBackgroundColor: color];
    }
}

/// What VoiceOver reads of a view: its label, or its value.
#[derive(Clone, Copy)]
enum Spoken {
    Label,
    Value,
}

fn set_text(view: &AnyObject, spoken: Spoken, text: &str) {
    let text = NSString::from_str(text);
    // SAFETY: UIAccessibility `setAccessibilityLabel:` and
    // `setAccessibilityValue:` with a string, on the main thread.
    unsafe {
        match spoken {
            Spoken::Label => {
                let () = msg_send![view, setAccessibilityLabel: &*text];
            }
            Spoken::Value => {
                let () = msg_send![view, setAccessibilityValue: &*text];
            }
        }
    }
}

/// A ring of `width` in `color` drawn inside `view`'s edge.
fn ring(view: &UIView, width: f64, color: Option<&AnyObject>, radius: f64) {
    // SAFETY: CALayer border and corner setters and UIColor `CGColor`
    // (the UIColor outlives the call that reads it), on the main thread.
    unsafe {
        let layer: Retained<AnyObject> = msg_send![view, layer];
        let () = msg_send![&*layer, setBorderWidth: width];
        let () = msg_send![&*layer, setCornerRadius: radius];
        if let Some(color) = color {
            let cg: CgColor = msg_send![color, CGColor];
            let () = msg_send![&*layer, setBorderColor: cg];
        }
    }
}

/// A plain view, made on the main thread.
fn plain_view(mtm: MainThreadMarker, frame: CGRect) -> Retained<UIView> {
    // SAFETY: UIView's designated initializer.
    unsafe { msg_send![UIView::alloc(mtm), initWithFrame: frame] }
}

fn recognizer(
    class: &std::ffi::CStr,
    target: &Control,
    action: Sel,
) -> Option<Retained<UIGestureRecognizer>> {
    let class = class_named(class)?;
    // SAFETY: UIGestureRecognizer's designated initializer with a target and
    // its action; recognizers keep the target weakly, and `SplitHost`
    // keeps it.
    unsafe {
        let made: Allocated<UIGestureRecognizer> = msg_send![class, alloc];
        let made: Retained<UIGestureRecognizer> =
            msg_send![made, initWithTarget: target, action: action];
        Some(made)
    }
}

/// One divider view, hidden, with its line, its grip, its VoiceOver role
/// and its pointer effect; `None` without UIKit's drag recognizer.
fn make_divider(
    mtm: MainThreadMarker,
    app: &AppHandle,
    control: &Control,
) -> Option<Retained<Divider>> {
    let zero = CGRect {
        origin: CGPoint::new(0.0, 0.0),
        size: CGSize::new(split::TARGET, split::TARGET),
    };
    let this = Divider::alloc(mtm).set_ivars(DividerIvars {
        app: app.clone(),
        path: RefCell::new(Vec::new()),
        upright: Cell::new(true),
    });
    // SAFETY: UIView's designated initializer.
    let divider: Retained<Divider> = unsafe { msg_send![super(this), initWithFrame: zero] };
    divider.setHidden(true);
    // The gap, filled, and a grip in its middle; both follow the divider
    // and stay centred in its target.
    let line = plain_view(mtm, zero);
    line.setUserInteractionEnabled(false);
    set_background(&line, color(sel!(opaqueSeparatorColor)).as_deref());
    divider.addSubview(&line);
    let grip = plain_view(mtm, zero);
    grip.setUserInteractionEnabled(false);
    set_background(&grip, color(sel!(secondaryLabelColor)).as_deref());
    ring(&grip, 0.0, None, GRIP_THIN / 2.0);
    divider.addSubview(&grip);
    // SAFETY: UIAccessibility setters, the adjustable trait (iOS 2) and
    // UIPointerInteraction (iOS 13.4, guarded), on the main thread.
    unsafe {
        let () = msg_send![&*divider, setIsAccessibilityElement: true];
        let traits = objc2_ui_kit::UIAccessibilityTraitAdjustable;
        let () = msg_send![&*divider, setAccessibilityTraits: traits];
        if let Some(pointer) = class_named(c"UIPointerInteraction") {
            let made: Allocated<AnyObject> = msg_send![pointer, alloc];
            let interaction: Retained<AnyObject> =
                msg_send![made, initWithDelegate: null_mut::<AnyObject>()];
            let () = msg_send![&*divider, addInteraction: &*interaction];
        }
    }
    let drag = recognizer(c"UIPanGestureRecognizer", control, sel!(drag:))?;
    divider.addGestureRecognizer(&drag);
    Some(divider)
}

/// Watches the keyboard focus and VoiceOver's cursor for a move into
/// another pane.
fn observe_focus(control: &Control) {
    let Some(center_class) = class_named(c"NSNotificationCenter") else {
        return;
    };
    // SAFETY: NSNotificationCenter `defaultCenter` and
    // `addObserver:selector:name:object:` with methods of the observer that
    // take the notification; the observer lives as long as the app, and
    // both names are UIKit's constant strings.
    unsafe {
        let center: Retained<AnyObject> = msg_send![center_class, defaultCenter];
        let watched: [(&NSString, Sel); 2] = [
            (UIFocusDidUpdateNotification, sel!(focusUpdated:)),
            (
                objc2_ui_kit::UIAccessibilityElementFocusedNotification,
                sel!(elementFocused:),
            ),
        ];
        for (name, selector) in watched {
            let () = msg_send![
                &*center,
                addObserver: control,
                selector: selector,
                name: name,
                object: null_mut::<AnyObject>()
            ];
        }
    }
}

/// Makes the dividers, the ring, the pane touch and the focus watch once,
/// in the page host above the page views.
fn ensure(mtm: MainThreadMarker, app: &AppHandle) {
    if SPLIT.with_borrow(Option::is_some) {
        return;
    }
    let Some((container, _button)) = page_host::layers() else {
        return;
    };
    let zero = CGRect {
        origin: CGPoint::new(0.0, 0.0),
        size: CGSize::new(split::TARGET, split::TARGET),
    };
    let control = Control::alloc(mtm).set_ivars(ControlIvars { app: app.clone() });
    // SAFETY: NSObject's designated initializer.
    let control: Retained<Control> = unsafe { msg_send![super(control), init] };
    let Some(dividers) = (1..split::MAX_PANES)
        .map(|_| make_divider(mtm, app, &control))
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };

    let mark = plain_view(mtm, zero);
    mark.setUserInteractionEnabled(false);
    mark.setHidden(true);
    // SAFETY: UIAccessibility `setAccessibilityElementsHidden:`: the ring is
    // drawing only; the focused pane is the tab in front.
    unsafe {
        let () = msg_send![&*mark, setAccessibilityElementsHidden: true];
    }
    ring(&mark, RING, color(sel!(systemBlueColor)).as_deref(), 6.0);
    // A thin edge inside the ring keeps it clear on a page of the same hue.
    let edge = plain_view(mtm, zero);
    edge.setUserInteractionEnabled(false);
    ring(
        &edge,
        RING_EDGE,
        color(sel!(systemBackgroundColor)).as_deref(),
        4.0,
    );
    mark.addSubview(&edge);
    page_host::raise(&mark);
    for divider in &dividers {
        page_host::raise(divider);
    }

    let Some(pane_touch) = recognizer(c"UILongPressGestureRecognizer", &control, sel!(paneTouch:))
    else {
        return;
    };
    // SAFETY: UILongPressGestureRecognizer and UIGestureRecognizer property
    // setters: it begins at touch down and only watches, delaying and
    // cancelling nothing; on the main thread.
    unsafe {
        let () = msg_send![&*pane_touch, setMinimumPressDuration: 0.0f64];
        let () = msg_send![&*pane_touch, setAllowableMovement: f64::MAX];
        let () = msg_send![&*pane_touch, setCancelsTouchesInView: false];
        let () = msg_send![&*pane_touch, setDelaysTouchesBegan: false];
        let () = msg_send![&*pane_touch, setDelaysTouchesEnded: false];
        let () = msg_send![&*pane_touch, setDelegate: &*control];
    }
    pane_touch.setEnabled(false);
    container.addGestureRecognizer(&pane_touch);
    observe_focus(&control);
    SPLIT.with_borrow_mut(|host| {
        *host = Some(SplitHost {
            dividers,
            mark,
            _control: control,
            pane_touch,
            shown: None,
            heard: Vec::new(),
        });
    });
}

/// The part of `rect` inside `bounds`.
fn within(rect: PageRect, bounds: PageRect) -> Option<PageRect> {
    rect.intersect(bounds)
}

/// Lays out one divider view over `target`, its line and grip along it.
fn place_divider(divider: &Divider, target: PageRect, upright: bool) {
    divider.setFrame(cg_rect(target));
    let subviews = divider.subviews();
    let (line, grip) = if upright {
        (
            PageRect {
                x: (target.width - split::GAP) / 2.0,
                y: 0.0,
                width: split::GAP,
                height: target.height,
            },
            PageRect {
                x: (target.width - GRIP_THIN) / 2.0,
                y: ((target.height - GRIP_LONG) / 2.0).max(0.0),
                width: GRIP_THIN,
                height: GRIP_LONG.min(target.height),
            },
        )
    } else {
        (
            PageRect {
                x: 0.0,
                y: (target.height - split::GAP) / 2.0,
                width: target.width,
                height: split::GAP,
            },
            PageRect {
                x: ((target.width - GRIP_LONG) / 2.0).max(0.0),
                y: (target.height - GRIP_THIN) / 2.0,
                width: GRIP_LONG.min(target.width),
                height: GRIP_THIN,
            },
        )
    };
    if let Some(view) = subviews.iter().next() {
        view.setFrame(cg_rect(line));
    }
    if let Some(view) = subviews.iter().nth(1) {
        view.setFrame(cg_rect(grip));
    }
}

/// Shows the dividers and the ring for `shown`, or hides them. On the main
/// thread.
pub(crate) fn update(app: &AppHandle, shown: Option<Shown>) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    if shown.is_some() {
        ensure(mtm, app);
    }
    let changed = with_split(|host| {
        let touches = shown.as_ref().is_some_and(|s| s.touches);
        host.pane_touch.setEnabled(touches);
        let wanted: &[split::DividerAt] = match &shown {
            Some(s) if s.touches => &s.layout.dividers,
            _ => &[],
        };
        for (index, divider) in host.dividers.iter().enumerate() {
            let place = wanted.get(index).and_then(|at| {
                let s = shown.as_ref()?;
                Some((at, within(at.target(), s.bounds)?, s.sides(&at.path)?))
            });
            let Some((at, target, (upright, first, second))) = place else {
                divider.setHidden(true);
                continue;
            };
            // Above any page view made since: new ones go in on top.
            page_host::raise(divider);
            place_divider(divider, target, upright);
            *divider.ivars().path.borrow_mut() = at.path.clone();
            divider.ivars().upright.set(upright);
            set_text(
                divider,
                Spoken::Label,
                &split::divider_label(upright, &first, &second),
            );
            set_text(
                divider,
                Spoken::Value,
                &split::divider_value(at.ratio, upright, &first, &second),
            );
            let id = NSString::from_str(&format!("zephium-split-divider-{index}"));
            // SAFETY: UIAccessibilityIdentification
            // `setAccessibilityIdentifier:`, on the main thread.
            unsafe {
                let () = msg_send![&**divider, setAccessibilityIdentifier: &*id];
            }
            divider.setHidden(false);
        }
        let mark = shown
            .as_ref()
            .filter(|s| s.touches)
            .and_then(|s| s.layout.rect_of(&s.focused)?.intersect(s.bounds));
        match mark {
            Some(rect) => {
                page_host::raise(&host.mark);
                host.mark.setFrame(cg_rect(rect));
                if let Some(edge) = host.mark.subviews().iter().next() {
                    edge.setFrame(cg_rect(PageRect {
                        x: RING,
                        y: RING,
                        width: (rect.width - 2.0 * RING).max(0.0),
                        height: (rect.height - 2.0 * RING).max(0.0),
                    }));
                }
                host.mark.setHidden(false);
            }
            None => host.mark.setHidden(true),
        }
        // VoiceOver hears a new order of panes, not a divider's move.
        let order: Vec<Stop> = shown
            .as_ref()
            .filter(|s| s.touches)
            .map(|s| s.layout.order.clone())
            .unwrap_or_default();
        let changed = host.heard != order;
        host.heard = order;
        host.shown = shown;
        changed
    })
    .unwrap_or(false);
    if changed {
        // SAFETY: UIAccessibilityPostNotification with the layout-changed
        // notification and no element, on the main thread.
        unsafe {
            objc2_ui_kit::UIAccessibilityPostNotification(
                objc2_ui_kit::UIAccessibilityLayoutChangedNotification,
                None,
            );
        }
    }
}

/// What the panes show now; a development check.
#[cfg(debug_assertions)]
pub(crate) fn describe() -> serde_json::Value {
    use serde_json::json;
    let rect = |r: CGRect| json!([r.origin.x, r.origin.y, r.size.width, r.size.height]);
    let order = reading_order().map(|list| {
        list.iter()
            .map(|item| {
                // SAFETY: UIAccessibility getters, on the main thread.
                let (label, id) = unsafe {
                    let label: Option<Retained<NSString>> = msg_send![&*item, accessibilityLabel];
                    let id: Option<Retained<NSString>> = msg_send![&*item, accessibilityIdentifier];
                    (label, id)
                };
                json!({
                    "label": label.map(|l| l.to_string()),
                    "id": id.map(|i| i.to_string()),
                })
            })
            .collect::<Vec<_>>()
    });
    with_split(|host| {
        let dividers: Vec<serde_json::Value> = host
            .dividers
            .iter()
            .map(|divider| {
                // SAFETY: UIAccessibility getters, on the main thread.
                let (label, value, traits) = unsafe {
                    let label: Option<Retained<NSString>> =
                        msg_send![&**divider, accessibilityLabel];
                    let value: Option<Retained<NSString>> =
                        msg_send![&**divider, accessibilityValue];
                    let traits: u64 = msg_send![&**divider, accessibilityTraits];
                    (label, value, traits)
                };
                // SAFETY: as above.
                let adjustable =
                    traits & unsafe { objc2_ui_kit::UIAccessibilityTraitAdjustable } != 0;
                json!({
                    "hidden": divider.isHidden(),
                    "path": *divider.ivars().path.borrow(),
                    "upright": divider.ivars().upright.get(),
                    "frame": rect(divider.frame()),
                    "label": label.map(|l| l.to_string()),
                    "value": value.map(|v| v.to_string()),
                    "adjustable": adjustable,
                })
            })
            .collect();
        json!({
            "shown": host.shown.as_ref().map(|s| json!({
                "focused": s.focused,
                "panes": s.layout.panes.iter().map(|(id, r)| json!({"id": id, "rect": [r.x, r.y, r.width, r.height]})).collect::<Vec<_>>(),
                "names": s.names,
            })),
            "dividers": dividers,
            "mark": {"hidden": host.mark.isHidden(), "frame": rect(host.mark.frame())},
            "paneTouch": host.pane_touch.isEnabled(),
            "order": order,
        })
    })
    .unwrap_or(serde_json::Value::Null)
}

/// VoiceOver's adjustment of divider `index`, as its increment and
/// decrement make it; a development check.
#[cfg(debug_assertions)]
pub(crate) fn fake_adjust(index: usize, up: bool) {
    let divider = with_split(|host| host.dividers.get(index).cloned()).flatten();
    if let Some(divider) = divider {
        // SAFETY: UIAccessibility `accessibilityIncrement` and
        // `accessibilityDecrement`, on the main thread.
        unsafe {
            if up {
                let () = msg_send![&*divider, accessibilityIncrement];
            } else {
                let () = msg_send![&*divider, accessibilityDecrement];
            }
        }
    }
}

/// A touch at a window point, as the pane touch reads it; a development
/// check.
#[cfg(debug_assertions)]
pub(crate) fn fake_touch(app: &AppHandle, at: (f64, f64)) {
    let tab = with_split(|host| {
        let shown = host.shown.as_ref()?;
        let tab = shown.layout.pane_at(at.0, at.1)?;
        (tab != shown.focused).then(|| tab.to_owned())
    })
    .flatten();
    if let Some(tab) = tab {
        let _ = ops::activate(app, &tab);
    }
}

/// A drag of divider `index` to window point `to`; a development check.
#[cfg(debug_assertions)]
pub(crate) fn fake_drag(app: &AppHandle, index: usize, to: (f64, f64)) {
    let moved = with_split(|host| {
        let path = host.dividers.get(index)?.ivars().path.borrow().clone();
        let ratio = host
            .shown
            .as_ref()?
            .layout
            .divider(&path)?
            .ratio_at(to.0, to.1);
        Some((path, ratio))
    })
    .flatten();
    if let Some((path, ratio)) = moved {
        ops::set_split_ratio(app, &path, ratio, true);
    }
}

/// The keyboard focus or VoiceOver's cursor moving into a view inside tab
/// `id`'s page view, as the focus watch hears it; a development check.
#[cfg(debug_assertions)]
pub(crate) fn fake_focus_enter(app: &AppHandle, id: &str) {
    let view = with_split(|host| {
        host.shown
            .as_ref()?
            .views
            .iter()
            .find(|(tab, _)| tab == id)
            .map(|(_, view)| view.clone())
    })
    .flatten();
    // Deep inside the page view, as WebKit's content is.
    let inner = view.map(|view| {
        let mut at = view;
        while let Some(child) = at.subviews().iter().next() {
            at = child;
        }
        at
    });
    if let Some(inner) = inner {
        entered(app, &inner);
    }
}
