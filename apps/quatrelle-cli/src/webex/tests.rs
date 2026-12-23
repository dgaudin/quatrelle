// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of `webex check`: its command line, what comes before anything is sent, what it says of a
//! refusal, and the check over the fake Webex.

use quatrelle_net::webex::check::{Grant, Held};

use super::*;

const LINK: &str = "webexteams://im?space=3f0e8f10-93a1-11f0-a6d5-0123456789ab";

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

fn asked(say: bool) -> Asked {
    Asked { client: "C1".into(), space: space_asked(LINK), say }
}

#[test]
fn the_command_line_is_read_and_nothing_of_it_repeated() {
    assert_eq!(parse(&args(&["check", "--client", "C1"])), Ok(Asked { client: "C1".into(), space: None, say: false }));
    assert_eq!(parse(&args(&["check", "--say", "--space", LINK, "--client", "C1"])), Ok(asked(true)));
    for (bad, says) in [
        (&["check"][..], "--client <its Client ID>"),
        (&["chek"], "webex check"),
        (&[], "webex check"),
        (&["check", "--client"], "--client needs a value"),
        (&["check", "--client", "zq zq"], "isn't a Client ID"),
        (&["check", "--client", "C1", "--space", "https://evil.example/zq"], "--space: not a Webex space's link"),
        (&["check", "--client", "C1", "--space"], "--space needs a value"),
        (&["check", "--client", "C1", "--say"], "given by --space"),
        (&["check", "--client", "C1", "--say", "zq", "--space", LINK], "usage: "),
        (&["check", "--client", "C1", "zq"], "usage: "),
        // A secret given in the open is refused, and told why.
        (&["check", "--client", "C1", "--secret", "zq"], "it's asked for"),
        (&["check", "--client", "C1", "--secret=zq"], "it's asked for"),
    ] {
        let e = parse(&args(bad)).unwrap_err();
        assert!(e.contains(says) && !e.contains("zq") && !e.contains("evil"), "{bad:?}: {e}");
    }
}

/// What a run up to the sign-in did, in order, and what it said on each output.
#[derive(Default)]
struct Told {
    done: Vec<&'static str>,
    out: Vec<String>,
    err: Vec<String>,
}

fn before(asked: &Asked, terminal: bool, yes: bool, r: Result<(), SignInFailure>) -> (Result<(), String>, Told) {
    let done = std::cell::RefCell::new(Vec::new());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let did = |what| done.borrow_mut().push(what);
    let signed = signed_in(
        asked,
        terminal,
        &mut |say| {
            did("agree");
            confirmed("--say", &PLAN, terminal, &mut if yes { &b"yes\n"[..] } else { &b"y\n"[..] }, say)
        },
        &mut || {
            did("secret");
            Ok(Secret::from("s3cret".to_string()))
        },
        &mut |secret, _| {
            did("sign in");
            assert_eq!(secret.0.as_str(), "s3cret");
            r.clone().map(|()| signed(TOKEN))
        },
        &mut |l| out.push(l.to_string()),
        &mut |l| err.push(l.to_string()),
    );
    (signed.map(|_| ()), Told { done: done.into_inner(), out, err })
}

const TOKEN: &str = "test-token";

fn signed(token: &str) -> SignedIn {
    let answer = format!(r#"{{"access_token":"{token}","expires_in":1209600}}"#);
    let tokens = quatrelle_net::oauth::tokens_of_answer(200, answer.as_bytes(), "Webex").unwrap();
    let grant = Grant { asked: CHAT_SCOPES.to_vec(), given: CHAT_SCOPES.join(" "), lasts: tokens.said };
    SignedIn { held: Held::new(tokens), grant }
}

#[test]
fn nothing_is_asked_before_yes_nor_without_a_terminal() {
    let (r, told) = before(&asked(false), true, true, Ok(()));
    assert_eq!((r, told.done), (Ok(()), vec!["secret", "sign in"]));
    let (r, told) = before(&asked(true), true, true, Ok(()));
    assert_eq!((r, told.done), (Ok(()), vec!["agree", "secret", "sign in"]));
    let plan = told.err.join("\n");
    for part in ["under your name", "THE PEOPLE IN THE SPACE SEE IT", "delete both", "no other space", "Type yes to go on:"] {
        assert!(plan.contains(part), "{part}");
    }
    assert!(told.out.is_empty(), "nothing for the person goes to what is sent: {:?}", told.out);
    let (r, told) = before(&asked(true), true, false, Ok(()));
    assert_eq!((r, told.done), (Err("not confirmed; nothing was done".into()), vec!["agree"]));
    let (r, told) = before(&asked(false), false, true, Ok(()));
    assert!(r.unwrap_err().contains("nothing was done") && told.done.is_empty());
}

#[test]
fn a_refusal_is_said_by_its_code_and_what_to_do() {
    let refusal = |code: Option<&str>, shown: &str| Err(SignInFailure::Refused(Refusal { code: code.map(str::to_string), shown: shown.into() }));
    let (r, told) = before(&asked(false), true, true, refusal(Some("policy_denied"), "policy_denied"));
    assert_eq!(told.out, ["sign-in: no (the page came back with the error code policy_denied)"]);
    let help = r.unwrap_err();
    assert!(
        help.contains("policy_denied") && help.contains("Management \u{203a} Apps \u{203a} Integrations") && help.contains("docs/webex.md"),
        "{help}"
    );
    // What isn't a code is for the person alone.
    let (r, told) = before(&asked(false), true, true, refusal(None, "zoe@contoso.example may not"));
    assert_eq!(told.out, ["sign-in: no (the page came back with an error that isn't a plain code, 27 characters long)"]);
    assert!(r.unwrap_err().contains("zoe@contoso.example may not"));
    let (r, _) = before(&asked(false), true, true, refusal(Some("invalid_scope"), "invalid_scope"));
    let help = r.unwrap_err();
    assert!(CHAT_SCOPES.iter().all(|s| help.contains(s)) && !help.contains("spark:all"), "{help}");
    for e in [SignInFailure::Typed, SignInFailure::Unfinished, SignInFailure::Integration, SignInFailure::Port, SignInFailure::NoAnswer] {
        let (r, told) = before(&asked(false), true, true, Err(e));
        assert!(r.is_err() && told.out.len() == 1 && told.out.iter().all(|l| l.starts_with("sign-in: no (") && l.is_ascii()), "{:?}", told.out);
    }
}

#[test]
fn the_check_against_the_fake_says_nothing_private() {
    let fake = quatrelle_net::webex_sample();
    let run = |space: Option<&str>, write: bool| {
        let mut lines = Vec::new();
        let stop = Arc::new(AtomicBool::new(false));
        let checked =
            check_with(&fake.base, signed(fake.token), space.and_then(space_asked), write, |_| {}, stop, &mut |l| lines.push(l.to_string()));
        for l in &lines {
            assert!(l.is_ascii(), "{l:?}");
            for p in &fake.private {
                assert!(!l.contains(p), "{p:?} in {l:?}");
            }
        }
        assert!(lines.last().is_some_and(|l| l.starts_with("in all: requests ")), "{lines:#?}");
        (lines, checked)
    };
    let (lines, checked) = run(None, false);
    assert!(lines.iter().any(|l| l.starts_with("messages, 50 asked for: 50 given")), "{lines:#?}");
    assert!(fake.done().is_empty() && fake.calls().iter().all(|c| !c.starts_with("POST")), "it only reads");
    let asked = questions(&checked, false).join("\n");
    assert!(asked.contains("the most recently active first: 2nd)") && asked.contains("3. "), "{asked}");
    // With `--say`, in the space given.
    let (lines, checked) = run(Some(&fake.space), true);
    assert_eq!(fake.done(), ["send", "edit", "reply", "delete", "delete"]);
    assert!(lines.iter().any(|l| l == "left in the space: nothing"), "{lines:#?}");
    assert!(questions(&checked, true).join("\n").contains("(the space you gave)"));
}

/// What the command prints, for the documentation: `cargo test -p quatrelle-cli webex_check_printed
/// -- --ignored --nocapture`.
#[test]
#[ignore = "prints what the check says of the fake"]
fn webex_check_printed() {
    let fake = quatrelle_net::webex_sample();
    let checked =
        check_with(&fake.base, signed(fake.token), space_asked(&fake.space), true, |_| {}, Arc::new(AtomicBool::new(false)), &mut |l| outln(l));
    for l in questions(&checked, true) {
        errln(&l);
    }
}

#[test]
fn places_are_said_as_people_do() {
    for (n, said) in [(1, "1st"), (2, "2nd"), (3, "3rd"), (4, "4th"), (11, "11th"), (12, "12th"), (21, "21st"), (113, "113th")] {
        assert_eq!(place(n), said);
    }
    assert!(questions(&Checked::default(), true).is_empty(), "no space read, nothing to look at");
    assert!(questions(&Checked { read: vec![Some(1), None] }, false).join("\n").contains("1st, one not in the list"));
}
