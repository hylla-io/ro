//! The person's Contacts, for the address fill: whether ro may read them,
//! the one request for that, and reading one card when the person picks it.
//!
//! ro asks for access only when the person chooses "Use a contact" in
//! Settings, never on its own and never while filling. It reads a card only
//! at the moment the person picks it to fill a form, or to find the contact
//! they are choosing, and keeps none of its text: the address book holds the
//! card's identifier and a label ([`ro_core::addresses::Source`]). Every
//! call is public Contacts API (`CNContactStore`), Mac only.
#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]

use std::panic::AssertUnwindSafe;
use std::sync::Mutex;

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_foundation::{NSArray, NSError, NSString};
use ro_core::addresses::Card;

#[link(name = "Contacts", kind = "framework")]
unsafe extern "C" {
    static CNContactIdentifierKey: &'static NSString;
    static CNContactGivenNameKey: &'static NSString;
    static CNContactMiddleNameKey: &'static NSString;
    static CNContactFamilyNameKey: &'static NSString;
    static CNContactOrganizationNameKey: &'static NSString;
    static CNContactEmailAddressesKey: &'static NSString;
    static CNContactPhoneNumbersKey: &'static NSString;
    static CNContactPostalAddressesKey: &'static NSString;
    static CNLabelHome: &'static NSString;
}

/// `CNEntityTypeContacts`.
const CONTACTS: isize = 0;
/// A search returns at most this many contacts.
pub const MAX_FOUND: usize = 50;

/// Whether ro may read the person's Contacts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// The person allowed it.
    Allowed,
    /// The person refused it, or the Mac does not allow it.
    Refused,
    /// The person was not asked yet.
    NotAsked,
}

/// One contact the person may choose: its identifier and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub identifier: String,
    pub name: String,
}

fn store_class() -> Option<&'static AnyClass> {
    AnyClass::get(c"CNContactStore")
}

/// Reads the system's answer; asks nothing.
pub fn access() -> Access {
    let Some(class) = store_class() else {
        return Access::Refused;
    };
    // SAFETY: a public class method taking and returning NSInteger.
    let status: isize = unsafe { msg_send![class, authorizationStatusForEntityType: CONTACTS] };
    status_access(status)
}

/// `CNAuthorizationStatus`: 0 not determined, 1 restricted, 2 denied,
/// 3 authorized, 4 limited (a chosen few contacts).
fn status_access(status: isize) -> Access {
    match status {
        0 => Access::NotAsked,
        3 | 4 => Access::Allowed,
        _ => Access::Refused,
    }
}

/// Shows the system's request, once; `done` hears whether the person allowed
/// it, on a queue of the system's. False when no request could be made.
pub fn request(done: impl FnOnce(bool) + Send + 'static) -> bool {
    let Some(store) = store() else {
        return false;
    };
    let done = Mutex::new(Some(done));
    let block = block2::RcBlock::new(move |granted: Bool, _error: *mut NSError| {
        let done = done.lock().ok().and_then(|mut done| done.take());
        if let Some(done) = done {
            done(granted.as_bool());
        }
    });
    objc2::exception::catch(AssertUnwindSafe(|| {
        // SAFETY: a public method on a live store; the system copies the block.
        unsafe {
            let _: () = msg_send![
                &*store,
                requestAccessForEntityType: CONTACTS,
                completionHandler: &*block
            ];
        }
    }))
    .is_ok()
}

fn store() -> Option<Retained<AnyObject>> {
    let class = store_class()?;
    // SAFETY: a public class with a plain initializer.
    unsafe { msg_send![class, new] }
}

fn keys(all: bool) -> Retained<NSArray<NSString>> {
    // SAFETY: the Contacts framework is linked; its key constants live for
    // the whole process.
    unsafe {
        let names: &[&NSString] = &[
            CNContactIdentifierKey,
            CNContactGivenNameKey,
            CNContactFamilyNameKey,
            CNContactOrganizationNameKey,
        ];
        let more: &[&NSString] = &[
            CNContactMiddleNameKey,
            CNContactEmailAddressesKey,
            CNContactPhoneNumbersKey,
            CNContactPostalAddressesKey,
        ];
        if all {
            NSArray::from_slice(&[names, more].concat())
        } else {
            NSArray::from_slice(names)
        }
    }
}

/// The person's own card ("My Card"), when ro may read Contacts and there
/// is one.
pub fn me() -> Option<Card> {
    if access() != Access::Allowed {
        return None;
    }
    let store = store()?;
    let keys = keys(true);
    caught(|| {
        // SAFETY: a public method on a live store; a null error pointer is
        // allowed; every key read below was fetched.
        unsafe {
            let contact: Option<Retained<AnyObject>> = msg_send![
                &*store,
                unifiedMeContactWithKeysToFetch: &*keys,
                error: std::ptr::null_mut::<*mut NSError>()
            ];
            contact.map(|contact| card(&contact))
        }
    })
}

/// The card `identifier` names, when ro may read Contacts and it is still
/// there. A deleted contact gives None.
pub fn contact(identifier: &str) -> Option<Card> {
    if access() != Access::Allowed || identifier.is_empty() {
        return None;
    }
    let store = store()?;
    let keys = keys(true);
    let identifier = NSString::from_str(identifier);
    caught(|| {
        // SAFETY: as in [`me`].
        unsafe {
            let contact: Option<Retained<AnyObject>> = msg_send![
                &*store,
                unifiedContactWithIdentifier: &*identifier,
                keysToFetch: &*keys,
                error: std::ptr::null_mut::<*mut NSError>()
            ];
            contact.map(|contact| card(&contact))
        }
    })
}

/// Whether `identifier` still names a contact ro may read.
pub fn exists(identifier: &str) -> bool {
    contact(identifier).is_some()
}

/// Whether there is a "My Card" ro may read.
pub fn has_me() -> bool {
    me().is_some()
}

/// Contacts whose name matches `query`, by name only, at most
/// [`MAX_FOUND`]. Nothing when ro may not read Contacts.
pub fn find(query: &str) -> Vec<Found> {
    let query = query.trim();
    if access() != Access::Allowed || query.is_empty() || query.chars().count() > 64 {
        return Vec::new();
    }
    let (Some(store), Some(class)) = (store(), AnyClass::get(c"CNContact")) else {
        return Vec::new();
    };
    let keys = keys(false);
    let query = NSString::from_str(query);
    caught(|| {
        // SAFETY: public methods on a live store and class; only the keys
        // fetched are read.
        unsafe {
            let predicate: Option<Retained<AnyObject>> =
                msg_send![class, predicateForContactsMatchingName: &*query];
            let predicate = predicate?;
            let found: Option<Retained<NSArray<AnyObject>>> = msg_send![
                &*store,
                unifiedContactsMatchingPredicate: &*predicate,
                keysToFetch: &*keys,
                error: std::ptr::null_mut::<*mut NSError>()
            ];
            Some(
                found?
                    .to_vec()
                    .iter()
                    .take(MAX_FOUND)
                    .filter_map(|contact| {
                        let identifier = text(msg_send![&**contact, identifier]);
                        let name = display_name(contact);
                        (!identifier.is_empty() && !name.is_empty())
                            .then_some(Found { identifier, name })
                    })
                    .collect(),
            )
        }
    })
    .unwrap_or_default()
}

/// Runs `read`, catching an Objective-C exception, such as reading a key
/// that was not fetched, as nothing.
fn caught<T>(read: impl FnOnce() -> Option<T>) -> Option<T> {
    objc2::exception::catch(AssertUnwindSafe(read))
        .ok()
        .flatten()
}

/// The text of an NSString property, or nothing.
fn text(value: Option<Retained<NSString>>) -> String {
    value.map(|value| value.to_string()).unwrap_or_default()
}

/// "Given Family", or the organization for a contact with no name.
///
/// # Safety
/// `contact` is a CNContact with its name keys fetched.
unsafe fn display_name(contact: &AnyObject) -> String {
    // SAFETY: the caller's promise; each getter returns an NSString.
    let (given, family, organization) = unsafe {
        (
            text(msg_send![contact, givenName]),
            text(msg_send![contact, familyName]),
            text(msg_send![contact, organizationName]),
        )
    };
    let name = [given.trim(), family.trim()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if name.is_empty() {
        organization.trim().to_owned()
    } else {
        name
    }
}

/// The value of the first labelled value in `list`, preferring one
/// labelled home.
///
/// # Safety
/// `list` holds CNLabeledValue objects.
unsafe fn first_value(list: Option<Retained<NSArray<AnyObject>>>) -> Option<Retained<AnyObject>> {
    let list = list?.to_vec();
    // SAFETY: the caller's promise; CNLabeledValue answers label and value,
    // and the Contacts framework is linked.
    unsafe {
        let home = list.iter().find(|labelled| {
            let label: Option<Retained<NSString>> = msg_send![&***labelled, label];
            label.is_some_and(|label| label.isEqualToString(CNLabelHome))
        });
        let chosen = home.or(list.first())?;
        msg_send![&**chosen, value]
    }
}

/// What a fetched contact holds for filling a form.
///
/// # Safety
/// `contact` is a CNContact with every key of `keys(true)` fetched.
unsafe fn card(contact: &AnyObject) -> Card {
    // SAFETY: the caller's promise; CNPhoneNumber answers stringValue and
    // CNPostalAddress its parts, each an NSString.
    unsafe {
        let mut card = Card {
            given: text(msg_send![contact, givenName]),
            additional: text(msg_send![contact, middleName]),
            family: text(msg_send![contact, familyName]),
            ..Card::default()
        };
        if let Some(email) = first_value(msg_send![contact, emailAddresses]) {
            card.email = email
                .downcast_ref::<NSString>()
                .map(|email| email.to_string())
                .unwrap_or_default();
        }
        if let Some(phone) = first_value(msg_send![contact, phoneNumbers]) {
            card.phone = text(msg_send![&*phone, stringValue]);
        }
        if let Some(address) = first_value(msg_send![contact, postalAddresses]) {
            card.street = text(msg_send![&*address, street]);
            card.city = text(msg_send![&*address, city]);
            card.region = text(msg_send![&*address, state]);
            card.postal_code = text(msg_send![&*address, postalCode]);
            card.country = text(msg_send![&*address, country]);
            card.country_code = text(msg_send![&*address, ISOCountryCode]).to_ascii_uppercase();
        }
        bounded(card)
    }
}

/// A card cut to what the address book admits: each part at most
/// [`ro_core::addresses::MAX_TEXT`] characters, the street at most three
/// lines, and a country code only when it is two letters.
fn bounded(mut card: Card) -> Card {
    let cut = |text: &mut String| {
        let kept: String = text
            .chars()
            .filter(|ch| !ch.is_control() || *ch == '\n')
            .take(ro_core::addresses::MAX_TEXT)
            .collect();
        *text = kept;
    };
    for part in [
        &mut card.given,
        &mut card.additional,
        &mut card.family,
        &mut card.street,
        &mut card.city,
        &mut card.region,
        &mut card.postal_code,
        &mut card.country,
        &mut card.country_code,
        &mut card.email,
        &mut card.phone,
    ] {
        cut(part);
    }
    card.street = card.street.lines().take(3).collect::<Vec<_>>().join("\n");
    if !(card.country_code.len() == 2 && card.country_code.bytes().all(|b| b.is_ascii_uppercase()))
    {
        card.country_code.clear();
    }
    card
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_s_answer_reads_as_allowed_refused_or_not_asked() {
        for (status, want) in [
            (0, Access::NotAsked),
            (1, Access::Refused),
            (2, Access::Refused),
            (3, Access::Allowed),
            (4, Access::Allowed),
            (9, Access::Refused),
            (-1, Access::Refused),
        ] {
            assert_eq!(status_access(status), want, "{status}");
        }
    }

    #[test]
    fn a_card_from_contacts_is_cut_to_what_the_book_admits() {
        let long = "x".repeat(ro_core::addresses::MAX_TEXT + 10);
        let card = bounded(Card {
            given: long.clone(),
            street: "1\n2\n3\n4".into(),
            city: "Lund\u{7}".into(),
            country_code: "usa".into(),
            ..Card::default()
        });
        assert_eq!(card.given.chars().count(), ro_core::addresses::MAX_TEXT);
        assert_eq!(card.street, "1\n2\n3");
        assert_eq!(card.city, "Lund");
        assert!(card.country_code.is_empty());
        let kept = bounded(Card {
            country_code: "SE".into(),
            ..Card::default()
        });
        assert_eq!(kept.country_code, "SE");
    }

    #[test]
    fn nothing_here_asks_for_access_but_request() {
        let source = include_str!("contacts.rs");
        let body = source.split("#[cfg(test)]").next().unwrap();
        assert_eq!(body.matches("requestAccessForEntityType").count(), 1);
        let asks = body.split("pub fn request(").nth(1).unwrap();
        let before = body.split("pub fn request(").next().unwrap();
        assert!(!before.contains("requestAccess"));
        assert!(asks.contains("requestAccessForEntityType"));
        // Reading never asks: each read checks the answer first.
        for read in ["pub fn me(", "pub fn contact(", "pub fn find("] {
            let rest = body.split(read).nth(1).unwrap();
            let head = rest.split("\n}\n").next().unwrap();
            assert!(head.contains("access() != Access::Allowed"), "{read}");
            assert!(!head.contains("requestAccess"), "{read}");
        }
    }
}
