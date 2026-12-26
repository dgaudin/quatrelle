// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Tests of the ManageSieve client and of the scripts it writes, against a small server.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use super::*;

/// Gmail keeps no ManageSieve and its port drops what it's sent: reading the rules waited
/// 29 s for the connect timeout, and the first sync's folders behind it. It isn't tried.
#[test]
fn a_service_known_to_keep_no_managesieve_is_not_tried() {
    let gmail = ServerConfig { host: "imap.gmail.com".into(), port: 993, security: Security::Tls };
    let at = std::time::Instant::now();
    let refused = Client::connect(&gmail, PORT).err();
    assert!(at.elapsed() < std::time::Duration::from_secs(1), "{:?}", at.elapsed());
    assert!(
        matches!(&refused, Some(NetError::Io(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused && e.to_string().contains("keeps no ManageSieve")),
        "{refused:?}"
    );
}

#[test]
fn scripts() {
    let v = Vacation {
        enabled: true,
        subject: "Away \"now\"".into(),
        text: "Back on Monday.\nZoe".into(),
        from: Some("2026-10-15".into()),
        until: None,
        ..Default::default()
    };
    let s = script(&Settings { vacation: v.clone(), ..Default::default() }, Some("filters"), &[]);
    assert!(s.starts_with(MARK));
    assert!(s.contains(r#"require ["vacation", "include", "date", "relational"];"#), "{s}");
    assert!(s.contains("include :personal \"filters\";"));
    assert!(s.contains(r#"if allof(currentdate :value "ge" "date" "2026-10-15", not anyof(exists "list-id""#), "{s}");
    assert!(
        s.contains(
            r#":subject "Away \"now\"" "Back on Monday.
Zoe";"#
        ),
        "{s}"
    );
    assert_eq!(read_script(&s), Some(v.clone()));
    assert_eq!(read_previous(&s).as_deref(), Some("filters"));
    let off = script(&Settings { vacation: Vacation { enabled: false, ..v }, ..Default::default() }, None, &[]);
    assert!(!off.contains("vacation :days"), "off: no action");
    assert_eq!(read_script("require \"vacation\";"), None);
    // Settings never break out of the comment line.
    let evil = Vacation { enabled: true, subject: "x\r\nrequire \"fileinto\";".into(), text: "t".into(), ..Default::default() };
    assert_eq!(
        script(&Settings { vacation: evil, ..Default::default() }, None, &[]).lines().next().unwrap().matches("require").count(),
        1,
        "still one comment line"
    );
}

/// A rule marked for the server becomes Sieve: its conditions as tests (any or all), its
/// actions as fileinto/addflag/stop, and what Sieve can't look at is left out.
#[test]
fn rules_become_sieve() {
    let rule = Rule {
        name: "Invoices".into(),
        enabled: true,
        account: Some("a1".into()),
        conditions: vec![Condition::From("billing@x.example".into()), Condition::Subject("invoice".into())],
        match_all: true,
        actions: vec![RuleAction::MoveTo("INBOX/Invoices".into()), RuleAction::MarkRead, RuleAction::Categorize("Work".into())],
        stop: true,
        server: true,
        remote_id: None,
        priority: None,
        refused: None,
        ..Default::default()
    };
    let categories = vec![("Work".to_string(), "$label2".to_string())];
    // The script is written with CRLF; the blocks below are read as written.
    let crlf = |s: String| s.replace("\r\n", "\n");
    let s = crlf(script(&Settings { rules: vec![rule.clone()], categories: categories.clone(), ..Default::default() }, None, &[]));
    assert!(s.contains(r#"require ["fileinto", "imap4flags"];"#), "{s}");
    assert!(
        s.contains(
            r#"if allof(header :contains "from" "billing@x.example", header :contains "subject" "invoice") {
    addflag "\\Seen";
    addflag "$label2";
    fileinto "INBOX/Invoices";
    stop;
}"#
        ),
        "{s}"
    );
    assert_eq!(read_rules(&s), vec![rule.clone()]);
    assert_eq!(read_script(&s), Some(Vacation::default()));
    // Any of the conditions, and the flag/pin actions Sieve knows with imap4flags.
    let any = Rule {
        conditions: vec![Condition::To("ann@x.example".into()), Condition::AnyText("urgent".into())],
        match_all: false,
        actions: vec![RuleAction::Flag, RuleAction::Pin],
        ..rule.clone()
    };
    let s = crlf(script(&Settings { rules: vec![any], ..Default::default() }, None, &[]));
    assert!(
        s.contains(
            r#"if anyof(header :contains ["to", "cc"] "ann@x.example", header :contains ["subject", "from", "to", "cc"] "urgent") {
    addflag "\\Flagged";
    addflag "$Pinned";
    stop;
}"#
        ),
        "{s}"
    );
    // A rule with nothing to match (an empty text) would match every message: left out.
    let empty = Rule { conditions: vec![Condition::From("  ".into())], actions: vec![RuleAction::MarkRead], stop: false, ..rule.clone() };
    let s = crlf(script(&Settings { rules: vec![empty], ..Default::default() }, None, &[]));
    assert!(!s.contains("if "), "{s}");
    // A move into another account: the server can't, and the rule without it would do something
    // else (marked read and left in the Inbox): not written at all.
    let across = RuleAction::MoveToAccount { account: "a2".into(), folder: "INBOX/Invoices".into() };
    let across = Rule { actions: vec![RuleAction::MarkRead, across], ..rule.clone() };
    assert!(!across.sieve_ready() && !across.server_ready());
    let s = crlf(script(&Settings { rules: vec![across], ..Default::default() }, None, &[]));
    assert!(!s.contains("if ") && !s.contains("fileinto"), "{s}");
    // What Sieve can't see (attachments, newsletters) is never sent.
    assert!(!Rule { conditions: vec![Condition::HasAttachment], actions: vec![], ..rule.clone() }.sieve_ready());
    assert!(!Rule { conditions: vec![Condition::Bulk], actions: vec![], ..rule.clone() }.sieve_ready());
    assert!(rule.sieve_ready() && rule.server_ready(), "both can take it");
    let any_text = Rule { conditions: vec![Condition::AnyText("x".into())], actions: vec![RuleAction::MarkRead], ..rule.clone() };
    assert!(any_text.sieve_ready() && !any_text.server_ready(), "Exchange can't look in every header, Sieve can");
    // A mailing list by its List-Id (issue #288) is a header test Sieve can run; Exchange can't.
    let list =
        Rule { conditions: vec![Condition::ListId("debian-devel.lists.debian.org".into())], actions: vec![RuleAction::MarkRead], ..rule.clone() };
    assert!(list.sieve_ready() && !list.server_ready());
    let s = crlf(script(&Settings { rules: vec![list], ..Default::default() }, None, &[]));
    assert!(s.contains(r#"if header :contains "list-id" "debian-devel.lists.debian.org" {"#), "{s}");
    // The automatic replies and the rules live in the same script, both kept.
    let v = Vacation { enabled: true, text: "Away".into(), ..Default::default() };
    let s = crlf(script(&Settings { vacation: v.clone(), rules: vec![rule.clone()], categories }, Some("filters"), &[]));
    assert!(s.contains(r#"require ["vacation", "include", "fileinto", "imap4flags"];"#), "{s}");
    assert_eq!(read_script(&s), Some(v));
    assert_eq!(read_rules(&s), vec![rule]);
    assert!(s.find("fileinto").unwrap() < s.find("include :personal").unwrap(), "our rules first, then the user's own");
}

/// A script the user wrote is read as the rules it holds: each `if` block one rule, in
/// Quatrelle's terms when every part of it can be said there, not runnable when it can't (a
/// body test), and said in the summary either way.
#[test]
fn a_foreign_script_is_parsed_as_rules() {
    let script = r#"require ["fileinto", "imap4flags"];
# the user's own filters
if header :contains "subject" "invoice" {
    fileinto "INBOX/Archives";
    addflag "\\Seen";
    stop;
}
if anyof(header :contains "from" ["a@x.example", "b@x.example"], header :contains ["to", "cc"] "team@x.example") {
    addflag "\\Flagged";
} elsif header :contains "subject" "news" {
    addflag "$Pinned";
}
if body :contains "viagra" {
    discard;
}
"#;
    let rules = parse_rules("a1", "filters", script, true, &[]);
    assert_eq!(rules.len(), 4, "{rules:?}");
    let r0 = &rules[0];
    assert_eq!(r0.id, "sieve:filters#0");
    assert_eq!(r0.name, "filters #0");
    assert_eq!(r0.account, "a1");
    assert!(r0.enabled);
    assert!(r0.runnable, "{r0:?}");
    let rule = r0.rule.as_ref().expect("runnable");
    assert_eq!(rule.conditions, vec![Condition::Subject("invoice".into())]);
    assert!(rule.match_all);
    assert_eq!(rule.actions, vec![RuleAction::MoveTo(utf7::encode("INBOX/Archives")), RuleAction::MarkRead]);
    assert!(rule.stop);
    assert_eq!(rule.remote_id.as_deref(), Some("sieve:filters#0"));
    assert_eq!(
        r0.summary,
        RuleSummary {
            when: RulePart::Field { field: HeaderField::Subject, values: vec!["invoice".into()], list: false },
            then: vec![RulePart::FileInto("INBOX/Archives".into()), RulePart::MarkRead],
            stop: true,
        },
        "{r0:?}"
    );
    // anyof: any one condition matches; a list of values is the "one of these" condition.
    let r1 = &rules[1];
    assert!(r1.runnable, "{r1:?}");
    let rule = r1.rule.as_ref().expect("runnable");
    assert!(!rule.match_all);
    assert_eq!(rule.conditions, vec![Condition::FromAny(vec!["a@x.example".into(), "b@x.example".into()]), Condition::To("team@x.example".into())]);
    assert_eq!(rule.actions, vec![RuleAction::Flag]);
    assert!(!rule.stop);
    // The elsif block is an entry of its own.
    let r2 = &rules[2];
    assert_eq!(r2.id, "sieve:filters#2");
    assert_eq!(r2.rule.as_ref().map(|r| r.actions.clone()), Some(vec![RuleAction::Pin]));
    // A body test Quatrelle can't say: not runnable, no rule, but the summary says what it was.
    let r3 = &rules[3];
    assert!(!r3.runnable);
    assert!(r3.rule.is_none());
    assert!(matches!(&r3.summary.when, RulePart::Word(w) if w == "body"), "{:?}", r3.summary.when);
    assert!(r3.summary.then.contains(&RulePart::Delete), "{:?}", r3.summary.then);
    // A script that isn't the active one lists its rules as off.
    assert!(!parse_rules("a1", "filters", script, false, &[])[0].enabled);
    // A script with no `if` in it parses to nothing (the caller keeps it as one entry).
    assert!(parse_rules("a1", "filters", "require \"fileinto\";\r\nvacation :days 1 \"away\";\r\n", true, &[]).is_empty());
}

/// What Quatrelle writes parses back to the same rules — the folder path back in modified
/// UTF-7, a category by its keyword — so a script of ours read as a foreign one is its rule.
#[test]
fn a_written_script_parses_back_to_the_same_rules() {
    let categories = vec![("Work".to_string(), "$label2".to_string())];
    let base = Rule {
        name: "Invoices".into(),
        enabled: true,
        account: Some("a1".into()),
        conditions: Vec::new(),
        match_all: true,
        actions: Vec::new(),
        stop: false,
        server: true,
        remote_id: None,
        priority: None,
        refused: None,
        ..Default::default()
    };
    let rules = vec![
        Rule {
            conditions: vec![Condition::From("billing@x.example".into()), Condition::Subject("invoice".into())],
            actions: vec![RuleAction::MoveTo(utf7::encode("INBOX/Factures é")), RuleAction::MarkRead, RuleAction::Categorize("Work".into())],
            stop: true,
            ..base.clone()
        },
        Rule {
            name: "Urgent".into(),
            conditions: vec![Condition::ToAny(vec!["ann@x.example".into()]), Condition::AnyText("urgent".into())],
            match_all: false,
            actions: vec![RuleAction::Flag, RuleAction::Pin],
            ..base
        },
    ];
    let s = script(&Settings { rules: rules.clone(), categories: categories.clone(), ..Default::default() }, None, &[]);
    let back = parse_rules("a1", SCRIPT, &s, true, &categories);
    assert_eq!(back.len(), 2, "{back:?}");
    for (b, r) in back.iter().zip(&rules) {
        assert!(b.runnable, "{b:?}");
        let got = b.rule.as_ref().expect("runnable");
        assert_eq!(&got.conditions, &r.conditions, "{}", b.name);
        assert_eq!(got.match_all, r.match_all, "{}", b.name);
        // The marks come first in the script, whatever the rule's order.
        let (marks, rest): (Vec<_>, Vec<_>) = r.actions.iter().cloned().partition(|a| !matches!(a, RuleAction::MoveTo(_)));
        assert_eq!(got.actions, [marks, rest].concat(), "{}", b.name);
        assert_eq!(got.stop, r.stop, "{}", b.name);
    }
}

/// A hostile script can't make the parser work without bound: tokens are capped, nesting too.
#[test]
fn a_hostile_script_is_capped() {
    let deep = format!("if {} {{ keep; }}", "allof(".repeat(5000) + &")".repeat(5000));
    assert!(parse_rules("a1", "x", &deep, true, &[])[0].rule.is_none());
    let huge = format!("if header :contains \"subject\" \"{}\" {{ discard; }}", "x".repeat(10 << 20));
    assert!(parse_rules("a1", "x", &huge, true, &[])[0].rule.is_some(), "one long string is fine when it came in");
    let many = "if true { keep; }\n".repeat(100_000);
    assert_eq!(parse_rules("a1", "x", &many, true, &[]).len(), 1_000, "the rules are capped (MAX_PARSE_RULES)");
}

/// The `if` and its `elsif`/`else` blocks count together against the same cap: a hostile chain
/// of them can't make the parser work without bound either.
#[test]
fn the_elsif_chain_is_capped_like_the_ifs() {
    let mut s = String::from(r#"if header :contains "subject" "x" { discard; }"#);
    for _ in 0..5_000 {
        s.push_str(r#" elsif header :contains "from" "y" { discard; }"#);
    }
    s.push_str(r#" else { discard; }"#);
    assert_eq!(parse_rules("a1", "x", &s, true, &[]).len(), 1_000, "the if and its elsif/else are capped together (MAX_PARSE_RULES)");
}

/// A `header` test without an option is `:is`, an exact match (RFC 5228): it isn't "contains",
/// so the rule isn't run here as one. Any option but `:contains` makes it not runnable too.
#[test]
fn a_header_test_without_contains_is_not_a_contains_rule() {
    for test in [
        r#"header "subject" "a""#,
        r#"header :is "subject" "a""#,
        r#"header :matches "subject" "a*""#,
        r#"header :regex "subject" "a.*""#,
        r#"header :comparator "i;octet" :contains "subject" "x""#,
        r#"header :contains :comparator "i;octet" "subject" "x""#,
    ] {
        let s = format!("if {test} {{ discard; }}");
        let rules = parse_rules("a1", "x", &s, true, &[]);
        assert!(!rules[0].runnable && rules[0].rule.is_none(), "{test}: {:?}", rules[0]);
    }
    let rules = parse_rules("a1", "x", r#"if header :contains "subject" "a" { discard; }"#, true, &[]);
    assert!(rules[0].runnable, "{:?}", rules[0]);
}

/// A rule that nests `anyof` inside `allof` (or the other way) can't be run here: running is one
/// list of conditions, all or any, and flattening only works inside the same combinator.
#[test]
fn a_mixed_allof_anyof_rule_is_not_runnable() {
    let mixed =
        r#"if allof(header :contains "subject" "a", anyof(header :contains "from" "x", header :contains "subject" "z")) { addflag "\\Flagged"; }"#;
    let rules = parse_rules("a1", "x", mixed, true, &[]);
    assert_eq!(rules.len(), 1, "{rules:?}");
    assert!(!rules[0].runnable, "{rules:?}");
    assert!(rules[0].rule.is_none(), "{rules:?}");
    assert!(matches!(&rules[0].summary.when, RulePart::All(v) if v.len() == 2), "it still says what it was: {:?}", rules[0].summary);
    // The same combinator inside the same combinator flattens, and runs.
    let same =
        r#"if allof(allof(header :contains "subject" "a", header :contains "from" "x"), header :contains "subject" "b") { addflag "\\Flagged"; }"#;
    let rules = parse_rules("a1", "x", same, true, &[]);
    assert!(rules[0].runnable, "{rules:?}");
    let rule = rules[0].rule.as_ref().expect("runnable");
    assert!(rule.match_all);
    assert_eq!(rule.conditions.len(), 3, "{rule:?}");
}

/// IMAP flags are case-insensitive: `\seen` marks as read the same as `\Seen`, `\FLAGGED` flags.
#[test]
fn flag_keywords_are_case_insensitive() {
    for (kw, action) in [(r#"\\seen"#, RuleAction::MarkRead), (r#"\\FLAGGED"#, RuleAction::Flag), (r#"\\sEeN"#, RuleAction::MarkRead)] {
        let s = format!(r#"if header :contains "subject" "x" {{ addflag "{kw}"; }}"#);
        let rules = parse_rules("a1", "x", &s, true, &[]);
        assert_eq!(rules[0].rule.as_ref().map(|r| r.actions.clone()), Some(vec![action.clone()]), "{kw}: {rules:?}");
    }
}

/// What a script puts in a value is made safe to keep and show: control characters and bidi
/// overrides are out (they would only serve to spoof what's shown), the value is capped, and
/// the summary too.
#[test]
fn script_values_are_cleaned_and_the_summary_is_capped() {
    let bad = ['\u{202E}', '\u{0007}', '\u{2066}', '\u{202A}'];
    let is_spoof = |c: char| c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    let value = format!("ab\u{202E}cd\u{0007}ef{}", "x".repeat(600));
    let s = format!(r#"if header :contains "subject" "{value}" {{ addflag "\\Flagged"; }}"#);
    let rules = parse_rules("a1", "x", &s, true, &[]);
    let r = &rules[0];
    assert!(r.runnable, "{r:?}");
    let rule = r.rule.as_ref().expect("runnable");
    let Condition::Subject(got) = &rule.conditions[0] else { panic!("{:?}", rule.conditions) };
    assert!(!got.chars().any(is_spoof), "{got:?}");
    assert_eq!(got.chars().count(), 200, "the value is capped: {got:?}");
    assert!(!bad.iter().any(|c| got.contains(*c)));
    // The summary is structured now: its values are the cleaned, capped ones.
    let RulePart::Field { values, .. } = &r.summary.when else { panic!("{:?}", r.summary) };
    assert!(!values[0].chars().any(is_spoof), "the summary's value is clean: {:?}", values[0]);
    assert_eq!(values[0].chars().count(), 200, "capped: {:?}", values[0]);
    // And its parts count is capped as the old text was: 30 actions stay 24 parts and a "…".
    let many =
        format!("if header :contains \"subject\" \"x\" {{ {} }}", (0..30).map(|i| format!("addflag \"\\K{i}\";")).collect::<Vec<_>>().join(" "));
    let rules = parse_rules("a1", "x", &many, true, &[]);
    assert_eq!(rules[0].summary.then.len(), 25, "{:?}", rules[0].summary.then);
    assert!(matches!(rules[0].summary.then.last(), Some(RulePart::Word(w)) if w == "…"));
    // The script's own name is cleaned where it's shown, but the id keeps it as the server has it.
    let s = "if header :contains \"subject\" \"x\" { addflag \"\\\\Flagged\"; }";
    let rules = parse_rules("a1", "evil\u{202E}script", s, true, &[]);
    assert_eq!(rules[0].id, "sieve:evil\u{202E}script#0", "the id goes back to the server as it is");
    assert!(!rules[0].name.chars().any(is_spoof), "the name shown is clean: {}", rules[0].name);
}

/// A ManageSieve server for tests: scripts in memory, one connection at a time.
#[derive(Default)]
pub(crate) struct Fake {
    pub scripts: Vec<(String, String)>,
    pub active: Option<String>,
    pub sieve: &'static str,
    pub log: Vec<String>,
    /// Scripts `LISTSCRIPTS` names but `GETSCRIPT` refuses (as a server may, or past a cap).
    pub refuse: Vec<String>,
}

pub(crate) fn serve(fake: Fake) -> (u16, Arc<Mutex<Fake>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let st = Arc::new(Mutex::new(fake));
    let shared = st.clone();
    std::thread::spawn(move || {
        for conn in l.incoming() {
            let Ok(mut s) = conn else { continue };
            let mut r = BufReader::new(s.try_clone().unwrap());
            let caps = |s: &mut std::net::TcpStream, sieve: &str| {
                let _ = write!(
                    s,
                    "\"IMPLEMENTATION\" \"Fake\"\r\n\"SASL\" \"PLAIN XOAUTH2\"\r\n\"SIEVE\" \"{sieve}\"\r\n\"VERSION\" \"1.0\"\r\nOK \"ready\"\r\n"
                );
            };
            caps(&mut s, shared.lock().unwrap().sieve);
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                let mut f = shared.lock().unwrap();
                f.log.push(line.trim_end().to_string());
                let arg = |n: usize| line.split('"').nth(n).unwrap_or("").to_string();
                let up = line.to_ascii_uppercase();
                if up.starts_with("AUTHENTICATE") {
                    let good = if up.contains("\"XOAUTH2\"") {
                        format!("\"{}\"", crate::imap::base64(b"user=me@studio.example\x01auth=Bearer token\x01\x01"))
                    } else {
                        crate::imap::base64(b"\0me@studio.example\0pw")
                    };
                    let _ = s.write_all(if line.contains(&good) { b"OK\r\n" as &[u8] } else { b"NO \"wrong password\"\r\n" });
                } else if up.starts_with("LISTSCRIPTS") {
                    for (n, _) in &f.scripts {
                        let act = if f.active.as_deref() == Some(n.as_str()) { " ACTIVE" } else { "" };
                        let _ = write!(s, "\"{n}\"{act}\r\n");
                    }
                    let _ = s.write_all(b"OK\r\n");
                } else if up.starts_with("GETSCRIPT") {
                    let name = arg(1);
                    if f.refuse.contains(&name) {
                        let _ = s.write_all(b"NO \"refused\"\r\n");
                        continue;
                    }
                    match f.scripts.iter().find(|(n, _)| *n == name) {
                        Some((_, body)) => {
                            let _ = write!(s, "{{{}}}\r\n{body}\r\nOK\r\n", body.len());
                        }
                        None => {
                            let _ = s.write_all(b"NO \"no such script\"\r\n");
                        }
                    }
                } else if up.starts_with("PUTSCRIPT") {
                    let name = arg(1);
                    let n: usize = line.rsplit('{').next().unwrap_or("").trim_end_matches(['\r', '\n', '}', '+']).parse().unwrap_or(0);
                    let mut body = vec![0u8; n];
                    r.read_exact(&mut body).unwrap();
                    let mut end = String::new();
                    let _ = r.read_line(&mut end);
                    let body = String::from_utf8(body).unwrap();
                    f.scripts.retain(|(x, _)| *x != name);
                    f.scripts.push((name, body));
                    let _ = s.write_all(b"OK\r\n");
                } else if up.starts_with("SETACTIVE") {
                    let name = arg(1);
                    f.active = (!name.is_empty()).then_some(name);
                    let _ = s.write_all(b"OK\r\n");
                } else if up.starts_with("LOGOUT") {
                    let _ = s.write_all(b"OK\r\n");
                    break;
                } else {
                    let _ = s.write_all(b"NO \"unknown\"\r\n");
                }
            }
        }
    });
    (port, st)
}

pub(crate) fn connect(port: u16) -> Client<std::net::TcpStream> {
    let mut c = Client::from_stream(std::net::TcpStream::connect(("127.0.0.1", port)).unwrap()).unwrap();
    c.login("me@studio.example", "pw").unwrap();
    c
}

#[test]
fn replies_on_and_off_keep_the_users_filters() {
    let (port, st) = serve(Fake {
        scripts: vec![("filters".into(), "require \"fileinto\";\r\n".into())],
        active: Some("filters".into()),
        sieve: "fileinto vacation include date relational",
        log: Vec::new(),
        ..Default::default()
    });
    let mut bad = Client::from_stream(std::net::TcpStream::connect(("127.0.0.1", port)).unwrap()).unwrap();
    assert!(matches!(bad.login("me@studio.example", "nope"), Err(NetError::Auth(_))));
    bad.logout();
    let mut c = connect(port);
    assert_eq!(c.vacation().unwrap(), Vacation::default(), "never set up");
    let v = Vacation { enabled: true, subject: "Away".into(), text: "Back soon".into(), until: Some("2026-10-20".into()), ..Default::default() };
    c.set_vacation(&v).unwrap();
    assert_eq!(c.vacation().unwrap(), v);
    {
        let f = st.lock().unwrap();
        assert_eq!(f.active.as_deref(), Some(SCRIPT));
        let ours = &f.scripts.iter().find(|(n, _)| n == SCRIPT).unwrap().1;
        assert!(ours.contains("include :personal \"filters\";"), "the user's filters still run");
    }
    c.set_vacation(&Vacation { enabled: false, ..v.clone() }).unwrap();
    assert_eq!(st.lock().unwrap().active.as_deref(), Some("filters"), "their script is back");
    let off = c.vacation().unwrap();
    assert!(!off.enabled && off.text == "Back soon", "the text is kept for next time");
    // On again: theirs is still found through our script's note.
    c.set_vacation(&v).unwrap();
    assert!(st.lock().unwrap().scripts.iter().any(|(n, s)| n == SCRIPT && s.contains("include :personal \"filters\"")));
    c.logout();
}

#[test]
fn servers_without_the_extensions_say_so() {
    let (port, _) = serve(Fake { scripts: Vec::new(), active: None, sieve: "fileinto", log: Vec::new(), ..Default::default() });
    let mut c = connect(port);
    let v = Vacation { enabled: true, text: "x".into(), ..Default::default() };
    assert!(matches!(c.set_vacation(&v), Err(NetError::No(e)) if e.contains("vacation")));
    let (port, _) = serve(Fake {
        scripts: vec![("filters".into(), String::new())],
        active: Some("filters".into()),
        sieve: "vacation",
        log: Vec::new(),
        ..Default::default()
    });
    let mut c = connect(port);
    assert!(matches!(c.set_vacation(&v), Err(NetError::No(e)) if e.contains("include")));
    let dated = Vacation { from: Some("2026-01-01".into()), ..v };
    let (port, _) = serve(Fake { scripts: Vec::new(), active: None, sieve: "vacation", log: Vec::new(), ..Default::default() });
    assert!(matches!(connect(port).set_vacation(&dated), Err(NetError::No(e)) if e.contains("dates")));
}

/// A server that never stops sending `piece`, and counts what it has handed over. It gives up
/// (an I/O error) past 64 MB, so a reader with no cap of its own fails the test instead of
/// taking the computer's memory.
struct Endless {
    piece: Vec<u8>,
    at: usize,
    served: Arc<Mutex<usize>>,
}

impl Read for Endless {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut served = self.served.lock().unwrap();
        if *served > 64 << 20 {
            return Err(std::io::Error::other("the reader never stopped"));
        }
        let mut n = 0;
        while let (Some(slot), Some(b)) = (buf.get_mut(n), self.piece.get(self.at)) {
            *slot = *b;
            n += 1;
            self.at = (self.at + 1) % self.piece.len();
        }
        *served += n;
        Ok(n)
    }
}

impl Write for Endless {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// One answer is capped as a whole, the greeting included (read before STARTTLS, so from
/// anyone on the network): literals one after the other, each under the cap for one, long
/// lines without an end, and lines of very many words are refused after a few megabytes.
#[test]
fn an_answer_without_an_end_is_refused_after_a_few_megabytes() {
    let literal = [b"{1048576}\r\n".to_vec(), vec![b'x'; 1 << 20], b"\r\n".to_vec()].concat();
    let chained = [b"\"A\" {1048576}\r\n".to_vec(), vec![b'x'; 1 << 20], b" ".to_vec()].concat();
    let line = [b"\"".to_vec(), vec![b'x'; 60_000], b"\"\r\n".to_vec()].concat();
    let words = b"a b c d e f g h i j k l m n o p q r s t u v w x y z\r\n".to_vec();
    for piece in [literal, chained, line, words] {
        let served = Arc::new(Mutex::new(0));
        let got = Client::from_stream(Endless { piece, at: 0, served: Arc::clone(&served) });
        assert!(matches!(&got, Err(NetError::Protocol(m)) if m.contains("ManageSieve")), "{:?}", got.err());
        assert!(*served.lock().unwrap() <= 8 << 20, "{} bytes read", *served.lock().unwrap());
    }
}

/// An account signed in with OAuth reaches ManageSieve with XOAUTH2, its initial response
/// encoded once, as IMAP sends it: it went encoded twice, which no server can read, so its
/// automatic replies could never be read or set.
#[test]
fn oauth_accounts_sign_in_with_xoauth2() {
    let (port, _) = serve(Fake { scripts: Vec::new(), active: None, sieve: "vacation", log: Vec::new(), ..Default::default() });
    let mut c = Client::from_stream(std::net::TcpStream::connect(("127.0.0.1", port)).unwrap()).unwrap();
    c.login_xoauth2("me@studio.example", "token").unwrap();
    assert_eq!(c.vacation().unwrap(), Vacation::default());
    c.logout();
    let mut stale = Client::from_stream(std::net::TcpStream::connect(("127.0.0.1", port)).unwrap()).unwrap();
    assert!(matches!(stale.login_xoauth2("me@studio.example", "expired"), Err(NetError::Auth(_))));
    stale.logout();
}

/// The sign-in lines are made in wiped buffers: the password and the token still sign in on the
/// fake server, and a wrong one is refused.
#[test]
fn signing_in_still_works_with_the_lines_wiped() {
    let (port, st) = serve(Fake { scripts: Vec::new(), active: None, sieve: "vacation", log: Vec::new(), ..Default::default() });
    let mut c = connect(port);
    assert_eq!(c.vacation().unwrap(), Vacation::default(), "signed in with the password");
    c.logout();
    let mut wrong = Client::from_stream(std::net::TcpStream::connect(("127.0.0.1", port)).unwrap()).unwrap();
    assert!(matches!(wrong.login("me@studio.example", "nope"), Err(NetError::Auth(_))));
    wrong.logout();
    let mut t = Client::from_stream(std::net::TcpStream::connect(("127.0.0.1", port)).unwrap()).unwrap();
    t.login_xoauth2("me@studio.example", "token").unwrap();
    t.logout();
    let log = st.lock().unwrap().log.clone();
    assert!(log.iter().any(|l| l.starts_with("AUTHENTICATE \"PLAIN\" \"")), "the line's shape is unchanged: {log:?}");
}

/// A server's answers, canned; what's sent to it is dropped.
struct Canned(std::io::Cursor<Vec<u8>>);

impl Read for Canned {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Canned {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Found in review: a reply ended at any line whose first token read `OK`, `NO` or `BYE`,
/// quoted or not, so scripts named "ok", "no" or "bye" ended LISTSCRIPTS early and the lines
/// after were taken for the next command's answer; and every upper-case word was dropped from
/// a reply's text as if it were a response code.
#[test]
fn only_an_atom_ends_a_reply_and_only_a_code_is_left_out_of_its_text() {
    let s = b"\"SIEVE\" \"vacation\"\r\nOK\r\n\
\"ok\"\r\n\"no\" ACTIVE\r\n\"bye\"\r\nOK\r\n\
NO (QUOTA/MAXSIZE \"x\") \"LOCKED\"\r\n\
NO {6}\r\nFAILED\r\n";
    let mut c = Client::from_stream(Canned(std::io::Cursor::new(s.to_vec()))).unwrap();
    assert_eq!(c.list().unwrap(), (vec!["ok".to_string(), "no".into(), "bye".into()], Some("no".to_string())));
    assert!(matches!(c.activate("x"), Err(NetError::No(m)) if m == "LOCKED"));
    assert!(matches!(c.activate("x"), Err(NetError::No(m)) if m == "FAILED"));
}
