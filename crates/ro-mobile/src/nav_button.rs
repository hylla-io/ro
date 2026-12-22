//! The floating navigation button of the whole-screen page layout: where it
//! may sit, which of its places a drag ends nearest, when it fades, and what
//! it shows and says. While an applet fills the screen it is the Back
//! button, which shows the ro mark (`crate::ro_mark`) and goes back to ro.
//!
//! The button rests at one of eight places: the corners and the middles of
//! the edges of the area it floats over. The place, not a point, is kept,
//! so the button lands at the same place after a rotation or on a window of
//! another size. Each kind of device keeps its own place, and the Back
//! button keeps its own place apart from the browsing button's.

use serde::{Deserialize, Serialize};

use crate::layout::PageRect;

/// Side of the square a finger or pointer can hit, in points.
pub const TARGET: f64 = 44.0;
/// Diameter of the round button drawn inside the target, in points.
pub const VISIBLE: f64 = 36.0;
/// Room between the drawn button and the edge of its area, in points.
pub const MARGIN: f64 = 8.0;
/// A hovering Apple Pencil this close to the button's centre fades it.
pub const NEAR: f64 = 88.0;
/// Opacity of the button while Apple Pencil draws or hovers near it.
pub const FADED_ALPHA: f64 = 0.18;

/// The keyboard shortcut that shows or hides the navigation: Option-Command-T,
/// the usual "Show/Hide Toolbar" of Mac apps. Safari on iPad gives it no
/// other meaning. Command-L shows the navigation and the address field.
pub const TOGGLE_KEY: &str = "t";
pub const ADDRESS_KEY: &str = "l";

/// Where the button rests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl Anchor {
    pub const ALL: [Anchor; 8] = [
        Anchor::TopLeft,
        Anchor::Top,
        Anchor::TopRight,
        Anchor::Right,
        Anchor::BottomRight,
        Anchor::Bottom,
        Anchor::BottomLeft,
        Anchor::Left,
    ];

    /// The column (-1 left, 0 middle, 1 right) and row (-1 top, 0 middle,
    /// 1 bottom) of the place.
    fn grid(self) -> (i8, i8) {
        match self {
            Anchor::TopLeft => (-1, -1),
            Anchor::Top => (0, -1),
            Anchor::TopRight => (1, -1),
            Anchor::Right => (1, 0),
            Anchor::BottomRight => (1, 1),
            Anchor::Bottom => (0, 1),
            Anchor::BottomLeft => (-1, 1),
            Anchor::Left => (-1, 0),
        }
    }
}

/// What the button is now: it keeps one place for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Over a web page: it shows or hides the bars.
    Browse,
    /// Over an applet that fills the screen: it goes back to ro.
    Back,
}

/// The places kept, one per kind of device and role.
///
/// The Back button's places came later, as optional fields: a file kept
/// before them reads as it did, and one written without a Back place keeps
/// the shape it had.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ButtonPlaces {
    #[serde(default = "default_anchor")]
    pub phone: Anchor,
    #[serde(default = "default_anchor")]
    pub pad: Anchor,
    /// Where the person put the Back button on a phone, once they have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone_back: Option<Anchor>,
    /// Where the person put the Back button on an iPad, once they have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pad_back: Option<Anchor>,
}

/// Where the browsing button starts: the middle of the right edge, clear of
/// the top corners, where many pages keep a menu or account button a finger
/// tap there would miss, and of the bottom corners' toolbars and the home
/// indicator.
fn default_anchor() -> Anchor {
    Anchor::Right
}

/// Where the Back button starts: the bottom left corner, in every language,
/// so it reads as ro's way out and not as a control of the applet. Inside
/// the safe area: above the home indicator and the keyboard, clear of the
/// screen's rounded corner and an iPad window's corner controls.
pub const BACK_START: Anchor = Anchor::BottomLeft;

impl Default for ButtonPlaces {
    fn default() -> Self {
        Self {
            phone: default_anchor(),
            pad: default_anchor(),
            phone_back: None,
            pad_back: None,
        }
    }
}

/// The kind of device, which keeps its own place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceClass {
    Phone,
    Pad,
}

impl ButtonPlaces {
    /// Where the button in `role` rests on this kind of device.
    ///
    /// The Back button rests where the person last put it. Before it had a
    /// place of its own it shared the browsing button's: a browsing place
    /// other than where that button starts was put there by a drag, and
    /// stays the Back button's too. Otherwise it starts at [`BACK_START`].
    pub fn get(self, class: DeviceClass, role: Role) -> Anchor {
        let (browse, back) = match class {
            DeviceClass::Phone => (self.phone, self.phone_back),
            DeviceClass::Pad => (self.pad, self.pad_back),
        };
        match role {
            Role::Browse => browse,
            Role::Back => back.unwrap_or(if browse == default_anchor() {
                BACK_START
            } else {
                browse
            }),
        }
    }

    /// Keeps where a drag left the button in `role`. The other role's
    /// place stays where it was.
    pub fn set(&mut self, class: DeviceClass, role: Role, anchor: Anchor) {
        let back_now = self.get(class, Role::Back);
        let (browse, back) = match class {
            DeviceClass::Phone => (&mut self.phone, &mut self.phone_back),
            DeviceClass::Pad => (&mut self.pad, &mut self.pad_back),
        };
        match role {
            Role::Browse => *browse = anchor,
            Role::Back => *back = Some(anchor),
        }
        // A Back place read from the browsing one is kept as it was, so a
        // drag of the browsing button never moves the Back button.
        if role == Role::Browse && self.get(class, Role::Back) != back_now {
            match class {
                DeviceClass::Phone => self.phone_back = Some(back_now),
                DeviceClass::Pad => self.pad_back = Some(back_now),
            }
        }
    }
}

/// Distances from the window's edges the button keeps clear of, in points.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Insets {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

impl Insets {
    fn clean(self) -> Self {
        let clean = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
        Self {
            top: clean(self.top),
            right: clean(self.right),
            bottom: clean(self.bottom),
            left: clean(self.left),
        }
    }
}

/// What the button floats over and keeps clear of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Room {
    pub window_width: f64,
    pub window_height: f64,
    /// The area it floats over: the whole window, or the page's part of it
    /// while the navigation shows, so the button never covers a bar.
    pub area: PageRect,
    /// The safe area: the notch or Dynamic Island, the status bar, the home
    /// indicator.
    pub safe: Insets,
    /// The safe area adapted to the window's corners: on an iPad the window
    /// controls sit in a top corner and the resize handle in a bottom one.
    /// Only the four corner places use it.
    pub corners: Insets,
    /// The part of the window's height the keyboard covers, from the bottom.
    pub keyboard: f64,
}

impl Room {
    /// The rectangle the button's drawn circle stays inside.
    fn free(self, anchor: Anchor) -> (f64, f64, f64, f64) {
        let safe = self.safe.clean();
        let corners = self.corners.clean();
        let keyboard = if self.keyboard.is_finite() {
            self.keyboard.max(0.0)
        } else {
            0.0
        };
        let (column, row) = anchor.grid();
        let (left_inset, right_inset) = if row != 0 {
            (
                safe.left.max(if column == -1 { corners.left } else { 0.0 }),
                safe.right
                    .max(if column == 1 { corners.right } else { 0.0 }),
            )
        } else {
            (safe.left, safe.right)
        };
        let area = self.area;
        let left = area.x.max(left_inset);
        let top = area.y.max(safe.top);
        let right = (area.x + area.width).min(self.window_width - right_inset);
        let bottom = (area.y + area.height).min(self.window_height - safe.bottom.max(keyboard));
        (left, top, right, bottom)
    }

    /// The button's centre at `anchor`, in window points. A room too small
    /// for the button puts it in the room's middle on that axis.
    pub fn center(self, anchor: Anchor) -> (f64, f64) {
        let (left, top, right, bottom) = self.free(anchor);
        let (column, row) = anchor.grid();
        let inset = MARGIN + VISIBLE / 2.0;
        let axis = |low: f64, high: f64, side: i8| {
            if !(low.is_finite() && high.is_finite()) {
                return 0.0;
            }
            if high - low < 2.0 * inset || side == 0 {
                return (low + high) / 2.0;
            }
            if side < 0 {
                low + inset
            } else {
                high - inset
            }
        };
        (axis(left, right, column), axis(top, bottom, row))
    }

    /// The place whose centre lies nearest `point`, where a drag that ends
    /// at `point` settles.
    pub fn nearest(self, point: (f64, f64)) -> Anchor {
        let distance = |anchor: Anchor| {
            let (x, y) = self.center(anchor);
            (x - point.0).powi(2) + (y - point.1).powi(2)
        };
        let mut best = Anchor::TopRight;
        let mut best_distance = f64::INFINITY;
        for anchor in Anchor::ALL {
            let d = distance(anchor);
            if d < best_distance {
                best = anchor;
                best_distance = d;
            }
        }
        best
    }
}

/// Whether the button fades: while Apple Pencil touches the screen, or
/// hovers within [`NEAR`] of the button's centre.
pub fn faded(pencil_down: bool, hover: Option<(f64, f64)>, center: (f64, f64)) -> bool {
    pencil_down
        || hover.is_some_and(|(x, y)| {
            x.is_finite() && y.is_finite() && (x - center.0).hypot(y - center.1) <= NEAR
        })
}

/// The SF Symbol the button shows while a web page is in front: it shows
/// or hides the bars. The one place its name is kept. The Back button
/// shows the ro mark instead (`crate::ro_mark`).
pub const BROWSING_GLYPH: &str = "arrow.down.right.and.arrow.up.left";
/// What VoiceOver says the Back button is.
pub const BACK_LABEL: &str = "Back to ro";
/// The VoiceOver action that opens the switcher from the Back button, as a
/// long press does.
pub const SWITCHER_ACTION: &str = "Show rooms and applets";

/// What VoiceOver says the button is.
pub fn label(navigation_shown: bool, back: bool) -> &'static str {
    if back {
        BACK_LABEL
    } else if navigation_shown {
        "Hide navigation"
    } else {
        "Show navigation"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: (f64, f64) = (402.0, 874.0);

    fn room(area: PageRect, safe: Insets, corners: Insets, keyboard: f64) -> Room {
        Room {
            window_width: PHONE.0,
            window_height: PHONE.1,
            area,
            safe,
            corners,
            keyboard,
        }
    }

    fn whole() -> PageRect {
        PageRect {
            x: 0.0,
            y: 0.0,
            width: PHONE.0,
            height: PHONE.1,
        }
    }

    fn phone_safe() -> Insets {
        Insets {
            top: 62.0,
            right: 0.0,
            bottom: 34.0,
            left: 0.0,
        }
    }

    #[test]
    fn centers_keep_clear_of_the_island_and_home_indicator() {
        let room = room(whole(), phone_safe(), phone_safe(), 0.0);
        let inset = MARGIN + VISIBLE / 2.0;
        let cases = [
            (Anchor::TopLeft, (inset, 62.0 + inset)),
            (Anchor::Top, (201.0, 62.0 + inset)),
            (Anchor::TopRight, (402.0 - inset, 62.0 + inset)),
            (Anchor::Right, (402.0 - inset, (62.0 + 840.0) / 2.0)),
            (Anchor::BottomRight, (402.0 - inset, 840.0 - inset)),
            (Anchor::Bottom, (201.0, 840.0 - inset)),
            (Anchor::BottomLeft, (inset, 840.0 - inset)),
            (Anchor::Left, (inset, 451.0)),
        ];
        for (anchor, expected) in cases {
            assert_eq!(room.center(anchor), expected, "{anchor:?}");
            // The 44 pt target stays inside the window.
            let (x, y) = room.center(anchor);
            assert!(x - TARGET / 2.0 >= 0.0 && x + TARGET / 2.0 <= PHONE.0);
            assert!(y - TARGET / 2.0 >= 62.0 && y + TARGET / 2.0 <= 840.0);
        }
    }

    #[test]
    fn the_keyboard_lifts_the_bottom_places() {
        let room = room(whole(), phone_safe(), phone_safe(), 336.0);
        let inset = MARGIN + VISIBLE / 2.0;
        assert_eq!(room.center(Anchor::Bottom).1, 874.0 - 336.0 - inset);
        assert_eq!(room.center(Anchor::Top).1, 62.0 + inset, "top stays");
    }

    #[test]
    fn window_corners_move_only_the_corner_places() {
        let pad = Room {
            window_width: 1210.0,
            window_height: 834.0,
            area: PageRect {
                x: 0.0,
                y: 0.0,
                width: 1210.0,
                height: 834.0,
            },
            safe: Insets {
                top: 24.0,
                bottom: 20.0,
                ..Insets::default()
            },
            corners: Insets {
                top: 24.0,
                left: 90.0,
                bottom: 20.0,
                right: 0.0,
            },
            keyboard: 0.0,
        };
        let inset = MARGIN + VISIBLE / 2.0;
        assert_eq!(pad.center(Anchor::TopLeft).0, 90.0 + inset);
        assert_eq!(pad.center(Anchor::BottomLeft).0, 90.0 + inset);
        assert_eq!(pad.center(Anchor::Left).0, inset);
        assert_eq!(pad.center(Anchor::Top).0, 605.0);
        assert_eq!(pad.center(Anchor::TopRight).0, 1210.0 - inset);
    }

    #[test]
    fn with_the_navigation_shown_it_stays_over_the_page_part() {
        // Phone bars: 62 pt on top, 90 pt at the bottom.
        let page = PageRect {
            x: 0.0,
            y: 62.0,
            width: 402.0,
            height: 722.0,
        };
        let room = room(page, phone_safe(), phone_safe(), 0.0);
        let inset = MARGIN + VISIBLE / 2.0;
        assert_eq!(room.center(Anchor::Bottom).1, 784.0 - inset);
        assert_eq!(room.center(Anchor::TopLeft), (inset, 62.0 + inset));
    }

    #[test]
    fn a_tiny_or_broken_room_centres_the_button() {
        let tiny = room(
            PageRect {
                x: 0.0,
                y: 0.0,
                width: 30.0,
                height: 30.0,
            },
            Insets::default(),
            Insets::default(),
            0.0,
        );
        assert_eq!(tiny.center(Anchor::BottomRight), (15.0, 15.0));
        let broken = room(
            whole(),
            Insets {
                top: f64::NAN,
                right: -4.0,
                bottom: f64::INFINITY,
                left: 0.0,
            },
            Insets::default(),
            f64::NAN,
        );
        let (x, y) = broken.center(Anchor::BottomRight);
        assert!(x.is_finite() && y.is_finite());
    }

    #[test]
    fn a_drag_settles_at_the_nearest_place() {
        let room = room(whole(), phone_safe(), phone_safe(), 0.0);
        let cases = [
            ((10.0, 70.0), Anchor::TopLeft),
            ((190.0, 120.0), Anchor::Top),
            ((399.0, 10.0), Anchor::TopRight),
            ((380.0, 470.0), Anchor::Right),
            ((350.0, 870.0), Anchor::BottomRight),
            ((210.0, 790.0), Anchor::Bottom),
            ((0.0, 874.0), Anchor::BottomLeft),
            ((30.0, 400.0), Anchor::Left),
        ];
        for (point, expected) in cases {
            assert_eq!(room.nearest(point), expected, "{point:?}");
        }
        // Each place is its own nearest.
        for anchor in Anchor::ALL {
            assert_eq!(room.nearest(room.center(anchor)), anchor);
        }
    }

    #[test]
    fn fade_cases() {
        let center = (100.0, 100.0);
        let cases = [
            ("nothing", false, None, false),
            ("drawing anywhere", true, None, true),
            ("hover near", false, Some((140.0, 160.0)), true),
            ("hover far", false, Some((300.0, 100.0)), false),
            (
                "hover at the edge",
                false,
                Some((100.0 + NEAR, 100.0)),
                true,
            ),
            ("broken hover", false, Some((f64::NAN, 100.0)), false),
        ];
        for (name, down, hover, expected) in cases {
            assert_eq!(faded(down, hover, center), expected, "{name}");
        }
    }

    #[test]
    fn places_round_trip_and_default() {
        let mut places = ButtonPlaces::default();
        assert_eq!(places.get(DeviceClass::Phone, Role::Browse), Anchor::Right);
        assert_eq!(places.get(DeviceClass::Pad, Role::Browse), Anchor::Right);
        places.set(DeviceClass::Pad, Role::Browse, Anchor::BottomLeft);
        assert_eq!(
            places.get(DeviceClass::Pad, Role::Browse),
            Anchor::BottomLeft
        );
        assert_eq!(places.get(DeviceClass::Phone, Role::Browse), Anchor::Right);
        let json = serde_json::to_string(&places).unwrap();
        assert_eq!(json, r#"{"phone":"right","pad":"bottomLeft"}"#);
        assert_eq!(serde_json::from_str::<ButtonPlaces>(&json).unwrap(), places);
        let partial: ButtonPlaces = serde_json::from_str(r#"{"pad":"left"}"#).unwrap();
        assert_eq!(partial.phone, Anchor::Right);
        assert_eq!(partial.pad, Anchor::Left);
        assert!(serde_json::from_str::<ButtonPlaces>(r#"{"pad":"middle"}"#).is_err());
    }

    fn file(json: &str) -> ButtonPlaces {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn where_the_back_button_rests() {
        use DeviceClass::{Pad, Phone};
        // (case, places kept, device, expected Back place)
        let cases = [
            (
                "nothing kept, phone",
                ButtonPlaces::default(),
                Phone,
                Anchor::BottomLeft,
            ),
            (
                "nothing kept, iPad",
                ButtonPlaces::default(),
                Pad,
                Anchor::BottomLeft,
            ),
            (
                "a file from before, browsing place at its old default",
                file(r#"{"phone":"right","pad":"right"}"#),
                Phone,
                Anchor::BottomLeft,
            ),
            (
                "a file with no button at all",
                file(r#"{}"#),
                Pad,
                Anchor::BottomLeft,
            ),
            (
                "dragged before the Back button had its own place: that wins",
                file(r#"{"phone":"top","pad":"right"}"#),
                Phone,
                Anchor::Top,
            ),
            (
                "dragged on the other device only",
                file(r#"{"phone":"top","pad":"right"}"#),
                Pad,
                Anchor::BottomLeft,
            ),
            (
                "the Back button's own place wins",
                file(r#"{"phone":"top","pad":"right","phoneBack":"topRight"}"#),
                Phone,
                Anchor::TopRight,
            ),
            (
                "the Back button dragged back to where it starts",
                file(r#"{"phone":"left","pad":"right","padBack":"right"}"#),
                Pad,
                Anchor::Right,
            ),
        ];
        for (name, places, class, expected) in cases {
            assert_eq!(places.get(class, Role::Back), expected, "{name}");
        }
    }

    #[test]
    fn each_role_keeps_its_own_place() {
        let mut places = ButtonPlaces::default();
        // A drag of the browsing button leaves the Back button where it was.
        places.set(DeviceClass::Phone, Role::Browse, Anchor::Top);
        assert_eq!(places.get(DeviceClass::Phone, Role::Browse), Anchor::Top);
        assert_eq!(
            places.get(DeviceClass::Phone, Role::Back),
            Anchor::BottomLeft
        );
        // And a drag of the Back button leaves the browsing button.
        places.set(DeviceClass::Phone, Role::Back, Anchor::BottomRight);
        assert_eq!(
            places.get(DeviceClass::Phone, Role::Back),
            Anchor::BottomRight
        );
        assert_eq!(places.get(DeviceClass::Phone, Role::Browse), Anchor::Top);
        assert_eq!(places.get(DeviceClass::Pad, Role::Back), Anchor::BottomLeft);
        // A place dragged before stays the Back button's when the browsing
        // button moves on.
        let mut old = file(r#"{"phone":"left","pad":"right"}"#);
        old.set(DeviceClass::Phone, Role::Browse, Anchor::TopRight);
        assert_eq!(old.get(DeviceClass::Phone, Role::Back), Anchor::Left);
    }

    #[test]
    fn the_kept_places_keep_their_shape() {
        // Nothing of the Back button kept: written as before it existed.
        let json = serde_json::to_string(&ButtonPlaces::default()).unwrap();
        assert_eq!(json, r#"{"phone":"right","pad":"right"}"#);
        let mut places = ButtonPlaces::default();
        places.set(DeviceClass::Pad, Role::Back, Anchor::Top);
        let json = serde_json::to_string(&places).unwrap();
        assert_eq!(json, r#"{"phone":"right","pad":"right","padBack":"top"}"#);
        assert_eq!(file(&json), places);
    }

    #[test]
    fn the_back_button_starts_at_the_bottom_left_inside_the_safe_area() {
        let inset = MARGIN + VISIBLE / 2.0;
        let rect = |width: f64, height: f64| PageRect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        let insets = |top: f64, right: f64, bottom: f64, left: f64| Insets {
            top,
            right,
            bottom,
            left,
        };
        let room = |w: f64, h: f64, safe: Insets, corners: Insets, keyboard: f64| Room {
            window_width: w,
            window_height: h,
            area: rect(w, h),
            safe,
            corners,
            keyboard,
        };
        let phone = insets(62.0, 0.0, 34.0, 0.0);
        let phone_wide = insets(0.0, 62.0, 21.0, 62.0);
        let pad = insets(24.0, 0.0, 20.0, 0.0);
        let none = Insets::default();
        // (case, room, expected centre of the Back button)
        let cases = [
            (
                "iPhone portrait",
                room(402.0, 874.0, phone, phone, 0.0),
                (inset, 874.0 - 34.0 - inset),
            ),
            (
                "iPhone portrait, clear of the screen's rounded corner",
                room(402.0, 874.0, phone, insets(62.0, 18.0, 34.0, 18.0), 0.0),
                (18.0 + inset, 874.0 - 34.0 - inset),
            ),
            (
                "iPhone landscape: clear of the Dynamic Island side",
                room(874.0, 402.0, phone_wide, phone_wide, 0.0),
                (62.0 + inset, 402.0 - 21.0 - inset),
            ),
            (
                "iPhone with no safe area",
                room(375.0, 667.0, none, none, 0.0),
                (inset, 667.0 - inset),
            ),
            (
                "iPad full screen",
                room(1032.0, 1376.0, pad, pad, 0.0),
                (inset, 1376.0 - 20.0 - inset),
            ),
            (
                "iPad window: clear of its corner",
                room(700.0, 600.0, pad, insets(24.0, 0.0, 20.0, 90.0), 0.0),
                (90.0 + inset, 600.0 - 20.0 - inset),
            ),
            (
                "iPhone with the keyboard up: above it",
                room(402.0, 874.0, phone, phone, 336.0),
                (inset, 874.0 - 336.0 - inset),
            ),
        ];
        let start = ButtonPlaces::default();
        for (name, room, expected) in cases {
            for class in [DeviceClass::Phone, DeviceClass::Pad] {
                let anchor = start.get(class, Role::Back);
                let (x, y) = room.center(anchor);
                assert_eq!((x, y), expected, "{name} {class:?}");
                // The whole 44 pt target stays inside the safe area and
                // above the keyboard.
                assert!(x - TARGET / 2.0 >= room.safe.left, "{name}");
                assert!(
                    y + TARGET / 2.0 <= room.window_height - room.safe.bottom.max(room.keyboard),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn labels() {
        // (navigation shown, an applet in front, spoken label)
        let cases = [
            (false, false, "Show navigation"),
            (true, false, "Hide navigation"),
            (false, true, "Back to ro"),
            (true, true, "Back to ro"),
        ];
        for (shown, back, spoken) in cases {
            assert_eq!(label(shown, back), spoken, "{shown} {back}");
        }
        assert_eq!(BROWSING_GLYPH, "arrow.down.right.and.arrow.up.left");
    }
}
