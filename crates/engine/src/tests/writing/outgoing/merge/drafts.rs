// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a mail merge kept as a draft, and ordinary mail beside it, which knows nothing of
//! any of this.

use super::*;

/// The draft kept last: its source.
fn draft(s: &mut Session) -> Vec<u8> {
    s.run("compose.saveDraft", &json!({})).unwrap();
    let jobs = s.take_jobs();
    jobs.into_iter()
        .find_map(|j| match j {
            Job::SaveDraft { raw, .. } => Some(raw),
            _ => None,
        })
        .unwrap()
}

/// `raw` opened from Drafts again.
fn open(s: &mut Session, id: &str, raw: &[u8]) {
    s.run("compose.close", &json!({"save": false})).unwrap();
    let store = s.store.clone().unwrap();
    let mut st = store.load_folder(id, "Drafts").unwrap_or_default();
    st.validity = 1;
    let key = MessageKey { account: id.into(), folder: "Drafts".into(), validity: 1, uid: st.uid_next.max(1) };
    st.uid_next = key.uid + 1;
    let flags = quatrelle_model::Flags { draft: true, seen: true, ..Default::default() };
    st.messages = vec![quatrelle_mime::summary_from_full(raw, key.clone(), flags, 0, NOW)];
    store.save_folder(id, "Drafts", &st).unwrap();
    store.write_body(&key, raw).unwrap();
    s.apply(Event::FolderChanged { account: id.into(), folder: "Drafts".into() });
    s.run("folder.open", &json!({"account": id, "folder": "Drafts"})).unwrap();
    s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
}

/// A draft keeps that it's a mail merge, its fields, what's written where they're empty and its
/// people, in Bcc: sent by another program as it stands, nobody would see the others. Opened
/// again, what's said of them is what the contacts say now.
#[test]
fn a_draft_is_a_mail_merge_again() {
    let (mut s, id) = session("merge-draft", "imap");
    let mut names = quatrelle_model::merge::names();
    names.insert(quatrelle_model::merge::Detail::FirstName, "Prénom".into());
    s.set_merge_names(names);
    merge(&mut s, THREE, "Bonjour «Prénom»", "Voici, «Prénom»");
    s.run("compose.mergeFallback", &json!({"field": "Prénom", "text": "à tous"})).unwrap();
    let raw = draft(&mut s);
    let p = quatrelle_mime::parse(&raw).unwrap();
    assert!(p.to.is_empty(), "{:?}", p.to);
    assert_eq!(p.bcc.len(), 3);
    // Opened in another language: this message keeps its own words.
    s.set_merge_names(quatrelle_model::merge::names());
    let uid = s.people("claire")[0].card.uid.clone();
    s.update_card(&uid, |c| c.given = "Clara".into()).unwrap();
    open(&mut s, &id, &raw);
    let c = s.compose.clone().unwrap();
    assert_eq!((c.bcc.as_str(), c.subject.as_str()), ("", "Bonjour «Prénom»"));
    assert_eq!(s.merge_now().unwrap().stop, None);
    s.outbox.clear();
    send(&mut s);
    let all = waiting(&s);
    assert_eq!(all.iter().map(|(_, raw)| read(raw).subject).collect::<Vec<_>>(), ["Bonjour Clara", "Bonjour à tous", "Bonjour à tous"]);
    assert!(all.iter().all(|(_, raw)| !raw.contains("X-Quatrelle")));
    done_with(s);
}

/// Every one of a long list is in its draft, past what an ordinary message's field keeps.
#[test]
fn a_draft_keeps_everyone() {
    let (mut s, id) = session("merge-draft-many", "imap");
    let many: String = (0..700).map(|n| format!("p{n}@studio.example; ")).collect();
    merge(&mut s, &many, "Hello", "Hi");
    let raw = draft(&mut s);
    assert_eq!(quatrelle_mime::parse(&raw).unwrap().bcc.len(), 700);
    open(&mut s, &id, &raw);
    assert_eq!(s.merge_now().unwrap().list.people.len(), 700);
    done_with(s);
}

/// A file's rows aren't kept with a draft: it asks for the file again, and nothing goes without.
#[test]
fn a_draft_asks_for_its_file_again() {
    let (mut s, id) = session("merge-draft-file", "imap");
    merge(&mut s, "", "«Case»", "Hi");
    s.run("compose.mergeFile", &json!({"name": "list.csv", "data": b"Mail,Case\nclaire@studio.example,12\n".to_vec()})).unwrap();
    let raw = draft(&mut s);
    assert!(!String::from_utf8_lossy(&raw).contains("claire@studio.example"));
    open(&mut s, &id, &raw);
    let m = s.compose.as_ref().unwrap().merge.clone().unwrap();
    assert_eq!((m.file_gone.as_deref(), m.file.is_none()), (Some("list.csv"), true));
    assert_eq!(s.merge_now().unwrap().stop, Some(why("take the mail merge's list again")));
    assert!(s.run("compose.send", &json!({})).is_err());
    s.run("compose.mergeFile", &json!({"name": "list.csv", "data": b"Mail,Case\nclaire@studio.example,12\n".to_vec()})).unwrap();
    assert_eq!(summary(&mut s).count, 1);
    done_with(s);
}

/// Ordinary mail is as it was: the digest of a message, its draft and its Outbox entry, to the
/// letter.
#[test]
fn ordinary_mail_is_as_it_was() {
    use std::hash::{Hash, Hasher};
    let (mut s, id) = session("merge-ordinary", "imap");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": THREE, "subject": "«First name»", "body": "Dear «First name»"})).unwrap();
    let c = s.compose.clone().unwrap();
    let mut h = std::hash::DefaultHasher::new();
    (&c.to, &c.cc, &c.bcc, &c.subject, &c.body, &c.tables).hash(&mut h);
    assert_eq!(c.fingerprint(), h.finish());
    assert!(!serde_json::to_string(&c).unwrap().contains("merge"));
    let raw = draft(&mut s);
    assert!(!String::from_utf8_lossy(&raw).contains(quatrelle_mime::OPTIONS_HEADER));
    assert_eq!(quatrelle_mime::parse(&raw).unwrap().to.len(), 3);
    assert_eq!(s.merge_now(), None);
    // Its fields are words like others.
    s.run("compose.update", &json!({"sendAfter": NOW + 3600})).unwrap();
    s.run("compose.send", &json!({"checked": true})).unwrap();
    let all = waiting(&s);
    assert_eq!((all.len(), read(&all[0].1).subject.as_str()), (1, "«First name»"));
    let kept = std::fs::read_dir(s.store.as_ref().unwrap().root().join(&id).join("outbox"))
        .map(|d| d.flatten().map(|e| e.file_name().into_string().unwrap()).collect::<Vec<_>>());
    assert!(kept.is_ok_and(|names| names.len() == 2), "a message and its bookkeeping, nothing more");
    done_with(s);
}

/// One changed, once turned into a mail merge: kept again as a draft when what it's written with
/// changes.
#[test]
fn its_draft_is_kept_again_when_the_merge_changes() {
    let (mut s, _) = session("merge-digest", "imap");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": THREE, "body": "Hi"})).unwrap();
    let mut seen = vec![s.compose.as_ref().unwrap().fingerprint()];
    s.run("compose.merge", &json!({})).unwrap();
    seen.push(s.compose.as_ref().unwrap().fingerprint());
    s.run("compose.mergeFallback", &json!({"field": "City", "text": "there"})).unwrap();
    seen.push(s.compose.as_ref().unwrap().fingerprint());
    let distinct: std::collections::HashSet<&u64> = seen.iter().collect();
    assert_eq!(distinct.len(), 3);
    // Looking at one isn't a change.
    s.run("compose.mergePreview", &json!({"person": 1})).unwrap();
    assert_eq!(s.compose.as_ref().unwrap().fingerprint(), seen[2]);
    done_with(s);
}

/// A draft with people in To beside those in Bcc (another program put them there): each is still
/// one of the list.
#[test]
fn the_people_of_a_draft_changed_elsewhere_stay_apart() {
    let (mut s, id) = session("merge-draft-elsewhere", "imap");
    merge(&mut s, THREE, "Hello", "Hi");
    let raw = String::from_utf8(draft(&mut s)).unwrap();
    let raw = raw.replacen("Subject:", "To: dan@studio.example\r\nSubject:", 1);
    open(&mut s, &id, raw.as_bytes());
    let now = s.merge_now().unwrap();
    assert_eq!((now.list.people.len(), now.stop), (4, None), "{}", s.compose.as_ref().unwrap().to);
    done_with(s);
}
