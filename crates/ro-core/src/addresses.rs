//! Addresses: the names, addresses, email addresses and phone numbers a
//! person keeps for filling web forms, which of them a room offers first,
//! and what goes into each field of a form.
//!
//! What is kept is an [`AddressBook`], stored as one local setting
//! ([`BOOK_KEY`]). It never leaves the device: the setting is not synced. An
//! identity is either text the person typed into ro, or only a reference to
//! a card in the system's Contacts (the person's own card, or a contact they
//! chose); ro reads a referenced card only at the moment the person picks it
//! to fill a form, and keeps none of its text.
//!
//! Rooms are separate. A room may name its own identity, name none, or use
//! the app's default. A room that says nothing uses the app's default,
//! except a strict room: it offers nothing until the person names an
//! identity for it, or chooses the app's default, by hand.
//!
//! [`plan`] turns a form ([`crate::form`]) and one identity's text into the
//! text for each field. It names only fields of the focused field's own form,
//! in the top document, that a person can see and change and that
//! [`crate::form::classify`] read as a name, address, email or phone field:
//! never a hidden field, a field of another frame, a password, a card field
//! or a field it could not read. Plain data: no engine, no platform.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::form::{FieldKind, Form};

/// The stored [`AddressBook`], as JSON. Empty means none.
pub const BOOK_KEY: &str = "addresses.book";
/// Whether ro offers to fill addresses at all. On unless stored as "false".
pub const OFFER_KEY: &str = "addresses.offer";

/// An address book holds at most this many identities.
pub const MAX_IDENTITIES: usize = 20;
/// Each text an identity holds is at most this many characters.
pub const MAX_TEXT: usize = 256;
/// A label is at most this many characters.
pub const MAX_LABEL: usize = 64;
/// An identity's id, or a contact's, is at most this many bytes.
pub const MAX_ID: usize = 128;

/// The stored [`OFFER_KEY`]: on unless explicitly "false".
pub fn offer_on(value: Option<&str>) -> bool {
    value != Some("false")
}

/// A name, an address, an email address and a phone number. Each part may
/// be empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub given: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub additional: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub family: String,
    /// The street address, one line per line.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub street: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub city: String,
    /// A state, province or region, as the person writes it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub region: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub postal_code: String,
    /// The country's name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub country: String,
    /// The country's ISO 3166-1 two-letter code, upper case.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub country_code: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub email: String,
    /// A phone number as the person writes it, best with its "+" code.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub phone: String,
}

impl Card {
    fn parts(&self) -> [&String; 11] {
        [
            &self.given,
            &self.additional,
            &self.family,
            &self.street,
            &self.city,
            &self.region,
            &self.postal_code,
            &self.country,
            &self.country_code,
            &self.email,
            &self.phone,
        ]
    }

    fn valid(&self) -> bool {
        self.parts()
            .iter()
            .all(|part| part.chars().count() <= MAX_TEXT && !part.chars().any(forbidden))
            && self.street.lines().count() <= 3
            && [
                &self.given,
                &self.family,
                &self.email,
                &self.phone,
                &self.city,
            ]
            .iter()
            .all(|part| !part.contains('\n'))
            && (self.country_code.is_empty()
                || (self.country_code.len() == 2
                    && self.country_code.bytes().all(|b| b.is_ascii_uppercase())))
    }

    /// Nothing to fill.
    pub fn is_empty(&self) -> bool {
        self.parts().iter().all(|part| part.trim().is_empty())
    }
}

/// A control character other than a line break.
fn forbidden(ch: char) -> bool {
    ch.is_control() && ch != '\n'
}

/// Where an identity's text comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    /// Text the person typed into ro.
    Typed { card: Box<Card> },
    /// The person's own card in Contacts, read when they pick it.
    Me,
    /// A contact the person chose, by the system's identifier only, read
    /// when they pick it.
    Contact { contact: String },
}

/// One identity the person keeps: a label they chose, and its source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub id: String,
    pub label: String,
    pub source: Source,
}

impl Identity {
    fn valid(&self) -> bool {
        valid_id(&self.id)
            && !self.label.trim().is_empty()
            && self.label.chars().count() <= MAX_LABEL
            && !self.label.chars().any(char::is_control)
            && match &self.source {
                Source::Typed { card } => card.valid(),
                Source::Me => true,
                Source::Contact { contact } => {
                    !contact.is_empty()
                        && contact.len() <= MAX_ID
                        && contact.bytes().all(|b| b.is_ascii_graphic())
                }
            }
    }
}

/// An identity's id: letters, digits and hyphens, and never a word a room
/// choice uses.
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && id != APP
        && id != NONE
}

const APP: &str = "app";
const NONE: &str = "none";

/// What a room chose.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum RoomChoice {
    /// The app's default, chosen by hand: a strict room uses it too.
    App,
    /// No address in this room.
    Nothing,
    /// This identity first.
    Identity(String),
}

impl From<String> for RoomChoice {
    fn from(text: String) -> Self {
        match text.as_str() {
            APP => Self::App,
            NONE => Self::Nothing,
            _ => Self::Identity(text),
        }
    }
}

impl From<RoomChoice> for String {
    fn from(choice: RoomChoice) -> Self {
        match choice {
            RoomChoice::App => APP.to_owned(),
            RoomChoice::Nothing => NONE.to_owned(),
            RoomChoice::Identity(id) => id,
        }
    }
}

/// Every identity, the app's default and each room's choice.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddressBook {
    pub identities: Vec<Identity>,
    /// The identity a room offers first when it says nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// Each room's choice, by the room's id. A room not here says nothing.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub rooms: BTreeMap<String, RoomChoice>,
}

impl AddressBook {
    /// Reads a stored book. None when it is not one, or breaks a bound:
    /// too many identities, a repeated id, a text too long, or a default or
    /// room choice that names an identity it does not hold.
    pub fn from_setting(value: &str) -> Option<Self> {
        if value.len() > 64 * 1024 || !value.trim_start().starts_with('{') {
            return None;
        }
        let book: Self = serde_json::from_str(value).ok()?;
        book.valid().then_some(book)
    }

    /// The stored book, or an empty one when it is missing or not valid.
    pub fn read(value: Option<&str>) -> Self {
        value.and_then(Self::from_setting).unwrap_or_default()
    }

    fn valid(&self) -> bool {
        let held = |id: &str| self.identities.iter().any(|identity| identity.id == id);
        self.identities.len() <= MAX_IDENTITIES
            && self.identities.iter().all(Identity::valid)
            && self
                .identities
                .iter()
                .enumerate()
                .all(|(at, identity)| !self.identities[..at].iter().any(|i| i.id == identity.id))
            && self.default.as_deref().is_none_or(held)
            && self.rooms.len() <= crate::session::MAX_SESSION_SPACES
            && self.rooms.iter().all(|(room, choice)| {
                crate::ids::SpaceId::parse(room).is_some()
                    && match choice {
                        RoomChoice::Identity(id) => held(id),
                        RoomChoice::App | RoomChoice::Nothing => true,
                    }
            })
    }

    pub fn get(&self, id: &str) -> Option<&Identity> {
        self.identities.iter().find(|identity| identity.id == id)
    }
}

/// One identity a page may be offered, and whether it is the room's first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offer<'a> {
    pub identity: &'a Identity,
    pub first: bool,
}

/// The identities a page in `room` is offered, its room's first. A room
/// that chose none, or a strict room that chose nothing, gets none at all.
pub fn offers<'a>(book: &'a AddressBook, room: Option<&str>, strict: bool) -> Vec<Offer<'a>> {
    let first = match room.and_then(|room| book.rooms.get(room)) {
        Some(RoomChoice::Nothing) => return Vec::new(),
        Some(RoomChoice::Identity(id)) => Some(id.as_str()),
        Some(RoomChoice::App) => book.default.as_deref(),
        None if strict => return Vec::new(),
        None => book.default.as_deref(),
    };
    let first = first.and_then(|id| book.get(id));
    first
        .map(|identity| Offer {
            identity,
            first: true,
        })
        .into_iter()
        .chain(
            book.identities
                .iter()
                .filter(|identity| Some(*identity) != first)
                .map(|identity| Offer {
                    identity,
                    first: false,
                }),
        )
        .collect()
}

/// The text for one field: `text`, or for a list, the first of its options
/// whose value or label is `text` or one of `choices`, ignoring case.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Fill {
    pub field: usize,
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

/// What to write into which field when the person fills the form of the
/// focused field with `card`, in document order. Empty when the focused
/// field is not a name, address, email or phone field a person can use in
/// the top document.
pub fn plan(form: &Form, kinds: &[FieldKind], card: &Card) -> Vec<Fill> {
    let group = group(form, kinds);
    let lines: Vec<&str> = card
        .street
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let streets = street_slots(form, kinds, &group);
    let mut fills = Vec::new();
    for at in group {
        let field = &form.fields[at];
        let list = field.tag == "select";
        let detail = detail(&field.autocomplete);
        let (text, choices) = match kinds[at] {
            FieldKind::FullName => (full_name(card), Vec::new()),
            FieldKind::GivenName => (card.given.clone(), Vec::new()),
            FieldKind::AdditionalName => (card.additional.clone(), Vec::new()),
            FieldKind::FamilyName => (card.family.clone(), Vec::new()),
            FieldKind::Street => {
                let slot = streets
                    .iter()
                    .find(|(field, _)| *field == at)
                    .map_or(Slot::Whole, |(_, slot)| *slot);
                (
                    street_text(&lines, slot, field.tag == "textarea"),
                    Vec::new(),
                )
            }
            FieldKind::City => (card.city.clone(), Vec::new()),
            FieldKind::Region => region(card, list),
            FieldKind::PostalCode => (card.postal_code.clone(), Vec::new()),
            FieldKind::Country => country(card, list, detail.as_deref() == Some("country")),
            FieldKind::Email => (card.email.clone(), Vec::new()),
            FieldKind::Phone => (phone(&card.phone, detail.as_deref()), Vec::new()),
            _ => continue,
        };
        let text = text.trim().to_owned();
        if text.is_empty() {
            continue;
        }
        fills.push(Fill {
            field: at,
            text,
            choices,
        });
    }
    fills
}

/// Whether the focused field is one an address fills: a name, address,
/// email or phone field a person can use, in the top document.
pub fn can_fill(form: &Form, kinds: &[FieldKind]) -> bool {
    !group(form, kinds).is_empty()
}

/// The fields of the focused field's form an address may fill, in document
/// order; none when the focused field is not one of them.
fn group(form: &Form, kinds: &[FieldKind]) -> Vec<usize> {
    let Some(focused) = form.focused else {
        return Vec::new();
    };
    let Some(here) = form.fields.get(focused) else {
        return Vec::new();
    };
    let fits = |at: usize| {
        let field = &form.fields[at];
        field.frame_origin == form.origin
            && crate::form::same_group(here, field)
            && crate::form::usable(field)
            && kinds.get(at).is_some_and(|kind| kind.is_contact())
    };
    if !fits(focused) {
        return Vec::new();
    }
    (0..form.fields.len().min(kinds.len()))
        .filter(|&at| fits(at))
        .collect()
}

/// The WHATWG autofill field name of an autocomplete attribute, lower case.
fn detail(autocomplete: &str) -> Option<String> {
    let lower = autocomplete.to_ascii_lowercase();
    let mut tokens: Vec<&str> = lower.split_ascii_whitespace().collect();
    if tokens.last() == Some(&"webauthn") {
        tokens.pop();
    }
    tokens.last().map(|token| (*token).to_owned())
}

/// Which lines of the street a street field gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Whole,
    Line(usize),
    Rest(usize),
}

/// Each street field's lines. The autocomplete token decides first; then a
/// field whose words name a second line ("address2", "apt", "suite") gets
/// line two; the others go by order: one field alone gets every line, two
/// or more get one line each and the last the rest.
fn street_slots(form: &Form, kinds: &[FieldKind], group: &[usize]) -> Vec<(usize, Slot)> {
    let streets: Vec<usize> = group
        .iter()
        .copied()
        .filter(|&at| kinds[at] == FieldKind::Street)
        .collect();
    let mut slots = Vec::new();
    let mut open = Vec::new();
    for &at in &streets {
        let field = &form.fields[at];
        match detail(&field.autocomplete).as_deref() {
            Some("street-address") => slots.push((at, Slot::Whole)),
            Some("address-line1") => slots.push((at, Slot::Line(0))),
            Some("address-line2") => slots.push((at, Slot::Line(1))),
            Some("address-line3") => slots.push((at, Slot::Rest(2))),
            _ if second_line(field) => slots.push((at, Slot::Line(1))),
            _ => open.push(at),
        }
    }
    let first_taken = slots.iter().any(|(_, slot)| *slot == Slot::Line(0));
    let second_taken = slots.iter().any(|(_, slot)| *slot == Slot::Line(1));
    let count = open.len();
    for (index, at) in open.into_iter().enumerate() {
        let slot = if streets.len() == 1 {
            Slot::Whole
        } else if !first_taken && index == 0 {
            // The first open field is line one; with line two taken by its
            // words, it is the only line left before it.
            Slot::Line(0)
        } else {
            let line = index + usize::from(first_taken) + usize::from(second_taken);
            if index + 1 == count {
                Slot::Rest(line)
            } else {
                Slot::Line(line)
            }
        };
        slots.push((at, slot));
    }
    slots
}

fn second_line(field: &crate::form::Field) -> bool {
    let text = [&field.name, &field.id, &field.label, &field.placeholder]
        .iter()
        .map(|text| text.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ");
    let joined: String = text.chars().filter(|ch| ch.is_alphanumeric()).collect();
    [
        "address2",
        "addressline2",
        "addr2",
        "line2",
        "street2",
        "apartment",
        "suite",
        "adresszusatz",
    ]
    .iter()
    .any(|word| joined.contains(word))
        || text
            .split(|ch: char| !ch.is_alphanumeric())
            .any(|word| matches!(word, "apt" | "unit" | "flat"))
}

fn street_text(lines: &[&str], slot: Slot, multiline: bool) -> String {
    let join = |lines: &[&str]| lines.join(if multiline { "\n" } else { ", " });
    match slot {
        Slot::Whole => join(lines),
        Slot::Line(at) => lines
            .get(at)
            .map(|line| (*line).to_owned())
            .unwrap_or_default(),
        Slot::Rest(from) => lines.get(from..).map(join).unwrap_or_default(),
    }
}

/// Countries where a whole name starts with the family name.
const FAMILY_FIRST: &[&str] = &["CN", "HK", "HU", "JP", "KR", "MO", "TW", "VN"];

fn full_name(card: &Card) -> String {
    let given = [card.given.trim(), card.additional.trim()];
    let family = card.family.trim();
    let parts: Vec<&str> = if FAMILY_FIRST.contains(&card.country_code.as_str()) {
        std::iter::once(family).chain(given).collect()
    } else {
        given.into_iter().chain(std::iter::once(family)).collect()
    };
    parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A country field gets the name, or the two-letter code where the
/// autocomplete token asks for one (WHATWG "country" is a code,
/// "country-name" a name). A list may hold either, or a common other name.
fn country(card: &Card, list: bool, code: bool) -> (String, Vec<String>) {
    let name = card.country.trim();
    let iso = card.country_code.trim();
    let text = if (code || name.is_empty()) && !iso.is_empty() {
        iso
    } else {
        name
    };
    if !list {
        return (text.to_owned(), Vec::new());
    }
    let mut choices: Vec<String> = Vec::new();
    for choice in [iso, name].into_iter().chain(
        COUNTRY_NAMES
            .iter()
            .filter(|(known, _)| *known == iso)
            .flat_map(|(_, names)| names.iter().copied()),
    ) {
        if !choice.is_empty() && choice != text && !choices.iter().any(|seen| seen == choice) {
            choices.push(choice.to_owned());
        }
    }
    (text.to_owned(), choices)
}

/// Other names lists use for a few countries.
const COUNTRY_NAMES: &[(&str, &[&str])] = &[
    (
        "US",
        &["USA", "United States", "United States of America", "U.S.A."],
    ),
    ("GB", &["UK", "United Kingdom", "Great Britain"]),
    ("DE", &["DEU", "Germany", "Deutschland"]),
    ("FR", &["FRA", "France"]),
    ("CA", &["CAN", "Canada"]),
    ("AU", &["AUS", "Australia"]),
    ("SE", &["SWE", "Sweden", "Sverige"]),
    (
        "NL",
        &["NLD", "Netherlands", "The Netherlands", "Nederland"],
    ),
];

/// A region field gets the region as written; a list may hold its code or
/// its name, for the countries whose lists name them both ways.
fn region(card: &Card, list: bool) -> (String, Vec<String>) {
    let text = card.region.trim().to_owned();
    if !list || text.is_empty() {
        return (text, Vec::new());
    }
    let other = REGIONS
        .iter()
        .filter(|(country, _)| card.country_code.is_empty() || *country == card.country_code)
        .flat_map(|(_, regions)| regions.iter())
        .find(|(code, name)| code.eq_ignore_ascii_case(&text) || name.eq_ignore_ascii_case(&text))
        .map(|(code, name)| {
            if code.eq_ignore_ascii_case(&text) {
                (*name).to_owned()
            } else {
                (*code).to_owned()
            }
        });
    (text, other.into_iter().collect())
}

/// States, provinces and territories by code and name.
const REGIONS: &[(&str, &[(&str, &str)])] = &[
    (
        "US",
        &[
            ("AL", "Alabama"),
            ("AK", "Alaska"),
            ("AZ", "Arizona"),
            ("AR", "Arkansas"),
            ("CA", "California"),
            ("CO", "Colorado"),
            ("CT", "Connecticut"),
            ("DE", "Delaware"),
            ("DC", "District of Columbia"),
            ("FL", "Florida"),
            ("GA", "Georgia"),
            ("HI", "Hawaii"),
            ("ID", "Idaho"),
            ("IL", "Illinois"),
            ("IN", "Indiana"),
            ("IA", "Iowa"),
            ("KS", "Kansas"),
            ("KY", "Kentucky"),
            ("LA", "Louisiana"),
            ("ME", "Maine"),
            ("MD", "Maryland"),
            ("MA", "Massachusetts"),
            ("MI", "Michigan"),
            ("MN", "Minnesota"),
            ("MS", "Mississippi"),
            ("MO", "Missouri"),
            ("MT", "Montana"),
            ("NE", "Nebraska"),
            ("NV", "Nevada"),
            ("NH", "New Hampshire"),
            ("NJ", "New Jersey"),
            ("NM", "New Mexico"),
            ("NY", "New York"),
            ("NC", "North Carolina"),
            ("ND", "North Dakota"),
            ("OH", "Ohio"),
            ("OK", "Oklahoma"),
            ("OR", "Oregon"),
            ("PA", "Pennsylvania"),
            ("PR", "Puerto Rico"),
            ("RI", "Rhode Island"),
            ("SC", "South Carolina"),
            ("SD", "South Dakota"),
            ("TN", "Tennessee"),
            ("TX", "Texas"),
            ("UT", "Utah"),
            ("VT", "Vermont"),
            ("VA", "Virginia"),
            ("WA", "Washington"),
            ("WV", "West Virginia"),
            ("WI", "Wisconsin"),
            ("WY", "Wyoming"),
        ],
    ),
    (
        "CA",
        &[
            ("AB", "Alberta"),
            ("BC", "British Columbia"),
            ("MB", "Manitoba"),
            ("NB", "New Brunswick"),
            ("NL", "Newfoundland and Labrador"),
            ("NS", "Nova Scotia"),
            ("NT", "Northwest Territories"),
            ("NU", "Nunavut"),
            ("ON", "Ontario"),
            ("PE", "Prince Edward Island"),
            ("QC", "Quebec"),
            ("SK", "Saskatchewan"),
            ("YT", "Yukon"),
        ],
    ),
    (
        "AU",
        &[
            ("ACT", "Australian Capital Territory"),
            ("NSW", "New South Wales"),
            ("NT", "Northern Territory"),
            ("QLD", "Queensland"),
            ("SA", "South Australia"),
            ("TAS", "Tasmania"),
            ("VIC", "Victoria"),
            ("WA", "Western Australia"),
        ],
    ),
];

/// A phone field gets the whole number; one that asks for the country code
/// or the national number gets that part, when the number starts with "+"
/// and a separator ends its code. Parts the number cannot be split into, and
/// the smaller parts (area code, local, extension), get nothing.
fn phone(number: &str, detail: Option<&str>) -> String {
    let number = number.trim();
    let split = || {
        let rest = number.strip_prefix('+')?;
        let end = rest.find(|ch: char| !ch.is_ascii_digit())?;
        let (code, national) = rest.split_at(end);
        let national = national.trim_start_matches([' ', '-', '.']);
        (!code.is_empty() && code.len() <= 3 && !national.is_empty())
            .then(|| (format!("+{code}"), national.to_owned()))
    };
    match detail {
        Some("tel-country-code") => split().map(|(code, _)| code).unwrap_or_default(),
        Some("tel-national") => match split() {
            Some((_, national)) => national,
            None if !number.starts_with('+') => number.to_owned(),
            None => String::new(),
        },
        Some(
            "tel-area-code" | "tel-local" | "tel-local-prefix" | "tel-local-suffix"
            | "tel-extension",
        ) => String::new(),
        _ => number.to_owned(),
    }
}

#[cfg(test)]
mod tests;
