// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the command line of `phone check`, and of the whole of it against the network crate's
//! CUCM.

use super::*;

fn args(line: &str) -> Vec<String> {
    line.split_whitespace().map(String::from).collect()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quatrelle-cli-phone-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn the_command_line_is_read() {
    let server = |port| Server { host: "cucm.example".into(), port };
    let alone =
        |port, trust: Option<&str>, names| Command::Check(Wanted { server: server(port), trust: trust.map(PathBuf::from), line: None, names });
    assert_eq!(parse(&args("check --server cucm.example")), Ok(alone(5061, None, false)));
    assert_eq!(parse(&args("check --names --trust a.pem --server cucm.example:5071")), Ok(alone(5071, Some("a.pem"), true)));
    let full = "check --server cucm.example --trust a.pem --certificate d --line 2001 --user riley --device SEP02AABBCCDDEE";
    let Ok(Command::Check(w)) = parse(&args(full)) else { panic!() };
    let line = LineWanted { certificate: "d".into(), number: "2001".into(), user: "riley".into(), device: Some("02AABBCCDDEE".into()) };
    assert_eq!(w.line, Some(line));
    assert_eq!(parse(&args("certificate --name a.example --out d")), Ok(Command::Certificate { name: "a.example".into(), out: "d".into() }));
}

#[test]
fn what_is_wrong_is_refused_and_not_repeated() {
    for bad in [
        "",
        "zq",
        "check",
        "check zq",
        "check --zq",
        "check --server",
        "check --server --names",
        "check --server zq/zq",
        "check --server a.example --server zq.example",
        "check --server a.example --line 2001",
        "check --server a.example --certificate zq --line 2001",
        "check --server a.example --device zq",
        "check --server a.example --certificate d --line zq --user u",
        "check --server a.example --certificate d --line 1 --user z:q",
        "check --server a.example --certificate d --line 1 --user u --device zq",
        "check --server a.example --name zq",
        "certificate --name zq",
        "certificate --name zq --out d --names",
    ] {
        let e = parse(&args(bad)).unwrap_err();
        assert!(!e.contains("zq"), "{bad}: {e}");
    }
    for word in ["check --server a.example --password zq", "check --password=zq", "certificate --secret zq"] {
        let e = parse(&args(word)).unwrap_err();
        assert!(e.contains("isn't an argument") && !e.contains("zq"), "{e}");
    }
}

#[test]
fn a_certificate_made_comes_with_what_to_do_of_its_key() {
    let dir = scratch("made");
    let mut lines = Vec::new();
    made("quatrelle-phone.studio.example", &dir, &mut |l| lines.push(l.to_string())).unwrap();
    let said = lines.join("\n");
    for part in [
        "is a secret",
        "never leaves this computer",
        "delete it after the trial",
        "valid for 730 days",
        "quatrelle-phone.pem",
        "quatrelle-phone.key",
        "interrupts phones",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    assert_eq!(said.contains("who can open this folder"), !cfg!(unix), "a file of its owner's alone, or not");
    assert!(whose(true).is_none() && whose(false).is_some_and(|l| l.contains("your own profile")));
    assert!(!said.contains("PRIVATE"));
    assert!(made("quatrelle-phone.studio.example", &dir, &mut |_| {}).unwrap_err().contains("already there"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn files_that_cant_be_read_are_said() {
    let dir = scratch("files");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.pem"), "nothing").unwrap();
    let wanted = |trust: &str| Wanted { server: server_asked("cucm.example").unwrap(), trust: Some(dir.join(trust)), line: None, names: false };
    for (trust, why) in [("none.pem", "can't be read"), ("t.pem", "--trust: ")] {
        assert!(read(wanted(trust)).err().is_some_and(|e| e.contains(why)));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The certificate made, given to the tests' CUCM, and the whole check with it.
fn against_the_sample(names: bool) -> (Vec<String>, (usize, usize)) {
    let dir = scratch(if names { "names" } else { "whole" });
    made("quatrelle-phone.studio.example", &dir, &mut |_| {}).unwrap();
    let Trust::Given(phone) = Trust::given(&std::fs::read(dir.join(certificate::CERTIFICATE)).unwrap()).unwrap() else { panic!() };
    let cucm = quatrelle_net::cucm_sample(phone[0].to_vec());
    let trust = dir.join("CallManager.der");
    std::fs::write(&trust, &cucm.certificate).unwrap();
    let line = format!(
        "check --server 127.0.0.1:{} --trust {} --certificate {} --line {} --user {}",
        cucm.port,
        trust.display(),
        dir.display(),
        cucm.line,
        cucm.user
    );
    let Ok(Command::Check(mut wanted)) = parse(&args(&line)) else { panic!() };
    wanted.names = names;
    let asked = read(wanted).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let (mut lines, mut asked_for) = (Vec::new(), Vec::new());
    let mut password = || ask(&mut |l| asked_for.push(l.to_string()), &mut || Ok(Secret::from(cucm.password)));
    let mut person = Person { password: &mut password, stop: Arc::default(), registering: Arc::default() };
    check::run(&asked, &mut person, &mut |l| lines.push(l.to_string())).unwrap();
    assert_eq!(asked_for.len(), 1);
    for l in &lines {
        assert!(!l.contains(cucm.password));
        for p in cucm.private.iter().filter(|_| !names) {
            assert!(!l.contains(p), "{p:?} in {l:?}");
        }
    }
    (lines, cucm.registered())
}

#[test]
fn the_check_against_the_sample_registers_and_leaves() {
    let (lines, registered) = against_the_sample(false);
    assert!(lines.iter().any(|l| l == "CUCM accepts Quatrelle as an encrypted phone: yes"), "{lines:#?}");
    assert_eq!(registered, (1, 1));
}

/// What the command prints, for the documentation: `cargo test -p quatrelle-cli phone_check_printed
/// -- --ignored --nocapture`.
#[test]
#[ignore = "prints what the check says of the sample"]
fn phone_check_printed() {
    for names in [false, true] {
        against_the_sample(names).0.iter().for_each(|l| outln(l));
        outln("");
    }
}
