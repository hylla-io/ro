//! The ro mark drawn small, as the Back button over an applet shows it on
//! the logo's own dark tile, so it reads as ro and not as a part of the
//! applet.
//!
//! The parts, their places and their colours are the logo's
//! (`assets/brand/ro-logo.svg`): the centre, the inner orbit with the gold
//! moon in its gap, the outer orbit with the pale moon in its gap. Drawn at
//! button size its hairlines and moons would vanish, so each part keeps a
//! least size there, as an icon's small optical size does; from a size where
//! the logo's own weights are larger they are used as they are. Plain data:
//! the native side only draws what [`parts`] gives.

/// A colour of the logo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// Red, green and blue from 0 to 1.
    pub fn unit(self) -> (f64, f64, f64) {
        let c = |v: u8| f64::from(v) / 255.0;
        (c(self.0), c(self.1), c(self.2))
    }
}

/// The logo's navy tile, the button's backing.
pub const TILE: Rgb = Rgb(0x0F, 0x1C, 0x2E);
/// The logo's pale blue-grey.
pub const PALE: Rgb = Rgb(0xDC, 0xE6, 0xF0);
/// The logo's gold moon.
pub const GOLD: Rgb = Rgb(0xF2, 0xC1, 0x4E);
/// The pale rim drawn over the tile's edge: it keeps the button's edge at
/// least 3:1 against a black page, where the navy alone would not be.
pub const RIM_ALPHA: f64 = 0.55;
/// The rim's width, in points.
pub const RIM_WIDTH: f64 = 1.0;
/// How far out from the centre the mark reaches, as a share of the disc's
/// radius.
pub const FILL: f64 = 0.8;

/// A part's shape. Angles are in radians on a screen whose y grows
/// downwards, so they run clockwise, as UIKit's arcs do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Dot {
        radius: f64,
    },
    Arc {
        radius: f64,
        start: f64,
        end: f64,
        width: f64,
    },
}

/// One part of the mark, in points from the disc's top left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    pub center: (f64, f64),
    pub shape: Shape,
    pub color: Rgb,
    pub alpha: f64,
}

/// The logo's centre, in its 512 unit square.
const LOGO_CENTER: f64 = 256.0;

/// A part as the logo has it, in logo units, with its least size in points.
enum Source {
    Dot {
        at: (f64, f64),
        radius: f64,
        least: f64,
        color: Rgb,
        alpha: f64,
    },
    /// An orbit, drawn clockwise from `from` to `to` round the centre.
    Arc {
        radius: f64,
        from: (f64, f64),
        to: (f64, f64),
        width: f64,
        least: f64,
        alpha: f64,
    },
}

/// The logo's parts in its drawing order (`assets/brand/ro-logo.svg`).
const SOURCE: [Source; 5] = [
    Source::Dot {
        at: (256.0, 256.0),
        radius: 18.0,
        least: 2.0,
        color: PALE,
        alpha: 1.0,
    },
    Source::Arc {
        radius: 88.0,
        from: (168.66, 245.28),
        to: (191.64, 316.02),
        width: 4.0,
        least: 1.4,
        alpha: 0.9,
    },
    Source::Dot {
        at: (172.31, 283.19),
        radius: 7.5,
        least: 1.8,
        color: GOLD,
        alpha: 1.0,
    },
    Source::Arc {
        radius: 152.0,
        from: (405.92, 230.91),
        to: (342.09, 130.73),
        width: 2.5,
        least: 1.0,
        alpha: 0.5,
    },
    Source::Dot {
        at: (384.20, 174.33),
        radius: 6.5,
        least: 1.5,
        color: PALE,
        alpha: 1.0,
    },
];

/// The farthest the logo reaches from its centre: the outer orbit and the
/// moon on it.
const REACH: f64 = 152.0 + 6.5;

/// The mark's parts for a disc `diameter` points across, in drawing order.
pub fn parts(diameter: f64) -> Vec<Part> {
    let diameter = if diameter.is_finite() {
        diameter.max(0.0)
    } else {
        0.0
    };
    let half = diameter / 2.0;
    let scale = half * FILL / REACH;
    let place = |(x, y): (f64, f64)| {
        (
            half + (x - LOGO_CENTER) * scale,
            half + (y - LOGO_CENTER) * scale,
        )
    };
    let angle = |(x, y): (f64, f64)| (y - LOGO_CENTER).atan2(x - LOGO_CENTER);
    SOURCE
        .iter()
        .map(|source| match *source {
            Source::Dot {
                at,
                radius,
                least,
                color,
                alpha,
            } => Part {
                center: place(at),
                shape: Shape::Dot {
                    radius: (radius * scale).max(least),
                },
                color,
                alpha,
            },
            Source::Arc {
                radius,
                from,
                to,
                width,
                least,
                alpha,
            } => {
                let start = angle(from);
                let mut end = angle(to);
                if end <= start {
                    end += std::f64::consts::TAU;
                }
                Part {
                    center: (half, half),
                    shape: Shape::Arc {
                        radius: radius * scale,
                        start,
                        end,
                        width: (width * scale).max(least),
                    },
                    color: PALE,
                    alpha,
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{PI, TAU};

    const BUTTON: f64 = crate::nav_button::VISIBLE;

    fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
        (a.0 - b.0).hypot(a.1 - b.1)
    }

    /// How far a part reaches from the disc's centre.
    fn reach(part: &Part, half: f64) -> f64 {
        match part.shape {
            Shape::Dot { radius } => distance(part.center, (half, half)) + radius,
            Shape::Arc { radius, width, .. } => radius + width / 2.0,
        }
    }

    #[test]
    fn at_button_size_every_part_reads_and_stays_inside_the_rim() {
        let parts = parts(BUTTON);
        let half = BUTTON / 2.0;
        assert_eq!(parts.len(), 5);
        for part in &parts {
            assert!(
                reach(part, half) <= half - RIM_WIDTH - 1.0,
                "{part:?} reaches the rim"
            );
            match part.shape {
                Shape::Dot { radius } => assert!(radius >= 1.5, "{part:?}"),
                Shape::Arc { width, .. } => assert!(width >= 1.0, "{part:?}"),
            }
        }
        // The gold moon is the logo's one gold part.
        let gold: Vec<_> = parts.iter().filter(|p| p.color == GOLD).collect();
        assert_eq!(gold.len(), 1);
    }

    #[test]
    fn each_moon_sits_in_its_orbits_gap_clear_of_the_ends() {
        for diameter in [BUTTON, 44.0, 64.0, 512.0] {
            let half = diameter / 2.0;
            let parts = parts(diameter);
            for (orbit, moon) in [(&parts[1], &parts[2]), (&parts[3], &parts[4])] {
                let Shape::Arc {
                    radius,
                    start,
                    end,
                    width,
                } = orbit.shape
                else {
                    panic!("an orbit is an arc");
                };
                let Shape::Dot {
                    radius: moon_radius,
                } = moon.shape
                else {
                    panic!("a moon is a dot");
                };
                // On the orbit.
                let off = distance(moon.center, (half, half)) - radius;
                assert!(off.abs() < 0.01 * diameter, "{diameter}: {off}");
                // In the gap the arc leaves, which is where the moon is.
                // The gap runs on clockwise from the arc's end to its start.
                let mut at = (moon.center.1 - half).atan2(moon.center.0 - half);
                while at < end {
                    at += TAU;
                }
                assert!(at < start + TAU, "{diameter}: moon outside its gap");
                assert!(end - start > PI, "{diameter}: the long way round");
                // Clear of the arc's round ends by half a point at least.
                for edge in [start, end] {
                    let tip = (half + radius * edge.cos(), half + radius * edge.sin());
                    let clear = distance(tip, moon.center) - width / 2.0 - moon_radius;
                    assert!(clear >= 0.5, "{diameter}: {clear}");
                }
            }
        }
    }

    #[test]
    fn large_it_is_the_logo_scaled() {
        // Where no least size applies, every size is the logo's own.
        let size = 2048.0;
        let scale = size / 2.0 * FILL / REACH;
        let parts = parts(size);
        let expect = [18.0, 4.0, 7.5, 2.5, 6.5];
        for (part, logo) in parts.iter().zip(expect) {
            let drawn = match part.shape {
                Shape::Dot { radius } => radius,
                Shape::Arc { width, .. } => width,
            };
            assert!((drawn - logo * scale).abs() < 1e-9, "{part:?}");
        }
    }

    #[test]
    fn broken_sizes_draw_nothing_wild() {
        for diameter in [f64::NAN, f64::INFINITY, -4.0, 0.0] {
            for part in parts(diameter) {
                assert!(part.center.0.is_finite() && part.center.1.is_finite());
            }
        }
    }

    #[test]
    fn the_rim_keeps_three_to_one_against_white_and_black() {
        fn luminance(rgb: (f64, f64, f64)) -> f64 {
            let lin = |c: f64| {
                if c <= 0.039_28 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * lin(rgb.0) + 0.7152 * lin(rgb.1) + 0.0722 * lin(rgb.2)
        }
        fn ratio(a: f64, b: f64) -> f64 {
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        }
        let (tile, pale) = (TILE.unit(), PALE.unit());
        let mix = |a: f64, b: f64| a * RIM_ALPHA + b * (1.0 - RIM_ALPHA);
        let rim = luminance((
            mix(pale.0, tile.0),
            mix(pale.1, tile.1),
            mix(pale.2, tile.2),
        ));
        let tile = luminance(tile);
        // The tile against a white page, the rim against a black one.
        assert!(ratio(tile, 1.0) >= 3.0);
        assert!(ratio(rim, 0.0) >= 3.0);
        // The pale and gold parts on the tile.
        assert!(ratio(luminance(PALE.unit()), tile) >= 3.0);
        assert!(ratio(luminance(GOLD.unit()), tile) >= 3.0);
    }
}
