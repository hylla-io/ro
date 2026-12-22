use super::*;
use FieldKind::*;

const TOP: &str = "https://shop.example";

/// A visible, editable field of form 0 in the top document.
fn input(input_type: &str) -> Field {
    Field {
        tag: "input".into(),
        input_type: input_type.into(),
        visible: true,
        editable: true,
        form: Some(0),
        frame_origin: TOP.into(),
        ..Field::default()
    }
}

fn select() -> Field {
    Field {
        tag: "select".into(),
        ..input("")
    }
}

fn textarea() -> Field {
    Field {
        tag: "textarea".into(),
        ..input("")
    }
}

trait Build {
    fn name(self, name: &str) -> Self;
    fn id(self, id: &str) -> Self;
    fn auto(self, autocomplete: &str) -> Self;
    fn label(self, label: &str) -> Self;
    fn placeholder(self, placeholder: &str) -> Self;
    fn hidden(self) -> Self;
    fn read_only(self) -> Self;
    fn in_form(self, form: Option<u32>) -> Self;
    fn in_frame(self, origin: &str) -> Self;
    fn in_search(self) -> Self;
}

impl Build for Field {
    fn name(self, name: &str) -> Self {
        Self {
            name: name.into(),
            ..self
        }
    }
    fn id(self, id: &str) -> Self {
        Self {
            id: id.into(),
            ..self
        }
    }
    fn auto(self, autocomplete: &str) -> Self {
        Self {
            autocomplete: autocomplete.into(),
            ..self
        }
    }
    fn label(self, label: &str) -> Self {
        Self {
            label: label.into(),
            ..self
        }
    }
    fn placeholder(self, placeholder: &str) -> Self {
        Self {
            placeholder: placeholder.into(),
            ..self
        }
    }
    fn hidden(self) -> Self {
        Self {
            visible: false,
            ..self
        }
    }
    fn read_only(self) -> Self {
        Self {
            editable: false,
            ..self
        }
    }
    fn in_form(self, form: Option<u32>) -> Self {
        Self { form, ..self }
    }
    fn in_frame(self, origin: &str) -> Self {
        Self {
            frame_origin: origin.into(),
            ..self
        }
    }
    fn in_search(self) -> Self {
        Self {
            in_search: true,
            ..self
        }
    }
}

fn form(fields: Vec<Field>) -> Form {
    Form {
        origin: TOP.into(),
        focused: None,
        fields,
    }
}

/// A form shape, what each field reads as, and for each field the person
/// fills, the field that comes next.
struct Case {
    shape: &'static str,
    fields: Vec<Field>,
    kinds: Vec<FieldKind>,
    next: Vec<(usize, Option<usize>)>,
}

fn check(cases: Vec<Case>) {
    for case in cases {
        let form = form(case.fields);
        let kinds = classify(&form);
        assert_eq!(kinds, case.kinds, "{}", case.shape);
        for (filled, next) in case.next {
            assert_eq!(
                next_field(&form, &kinds, filled),
                next,
                "{}: after field {filled}",
                case.shape
            );
        }
    }
}

#[test]
fn sign_in_forms() {
    check(vec![
        Case {
            shape: "email then password on one page, no tokens",
            fields: vec![
                input("email").name("email").label("Email"),
                input("password").name("password").label("Password"),
                input("checkbox").name("remember"),
                input("submit"),
            ],
            kinds: vec![Username, CurrentPassword, Unknown, Unknown],
            next: vec![(0, Some(1)), (1, None), (2, None)],
        },
        Case {
            shape: "email then password with WHATWG tokens",
            fields: vec![
                input("email").auto("email"),
                input("password").auto("current-password"),
            ],
            kinds: vec![Username, CurrentPassword],
            next: vec![(0, Some(1)), (1, None)],
        },
        Case {
            shape: "user name token and a passkey hint",
            fields: vec![
                input("text").auto("username webauthn"),
                input("password").auto("current-password webauthn"),
            ],
            kinds: vec![Username, CurrentPassword],
            next: vec![(0, Some(1))],
        },
        Case {
            shape: "fields that say nothing: the text field before the password",
            fields: vec![
                input("text").name("j_id12").id("j_id12"),
                input("password").name("j_id13"),
            ],
            kinds: vec![Username, CurrentPassword],
            next: vec![(0, Some(1))],
        },
        Case {
            shape: "camel-case and spaced names",
            fields: vec![
                input("text").name("userName"),
                input("text").label("User name").in_form(Some(1)),
                input("text").id("login_id").in_form(Some(2)),
            ],
            kinds: vec![Username, Username, Username],
            next: vec![(0, None)],
        },
        Case {
            shape: "autocomplete off is ignored, as Safari does for sign-in",
            fields: vec![
                input("text").name("login").auto("off"),
                input("password").name("pass").auto("off"),
            ],
            kinds: vec![Username, CurrentPassword],
            next: vec![(0, Some(1))],
        },
    ]);
}

#[test]
fn two_step_sign_in() {
    check(vec![
        Case {
            shape: "step one: only the account name",
            fields: vec![
                input("email").name("identifier").auto("username"),
                input("submit"),
            ],
            kinds: vec![Username, Unknown],
            next: vec![(0, None)],
        },
        Case {
            shape: "step one with no token",
            fields: vec![input("text")
                .name("loginfmt")
                .label("Email, phone, or Skype")],
            kinds: vec![Email],
            next: vec![(0, None)],
        },
        Case {
            shape: "step two: the name kept in a hidden field, then the password",
            fields: vec![
                input("email").name("identifier").auto("username").hidden(),
                input("password").name("Passwd"),
            ],
            kinds: vec![Username, CurrentPassword],
            next: vec![(0, None), (1, None)],
        },
    ]);
}

#[test]
fn new_passwords_never_follow_a_user_name() {
    check(vec![
        Case {
            shape: "sign-up: two password fields, no tokens",
            fields: vec![
                input("email").name("email"),
                input("password").name("password"),
                input("password").name("password2"),
            ],
            kinds: vec![Username, NewPassword, NewPassword],
            next: vec![(0, None), (1, Some(2)), (2, None)],
        },
        Case {
            shape: "sign-up: the second says it confirms",
            fields: vec![
                input("text").name("username"),
                input("password").name("password"),
                input("password").name("confirm_password"),
            ],
            kinds: vec![Username, NewPassword, NewPassword],
            next: vec![(0, None), (1, Some(2))],
        },
        Case {
            shape: "sign-up with tokens",
            fields: vec![
                input("email").auto("username"),
                input("password").auto("new-password"),
            ],
            kinds: vec![Username, NewPassword],
            next: vec![(0, None)],
        },
        Case {
            shape: "change password: old, new, confirm",
            fields: vec![
                input("password").name("pw_a"),
                input("password").name("pw_b"),
                input("password").name("pw_c"),
            ],
            kinds: vec![CurrentPassword, NewPassword, NewPassword],
            next: vec![(0, None), (1, Some(2))],
        },
        Case {
            shape: "change password: the current one is named",
            fields: vec![
                input("password").label("Current password"),
                input("password").name("pw_b"),
                input("password").name("pw_c"),
            ],
            kinds: vec![CurrentPassword, NewPassword, NewPassword],
            next: vec![(1, Some(2))],
        },
    ]);
}

#[test]
fn a_search_box_is_never_a_user_name() {
    check(vec![
        Case {
            shape: "a search form in the header, the sign-in form below",
            fields: vec![
                input("text")
                    .name("q")
                    .placeholder("Search")
                    .in_form(Some(0)),
                input("email").name("email").in_form(Some(1)),
                input("password").name("password").in_form(Some(1)),
            ],
            kinds: vec![Unknown, Username, CurrentPassword],
            next: vec![(0, None), (1, Some(2))],
        },
        Case {
            shape: "no forms at all: a search box right before the password",
            fields: vec![
                input("text").name("query").in_form(None),
                input("password").name("password").in_form(None),
            ],
            kinds: vec![Unknown, CurrentPassword],
            next: vec![(0, None)],
        },
        Case {
            shape: "type=search and a search landmark beat any token",
            fields: vec![
                input("search").auto("username"),
                input("text").auto("username").in_search(),
                input("text").name("q"),
                input("password"),
            ],
            kinds: vec![Unknown, Unknown, Unknown, CurrentPassword],
            next: vec![(0, None), (1, None), (2, None)],
        },
        Case {
            shape: "a search box beside step one of a sign-in",
            fields: vec![
                input("search").name("s").in_form(Some(0)),
                input("text").auto("username").in_form(Some(1)),
            ],
            kinds: vec![Unknown, Username],
            next: vec![(1, None)],
        },
    ]);
}

#[test]
fn hidden_and_read_only_fields_are_never_chosen() {
    check(vec![
        Case {
            shape: "honeypots before and between the real fields",
            fields: vec![
                input("text").name("email").hidden(),
                input("text").name("username"),
                input("password").name("password2").hidden(),
                input("password").name("password"),
            ],
            kinds: vec![Email, Username, CurrentPassword, CurrentPassword],
            next: vec![(1, Some(3)), (0, None)],
        },
        Case {
            shape: "a hidden 'website' trap between name and password",
            fields: vec![
                input("text").name("username"),
                input("text").name("website").hidden(),
                input("password").name("password"),
            ],
            kinds: vec![Username, Unknown, CurrentPassword],
            next: vec![(0, Some(2))],
        },
        Case {
            shape: "a hidden second password does not turn the first into a new one",
            fields: vec![
                input("text").name("user"),
                input("password").name("password"),
                input("password").name("password_confirm_trap").hidden(),
            ],
            kinds: vec![Username, CurrentPassword, NewPassword],
            next: vec![(0, Some(1)), (1, None)],
        },
        Case {
            shape: "the password field is read-only: nothing follows",
            fields: vec![
                input("text").name("username"),
                input("password").name("password").read_only(),
            ],
            kinds: vec![Username, CurrentPassword],
            next: vec![(0, None)],
        },
        Case {
            shape: "a hidden user name is not paired with the password",
            fields: vec![
                input("text").name("j_a").hidden(),
                input("password").name("password"),
            ],
            kinds: vec![Unknown, CurrentPassword],
            next: vec![],
        },
    ]);
}

#[test]
fn fields_in_another_frame_are_never_chosen() {
    let pay = "https://pay.example";
    check(vec![
        Case {
            shape: "the password sits in a cross-origin frame",
            fields: vec![
                input("email").name("email"),
                input("password").name("password").in_frame(pay),
            ],
            kinds: vec![Email, CurrentPassword],
            next: vec![(0, None), (1, None)],
        },
        Case {
            shape: "card fields split between the page and a payment frame",
            fields: vec![
                input("text").auto("cc-name"),
                input("text").auto("cc-number").in_frame(pay),
                input("text").auto("cc-exp").in_frame(pay),
                input("text").auto("postal-code"),
            ],
            kinds: vec![CardName, CardNumber, CardExpiry, PostalCode],
            // Inside the frame its own fields still follow each other, but
            // nothing outside the top document is ever a place to start.
            next: vec![(0, None), (1, None)],
        },
        Case {
            shape: "same form number, other origin",
            fields: vec![
                input("text").name("username"),
                input("password")
                    .name("password")
                    .in_frame("https://shop.example:8443"),
            ],
            kinds: vec![Username, CurrentPassword],
            next: vec![(0, None)],
        },
    ]);
}

#[test]
fn codes_cards_and_addresses() {
    check(vec![
        Case {
            shape: "one-time code by token and by name",
            fields: vec![
                input("text").auto("one-time-code"),
                input("text").name("totp").in_form(Some(1)),
                input("tel").label("Security code").in_form(Some(2)),
            ],
            kinds: vec![OneTimeCode, OneTimeCode, OneTimeCode],
            next: vec![(0, None)],
        },
        Case {
            shape: "a code split into boxes",
            fields: vec![
                input("text").name("otp1"),
                input("text").name("otp2"),
                input("text").name("otp3"),
            ],
            kinds: vec![OneTimeCode, OneTimeCode, OneTimeCode],
            next: vec![(0, Some(1)), (2, None)],
        },
        Case {
            shape: "a card form with no tokens",
            fields: vec![
                input("text").name("cardnumber").label("Card number"),
                input("text").label("Name on card"),
                select().name("exp_month"),
                select().name("exp_year"),
                input("password").label("Security code").name("cvc"),
                input("checkbox").name("save"),
            ],
            kinds: vec![
                CardNumber, CardName, CardExpiry, CardExpiry, CardCode, Unknown,
            ],
            next: vec![(0, Some(1)), (1, Some(2)), (3, Some(4)), (4, None)],
        },
        Case {
            shape: "a card form's 'security code' text field",
            fields: vec![
                input("text").auto("cc-number"),
                input("text").label("Security code"),
            ],
            kinds: vec![CardNumber, CardCode],
            next: vec![(0, Some(1))],
        },
        Case {
            shape: "a shipping address with tokens",
            fields: vec![
                input("text").auto("section-ship shipping given-name"),
                input("text").auto("shipping family-name"),
                textarea().auto("shipping street-address"),
                input("text").auto("shipping address-level2"),
                input("text").auto("shipping address-level1"),
                input("text").auto("shipping postal-code"),
                select().auto("shipping country"),
                input("email").auto("email"),
                input("tel").auto("billing tel-national"),
            ],
            kinds: vec![
                GivenName, FamilyName, Street, City, Region, PostalCode, Country, Email, Phone,
            ],
            next: vec![(0, Some(1)), (5, Some(6)), (8, None)],
        },
        Case {
            shape: "an address form with no tokens",
            fields: vec![
                input("text").label("First name"),
                input("text").label("Last name"),
                input("text").name("company_name").label("Company name"),
                input("text").label("Address"),
                input("text").name("address2").label("Apartment, suite"),
                input("text").label("City"),
                input("text").label("ZIP code"),
                select().name("country"),
                input("text").name("phone"),
                input("text").name("full_name").in_form(Some(1)),
            ],
            kinds: vec![
                GivenName, FamilyName, Unknown, Street, Street, City, PostalCode, Country, Phone,
                FullName,
            ],
            next: vec![(1, Some(3)), (4, Some(5)), (8, None)],
        },
        Case {
            shape: "a newsletter box is an email, not a sign-in",
            fields: vec![input("email").name("newsletter_email"), input("submit")],
            kinds: vec![Email, Unknown],
            next: vec![(0, None)],
        },
        Case {
            shape: "controls a fill cannot reach",
            fields: vec![
                input("hidden").name("username"),
                input("checkbox").name("email"),
                input("file").name("name"),
                Field {
                    tag: "button".into(),
                    ..input("")
                },
            ],
            kinds: vec![Unknown, Unknown, Unknown, Unknown],
            next: vec![(0, None)],
        },
    ]);
}

#[test]
fn the_plan_stays_within_what_it_was_given() {
    let form = form(vec![input("text").name("username"), input("password")]);
    let kinds = classify(&form);
    assert_eq!(next_field(&form, &kinds, 2), None);
    assert_eq!(next_field(&form, &kinds[..1], 0), None);
    assert_eq!(next_field(&form, &[], 0), None);
    let elsewhere = Form {
        origin: "https://other.example".into(),
        ..form.clone()
    };
    assert_eq!(next_field(&elsewhere, &kinds, 0), None);
}

#[test]
fn a_reporter_s_description_is_read_with_limits() {
    let json = r#"{"origin":"https://shop.example","focused":0,"fields":[
        {"tag":"input","type":"email","name":"email","id":"","autocomplete":"","label":"Email",
         "placeholder":"","visible":true,"editable":true,"inSearch":false,"form":0,
         "frameOrigin":"https://shop.example"},
        {"tag":"input","type":"password","name":"password","visible":true,"editable":true,
         "form":0,"frameOrigin":"https://shop.example","value":"never read"}]}"#;
    let form = Form::from_json(json).unwrap();
    assert_eq!(form.focused, Some(0));
    assert_eq!(form.fields[0].label, "Email");
    assert_eq!(form.fields[1].form, Some(0));
    assert_eq!(classify(&form), vec![Username, CurrentPassword]);
    assert_eq!(next_field(&form, &classify(&form), 0), Some(1));

    let long = "é".repeat(MAX_TEXT + 10);
    let cut = Form::from_json(&format!(r#"{{"fields":[{{"label":"{long}"}}]}}"#)).unwrap();
    assert_eq!(cut.fields[0].label.chars().count(), MAX_TEXT);

    let many = format!(r#"{{"fields":[{}]}}"#, vec!["{}"; MAX_FIELDS + 1].join(","));
    assert_eq!(Form::from_json(&many), None);
    let enough = format!(r#"{{"fields":[{}]}}"#, vec!["{}"; MAX_FIELDS].join(","));
    assert!(Form::from_json(&enough).is_some());
    for refused in [
        "",
        "nope",
        r#"{"focused":0,"fields":[]}"#,
        r#"{"focused":1,"fields":[{}]}"#,
        r#"{"fields":[{"visible":"yes"}]}"#,
    ] {
        assert_eq!(Form::from_json(refused), None, "{refused}");
    }
}

#[test]
fn autocomplete_tokens_follow_the_whatwg_grammar() {
    let cases = [
        ("username", Some(Username)),
        ("USERNAME", Some(Username)),
        ("section-login username", Some(Username)),
        ("current-password webauthn", Some(CurrentPassword)),
        ("billing cc-exp-month", Some(CardExpiry)),
        ("cc-given-name", Some(CardName)),
        ("shipping address-line2", Some(Street)),
        ("home email", Some(Email)),
        ("work tel-extension", Some(Phone)),
        ("country-name", Some(Country)),
        ("off", None),
        ("on", None),
        ("", None),
        ("webauthn", None),
        ("nope", None),
        ("bday", None),
    ];
    for (tokens, expected) in cases {
        assert_eq!(by_token(tokens), expected, "{tokens:?}");
    }
}
