// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: search, in the index kept here and on the servers.

use super::*;

mod agents;
mod ahead;
mod asks;
mod busy;
mod by_change;
mod by_keys;
mod dates;
mod file_names;
mod first_search;
mod folding;
mod inside;
mod paced;
mod pages;
mod reread;
pub(super) mod summaries;

#[test]
fn what_the_server_finds_joins_what_the_index_found() {
    let mut s = sample_session("server-search");
    assert_eq!(s.run("search.run", &json!({"query": "deepseek"})).unwrap()["results"], 0);
    // What Exchange answered: a message whose text is on the server only (an old one), so it
    // never reached the index. It's shown with the others, as Outlook merges them.
    let key = MessageKey { account: "sample".into(), folder: "Archive".into(), validity: 1, uid: 9_001 };
    let mut m = Summary {
        key: key.clone(),
        subject: "Deepseek notes".into(),
        from: EmailAddress { name: "Ada".into(), email: "ada@example.org".into() },
        date: 1_107_248_400,
        ..Default::default()
    };
    m.preview = "we tried deepseek in the lab".into();
    s.apply(Event::Found { account: "sample".into(), query: "deepseek".into(), items: vec![m], error: None });
    assert_eq!(s.list.len(), 1);
    assert_eq!(s.list[0].subject, "Deepseek notes");
    assert_eq!(s.summary(&key).map(|m| m.subject.as_str()), Some("Deepseek notes"), "it can be opened from there");
    // Found twice (the index and the server): one row.
    let again = Summary::clone(&s.list[0]);
    s.apply(Event::Found { account: "sample".into(), query: "deepseek".into(), items: vec![again], error: None });
    assert_eq!(s.list.len(), 1);
    // Another search leaves them out.
    s.run("search.run", &json!({"query": "projector"})).unwrap();
    assert!(!s.list.iter().any(|m| m.subject == "Deepseek notes"));
    done(s);
}

/// An IMAP account is asked too: its server's `SEARCH` finds what this computer doesn't keep
/// (the words of a message past the window, or of a body never downloaded), as Exchange's index
/// does for an Exchange account. The sample mailbox, kept here, isn't.
#[test]
fn a_search_asks_an_imap_account_as_well() {
    let mut s = sample_session("imap-search");
    let a = s
        .run("account.add", &json!({"email": "zoe@example.org", "password": "pw", "imapHost": "mail.example.org", "smtpHost": "mail.example.org"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    s.run("search.run", &json!({"query": "needle", "scope": "all"})).unwrap();
    let jobs = s.take_jobs();
    assert!(
        jobs.iter().any(|j| matches!(j, Job::Search { account, query, folder: None } if *account == a && query == "needle")),
        "the account's server is asked for every folder: {jobs:?}"
    );
    assert!(!jobs.iter().any(|j| matches!(j, Job::Search { account, .. } if account == "sample")), "kept here: not asked");
    // A search of the folder on view asks nothing of it while this computer's sample mailbox is
    // the one open; it asks that folder alone once a folder of the account is.
    s.run("search.clear", &json!({})).unwrap();
    s.run("search.run", &json!({"query": "needle", "scope": "current"})).unwrap();
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::Search { account, .. } if *account == a)), "the sample is on view");
    done(s);
}

/// A big mailbox's search is indexed a slice at a time: each call answers with what it has and
/// says whether more is coming, so the window keeps drawing between the calls instead of
/// freezing while the whole mailbox is read.
#[test]
fn a_search_is_indexed_a_slice_at_a_time() {
    let store = temp("slice-search");
    store.save_accounts(&[quatrelle_model::AccountConfig { id: "a1".into(), email: "me@studio.example".into(), ..Default::default() }]).unwrap();
    store
        .save_folders(
            "a1",
            &[quatrelle_model::Folder {
                account: "a1".into(),
                path: "INBOX".into(),
                role: FolderRole::Inbox,
                selectable: true,
                ..Default::default()
            }],
        )
        .unwrap();
    let mut st = store.load_folder("a1", "INBOX").unwrap();
    for uid in 1..=60u32 {
        let key = quatrelle_model::MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid };
        st.messages.push(quatrelle_model::Summary { key, subject: format!("Report {uid}"), ..Default::default() });
    }
    st.messages[59].subject = "needle in the last one".into();
    store.save_folder("a1", "INBOX", &st).unwrap();
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    s.take_jobs();
    // Ten messages a call: the first answers with what it has indexed and says more is coming.
    let v = s.run("search.run", &json!({"query": "needle", "index": 10})).unwrap();
    assert_eq!(v["pending"], true, "a slice is left: {v}");
    assert_eq!(v["results"], 0, "the matching message isn't indexed yet: {v}");
    // The window keeps asking, a slice a frame, until the index is done.
    let mut calls = 0;
    loop {
        let v = s.run("search.run", &json!({"query": "needle", "index": 10})).unwrap();
        calls += 1;
        if v["pending"] == false {
            assert_eq!(v["results"], 1, "the match is found once the index is done: {v}");
            break;
        }
        assert!(calls < 100, "the scan must finish");
    }
    // A later search of the same scope uses the index it has: nothing left to do.
    let v = s.run("search.run", &json!({"query": "report", "index": 10})).unwrap();
    assert_eq!(v["pending"], false, "the index is built: {v}");
    assert!(v["results"].as_u64().unwrap_or(0) > 0, "the whole folder is searchable: {v}");
    let _ = std::fs::remove_dir_all(store.root());
}

/// A folder's index is kept when the folder is read: the next run searches it again without
/// reading the messages (with the bodies out of the cache, only the kept index finds the words).
#[test]
fn a_search_index_is_kept_for_the_next_run() {
    let store = temp("kept-index");
    store.save_accounts(&[quatrelle_model::AccountConfig { id: "a1".into(), email: "me@studio.example".into(), ..Default::default() }]).unwrap();
    store
        .save_folders(
            "a1",
            &[quatrelle_model::Folder {
                account: "a1".into(),
                path: "INBOX".into(),
                role: FolderRole::Inbox,
                selectable: true,
                ..Default::default()
            }],
        )
        .unwrap();
    let mut st = store.load_folder("a1", "INBOX").unwrap();
    st.validity = 1;
    for uid in 1..=40u32 {
        let key = quatrelle_model::MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid };
        st.messages.push(quatrelle_model::Summary { key, subject: format!("Report {uid}"), ..Default::default() });
    }
    // A word only the body holds: the summary alone can't find it.
    let key = st.messages[39].key.clone();
    store.write_body(&key, b"From: a@x.example\r\nSubject: Report 40\r\n\r\nwatermelon in the body\r\n").unwrap();
    store.save_folder("a1", "INBOX", &st).unwrap();
    {
        let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
        s.take_jobs();
        assert_eq!(s.run("search.run", &json!({"query": "watermelon"})).unwrap()["results"], 1);
        assert!(store.load_search_index("a1", "INBOX").is_some(), "the folder's index is kept");
    }
    // The body goes (a cache that let go of it), and the next run still finds the word.
    store.remove_body(&key);
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    s.take_jobs();
    let v = s.run("search.run", &json!({"query": "watermelon"})).unwrap();
    assert_eq!(v["results"], 1, "found in the kept index, not by reading the messages: {v}");
    assert_eq!(v["pending"], false);
    assert_eq!(s.run("search.run", &json!({"query": "report"})).unwrap()["results"], 40);
    done(s);
}

/// A body that arrives after the index was kept joins it: the same run finds it, and the next
/// run reads that body only (the folder itself isn't read again).
#[test]
fn a_downloaded_body_joins_a_kept_index() {
    let store = temp("kept-delta");
    store.save_accounts(&[quatrelle_model::AccountConfig { id: "a1".into(), email: "me@studio.example".into(), ..Default::default() }]).unwrap();
    store
        .save_folders(
            "a1",
            &[quatrelle_model::Folder {
                account: "a1".into(),
                path: "INBOX".into(),
                role: FolderRole::Inbox,
                selectable: true,
                ..Default::default()
            }],
        )
        .unwrap();
    let mut st = store.load_folder("a1", "INBOX").unwrap();
    st.validity = 1;
    for uid in 1..=20u32 {
        let key = quatrelle_model::MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid };
        st.messages.push(quatrelle_model::Summary { key, subject: format!("Report {uid}"), ..Default::default() });
    }
    let key = st.messages[7].key.clone();
    store.save_folder("a1", "INBOX", &st).unwrap();
    {
        let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
        s.take_jobs();
        assert_eq!(s.run("search.run", &json!({"query": "report"})).unwrap()["results"], 20);
        // The body comes in, as "Download all" brings it.
        let raw = b"From: a@x.example\r\nSubject: Report 8\r\n\r\nwatermelon in the body\r\n".to_vec();
        store.write_body(&key, &raw).unwrap();
        s.apply(Event::Body { key: key.clone(), raw });
        assert_eq!(s.run("search.run", &json!({"query": "watermelon"})).unwrap()["results"], 1);
    }
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    s.take_jobs();
    let v = s.run("search.run", &json!({"query": "watermelon"})).unwrap();
    assert_eq!(v["results"], 1, "the body read since is added to the kept index: {v}");
    done(s);
}

/// A folder that changed since its index was kept is read again, on its own: the messages that
/// arrived are searchable, and nothing else is read.
#[test]
fn a_changed_folder_is_indexed_again() {
    let store = temp("kept-change");
    store.save_accounts(&[quatrelle_model::AccountConfig { id: "a1".into(), email: "me@studio.example".into(), ..Default::default() }]).unwrap();
    store
        .save_folders(
            "a1",
            &[quatrelle_model::Folder {
                account: "a1".into(),
                path: "INBOX".into(),
                role: FolderRole::Inbox,
                selectable: true,
                ..Default::default()
            }],
        )
        .unwrap();
    let mut st = store.load_folder("a1", "INBOX").unwrap();
    st.validity = 1;
    for uid in 1..=20u32 {
        let key = quatrelle_model::MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid };
        st.messages.push(quatrelle_model::Summary { key, subject: format!("Report {uid}"), ..Default::default() });
    }
    store.save_folder("a1", "INBOX", &st).unwrap();
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    s.take_jobs();
    assert_eq!(s.run("search.run", &json!({"query": "report"})).unwrap()["results"], 20);
    // Mail arrives while the window is open: the folder is read again (the index no longer fits
    // it), and the new subject is searchable.
    let mut st = store.load_folder("a1", "INBOX").unwrap();
    let key = quatrelle_model::MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 21 };
    st.messages.push(quatrelle_model::Summary { key, subject: "kitchen sink".into(), ..Default::default() });
    store.save_folder("a1", "INBOX", &st).unwrap();
    s.apply(Event::FolderChanged { account: "a1".into(), folder: "INBOX".into() });
    assert_eq!(s.run("search.run", &json!({"query": "kitchen"})).unwrap()["results"], 1);
    assert_eq!(s.run("search.run", &json!({"query": "report"})).unwrap()["results"], 20);
    done(s);
}

/// The language model set in Options summarizes the message being read: the job carries its
/// text; the answer (or why there's none) is kept for that question only.
#[test]
fn the_assistant_summarizes_the_message_being_read() {
    let mut s = sample_session("assistant");
    assert!(s.run("assistant.summarize", &json!({})).is_err(), "no model set");
    assert!(s.run("assistant.settings", &json!({"url": "ftp://x"})).is_err());
    s.run("assistant.settings", &json!({"url": "http://localhost:11434/v1", "model": "llama3", "key": "k1"})).unwrap();
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SetLlmKey { key } if key.0.as_str() == "k1")), "the key goes to the keychain");
    assert_eq!((s.prefs.llm_url.as_str(), s.prefs.llm_model.as_str()), ("http://localhost:11434/v1", "llama3"));
    assert!(s.run("assistant.summarize", &json!({})).is_err(), "no message open");
    let key = s.list.first().map(|m| m.key.clone()).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.take_jobs();
    let id = s.run("assistant.summarize", &json!({})).unwrap()["asked"].as_u64().unwrap();
    let asked = s.take_jobs().into_iter().find_map(|j| match j {
        Job::AskLlm { id, model, messages, .. } => Some((id, model, messages)),
        _ => None,
    });
    let (job_id, model, messages) = asked.unwrap();
    assert_eq!((job_id, model.as_str(), messages.len()), (id, "llama3", 2));
    assert!(messages[1].1.contains("Subject: "), "{:?}", messages[1]);
    assert!(messages[0].1.contains("Write in English,"), "no interface language set: English; {:?}", messages[0]);
    assert_eq!(s.assistant.as_ref().map(|a| (a.key.clone(), a.answer.is_none())), Some((key.clone(), true)));
    // An answer to an older question is dropped; this one's kept.
    s.apply(Event::LlmAnswered { id: id + 1000, text: "old".into(), error: None });
    assert!(s.assistant.as_ref().unwrap().answer.is_none());
    s.apply(Event::LlmAnswered { id, text: "- Review on Thursday".into(), error: None });
    assert_eq!(s.assistant.as_ref().unwrap().answer, Some(Ok("- Review on Thursday".to_string())));
    // Closed unused: gone, and an answer still out for it is dropped when it comes.
    s.run("assistant.close", &json!({})).unwrap();
    assert!(s.assistant.is_none());
    let again = s.run("assistant.summarize", &json!({})).unwrap()["asked"].as_u64().unwrap();
    s.run("assistant.close", &json!({})).unwrap();
    s.apply(Event::LlmAnswered { id: again, text: "late".into(), error: None });
    assert!(s.assistant.is_none());
    // No model any more: nothing shown.
    s.run("assistant.settings", &json!({"url": ""})).unwrap();
    assert!(s.assistant.is_none());
}

/// Owner's rule (1.12): the model's server in the clear (`http://`) at a public address written
/// in it is refused as it's set, in words the interface translates; nothing is kept, no key goes
/// to the keychain and nothing is asked. A private address, this computer's, a name (judged on
/// what it resolves to, by the network layer) and `https://` are kept.
#[test]
fn the_assistant_in_the_clear_on_the_internet_is_refused_as_it_is_set() {
    let mut s = sample_session("assistant-clear");
    s.take_jobs();
    for url in ["http://203.0.113.5/v1", "http://[2001:db8::5]:11434/v1", "HTTP://[::ffff:203.0.113.5]/v1"] {
        let e = s.run("assistant.settings", &json!({"url": url, "model": "m", "key": "sk-1"})).unwrap_err();
        assert!(matches!(&e, CmdError::Params(m) if m == quatrelle_model::addr::private_network::PUBLIC_IN_CLEAR), "{url}: {e}");
        assert_eq!(s.prefs.llm_url, "", "{url}: not kept");
        assert!(s.take_jobs().is_empty(), "{url}: nothing asked, no key kept");
    }
    for url in
        ["http://10.0.0.5:11434/v1", "http://192.168.1.20/v1", "http://localhost:11434/v1", "http://llm.example.com/v1", "https://203.0.113.5/v1"]
    {
        s.run("assistant.settings", &json!({"url": url, "model": "m"})).unwrap();
        assert_eq!(s.prefs.llm_url, url);
    }
    done(s);
}

/// The language model set in Options translates the message being read into the interface's
/// language — or only a selection of its text — and the answer is kept for that question; without
/// a model, or without a message open, the command says so.
#[test]
fn the_assistant_translates_the_message_or_the_selection() {
    let mut s = sample_session("translate");
    assert!(s.run("assistant.translate", &json!({})).is_err(), "no model set");
    s.run("assistant.settings", &json!({"url": "http://localhost:11434/v1", "model": "llama3"})).unwrap();
    assert!(s.run("assistant.translate", &json!({})).is_err(), "no message open");
    let key = s.list.first().map(|m| m.key.clone()).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.take_jobs();
    // The whole message: its subject and text go to the model, asked for English (no interface
    // language set).
    let id = s.run("assistant.translate", &json!({})).unwrap()["asked"].as_u64().unwrap();
    let asked = s.take_jobs().into_iter().find_map(|j| match j {
        Job::AskLlm { id, messages, .. } => Some((id, messages)),
        _ => None,
    });
    let (job_id, messages) = asked.unwrap();
    assert_eq!(job_id, id);
    assert!(messages[0].1.contains("Translate it into English"), "{:?}", messages[0]);
    assert!(messages[1].1.contains("Subject: "), "{:?}", messages[1]);
    assert_eq!(s.assistant.as_ref().map(|a| (a.key.clone(), format!("{:?}", a.kind))), Some((key.clone(), "Translate".to_string())));
    // The answer is kept for this question.
    s.apply(Event::LlmAnswered { id, text: "Voici le message.".into(), error: None });
    assert_eq!(s.assistant.as_ref().unwrap().answer, Some(Ok("Voici le message.".to_string())));
    // A selection: it goes as it is, with the selection's prompt (not the message's).
    let id = s.run("assistant.translate", &json!({"text": "Bonjour le monde"})).unwrap()["asked"].as_u64().unwrap();
    let asked = s.take_jobs().into_iter().find_map(|j| match j {
        Job::AskLlm { id, messages, .. } => Some((id, messages)),
        _ => None,
    });
    let (job_id, messages) = asked.unwrap();
    assert_eq!(job_id, id);
    assert_eq!(messages[1].1, "Bonjour le monde");
    assert!(messages[0].1.contains("Translate it into English"), "{:?}", messages[0]);
    assert!(!messages[0].1.contains("an email"), "the selection's own prompt: {:?}", messages[0]);
    // A blank selection translates the whole message (once the selection's answer has come).
    s.apply(Event::LlmAnswered { id, text: "Hello world".into(), error: None });
    let _ = s.run("assistant.translate", &json!({"text": "   "})).unwrap();
    let asked = s.take_jobs().into_iter().find_map(|j| match j {
        Job::AskLlm { messages, .. } => Some(messages),
        _ => None,
    });
    assert!(asked.unwrap()[1].1.contains("Subject: "), "a blank selection is the whole message");
    // No model any more: refused, and nothing shown.
    s.run("assistant.settings", &json!({"url": ""})).unwrap();
    assert!(s.run("assistant.translate", &json!({})).is_err());
    assert!(s.assistant.is_none());
    done(s);
}

/// A question the model hasn't answered yet isn't replaced by a new one: the command refuses
/// while the answer is out (so the CLI can't lose it either), and the command's `when` says why,
/// greying the ribbon's button — and the button is greyed without a message open too.
#[test]
fn a_question_still_out_is_not_replaced() {
    let mut s = sample_session("translate-busy");
    let when = |s: &Session| s.registry().get("assistant.translate").map(|c| (c.enabled)(s));
    s.run("assistant.settings", &json!({"url": "http://localhost:11434/v1", "model": "llama3"})).unwrap();
    assert_eq!(when(&s), Some(Some("open a message first")), "model set, no message open: greyed");
    let key = s.list.first().map(|m| m.key.clone()).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.take_jobs();
    assert_eq!(when(&s), Some(None), "model set, message open: enabled");
    let first = s.run("assistant.summarize", &json!({})).unwrap()["asked"].as_u64().unwrap();
    assert!(s.take_jobs().iter().any(|j| match j {
        Job::AskLlm { id, .. } => *id == first,
        _ => false,
    }));
    // While the answer is out: a new question is refused, and nothing replaces the first one.
    assert!(s.run("assistant.translate", &json!({})).is_err(), "a question is still out");
    assert!(s.run("assistant.summarize", &json!({})).is_err());
    assert!(s.take_jobs().iter().all(|j| !matches!(j, Job::AskLlm { .. })), "no second question");
    assert_eq!(when(&s), Some(Some("an answer is still being waited for")), "greyed while waiting");
    assert_eq!(s.assistant.as_ref().map(|a| a.id), Some(first), "the first question is kept");
    // Its answer arrives: kept, and a new question is allowed again.
    s.apply(Event::LlmAnswered { id: first, text: "gist".into(), error: None });
    assert!(s.assistant.as_ref().unwrap().answer.is_some());
    assert_eq!(when(&s), Some(None));
    let second = s.run("assistant.translate", &json!({})).unwrap()["asked"].as_u64().unwrap();
    assert!(s.take_jobs().iter().any(|j| match j {
        Job::AskLlm { id, .. } => *id == second,
        _ => false,
    }));
    // An error answer frees the assistant too.
    s.apply(Event::LlmAnswered { id: second, text: "".into(), error: Some("down".into()) });
    assert!(s.run("assistant.summarize", &json!({})).is_ok());
    done(s);
}

/// The server's models are asked for once its address or key is set, and kept for that
/// server only; a list that couldn't be had keeps the one before.
#[test]
fn the_language_models_server_lists_its_models() {
    let mut s = sample_session("models");
    assert!(s.run("assistant.models", &json!({})).is_err(), "no server set");
    s.run("assistant.settings", &json!({"url": "http://localhost:11434/v1"})).unwrap();
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::ListLlmModels { url } if url == "http://localhost:11434/v1")));
    assert!(s.llm_models.as_ref().is_some_and(|m| m.asking));
    let listed = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    s.apply(Event::LlmModels { url: "http://elsewhere/v1".into(), models: listed(&["old"]), error: None });
    assert!(s.llm_models.as_ref().is_some_and(|m| m.asking && m.names.is_empty()), "another server's answer");
    s.apply(Event::LlmModels { url: "http://localhost:11434/v1".into(), models: listed(&["gemma2", "llama3.1"]), error: None });
    assert_eq!(s.llm_models.as_ref().map(|m| (m.asking, m.names.len())), Some((false, 2)));
    // Picking a model doesn't ask again; a key does (the key kept first).
    s.run("assistant.settings", &json!({"url": "http://localhost:11434/v1", "model": "gemma2"})).unwrap();
    assert!(s.take_jobs().is_empty());
    s.run("assistant.settings", &json!({"url": "http://localhost:11434/v1", "model": "gemma2", "key": "k1"})).unwrap();
    let jobs = s.take_jobs();
    let order: Vec<bool> = jobs.iter().map(|j| matches!(j, Job::SetLlmKey { .. })).collect();
    assert_eq!(order, [true, false], "{jobs:?}");
    s.apply(Event::LlmModels { url: "http://localhost:11434/v1".into(), models: Vec::new(), error: Some("HTTP 401".into()) });
    let m = s.llm_models.clone().unwrap();
    assert_eq!((m.names.len(), m.error.as_deref()), (2, Some("HTTP 401")));
    s.run("assistant.settings", &json!({"url": ""})).unwrap();
    assert!(s.llm_models.is_none());
}

/// A suggested reply: asked for on behalf of the account's owner, then a reply opens with it
/// at the top, above the signature and the message quoted.
#[test]
fn the_assistant_suggests_a_reply_to_send_or_change() {
    let mut s = sample_session("assistant-reply");
    s.run("assistant.settings", &json!({"url": "http://localhost:11434/v1", "model": "llama3"})).unwrap();
    let key = s.list.first().map(|m| m.key.clone()).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    assert!(s.run("assistant.replyWithSuggestion", &json!({})).is_err(), "nothing suggested yet");
    s.take_jobs();
    let id = s.run("assistant.suggestReply", &json!({})).unwrap()["asked"].as_u64().unwrap();
    let system = s.take_jobs().into_iter().find_map(|j| match j {
        Job::AskLlm { messages, .. } => messages.first().map(|m| m.1.clone()),
        _ => None,
    });
    assert!(system.as_deref().is_some_and(|p| p.contains("reply") && !p.contains("{me}")), "{system:?}");
    s.apply(Event::LlmAnswered { id, text: "Bonjour Zoe,\n\nC'est noté pour jeudi.\n\nBonne journée,".into(), error: None });
    s.run("assistant.replyWithSuggestion", &json!({})).unwrap();
    let c = s.compose.as_ref().unwrap();
    assert!(c.body.starts_with("Bonjour Zoe,\n\nC'est noté pour jeudi."), "{:?}", c.body);
    assert!(c.subject.starts_with("Re:") || c.subject.starts_with("RE:"), "{}", c.subject);
}

/// Rewrite: only the text written goes to the model (not the signature nor the message
/// quoted), and the new text takes its place only when the user says so.
#[test]
fn the_assistant_rewrites_the_text_written_only() {
    let mut s = sample_session("assistant-rewrite");
    s.run("assistant.settings", &json!({"url": "http://localhost:11434/v1", "model": "llama3"})).unwrap();
    let key = s.list.first().map(|m| m.key.clone()).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    let body = s.compose.as_ref().unwrap().body.clone();
    assert!(body.contains("From: "), "a reply quotes: {body:?}");
    assert!(s.run("assistant.rewrite", &json!({"how": "fix"})).is_err(), "nothing written yet");
    if let Some(c) = s.compose.as_mut() {
        c.body = format!("bonjour zoé, c'est note pour jeudi\n\n{body}");
        c.styles = quatrelle_mime::rich::Styles::plain(&c.body);
    }
    assert!(s.run("assistant.rewrite", &json!({"how": "louder"})).is_err());
    s.take_jobs();
    let id = s.run("assistant.rewrite", &json!({"how": "fix"})).unwrap()["asked"].as_u64().unwrap();
    let sent = s.take_jobs().into_iter().find_map(|j| match j {
        Job::AskLlm { messages, .. } => messages.get(1).map(|m| m.1.clone()),
        _ => None,
    });
    assert_eq!(sent.as_deref(), Some("bonjour zoé, c'est note pour jeudi"), "the text written alone");
    s.apply(Event::LlmAnswered { id, text: "Bonjour Zoé, c'est noté pour jeudi.".into(), error: None });
    assert!(matches!(&s.compose.as_ref().unwrap().rewrite, Some(r) if r.answer.is_some()));
    s.run("assistant.endRewrite", &json!({"use": true})).unwrap();
    let c = s.compose.as_ref().unwrap();
    assert!(c.body.starts_with("Bonjour Zoé, c'est noté pour jeudi.\n\n") && c.body.ends_with(&body), "{:?}", c.body);
    assert!(c.rewrite.is_none());
    // Let go: nothing changes.
    let before = c.body.clone();
    let id = s.run("assistant.rewrite", &json!({"how": "shorter"})).unwrap()["asked"].as_u64().unwrap();
    s.apply(Event::LlmAnswered { id, text: "Noté pour jeudi.".into(), error: None });
    s.run("assistant.endRewrite", &json!({"use": false})).unwrap();
    assert_eq!(s.compose.as_ref().unwrap().body, before);
}

/// A reply quotes its original under the interface's words (« De : » in French): the text
/// written stops there too, with no signature to stop at first. The quoted message went to the
/// model with it, and Rewrite was on before anything was typed.
#[test]
fn the_text_written_stops_at_a_quote_in_the_interfaces_language() {
    let mut s = sample_session("assistant-rewrite-fr");
    s.run("assistant.settings", &json!({"url": "http://localhost:11434/v1", "model": "llama3"})).unwrap();
    s.quote_words.from = "De :".into();
    let key = s.list.first().map(|m| m.key.clone()).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.run("mail.reply", &json!({})).unwrap();
    let quoted = "\n\nDe : Zoe Park <zoe@studio.example>\nEnvoyé : mardi 3 novembre 2026\n\nLe texte cité";
    let write = |s: &mut Session, text: &str| {
        if let Some(c) = s.compose.as_mut() {
            c.signature = String::new();
            c.body = format!("{text}{quoted}");
            c.styles = quatrelle_mime::rich::Styles::plain(&c.body);
        }
    };
    write(&mut s, "");
    assert!(!s.has_written_text(), "nothing typed above the quote");
    assert!(s.run("assistant.rewrite", &json!({"how": "fix"})).is_err());
    write(&mut s, "merci, c'est note");
    assert!(s.has_written_text());
    s.take_jobs();
    s.run("assistant.rewrite", &json!({"how": "fix"})).unwrap();
    let sent = s.take_jobs().into_iter().find_map(|j| match j {
        Job::AskLlm { messages, .. } => messages.get(1).map(|m| m.1.clone()),
        _ => None,
    });
    assert_eq!(sent.as_deref(), Some("merci, c'est note"), "the text written alone");
}

/// A message in a conversation: its summary is the conversation's, each message's own part
/// oldest first.
#[test]
fn the_assistant_summarizes_a_whole_conversation() {
    let mut s = sample_session("assistant-thread");
    s.run("assistant.settings", &json!({"url": "http://localhost:11434/v1", "model": "llama3"})).unwrap();
    let key = s.list.iter().find(|m| m.subject.starts_with("Re: Storyboard")).map(|m| m.key.clone()).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();

    s.take_jobs();
    s.run("assistant.summarize", &json!({})).unwrap();
    let asked = s.take_jobs().into_iter().find_map(|j| match j {
        Job::AskLlm { messages, .. } => Some(messages),
        _ => None,
    });
    let messages = asked.unwrap();
    assert!(messages[0].1.contains("conversation"), "{}", messages[0].1);
    let text = &messages[1].1;
    let (zoe, sam) = (text.find("Zoe Park").unwrap(), text.find("Sam Okafor").unwrap());
    assert!(zoe < sam, "oldest first: {text}");
}

/// Where a message goes: the model chooses among the account's folders and categories, and
/// only what it names among them is offered (a folder by its last name too, when it's alone).
#[test]
fn the_assistant_suggests_where_a_message_goes() {
    let mut s = sample_session("assistant-filing");
    s.run("assistant.settings", &json!({"url": "http://localhost:11434/v1", "model": "llama3"})).unwrap();
    s.run("category.create", &json!({"name": "Clients", "color": 2})).unwrap();
    let key = s.list.first().map(|m| m.key.clone()).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.take_jobs();
    let id = s.run("assistant.suggestFiling", &json!({})).unwrap()["asked"].as_u64().unwrap();
    let system = s.take_jobs().into_iter().find_map(|j| match j {
        Job::AskLlm { messages, .. } => messages.first().map(|m| m.1.clone()),
        _ => None,
    });
    let system = system.unwrap();
    assert!(system.contains("- Projects/Short film") && system.contains("- Clients"), "{system}");
    assert!(!system.contains("- Deleted Items") && !system.contains("- Drafts"), "{system}");
    s.apply(Event::LlmAnswered { id, text: "Here: {\"folder\": \"short film\", \"category\": \"clients\"}".into(), error: None });
    let f = s.assistant.as_ref().and_then(|a| a.filing.clone()).unwrap();
    assert_eq!(f.folder.map(|(path, shown)| (path.contains("Short"), shown)), Some((true, "Projects/Short film".to_string())));
    assert_eq!(f.category.as_deref(), Some("Clients"));
    // Names it doesn't have aren't offered.
    let id = s.run("assistant.suggestFiling", &json!({})).unwrap()["asked"].as_u64().unwrap();
    s.apply(Event::LlmAnswered { id, text: "{\"folder\": \"Invoices\", \"category\": \"\"}".into(), error: None });
    assert_eq!(s.assistant.as_ref().and_then(|a| a.filing.clone()), Some(Default::default()));
}

/// A summary is written in the interface's language whatever the mail's (a French window gave
/// English summaries of English mail, 07/11); a suggested reply keeps the mail's own language.
#[test]
fn the_assistant_summarizes_in_the_interface_language() {
    let system_asked = |s: &mut Session| {
        s.take_jobs().into_iter().find_map(|j| match j {
            Job::AskLlm { messages, .. } => messages.first().map(|m| m.1.clone()),
            _ => None,
        })
    };
    let mut s = sample_session("assistant-language");
    s.run("assistant.settings", &json!({"url": "http://localhost:11434/v1", "model": "llama3", "key": "k1"})).unwrap();
    let key = s.list.first().map(|m| m.key.clone()).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.assistant_language = "Français (fr)".into();
    s.take_jobs();
    s.run("assistant.summarize", &json!({})).unwrap();
    let system = system_asked(&mut s).unwrap();
    assert!(system.contains("Write in Français (fr), whatever language"), "{system}");
    s.run("assistant.close", &json!({})).unwrap();
    s.run("assistant.suggestReply", &json!({})).unwrap();
    let system = system_asked(&mut s).unwrap();
    assert!(system.contains("Write in the language the email is written in"), "{system}");
    done(s);
}

/// `OR` and brackets in a search (upstream #300): `a OR b` finds either, a group joins its
/// terms, `-( … )` negates them, and `OR` binds closer than the terms around it. The words are
/// the sample mailbox's, in different messages: the index narrows by either, never by both.
#[test]
fn a_search_takes_or_and_brackets() {
    let mut s = sample_session("search-or-brackets");
    let all = |s: &mut Session, q: &str| s.run("search.run", &json!({"query": q, "scope": "all"})).unwrap()["results"].as_u64().unwrap() as usize;
    let (a, b) = (all(&mut s, "storyboard"), all(&mut s, "festival"));
    let both = all(&mut s, "storyboard festival");
    assert!(a > 0 && b > 0, "both words are in the sample: {a}, {b}");
    let or = all(&mut s, "storyboard OR festival");
    assert_eq!(or, a + b - both, "OR finds what either side does");
    let grouped = all(&mut s, "(storyboard OR festival) is:read");
    assert!(grouped <= or, "a group joins its terms: {grouped} <= {or}");
    assert_eq!(grouped, all(&mut s, "storyboard is:read") + all(&mut s, "festival is:read") - all(&mut s, "storyboard festival is:read"));
    let neg = all(&mut s, "storyboard -(is:unread)");
    assert_eq!(neg, all(&mut s, "storyboard is:read"), "a negated group narrows");
    // A group that never closed reads as its terms.
    assert_eq!(all(&mut s, "(storyboard is:read"), all(&mut s, "storyboard is:read"));
    done(s);
}

/// A list of senders with a word finds the word from any of them (as 1.8 did), not only in a
/// message that names them all.
#[test]
fn a_list_of_senders_with_a_word_finds_it_from_either() {
    let mut s = sample_session("search-list-word");
    let all = |s: &mut Session, q: &str| s.run("search.run", &json!({"query": q, "scope": "all"})).unwrap()["results"].as_u64().unwrap() as usize;
    let (zoe, jun) = (all(&mut s, "from:zoe storyboard"), all(&mut s, "from:jun storyboard"));
    assert!(zoe > 0, "Zoe wrote about the storyboard");
    assert_eq!(all(&mut s, "from:zoe,jun storyboard"), zoe + jun);
    assert_eq!(all(&mut s, "from:zoe,jun"), all(&mut s, "from:zoe") + all(&mut s, "from:jun"));
    assert_eq!(all(&mut s, "storyboard (from:zoe OR from:jun)"), zoe + jun);
    done(s);
}
