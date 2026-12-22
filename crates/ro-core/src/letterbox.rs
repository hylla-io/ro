//! Rounding a page area down to a common size ("letterboxing").
//!
//! A page can read its own size (`innerWidth`; a known fingerprinting script
//! on WebKit is also given the page area as `screen.width`, while an ordinary
//! script reads the display there). An odd window size such as 1464×1068
//! is close to unique, so a room with rounding on shows its pages at a
//! common size instead, centred in the area, and the margin around them
//! looks like the gaps between split panes.
//!
//! [`snap`] works in CSS pixels, so a zoomed page still lands on a common
//! size, and gives back the frame (in points) that lays the page out at
//! exactly that size. [`centred`] places the frame in its area.

use crate::geometry::Rect;

// The steps follow Firefox's letterboxing
// (`privacy.resistFingerprinting.letterboxing`) and Tor Browser's window
// sizes: widths in steps of 200 and heights in steps of 100, finer below
// that, so ro's pages fall in the same groups as each other and as theirs.
// Taken from memory, not checked against the Firefox and Tor sources; owner
// decision 4 of the room-protection plan may change them.

/// From this CSS width up, widths round down to a multiple of [`WIDE_STEP`].
pub const WIDE_FROM: u32 = 1000;
/// The width step of a wide page.
pub const WIDE_STEP: u32 = 200;
/// From this CSS width up (below [`WIDE_FROM`]), widths round down to a
/// multiple of [`MID_STEP`].
pub const MID_FROM: u32 = 500;
/// The width step of a page of middle width.
pub const MID_STEP: u32 = 100;
/// The width step of a narrow page, below [`MID_FROM`].
pub const NARROW_STEP: u32 = 50;
/// From this CSS height up, heights round down to a multiple of
/// [`TALL_STEP`].
pub const TALL_FROM: u32 = 300;
/// The height step of a tall page.
pub const TALL_STEP: u32 = 100;
/// The height step of a short page, below [`TALL_FROM`].
pub const SHORT_STEP: u32 = 50;
/// The smallest CSS width rounded; a smaller page keeps its size.
pub const MIN_WIDTH: u32 = 320;
/// The smallest CSS height rounded; a smaller page keeps its size.
pub const MIN_HEIGHT: u32 = 200;

/// Slack for float error: 1320 / 1.1 is 1199.999…, which is 1200.
const EPSILON: f64 = 1e-6;

/// A page area rounded to a common size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapped {
    /// The page's frame in points (logical pixels), on whole device pixels.
    pub frame: (f64, f64),
    /// The page's size in CSS pixels at its zoom: what `innerWidth` and
    /// `innerHeight` read.
    pub css: (u32, u32),
}

/// The common size a page area of `avail_w` × `avail_h` points rounds down
/// to, at page zoom `zoom` (1.0 is 100 %) on a screen of `backing_scale`
/// device pixels per point.
///
/// `keep_full_width`: a phone page that spans the whole window keeps its
/// width. Every phone of one model shares that width, so rounding it would
/// only waste room.
///
/// None, to leave the page as it is: an area under [`MIN_WIDTH`] ×
/// [`MIN_HEIGHT`] CSS pixels, or any input that is not a finite positive
/// number.
pub fn snap(
    avail_w: f64,
    avail_h: f64,
    zoom: f64,
    backing_scale: f64,
    keep_full_width: bool,
) -> Option<Snapped> {
    let positive = |value: f64| value.is_finite() && value > 0.0;
    if ![avail_w, avail_h, zoom, backing_scale]
        .into_iter()
        .all(positive)
    {
        return None;
    }
    let css_avail = |avail: f64| (avail / zoom + EPSILON).floor().min(f64::from(u32::MAX)) as u32;
    let (avail_css_w, avail_css_h) = (css_avail(avail_w), css_avail(avail_h));
    if avail_css_w < MIN_WIDTH || avail_css_h < MIN_HEIGHT {
        return None;
    }
    let step_w = match avail_css_w {
        w if w >= WIDE_FROM => WIDE_STEP,
        w if w >= MID_FROM => MID_STEP,
        _ => NARROW_STEP,
    };
    let step_h = if avail_css_h >= TALL_FROM {
        TALL_STEP
    } else {
        SHORT_STEP
    };
    let css_h = avail_css_h - avail_css_h % step_h;
    let frame_h = on_device_pixels(css_h, zoom, backing_scale, avail_h);
    let (css_w, frame_w) = if keep_full_width {
        (avail_css_w, avail_w)
    } else {
        let css_w = avail_css_w - avail_css_w % step_w;
        (css_w, on_device_pixels(css_w, zoom, backing_scale, avail_w))
    };
    Some(Snapped {
        frame: (frame_w, frame_h),
        css: (css_w, css_h),
    })
}

/// `css` × `zoom` in points, on whole device pixels. A size that falls
/// between two pixels takes the larger, so the page lays out at no less than
/// `css`, unless that would pass the area.
fn on_device_pixels(css: u32, zoom: f64, backing_scale: f64, avail: f64) -> f64 {
    let pixels = f64::from(css) * zoom * backing_scale;
    let nearest = pixels.round();
    let whole = if (pixels - nearest).abs() < EPSILON {
        nearest
    } else {
        pixels.ceil()
    };
    let frame = whole / backing_scale;
    if frame <= avail + EPSILON {
        frame
    } else {
        pixels.floor() / backing_scale
    }
}

/// The frame of `snapped` centred in `rect`. The margin is split on whole
/// points; an odd point goes to the right and bottom.
pub fn centred(rect: Rect, snapped: Snapped) -> Rect {
    let (width, height) = snapped.frame;
    let offset = |room: f64, size: f64| ((room - size) / 2.0).max(0.0).floor();
    Rect::new(
        rect.x + offset(rect.width, width),
        rect.y + offset(rect.height, height),
        width,
        height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn css(snapped: Option<Snapped>) -> Option<(u32, u32)> {
        snapped.map(|snapped| snapped.css)
    }

    /// The page's CSS size as WebKit lays it out: the frame over the zoom.
    fn laid_out(snapped: Snapped, zoom: f64) -> (f64, f64) {
        (snapped.frame.0 / zoom, snapped.frame.1 / zoom)
    }

    #[test]
    fn the_steps_table() {
        for (w, h, want) in [
            // The measured Mac page area and an iPad's.
            (1464.0, 1068.0, (1400, 1000)),
            (1056.0, 975.0, (1000, 900)),
            // Each width band and its step.
            (1000.0, 800.0, (1000, 800)),
            (999.0, 800.0, (900, 800)),
            (500.0, 800.0, (500, 800)),
            (499.0, 800.0, (450, 800)),
            (320.0, 800.0, (300, 800)),
            // Each height band.
            (1200.0, 300.0, (1200, 300)),
            (1200.0, 299.0, (1200, 250)),
            (1200.0, 200.0, (1200, 200)),
            // A split pane of 480 px beside another.
            (480.0, 1068.0, (450, 1000)),
        ] {
            let snapped = snap(w, h, 1.0, 1.0, false);
            assert_eq!(css(snapped), Some(want), "{w}x{h}");
            let snapped = snapped.unwrap();
            assert_eq!(snapped.frame, (f64::from(want.0), f64::from(want.1)));
        }
    }

    #[test]
    fn zoom_is_worked_in_css_pixels_and_comes_out_exact() {
        for (zoom, want_css, want_frame) in [
            (1.1, (1200, 900), (1320.0, 990.0)),
            (1.25, (1000, 800), (1250.0, 1000.0)),
            (0.9, (1600, 1100), (1440.0, 990.0)),
        ] {
            let snapped = snap(1464.0, 1068.0, zoom, 1.0, false).unwrap();
            assert_eq!(snapped.css, want_css, "zoom {zoom}");
            assert_eq!(snapped.frame, want_frame, "zoom {zoom}");
            let (w, h) = laid_out(snapped, zoom);
            assert!((w - f64::from(want_css.0)).abs() < 1e-9, "zoom {zoom}: {w}");
            assert!((h - f64::from(want_css.1)).abs() < 1e-9, "zoom {zoom}: {h}");
            assert!(snapped.frame.0 <= 1464.0 && snapped.frame.1 <= 1068.0);
        }
    }

    #[test]
    fn the_frame_is_whole_device_pixels() {
        // 450 css px at 133 %: 598.5 points. A 2x screen shows half points;
        // a 1x screen takes the next whole pixel, still 450 css px.
        let two = snap(640.0, 700.0, 1.33, 2.0, false).unwrap();
        assert_eq!(two.css, (450, 500));
        assert_eq!(two.frame, (598.5, 665.0));
        let one = snap(640.0, 700.0, 1.33, 1.0, false).unwrap();
        assert_eq!(one.css, (450, 500));
        assert_eq!(one.frame, (599.0, 665.0));
        assert_eq!((one.frame.0 / 1.33).round(), 450.0);
        // A 3x screen: every frame edge on a device pixel.
        let three = snap(1464.0, 1068.0, 1.1, 3.0, false).unwrap();
        assert_eq!(three.css, (1200, 900));
        for edge in [three.frame.0, three.frame.1] {
            assert_eq!((edge * 3.0).fract(), 0.0, "{edge}");
        }
    }

    #[test]
    fn a_phone_page_across_the_window_keeps_its_width() {
        let phone = snap(402.0, 700.0, 1.0, 3.0, true).unwrap();
        assert_eq!(phone.css, (402, 700));
        assert_eq!(phone.frame, (402.0, 700.0));
        let tall = snap(440.0, 812.0, 1.0, 3.0, true).unwrap();
        assert_eq!(tall.css, (440, 800));
        assert_eq!(tall.frame, (440.0, 800.0));
        // Without the exception the width rounds like any other.
        assert_eq!(css(snap(402.0, 700.0, 1.0, 3.0, false)), Some((400, 700)));
    }

    #[test]
    fn too_small_or_nonsense_input_is_not_rounded() {
        for (w, h, zoom, scale) in [
            (319.0, 800.0, 1.0, 1.0),
            (800.0, 199.0, 1.0, 1.0),
            (300.0, 180.0, 1.0, 2.0),
            // 400 points at 150 % is 266 css px.
            (400.0, 800.0, 1.5, 2.0),
            (f64::NAN, 800.0, 1.0, 1.0),
            (800.0, f64::INFINITY, 1.0, 1.0),
            (800.0, 800.0, f64::NAN, 1.0),
            (800.0, 800.0, 1.0, f64::NAN),
            (0.0, 800.0, 1.0, 1.0),
            (-800.0, 800.0, 1.0, 1.0),
            (800.0, 800.0, 0.0, 1.0),
            (800.0, 800.0, -1.0, 1.0),
            (800.0, 800.0, 1.0, 0.0),
        ] {
            assert_eq!(
                snap(w, h, zoom, scale, false),
                None,
                "{w}x{h} @{zoom} x{scale}"
            );
        }
    }

    #[test]
    fn the_page_sits_centred_on_whole_points() {
        let area = Rect::new(10.0, 52.0, 1464.0, 1068.0);
        let snapped = snap(area.width, area.height, 1.0, 2.0, false).unwrap();
        assert_eq!(
            centred(area, snapped),
            Rect::new(42.0, 86.0, 1400.0, 1000.0)
        );
        // An odd margin leaves the extra point on the right and bottom.
        let odd = Rect::new(0.0, 0.0, 1001.0, 901.0);
        let snapped = snap(odd.width, odd.height, 1.0, 1.0, false).unwrap();
        assert_eq!(centred(odd, snapped), Rect::new(0.0, 0.0, 1000.0, 900.0));
        let odd = Rect::new(0.0, 0.0, 1003.0, 903.0);
        assert_eq!(centred(odd, snapped), Rect::new(1.0, 1.0, 1000.0, 900.0));
    }
}
