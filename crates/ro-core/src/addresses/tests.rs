use super::*;
use crate::form::{classify, Field};

const SITE: &str = "https://shop.example";

/// A visible, editable field of form 0 in the top document.
fn field(tag: &str, input_type: &str, name: &str, autocomplete: &str, label: &str) -> Field {
    Field {
        tag: tag.to_owned(),
        input_type: input_type.to_owned(),
        name: name.to_owned(),
        autocomplete: autocomplete.to_owned(),
        label: label.to_owned(),
        visible: true,
        editable: true,
        form: Some(0),
        frame_origin: SITE.to_owned(),
        ..Field::default()
    }
}

fn input(name: &str, autocomplete: &str, label: &str) -> Field {
    field("input", "text", name, autocomplete, label)
}

fn select(name: &str, autocomplete: &str, label: &str) -> Field {
    field("select", "", name, autocomplete, label)
}

fn form(focused: usize, fields: Vec<Field>) -> Form {
    Form {
        origin: SITE.to_owned(),
        focused: Some(focused),
        fields,
    }
}

fn home() -> Card {
    Card {
        given: "Ada".into(),
        family: "Lovelace".into(),
        street: "12 Analytical Way\nFlat 3".into(),
        city: "Portland".into(),
        region: "OR".into(),
        postal_code: "97201".into(),
        country: "United States".into(),
        country_code: "US".into(),
        email: "ada@example.com".into(),
        phone: "+1 503 555 0100".into(),
        ..Card::default()
    }
}

/// (field index, text) for each fill of `form` with `card`.
fn filled(form: &Form, card: &Card) -> Vec<(usize, String)> {
    plan(form, &classify(form), card)
        .into_iter()
        .map(|fill| (fill.field, fill.text))
        .collect()
}

fn pairs(list: &[(usize, &str)]) -> Vec<(usize, String)> {
    list.iter()
        .map(|(at, text)| (*at, (*text).to_owned()))
        .collect()
}

#[test]
fn a_checkout_with_autocomplete_tokens_fills_every_part() {
    let page = form(
        0,
        vec![
            input("first", "shipping given-name", "First name"),
            input("last", "shipping family-name", "Last name"),
            input("line1", "shipping address-line1", "Address"),
            input("line2", "shipping address-line2", "Apartment, suite"),
            input("city", "shipping address-level2", "City"),
            select("state", "shipping address-level1", "State"),
            input("zip", "shipping postal-code", "ZIP code"),
            select("country", "shipping country", "Country"),
            field("input", "tel", "phone", "shipping tel", "Phone"),
            field("input", "email", "email", "email", "Email"),
        ],
    );
    assert_eq!(
        filled(&page, &home()),
        pairs(&[
            (0, "Ada"),
            (1, "Lovelace"),
            (2, "12 Analytical Way"),
            (3, "Flat 3"),
            (4, "Portland"),
            (5, "OR"),
            (6, "97201"),
            (7, "US"),
            (8, "+1 503 555 0100"),
            (9, "ada@example.com"),
        ])
    );
}

#[test]
fn lists_get_the_other_spellings_of_a_region_and_a_country() {
    let page = form(
        0,
        vec![
            select("state", "address-level1", "State"),
            select("country", "country-name", "Country"),
        ],
    );
    let fills = plan(&page, &classify(&page), &home());
    assert_eq!(fills[0].text, "OR");
    assert_eq!(fills[0].choices, ["Oregon"]);
    assert_eq!(fills[1].text, "United States");
    assert_eq!(
        fills[1].choices,
        ["US", "USA", "United States of America", "U.S.A."]
    );
    // A region written out gets its code as the other spelling.
    let mut card = home();
    card.region = "oregon".into();
    assert_eq!(plan(&page, &classify(&page), &card)[0].choices, ["OR"]);
    // A text field gets only the text.
    let text = form(0, vec![input("state", "address-level1", "State")]);
    assert!(plan(&text, &classify(&text), &home())[0].choices.is_empty());
}

#[test]
fn real_world_forms_without_tokens_fill_by_their_words() {
    // (what the form looks like, focused field, card, expected fills)
    let amazon = vec![
        input("address-ui-widgets-enterAddressFullName", "", "Full name"),
        field(
            "input",
            "tel",
            "address-ui-widgets-enterAddressPhoneNumber",
            "",
            "Phone number",
        ),
        input("address-ui-widgets-enterAddressLine1", "", "Street address"),
        input(
            "address-ui-widgets-enterAddressLine2",
            "",
            "Apt, suite, unit",
        ),
        input("address-ui-widgets-enterAddressCity", "", "City"),
        input("address-ui-widgets-enterAddressStateOrRegion", "", "State"),
        input("address-ui-widgets-enterAddressPostalCode", "", "ZIP Code"),
    ];
    let german = vec![
        input("vorname", "", "Vorname"),
        input("nachname", "", "Nachname"),
        input("strasse", "", "Straße und Hausnummer"),
        input("plz", "", "PLZ"),
        input("ort", "", "Ort"),
        input("land", "", "Land"),
    ];
    let berlin = Card {
        given: "Greta".into(),
        family: "Garbo".into(),
        street: "Unter den Linden 1".into(),
        city: "Berlin".into(),
        postal_code: "10117".into(),
        country: "Deutschland".into(),
        country_code: "DE".into(),
        ..Card::default()
    };
    let one_box = vec![
        input("name", "", "Name"),
        field("textarea", "", "address", "street-address", "Address"),
        field("input", "email", "mail", "", "E-mail"),
    ];
    type Case<'a> = (Vec<Field>, usize, Card, Vec<(usize, &'a str)>);
    let cases: Vec<Case> = vec![
        (
            amazon,
            0,
            home(),
            vec![
                (0, "Ada Lovelace"),
                (1, "+1 503 555 0100"),
                (2, "12 Analytical Way"),
                (3, "Flat 3"),
                (4, "Portland"),
                (5, "OR"),
                (6, "97201"),
            ],
        ),
        (
            german,
            4,
            berlin,
            vec![
                (0, "Greta"),
                (1, "Garbo"),
                (2, "Unter den Linden 1"),
                (3, "10117"),
                (4, "Berlin"),
                (5, "Deutschland"),
            ],
        ),
        (
            one_box,
            1,
            home(),
            vec![
                (0, "Ada Lovelace"),
                (1, "12 Analytical Way\nFlat 3"),
                (2, "ada@example.com"),
            ],
        ),
    ];
    for (at, (fields, focused, card, want)) in cases.into_iter().enumerate() {
        assert_eq!(
            filled(&form(focused, fields), &card),
            pairs(&want),
            "case {at}"
        );
    }
}

#[test]
fn street_lines_go_by_token_words_or_order() {
    let card = Card {
        street: "1 Main St\nSuite 200\nBuilding B".into(),
        ..Card::default()
    };
    // (street fields, expected lines)
    let cases: Vec<(Vec<Field>, Vec<&str>)> = vec![
        // One plain field gets every line.
        (
            vec![input("address", "", "Address")],
            vec!["1 Main St, Suite 200, Building B"],
        ),
        // Two plain fields: line one, then the rest.
        (
            vec![
                input("street_a", "", "Street"),
                input("street_b", "", "Street"),
            ],
            vec!["1 Main St", "Suite 200, Building B"],
        ),
        // A token for line two, and a field with no word for a line.
        (
            vec![
                input("street", "", "Street"),
                input("extra", "address-line2", ""),
            ],
            vec!["1 Main St", "Suite 200"],
        ),
        // Three tokens.
        (
            vec![
                input("a", "address-line1", ""),
                input("b", "address-line2", ""),
                input("c", "address-line3", ""),
            ],
            vec!["1 Main St", "Suite 200", "Building B"],
        ),
        // A one-line token field gets the lines joined.
        (
            vec![input("a", "street-address", "")],
            vec!["1 Main St, Suite 200, Building B"],
        ),
    ];
    for (at, (fields, want)) in cases.into_iter().enumerate() {
        let got: Vec<String> = filled(&form(0, fields), &card)
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(got, want, "case {at}");
    }
}

#[test]
fn hidden_read_only_other_frame_and_other_form_fields_are_never_filled() {
    let mut honeypot = input("address", "street-address", "Address");
    honeypot.visible = false;
    let mut hidden_email = field("input", "email", "email", "email", "Email");
    hidden_email.visible = false;
    let mut locked = input("city", "address-level2", "City");
    locked.editable = false;
    let mut framed = input("zip", "postal-code", "ZIP");
    framed.frame_origin = "https://ads.example".into();
    let mut other_form = input("phone", "tel", "Phone");
    other_form.form = Some(1);
    let mut no_form = field("input", "email", "newsletter", "email", "Newsletter");
    no_form.form = None;
    let hidden_input = field("input", "hidden", "country", "country", "");
    let page = form(
        0,
        vec![
            input("name", "name", "Name"),
            honeypot,
            hidden_email,
            locked,
            framed,
            other_form,
            no_form,
            hidden_input,
        ],
    );
    assert_eq!(filled(&page, &home()), pairs(&[(0, "Ada Lovelace")]));
}

#[test]
fn passwords_cards_sign_ins_and_unknown_fields_are_never_filled() {
    let page = form(
        0,
        vec![
            input("name", "name", "Name"),
            input("cc", "cc-number", "Card number"),
            input("ccname", "cc-name", "Name on card"),
            input("code", "one-time-code", "Code"),
            input("company", "organization", "Company"),
            input("notes", "", "Delivery notes"),
            field("input", "password", "password", "new-password", "Password"),
        ],
    );
    assert_eq!(filled(&page, &home()), pairs(&[(0, "Ada Lovelace")]));
    // A sign-in form's email field is its user name, not an address.
    let sign_in = form(
        0,
        vec![
            field("input", "email", "email", "", "Email"),
            field("input", "password", "password", "", "Password"),
        ],
    );
    assert!(filled(&sign_in, &home()).is_empty());
}

#[test]
fn nothing_is_filled_from_a_field_that_is_not_an_address_field() {
    let mut hidden_focus = input("name", "name", "Name");
    hidden_focus.visible = false;
    let mut framed_focus = input("name", "name", "Name");
    framed_focus.frame_origin = "https://ads.example".into();
    for (at, focused) in [
        input("q", "", "Search"),
        input("notes", "", "Delivery notes"),
        input("cc", "cc-number", "Card number"),
        hidden_focus,
        framed_focus,
    ]
    .into_iter()
    .enumerate()
    {
        let page = form(0, vec![focused, input("city", "address-level2", "City")]);
        assert!(filled(&page, &home()).is_empty(), "case {at}");
        assert!(!can_fill(&page, &classify(&page)), "case {at}");
    }
    let unfocused = Form {
        focused: None,
        ..form(0, vec![input("city", "address-level2", "City")])
    };
    assert!(filled(&unfocused, &home()).is_empty());
}

#[test]
fn empty_parts_fill_nothing() {
    let page = form(
        0,
        vec![
            input("name", "name", "Name"),
            input("city", "address-level2", "City"),
            field("input", "tel", "phone", "tel", "Phone"),
        ],
    );
    let card = Card {
        city: "Lund".into(),
        ..Card::default()
    };
    assert_eq!(filled(&page, &card), pairs(&[(1, "Lund")]));
    assert!(filled(&page, &Card::default()).is_empty());
    // The field still can be filled; only this card has nothing for it.
    assert!(can_fill(&page, &classify(&page)));
    assert!(Card::default().is_empty());
    assert!(!card.is_empty());
}

#[test]
fn names_and_phones_follow_the_country_and_the_token() {
    let tokyo = Card {
        given: "Hanako".into(),
        family: "Yamada".into(),
        country_code: "JP".into(),
        phone: "+81 3-1234-5678".into(),
        ..Card::default()
    };
    let page = form(
        0,
        vec![
            input("name", "name", "Name"),
            field("input", "tel", "cc", "tel-country-code", ""),
            field("input", "tel", "national", "tel-national", ""),
            field("input", "tel", "area", "tel-area-code", ""),
        ],
    );
    assert_eq!(
        filled(&page, &tokyo),
        pairs(&[(0, "Yamada Hanako"), (1, "+81"), (2, "3-1234-5678")])
    );
    // A number with no "+" code is national as it is, and has no code.
    for (number, want) in [
        ("0701-234 567", vec![(2, "0701-234 567")]),
        ("+46701234567", vec![]),
        ("", vec![]),
    ] {
        let card = Card {
            phone: number.into(),
            ..Card::default()
        };
        assert_eq!(filled(&page, &card), pairs(&want), "{number:?}");
    }
    let middle = Card {
        given: "Ada".into(),
        additional: "King".into(),
        family: "Lovelace".into(),
        ..Card::default()
    };
    assert_eq!(full_name(&middle), "Ada King Lovelace");
}

#[test]
fn a_country_text_field_gets_a_code_only_when_its_token_asks() {
    let card = home();
    for (autocomplete, label, want) in [
        ("country", "", "US"),
        ("country-name", "", "United States"),
        ("", "Country", "United States"),
    ] {
        let page = form(0, vec![input("country", autocomplete, label)]);
        assert_eq!(filled(&page, &card), pairs(&[(0, want)]), "{autocomplete}");
    }
    let code_only = Card {
        country_code: "SE".into(),
        city: "Lund".into(),
        ..Card::default()
    };
    let page = form(0, vec![input("country", "country-name", "")]);
    assert_eq!(filled(&page, &code_only), pairs(&[(0, "SE")]));
}

fn identity(id: &str, source: Source) -> Identity {
    Identity {
        id: id.into(),
        label: format!("Label {id}"),
        source,
    }
}

fn typed(id: &str) -> Identity {
    identity(
        id,
        Source::Typed {
            card: Box::new(home()),
        },
    )
}

const ROOM: &str = "01JFZ8Q2K3M4N5P6Q7R8S9T0V1";
const OTHER_ROOM: &str = "01JFZ8Q2K3M4N5P6Q7R8S9T0V2";

#[test]
fn a_room_offers_its_own_first_and_a_strict_room_nothing_unless_told() {
    let book = |default: Option<&str>, choice: Option<RoomChoice>| AddressBook {
        identities: vec![typed("home"), typed("work"), identity("me", Source::Me)],
        default: default.map(str::to_owned),
        rooms: choice
            .map(|choice| BTreeMap::from([(ROOM.to_owned(), choice)]))
            .unwrap_or_default(),
    };
    let work = || Some(RoomChoice::Identity("work".into()));
    // (book, room, strict, expected ids with the first marked *)
    let cases: Vec<(AddressBook, Option<&str>, bool, Vec<&str>)> = vec![
        // No default: every identity, none first.
        (
            book(None, None),
            Some(ROOM),
            false,
            vec!["home", "work", "me"],
        ),
        // The app's default first.
        (
            book(Some("me"), None),
            Some(ROOM),
            false,
            vec!["*me", "home", "work"],
        ),
        // The room's own first, whatever the app's default.
        (
            book(Some("me"), work()),
            Some(ROOM),
            false,
            vec!["*work", "home", "me"],
        ),
        (
            book(Some("me"), work()),
            Some(ROOM),
            true,
            vec!["*work", "home", "me"],
        ),
        // Another room uses the app's default.
        (
            book(Some("me"), work()),
            Some(OTHER_ROOM),
            false,
            vec!["*me", "home", "work"],
        ),
        // A page in no room too.
        (
            book(Some("me"), work()),
            None,
            false,
            vec!["*me", "home", "work"],
        ),
        // A room that chose none gets nothing.
        (
            book(Some("me"), Some(RoomChoice::Nothing)),
            Some(ROOM),
            false,
            vec![],
        ),
        // A strict room that said nothing gets nothing, default or not.
        (book(Some("me"), None), Some(ROOM), true, vec![]),
        (book(None, None), Some(ROOM), true, vec![]),
        (book(Some("me"), None), None, true, vec![]),
        // Unless the person chose the app's default for it by hand.
        (
            book(Some("me"), Some(RoomChoice::App)),
            Some(ROOM),
            true,
            vec!["*me", "home", "work"],
        ),
        (
            book(None, Some(RoomChoice::App)),
            Some(ROOM),
            true,
            vec!["home", "work", "me"],
        ),
        // An empty book offers nothing.
        (AddressBook::default(), Some(ROOM), false, vec![]),
    ];
    for (at, (book, room, strict, want)) in cases.into_iter().enumerate() {
        let got: Vec<String> = offers(&book, room, strict)
            .into_iter()
            .map(|offer| {
                format!(
                    "{}{}",
                    if offer.first { "*" } else { "" },
                    offer.identity.id
                )
            })
            .collect();
        assert_eq!(got, want, "case {at}");
    }
}

#[test]
fn a_stored_book_reads_only_when_every_bound_holds() {
    let good = AddressBook {
        identities: vec![
            typed("home"),
            identity("me", Source::Me),
            identity(
                "mum",
                Source::Contact {
                    contact: "410FE041-5C4E-48DA-B4DE-04C15EA3DBAC:ABPerson".into(),
                },
            ),
        ],
        default: Some("home".into()),
        rooms: BTreeMap::from([
            (ROOM.to_owned(), RoomChoice::Identity("mum".into())),
            (OTHER_ROOM.to_owned(), RoomChoice::Nothing),
        ]),
    };
    let text = serde_json::to_string(&good).unwrap();
    assert_eq!(AddressBook::from_setting(&text), Some(good.clone()));
    assert_eq!(AddressBook::read(Some(&text)), good);

    let broken = |edit: fn(&mut AddressBook)| {
        let mut book = good.clone();
        edit(&mut book);
        serde_json::to_string(&book).unwrap()
    };
    for (at, text) in [
        "".to_owned(),
        "[]".to_owned(),
        "{\"identities\": 3}".to_owned(),
        broken(|book| book.identities.push(typed("home"))),
        broken(|book| book.identities[0].id = "app".into()),
        broken(|book| book.identities[0].id = "none".into()),
        broken(|book| book.identities[0].id = "has space".into()),
        broken(|book| book.identities[0].id = String::new()),
        broken(|book| book.identities[0].label = "  ".into()),
        broken(|book| book.identities[0].label = "x".repeat(MAX_LABEL + 1)),
        broken(|book| book.default = Some("gone".into())),
        broken(|book| {
            book.rooms
                .insert(ROOM.into(), RoomChoice::Identity("gone".into()));
        }),
        broken(|book| {
            book.rooms.insert("not-a-room".into(), RoomChoice::App);
        }),
        broken(|book| {
            book.identities[2].source = Source::Contact {
                contact: String::new(),
            }
        }),
        broken(|book| {
            book.identities[0].source = Source::Typed {
                card: Box::new(Card {
                    city: "x".repeat(MAX_TEXT + 1),
                    ..Card::default()
                }),
            }
        }),
        broken(|book| {
            book.identities[0].source = Source::Typed {
                card: Box::new(Card {
                    country_code: "usa".into(),
                    ..Card::default()
                }),
            }
        }),
        broken(|book| {
            book.identities[0].source = Source::Typed {
                card: Box::new(Card {
                    street: "1\n2\n3\n4".into(),
                    ..Card::default()
                }),
            }
        }),
        broken(|book| {
            book.identities[0].source = Source::Typed {
                card: Box::new(Card {
                    email: "a@b\u{7}".into(),
                    ..Card::default()
                }),
            }
        }),
        broken(|book| {
            book.identities = (0..=MAX_IDENTITIES)
                .map(|at| typed(&format!("i{at}")))
                .collect();
            book.default = None;
            book.rooms.clear();
        }),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(AddressBook::from_setting(&text), None, "case {at}: {text}");
        assert_eq!(AddressBook::read(Some(&text)), AddressBook::default());
    }
    assert_eq!(AddressBook::read(None), AddressBook::default());
}

#[test]
fn a_contact_is_kept_as_its_identifier_and_label_only() {
    let book = AddressBook {
        identities: vec![
            identity(
                "mum",
                Source::Contact {
                    contact: "ABC:ABPerson".into(),
                },
            ),
            identity("me", Source::Me),
        ],
        ..AddressBook::default()
    };
    assert_eq!(
        serde_json::to_value(&book).unwrap(),
        serde_json::json!({
            "identities": [
                {"id": "mum", "label": "Label mum", "source": {"kind": "contact", "contact": "ABC:ABPerson"}},
                {"id": "me", "label": "Label me", "source": {"kind": "me"}},
            ]
        })
    );
    // Room choices are words or ids; an unknown field is read past.
    let text = format!(
        r#"{{"identities": [{{"id": "a", "label": "A", "source": {{"kind": "me"}}, "later": 1}}],
            "rooms": {{"{ROOM}": "app", "{OTHER_ROOM}": "a"}}, "later": true}}"#
    );
    let read = AddressBook::from_setting(&text).unwrap();
    assert_eq!(read.rooms[ROOM], RoomChoice::App);
    assert_eq!(read.rooms[OTHER_ROOM], RoomChoice::Identity("a".into()));
    assert_eq!(
        serde_json::to_value(RoomChoice::Nothing).unwrap(),
        serde_json::json!("none")
    );
}

#[test]
fn the_offer_is_on_unless_saved_off() {
    for value in [None, Some("true"), Some(""), Some("off")] {
        assert!(offer_on(value), "{value:?}");
    }
    assert!(!offer_on(Some("false")));
}
