// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `quatrelle-cli webex check`: what Webex allows someone's own account, before a chat is built on
//! it. It signs in to Webex in the browser with the person's own integration (`docs/webex.md`), runs
//! the check of [`quatrelle_net::webex::check`], and prints what it finds: counts, yes or no,
//! statuses and durations only, to be sent back as they are. It reads; with `--say`, in the space
//! given by `--space`, it also posts, changes and deletes two messages of its own, once `yes` was
//! typed.
//!
//! ```text
//! quatrelle-cli webex check --client CLIENT_ID [--space LINK-OR-ID [--say]]
//! ```
//!
//! The integration's secret is typed, unseen, and never an argument or a variable. The tokens live
//! only in this process: nothing is written to disk or to the keychain, and no settings are read.

use std::io::IsTerminal;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use quatrelle_engine::model::Secret;
use quatrelle_net::webex::check::{ChatCheck, Checked, REQUESTS, Refusal, SignInFailure, SignedIn, SpaceAsked, run_chat_check, sign_in, space_asked};
use quatrelle_net::webex::{API, CHAT_SCOPES, CHAT_WRITE_SCOPE, Client};

use crate::checks::{INTERRUPTED, confirmed, errln, launch, on_ctrl_c, outln};

/// The secret typed.
mod typed;

/// How long the browser sign-in may take.
const SIGN_IN: Duration = Duration::from_secs(5 * 60);
const USAGE: &str = "usage: quatrelle-cli webex check --client CLIENT_ID [--space LINK-OR-ID [--say]]";
/// Where an administrator allows an integration.
const CONTROL_HUB: &str = "In Control Hub (admin.webex.com), under Management \u{203a} Apps \u{203a} Integrations, your administrator can allow this \
                           integration (found by its name or client ID), for everyone or, with Pro Pack, for the people named. What to send \
                           them is in docs/webex.md, section 7.";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
struct Asked {
    client: String,
    space: Option<SpaceAsked>,
    say: bool,
}

/// `webex …`: `args` are what follows `webex`.
pub fn run(args: &[String]) -> Result<(), String> {
    let asked = parse(args)?;
    let stop = Arc::new(AtomicBool::new(false));
    // Before the secret is typed: whoever leaves then gets their terminal back as it was.
    let (heard, writes) = (stop.clone(), asked.say);
    let busy = Arc::new(AtomicBool::new(false));
    let checking = busy.clone();
    on_ctrl_c(move || {
        typed::show_again();
        if !(writes && checking.load(Ordering::SeqCst)) {
            std::process::exit(INTERRUPTED);
        }
        heard.store(true, Ordering::SeqCst);
        errln("stopping: what was posted is deleted first (Ctrl+C again leaves at once, and it may stay)");
    })?;
    let stdin = std::io::stdin();
    let terminal = stdin.is_terminal();
    let signed = signed_in(
        &asked,
        terminal,
        &mut |say| confirmed("--say", &PLAN, terminal, &mut stdin.lock(), say),
        &mut typed::hidden,
        &mut |secret, open| sign_in(&asked.client, &secret.0, asked.say, open, SIGN_IN),
        &mut |l| outln(l),
        &mut |l| errln(l),
    )?;
    busy.store(true, Ordering::SeqCst);
    let given = asked.space.is_some();
    let checked = check_with(API, signed, asked.space, asked.say, std::thread::sleep, stop, &mut |l| outln(l));
    for line in questions(&checked, given) {
        errln(&line);
    }
    Ok(())
}

/// The command line; what is wrong in it isn't repeated: it could be anything, a secret too.
fn parse(args: &[String]) -> Result<Asked, String> {
    let mut it = args.iter();
    if it.next().map(String::as_str) != Some("check") {
        return Err(USAGE.into());
    }
    let (mut client, mut space, mut say) = (None, None, false);
    while let Some(a) = it.next() {
        let mut value = || it.next().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).ok_or(format!("{a} needs a value; {USAGE}"));
        match a.as_str() {
            "--client" => client = Some(value()?),
            "--space" => {
                space = Some(
                    space_asked(&value()?).ok_or("--space: not a Webex space's link or id (Webex: the space's settings \u{203a} Copy space link)")?,
                );
            }
            "--say" => say = true,
            a if a.starts_with("--secret") => {
                return Err(format!("the secret isn't an argument, where other programs could read it: it's asked for; {USAGE}"));
            }
            _ => return Err(USAGE.into()),
        }
    }
    let client = client.ok_or(format!("the integration is needed: --client <its Client ID> (see docs/webex.md, sections 1 and 7); {USAGE}"))?;
    if !quatrelle_engine::model::valid_oauth_client_id(&client) {
        return Err("--client isn't a Client ID (see docs/webex.md, section 1)".into());
    }
    if say && space.is_none() {
        return Err(format!("--say writes in the space given by --space, and in no other; {USAGE}"));
    }
    Ok(Asked { client, space, say })
}

/// What `--say` will do, and who will see it.
const PLAN: [&str; 7] = [
    "This check writes in the Webex space you gave, under your name. It will:",
    "  1. post one message (\"Quatrelle check, please ignore\"), then change it. THE PEOPLE IN THE SPACE SEE IT, and may be notified.",
    "  2. answer it with a second one. THEY SEE IT TOO.",
    "  3. delete both, within about a minute. Webex may leave a mark that a message was deleted.",
    "It mentions nobody, sends no file and writes in no other space. What it couldn't delete is said at the end.",
    "Ctrl+C stops it, the messages deleted first.",
    "Choose a space of your own, where nobody else is or where they know about it.",
];

/// How a sign-in is made: with the secret typed, the page opened by what it's given.
type SignIn<'a> = dyn FnMut(&Secret, &mut dyn FnMut(&str) -> Result<(), String>) -> Result<SignedIn, SignInFailure> + 'a;

/// Everything up to the check itself: the plan agreed to (`--say`), the secret typed, the sign-in.
/// Nothing is asked of Webex before, nor without a terminal.
fn signed_in(
    asked: &Asked,
    terminal: bool,
    agree: &mut dyn FnMut(&mut dyn FnMut(&str)) -> Result<(), String>,
    secret: &mut dyn FnMut() -> Result<Secret, String>,
    sign_in: &mut SignIn,
    out: &mut dyn FnMut(&str),
    err: &mut dyn FnMut(&str),
) -> Result<SignedIn, String> {
    if asked.say {
        agree(err)?;
    }
    if !terminal {
        return Err("the integration's secret is typed at a terminal, and this isn't one; nothing was done".into());
    }
    err("At the end you will be asked whether the space read stayed unread in Webex: to know, leave a space unread first and give it with --space.");
    err("The integration's Client Secret (it won't show as you type):");
    let secret = secret()?;
    let signed = sign_in(&secret, &mut |url| {
        err(&format!("Open this address to sign in: {url}"));
        // Not started, the browser is the person's to open.
        let _ = launch(url);
        Ok(())
    });
    drop(secret);
    match signed {
        Ok(signed) => {
            err(&format!("signed in; the check starts: a minute or two, {REQUESTS} requests at most, nothing kept"));
            Ok(signed)
        }
        Err(e) => {
            let (found, help) = failed(&e);
            out(&format!("sign-in: no ({found})"));
            Err(help)
        }
    }
}

/// A sign-in that failed: what is found, fit to be sent, and what the person can do.
fn failed(e: &SignInFailure) -> (String, String) {
    match e {
        SignInFailure::Typed => ("the Client ID or the secret can't be one".into(), "nothing was sent; see docs/webex.md, section 1".into()),
        SignInFailure::Refused(r) => refused(r),
        SignInFailure::Unfinished => (
            "the page wasn't finished within 5 minutes".into(),
            format!("the sign-in wasn't finished within 5 minutes. If Webex's page showed an error instead of a form, note its words: they're part of the answer. {CONTROL_HUB}"),
        ),
        SignInFailure::Integration => (
            "Webex refused the integration's Client ID or secret".into(),
            "Webex signed you in, then refused the integration: its Client Secret isn't the one of this Client ID, or was changed on developer.webex.com".into(),
        ),
        SignInFailure::Port => (
            "the port the browser comes back to is in use".into(),
            "port 53683 of this computer is in use: another sign-in to Webex may still be waiting (Quatrelle's, or this command in another window)".into(),
        ),
        SignInFailure::NoAnswer => ("no answer from Webex that can be read".into(), "Webex couldn't be reached to finish the sign-in, or its answer couldn't be read".into()),
    }
}

/// The browser came back with an error: its code to the letter, and what it calls for.
fn refused(r: &Refusal) -> (String, String) {
    let found = match &r.code {
        Some(code) => format!("the page came back with the error code {code}"),
        None if r.shown.is_empty() => "the page came back with no code".into(),
        None => format!("the page came back with an error that isn't a plain code, {} characters long", r.shown.chars().count()),
    };
    let help = match r.code.as_deref() {
        Some("access_denied") => {
            format!("the permissions were declined on Webex's page (access_denied): by you, or by your organisation. {CONTROL_HUB}")
        }
        Some("invalid_scope") => format!(
            "the integration lacks a permission this check asks for (invalid_scope). On developer.webex.com, My Webex Apps, its scopes must hold: {}, {CHAT_WRITE_SCOPE} \
             (the last for --say)",
            CHAT_SCOPES.join(", ")
        ),
        Some("redirect_uri_mismatch") => {
            "the integration's Redirect URI must be http://127.0.0.1:53683/, to the letter (redirect_uri_mismatch)".into()
        }
        Some(code) => format!("Webex refused this integration ({code}). {CONTROL_HUB}"),
        None => format!("Webex refused this integration, saying: {}. {CONTROL_HUB}", if r.shown.is_empty() { "nothing" } else { &r.shown }),
    };
    (found, help)
}

/// The check against Webex's API at `base`: every line said through `say`.
fn check_with(
    base: &str,
    signed: SignedIn,
    space: Option<SpaceAsked>,
    write: bool,
    sleep: fn(Duration),
    stop: Arc<AtomicBool>,
    say: &mut dyn FnMut(&str),
) -> Checked {
    let SignedIn { held, grant } = signed;
    // The sign-in made one request.
    let mut client = Client::new(base, held).at_most(REQUESTS.saturating_sub(1));
    run_chat_check(&mut client, &ChatCheck { grant, space, write, sleep, stop }, say)
}

/// What only the person can see, in Webex: three questions, once a space was read.
fn questions(checked: &Checked, given: bool) -> Vec<String> {
    let places: Vec<String> = checked.read.iter().map(|p| p.map_or("one not in the list".to_string(), place)).collect();
    let which = match (given, places.as_slice()) {
        (_, []) => return Vec::new(),
        (true, _) => "the space you gave".to_string(),
        (false, places) => format!("in your spaces, the most recently active first: {}", places.join(", ")),
    };
    vec![
        String::new(),
        "Three things only you can see. Please send the answers with the lines above:".into(),
        format!("  1. In Webex, is the space this check read still unread, if it was before? ({which})"),
        "  2. In that space, do the others see you among those who read its last message, though you didn't open it?".into(),
        "  3. In Quatrelle, if you use its Webex meetings: is File \u{203a} Options \u{203a} Webex still signed in, and does New Webex meeting still make one?".into(),
    ]
}

/// A place in a list: `1st`, `22nd`, `113th`.
fn place(n: usize) -> String {
    let end = match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{n}{end}")
}

#[cfg(test)]
mod tests;
