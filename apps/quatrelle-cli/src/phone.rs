// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `quatrelle-cli phone check`: whether a company's Cisco CUCM takes Quatrelle as an encrypted
//! telephone, before a call is ever built on it (`docs/phone.md`). It runs the check of
//! [`quatrelle_net::phone::check`] and prints what it finds, to be sent back as it is: names, numbers
//! and addresses are words in it, unless `--names`. `phone certificate` makes the certificate the
//! CUCM is to know it by.
//!
//! ```text
//! quatrelle-cli phone check --server HOST[:PORT] [--trust FILE]
//! quatrelle-cli phone check --server HOST[:PORT] --trust FILE --certificate DIR --line NUMBER --user NAME [--device MAC]
//! quatrelle-cli phone certificate --name NAME --out DIR
//! ```
//!
//! The digest password is typed, unseen, and never an argument or a variable. Nothing is kept: no
//! settings are read, and only `phone certificate` writes files.

use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use quatrelle_engine::model::Secret;
use quatrelle_net::phone::check::{self, Asked, Line, Person, Server, device_asked, line_asked, server_asked, user_asked};
use quatrelle_net::phone::{certificate, tls::Trust};

use crate::checks::{INTERRUPTED, errln, on_ctrl_c, outln};
use crate::typed;

const USAGE: &str = "usage: quatrelle-cli phone check --server HOST[:PORT] [--trust FILE] [--certificate DIR --line NUMBER --user NAME \
                     [--device MAC]] [--names]\n       quatrelle-cli phone certificate --name NAME --out DIR";
/// The largest file of certificates read.
const TRUST_MAX: u64 = 1024 * 1024;

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Check(Wanted),
    Certificate { name: String, out: PathBuf },
}

#[derive(Debug, PartialEq, Eq)]
struct Wanted {
    server: Server,
    trust: Option<PathBuf>,
    line: Option<LineWanted>,
    names: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct LineWanted {
    certificate: PathBuf,
    number: String,
    user: String,
    device: Option<String>,
}

/// `phone …`: `args` are what follows `phone`.
pub fn run(args: &[String]) -> Result<(), String> {
    match parse(args)? {
        Command::Check(wanted) => checked(wanted),
        Command::Certificate { name, out } => made(&name, &out, &mut |l| outln(l)),
    }
}

/// The command line; what is wrong in it isn't repeated: it could be anything, a password too.
fn parse(args: &[String]) -> Result<Command, String> {
    let mut it = args.iter();
    let known: &[&str] = match it.next().map(String::as_str) {
        Some("check") => &["--server", "--trust", "--certificate", "--line", "--user", "--device"],
        Some("certificate") => &["--name", "--out"],
        _ => return Err(USAGE.into()),
    };
    let checks = known.len() > 2;
    let (mut given, mut names) = (Vec::<(&str, String)>::new(), false);
    while let Some(a) = it.next() {
        if a.starts_with("--password") || a.starts_with("--secret") {
            return Err(format!("the password isn't an argument, where other programs could read it: it's asked for\n{USAGE}"));
        }
        if checks && a == "--names" {
            names = true;
            continue;
        }
        let option = known.iter().find(|k| *k == a).ok_or(USAGE)?;
        let value = it.next().map(|v| v.trim().to_string()).filter(|v| !v.is_empty() && !v.starts_with("--"));
        let value = value.ok_or(format!("{option} needs a value\n{USAGE}"))?;
        if given.iter().any(|(k, _)| k == option) {
            return Err(format!("{option} is given twice\n{USAGE}"));
        }
        given.push((option, value));
    }
    let mut take = |name: &str| given.iter().position(|(k, _)| *k == name).map(|i| given.swap_remove(i).1);
    if !checks {
        let (Some(name), Some(out)) = (take("--name"), take("--out")) else { return Err(USAGE.into()) };
        return Ok(Command::Certificate { name, out: out.into() });
    }
    let server = take("--server").ok_or(format!("the server is needed: --server <the CUCM's name or address>\n{USAGE}"))?;
    let server = server_asked(&server).ok_or("--server: not a server's name or address, with its port if it has one (cucm.example:5061)")?;
    let trust = take("--trust").map(PathBuf::from);
    let line = match (take("--certificate"), take("--line"), take("--user"), take("--device")) {
        (None, None, None, None) => None,
        (Some(certificate), Some(number), Some(user), device) => Some(LineWanted {
            certificate: certificate.into(),
            number: line_asked(&number).ok_or("--line: not a line's number (digits only, a + before them if it has one)")?,
            user: user_asked(&user).ok_or("--user: not a digest user's name")?,
            device: device.map(|d| device_asked(&d).ok_or("--device: not a MAC address (its 12 digits)")).transpose()?,
        }),
        _ => return Err(format!("to register a line, --certificate, --line and --user are needed together\n{USAGE}")),
    };
    Ok(Command::Check(Wanted { server, trust, line, names }))
}

/// `phone certificate`.
fn made(name: &str, out: &Path, say: &mut dyn FnMut(&str)) -> Result<(), String> {
    // Read once: a key can take a second to make.
    let now = now();
    let made = certificate::make(name, out, now)?;
    let until = made.until.saturating_sub(now) / 86_400;
    let lines = [
        format!("certificate: {}, valid for {until} days", made.certificate.display()),
        format!("  SHA-256 {}", made.fingerprint),
        "  this file is public: it is the one to load on the CUCM (docs/phone.md)".into(),
        format!("key: {}", made.key.display()),
        "  this file is a secret: whoever has it can pass for this phone. It never leaves this computer: don't send it, don't load it on the CUCM"
            .into(),
        "  delete it after the trial, and the certificate from the CUCM".into(),
    ];
    lines.iter().for_each(|l| say(l));
    whose(cfg!(unix)).into_iter().for_each(&mut *say);
    say(&format!(
        "next step: set up a test phone on the CUCM as docs/phone.md says (one step interrupts phones: choose when), then quatrelle-cli phone check --server ... --trust ... --certificate {} --line ... --user ...",
        out.display()
    ));
    Ok(())
}

/// Who else may read the key. `alone`: files are made for their owner alone, as on Unix; elsewhere
/// (Windows) one has the permissions of its folder.
fn whose(alone: bool) -> Option<&'static str> {
    // Moved within a disk, a file there keeps the permissions it had.
    (!alone).then_some(
        "  on this system, who can open this folder can read it: unless it is in your own profile, delete both files and make them again there",
    )
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs().try_into().unwrap_or(0))
}

/// `phone check`.
fn checked(wanted: Wanted) -> Result<(), String> {
    let asked = read(wanted)?;
    let (stop, registering) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    // Before the password is typed: whoever leaves then gets their terminal back as it was.
    let (heard, busy) = (stop.clone(), registering.clone());
    on_ctrl_c(move || {
        typed::show_again();
        // First, for a registration that begins just now.
        heard.store(true, Ordering::SeqCst);
        if !busy.load(Ordering::SeqCst) {
            std::process::exit(INTERRUPTED);
        }
        errln("stopping: the line is unregistered first (Ctrl+C again leaves at once, and it may stay registered for two minutes)");
    })?;
    let terminal = std::io::stdin().is_terminal();
    if asked.line.is_some() && !terminal {
        return Err("the digest password is typed at a terminal, and this isn't one; nothing was done".into());
    }
    if asked.names {
        errln("--names: the lines below show names, numbers and addresses; without it they are made to be sent back");
    }
    let mut password = || ask(&mut |l| errln(l), &mut typed::hidden);
    check::run(&asked, &mut Person { password: &mut password, stop, registering }, &mut |l| outln(l)).map(|_| ())
}

/// The files the command line names, read.
fn read(wanted: Wanted) -> Result<Asked, String> {
    let trust = match &wanted.trust {
        None => Trust::Usual,
        Some(at) => {
            let mut bytes = Vec::new();
            let file = std::fs::File::open(at).and_then(|f| f.take(TRUST_MAX + 1).read_to_end(&mut bytes));
            file.map_err(|e| format!("--trust: the file can't be read ({})", e.kind()))?;
            Trust::given(&bytes).map_err(|e| format!("--trust: {e}"))?
        }
    };
    let line = wanted.line.map(|l| {
        let LineWanted { certificate, number, user, device } = l;
        certificate::read(&certificate).map(|certificate| Line { certificate, number, user, device })
    });
    Ok(Asked { server: wanted.server, trust, line: line.transpose()?, names: wanted.names })
}

fn ask(say: &mut dyn FnMut(&str), hidden: &mut dyn FnMut() -> Result<Secret, String>) -> Result<Secret, String> {
    say("The server was recognised. The digest password of this phone's user (it won't show as you type):");
    hidden()
}

#[cfg(test)]
mod tests;
