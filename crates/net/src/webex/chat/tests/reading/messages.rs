// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The space on screen: its last page, its older ones, what is edited and what is gone.

use quatrelle_model::pim::webex::Mark;

use super::*;

/// `n` messages of Bruno's in the space `s0`, a minute apart, `m1` the oldest.
fn long(n: i64) -> Chat {
    let mut chat = account(2);
    let s = &mut chat.spaces[0];
    s.messages = (1..=n).rev().map(|i| message(&format!("m{i}"), "bruno", s.at - (n - i) * 60_000, &format!("Text {i}"))).collect();
    chat
}

fn texts(from: i64, to: i64) -> Vec<String> {
    (from..=to).map(|i| format!("Text {i}")).collect()
}

/// What was told of one space, however many events it took.
fn whole(told: &[Event]) -> (bool, Vec<String>) {
    let all = said(told);
    (all.iter().all(|(fresh, _)| *fresh), all.into_iter().flat_map(|(_, texts)| texts).collect())
}

fn edit(h: &Harness, m: &str, text: &str) {
    let now = h.ms();
    h.fake(|c| {
        let m = c.spaces[0].messages.iter_mut().find(|x| x["id"] == message_id(m)).unwrap();
        (m["text"], m["updated"]) = (json!(text), json!(rfc3339(now)));
    });
}

fn remove(h: &Harness, m: &str) {
    h.fake(|c| c.spaces[0].messages.retain(|x| x["id"] != message_id(m)));
}

/// Told from the copy at once, then by Webex; with its members and whether it can be written in.
#[test]
fn opened_from_the_copy_then_from_webex() {
    let mut h = harness(long(3));
    h.read_first();
    h.write("s0", "m4", "karim", 0, false);
    h.open("s0", true);
    let told = h.told();
    assert_eq!(said(&told), [(true, texts(1, 3))]);
    let opened = told.iter().find_map(|e| if let Event::Opened { members, may_write, .. } = e { Some((members.len(), *may_write)) } else { None });
    assert_eq!(opened, Some((3, MayWrite::Yes)));
    h.settle();
    assert_eq!(said(&h.told()), [(true, [texts(1, 3), vec!["Said m4".into()]].concat())]);
    // Then only what is new.
    h.during(30);
    assert_eq!(said(&h.told()), []);
    h.write("s0", "m5", "karim", 0, false);
    h.during(6);
    assert_eq!(said(&h.told()), [(true, vec!["Said m5".into()])]);
}

/// Edited, and deleted in the middle of a page: said so. At its end, it is asked for on its own.
#[test]
fn an_edit_and_a_deletion_show() {
    let mut h = harness(long(20));
    h.read_first();
    h.open("s0", true);
    h.settle();
    h.told();
    edit(&h, "m10", "Better");
    remove(&h, "m12");
    h.during(6);
    let now = changed(&h.told());
    assert_eq!(now.len(), 2, "{now:?}");
    assert_eq!((now[0].body.plain().as_str(), now[0].edited.is_some(), now[0].deleted), ("Better", true, None));
    assert_eq!((&now[1].id, now[1].body.plain().as_str(), now[1].deleted.is_some()), (&message_id("m12"), "", true));
    // The last one, and the first: no page says they are gone.
    let before = h.asked().len();
    let hold = format!("GET /v1/messages/{}", message_id("m20"));
    h.fake(|c| c.instead = vec![(Box::leak(hold.clone().into_boxed_str()), 200, c.spaces[0].messages[0].clone())]);
    remove(&h, "m20");
    remove(&h, "m1");
    h.during(60);
    assert_eq!(changed(&h.told()), []);
    assert_eq!(h.asked().iter().skip(before).filter(|c| c.starts_with(&hold)).count(), 1, "asked for once");
    // Asked for on its own, Webex says that it isn't there.
    h.fake(|c| c.instead.clear());
    remove(&h, "m19");
    h.during(60);
    let now = changed(&h.told());
    assert_eq!(now.iter().map(|m| (m.id.clone(), m.deleted.is_some())).collect::<Vec<_>>(), [(message_id("m19"), true)]);
}

/// Hostile or behind: an empty page, one with a row nobody can name, and one of a moment ago: nothing is
/// gone by them.
#[test]
fn a_page_that_may_be_wrong_deletes_nothing() {
    let mut h = harness(long(20));
    h.read_first();
    h.open("s0", true);
    h.settle();
    h.told();
    let page = format!("GET /v1/messages?roomId={}", space_id("s0"));
    let page: &'static str = Box::leak(page.into_boxed_str());
    let all = h.fake(|c| c.spaces[0].messages.clone());
    let but = |out: &str, more: Value| {
        let mut items: Vec<Value> = all.iter().filter(|m| m["id"] != message_id(out)).cloned().collect();
        items.push(more);
        json!({"items": items})
    };
    for answer in [json!({"items": []}), but("m10", json!({"errors": {"x": 1}})), but("m10", json!({"id": "../people/me", "text": "x"}))] {
        h.fake(|c| c.instead = vec![(page, 200, answer)]);
        h.during(10);
        assert_eq!(changed(&h.told()), []);
    }
    // Sent a moment ago, and not in the listing yet.
    h.fake(|c| c.instead.clear());
    h.write("s0", "now", "bruno", 10, false);
    h.during(5);
    h.write("s0", "after", "bruno", 0, false);
    remove(&h, "now");
    h.during(20);
    assert_eq!(changed(&h.told()), []);
    h.during(60);
    assert_eq!(changed(&h.told()).len(), 1, "a minute later, it is gone");
}

/// A page further up: the copy's at once, then Webex's, with what changed in it.
#[test]
fn an_older_page_is_the_copys_then_webexs() {
    let mut h = harness(long(230));
    h.read_first();
    h.open("s0", true);
    assert_eq!(whole(&h.told()), (true, texts(131, 230)));
    h.settle();
    assert_eq!(whole(&h.told()), (true, texts(131, 230)));
    let older = |h: &mut Harness, m: i64| {
        let at =
            h.fake(|c| crate::teams::graph::ms_of(c.spaces[0].messages[usize::try_from(230 - m).unwrap()]["created"].as_str().unwrap()).unwrap());
        h.job(Job::Older { chat: space_id("s0"), before: at });
        let copy = whole(&h.told());
        h.settle();
        (copy, h.told())
    };
    let more = |told: &[Event]| told.iter().rev().find_map(|e| if let Event::Messages { older, .. } = e { Some(*older) } else { None });
    let (copy, webex) = older(&mut h, 131);
    assert_eq!((copy, whole(&webex), more(&webex)), ((false, texts(131, 131)), (false, texts(32, 131)), Some(true)));
    let (_, webex) = older(&mut h, 32);
    assert_eq!((whole(&webex), more(&webex)), ((false, texts(1, 32)), Some(false)), "the beginning");
    // Read again after a change nobody saw.
    let gone = h.fake(|c| {
        let at = c.spaces[0].messages.iter().position(|m| m["id"] == message_id("m50")).unwrap();
        c.spaces[0].messages.remove(at)
    });
    edit(&h, "m60", "Better");
    h.job(Job::Older { chat: space_id("s0"), before: h.ms() - 1 });
    h.told();
    let at = crate::teams::graph::ms_of(gone["created"].as_str().unwrap()).unwrap() + 31 * 60_000;
    h.job(Job::Older { chat: space_id("s0"), before: at });
    let copy = whole(&h.told()).1;
    assert!(copy.contains(&"Text 50".to_string()) && copy.contains(&"Text 60".to_string()));
    h.settle();
    let told = h.told();
    let now: Vec<(String, bool)> = changed(&told).iter().map(|m| (m.body.plain(), m.deleted.is_some())).collect();
    assert_eq!(now, [("Better".into(), false), (String::new(), true)]);
    assert!(!whole(&told).1.contains(&"Text 50".to_string()));
}

/// More than a page came while it was closed: nothing skips over them. They are filled in, or what is
/// before them is let go of.
#[test]
fn more_than_a_page_leaves_no_hidden_hole() {
    for (came, open) in [(230, false), (900, false), (400, true)] {
        let mut h = harness(long(20));
        h.read_first();
        if open {
            h.open("s0", true);
            h.settle();
        }
        h.clock.sleep(8 * 3_600);
        let now = h.ms();
        h.fake(|c| {
            for i in 1..=came {
                c.spaces[0].messages.insert(0, message(&format!("n{i}"), "bruno", now - (came - i) * 20_000, &format!("New {i}")));
            }
            c.spaces[0].at = now;
        });
        h.told();
        h.during(240);
        let told = h.told();
        let r = h.w.sync.spaces.get(&space_id("s0")).unwrap().clone();
        assert_eq!(r.gap, None, "{came}");
        let kept: Vec<String> = h.w.copy.last_pages(&r, 5_000).iter().map(|m| m.body.plain()).collect();
        let whole: Vec<String> = texts(1, 20).into_iter().chain((1..=came).map(|i| format!("New {i}"))).collect();
        assert!(whole.ends_with(&kept), "{came}: a hole");
        if came == 900 {
            // Three pages, each with the last one of the page after it.
            assert!(r.more_before && kept.len() == 298, "{}", kept.len());
        } else {
            assert_eq!(kept.len(), whole.len());
        }
        assert_eq!(usize::try_from(row(&told, "s0").unwrap().unread).unwrap(), kept.len().min(usize::try_from(came).unwrap()));
        let recent = news(&told).len();
        assert!((29..=31).contains(&recent), "those of the last ten minutes: {recent}");
    }
}

/// How far it is read is this computer's.
#[test]
fn how_far_it_is_read_goes_forward_or_back_to_the_last() {
    let mut h = harness(account(3));
    h.read_first();
    for (m, who) in [("a", "karim"), ("b", "bruno")] {
        h.write("s1", m, who, 0, true);
        h.during(20);
    }
    let unread = |h: &mut Harness, mark: Mark| {
        h.job(Job::Mark { chat: space_id("s1"), mark });
        row(&h.told(), "s1").unwrap().unread
    };
    assert_eq!(row(&h.told(), "s1").unwrap().unread, 2);
    assert_eq!(unread(&mut h, Mark::UpTo(message_id("a"))), 1);
    assert_eq!(unread(&mut h, Mark::All), 0);
    assert_eq!(unread(&mut h, Mark::UpTo(message_id("a"))), 0, "never less than it was");
    assert_eq!(unread(&mut h, Mark::Unread), 1);
    assert_eq!(unread(&mut h, Mark::Unread), 1);
    h.during(700);
    let mut h = h.again();
    assert_eq!(row(&h.told(), "s1").unwrap().unread, 1, "kept");
    assert_eq!(unread(&mut h, Mark::UpTo("nobody".into())), 1);
}

/// An answer quotes what it answers, from the copy; else Webex is asked for it, once.
#[test]
fn an_answer_quotes_its_message() {
    let mut chat = long(120);
    let far = message_id("m2");
    chat.spaces[0].messages[0]["parentId"] = json!(message_id("m118"));
    chat.spaces[0].messages[1]["parentId"] = json!(far);
    chat.spaces[0].messages[2]["parentId"] = json!(message_id("never"));
    let mut h = harness(chat);
    h.read_first();
    h.open("s0", true);
    h.during(60);
    let told = h.told();
    let quotes = |m: &ChatMessage| {
        m.quoted
            .as_ref()
            .map(|q| (q.line.clone(), matches!(&q.sender, quatrelle_model::pim::teams::Sender::User { name, .. } if name == "Bruno Lemaire")))
    };
    let last = |told: &[Event], m: &str| {
        let all = told.iter().filter_map(|e| if let Event::Messages { messages, .. } = e { Some(messages.clone()) } else { None });
        all.flatten().find(|x| x.id == message_id(m)).unwrap()
    };
    let first = last(&told, "m120");
    assert_eq!(quotes(&first), Some(("Text 118".into(), true)));
    assert_eq!(first.thread.as_ref().map(|t| t.root.clone()), Some(message_id("m118")));
    let now = changed(&told);
    assert_eq!((now.len(), quotes(&now[0])), (1, Some(("Text 2".into(), true))));
    let asks = |h: &Harness, m: &str| h.asked().iter().filter(|c| **c == format!("GET /v1/messages/{}", message_id(m))).count();
    assert_eq!((asks(&h, "m2"), asks(&h, "never"), asks(&h, "m118")), (1, 1, 0));
    // Another that quotes the one nobody has: it isn't asked for again.
    h.write("s0", "m121", "karim", 0, false);
    h.fake(|c| c.spaces[0].messages[0]["parentId"] = json!(message_id("never")));
    h.during(30);
    assert_eq!(asks(&h, "never"), 1);
    h.fake(|c| c.spaces[0].messages.remove(0));
    h.during(120);
    // Kept: not asked for again, even by another start.
    let mut h = h.again();
    h.open("s0", true);
    assert_eq!(quotes(&last(&h.told(), "m119")), Some(("Text 2".into(), true)));
    h.during(60);
    assert_eq!(asks(&h, "m2"), 1);
    // The message quoted is deleted: so says the quote.
    remove(&h, "m118");
    h.told();
    h.during(6);
    let now = changed(&h.told());
    assert!(now.iter().any(|m| m.id == message_id("m120") && m.quoted.as_ref().is_some_and(|q| q.deleted && q.line.is_empty())), "{now:?}");
}

/// Where only the moderators write, or nobody.
#[test]
fn who_may_write_is_said() {
    let mut chat = account(4);
    chat.spaces[0].odd = json!({"isAnnouncementOnly": true});
    chat.spaces[1].odd = json!({"isAnnouncementOnly": true});
    chat.spaces[1].members[0]["isModerator"] = json!(true);
    chat.spaces[2].odd = json!({"isReadOnly": true});
    let mut h = harness(chat);
    h.read_first();
    for (n, may) in [(0, MayWrite::Moderators), (1, MayWrite::Yes), (2, MayWrite::ReadOnly), (3, MayWrite::Yes)] {
        h.open(&format!("s{n}"), true);
        let said = h.told().into_iter().find_map(|e| if let Event::Opened { may_write, .. } = e { Some(may_write) } else { None });
        assert_eq!(said, Some(may), "{n}");
    }
}

/// Offline from the start: the rows and the last page come from the copy, and nothing is asked.
#[test]
fn started_offline_the_copy_says_what_it_has() {
    let mut h = harness(long(130));
    h.read_first();
    h.during(20);
    let mut h = h.again();
    h.w.hear(Msg::Offline(true));
    let before = h.asked().len();
    assert_eq!(row(&h.told(), "s0").unwrap().last_line, "Bruno: Text 130");
    h.open("s0", true);
    h.during(60);
    assert_eq!(whole(&h.told()), (true, texts(31, 130)));
    h.job(Job::Older { chat: space_id("s0"), before: h.ms() });
    h.during(10);
    assert_eq!((whole(&h.told()), h.asked().len()), ((false, texts(31, 130)), before));
    // Online again, what was asked for comes.
    h.w.hear(Msg::Offline(false));
    h.settle();
    assert!(h.asked().len() > before);
}

/// A space opened before any list had it: a conversation just made.
#[test]
fn a_space_no_list_had_is_met() {
    let mut h = harness(account(2));
    h.read_first();
    let now = h.ms();
    h.fake(|c| c.spaces.push(group("made", now, &[("ana", "Hello")])));
    h.open("made", true);
    h.settle();
    let told = h.told();
    assert_eq!((said(&told), row(&told, "made").unwrap().unread), (vec![(true, vec!["Hello".into()])], 0));
    h.open("never", true);
    h.during(20);
    assert_eq!(gone(&h.told()), [space_id("never")]);
}

/// What the outbox reads to look for what it sent, and whether that goes back far enough.
#[test]
fn the_outbox_reads_the_last_pages() {
    use crate::webex::chat::sync::{fresh_page, mine, reaches, unsaid};
    let mut h = harness(long(230));
    h.read_first();
    let (chat, now) = (space_id("s0"), h.ms());
    let page = fresh_page(&mut h.w, &chat, 2).unwrap();
    assert_eq!(page.iter().map(|m| m.body.plain()).collect::<Vec<_>>(), texts(32, 230));
    let at = |n: usize| page[n].created;
    assert!(reaches(&h.w, &chat, at(0)) && reaches(&h.w, &chat, now) && !reaches(&h.w, &chat, at(0) - 1));
    // Sent here: in the copy at once, read so far; and what came just before it isn't missed.
    h.open("s0", false);
    h.during(1);
    h.told();
    h.write("s0", "theirs", "karim", 2, true);
    let mut m = page[0].clone();
    (m.id, m.created) = (message_id("sent"), h.ms());
    m.sender = quatrelle_model::pim::teams::Sender::User { id: me().id, name: String::new(), identity_type: None, tenant_id: None };
    h.fake(|c| {
        let sent = message("sent", "ana", h.ms(), "Text 32");
        c.spaces[0].messages.insert(0, sent);
    });
    mine(&mut h.w, &chat, m);
    let told = h.told();
    assert_eq!((said(&told).len(), row(&told, "s0").unwrap().unread), (1, 0));
    h.during(20);
    assert_eq!(said(&h.told()), [(true, vec!["Said theirs".into()])]);
    unsaid(&mut h.w, &chat, &message_id("sent"));
    assert!(changed(&h.told())[0].deleted.is_some());
    h.during(20);
    assert_eq!(changed(&h.told()), [], "still in Webex's listing a moment, it stays deleted");
    h.fake(|c| c.instead = vec![("GET /v1/messages?", 429, json!({}))]);
    assert_eq!(fresh_page(&mut h.w, &chat, 1), Err(ApiError::Busy { retry_after: None }));
}
