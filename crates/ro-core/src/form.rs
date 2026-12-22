//! What each field of a web form is for, and which field comes next after
//! the person fills one.
//!
//! The input is a description of the form that a page-side reporter builds
//! in an isolated script world: each field's tag, type, name, id,
//! autocomplete tokens, label, placeholder, whether a person can see it and
//! change it, its form and the origin of its frame, in document order. It
//! never holds what a field contains. Plain data: no engine, no app shell, no
//! platform, so the Mac's next-field helper, the phone and the address fill
//! can all read it.
//!
//! How a field is read, in order:
//! 1. A search box is never anything else: `type=search` or a field inside a
//!    search landmark (Bitwarden's `ExcludedAutofillLoginTypes`,
//!    apps/browser/src/autofill/services/autofill-constants.ts).
//! 2. The HTML autocomplete attribute, by the WHATWG field names
//!    (html.spec.whatwg.org, "Autofilling form controls: the autocomplete
//!    attribute"); `on`, `off` and unknown names fall through. Then a
//!    field named for search is nothing (Bitwarden's `SearchFieldNames`).
//! 3. Conservative word lists over name, id, label and placeholder, after
//!    Firefox's `HeuristicsRegExp.sys.mjs` (which carries Chromium's
//!    `autofill_regex_constants.cc` and Bitwarden's lists) and Bitwarden's
//!    `UsernameFieldNames` and `TotpFieldNames`. A word must stand alone
//!    where a short one could hide inside another ("ort" in "port").
//! 4. The form as a whole. Password fields with no token are read by how
//!    many a form has, as Firefox's `LoginManagerChild._getFormFields` does
//!    without reading values: one is the current password, two are a new
//!    password and its confirmation, three are the old one and two new ones.
//!    The user name is the closest earlier text field a person can see
//!    before the first password field, as WebKit's
//!    `AutofillElements::computeAutofillElements` and Firefox both pick it.

use serde::Deserialize;

/// A description with more fields than this is not read.
pub const MAX_FIELDS: usize = 400;
/// Each text in a field's description is cut to this many characters.
pub const MAX_TEXT: usize = 256;

/// One field as the reporter describes it. Never its value.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Field {
    /// `input`, `select` or `textarea`.
    pub tag: String,
    /// An input's `type` attribute as the element reports it, lower case.
    #[serde(rename = "type")]
    pub input_type: String,
    /// The `name` attribute.
    pub name: String,
    /// The `id` attribute.
    pub id: String,
    /// The `autocomplete` attribute, as written.
    pub autocomplete: String,
    /// The text of the field's label, or its accessible name.
    pub label: String,
    /// The `placeholder` attribute.
    pub placeholder: String,
    /// A person can see it: rendered, not transparent, not off the page,
    /// not hidden from assistive technology, big enough to use.
    pub visible: bool,
    /// Neither disabled nor read-only.
    pub editable: bool,
    /// Inside a search landmark (`<search>` or `role=search`).
    pub in_search: bool,
    /// Which `<form>` it belongs to, numbered by the reporter; none for a
    /// field outside any form.
    pub form: Option<u32>,
    /// The origin of the document the field is in.
    pub frame_origin: String,
}

/// A page's form fields in document order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Form {
    /// The origin of the top document.
    pub origin: String,
    /// The field that has focus, as an index into `fields`.
    pub focused: Option<usize>,
    /// Every field, in document order.
    pub fields: Vec<Field>,
}

impl Form {
    /// Reads a reporter's description. None when it is not one, or holds
    /// more than [`MAX_FIELDS`] fields or a focus outside them.
    pub fn from_json(json: &str) -> Option<Self> {
        let mut form: Self = serde_json::from_str(json).ok()?;
        if form.fields.len() > MAX_FIELDS || form.focused.is_some_and(|at| at >= form.fields.len())
        {
            return None;
        }
        cut(&mut form.origin);
        for field in &mut form.fields {
            for text in [
                &mut field.tag,
                &mut field.input_type,
                &mut field.name,
                &mut field.id,
                &mut field.autocomplete,
                &mut field.label,
                &mut field.placeholder,
                &mut field.frame_origin,
            ] {
                cut(text);
            }
        }
        Some(form)
    }
}

fn cut(text: &mut String) {
    if let Some((at, _)) = text.char_indices().nth(MAX_TEXT) {
        text.truncate(at);
    }
}

/// What a field is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldKind {
    /// The account name of a sign-in, often an email address.
    Username,
    /// The password a person signs in with.
    CurrentPassword,
    /// A password being chosen, or its confirmation.
    NewPassword,
    /// A one-time code, say from a text message or an authenticator.
    OneTimeCode,
    /// A payment card's number.
    CardNumber,
    /// The name on a payment card.
    CardName,
    /// A payment card's expiry date, month or year.
    CardExpiry,
    /// A payment card's security code.
    CardCode,
    /// A person's given name.
    GivenName,
    /// A person's middle name.
    AdditionalName,
    /// A person's family name.
    FamilyName,
    /// A person's whole name.
    FullName,
    /// A street address or one of its lines.
    Street,
    /// A city or town.
    City,
    /// A state, province or region.
    Region,
    /// A postal code.
    PostalCode,
    /// A country.
    Country,
    /// An email address that is not a sign-in name.
    Email,
    /// A telephone number.
    Phone,
    /// Anything else, or not sure.
    Unknown,
}

/// Fields that are filled from one source in one go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    SignIn,
    NewSignIn,
    Code,
    Card,
    Contact,
}

impl FieldKind {
    fn family(self) -> Option<Family> {
        use FieldKind::*;
        Some(match self {
            Username | CurrentPassword => Family::SignIn,
            NewPassword => Family::NewSignIn,
            OneTimeCode => Family::Code,
            CardNumber | CardName | CardExpiry | CardCode => Family::Card,
            GivenName | AdditionalName | FamilyName | FullName | Street | City | Region
            | PostalCode | Country | Email | Phone => Family::Contact,
            Unknown => return None,
        })
    }

    fn is_password(self) -> bool {
        matches!(self, Self::CurrentPassword | Self::NewPassword)
    }

    /// A name, address, email or phone field: what an address fills.
    pub fn is_contact(self) -> bool {
        self.family() == Some(Family::Contact)
    }
}

/// Classifies every field of `form`; the result lines up with
/// `form.fields`.
pub fn classify(form: &Form) -> Vec<FieldKind> {
    let mut reads: Vec<Read> = form.fields.iter().map(read).collect();
    for group in groups(form) {
        settle_passwords(form, &group, &mut reads);
        settle_security_codes(&group, &mut reads);
        pair_username(form, &group, &mut reads);
    }
    reads.into_iter().map(|read| read.kind()).collect()
}

/// The field to move to after the person filled field `filled`, which they
/// can see and change, in the top document: the first
/// later field of the same form and frame, in the top document, that a
/// person can see and change, and that the same kind of source fills. A
/// user name leads only to the current password; a password leads nowhere
/// but to its confirmation. None when there is no such field.
pub fn next_field(form: &Form, kinds: &[FieldKind], filled: usize) -> Option<usize> {
    let here = form.fields.get(filled)?;
    let kind = *kinds.get(filled)?;
    let family = kind.family()?;
    if here.frame_origin != form.origin || !usable(here) {
        return None;
    }
    let follows = |next: FieldKind| match kind {
        FieldKind::Username => next == FieldKind::CurrentPassword,
        FieldKind::CurrentPassword => false,
        _ => next.family() == Some(family),
    };
    (filled + 1..form.fields.len().min(kinds.len())).find(|&at| {
        let field = &form.fields[at];
        same_group(here, field) && usable(field) && follows(kinds[at])
    })
}

/// A field a person can see and type into, of a type a fill can reach.
pub(crate) fn usable(field: &Field) -> bool {
    field.visible && field.editable && fillable(field)
}

fn fillable(field: &Field) -> bool {
    match field.tag.as_str() {
        "select" | "textarea" => true,
        "input" => matches!(
            field.input_type.as_str(),
            "" | "text" | "email" | "tel" | "password" | "number" | "month"
        ),
        _ => false,
    }
}

/// A text field a user name can be typed into.
fn text_like(field: &Field) -> bool {
    field.tag == "input" && matches!(field.input_type.as_str(), "" | "text" | "email" | "tel")
}

pub(crate) fn same_group(a: &Field, b: &Field) -> bool {
    a.frame_origin == b.frame_origin && a.form == b.form
}

/// The fields of each form, by index, each list in document order.
fn groups(form: &Form) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (at, field) in form.fields.iter().enumerate() {
        match groups
            .iter_mut()
            .find(|group| same_group(&form.fields[group[0]], field))
        {
            Some(group) => group.push(at),
            None => groups.push(vec![at]),
        }
    }
    groups
}

/// How sure a reading is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Read {
    /// Never anything to fill: a search box or a control a fill cannot reach.
    Never,
    /// Named by the autocomplete attribute.
    Token(FieldKind),
    /// Guessed from the field's words or type.
    Guess(FieldKind),
    /// A password field that said nothing about which password.
    Password,
    /// "Security code": a card's on a card form, else a one-time code.
    SecurityCode,
}

impl Read {
    fn kind(self) -> FieldKind {
        match self {
            Self::Token(kind) | Self::Guess(kind) => kind,
            Self::Password => FieldKind::CurrentPassword,
            Self::SecurityCode => FieldKind::OneTimeCode,
            Self::Never => FieldKind::Unknown,
        }
    }
}

fn read(field: &Field) -> Read {
    if !fillable(field) || field.in_search || field.input_type == "search" {
        return Read::Never;
    }
    if let Some(kind) = by_token(&field.autocomplete) {
        return Read::Token(kind);
    }
    let words = Words::of(field);
    if named_for_search(field, &words) {
        return Read::Never;
    }
    if field.input_type == "password" {
        return password_by_words(&words);
    }
    by_words(field, &words)
}

/// The kind the WHATWG autocomplete field name gives, if any. The field name
/// is the last token, after an optional `section-*`, `shipping` or
/// `billing`, and a contact type for phone and email; `webauthn` may follow.
fn by_token(autocomplete: &str) -> Option<FieldKind> {
    use FieldKind::*;
    let lower = autocomplete.to_ascii_lowercase();
    let mut tokens: Vec<&str> = lower.split_ascii_whitespace().collect();
    if tokens.last() == Some(&"webauthn") {
        tokens.pop();
    }
    Some(match *tokens.last()? {
        "username" => Username,
        "current-password" => CurrentPassword,
        "new-password" => NewPassword,
        "one-time-code" => OneTimeCode,
        "cc-number" => CardNumber,
        "cc-name" | "cc-given-name" | "cc-additional-name" | "cc-family-name" => CardName,
        "cc-exp" | "cc-exp-month" | "cc-exp-year" => CardExpiry,
        "cc-csc" => CardCode,
        "name" => FullName,
        "given-name" => GivenName,
        "additional-name" => AdditionalName,
        "family-name" => FamilyName,
        "street-address" | "address-line1" | "address-line2" | "address-line3" => Street,
        "address-level2" => City,
        "address-level1" => Region,
        "postal-code" => PostalCode,
        "country" | "country-name" => Country,
        "email" => Email,
        token if token == "tel" || token.starts_with("tel-") => Phone,
        _ => return None,
    })
}

/// A field's name, id, label and placeholder as lower-case words, split at
/// anything that is not a letter or digit and where a lower-case letter
/// meets a capital ("userName").
struct Words {
    words: Vec<String>,
    /// All words run together, so "user name", "user_name" and "username"
    /// read the same.
    joined: String,
}

impl Words {
    fn of(field: &Field) -> Self {
        let mut words = Vec::new();
        for text in [&field.name, &field.id, &field.label, &field.placeholder] {
            let mut word = String::new();
            let mut last_lower = false;
            for ch in text.chars() {
                if !ch.is_alphanumeric() {
                    take(&mut word, &mut words);
                    last_lower = false;
                    continue;
                }
                if ch.is_uppercase() && last_lower {
                    take(&mut word, &mut words);
                }
                last_lower = ch.is_lowercase();
                word.extend(ch.to_lowercase());
            }
            take(&mut word, &mut words);
        }
        let joined = words.concat();
        Self { words, joined }
    }

    /// Any of `parts` appears anywhere in the run-together words.
    fn has(&self, parts: &[&str]) -> bool {
        parts.iter().any(|part| self.joined.contains(part))
    }

    /// Any of `words` is one whole word.
    fn word(&self, words: &[&str]) -> bool {
        self.words.iter().any(|word| words.contains(&word.as_str()))
    }
}

fn take(word: &mut String, words: &mut Vec<String>) {
    if !word.is_empty() {
        words.push(std::mem::take(word));
    }
}

/// A field its words name for search. A search landmark or `type=search`
/// is read before any token; this, after one.
fn named_for_search(field: &Field, words: &Words) -> bool {
    // Bitwarden's SearchFieldNames, and "q", the name most search boxes use.
    words.word(&[
        "search",
        "query",
        "find",
        "go",
        "suche",
        "recherche",
        "buscar",
    ]) || [&field.name, &field.id]
        .iter()
        .any(|text| text.eq_ignore_ascii_case("q"))
}

const ONE_TIME: &[&str] = &[
    "onetimecode",
    "onetimepassword",
    "otp",
    "totp",
    "2fa",
    "twofa",
    "twofactor",
    "secondfactor",
    "mfa",
    "verificationcode",
    "authcode",
    "authenticationcode",
    "smscode",
    "approvalscode",
];
const CARD_CODE: &[&str] = &["cvc", "cvv", "csc", "cvn", "cardcode", "cardverification"];
const NEW_PASSWORD: &[&str] = &[
    "newpassword",
    "confirm",
    "repeat",
    "retype",
    "reenter",
    "again",
    "create",
    "choose",
    "neues",
    "nouveau",
    "nueva",
];
const OLD_PASSWORD: &[&str] = &["current", "old", "existing", "alt", "ancien", "actual"];

fn password_by_words(words: &Words) -> Read {
    if words.has(CARD_CODE) {
        Read::Guess(FieldKind::CardCode)
    } else if words.has(ONE_TIME) {
        Read::Guess(FieldKind::OneTimeCode)
    } else if words.has(NEW_PASSWORD) {
        Read::Guess(FieldKind::NewPassword)
    } else if words.word(OLD_PASSWORD) || words.has(&["currentpassword", "oldpassword"]) {
        Read::Guess(FieldKind::CurrentPassword)
    } else {
        Read::Password
    }
}

fn by_words(field: &Field, words: &Words) -> Read {
    use FieldKind::*;
    let guess = Read::Guess;
    if words.has(ONE_TIME) {
        return guess(OneTimeCode);
    }
    if words.has(&[
        "cardnumber",
        "ccnumber",
        "ccnum",
        "cardno",
        "cardnum",
        "creditcard",
        "kartennummer",
        "numerodecarte",
        "numerodetarjeta",
    ]) {
        return guess(CardNumber);
    }
    if words.has(&[
        "nameoncard",
        "cardholder",
        "cardname",
        "ccname",
        "cardowner",
        "karteninhaber",
        "titulairedelacarte",
    ]) {
        return guess(CardName);
    }
    if words.has(&[
        "expiry",
        "expiration",
        "expdate",
        "ccexp",
        "expmonth",
        "expyear",
        "validthru",
        "gultig",
        "gueltig",
        "mmyy",
        "mmjj",
    ]) || words.word(&["exp"])
    {
        return guess(CardExpiry);
    }
    if words.has(CARD_CODE) {
        return guess(CardCode);
    }
    if words.has(&["securitycode"]) {
        return Read::SecurityCode;
    }
    if words.has(&[
        "username",
        "userid",
        "loginid",
        "loginname",
        "benutzername",
        "benutzerid",
        "accountname",
        "accountid",
        "customerid",
        "nomdutilisateur",
        "identifiant",
        "usuario",
    ]) || words.word(&["user", "login", "signin"])
    {
        return guess(Username);
    }
    if field.input_type == "email"
        || words.has(&["email", "courriel", "correoelectronico"])
        || words.word(&["mail"])
    {
        return guess(Email);
    }
    if field.input_type == "tel"
        || (words.has(&["phone", "mobile", "telephone", "telefon", "cellphone"])
            && !words.has(&["phonetic"]))
        || words.word(&["tel", "handy"])
    {
        return guess(Phone);
    }
    if words.has(&["firstname", "givenname", "forename", "vorname", "prenom"])
        || words.word(&["fname", "first"])
    {
        return guess(GivenName);
    }
    if words.has(&["middlename", "additionalname"]) || words.word(&["mname", "middle"]) {
        return guess(AdditionalName);
    }
    if words.has(&["lastname", "surname", "familyname", "nachname", "apellido"])
        || words.word(&["lname", "last"])
    {
        return guess(FamilyName);
    }
    if full_name(words) {
        return guess(FullName);
    }
    if words.has(&["postal", "postcode", "zip", "postleitzahl", "codepostal"])
        || words.word(&["plz", "cp"])
    {
        return guess(PostalCode);
    }
    if words.has(&[
        "city", "town", "suburb", "locality", "stadt", "ville", "ciudad",
    ]) || words.word(&["ort"])
    {
        return guess(City);
    }
    if words.has(&["province", "county", "bundesland"]) || words.word(&["state", "region"]) {
        return guess(Region);
    }
    if words.has(&["country", "countries", "pais", "país"]) || words.word(&["land", "pays"]) {
        return guess(Country);
    }
    // After the parts of an address, so "addressCity" is a city.
    if words.has(&[
        "street",
        "addressline",
        "address1",
        "address2",
        "addr1",
        "addr2",
        "strasse",
        "straße",
        "direccion",
    ]) || (words.word(&["address", "adresse", "rue", "calle"])
        && !words.word(&["ip", "web", "url", "wallet", "mac"]))
    {
        return guess(Street);
    }
    guess(Unknown)
}

/// A person's whole name, and not some other thing's name.
fn full_name(words: &Words) -> bool {
    let whole = [
        "name",
        "fullname",
        "yourname",
        "customername",
        "billingname",
        "shippingname",
    ];
    let other = [
        "company",
        "organization",
        "organisation",
        "business",
        "file",
        "nick",
        "display",
        "screen",
        "pet",
        "domain",
        "project",
        "group",
        "team",
        "room",
        "event",
        "product",
        "street",
        "city",
        "country",
    ];
    words
        .words
        .iter()
        .any(|word| whole.contains(&word.as_str()))
        && !words
            .words
            .iter()
            .any(|word| other.contains(&word.as_str()))
}

/// Password fields that said nothing about which password are read by how
/// many there are, counting only those a person can see.
fn settle_passwords(form: &Form, group: &[usize], reads: &mut [Read]) {
    let said = |kind: FieldKind| {
        group.iter().any(|&at| {
            matches!(reads[at], Read::Token(k) | Read::Guess(k) if k == kind)
                && form.fields[at].input_type == "password"
                && usable(&form.fields[at])
        })
    };
    let said_new = said(FieldKind::NewPassword);
    let said_current = said(FieldKind::CurrentPassword);
    let open: Vec<usize> = group
        .iter()
        .copied()
        .filter(|&at| reads[at] == Read::Password && usable(&form.fields[at]))
        .collect();
    let kinds: Vec<FieldKind> = match (said_new || said_current, open.len()) {
        (_, 0) => return,
        (true, count) => vec![FieldKind::NewPassword; count],
        (false, 1) => vec![FieldKind::CurrentPassword],
        (false, 2) => vec![FieldKind::NewPassword; 2],
        (false, 3) => vec![
            FieldKind::CurrentPassword,
            FieldKind::NewPassword,
            FieldKind::NewPassword,
        ],
        (false, _) => vec![FieldKind::Unknown; open.len()],
    };
    for (at, kind) in open.into_iter().zip(kinds) {
        reads[at] = Read::Guess(kind);
    }
}

fn settle_security_codes(group: &[usize], reads: &mut [Read]) {
    let card = group
        .iter()
        .any(|&at| reads[at].kind() == FieldKind::CardNumber);
    for &at in group {
        if reads[at] == Read::SecurityCode {
            reads[at] = Read::Guess(if card {
                FieldKind::CardCode
            } else {
                FieldKind::OneTimeCode
            });
        }
    }
}

/// The closest earlier text field a person can use before the first
/// password field they can use is its user name, unless it says it is
/// something else.
fn pair_username(form: &Form, group: &[usize], reads: &mut [Read]) {
    let Some(first) = group.iter().position(|&at| {
        reads[at].kind().is_password()
            && form.fields[at].input_type == "password"
            && usable(&form.fields[at])
    }) else {
        return;
    };
    let before = group[..first].iter().rev().copied().find(|&at| {
        usable(&form.fields[at]) && text_like(&form.fields[at]) && reads[at] != Read::Never
    });
    let Some(at) = before else {
        return;
    };
    let may_be_name = match reads[at] {
        Read::Token(kind) => matches!(
            kind,
            FieldKind::Username | FieldKind::Email | FieldKind::Phone
        ),
        Read::Guess(kind) => matches!(
            kind,
            FieldKind::Username | FieldKind::Email | FieldKind::Phone | FieldKind::Unknown
        ),
        _ => false,
    };
    if may_be_name {
        reads[at] = Read::Guess(FieldKind::Username);
    }
}

#[cfg(test)]
mod tests;
