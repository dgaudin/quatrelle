// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `quatrelle-cli run`: a password goes only to the account it was given for, a command that
//! needs no server starts no account and asks for nothing, and work that wasn't done is said,
//! with an exit code that isn't 0. Each account's server is a small IMAP server of the test's
//! own, on this computer, that notes every connection and line and refuses every sign-in.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A server that greets, says what it can, refuses every sign-in and notes each line it's sent
/// (`connected` once a connection is made).
fn server() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = heard.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut conn) = conn else { return };
            let log = log.clone();
            std::thread::spawn(move || {
                log.lock().unwrap().push("connected".into());
                let _ = conn.write_all(b"* OK [CAPABILITY IMAP4rev1] ready\r\n");
                let mut lines = BufReader::new(conn.try_clone().unwrap());
                let mut line = String::new();
                while lines.read_line(&mut line).is_ok_and(|n| n > 0) {
                    log.lock().unwrap().push(line.trim_end().to_string());
                    let mut words = line.split_whitespace();
                    let (tag, verb) = (words.next().unwrap_or("*").to_string(), words.next().unwrap_or("").to_ascii_uppercase());
                    let answer = match verb.as_str() {
                        "CAPABILITY" => format!("* CAPABILITY IMAP4rev1\r\n{tag} OK done\r\n"),
                        "LOGIN" | "AUTHENTICATE" => format!("{tag} NO [AUTHENTICATIONFAILED] not here\r\n"),
                        "LOGOUT" => format!("* BYE\r\n{tag} OK bye\r\n"),
                        _ => format!("{tag} BAD not here\r\n"),
                    };
                    if conn.write_all(answer.as_bytes()).is_err() {
                        return;
                    }
                    line.clear();
                }
            });
        }
    });
    (port, heard)
}

struct Ran {
    ok: bool,
    stdout: String,
    stderr: String,
}

/// The CLI on `data`, its input a pipe left open (as in a script), killed after `within`.
fn cli(data: &std::path::Path, args: &[&str], password: Option<&str>, within: Duration) -> Ran {
    let mut c = Command::new(env!("CARGO_BIN_EXE_quatrelle-cli"));
    c.arg("--data").arg(data).args(args).env_remove("QUATRELLE_DATA").env_remove("MAILCRAFT_DATA").env_remove("QUATRELLE_PASSWORD");
    if let Some(p) = password {
        c.env("QUATRELLE_PASSWORD", p);
    }
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let input = child.stdin.take();
    let end = Instant::now() + within;
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > end {
            let _ = child.kill();
            let out = child.wait_with_output().unwrap();
            panic!("still running after {within:?} (reading its input?): {}", String::from_utf8_lossy(&out.stderr));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    Ran { ok: out.status.success(), stdout: String::from_utf8_lossy(&out.stdout).into(), stderr: String::from_utf8_lossy(&out.stderr).into() }
}

/// A data folder with an IMAP account on each of `ports`.
fn accounts(name: &str, ports: &[u16]) -> std::path::PathBuf {
    let data = std::env::temp_dir().join(format!("quatrelle-cli-run-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    for (i, port) in ports.iter().enumerate() {
        let email = format!("person{i}@studio.example");
        let imap = format!("127.0.0.1:{port}");
        let r = cli(
            &data,
            &["add", "--email", &email, "--imap", &imap, "--imap-security", "none", "--smtp", "127.0.0.1:9"],
            None,
            Duration::from_secs(30),
        );
        assert!(r.ok, "{}", r.stderr);
    }
    data
}

fn reached(heard: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    heard.lock().unwrap().clone()
}

/// A command that needs no server (listing the accounts) starts none and asks for no password,
/// with one in the environment or not: every `run` started every account, sent the password to
/// each, and waited for one on its input, without end in a script.
#[test]
fn a_command_that_needs_no_server_reaches_none() {
    let ((p1, h1), (p2, h2)) = (server(), server());
    let data = accounts("local", &[p1, p2]);
    let r = cli(&data, &["run", "account.list"], None, Duration::from_secs(20));
    assert!(r.ok && r.stdout.contains("person0@studio.example"), "{} / {}", r.stdout, r.stderr);
    assert!(!r.stderr.contains("Password for"), "asked: {}", r.stderr);
    let r = cli(&data, &["run", "account.list"], Some("pw-of-person0"), Duration::from_secs(20));
    assert!(r.ok, "{}", r.stderr);
    std::thread::sleep(Duration::from_millis(300));
    assert!(reached(&h1).is_empty() && reached(&h2).is_empty(), "{:?} / {:?}", reached(&h1), reached(&h2));
    let _ = std::fs::remove_dir_all(&data);
}

/// Work for two accounts: the password in the environment is for one account only, so it goes
/// to neither, and with no terminal to ask on the CLI refuses, saying so, without reading its
/// input. With one account, it goes to that one alone; refused there, the work not done is said
/// and the CLI ends in failure.
#[test]
fn a_password_goes_only_to_the_account_it_was_given_for() {
    let ((p1, h1), (p2, h2)) = (server(), server());
    let data = accounts("two", &[p1, p2]);
    let r = cli(&data, &["run", "mail.sync"], Some("pw-of-person0"), Duration::from_secs(30));
    assert!(!r.ok, "{}", r.stderr);
    assert!(r.stderr.contains("QUATRELLE_PASSWORD") && r.stderr.contains("terminal"), "{}", r.stderr);
    std::thread::sleep(Duration::from_millis(300));
    assert!(reached(&h1).is_empty() && reached(&h2).is_empty(), "{:?} / {:?}", reached(&h1), reached(&h2));
    let _ = std::fs::remove_dir_all(&data);

    let ((p3, h3), (_, h4)) = (server(), server());
    let data = accounts("one", &[p3]);
    // No password, and no terminal to ask on: refused, nothing read, nothing reached.
    let r = cli(&data, &["run", "mail.sync"], None, Duration::from_secs(30));
    assert!(!r.ok && r.stderr.contains("terminal"), "{}", r.stderr);
    assert!(reached(&h3).is_empty(), "{:?}", reached(&h3));
    let r = cli(&data, &["run", "mail.sync"], Some("pw-of-person0"), Duration::from_secs(60));
    let seen = reached(&h3);
    assert!(seen.iter().any(|l| l.contains("LOGIN") && l.contains("pw-of-person0")), "{seen:?} / {}", r.stderr);
    assert!(reached(&h4).is_empty());
    assert!(!r.ok, "the sign-in was refused: {}", r.stderr);
    assert!(r.stderr.contains("not done") && r.stderr.contains("sign-in failed"), "{}", r.stderr);
    let _ = std::fs::remove_dir_all(&data);
}

/// What the server keeps (a folder's permissions) needs the account online, and changing them
/// needs them read first in the same session: `run --online` starts the account and waits until
/// it's online, its calendars read, then runs the commands in turn, each one's answer in before
/// the next. Without `--online` the command says how. The server is a fake Exchange of the
/// test's own.
#[test]
fn run_online_reads_then_changes_a_folders_permissions() {
    let ews = quatrelle_net::ews_sample();
    let data = std::env::temp_dir().join(format!("quatrelle-cli-run-online-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    let add = format!(r#"{{"email":"{}","ews":"{}","username":"{}","deferSignIn":true}}"#, ews.email, ews.url, ews.username.replace('\\', "\\\\"));
    let r = cli(&data, &["run", "account.add", &add], None, Duration::from_secs(30));
    assert!(r.ok, "{}", r.stderr);
    let read = r#"{"account":"a1","kind":"calendar","id":"ews:calendar"}"#;
    let set = r#"{"entries":[{"who":{"kind":"default"},"level":"reviewer"}],"confirm":true}"#;
    let r = cli(
        &data,
        &["run", "--online", "a1", "folder.permissions", read, "folder.setPermissions", set],
        Some(ews.password),
        Duration::from_secs(150),
    );
    assert!(r.ok, "{} / {}", r.stdout, r.stderr);
    assert!(r.stderr.contains("a1 is online"), "{}", r.stderr);
    let written = ews.permissions_written();
    assert!(written.iter().any(|x| x.contains("Reviewer")), "written: {written:?} / {}", r.stderr);
    // Without --online, the account offline as every run starts: refused, saying how.
    let r = cli(&data, &["run", "folder.permissions", read], Some(ews.password), Duration::from_secs(30));
    assert!(!r.ok && r.stderr.contains("connect first") && r.stderr.contains("--online"), "{}", r.stderr);
    let _ = std::fs::remove_dir_all(&data);
}

/// A sync of a fake Exchange brings two messages of a supplier, downloaded ahead as Cached
/// Exchange Mode keeps new mail and never opened: the second, asking to pay a new bank account
/// number, is a finding of the fraud watch, kept for the next run to report.
#[test]
fn a_sync_that_brings_a_changed_bank_account_number_reports_it() {
    let ews = quatrelle_net::ews_sample();
    let now = i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()).unwrap();
    let supplier = |id: &str, text: &str| {
        format!(
            "From: Billing <billing@supplier.example>\r\nTo: riley@contoso.example\r\nSubject: Coordonnées\r\nMessage-ID: <{id}@supplier.example>\r\n\
             Content-Type: text/plain; charset=utf-8\r\n\r\n{text}\r\n"
        )
    };
    ews.deliver(supplier("rib1", "Nos coordonnées : DE89 3704 0044 0532 0130 00").as_bytes(), now - 7200);
    let change = "Suite à un changement de coordonnées bancaires, merci de prendre en compte ce nouveau RIB : GB82 WEST 1234 5698 7654 32";
    ews.deliver(supplier("rib2", change).as_bytes(), now - 3600);
    let data = std::env::temp_dir().join(format!("quatrelle-cli-fraud-sync-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    let add = format!(r#"{{"email":"{}","ews":"{}","username":"{}","deferSignIn":true}}"#, ews.email, ews.url, ews.username.replace('\\', "\\\\"));
    let r = cli(&data, &["run", "account.add", &add], None, Duration::from_secs(30));
    assert!(r.ok, "{}", r.stderr);
    let r = cli(&data, &["sync"], Some(ews.password), Duration::from_secs(150));
    assert!(r.ok, "{} / {}", r.stdout, r.stderr);
    let r = cli(&data, &["run", "security.fraud.report", r#"{"account":"a1"}"#], None, Duration::from_secs(30));
    assert!(r.ok, "{}", r.stderr);
    let report: serde_json::Value = serde_json::from_str(&r.stdout).unwrap();
    let findings = report["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "{report}");
    assert_eq!(findings[0]["kind"], "newBankDetails");
    assert_eq!(findings[0]["asked"], true);
    assert_eq!(findings[0]["severity"], "critical");
    let _ = std::fs::remove_dir_all(&data);
}

/// An OpenID Connect account (the organisation's own sign-in page) can be kept in the data
/// folder, but `sync` on it stops with words and never asks for a password, never tries one:
/// the OIDC sign-in is the app's, not the CLI's, in this version.
#[test]
fn the_cli_says_an_oidc_account_needs_the_app() {
    let data = std::env::temp_dir().join(format!("quatrelle-cli-run-oidc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    let mut c = quatrelle_engine::model::AccountConfig::guess("ana@example.org");
    c.id = "a1".into();
    c.ews = Some("https://mail.example.org/EWS/Exchange.asmx".into());
    c.oauth = Some("oidc".into());
    c.oidc_issuer = Some("https://auth.example.org/realms/mail".into());
    c.oidc_client_id = Some("quatrelle".into());
    std::fs::write(data.join("accounts.json"), serde_json::to_string(&vec![c]).unwrap()).unwrap();
    // Even with a password in the environment: no password is asked or tried on an OIDC account.
    let r = cli(&data, &["run", "mail.sync"], Some("pw-of-ana"), Duration::from_secs(30));
    assert!(!r.ok, "{}", r.stderr);
    assert!(r.stderr.contains("organisation's own page") && r.stderr.contains("run this in the app"), "{}", r.stderr);
    assert!(!r.stderr.contains("Password for"), "no password asked: {}", r.stderr);
    let _ = std::fs::remove_dir_all(&data);
}

/// An account that signs in with this computer's session: `run` and `sync` ask for no password,
/// and one in the environment isn't tried for it, nor kept from the one account that needs it.
/// (Its address answers on no port: the ticket is never asked for.)
#[test]
fn an_account_on_the_computers_session_asks_for_no_password() {
    let (port, heard) = server();
    let data = accounts("session", &[port]);
    let file = data.join("accounts.json");
    let mut kept: Vec<quatrelle_engine::model::AccountConfig> = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let mut c = quatrelle_engine::model::AccountConfig::guess("ana@example.org");
    c.id = "a9".into();
    c.ews = Some("https://127.0.0.1:9/EWS/Exchange.asmx".into());
    c.kerberos = Some(quatrelle_engine::model::addr::kerberos::KerberosConfig { session: true, ..Default::default() }.checked());
    kept.push(c);
    std::fs::write(&file, serde_json::to_string(&kept).unwrap()).unwrap();

    // No password and no terminal: only the other account is said to need one.
    let r = cli(&data, &["run", "mail.sync"], None, Duration::from_secs(60));
    assert!(!r.ok, "{}", r.stderr);
    assert!(!r.stderr.contains("a9: no password") && !r.stderr.contains("Password for"), "{}", r.stderr);
    assert!(reached(&heard).is_empty(), "nothing to sign in with: {:?}", reached(&heard));
    // One in the environment is the other account's, though two are started.
    let r = cli(&data, &["run", "mail.sync"], Some("pw-of-person0"), Duration::from_secs(60));
    assert!(!r.stderr.contains("only when one account is started"), "{}", r.stderr);
    assert!(reached(&heard).iter().any(|l| l.contains("pw-of-person0")), "{:?} {}", reached(&heard), r.stderr);
    // `sync` on it: tried without a password.
    let r = cli(&data, &["sync", "--account", "a9", "--timeout", "3"], None, Duration::from_secs(60));
    assert!(!r.ok && !r.stderr.contains("Password for"), "{}", r.stderr);
    let _ = std::fs::remove_dir_all(&data);
}

/// Someone else's calendar opened from the command line (Outlook's Open Shared Calendar): read
/// from the server at once, listed with its appointments, read-only as its owner shares it; kept
/// for the next run, and read again by the next sync. The server is a fake Exchange of the test's
/// own.
#[test]
fn a_shared_calendar_opened_from_the_cli_is_read_at_once_and_kept() {
    let ews = quatrelle_net::ews_sample();
    let now = i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()).unwrap();
    let tomorrow = now - now.rem_euclid(3600) + 86_400;
    ews.put_in_calendar_of("ana@contoso.example", "Budget review", tomorrow, tomorrow + 3600);
    let data = std::env::temp_dir().join(format!("quatrelle-cli-shared-calendar-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    let add = format!(r#"{{"email":"{}","ews":"{}","username":"{}","deferSignIn":true}}"#, ews.email, ews.url, ews.username.replace('\\', "\\\\"));
    let r = cli(&data, &["run", "account.add", &add], None, Duration::from_secs(30));
    assert!(r.ok, "{}", r.stderr);
    let open = r#"{"account":"a1","email":"ana@contoso.example"}"#;
    let r = cli(&data, &["run", "--online", "a1", "calendar.openShared", open], Some(ews.password), Duration::from_secs(150));
    assert!(r.ok, "{} / {}", r.stdout, r.stderr);
    assert!(r.stdout.contains("shared:ana@contoso.example"), "{}", r.stdout);
    // The next run, offline: the calendar is listed, with Ana's appointment.
    let events = |data: &std::path::Path| {
        let span = format!(r#"{{"from":"{}","to":"{}"}}"#, tomorrow - 86_400, tomorrow + 86_400);
        let r = cli(data, &["run", "calendar.events", &span], None, Duration::from_secs(30));
        assert!(r.ok, "{}", r.stderr);
        r.stdout
    };
    let listed = events(&data);
    assert!(listed.contains("Budget review") && listed.contains("shared:ana@contoso.example"), "{listed}");
    let show = r#"{"account":"a1","calendar":"shared:ana@contoso.example","shown":true}"#;
    let r = cli(&data, &["run", "calendar.show", show], None, Duration::from_secs(30));
    assert!(r.ok, "{} / {}", r.stdout, r.stderr);
    // Changed on the server: the next sync reads it again.
    ews.put_in_calendar_of("ana@contoso.example", "Site visit", tomorrow + 7200, tomorrow + 10_800);
    let r = cli(&data, &["sync"], Some(ews.password), Duration::from_secs(150));
    assert!(r.ok, "{} / {}", r.stdout, r.stderr);
    let listed = events(&data);
    assert!(listed.contains("Site visit"), "{listed}");
    let _ = std::fs::remove_dir_all(&data);
}

/// A rule of Quatrelle's deleted on the server by another program, then changed here with
/// `rules.set` (its old id still in the list): made anew with what it says now, never written
/// over the id that's gone (refused) nor brought back with its old content; the list here then
/// has what the server runs. The server is a fake Exchange of the test's own.
#[test]
fn a_rule_deleted_elsewhere_then_changed_here_is_made_anew_as_it_now_reads() {
    let ews = quatrelle_net::ews_sample();
    let data = std::env::temp_dir().join(format!("quatrelle-cli-rule-gone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    let add = format!(r#"{{"email":"{}","ews":"{}","username":"{}","deferSignIn":true}}"#, ews.email, ews.url, ews.username.replace('\\', "\\\\"));
    let r = cli(&data, &["run", "account.add", &add], None, Duration::from_secs(30));
    assert!(r.ok, "{}", r.stderr);
    let rules = |word: &str, id: Option<&str>| {
        let rule = serde_json::json!({
            "name": "Invoices", "enabled": true, "account": "a1", "server": true, "remoteId": id,
            "conditions": [{"if": "subject", "value": word}], "actions": [{"do": "markRead"}],
        });
        serde_json::json!({ "rules": [rule] }).to_string()
    };
    let set = |rules: &str| cli(&data, &["run", "--online", "a1", "rules.set", rules], Some(ews.password), Duration::from_secs(150));
    let r = set(&rules("invoice", None));
    assert!(r.ok, "{} / {}", r.stdout, r.stderr);
    let made = ews.rules();
    assert_eq!(made.len(), 1, "{made:?} / {}", r.stderr);
    let old = made[0].0.clone();
    // Deleted elsewhere; changed here, with the id it had.
    ews.delete_rule(&old);
    let r = set(&rules("invoice due", Some(&old)));
    assert!(r.ok, "{} / {}", r.stdout, r.stderr);
    let now = ews.rules();
    assert_eq!(now.len(), 1, "made once, the old one not back: {now:?} / {}", r.stderr);
    let (id, name, conditions) = &now[0];
    assert!(name == "Invoices" && id != &old && conditions.contains("invoice due"), "{now:?}");
    // What the list here says is what the server runs.
    let r = cli(&data, &["run", "rules.list"], None, Duration::from_secs(30));
    assert!(r.ok, "{}", r.stderr);
    let listed: serde_json::Value = serde_json::from_str(&r.stdout).unwrap();
    let ours: Vec<&serde_json::Value> = listed.as_array().map(|a| a.iter().collect()).unwrap_or_default();
    assert_eq!(ours.len(), 1, "{listed}");
    assert_eq!(ours[0]["remoteId"], serde_json::json!(id), "{listed}");
    assert!(ours[0]["conditions"].to_string().contains("invoice due"), "{listed}");
    let _ = std::fs::remove_dir_all(&data);
}

/// A POP account's mail is on this computer alone: a message moved by a command is filed in the folder it goes
/// to, its marks and its source with it, as the app does it. It left its folder, and was in none. One that
/// can't be moved is said, and stays.
#[test]
fn a_pop_message_moved_from_the_cli_is_kept() {
    use quatrelle_engine::store::Store;
    let data = std::env::temp_dir().join(format!("quatrelle-cli-pop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    let within = Duration::from_secs(30);
    let opened = || Store::open_packed(&data, data.join("Quatrelle Files")).unwrap();
    let add = r#"{"email":"person@pop.example","pop":true,"popHost":"127.0.0.1","popPort":9,"popSecurity":"none","deferSignIn":true}"#;
    let r = cli(&data, &["run", "account.add", add], None, within);
    assert!(r.ok, "{}", r.stderr);
    let raw = |n: &str| format!("From: ana@x.example\r\nSubject: {n}\r\nMessage-ID: <{n}@x>\r\n\r\nThis is {n}\r\n").into_bytes();
    let keys: Vec<String> = {
        let store = opened();
        quatrelle_net::pop::folders(&store, "a1").unwrap();
        let file = |n: &str| quatrelle_net::pop::file_locally(&store, "a1", "INBOX", &raw(n), Default::default(), 1).unwrap().to_id();
        ["One", "Two"].into_iter().map(file).collect()
    };
    let open = |k: &str| format!(r#"{{"key":"{k}"}}"#);
    let trash = r#"{"folder":"Deleted Items"}"#;
    let r = cli(&data, &["run", "list.open", &open(&keys[0]), "mail.flag", r#"{"on":true}"#, "mail.move", trash], None, within);
    assert!(r.ok, "{} / {}", r.stdout, r.stderr);
    let listed = |folder: &str| {
        let store = opened();
        let list = store.load_folder("a1", folder).unwrap().messages;
        list.into_iter().map(|m| (m.subject.clone(), m.flags.flagged, store.read_body(&m.key) == Some(raw(&m.subject)))).collect::<Vec<_>>()
    };
    assert_eq!(listed("INBOX"), [("Two".to_string(), false, true)]);
    assert_eq!(listed("Deleted Items"), [("One".to_string(), true, true)], "filed there, marked, with its source");
    assert!(!r.stderr.contains("queued for the server"), "nothing to send: {}", r.stderr);

    // The folder it goes to can't take one more (its last number is given): refused, said, and it stays.
    {
        let store = opened();
        let mut full = store.load_folder("a1", "Deleted Items").unwrap();
        full.uid_next = u32::MAX;
        store.save_folder("a1", "Deleted Items", &full).unwrap();
    }
    let r = cli(&data, &["run", "list.open", &open(&keys[1]), "mail.move", trash], None, within);
    assert!(!r.ok && r.stderr.contains("couldn't be kept"), "{} / {}", r.stdout, r.stderr);
    assert_eq!(listed("INBOX"), [("Two".to_string(), false, true)]);
    let _ = std::fs::remove_dir_all(&data);
}
