//! Per-room protection: what a person chose for one room, the app's
//! defaults, and what a page in that room gets.
//!
//! A room ("space" in code) holds a [`RoomProtection`]: one [`Choice`] for
//! each [`ProtectionOption`]. [`resolve`] turns it, with the app's
//! [`ProtectionDefaults`], into the [`EffectiveProtection`] a page uses.
//! Strict covers the rest: it forces tracking codes, the cookie-banner list,
//! the referrer cut and the Global Privacy Control signal on.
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
}

impl ProtectionOption {
    pub const ALL: [Self; 4] = [
        Self::RoundPageSize,
        Self::Strict,
        Self::TrackingCodes,
        Self::CookieBanners,
    ];

    /// The option's name in the sync document and its edits.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RoundPageSize => "round_page_size",
            Self::Strict => "strict",
            Self::TrackingCodes => "tracking_codes",
            Self::CookieBanners => "cookie_banners",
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
        }
    }

    pub fn set(&mut self, option: ProtectionOption, choice: Choice) {
        let field = match option {
            ProtectionOption::RoundPageSize => &mut self.round_page_size,
            ProtectionOption::Strict => &mut self.strict,
            ProtectionOption::TrackingCodes => &mut self.tracking_codes,
            ProtectionOption::CookieBanners => &mut self.cookie_banners,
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
}

impl EffectiveProtection {
    /// Whether `option` is on for the page.
    pub fn get(&self, option: ProtectionOption) -> bool {
        match option {
            ProtectionOption::RoundPageSize => self.round_page_size,
            ProtectionOption::Strict => self.strict,
            ProtectionOption::TrackingCodes => self.tracking_codes,
            ProtectionOption::CookieBanners => self.cookie_banners,
        }
    }
}

/// What a page in a room gets: each option the room's choice, else the
/// app's default. `floor` is what a locked room may never go below: an On
/// there is on whatever the room chose (its Off and Inherit change
/// nothing). Strict, from any of the three, forces tracking codes, the
/// cookie-banner list, the referrer cut and the signal on.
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
        }
    }

    fn eff(flags: [bool; 6]) -> EffectiveProtection {
        let [round_page_size, strict, tracking_codes, cookie_banners, referrer_cut, gpc_forced] =
            flags;
        EffectiveProtection {
            round_page_size,
            strict,
            tracking_codes,
            cookie_banners,
            referrer_cut,
            gpc_forced,
        }
    }

    const ALL_OFF: ProtectionDefaults = ProtectionDefaults {
        round_page_size: false,
        strict: false,
        tracking_codes: false,
        cookie_banners: false,
    };
    const ALL_ON: ProtectionDefaults = ProtectionDefaults {
        round_page_size: true,
        strict: true,
        tracking_codes: true,
        cookie_banners: true,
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
            for option in ProtectionOption::ALL {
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
            (RoomProtection::default(), ALL_OFF, None, eff([false; 6])),
            // Strict on in the room forces the four it covers, not the page size.
            (
                room(Inherit, On, Inherit, Inherit),
                ALL_OFF,
                None,
                eff([false, true, true, true, true, true]),
            ),
            // Strict forces even what the room turned off.
            (
                room(Off, On, Off, Off),
                ALL_OFF,
                None,
                eff([false, true, true, true, true, true]),
            ),
            // Strict from the app default.
            (
                RoomProtection::default(),
                ProtectionDefaults {
                    strict: true,
                    ..ALL_OFF
                },
                None,
                eff([false, true, true, true, true, true]),
            ),
            // A room turns strict off against an app default of on.
            (
                room(Inherit, Off, Inherit, Inherit),
                ProtectionDefaults {
                    strict: true,
                    ..ALL_OFF
                },
                None,
                eff([false; 6]),
            ),
            // The room's Off beats the app's On; the rest inherit.
            (
                room(Off, Off, Inherit, Off),
                ALL_ON,
                None,
                eff([false, false, true, false, false, false]),
            ),
            // A floor's On wins over the room's Off.
            (
                room(Off, Off, Off, Off),
                ALL_OFF,
                Some(room(On, Inherit, Inherit, On)),
                eff([true, false, false, true, false, false]),
            ),
            // A floor's strict forces what strict covers.
            (
                room(Off, Off, Off, Off),
                ALL_OFF,
                Some(room(Inherit, On, Inherit, Inherit)),
                eff([false, true, true, true, true, true]),
            ),
            // A floor's Off and Inherit never turn anything off.
            (
                room(On, On, On, On),
                ALL_OFF,
                Some(room(Off, Off, Off, Off)),
                eff([true; 6]),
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
    fn options_have_stable_wire_names() {
        let names: Vec<&str> = ProtectionOption::ALL.iter().map(|o| o.as_str()).collect();
        assert_eq!(
            names,
            [
                "round_page_size",
                "strict",
                "tracking_codes",
                "cookie_banners"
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
    fn app_defaults_come_from_the_stored_preferences() {
        let none = |_: &str| None;
        assert_eq!(ProtectionDefaults::from_settings(none), ALL_OFF);
        let all = |key: &str| {
            [
                crate::preferences::ROUND_PAGE_SIZE_KEY,
                crate::preferences::STRICT_KEY,
                crate::preferences::BLOCK_COOKIE_BANNERS_KEY,
                crate::link_privacy::REMOVE_TRACKING_CODES_KEY,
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
        let strict = eff([false, true, true, true, true, true]);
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
}
