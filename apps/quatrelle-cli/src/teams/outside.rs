// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `teams check --outside`: what the check will do said first and a `yes` waited for, then the
//! check of [`quatrelle_net::teams::run_outside_check`], which Ctrl+C stops with its test file
//! deleted. `--outside-file` and `--outside-chat` only read, and ask nothing.
//!
//! The question goes to the error output, without the address: the standard output holds only
//! what can be sent back.

use std::io::BufRead;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use quatrelle_net::teams::{OutsideAddress, OutsideCheck, TeamsClient, outside_address, outside_file, run_outside_check};

use super::errln;

/// The longest message `--say` takes, in characters.
const MESSAGE_MAX: usize = 1000;
/// How long Ctrl+C may take to be listened for.
const LISTEN: Duration = Duration::from_secs(5);
/// What a program stopped by Ctrl+C exits with.
const INTERRUPTED: i32 = 130;

/// What the command line asks about people outside.
#[derive(Default)]
pub(super) struct Outside {
    pub(super) address: Option<OutsideAddress>,
    pub(super) file: Option<String>,
    pub(super) chat: Option<String>,
    pub(super) message: Option<String>,
}

impl Outside {
    pub(super) fn asked(&self) -> bool {
        self.address.is_some() || self.file.is_some() || self.chat.is_some()
    }

    /// The check to run, for a user of this organisation.
    pub(super) fn check(self, tenant: Option<String>) -> OutsideCheck {
        OutsideCheck {
            tenant,
            address: self.address,
            message: self.message,
            file: self.file,
            chat: self.chat,
            sleep: std::thread::sleep,
            stop: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// `--outside`'s address; the one refused isn't repeated.
pub(super) fn address(typed: &str) -> Result<OutsideAddress, String> {
    outside_address(typed).ok_or("--outside: not an address this check takes (one person's, as name@company.example)".into())
}

/// `--outside-file`'s link.
pub(super) fn file(link: &str) -> Result<String, String> {
    if outside_file(link) {
        Ok(link.to_string())
    } else {
        Err("--outside-file: not a link to a file of another organisation (https://….sharepoint.com/…, as Teams' Copy link gives it)".into())
    }
}

/// `--say`'s text.
pub(super) fn message(text: &str) -> Result<String, String> {
    if text.chars().count() <= MESSAGE_MAX && !text.chars().any(char::is_control) {
        Ok(text.to_string())
    } else {
        Err(format!("--say: a message of one line, {MESSAGE_MAX} characters at most"))
    }
}

/// What `--outside` will do, and who will see it.
pub(super) fn plan(message: bool) -> Vec<&'static str> {
    let mut said = vec![
        "This check acts on your own Microsoft 365 account, with the person whose address you gave. It will:",
        "  1. create a one-to-one conversation with them in Teams. THEY SEE IT: a request to talk with you, under your name.",
        "     It stays in your Teams, and in theirs.",
    ];
    said.push(if message {
        "  2. send them the one message you wrote after --say. THEY SEE IT, and it stays."
    } else {
        "  2. send no message (--say \"text\" would send one)."
    });
    said.extend([
        "  3. put a small text file (30 bytes, nothing personal in it) in your OneDrive, share it with them to read, without",
        "     a mail, then delete it. It goes to your OneDrive's recycle bin.",
        "  4. by that share, perhaps make a guest account for them in your organisation's directory. YOUR ADMINISTRATORS CAN",
        "     SEE IT, and it stays.",
        "It stops before all that if the address is of your own organisation. Ctrl+C stops it, the file deleted first.",
        "Go on only if the person knows about it.",
    ]);
    said
}

/// The plan said and `yes` waited for, typed whole: anything else, or no terminal to type it at, is
/// a no.
pub(super) fn confirm(message: bool, terminal: bool, typed: &mut dyn BufRead, say: &mut dyn FnMut(&str)) -> Result<(), String> {
    for line in plan(message) {
        say(line);
    }
    if !terminal {
        return Err("--outside needs a terminal to type yes at; nothing was done".into());
    }
    say("Type yes to go on:");
    let mut line = String::new();
    let read = typed.read_line(&mut line);
    if read.is_ok() && line.trim_end_matches(['\r', '\n']) == "yes" { Ok(()) } else { Err("not confirmed; nothing was done".into()) }
}

/// The check against Graph at `base` with `token`: every line said through `say`.
pub(super) fn check_with(base: &str, token: &str, check: &OutsideCheck, say: &mut dyn FnMut(&str)) -> Result<(), String> {
    let (client, me) = TeamsClient::connect(base, token).map_err(|e| format!("Graph refused the check: {e}"))?;
    run_outside_check(&client, &me, check, say);
    Ok(())
}

/// From now on the first Ctrl+C raises `stop`, and the second leaves at once. An error when it
/// can't be listened for: the check mustn't begin, as its file could stay.
pub(super) fn stop_on_ctrl_c(stop: Arc<AtomicBool>) -> Result<(), String> {
    let failed = || "Ctrl+C can't be listened for; nothing was done".to_string();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| failed())?;
    let (ready, listening) = mpsc::channel();
    std::thread::spawn(move || {
        runtime.block_on(async move {
            let mut first = std::pin::pin!(tokio::signal::ctrl_c());
            // Its first poll is what installs the listener.
            let pressed = std::future::poll_fn(|cx| {
                let now = first.as_mut().poll(cx);
                let _ = ready.send(!matches!(now, std::task::Poll::Ready(Err(_))));
                now
            });
            if pressed.await.is_err() {
                return;
            }
            stop.store(true, Ordering::SeqCst);
            errln("stopping: the test file is deleted first (Ctrl+C again leaves at once, and it may stay)");
            if tokio::signal::ctrl_c().await.is_ok() {
                std::process::exit(INTERRUPTED);
            }
        });
    });
    if listening.recv_timeout(LISTEN) == Ok(true) { Ok(()) } else { Err(failed()) }
}

#[cfg(test)]
mod tests {
    use super::super::{USAGE, parse, run_with};
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    const CHAT: &str = "19:abc_def@thread.v2";
    const LINK: &str = "https://fabrikam-my.sharepoint.com/:w:/g/personal/x/E1?e=a";

    #[test]
    fn only_yes_typed_whole_goes_on() {
        for (typed, goes) in [
            ("yes\n", true),
            ("yes\r\n", true),
            ("yes", true),
            ("y\n", false),
            ("Yes\n", false),
            ("yes please\n", false),
            (" yes\n", false),
            ("\n", false),
            ("", false),
        ] {
            let mut lines = Vec::new();
            let r = confirm(false, true, &mut typed.as_bytes(), &mut |l| lines.push(l.to_string()));
            assert_eq!(r.is_ok(), goes, "{typed:?}");
            assert_eq!(lines.last().map(String::as_str), Some("Type yes to go on:"));
        }
        assert!(confirm(false, false, &mut "yes\n".as_bytes(), &mut |_| {}).unwrap_err().contains("nothing was done"));
    }

    #[test]
    fn the_plan_says_who_sees_what() {
        let said = plan(false).join("\n");
        for part in ["conversation", "THEY SEE IT", "OneDrive", "delete it", "guest account", "YOUR ADMINISTRATORS", "send no message"] {
            assert!(said.contains(part), "{part}");
        }
        let said = plan(true).join("\n");
        assert!(said.contains("the one message you wrote") && !said.contains("send no message"));
    }

    #[test]
    fn outside_goes_without_the_other_checks_and_repeats_nothing() {
        let all =
            parse(&args(&["check", "--outside", "vera@fabrikam.example", "--outside-file", LINK, "--outside-chat", CHAT, "--say", "Hi"])).unwrap();
        let o = &all.outside;
        assert!(o.address.is_some() && o.file.as_deref() == Some(LINK) && o.chat.as_deref() == Some(CHAT) && o.message.as_deref() == Some("Hi"));
        assert!(!parse(&args(&["check"])).unwrap().outside.asked());
        for bad in [
            &["--outside", "zq')/x@fabrikam.example"][..],
            &["--outside", "--say"],
            &["--outside-file", "https://zq.sharepoint.com.evil.example/x"],
            &["--outside-chat", "48:zq"],
            &["--outside", "vera@fabrikam.example", "--say", "zq\nzq"],
            &["--say", "zq"],
            &["--outside-chat", CHAT, "--say", "zq"],
            &["--outside-chat", CHAT, "--hour"],
            &["--outside-chat", CHAT, "--channels"],
            &["--outside-file", LINK, "--write", CHAT],
            &["--outside-file", LINK, "--files", CHAT],
            &["--outside-file", LINK, "--call", CHAT],
            &["--outside"],
        ] {
            let mut given = args(&["check"]);
            given.extend(args(bad));
            let e = run_with(&given, &|_| None).unwrap_err();
            assert!(e.contains("--") && !e.contains("zq") && !e.contains("evil") && !e.contains("docs/teams.md"), "{bad:?}: {e}");
        }
        assert!(USAGE.contains("--outside ADDRESS [--say TEXT]"));
    }

    #[test]
    fn the_outside_check_against_the_fake_says_nothing_private() {
        let fake = quatrelle_net::outside_sample();
        let asked =
            Outside { address: outside_address(fake.address), file: Some(fake.file.into()), chat: Some(fake.sample.chat.into()), message: None };
        let check = OutsideCheck { sleep: |_| {}, ..asked.check(Some(fake.tenant.into())) };
        let mut lines = Vec::new();
        check_with(&fake.sample.base, fake.sample.token, &check, &mut |l| lines.push(l.to_string())).unwrap();
        for said in ["outside file, its content: yes", "conversation, by address and domain: yes", "left behind, the test file: no"] {
            assert!(lines.iter().any(|l| l == said), "{said}: {lines:#?}");
        }
        for l in &lines {
            for p in &fake.sample.private {
                assert!(!l.contains(p), "{p:?} in {l:?}");
            }
        }
        // Reading only: a chat and a file alone ask for no change.
        let fake = quatrelle_net::outside_sample();
        let asked = Outside { file: Some(fake.file.into()), chat: Some(fake.sample.chat.into()), ..Outside::default() };
        check_with(&fake.sample.base, fake.sample.token, &asked.check(None), &mut |_| {}).unwrap();
        assert_eq!(fake.sample.writes_asked(), 0);
    }

    /// A real SIGINT to this process: the flag is raised, and the process goes on.
    #[cfg(unix)]
    #[test]
    fn ctrl_c_raises_the_flag() {
        let stop = Arc::new(AtomicBool::new(false));
        stop_on_ctrl_c(stop.clone()).unwrap();
        assert!(!stop.load(Ordering::SeqCst));
        let sent = std::process::Command::new("kill").args(["-INT", &std::process::id().to_string()]).status().unwrap();
        assert!(sent.success());
        let raised = (0..500).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            stop.load(Ordering::SeqCst)
        });
        assert!(raised);
    }
}
