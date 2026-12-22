//! An applet's icon in the chrome. Two sources, in this order: the icon the
//! owner picked for it on this device ([`IconChoice`], kept beside its
//! pairing in the registry), else the applet's own icon (the manifest's
//! `icon`, a PNG or SVG file of its copy, [`AppletIcon`]); with neither the
//! chrome draws the applet's first letter.
//!
//! An [`IconChoice`] has the shape of a space's look on the wire, less its
//! theme: `{"icon": {"symbol": 3} | {"emoji": "🚀"} | null, "color": 0..9}`,
//! so the chrome edits it with the space picker.

use base64::Engine as _;
use serde::{Deserialize, Serialize};

/// The curated symbols the chrome draws by index, as for spaces.
pub const ICON_SYMBOLS: u8 = 20;
/// The hues an icon can wear, as for spaces; 0 is none.
pub const ICON_COLORS: u8 = 10;
const MAX_EMOJI_BYTES: usize = 32;
const MAX_EMOJI_CHARS: usize = 10;
/// The largest icon file an applet may name.
pub const MAX_ICON_BYTES: u64 = 256 * 1024;

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The widest and tallest an applet's PNG icon may be, in pixels.
pub const MAX_ICON_SIDE: u32 = 1024;

/// A PNG's signature and header for an image of `width` by `height`.
#[cfg(test)]
pub(crate) fn test_png(width: u32, height: u32) -> Vec<u8> {
    let mut png = PNG_SIGNATURE.to_vec();
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&width.to_be_bytes());
    png.extend_from_slice(&height.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    png
}

/// A mark the owner picked: one of the curated symbols, or an emoji.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ChoiceIcon {
    Symbol(u8),
    Emoji(String),
}

/// The icon and hue the owner picked for an applet on this device.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IconChoice {
    #[serde(default)]
    pub icon: Option<ChoiceIcon>,
    #[serde(default)]
    pub color: u8,
}

fn emoji_allowed(value: &str) -> bool {
    let Some(first) = value.chars().next() else {
        return false;
    };
    value.len() <= MAX_EMOJI_BYTES
        && value.chars().count() <= MAX_EMOJI_CHARS
        && value.chars().all(|c| !c.is_control() && !c.is_whitespace())
        && (!first.is_ascii() || value.contains('\u{20e3}'))
}

impl ChoiceIcon {
    pub fn valid(&self) -> bool {
        match self {
            Self::Symbol(index) => *index < ICON_SYMBOLS,
            Self::Emoji(text) => emoji_allowed(text),
        }
    }
}

impl IconChoice {
    pub fn valid(&self) -> bool {
        self.icon.as_ref().is_none_or(ChoiceIcon::valid) && self.color < ICON_COLORS
    }

    /// Whether it picks nothing: no mark and no hue, the same as no choice.
    pub fn is_empty(&self) -> bool {
        self.icon.is_none() && self.color == 0
    }

    /// What a kept choice still means: the parts that check out, or nothing.
    pub fn sanitized(self) -> Option<Self> {
        let kept = Self {
            icon: self.icon.filter(ChoiceIcon::valid),
            color: if self.color < ICON_COLORS {
                self.color
            } else {
                0
            },
        };
        (!kept.is_empty()).then_some(kept)
    }
}

/// The kinds of file an applet's own icon may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Png,
    Svg,
}

impl IconKind {
    /// The kind a manifest entry names, by its path and media type: both must agree.
    pub fn of(path: &str, media_type: &str) -> Option<Self> {
        let path = path.to_ascii_lowercase();
        let media = media_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        match (path.rsplit_once('.').map(|(_, ext)| ext), media.as_str()) {
            (Some("png"), "image/png") => Some(Self::Png),
            (Some("svg"), "image/svg+xml") => Some(Self::Svg),
            _ => None,
        }
    }

    pub fn media_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Svg => "image/svg+xml",
        }
    }
}

/// A PNG that starts as one, with a header of at most [`MAX_ICON_SIDE`]
/// pixels a side: a small file can still be a huge image to draw.
fn png_fits(bytes: &[u8]) -> bool {
    let side = |at: usize| {
        bytes
            .get(at..at + 4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_be_bytes)
    };
    bytes.starts_with(PNG_SIGNATURE)
        && bytes.get(12..16) == Some(b"IHDR")
        && [side(16), side(20)]
            .into_iter()
            .all(|n| n.is_some_and(|n| (1..=MAX_ICON_SIDE).contains(&n)))
}

/// The SVG parts that cost much to draw or reach past the icon: filters,
/// foreign objects, images and entities. Refused, with or without a prefix.
const SVG_REFUSED: [&str; 4] = ["filter", "foreignobject", "image", "!entity"];

/// SVG text with an `<svg` in it and none of [`SVG_REFUSED`].
fn svg_fits(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    text.contains("<svg")
        && !SVG_REFUSED
            .iter()
            .any(|part| text.contains(&format!("<{part}")) || text.contains(&format!(":{part}")))
}

/// An applet's own icon, read from its copy and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppletIcon {
    pub kind: IconKind,
    pub bytes: Vec<u8>,
}

impl AppletIcon {
    /// The bytes as an icon of `kind`: at most [`MAX_ICON_BYTES`], a PNG that
    /// starts as one with sides of at most [`MAX_ICON_SIDE`], an SVG that is
    /// UTF-8 text with an `<svg` in it and no filter, foreign object, image
    /// or entity.
    pub fn new(kind: IconKind, bytes: Vec<u8>) -> Option<Self> {
        if bytes.is_empty() || bytes.len() as u64 > MAX_ICON_BYTES {
            return None;
        }
        let fits = match kind {
            IconKind::Png => png_fits(&bytes),
            IconKind::Svg => std::str::from_utf8(&bytes).is_ok_and(svg_fits),
        };
        fits.then_some(Self { kind, bytes })
    }

    /// A `data:` URL of the icon. The chrome shows it only as an image
    /// (`<img src>`), where an SVG runs no script and loads nothing; it is
    /// never put into the chrome's own markup.
    pub fn data_url(&self) -> String {
        format!(
            "data:{};base64,{}",
            self.kind.media_type(),
            base64::engine::general_purpose::STANDARD.encode(&self.bytes)
        )
    }
}

/// What the chrome's applet list says of an applet's icon: the owner's
/// choice, and the hash of the applet's own icon file (the key to ask for
/// its bytes again only when it changed).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IconInfo {
    pub icon_choice: Option<IconChoice>,
    pub icon_hash: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_choice_reads_in_the_shape_of_a_space_look() {
        let choice: IconChoice =
            serde_json::from_value(json!({"icon": {"symbol": 3}, "color": 2})).unwrap();
        assert_eq!(
            choice,
            IconChoice {
                icon: Some(ChoiceIcon::Symbol(3)),
                color: 2
            }
        );
        let emoji: IconChoice = serde_json::from_value(json!({"icon": {"emoji": "🚀"}})).unwrap();
        assert_eq!(emoji.icon, Some(ChoiceIcon::Emoji("🚀".into())));
        assert_eq!(emoji.color, 0);
        let none: IconChoice = serde_json::from_value(json!({"icon": null, "color": 0})).unwrap();
        assert!(none.is_empty());
        assert_eq!(
            serde_json::to_value(&choice).unwrap(),
            json!({"icon": {"symbol": 3}, "color": 2})
        );
        // A theme belongs to spaces only.
        assert!(serde_json::from_value::<IconChoice>(json!({"theme": {"preset": "x"}})).is_err());
    }

    #[test]
    fn a_choice_out_of_bounds_is_not_valid_and_sanitizes_to_what_holds() {
        let cases = [
            (json!({"icon": {"symbol": 19}}), true),
            (json!({"icon": {"symbol": 20}}), false),
            (json!({"color": 9}), true),
            (json!({"color": 10}), false),
            (json!({"icon": {"emoji": "a"}}), false),
            (json!({"icon": {"emoji": "1\u{fe0f}\u{20e3}"}}), true),
            (json!({"icon": {"emoji": ""}}), false),
            (json!({"icon": {"emoji": "🚀 🚀"}}), false),
            (json!({"icon": {"emoji": "🚀".repeat(9)}}), false),
        ];
        for (value, valid) in cases {
            let choice: IconChoice = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(choice.valid(), valid, "{value}");
        }
        let mixed = IconChoice {
            icon: Some(ChoiceIcon::Symbol(99)),
            color: 4,
        };
        assert_eq!(
            mixed.sanitized(),
            Some(IconChoice {
                icon: None,
                color: 4
            })
        );
        let gone = IconChoice {
            icon: Some(ChoiceIcon::Symbol(99)),
            color: 40,
        };
        assert_eq!(gone.sanitized(), None);
    }

    #[test]
    fn an_icon_kind_needs_its_path_and_media_type_to_agree() {
        for (path, media, want) in [
            ("icon.png", "image/png", Some(IconKind::Png)),
            ("assets/Icon.PNG", "image/png", Some(IconKind::Png)),
            (
                "icon.svg",
                "image/svg+xml; charset=utf-8",
                Some(IconKind::Svg),
            ),
            ("icon.svg", "image/png", None),
            ("icon.png", "image/svg+xml", None),
            ("icon.jpg", "image/jpeg", None),
            ("icon.html", "text/html", None),
            ("png", "image/png", None),
        ] {
            assert_eq!(IconKind::of(path, media), want, "{path} {media}");
        }
    }

    #[test]
    fn an_icon_too_large_to_draw_is_refused() {
        let svg = |body: &str| format!("<svg xmlns='http://www.w3.org/2000/svg'>{body}</svg>");
        let cases: [(&str, IconKind, Vec<u8>, bool); 14] = [
            ("a small PNG", IconKind::Png, test_png(64, 64), true),
            (
                "a PNG at the largest side",
                IconKind::Png,
                test_png(MAX_ICON_SIDE, MAX_ICON_SIDE),
                true,
            ),
            (
                "a PNG too wide",
                IconKind::Png,
                test_png(MAX_ICON_SIDE + 1, 16),
                false,
            ),
            ("a PNG too tall", IconKind::Png, test_png(16, 30_000), false),
            ("a PNG of no width", IconKind::Png, test_png(0, 16), false),
            (
                "a PNG with no header",
                IconKind::Png,
                [PNG_SIGNATURE, b"rest"].concat(),
                false,
            ),
            (
                "a plain SVG",
                IconKind::Svg,
                svg("<circle r='4'/>").into_bytes(),
                true,
            ),
            (
                "an SVG filter",
                IconKind::Svg,
                svg("<filter id='f'/>").into_bytes(),
                false,
            ),
            (
                "an SVG filter, in capitals",
                IconKind::Svg,
                svg("<FILTER id='f'/>").into_bytes(),
                false,
            ),
            (
                "an SVG filter with a prefix",
                IconKind::Svg,
                svg("<svg:filter id='f'/>").into_bytes(),
                false,
            ),
            (
                "an SVG foreign object",
                IconKind::Svg,
                svg("<foreignObject/>").into_bytes(),
                false,
            ),
            (
                "an SVG image",
                IconKind::Svg,
                svg("<image href='x.png'/>").into_bytes(),
                false,
            ),
            (
                "an SVG entity",
                IconKind::Svg,
                format!("<!DOCTYPE s [<!ENTITY a 'b'>]>{}", svg("")).into_bytes(),
                false,
            ),
            (
                "an SVG fill, not a filter",
                IconKind::Svg,
                svg("<rect fill='red'/>").into_bytes(),
                true,
            ),
        ];
        for (what, kind, bytes, ok) in cases {
            assert_eq!(AppletIcon::new(kind, bytes).is_some(), ok, "{what}");
        }
    }

    #[test]
    fn an_icon_is_checked_and_becomes_a_data_url() {
        let png = test_png(16, 16);
        let icon = AppletIcon::new(IconKind::Png, png.clone()).unwrap();
        assert!(icon
            .data_url()
            .starts_with("data:image/png;base64,iVBORw0KGg"));
        assert!(AppletIcon::new(IconKind::Png, b"<svg/>".to_vec()).is_none());
        assert!(AppletIcon::new(IconKind::Png, Vec::new()).is_none());
        let mut large = test_png(16, 16);
        large.resize(MAX_ICON_BYTES as usize + 1, 0);
        assert!(AppletIcon::new(IconKind::Png, large).is_none());
        let svg = AppletIcon::new(
            IconKind::Svg,
            b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec(),
        )
        .unwrap();
        assert!(svg.data_url().starts_with("data:image/svg+xml;base64,"));
        assert!(AppletIcon::new(IconKind::Svg, vec![0xff, 0xfe]).is_none());
        assert!(AppletIcon::new(IconKind::Svg, png).is_none());
    }
}
