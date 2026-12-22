// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: `attachment:` finds mail by the names of the files attached to it, in the search
//! box and for AI agents.

use super::*;

const PROOF: &str = "Your proof for the festival poster is ready";
const COLOURS: &str = "Storyboard review on Thursday";

/// What the search box finds for `q` in every folder, by subject.
fn found(s: &mut Session, q: &str) -> Vec<String> {
    s.run("search.run", &json!({"query": q, "scope": "all"})).unwrap();
    let mut subjects: Vec<String> = s.list.iter().map(|m| m.subject.clone()).collect();
    subjects.sort();
    subjects
}

/// What `search_mail` finds for `q`, by subject, and how many messages it read for it.
fn agents_find(s: &mut Session, q: &str) -> (Vec<String>, u64) {
    let r = s.agent_read("search_mail", &json!({"query": q, "limit": 200})).unwrap();
    let mut subjects: Vec<String> = r["messages"].as_array().unwrap().iter().map(|m| m["subject"].as_str().unwrap().to_string()).collect();
    subjects.sort();
    (subjects, r["textsRead"].as_u64().unwrap())
}

/// A name by its words, by its beginning, whole with its extension, as a phrase, one of a list;
/// never by the words of the message, of its subject, or of two files put together.
#[test]
fn a_message_is_found_by_the_name_of_a_file_in_it() {
    let mut s = sample_session("attachment-names");
    for q in [
        "attachment:festival",
        "attachments:order",
        "ATTACHMENT:Poster",
        "attachment:order-4471.docx",
        "attachment:4471.xlsx",
        "attachment:\"poster-proof\"",
        "attachment:nothing,festival",
        "attachment: festival",
        "attachment:order attachment:notes",
        "attachment:proof from:orders",
    ] {
        assert_eq!(found(&mut s, q), [PROOF], "{q}");
        assert_eq!(agents_find(&mut s, q).0, [PROOF], "agents: {q}");
    }
    for q in [
        // Its text and its subject.
        "attachment:approval",
        "attachment:ready",
        // Two files' names, never one.
        "attachment:\"notes festival\"",
        "attachment:\"docx order\"",
        // The colour key is another message's.
        "attachment:colour from:orders",
        "attachment:nothing",
    ] {
        assert_eq!(found(&mut s, q), [""; 0], "{q}");
        assert_eq!(agents_find(&mut s, q).0, [""; 0], "agents: {q}");
    }
    let (both, read) = agents_find(&mut s, "attachment:festival OR attachment:key");
    assert_eq!(both, [COLOURS, PROOF]);
    assert!(read > 0, "the names are read in the messages");
    assert_eq!(found(&mut s, "attachment:festival OR attachment:key"), [COLOURS, PROOF]);
    done(s);
}

/// Left out by a file's name: only the messages with such a file go; and the words looked for
/// in the text aren't found in the names, nor the names' in the text.
#[test]
fn a_message_is_left_out_by_the_name_of_a_file_in_it() {
    let mut s = sample_session("attachment-names-not");
    let all = found(&mut s, "riley");
    assert!(all.iter().any(|m| m == COLOURS) && all.len() > 1, "{all:?}");
    let but: Vec<String> = all.iter().filter(|m| *m != COLOURS).cloned().collect();
    assert_eq!(found(&mut s, "riley -attachment:key"), but);
    assert_eq!(found(&mut s, "riley -(attachment:key)"), but);
    let (agents, _) = agents_find(&mut s, "riley");
    let but: Vec<String> = agents.iter().filter(|m| *m != COLOURS).cloned().collect();
    assert_eq!(agents_find(&mut s, "riley -attachment:key").0, but, "agents");
    assert_eq!(agents_find(&mut s, "from:zoe subject:storyboard -attachment:key").0.iter().filter(|m| *m == COLOURS).count(), 0);
    done(s);
}

/// A message whose text isn't on this computer has no names known: it isn't found by one, nor on
/// a server's word (Exchange's search looks inside the files too). It's listed once the server
/// has told the names of its files, and one of them is the one looked for: in a mixed search, an
/// `OR` or a list too.
#[test]
fn a_servers_find_is_listed_by_the_names_it_told() {
    let mut s = sample_session("attachment-names-told");
    s.accounts[0].config.ews = Some("https://mail.example.org/EWS/Exchange.asmx".into());
    let key = |uid| MessageKey { account: "sample".into(), folder: "Archive".into(), validity: 1, uid };
    let find = |uid: u32, subject: &str| Summary { key: key(uid), subject: subject.into(), date: 1_107_248_400, ..Default::default() };
    for (q, want) in [
        ("attachment:budget", vec!["By its name"]),
        ("attachment:pdf", vec!["By its name", "Only inside"]),
        ("attachment:\"budget 2026\"", vec!["By its name"]),
        ("attachment:nothing,budget", vec!["By its name"]),
        ("attachment:budget figures", vec!["By its name"]),
        ("figures (attachment:budget OR attachment:plan)", vec!["By its name"]),
        ("figures (attachment:annex OR subject:bare)", vec!["Bare", "Only inside"]),
        ("figures -attachment:budget", vec!["Bare", "Only inside", "Untold"]),
        ("figures -attachment:pdf", vec!["Bare", "Untold"]),
        ("attachment:two", vec![]),
    ] {
        s.run("search.run", &json!({"query": q, "scope": "all"})).unwrap();
        let names = vec![(key(9_001), "Budget 2026.pdf\nnotes.txt".into()), (key(9_002), "annex.pdf".into()), (key(9_003), String::new())];
        s.apply(Event::FileNames { names });
        let items = vec![find(9_001, "By its name"), find(9_002, "Only inside"), find(9_003, "Bare"), find(9_004, "Untold")];
        s.apply(Event::Found { account: "sample".into(), query: q.into(), items, error: None });
        let mut listed: Vec<&str> = s.list.iter().filter(|m| m.key.uid > 9_000).map(|m| m.subject.as_str()).collect();
        listed.sort_unstable();
        assert_eq!(listed, want, "{q}");
    }
    done(s);
}

/// A message whose source is here is the index's to find, whatever a server says of it; one that
/// isn't, listed because nothing says its files' names, goes once a server says one is left out.
#[test]
fn what_is_here_settles_a_files_name_and_a_server_the_rest() {
    let mut s = sample_session("attachment-names-here");
    s.accounts[0].config.ews = Some("https://mail.example.org/EWS/Exchange.asmx".into());
    found(&mut s, "colour key");
    let here = s.list.iter().find(|m| m.subject == COLOURS).expect("in the sample").clone();
    let tell = |s: &mut Session, q: &str, m: &Summary, names: &str| {
        s.apply(Event::FileNames { names: vec![(m.key.clone(), names.into())] });
        s.apply(Event::Found { account: "sample".into(), query: q.into(), items: vec![m.clone()], error: None });
        s.list.iter().any(|x| x.key == m.key)
    };
    found(&mut s, "attachment:budget");
    assert!(!tell(&mut s, "attachment:budget", &here, "budget.pdf"), "its source says otherwise");
    found(&mut s, "riley -attachment:budget");
    assert!(tell(&mut s, "riley -attachment:budget", &here, "budget.pdf"), "its source says otherwise");
    // Not here: listed for its subject, its files not known; then known.
    let key = MessageKey { account: "sample".into(), folder: "Archive".into(), validity: 1, uid: 9_001 };
    let store = s.store.clone().unwrap();
    let mut st = store.load_folder("sample", "Archive").unwrap();
    let validity = st.validity;
    let away = Summary { key: MessageKey { validity, ..key }, subject: "Budget elsewhere".into(), has_attachments: true, ..Default::default() };
    st.messages.push(away.clone());
    store.save_folder("sample", "Archive", &st).unwrap();
    s.apply(Event::FolderChanged { account: "sample".into(), folder: "Archive".into() });
    let q = "subject:elsewhere -attachment:budget";
    assert_eq!(found(&mut s, q), ["Budget elsewhere"]);
    assert!(tell(&mut s, q, &away, "plan.pdf"), "another file's name");
    assert!(!tell(&mut s, q, &away, "plan.pdf\nbudget.pdf"));
    done(s);
}

/// A message only the server found, opened: its source comes here, and it stays listed, whatever
/// part of the search is about its files' names; the same search made again lists it too, the
/// names no more told. It's in no folder's list here, so the index has nothing of it.
#[test]
fn a_servers_find_stays_listed_once_it_is_opened() {
    let raw = b"From: Ana <ana@studio.example>\r\nTo: riley@contoso.example\r\nSubject: Contract, 2019\r\nMIME-Version: 1.0\r\n\
        Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nHere, signed.\r\n--b\r\n\
        Content-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"contract.pdf\"\r\n\r\nAAAA\r\n--b--\r\n";
    let key = MessageKey { account: "sample".into(), folder: "Archive".into(), validity: 1, uid: 9_001 };
    let old = Summary { key: key.clone(), subject: "Contract, 2019".into(), has_attachments: true, date: 1_570_000_000, ..Default::default() };
    for (q, answers) in [
        ("attachment:contract", true),
        ("attachment:\"contract.pdf\"", true),
        ("attachment:nothing,contract", true),
        ("subject:2019 (attachment:contract OR attachment:plan)", true),
        ("attachment:contract OR from:nobody", true),
        ("subject:2019 -attachment:plan", true),
        ("signed -(attachment:plan)", true),
        ("subject:2019 has:attachment", true),
        ("2019 is:unread", true),
        ("subject:2019 -is:flagged", true),
        ("signed -draft", true),
        ("2019 before:2020-01-01", true),
        ("attachment:plan", false),
        ("subject:2019 -attachment:contract", false),
    ] {
        let mut s = sample_session("attachment-names-opened");
        s.accounts[0].config.ews = Some("https://mail.example.org/EWS/Exchange.asmx".into());
        let listed = |s: &Session| s.list.iter().any(|m| m.key == key);
        let find = |s: &mut Session, names: &[&str]| {
            s.apply(Event::FileNames { names: names.iter().map(|n| (key.clone(), n.to_string())).collect() });
            s.apply(Event::Found { account: "sample".into(), query: q.into(), items: vec![old.clone()], error: None });
        };
        s.run("search.run", &json!({"query": q, "scope": "all"})).unwrap();
        find(&mut s, &["contract.pdf"]);
        assert_eq!(listed(&s), answers, "{q}: found");
        if answers {
            s.run("list.open", &json!({"key": key.to_id()})).unwrap();
        }
        // As the network layer keeps what it downloads, then says it.
        s.store.as_ref().unwrap().write_body(&key, raw).unwrap();
        s.apply(Event::Body { key: key.clone(), raw: raw.to_vec() });
        s.refresh_list();
        assert_eq!(listed(&s), answers, "{q}: opened");
        s.run("search.clear", &json!({})).unwrap();
        s.run("search.run", &json!({"query": q, "scope": "all"})).unwrap();
        find(&mut s, &[]);
        assert_eq!(listed(&s), answers, "{q}: searched again");
        done(s);
    }
}

/// A server that found more than was checked is said for the search on screen, until another one
/// or each folder's own search on the server; never for a search before.
#[test]
fn a_search_cut_short_is_said_for_it_alone() {
    let mut s = sample_session("attachment-names-cut");
    s.accounts[0].config.ews = Some("https://mail.example.org/EWS/Exchange.asmx".into());
    let cut = |s: &mut Session, q: &str| {
        s.apply(Event::SearchCut { account: "sample".into(), query: q.into() });
        s.search_is_cut()
    };
    assert!(!cut(&mut s, "attachment:report"), "no search on screen");
    found(&mut s, "attachment:report");
    assert!(!cut(&mut s, "attachment:plan"), "another search's");
    assert!(cut(&mut s, "attachment:report"));
    s.run("search.more", &json!({"index": 10})).unwrap();
    assert!(s.search_is_cut(), "carried on");
    s.run("search.server", &json!({})).unwrap();
    assert!(!s.search_is_cut(), "each folder searched on its own");
    assert!(cut(&mut s, "attachment:report"));
    found(&mut s, "attachment:plan");
    assert!(!s.search_is_cut(), "another search");
    done(s);
}

/// An IMAP server has no word for a file's name: what it found for the rest of the search isn't
/// listed for one, its files' names not being known.
#[test]
fn a_server_without_the_word_is_not_believed_for_a_files_name() {
    let mut s = sample_session("attachment-names-imap");
    for q in ["attachment:budget", "attachment:budget figures"] {
        found(&mut s, q);
        let key = MessageKey { account: "sample".into(), folder: "Archive".into(), validity: 1, uid: 9_001 };
        let m = Summary { key, subject: "Figures".into(), has_attachments: true, date: 1_107_248_400, ..Default::default() };
        s.apply(Event::Found { account: "sample".into(), query: q.into(), items: vec![m], error: None });
        assert_eq!(s.list.len(), 0, "{q}");
    }
    done(s);
}

/// Everything with one person, narrowed: their mail and its files by the files' names, a name in
/// quotes too (it emptied the files), left out or looked for.
#[test]
fn the_files_with_someone_are_narrowed_by_their_names() {
    let mut s = sample_session("attachment-names-person");
    let mut files = |q: &str| {
        let r = s.agent_read("everything_with", &json!({"email": "orders@printshop.example", "query": q})).unwrap();
        let mut names: Vec<String> = r["files"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap().to_string()).collect();
        names.sort();
        (names, r["messages"].as_u64().unwrap())
    };
    let (all, _) = files("from:orders");
    assert!(all.len() > 2, "{all:?}");
    let poster = vec!["festival-poster-proof.pdf".to_string()];
    for q in ["attachment:poster", "attachment:\"poster-proof\"", "attachment:nothing,festival"] {
        assert_eq!(files(q), (poster.clone(), 1), "{q}");
    }
    let (left, _) = files("-attachment:poster");
    assert_eq!(left.len(), all.len() - 1, "{left:?}");
    assert_eq!(files("attachment:nothing"), (Vec::new(), 0));
    done(s);
}
