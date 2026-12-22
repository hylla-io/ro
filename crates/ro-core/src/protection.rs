//! Per-room protection: what a person chose for one room, the app's
//! defaults, and what a page in that room gets.
//!
//! A room ("space" in code) holds a [`RoomProtection`]: one [`Choice`] for
//! each [`ProtectionOption`]. [`resolve`] turns it, with the app's
//! [`ProtectionDefaults`], into the [`EffectiveProtection`] a page uses.
//! Strict covers the rest: it forces tracking codes, the cookie-banner list,
//! the warning before a page without https, the referrer cut and the Global
//! Privacy Control signal on.
//!
//! The sync document carries [`RoomProtection`] as is, so it reads
//! leniently: an unknown value is [`Choice::Inherit`] and an unknown option
//! is ignored, and nothing is written for a choice left at Inherit.

use serde::{Deserialize, Deserializer, Serialize};

/// What one room chose for one option.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// Use the app's setting.
    #[default]
    Inherit,
    On,
    Off,
}

impl Choice {
    pub fn is_inherit(&self) -> bool {
        *self == Self::Inherit
    }

    /// The choice as a switch, with `default` for Inherit.
    pub fn or(self, default: bool) -> bool {
        match self {
            Self::Inherit => default,
            Self::On => true,
            Self::Off => false,
        }
    }
}

/// Reads "inherit", "on" or "off". Any other text is Inherit, so a value a
/// newer device writes never stops an older one reading the whole document.
impl<'de> Deserialize<'de> for Choice {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = std::borrow::Cow::<'de, str>::deserialize(deserializer)?;
        Ok(match text.as_ref() {
            "on" => Self::On,
            "off" => Self::Off,
            _ => Self::Inherit,
        })
    }
}

/// One option a room may set, by the name the sync document uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtectionOption {
    /// The page area rounds down to a common size ([`crate::letterbox`]).
    RoundPageSize,
    /// Forces the options below it on, and cuts the referrer across sites.
    Strict,
    /// Tracking codes are removed from addresses opened from another site.
    TrackingCodes,
    /// The cookie-banner list blocks consent pop-ups.
    CookieBanners,
    /// A page without https shows a warning first ([`crate::https_warning`]).
    HttpsWarning,
    /// The room's store forgets its sign-ins and site data each time ro
    /// quits ([`crate::forget`]). No app setting: Inherit is off.
    ForgetOnQuit,
}

impl ProtectionOption {
    pub const ALL: [Self; 6] = [
        Self::RoundPageSize,
        Self::Strict,
        Self::TrackingCodes,
        Self::CookieBanners,
        Self::HttpsWarning,
        Self::ForgetOnQuit,
    ];

    /// The option's name in the sync document and its edits.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RoundPageSize => "round_page_size",
            Self::Strict => "strict",
            Self::TrackingCodes => "tracking_codes",
            Self::CookieBanners => "cookie_banners",
            Self::HttpsWarning => "https_warning",
            Self::ForgetOnQuit => "forget_on_quit",
        }
    }

    /// The option `text` names; None for a name this build does not know.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|option| option.as_str() == text)
    }
}

/// One room's choices. Each field left at Inherit is absent from the JSON.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RoomProtection {
    #[serde(default, skip_serializing_if = "Choice::is_inherit")]
    pub round_page_size: Choice,
    #[serde(default, skip_serializing_if = "Choice::is_inherit")]
    pub strict: Choice,
    #[serde(default, skip_serializing_if = "Choice::is_inherit")]
    pub tracking_codes: Choice,
    #[serde(default, skip_serializing_if = "Choice::is_inherit")]
    pub cookie_banners: Choice,
    #[serde(default, skip_serializing_if = "Choice::is_inherit")]
    pub https_warning: Choice,
    /// On: the room's store forgets as ro quits. Inherit and Off are off.
    /// The Mac's session snapshot never carries it ([`Self::for_snapshot`]):
    /// it keeps the choice in its own record instead.
    #[serde(default, skip_serializing_if = "Choice::is_inherit")]
    pub forget_on_quit: Choice,
}

impl RoomProtection {
    /// Every option uses the app's setting.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn get(&self, option: ProtectionOption) -> Choice {
        match option {
            ProtectionOption::RoundPageSize => self.round_page_size,
            ProtectionOption::Strict => self.strict,
            ProtectionOption::TrackingCodes => self.tracking_codes,
            ProtectionOption::CookieBanners => self.cookie_banners,
            ProtectionOption::HttpsWarning => self.https_warning,
            ProtectionOption::ForgetOnQuit => self.forget_on_quit,
        }
    }

    /// Whether the room's store forgets as ro quits.
    pub fn forgets(&self) -> bool {
        self.forget_on_quit == Choice::On
    }

    /// The choices a session snapshot keeps: all but forget on quit, which
    /// a snapshot's strict reader does not know, so an older build can
    /// still read the snapshot.
    pub fn for_snapshot(self) -> Self {
        Self {
            forget_on_quit: Choice::Inherit,
            ..self
        }
    }

    pub fn set(&mut self, option: ProtectionOption, choice: Choice) {
        let field = match option {
            ProtectionOption::RoundPageSize => &mut self.round_page_size,
            ProtectionOption::Strict => &mut self.strict,
            ProtectionOption::TrackingCodes => &mut self.tracking_codes,
            ProtectionOption::CookieBanners => &mut self.cookie_banners,
            ProtectionOption::HttpsWarning => &mut self.https_warning,
            ProtectionOption::ForgetOnQuit => &mut self.forget_on_quit,
        };
        *field = choice;
    }
}

/// The app's setting for each option: what a room set to Inherit gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ProtectionDefaults {
    pub round_page_size: bool,
    pub strict: bool,
    pub tracking_codes: bool,
    pub cookie_banners: bool,
    pub https_warning: bool,
}

impl ProtectionDefaults {
    /// The defaults from the stored preferences, each off unless stored as
    /// "true". Tracking codes use the existing app-wide choice,
    /// [`crate::link_privacy::REMOVE_TRACKING_CODES_KEY`].
    pub fn from_settings(stored: impl Fn(&str) -> Option<String>) -> Self {
        use crate::preferences as prefs;
        let read = |key: &str, flag: fn(Option<&str>) -> bool| flag(stored(key).as_deref());
        Self {
            round_page_size: read(prefs::ROUND_PAGE_SIZE_KEY, prefs::round_page_size),
            strict: read(prefs::STRICT_KEY, prefs::strict),
            tracking_codes: read(crate::link_privacy::REMOVE_TRACKING_CODES_KEY, |value| {
                crate::link_privacy::PagePrivacy::from_settings(None, value).remove_tracking_codes
            }),
            cookie_banners: read(prefs::BLOCK_COOKIE_BANNERS_KEY, prefs::block_cookie_banners),
            https_warning: read(prefs::HTTPS_WARNING_KEY, prefs::https_warning),
        }
    }
}

/// What a page in a room gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EffectiveProtection {
    pub round_page_size: bool,
    pub strict: bool,
    pub tracking_codes: bool,
    pub cookie_banners: bool,
    /// No Referer to another site ([`referrer_override`]); strict only.
    pub referrer_cut: bool,
    /// The Global Privacy Control signal is sent even when the app's own
    /// choice is off; strict only.
    pub gpc_forced: bool,
    /// A page without https shows a warning first. Absent where an older
    /// build wrote it: off.
    #[serde(default)]
    pub https_warning: bool,
}

impl EffectiveProtection {
    /// Whether `option` is on for the page.
    pub fn get(&self, option: ProtectionOption) -> bool {
        match option {
            ProtectionOption::RoundPageSize => self.round_page_size,
            ProtectionOption::Strict => self.strict,
            ProtectionOption::TrackingCodes => self.tracking_codes,
            ProtectionOption::CookieBanners => self.cookie_banners,
            ProtectionOption::HttpsWarning => self.https_warning,
            // Not a page's: the store's, as the shell keeps it.
            ProtectionOption::ForgetOnQuit => false,
        }
    }
}

/// What a page in a room gets: each option the room's choice, else the
/// app's default. `floor` is what a locked room may never go below: an On
/// there is on whatever the room chose (its Off and Inherit change
/// nothing). Strict, from any of the three, forces tracking codes, the
/// cookie-banner list, the warning before a page without https, the
/// referrer cut and the signal on.
pub fn resolve(
    room: &RoomProtection,
    defaults: &ProtectionDefaults,
    floor: Option<&RoomProtection>,
) -> EffectiveProtection {
    let pick = |option: ProtectionOption, default: bool| {
        room.get(option).or(default) || floor.is_some_and(|floor| floor.get(option) == Choice::On)
    };
    let strict = pick(ProtectionOption::Strict, defaults.strict);
    EffectiveProtection {
        round_page_size: pick(ProtectionOption::RoundPageSize, defaults.round_page_size),
        strict,
        tracking_codes: strict || pick(ProtectionOption::TrackingCodes, defaults.tracking_codes),
        cookie_banners: strict || pick(ProtectionOption::CookieBanners, defaults.cookie_banners),
        referrer_cut: strict,
        gpc_forced: strict,
        https_warning: strict || pick(ProtectionOption::HttpsWarning, defaults.https_warning),
    }
}

/// The Referer a navigation from `source` to `target` should send instead,
/// or None to leave WebKit's own. Only a page with the referrer cut, going
/// from one web site to another, gets Some(""): no Referer at all. A same-site
/// move, or either address not http(s), is left alone.
pub fn referrer_override(source: &str, target: &str, eff: &EffectiveProtection) -> Option<String> {
    if !eff.referrer_cut {
        return None;
    }
    let site = |address: &str| {
        url::Url::parse(address)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https"))
            .and_then(|url| url.host_str().and_then(crate::link_privacy::site_of_host))
    };
    let (from, to) = (site(source)?, site(target)?);
    (from != to).then(String::new)
}

/// The address of the origin a navigation came from, `scheme://host/` with
/// `:port` when it is not the scheme's default (`port` 0), from the parts
/// WebKit's security origin names. None when the scheme or the host is empty
/// (an opaque origin, such as a sandboxed frame's).
pub fn origin_address(scheme: &str, host: &str, port: u16) -> Option<String> {
    if scheme.is_empty() || host.is_empty() {
        return None;
    }
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    Some(match port {
        0 => format!("{scheme}://{host}/"),
        port => format!("{scheme}://{host}:{port}/"),
    })
}

/// How one navigation's referrer reaches the site it goes to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReferrerCut {
    /// WebKit's own rule: another site gets the site only.
    #[default]
    Keep,
    /// The page loads with no `Referer` at all and its `document.referrer`
    /// is empty: a GET, loaded from a copy of its request without the header.
    Request,
    /// Not a GET (a form's post): its request keeps its body, and the new
    /// page's loads send an empty `Referer`. Its `document.referrer` still
    /// names the site before (no public API clears it for a post).
    Header,
}

/// What one navigation of a page carries beyond the view's own defaults.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NavigationChoices {
    pub referrer: ReferrerCut,
    /// The Global Privacy Control signal is sent for this navigation even
    /// when the app's choice is off. False leaves the view's own choice.
    pub force_gpc: bool,
}

/// What a navigation of `kind` from `source` (the asking frame's origin
/// address, when it has one) to `target` carries for a page that gets
/// `eff`. A strict room cuts the referrer to another site
/// ([`referrer_override`]), except where history replays a load (back,
/// forward, reload, a form sent again): those keep what WebKit holds.
pub fn navigation_choices(
    source: Option<&str>,
    target: &str,
    kind: crate::link_privacy::NavigationKind,
    is_get: bool,
    eff: &EffectiveProtection,
) -> NavigationChoices {
    use crate::link_privacy::NavigationKind::{BackForward, FormResubmitted, Reload};
    let cut = !matches!(kind, BackForward | Reload | FormResubmitted)
        && source.is_some_and(|source| referrer_override(source, target, eff).is_some());
    NavigationChoices {
        referrer: match (cut, is_get) {
            (false, _) => ReferrerCut::Keep,
            (true, true) => ReferrerCut::Request,
            (true, false) => ReferrerCut::Header,
        },
        force_gpc: eff.gpc_forced,
    }
}

/// Whether a page's navigations to another site lose their tracking codes:
/// what its room gives it when it was given one (`eff`), else the app's
/// own setting, as a page outside any room has.
pub fn removes_tracking_codes(eff: Option<&EffectiveProtection>, app_setting: bool) -> bool {
    eff.map_or(app_setting, |eff| eff.tracking_codes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Choice::{Inherit, Off, On};

    fn room(round: Choice, strict: Choice, codes: Choice, cookies: Choice) -> RoomProtection {
        RoomProtection {
            round_page_size: round,
            strict,
            tracking_codes: codes,
            cookie_banners: cookies,
            ..RoomProtection::default()
        }
    }

    /// The flags in field order, the https warning last.
    fn eff(flags: [bool; 7]) -> EffectiveProtection {
        let [round_page_size, strict, tracking_codes, cookie_banners, referrer_cut, gpc_forced, https_warning] =
            flags;
        EffectiveProtection {
            round_page_size,
            strict,
            tracking_codes,
            cookie_banners,
            referrer_cut,
            gpc_forced,
            https_warning,
        }
    }

    const ALL_OFF: ProtectionDefaults = ProtectionDefaults {
        round_page_size: false,
        strict: false,
        tracking_codes: false,
        cookie_banners: false,
        https_warning: false,
    };
    const ALL_ON: ProtectionDefaults = ProtectionDefaults {
        round_page_size: true,
        strict: true,
        tracking_codes: true,
        cookie_banners: true,
        https_warning: true,
    };

    #[test]
    fn every_choice_resolves_against_its_default() {
        // (room choice, app default) -> on
        for (choice, default, on) in [
            (Inherit, false, false),
            (Inherit, true, true),
            (On, false, true),
            (On, true, true),
            (Off, false, false),
            (Off, true, false),
        ] {
            // Forget on quit is no page's option and has no app setting.
            for option in ProtectionOption::ALL
                .into_iter()
                .filter(|option| *option != ProtectionOption::ForgetOnQuit)
            {
                let mut room = RoomProtection::default();
                room.set(option, choice);
                let defaults = if default { ALL_ON } else { ALL_OFF };
                // Only the option under test may be on by default, so
                // strict forces nothing else here.
                let defaults = ProtectionDefaults {
                    strict: default && option == ProtectionOption::Strict,
                    ..defaults
                };
                let got = resolve(&room, &defaults, None);
                assert_eq!(
                    got.get(option),
                    on,
                    "{option:?} {choice:?} default {default}"
                );
            }
        }
    }

    #[test]
    fn the_resolve_table() {
        let cases = [
            // Nothing set, everything off.
            (RoomProtection::default(), ALL_OFF, None, eff([false; 7])),
            // Strict on in the room forces the five it covers, not the page size.
            (
                room(Inherit, On, Inherit, Inherit),
                ALL_OFF,
                None,
                eff([false, true, true, true, true, true, true]),
            ),
            // Strict forces even what the room turned off.
            (
                RoomProtection {
                    https_warning: Off,
                    ..room(Off, On, Off, Off)
                },
                ALL_OFF,
                None,
                eff([false, true, true, true, true, true, true]),
            ),
            // Strict from the app default.
            (
                RoomProtection::default(),
                ProtectionDefaults {
                    strict: true,
                    ..ALL_OFF
                },
                None,
                eff([false, true, true, true, true, true, true]),
            ),
            // A room turns strict off against an app default of on.
            (
                room(Inherit, Off, Inherit, Inherit),
                ProtectionDefaults {
                    strict: true,
                    ..ALL_OFF
                },
                None,
                eff([false; 7]),
            ),
            // The room's Off beats the app's On; the rest inherit.
            (
                room(Off, Off, Inherit, Off),
                ALL_ON,
                None,
                eff([false, false, true, false, false, false, true]),
            ),
            // The warning alone, from the room or the app, forces nothing else.
            (
                RoomProtection {
                    https_warning: On,
                    ..RoomProtection::default()
                },
                ALL_OFF,
                None,
                eff([false, false, false, false, false, false, true]),
            ),
            (
                RoomProtection::default(),
                ProtectionDefaults {
                    https_warning: true,
                    ..ALL_OFF
                },
                None,
                eff([false, false, false, false, false, false, true]),
            ),
            (
                RoomProtection {
                    https_warning: Off,
                    ..RoomProtection::default()
                },
                ProtectionDefaults {
                    https_warning: true,
                    ..ALL_OFF
                },
                None,
                eff([false; 7]),
            ),
            // A floor's On wins over the room's Off.
            (
                room(Off, Off, Off, Off),
                ALL_OFF,
                Some(room(On, Inherit, Inherit, On)),
                eff([true, false, false, true, false, false, false]),
            ),
            (
                RoomProtection {
                    https_warning: Off,
                    ..room(Off, Off, Off, Off)
                },
                ALL_OFF,
                Some(RoomProtection {
                    https_warning: On,
                    ..RoomProtection::default()
                }),
                eff([false, false, false, false, false, false, true]),
            ),
            // A floor's strict forces what strict covers.
            (
                room(Off, Off, Off, Off),
                ALL_OFF,
                Some(room(Inherit, On, Inherit, Inherit)),
                eff([false, true, true, true, true, true, true]),
            ),
            // A floor's Off and Inherit never turn anything off.
            (
                RoomProtection {
                    https_warning: On,
                    ..room(On, On, On, On)
                },
                ALL_OFF,
                Some(RoomProtection {
                    https_warning: Off,
                    ..room(Off, Off, Off, Off)
                }),
                eff([true; 7]),
            ),
        ];
        for (at, (room, defaults, floor, want)) in cases.into_iter().enumerate() {
            assert_eq!(resolve(&room, &defaults, floor.as_ref()), want, "case {at}");
        }
    }

    #[test]
    fn choices_read_leniently_and_write_only_what_was_chosen() {
        let read =
            |json: serde_json::Value| serde_json::from_value::<RoomProtection>(json).unwrap();
        assert_eq!(read(serde_json::json!({})), RoomProtection::default());
        assert_eq!(
            read(serde_json::json!({"strict": "on", "round_page_size": "off"})),
            room(Off, On, Inherit, Inherit)
        );
        assert_eq!(
            read(serde_json::json!({"strict": "maximum", "cookie_banners": "inherit"})),
            RoomProtection::default(),
            "an unknown value reads as inherit"
        );
        assert_eq!(
            read(serde_json::json!({"fingerprinting": "on", "tracking_codes": "on"})),
            room(Inherit, Inherit, On, Inherit),
            "an unknown option is ignored"
        );

        assert_eq!(
            serde_json::to_value(RoomProtection::default()).unwrap(),
            serde_json::json!({})
        );
        let bank = room(On, On, Inherit, Off);
        let text = serde_json::to_value(bank).unwrap();
        assert_eq!(
            text,
            serde_json::json!({"round_page_size": "on", "strict": "on", "cookie_banners": "off"})
        );
        assert_eq!(
            serde_json::from_value::<RoomProtection>(text).unwrap(),
            bank
        );

        for (choice, wire) in [(Inherit, "inherit"), (On, "on"), (Off, "off")] {
            assert_eq!(
                serde_json::to_value(choice).unwrap(),
                serde_json::json!(wire)
            );
            assert_eq!(
                serde_json::from_value::<Choice>(serde_json::json!(wire)).unwrap(),
                choice
            );
        }
        assert_eq!(
            serde_json::from_value::<Choice>(serde_json::json!("ON")).unwrap(),
            Inherit
        );
    }

    #[test]
    fn what_a_page_gets_reads_without_the_warning_as_off() {
        // Written by a build before the warning existed.
        let old = serde_json::json!({
            "round_page_size": false,
            "strict": true,
            "tracking_codes": true,
            "cookie_banners": true,
            "referrer_cut": true,
            "gpc_forced": true
        });
        assert_eq!(
            serde_json::from_value::<EffectiveProtection>(old).unwrap(),
            eff([false, true, true, true, true, true, false])
        );
        let now = eff([false, false, false, false, false, false, true]);
        let text = serde_json::to_value(now).unwrap();
        assert_eq!(text["https_warning"], serde_json::json!(true));
        assert_eq!(
            serde_json::from_value::<EffectiveProtection>(text).unwrap(),
            now
        );
    }

    #[test]
    fn options_have_stable_wire_names() {
        let names: Vec<&str> = ProtectionOption::ALL.iter().map(|o| o.as_str()).collect();
        assert_eq!(
            names,
            [
                "round_page_size",
                "strict",
                "tracking_codes",
                "cookie_banners",
                "https_warning",
                "forget_on_quit"
            ]
        );
        for option in ProtectionOption::ALL {
            assert_eq!(ProtectionOption::parse(option.as_str()), Some(option));
            assert_eq!(
                serde_json::to_value(option).unwrap(),
                serde_json::json!(option.as_str())
            );
            let mut room = RoomProtection::default();
            room.set(option, On);
            assert_eq!(room.get(option), On);
            assert!(!room.is_default());
            assert_eq!(
                serde_json::to_value(room).unwrap(),
                serde_json::json!({option.as_str(): "on"}),
                "set touches only its own field"
            );
        }
        assert!(RoomProtection::default().is_default());
        assert_eq!(ProtectionOption::parse("fingerprinting"), None);
        assert_eq!(ProtectionOption::parse("Strict"), None);
    }

    #[test]
    fn forget_on_quit_is_the_rooms_own_and_never_reaches_a_page_or_a_snapshot() {
        for (choice, forgets) in [(Inherit, false), (On, true), (Off, false)] {
            let mut room = RoomProtection::default();
            room.set(ProtectionOption::ForgetOnQuit, choice);
            assert_eq!(room.forgets(), forgets, "{choice:?}");
            // A page gets nothing from it, whatever the app settings.
            for defaults in [ALL_OFF, ALL_ON] {
                let page = resolve(&room, &defaults, Some(&room));
                assert!(!page.get(ProtectionOption::ForgetOnQuit));
                assert_eq!(page, resolve(&room.for_snapshot(), &defaults, None));
            }
            // The snapshot keeps every other choice, and not this one.
            let bank = RoomProtection {
                strict: On,
                forget_on_quit: choice,
                ..RoomProtection::default()
            };
            assert_eq!(
                serde_json::to_value(bank.for_snapshot()).unwrap(),
                serde_json::json!({"strict": "on"})
            );
        }
        // The sync document carries it, and an older reader ignores it.
        let sent = serde_json::json!({"forget_on_quit": "on"});
        assert!(serde_json::from_value::<RoomProtection>(sent)
            .unwrap()
            .forgets());
    }

    #[test]
    fn app_defaults_come_from_the_stored_preferences() {
        let none = |_: &str| None;
        assert_eq!(ProtectionDefaults::from_settings(none), ALL_OFF);
        let all = |key: &str| {
            [
                crate::preferences::ROUND_PAGE_SIZE_KEY,
                crate::preferences::STRICT_KEY,
                crate::preferences::BLOCK_COOKIE_BANNERS_KEY,
                crate::link_privacy::REMOVE_TRACKING_CODES_KEY,
                crate::preferences::HTTPS_WARNING_KEY,
            ]
            .contains(&key)
            .then(|| "true".to_owned())
        };
        assert_eq!(ProtectionDefaults::from_settings(all), ALL_ON);
        let odd = |_: &str| Some("yes".to_owned());
        assert_eq!(ProtectionDefaults::from_settings(odd), ALL_OFF);
    }

    #[test]
    fn the_referrer_is_cut_only_across_sites_in_a_strict_room() {
        let strict = eff([false, true, true, true, true, true, true]);
        let ordinary = EffectiveProtection::default();
        for (source, target, eff, want) in [
            (
                "https://news.example/a",
                "https://shop.example/b",
                strict,
                Some(""),
            ),
            (
                "https://news.example/a",
                "https://shop.example/b",
                ordinary,
                None,
            ),
            // Same site, another host: kept.
            (
                "https://www.news.example/a",
                "https://news.example/b",
                strict,
                None,
            ),
            (
                "https://a.example.co.uk/",
                "https://b.example.co.uk/",
                strict,
                None,
            ),
            // Two sites under one public suffix.
            (
                "https://one.github.io/",
                "https://two.github.io/",
                strict,
                Some(""),
            ),
            (
                "http://localhost:8000/",
                "http://127.0.0.1:8000/",
                strict,
                Some(""),
            ),
            // Not web addresses: nothing to do.
            ("about:blank", "https://shop.example/", strict, None),
            ("https://news.example/", "data:text/plain,hi", strict, None),
            ("file:///tmp/a.html", "https://shop.example/", strict, None),
            ("not a url", "https://shop.example/", strict, None),
        ] {
            assert_eq!(
                referrer_override(source, target, &eff).as_deref(),
                want,
                "{source} -> {target} strict {}",
                eff.strict
            );
        }
    }

    #[test]
    fn a_frames_origin_reads_as_an_address() {
        for (scheme, host, port, want) in [
            ("https", "news.example", 0, Some("https://news.example/")),
            ("http", "127.0.0.1", 8123, Some("http://127.0.0.1:8123/")),
            ("http", "localhost", 80, Some("http://localhost:80/")),
            ("http", "::1", 8123, Some("http://[::1]:8123/")),
            // An opaque origin names no scheme or host.
            ("", "", 0, None),
            ("https", "", 0, None),
            ("", "news.example", 0, None),
        ] {
            assert_eq!(
                origin_address(scheme, host, port).as_deref(),
                want,
                "{scheme} {host} {port}"
            );
        }
    }

    #[test]
    fn strict_cuts_the_referrer_across_sites_and_forces_the_signal_on_every_navigation() {
        use crate::link_privacy::NavigationKind::{
            BackForward, FormResubmitted, FormSubmitted, Link, Other, Reload,
        };
        let strict = resolve(
            &RoomProtection {
                strict: On,
                ..RoomProtection::default()
            },
            &ProtectionDefaults::default(),
            None,
        );
        let ordinary = resolve(
            &RoomProtection::default(),
            &ProtectionDefaults::default(),
            None,
        );
        let news = Some("https://news.example/");
        let shop = "https://shop.example/b";
        let choices = |referrer, force_gpc| NavigationChoices {
            referrer,
            force_gpc,
        };
        use ReferrerCut::{Header, Keep, Request};
        for (source, target, kind, get, eff, want) in [
            (news, shop, Link, true, strict, choices(Request, true)),
            (news, shop, Other, true, strict, choices(Request, true)),
            // A form's post keeps its body: only the header is cut.
            (
                news,
                shop,
                FormSubmitted,
                false,
                strict,
                choices(Header, true),
            ),
            (
                news,
                shop,
                FormSubmitted,
                true,
                strict,
                choices(Request, true),
            ),
            // History replays keep what WebKit holds.
            (news, shop, BackForward, true, strict, choices(Keep, true)),
            (news, shop, Reload, true, strict, choices(Keep, true)),
            (
                news,
                shop,
                FormResubmitted,
                false,
                strict,
                choices(Keep, true),
            ),
            // Same site.
            (
                news,
                "https://news.example/b",
                Link,
                true,
                strict,
                choices(Keep, true),
            ),
            // A typed address or a bookmark has no asking frame.
            (None, shop, Other, true, strict, choices(Keep, true)),
            (news, shop, Link, true, ordinary, choices(Keep, false)),
            (
                news,
                shop,
                FormSubmitted,
                false,
                ordinary,
                choices(Keep, false),
            ),
        ] {
            assert_eq!(
                navigation_choices(source, target, kind, get, &eff),
                want,
                "{source:?} -> {target} {kind:?} get {get} strict {}",
                eff.strict
            );
        }
    }

    #[test]
    fn tracking_codes_follow_the_room_and_strict_forces_them_with_the_app_setting_off() {
        let room = |strict, codes| {
            resolve(
                &RoomProtection {
                    strict,
                    tracking_codes: codes,
                    ..RoomProtection::default()
                },
                &ProtectionDefaults::default(),
                None,
            )
        };
        for (eff, app_setting, want) in [
            (Some(room(On, Inherit)), false, true),
            (Some(room(On, Off)), false, true),
            (Some(room(Inherit, On)), false, true),
            (Some(room(Inherit, Off)), true, false),
            (Some(room(Inherit, Inherit)), false, false),
            // A page the shell gave nothing follows the app setting.
            (None, true, true),
            (None, false, false),
        ] {
            assert_eq!(
                removes_tracking_codes(eff.as_ref(), app_setting),
                want,
                "{eff:?} app {app_setting}"
            );
        }
    }
}
