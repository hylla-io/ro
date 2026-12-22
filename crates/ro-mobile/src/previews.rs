//! Page previews on iPhone and iPad: each tab's page as it last looked, a
//! small JPEG the app makes from its own snapshot of the page view, drawn
//! on the tab's card in the tab grid.
//!
//! Bounded as the Mac's tab previews are: a few dozen entries, each small,
//! the oldest going first. Held in memory only, never for a private tab,
//! and dropped as soon as its tab closes.

use std::collections::VecDeque;

use crate::contract::TabPreview;

/// Tabs with a preview kept, the oldest captured going first.
pub const ENTRIES: usize = 24;
/// Largest one preview kept.
pub const ENTRY_BYTES: usize = 160 * 1024;
/// Largest all previews together.
pub const CACHE_BYTES: usize = 3 * 1024 * 1024;
/// The width a page is captured at, in points; the grid's cards are about
/// this wide.
pub const CAPTURE_POINTS: f64 = 180.0;
/// How much of the page is captured: its top, this much as tall as wide.
/// The card's picture is 4:3 (`.shot` in `TabGrid.svelte`), so nothing
/// captured is cut off there.
pub const CAPTURE_ASPECT: f64 = 3.0 / 4.0;
/// JPEG quality, 0 to 1: a picture this small needs little.
pub const JPEG_QUALITY: f64 = 0.55;

struct Preview {
    id: String,
    jpeg: Vec<u8>,
}

/// The previews held, oldest captured first.
#[derive(Default)]
pub struct Previews {
    held: VecDeque<Preview>,
}

/// Whether `bytes` is the shape of a JPEG: its start and end markers.
fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.len() > 4 && bytes.starts_with(&[0xFF, 0xD8, 0xFF]) && bytes.ends_with(&[0xFF, 0xD9])
}

impl Previews {
    /// Keeps the capture of tab `id` in place of any earlier one. False,
    /// and nothing kept, for a private tab, a capture that is not a JPEG, or
    /// one too large.
    pub fn insert(&mut self, id: &str, private: bool, jpeg: Vec<u8>) -> bool {
        if private || jpeg.len() > ENTRY_BYTES || !is_jpeg(&jpeg) {
            return false;
        }
        self.held.retain(|held| held.id != id);
        while self.held.len() >= ENTRIES || self.bytes() + jpeg.len() > CACHE_BYTES {
            if self.held.pop_front().is_none() {
                break;
            }
        }
        self.held.push_back(Preview {
            id: id.to_owned(),
            jpeg,
        });
        true
    }

    fn bytes(&self) -> usize {
        self.held.iter().map(|held| held.jpeg.len()).sum()
    }

    /// Drops what is held for every tab not in `live`, a private tab or a
    /// closed one; the ids dropped.
    pub fn retain_live<'a>(&mut self, live: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        let live: std::collections::HashSet<&str> = live.into_iter().collect();
        let mut gone = Vec::new();
        self.held.retain(|held| {
            let keep = live.contains(held.id.as_str());
            if !keep {
                gone.push(held.id.clone());
            }
            keep
        });
        gone
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.held.len()
    }

    /// Tab `id`'s preview as the chrome draws it.
    pub fn preview(&self, id: &str) -> TabPreview {
        TabPreview {
            id: id.to_owned(),
            image: self
                .held
                .iter()
                .find(|held| held.id == id)
                .map(|held| data_url(&held.jpeg)),
        }
    }

    /// Every preview held: what the chrome reads at launch.
    pub fn all(&self) -> Vec<TabPreview> {
        self.held
            .iter()
            .map(|held| TabPreview {
                id: held.id.clone(),
                image: Some(data_url(&held.jpeg)),
            })
            .collect()
    }
}

/// A JPEG as a `data:` URL.
pub fn data_url(jpeg: &[u8]) -> String {
    format!("data:image/jpeg;base64,{}", base64(jpeg))
}

/// Standard base64, with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(chunk.get(1).copied().unwrap_or(0)) << 8)
            | u32::from(chunk.get(2).copied().unwrap_or(0));
        let sextet = |shift: u32| char::from(ALPHABET[((n >> shift) & 0x3F) as usize]);
        out.push(sextet(18));
        out.push(sextet(12));
        out.push(if chunk.len() > 1 { sextet(6) } else { '=' });
        out.push(if chunk.len() > 2 { sextet(0) } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(size: usize) -> Vec<u8> {
        let mut bytes = vec![0xFF, 0xD8, 0xFF];
        bytes.resize(size.max(6) - 2, 0x11);
        bytes.extend([0xFF, 0xD9]);
        bytes
    }

    #[test]
    fn base64_matches_the_standard_alphabet_with_padding() {
        let cases: [(&[u8], &str); 6] = [
            (b"", ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foobar", "Zm9vYmFy"),
            (&[0xFF, 0xD8, 0xFF], "/9j/"),
        ];
        for (bytes, encoded) in cases {
            assert_eq!(base64(bytes), encoded);
        }
        assert_eq!(data_url(b"foo"), "data:image/jpeg;base64,Zm9v");
    }

    #[test]
    fn a_private_tab_or_a_bad_capture_is_never_kept() {
        let mut previews = Previews::default();
        let cases = [
            ("private", true, jpeg(100)),
            ("not a jpeg", false, b"<svg></svg>".to_vec()),
            ("empty", false, Vec::new()),
            ("too large", false, jpeg(ENTRY_BYTES + 1)),
        ];
        for (name, private, bytes) in cases {
            assert!(!previews.insert("t1", private, bytes), "{name}");
        }
        assert_eq!(previews.len(), 0);
        assert_eq!(previews.preview("t1").image, None);
    }

    #[test]
    fn a_new_capture_replaces_the_tabs_last() {
        let mut previews = Previews::default();
        assert!(previews.insert("t1", false, jpeg(100)));
        assert!(previews.insert("t1", false, jpeg(200)));
        assert_eq!(previews.len(), 1);
        let shown = previews.preview("t1").image.unwrap();
        assert!(shown.starts_with("data:image/jpeg;base64,/9j/"));
    }

    #[test]
    fn the_count_and_the_bytes_are_bounded_oldest_first() {
        let mut previews = Previews::default();
        for n in 0..=ENTRIES {
            assert!(previews.insert(&format!("t{n}"), false, jpeg(1000)));
        }
        assert_eq!(previews.len(), ENTRIES);
        assert_eq!(previews.preview("t0").image, None);
        assert!(previews.preview(&format!("t{ENTRIES}")).image.is_some());

        let mut previews = Previews::default();
        let each = ENTRY_BYTES;
        let fit = CACHE_BYTES / each;
        for n in 0..=fit {
            assert!(previews.insert(&format!("t{n}"), false, jpeg(each)));
        }
        assert_eq!(previews.len(), fit);
        assert_eq!(previews.preview("t0").image, None);
    }

    #[test]
    fn closed_and_private_tabs_lose_their_preview() {
        let mut previews = Previews::default();
        for id in ["t1", "t2", "t3"] {
            previews.insert(id, false, jpeg(100));
        }
        assert_eq!(previews.retain_live(["t1", "t3"]), ["t2".to_owned()]);
        assert_eq!(previews.retain_live(["t1", "t3"]), Vec::<String>::new());
        assert_eq!(
            previews
                .all()
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            ["t1", "t3"]
        );
    }
}
