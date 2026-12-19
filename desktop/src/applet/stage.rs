//! The applet stage the Mac keeps across launches: which applets were open
//! and how much of the window they took. It lives in `applets/stage.json`,
//! the desktop's applet folder, never in the browser's session, so the
//! browser's own restore knows nothing of applets. Plain data, tested on any
//! host; anything odd in the file reads as no applet open.

use std::io::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::rules::{self, AppletEdge, Layout, PaneSpec, MAX_PANES};

/// The file's name inside the applet folder. Applet folders are named by
/// applet names, which hold no dot, so it never meets one.
pub(super) const FILE: &str = "stage.json";
/// The file, at most; a larger one is not read.
const MAX_BYTES: u64 = 4096;

/// How much of the window the open applets take.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Stage {
    #[default]
    None,
    Whole,
    /// One applet beside the pages, at the right edge when `right`: what an
    /// earlier Zephium kept. It reads as one pane and is never written.
    Side {
        right: bool,
        ratio: f64,
    },
    /// Applets in panes around the pages, the first outermost.
    Panes {
        panes: Vec<PaneSpec>,
    },
}

/// What is kept: the applet open over the whole window (or, from an earlier
/// Zephium, beside the pages), if any, and the stage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Saved {
    pub(super) applet: Option<String>,
    pub(super) stage: Stage,
}

impl Saved {
    /// What keeps `layout`.
    pub(super) fn of(layout: &Layout) -> Self {
        match layout {
            Layout::None => Self::closed(),
            Layout::Whole(name) => Self {
                applet: Some(name.clone()),
                stage: Stage::Whole,
            },
            Layout::Panes(panes) => Self {
                applet: None,
                stage: Stage::Panes {
                    panes: panes.clone(),
                },
            },
        }
    }

    /// The pages have the window.
    pub(super) fn closed() -> Self {
        Self::default()
    }

    /// The layout kept.
    pub(super) fn layout(&self) -> Layout {
        match (&self.applet, &self.stage) {
            (Some(name), Stage::Whole) => Layout::Whole(name.clone()),
            (Some(name), Stage::Side { right, ratio }) => Layout::Panes(vec![PaneSpec {
                name: name.clone(),
                edge: if *right {
                    AppletEdge::Right
                } else {
                    AppletEdge::Left
                },
                ratio: *ratio,
            }]),
            (None, Stage::Panes { panes }) => Layout::Panes(panes.clone()),
            _ => Layout::None,
        }
    }

    /// The share applet `name` was kept beside the pages at.
    pub(super) fn ratio_of(&self, name: &str) -> Option<f64> {
        self.layout().pane(name).map(|pane| pane.ratio)
    }

    fn valid(&self) -> bool {
        let ratio_ok = |ratio: f64| ratio.is_finite() && ratio > 0.0 && ratio < 1.0;
        match (&self.applet, &self.stage) {
            (None, Stage::None) => true,
            (Some(name), Stage::Whole) => rules::check_name(name).is_ok(),
            (Some(name), Stage::Side { ratio, .. }) => {
                rules::check_name(name).is_ok() && ratio_ok(*ratio)
            }
            (None, Stage::Panes { panes }) => {
                !panes.is_empty()
                    && panes.len() <= MAX_PANES
                    && panes.iter().enumerate().all(|(at, pane)| {
                        rules::check_name(&pane.name).is_ok()
                            && ratio_ok(pane.ratio)
                            && panes[..at].iter().all(|before| before.name != pane.name)
                    })
            }
            _ => false,
        }
    }

    /// The kept bytes: nothing open when they are too many, not JSON, or
    /// name an applet the rules refuse.
    pub(super) fn parse(bytes: &[u8]) -> Self {
        if bytes.len() as u64 > MAX_BYTES {
            return Self::closed();
        }
        serde_json::from_slice::<Self>(bytes)
            .ok()
            .filter(Self::valid)
            .unwrap_or_default()
    }

    /// The layout to open again at launch: the one kept, with only the
    /// applets still paired.
    pub(super) fn resume(&self, paired: impl Fn(&str) -> bool) -> Layout {
        match self.layout() {
            Layout::Whole(name) if paired(&name) => Layout::Whole(name),
            Layout::Panes(panes) => {
                let kept: Vec<PaneSpec> = panes.into_iter().filter(|p| paired(&p.name)).collect();
                if kept.is_empty() {
                    Layout::None
                } else {
                    Layout::Panes(kept)
                }
            }
            _ => Layout::None,
        }
    }

    /// What `dir`, the applet folder, keeps.
    pub(super) fn read(dir: &Path) -> Self {
        let path = dir.join(FILE);
        match std::fs::metadata(&path) {
            Ok(meta) if meta.len() <= MAX_BYTES => {
                std::fs::read(&path).map_or_else(|_| Self::closed(), |bytes| Self::parse(&bytes))
            }
            _ => Self::closed(),
        }
    }

    /// Keeps `self` in `dir`: written beside the file, then moved over it,
    /// so a crash leaves the old stage or the new one, never half of one.
    pub(super) fn write(&self, dir: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec(self).map_err(std::io::Error::other)?;
        std::fs::create_dir_all(dir)?;
        let next = dir.join(format!("{FILE}.next"));
        let mut out = std::fs::File::create(&next)?;
        out.write_all(&bytes)?;
        out.sync_all()?;
        drop(out);
        std::fs::rename(&next, dir.join(FILE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(name: &str, edge: AppletEdge, ratio: f64) -> PaneSpec {
        PaneSpec {
            name: name.into(),
            edge,
            ratio,
        }
    }

    fn three() -> Layout {
        Layout::Panes(vec![
            pane("lara", AppletEdge::Right, 0.4),
            pane("notes", AppletEdge::Left, 0.3),
            pane("clock", AppletEdge::Bottom, 0.25),
        ])
    }

    #[test]
    fn a_kept_stage_reads_back_as_it_was_written() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Saved::read(dir.path()), Saved::closed(), "no file yet");
        for layout in [
            Layout::Whole("lara".into()),
            Layout::Panes(vec![pane("lara", AppletEdge::Right, 0.4)]),
            three(),
            Layout::None,
        ] {
            Saved::of(&layout).write(dir.path()).unwrap();
            assert_eq!(Saved::read(dir.path()).layout(), layout);
        }
        assert!(!dir.path().join(format!("{FILE}.next")).exists());
    }

    #[test]
    fn a_stage_an_earlier_zephium_kept_beside_the_pages_reads_as_one_pane() {
        let kept =
            Saved::parse(br#"{"applet":"lara","stage":{"kind":"side","right":true,"ratio":0.3}}"#);
        assert_eq!(
            kept.layout(),
            Layout::Panes(vec![pane("lara", AppletEdge::Right, 0.3)])
        );
        assert_eq!(kept.ratio_of("lara"), Some(0.3));
        assert_eq!(kept.ratio_of("notes"), None);
    }

    #[test]
    fn anything_odd_in_the_file_reads_as_no_applet_open() {
        let cases: [(&str, &[u8]); 15] = [
            ("empty", b""),
            ("not json", b"lara"),
            (
                "a name the rules refuse",
                br#"{"applet":"../x","stage":{"kind":"whole"}}"#,
            ),
            (
                "an upper-case name",
                br#"{"applet":"Lara","stage":{"kind":"whole"}}"#,
            ),
            (
                "an applet with no stage",
                br#"{"applet":"lara","stage":{"kind":"none"}}"#,
            ),
            (
                "a stage with no applet",
                br#"{"applet":null,"stage":{"kind":"whole"}}"#,
            ),
            (
                "an unknown stage",
                br#"{"applet":"lara","stage":{"kind":"half"}}"#,
            ),
            (
                "a ratio out of bounds",
                br#"{"applet":"lara","stage":{"kind":"side","right":true,"ratio":1.5}}"#,
            ),
            ("missing fields", br#"{"applet":"lara"}"#),
            ("no panes", br#"{"applet":null,"stage":{"kind":"panes","panes":[]}}"#),
            (
                "panes with an applet besides",
                br#"{"applet":"lara","stage":{"kind":"panes","panes":[{"name":"lara","edge":"left","ratio":0.3}]}}"#,
            ),
            (
                "an unknown edge",
                br#"{"applet":null,"stage":{"kind":"panes","panes":[{"name":"lara","edge":"top","ratio":0.3}]}}"#,
            ),
            (
                "one applet twice",
                br#"{"applet":null,"stage":{"kind":"panes","panes":[{"name":"lara","edge":"left","ratio":0.3},{"name":"lara","edge":"right","ratio":0.3}]}}"#,
            ),
            (
                "four panes",
                br#"{"applet":null,"stage":{"kind":"panes","panes":[{"name":"a","edge":"left","ratio":0.3},{"name":"b","edge":"left","ratio":0.3},{"name":"c","edge":"left","ratio":0.3},{"name":"d","edge":"left","ratio":0.3}]}}"#,
            ),
            (
                "a pane ratio that is no share",
                br#"{"applet":null,"stage":{"kind":"panes","panes":[{"name":"lara","edge":"left","ratio":0}]}}"#,
            ),
        ];
        for (what, bytes) in cases {
            assert_eq!(Saved::parse(bytes), Saved::closed(), "{what}");
        }
        let mut long = br#"{"applet":"lara","stage":{"kind":"whole"}}"#.to_vec();
        long.extend(std::iter::repeat_n(b' ', MAX_BYTES as usize));
        assert_eq!(Saved::parse(&long), Saved::closed(), "too long");
        assert_eq!(
            Saved::parse(br#"{"applet":"lara","stage":{"kind":"whole"}}"#).layout(),
            Layout::Whole("lara".into())
        );
    }

    #[test]
    fn only_kept_applets_that_are_still_paired_open_again() {
        let paired = |name: &str| name != "notes";
        let whole = Saved::of(&Layout::Whole("lara".into()));
        assert_eq!(whole.resume(paired), Layout::Whole("lara".into()));
        assert_eq!(
            Saved::of(&Layout::Whole("notes".into())).resume(paired),
            Layout::None,
            "removed since"
        );
        assert_eq!(Saved::closed().resume(paired), Layout::None);
        assert_eq!(
            Saved::of(&three()).resume(paired),
            Layout::Panes(vec![
                pane("lara", AppletEdge::Right, 0.4),
                pane("clock", AppletEdge::Bottom, 0.25),
            ])
        );
        assert_eq!(Saved::of(&three()).resume(|_| false), Layout::None);
        assert_eq!(whole.ratio_of("lara"), None);
    }
}
