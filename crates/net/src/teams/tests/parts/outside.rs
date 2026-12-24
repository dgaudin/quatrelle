// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: a file sent to people of other organisations, each given it apart; who couldn't be, said by
//! their address, and nothing posted then.

use quatrelle_model::pim::teams::{Chat, MAX_MEMBERS, Member, Outgoing, REFUSED_MAX, own_drive_page};
use serde_json::Value;

use super::super::sync::run_as;
use super::*;
use crate::fake_graph::outside::{HOME, OTTO, THEIR_GROUP, VERA, ZOE_ID, with_clients};
use crate::teams::store::ChatRecord;

const OFFER: &str = "19:offer@thread.v2";
const OTTO_AND_ME: &str = "19:otto-and-me@unq.gbl.spaces";
const HOST: &str = "contoso-my.sharepoint.com";
const ZOE: &str = "19:zoe-and-me@unq.gbl.spaces";

/// The user's own group with Zoe, a colleague, Vera and Otto, of two other organisations; and a chat of the
/// user and Otto.
fn clients(change: impl FnOnce(&mut FakeTeams)) -> Run {
    let mut t = with_clients();
    let of = |t: &FakeTeams, a: &str| t.outside.people.iter().find(|o| o.user.mail == a).unwrap().user.clone();
    let (vera, otto) = (of(&t, VERA), of(&t, OTTO));
    let zoe = t.directory.iter().find(|u| u.id == ZOE_ID).unwrap().clone();
    t.chats.push(FakeChat::new(OFFER, "group", Some("Offer"), vec![t.me.clone(), zoe, vera, otto.clone()]));
    t.chats.push(FakeChat::new(OTTO_AND_ME, "oneOnOne", None, vec![t.me.clone(), otto]));
    change(&mut t);
    let mut r = run_as(t, HOME, |_| {});
    let listed = |r: &Run| r.record(OFFER).chat.members.len() >= 4 && !r.record(OTTO_AND_ME).chat.members.is_empty();
    assert!(r.turns_until(Duration::from_secs(30), listed), "the members never came");
    r
}

/// A guest of the user's organisation: one of its directory.
fn guest() -> FakeUser {
    FakeUser { mail: "gil@partner.example".into(), ..FakeUser::new("00000000-0000-4000-8000-0000000000e9", "Gil Exemple") }
}

/// Whom each share asked for, in order.
fn shares(r: &Run) -> Vec<serde_json::Value> {
    r.fake(|t| t.drive_files.invites.iter().map(|(_, body)| body["recipients"].clone()).collect())
}

fn offer() -> Vec<Part> {
    vec![Part::File { path: file("offer.pdf", &[7u8; 4_000]) }]
}

/// The one message going out in `chat`, as it is said, once it isn't sent.
fn unsent(r: &mut Run, chat: &str) -> Outgoing {
    assert!(until(r, |r| matches!(first_state(r), Some(OpState::NotSent { .. }))), "{:?}", r.ops());
    r.turns(Duration::from_secs(20));
    assert_eq!(r.hits("post"), 0, "nothing posted");
    let mut said = r.outbox_said(chat);
    assert_eq!(said.len(), 1, "{said:?}");
    said.remove(0)
}

fn why(o: &Outgoing) -> (Unsent, Option<&str>) {
    let OutState::NotSent { reason, code } = &o.state else { panic!("{o:?}") };
    (*reason, code.as_deref())
}

#[test]
fn each_person_outside_is_given_the_file_apart() {
    // The guest goes with the colleagues, by address.
    let guest = guest();
    let mut r = clients(|t| {
        t.guests.push(guest.id.clone());
        t.chats.iter_mut().find(|c| c.id == OFFER).unwrap().members.push(guest.clone());
    });
    r.send_with(OFFER, "1-1", "Our offer", offer());
    assert!(until(&mut r, |r| r.ops().is_empty()), "{:?}", r.ops());
    let asked = [json!([{"objectId": ZOE_ID}, {"email": "gil@partner.example"}]), json!([{"email": VERA}]), json!([{"email": OTTO}])];
    assert_eq!(shares(&r), asked);
    assert!(r.fake(|t| t.drive_files.invites.iter().all(|(_, b)| b["requireSignIn"] == true && b["roles"] == json!(["read"]))));
    assert_eq!((r.hits("uploadSession"), r.hits("post"), r.held(OFFER, "Our offer")), (1, 1, 1));
}

/// OneDrive refusing someone new, as people say it does: every one it refuses is said, by their addresses,
/// with the file's page; those it takes aren't; nothing is posted.
#[test]
fn who_couldnt_be_given_the_file_is_said_and_nothing_is_posted() {
    for (known, refused) in [(vec![], vec![VERA, OTTO]), (vec![VERA], vec![OTTO]), (vec![OTTO], vec![VERA])] {
        let mut r = clients(|t| {
            t.outside = std::mem::take(&mut t.outside).least_kind();
            known.iter().for_each(|a| t.invite_elsewhere(a));
        });
        r.send_with(OFFER, "1-1", "Our offer", offer());
        let o = unsent(&mut r, OFFER);
        assert_eq!(why(&o), (Unsent::OutsideNotShared, Some("HTTP 400 invalidRequest")), "{known:?}");
        assert_eq!(o.refused, refused, "{known:?}");
        assert!(o.page.as_deref().is_some_and(|p| own_drive_page(p, HOST) && p.contains("offer.pdf")), "{:?}", o.page);
        assert_eq!(shares(&r).len(), 3, "each asked for once: {known:?}");
    }
}

/// Shared once on OneDrive's page, then sent again: the message goes, its file never uploaded again.
#[test]
fn shared_on_onedrives_page_it_goes_at_the_next_try() {
    let mut r = clients(|t| t.outside.no_new_guest = true);
    r.send_with(OTTO_AND_ME, "1-1", "Our offer", offer());
    let o = unsent(&mut r, OTTO_AND_ME);
    assert_eq!(o.refused, [OTTO]);
    // Sent again too soon: the same, its page still known.
    r.w.job(Job::Retry { seq: o.seq });
    assert!(until(&mut r, |r| shares(r).len() == 2), "{:?}", r.ops());
    let again = unsent(&mut r, OTTO_AND_ME);
    assert_eq!((why(&again).0, &again.refused, &again.page), (Unsent::OutsideNotShared, &o.refused, &o.page));
    r.fake(|t| t.invite_elsewhere(OTTO));
    r.w.job(Job::Retry { seq: o.seq });
    assert!(until(&mut r, |r| r.ops().is_empty()), "{:?}", r.ops());
    assert_eq!((r.hits("uploadSession"), r.hits("item"), r.hits("post"), r.held(OTTO_AND_ME, "Our offer")), (1, 1, 1, 1));
}

/// A share answered 207 with an error for the one person asked for is a refusal of theirs too.
#[test]
fn a_share_that_fails_for_the_one_asked_for_names_them() {
    let mut r = clients(|t| t.drive_files.fail_share = vec![OTTO.into()]);
    r.send_with(OFFER, "1-1", "Our offer", offer());
    let o = unsent(&mut r, OFFER);
    assert_eq!((why(&o), &o.refused[..]), ((Unsent::OutsideNotShared, None), &[OTTO.to_string()][..]));
}

/// No answer, a server's error or Graph asking to wait isn't a refusal: the same person is asked for again,
/// those given the file aren't, and the message goes once.
#[test]
fn a_share_without_an_answer_is_made_again_for_them_alone() {
    let failing: [fn(&mut FakeTeams); 2] = [
        |t| {
            t.fail_next.insert("invite".into(), 1);
        },
        |t| t.throttle_once = Some("invite"),
    ];
    for fail in failing {
        let mut r = clients(|_| {});
        r.send_with(OFFER, "1-1", "Our offer", offer());
        assert!(until(&mut r, |r| shares(r).len() == 1), "{:?}", r.ops());
        r.fake(|t| {
            fail(t);
            t.answer_lost.insert("post".into(), 1);
            t.lost_retry_after = Some(1);
        });
        assert!(until(&mut r, |r| r.ops().is_empty()), "{:?}", r.ops());
        let to = |who: serde_json::Value| shares(&r).iter().filter(|s| **s == json!([who])).count();
        assert_eq!((to(json!({"objectId": ZOE_ID})), to(json!({"email": OTTO}))), (1, 1));
        assert_eq!((r.hits("invite"), r.hits("post"), r.held(OFFER, "Our offer")), (4, 1, 1), "{:?}", shares(&r));
    }
}

/// The file gone from OneDrive (404) says nothing of the person: nobody is named, no page is given.
#[test]
fn a_file_no_longer_there_names_nobody() {
    let mut r = clients(|t| {
        t.not_found_next.insert("invite".into(), 1);
    });
    r.send_with(OTTO_AND_ME, "1-1", "Our offer", offer());
    let o = unsent(&mut r, OTTO_AND_ME);
    assert_eq!((why(&o).0, o.refused.len(), o.page), (Unsent::NotShared, 0, None));
}

/// Files kept inside the organisation (File › Options › Teams): none is taken for someone outside, a guest
/// of the organisation among them, nor shared with someone who came since it was; a picture goes inside its
/// message, and a colleague's file goes.
#[test]
fn files_kept_inside_go_to_nobody_outside() {
    const GIL: &str = "19:gil-and-me@unq.gbl.spaces";
    let mut r = clients(|t| {
        let guest = guest();
        t.guests.push(guest.id.clone());
        t.chats.push(FakeChat::new(GIL, "oneOnOne", None, vec![t.me.clone(), guest]));
    });
    r.w.settings.files_outside = false;
    for (chat, local) in [(OFFER, "1-1"), (OTTO_AND_ME, "1-2"), (GIL, "1-6")] {
        r.send_with(chat, local, "Our offer", offer());
        assert_eq!(r.answered(chat), (0, local.to_string(), OutState::NotSent { reason: Unsent::NotShared, code: None }));
    }
    assert_eq!(r.hits("uploadSession"), 0);
    r.send_with(OTTO_AND_ME, "1-3", "", vec![Part::Picture { path: file("paste.png", &png(100)) }]);
    r.send_with(ZOE, "1-4", "For Zoe", offer());
    assert!(until(&mut r, |r| r.ops().is_empty()), "{:?}", r.ops());
    assert_eq!((r.hits("post"), shares(&r)), (2, vec![json!([{"objectId": ZOE_ID}])]));
    // Vera added to the chat since the copy read it.
    let vera = r.fake(|t| t.outside.people[0].user.clone());
    r.fake(|t| t.chat_mut(ZOE).unwrap().members.push(vera));
    r.send_with(ZOE, "1-5", "For Zoe alone", offer());
    assert!(until(&mut r, |r| matches!(first_state(r), Some(OpState::NotSent { reason: Unsent::NotShared, .. }))), "{:?}", r.ops());
    assert_eq!((shares(&r).len(), r.hits("post")), (1, 2), "shared with nobody");
}

/// A group another organisation made: its list refused, its members come with the chat itself; that refused
/// too, or cut short, nobody is given the file, and it is said so.
#[test]
fn a_group_made_elsewhere_is_shared_with_who_the_chat_itself_says() {
    let mut r = clients(|_| {});
    r.fake(|t| t.outside.no_members = true);
    r.send_with(THEIR_GROUP, "1-1", "Our plan", offer());
    assert!(until(&mut r, |r| r.ops().is_empty()), "{:?}", r.ops());
    assert_eq!((shares(&r), r.held(THEIR_GROUP, "Our plan")), (vec![json!([{"email": VERA}])], 1));

    let mut r = clients(|_| {});
    r.fake(|t| (t.outside.no_members, t.outside.no_expand) = (true, true));
    r.send_with(THEIR_GROUP, "1-1", "Our plan", offer());
    let o = unsent(&mut r, THEIR_GROUP);
    assert_eq!((why(&o), o.refused.len(), &o.page), ((Unsent::MembersUnknown, Some("HTTP 403 Forbidden")), 0, &None));
    assert!(shares(&r).is_empty());
    // One of the user's own organisation isn't asked for another way: its list is refused for a reason.
    let mut r = clients(|_| {});
    r.fake(|t| t.not_found_next.insert("members".into(), 1));
    let before = r.hits("chat");
    r.send_with(OTTO_AND_ME, "1-1", "Our plan", offer());
    assert_eq!((why(&unsent(&mut r, OTTO_AND_ME)).0, r.hits("chat")), (Unsent::NotShared, before));
}

/// The members a chat's own description holds are said to be all of them only when they are: a list cut short
/// would leave someone without the file.
#[test]
fn a_list_of_members_cut_short_is_never_taken_for_all_of_it() {
    use crate::teams::graph::expanded_members_of;
    let ana = json!({"userId": "a1", "email": "ana@client.example"});
    let read = |v: Value| {
        let (members, all) = expanded_members_of(&v);
        (members.len(), all)
    };
    assert_eq!(read(json!({"id": "x", "members": [ana]})), (1, true));
    assert_eq!(read(json!({"members": [ana], "members@odata.nextLink": "https://graph.example/more"})), (1, false));
    assert_eq!(read(json!({"members": vec![ana.clone(); MAX_MEMBERS + 1]})), (MAX_MEMBERS, false));
    for none in [json!({"id": "x"}), json!({"members": {"0": ana}}), json!(null)] {
        assert_eq!(read(none), (0, false));
    }

    // As the file's turn comes: nobody is given it, whom Graph does say either.
    let mut r = clients(|t| {
        let otto = t.outside.people.iter().find(|o| o.user.mail == OTTO).unwrap().user.clone();
        t.chat_mut(THEIR_GROUP).unwrap().members.push(otto);
    });
    r.fake(|t| (t.outside.no_members, t.outside.expand_most) = (true, Some(2)));
    r.send_with(THEIR_GROUP, "1-1", "Our plan", offer());
    assert_eq!(why(&unsent(&mut r, THEIR_GROUP)), (Unsent::MembersUnknown, None));
    assert!(shares(&r).is_empty());
}

/// Nobody known in a group made elsewhere, someone there without an address, or a list the user isn't in, which
/// isn't all of it: not taken, and said so, whoever made the conversation.
#[test]
fn a_group_whose_people_arent_known_takes_no_file() {
    let r = &mut clients(|_| {});
    let zoe = r.record(ZOE);
    r.w.copy.as_ref().unwrap().put_chat(&ChatRecord { chat: Chat { members: zoe.chat.members[1..].to_vec(), ..zoe.chat.clone() }, ..zoe }).unwrap();
    r.send_with(ZOE, "1-1", "Our plan", offer());
    assert_eq!(r.answered(ZOE), (0, "1-1".to_string(), OutState::NotSent { reason: Unsent::MembersUnknown, code: None }));
    let mut theirs = r.record(THEIR_GROUP);
    let known = theirs.chat.members.clone();
    for members in [Vec::new(), known.iter().cloned().map(|m| Member { address: String::new(), ..m }).collect(), known[1..].to_vec()] {
        theirs.chat.members = members;
        r.w.copy.as_ref().unwrap().put_chat(&theirs).unwrap();
        r.send_with(THEIR_GROUP, "1-1", "Our plan", offer());
        assert_eq!(r.answered(THEIR_GROUP), (0, "1-1".to_string(), OutState::NotSent { reason: Unsent::MembersUnknown, code: None }));
    }
    assert_eq!((r.ops().len(), r.hits("uploadSession")), (0, 0));
}

/// An address that isn't a plain one is never sent, and past [`REFUSED_MAX`] people outside a file isn't
/// taken: each is a request.
#[test]
fn only_so_many_people_outside_by_plain_addresses() {
    let mut r = clients(|_| {});
    let outsider = |i: usize| Member {
        user_id: format!("00000000-0000-4000-8000-{i:012x}"),
        address: format!("client{i}@client.example"),
        ..r.record(OTTO_AND_ME).chat.members.iter().find(|m| m.address == OTTO).unwrap().clone()
    };
    let with = |r: &mut Run, others: Vec<Member>| {
        let mut chat = r.record(OTTO_AND_ME);
        chat.chat.members.truncate(1);
        chat.chat.members.extend(others);
        r.w.copy.as_ref().unwrap().put_chat(&chat).unwrap();
        r.send_with(OTTO_AND_ME, "1-1", "Our offer", offer());
        r.answered(OTTO_AND_ME).0
    };
    let many: Vec<Member> = (0..=REFUSED_MAX).map(outsider).collect();
    for bad in ["x') or (1 eq 1@client.example", "ana@client", "ana@10.0.0.1", "ana@client.example\u{202E}"] {
        assert_eq!(with(&mut r, vec![Member { address: bad.into(), ..many[0].clone() }]), 0, "{bad}");
    }
    assert_eq!(with(&mut r, many.clone()), 0, "one too many");
    assert_ne!(with(&mut r, many[1..].to_vec()), 0, "as many as are asked for");
}

/// The page given is one on the user's own OneDrive, known: not known, none is. And a number that comes
/// again has nothing of the message that had it.
#[test]
fn a_files_page_is_the_users_own_and_goes_with_its_message() {
    let mut r = clients(|t| t.outside.no_new_guest = true);
    r.send_with(OTTO_AND_ME, "1-1", "Our offer", offer());
    let o = unsent(&mut r, OTTO_AND_ME);
    assert!(o.page.is_some());
    r.w.job(Job::Discard { seq: o.seq });
    r.w.settings.drive_host = None;
    r.send_with(OTTO_AND_ME, "1-2", "Our offer again", offer());
    let again = unsent(&mut r, OTTO_AND_ME);
    assert_eq!((again.seq, again.refused, again.page), (o.seq, vec![OTTO.to_string()], None));
}

/// The outbox read back from the copy, as at each start: whom it was refused to and its page aren't known any
/// more, and the message is said without its number, its file to be attached again.
#[test]
fn after_a_restart_the_copy_names_nobody() {
    let mut r = clients(|t| t.outside.no_new_guest = true);
    r.send_with(OTTO_AND_ME, "1-1", "Our offer", offer());
    unsent(&mut r, OTTO_AND_ME);
    crate::teams::outbox::opened(&mut r.w);
    r.turns(Duration::from_secs(20));
    let o = r.outbox_said(OTTO_AND_ME).pop().unwrap();
    assert_eq!((o.seq, why(&o).0, o.refused.len(), o.page), (0, Unsent::OutsideNotShared, 0, None));
    assert_eq!((shares(&r).len(), r.hits("post")), (1, 0));
}

/// The log says how many people outside were refused: never who, nor the page.
#[test]
fn logs_carry_no_address_nor_page_of_theirs() {
    let mut r = clients(|t| t.outside.no_new_guest = true);
    let tap = crate::fakes::logs::tap(|l| l.starts_with("teams: ") || l.starts_with("Teams copy: "));
    r.send_with(OFFER, "1-1", "Our offer", offer());
    unsent(&mut r, OFFER);
    let lines = tap.lines();
    assert!(lines.iter().any(|l| l.contains("refused to 2 of 2 people outside")), "{lines:?}");
    for line in &lines {
        let lower = line.to_lowercase();
        for private in ["vera", "otto", "quillworks", "fabrikam", "offer", "contoso", "http:", "https:", "sharingfailed@"] {
            assert!(!lower.contains(private), "{private:?} in the log: {line}");
        }
    }
}

fn two() -> Vec<Part> {
    vec![Part::File { path: file("offer.pdf", &[7u8; 4_000]) }, Part::File { path: file("prices.pdf", &[8u8; 5_000]) }]
}

/// Which file (by its place) was asked to be shared with whom, in order.
fn asked_for(r: &Run) -> Vec<(usize, serde_json::Value)> {
    r.fake(|t| {
        let place = |id: &str| t.drive_files.files.iter().position(|f| f.id == id).unwrap();
        t.drive_files.invites.iter().map(|(id, body)| (place(id), body["recipients"].clone())).collect()
    })
}

/// Every file to the organisation's people first, then each to the people outside.
#[test]
fn files_go_outside_once_every_colleague_has_them() {
    let mut r = clients(|_| {});
    r.send_with(OFFER, "1-1", "Our offer", two());
    assert!(until(&mut r, |r| r.ops().is_empty()), "{:?}", r.ops());
    let (zoe, vera, otto) = (json!([{"objectId": ZOE_ID}]), json!([{"email": VERA}]), json!([{"email": OTTO}]));
    let wanted = [(0, zoe.clone()), (1, zoe), (0, vera.clone()), (0, otto.clone()), (1, vera), (1, otto)];
    assert_eq!(asked_for(&r), wanted);
    assert_eq!((r.hits("post"), r.held(OFFER, "Our offer")), (1, 1));
}

/// What keeps a file from the user's own colleagues has given nothing to anyone outside; one refused outside,
/// the files after it are given to nobody there.
#[test]
fn a_file_that_cant_be_shared_leaves_nothing_outside() {
    let mut r = clients(|t| t.drive_files.fail_share = vec![ZOE_ID.into()]);
    r.send_with(OFFER, "1-1", "Our offer", two());
    assert_eq!(why(&unsent(&mut r, OFFER)).0, Unsent::NotShared);
    assert!(asked_for(&r).iter().all(|(_, who)| who[0].get("email").is_none()), "{:?}", asked_for(&r));

    let mut r = clients(|t| t.drive_files.fail_share = vec![OTTO.into()]);
    r.send_with(OFFER, "1-1", "Our offer", two());
    let o = unsent(&mut r, OFFER);
    assert_eq!((why(&o).0, &o.refused[..]), (Unsent::OutsideNotShared, &[OTTO.to_string()][..]));
    assert!(asked_for(&r).iter().all(|(file, who)| *file == 0 || who[0].get("email").is_none()), "{:?}", asked_for(&r));
    // The file refused is the one its page is of.
    assert!(o.page.as_deref().is_some_and(|p| p.contains("offer.pdf")), "{:?}", o.page);

    // Nobody inside, and the second file gone since: the first was given to nobody.
    let mut r = clients(|_| {});
    let (first, second) = (file("offer.pdf", &[7u8; 4_000]), file("prices.pdf", &[8u8; 5_000]));
    r.send_with(OTTO_AND_ME, "1-1", "Our offer", [&first, &second].map(|path| Part::File { path: path.clone() }).to_vec());
    std::fs::remove_file(&second).unwrap();
    assert_eq!(why(&unsent(&mut r, OTTO_AND_ME)).0, Unsent::FileGone);
    assert_eq!((r.hits("uploadSession"), shares(&r).len()), (1, 0));
}

/// The engine let by a file for a chat not accepted yet: nothing goes up nor is shared, and the file stays in the
/// message, which goes once they are accepted and the user sends it again. Who is there wasn't known: they are said
/// first, as anyone the user wasn't told of.
#[test]
fn a_file_kept_from_a_stranger_stays_in_its_message() {
    for known in [true, false] {
        let mut r = clients(|_| {});
        let mut theirs = ChatRecord { vetted: Some(false), ..r.record(OTTO_AND_ME) };
        if !known {
            theirs.chat.members.clear();
        }
        r.w.copy.as_ref().unwrap().put_chat(&theirs).unwrap();
        r.send_with(OTTO_AND_ME, "1-1", "Our offer", offer());
        let o = unsent(&mut r, OTTO_AND_ME);
        assert_eq!((why(&o), o.parts.len()), ((Unsent::NotAccepted, None), 1), "known: {known}");
        assert!(o.seq != 0 && o.parts[0].name == "offer.pdf", "{o:?}");
        assert_eq!((r.hits("uploadSession"), shares(&r).len()), (0, 0));
        r.w.job(Job::Vet { chat: OTTO_AND_ME.into() });
        r.w.job(Job::Retry { seq: o.seq });
        if !known {
            let o = unsent(&mut r, OTTO_AND_ME);
            assert_eq!((why(&o).0, &o.refused[..]), (Unsent::OutsideChanged, &[OTTO.to_string()][..]));
            r.w.job(Job::Retry { seq: o.seq });
        }
        assert!(until(&mut r, |r| r.ops().is_empty()), "{:?}", r.ops());
        assert_eq!((shares(&r), r.hits("post"), r.held(OTTO_AND_ME, "Our offer")), (vec![json!([{"email": OTTO}])], 1, 1));
    }
}

/// A file written for colleagues, in a group one of them began, where someone outside is by the time it goes: before
/// it went up, or while it did. It is given to nobody, and stays in its message; once they are accepted, who it goes
/// to is said first, as they weren't there when it was written.
#[test]
fn a_file_waiting_is_given_to_nobody_once_someone_outside_came_in() {
    const PLAN: &str = "19:plan@thread.v2";
    for going_up in [false, true] {
        let mut r = clients(|t| {
            let zoe = t.directory.iter().find(|u| u.id == ZOE_ID).unwrap().clone();
            t.chats.push(FakeChat::new(PLAN, "group", Some("Plan"), vec![t.me.clone(), zoe]));
        });
        assert!(r.turns_until(Duration::from_secs(30), |r| r.record(PLAN).chat.members.len() == 2));
        let copy = r.w.copy.as_ref().unwrap();
        copy.put_chat(&ChatRecord { vetted: Some(false), ..r.record(PLAN) }).unwrap();
        r.w.work_offline(!going_up);
        r.send_with(PLAN, "1-1", "Between us", offer());
        if going_up {
            assert!(until(&mut r, |r| r.hits("uploadSession") == 1), "{:?}", r.ops());
        }
        r.fake(|t| {
            let vera = t.outside.people.iter().find(|o| o.user.mail == VERA).unwrap().user.clone();
            let c = t.chat_mut(PLAN).unwrap();
            c.members.push(vera);
            c.updated = Some(rfc3339(NOW + MINUTE));
        });
        r.w.work_offline(false);
        // Past what was read before the file went up.
        r.turns_every(Duration::from_secs(12), Duration::from_secs(12));
        let o = unsent(&mut r, PLAN);
        assert_eq!((why(&o), o.parts.len()), ((Unsent::NotAccepted, None), 1), "going up: {going_up}");
        assert_eq!((r.hits("uploadSession"), shares(&r).len()), (u32::from(going_up), 0));
        r.w.job(Job::Vet { chat: PLAN.into() });
        r.w.job(Job::Retry { seq: o.seq });
        let o = unsent(&mut r, PLAN);
        assert_eq!((why(&o).0, &o.refused[..]), (Unsent::OutsideChanged, &[VERA.to_string()][..]));
        assert!(shares(&r).is_empty());
        r.w.job(Job::Retry { seq: o.seq });
        assert!(until(&mut r, |r| r.ops().is_empty()), "{:?}", r.ops());
        assert_eq!((r.hits("post"), r.held(PLAN, "Between us")), (1, 1));
    }
}

/// Someone outside put in the chat since the message was taken, whom the user wasn't told of: nobody is given
/// anything, and all those outside are said, the new one first. Sent again, it goes to them. A guest is one too;
/// a colleague isn't.
#[test]
fn someone_outside_who_came_since_is_said_before_they_are_given_anything() {
    const PLAN: &str = "19:plan@thread.v2";
    let guest = guest();
    let of = |t: &FakeTeams, a: &str| t.outside.people.iter().find(|o| o.user.mail == a).unwrap().user.clone();
    for (new, address) in [(None, OTTO), (Some(guest.clone()), "gil@partner.example")] {
        let mut r = clients(|t| {
            t.guests.push(guest.id.clone());
            let zoe = t.directory.iter().find(|u| u.id == ZOE_ID).unwrap().clone();
            t.chats.push(FakeChat::new(PLAN, "group", Some("Plan"), vec![t.me.clone(), zoe, of(t, VERA)]));
        });
        assert!(r.turns_until(Duration::from_secs(30), |r| r.record(PLAN).chat.members.len() == 3));
        r.fake(|t| {
            let new = new.clone().unwrap_or_else(|| of(t, OTTO));
            t.chat_mut(PLAN).unwrap().members.push(new);
        });
        r.send_with(PLAN, "1-1", "Our offer", offer());
        let o = unsent(&mut r, PLAN);
        assert_eq!((why(&o), &o.page), ((Unsent::OutsideChanged, None), &None));
        assert_eq!(o.refused, [address, VERA]);
        assert!(shares(&r).is_empty(), "{:?}", shares(&r));
        r.w.job(Job::Retry { seq: o.seq });
        assert!(until(&mut r, |r| r.ops().is_empty()), "{:?}", r.ops());
        assert_eq!((r.hits("uploadSession"), r.hits("post"), r.held(PLAN, "Our offer")), (1, 1, 1));
        assert!(shares(&r).iter().any(|s| s.to_string().contains(address)));
    }
    let mut r = clients(|_| {});
    r.fake(|t| {
        let paul = FakeUser::new("00000000-0000-4000-8000-0000000000ea", "Paul Exemple");
        t.directory.push(paul.clone());
        t.chat_mut(OFFER).unwrap().members.push(paul);
    });
    r.send_with(OFFER, "1-1", "Our offer", offer());
    assert!(until(&mut r, |r| r.ops().is_empty()), "a colleague: {:?}", r.ops());
}

/// Someone who comes between two files of a message isn't left without the first: a colleague is given it before
/// the message goes; someone outside is said first, then given both.
#[test]
fn whoever_comes_between_two_files_is_given_both() {
    let paul = FakeUser::new("00000000-0000-4000-8000-0000000000ea", "Paul Exemple");
    let guest = guest();
    for (new, id, outside) in [(paul.clone(), json!({"objectId": paul.id}), false), (guest.clone(), json!({"email": guest.mail}), true)] {
        let mut r = clients(|t| {
            t.directory.push(paul.clone());
            t.guests.push(guest.id.clone());
        });
        r.send_with(OFFER, "1-1", "Our offer", two());
        // The first file is shared with everyone outside when they come, the members read long before.
        assert!(until(&mut r, |r| shares(r).len() == 4), "{:?}", shares(&r));
        r.fake(|t| t.chat_mut(OFFER).unwrap().members.push(new));
        r.turns_every(Duration::from_secs(61), Duration::from_secs(61));
        if outside {
            let o = unsent(&mut r, OFFER);
            assert_eq!((why(&o).0, o.refused[0].as_str()), (Unsent::OutsideChanged, "gil@partner.example"));
            r.w.job(Job::Retry { seq: o.seq });
        }
        assert!(until(&mut r, |r| r.ops().is_empty()), "{:?}", r.ops());
        let given: std::collections::BTreeSet<usize> =
            asked_for(&r).into_iter().filter(|(_, who)| who.as_array().is_some_and(|w| w.contains(&id))).map(|(file, _)| file).collect();
        assert_eq!(given.into_iter().collect::<Vec<_>>(), [0, 1]);
        assert_eq!((r.hits("uploadSession"), r.hits("post")), (2, 1));
    }
}

/// Every file shared, and Teams refusing the message: sent again, they are shared with whoever is there then, and
/// someone outside who came since is said first.
#[test]
fn a_message_refused_is_shared_again_when_sent_again() {
    let mut r = clients(|_| {});
    r.fake(|t| t.forbid_post.push(OTTO_AND_ME.into()));
    r.send_with(OTTO_AND_ME, "1-1", "Our offer", offer());
    assert!(until(&mut r, |r| matches!(first_state(r), Some(OpState::NotSent { reason: Unsent::Refused, .. }))), "{:?}", r.ops());
    assert_eq!((shares(&r).len(), r.hits("post")), (1, 1));
    r.fake(|t| {
        t.forbid_post.clear();
        let vera = t.outside.people.iter().find(|o| o.user.mail == VERA).unwrap().user.clone();
        let c = t.chat_mut(OTTO_AND_ME).unwrap();
        (c.kind, c.members) = ("group", [c.members.clone(), vec![vera]].concat());
    });
    let seq = r.ops()[0].seq;
    r.w.job(Job::Retry { seq });
    assert!(until(&mut r, |r| matches!(first_state(r), Some(OpState::NotSent { reason: Unsent::OutsideChanged, .. }))), "{:?}", r.ops());
    assert_eq!((r.outbox_said(OTTO_AND_ME)[0].refused.clone(), r.hits("post")), (vec![VERA.to_string(), OTTO.to_string()], 1));
    r.w.job(Job::Retry { seq });
    assert!(until(&mut r, |r| r.ops().is_empty()), "{:?}", r.ops());
    assert_eq!((r.hits("uploadSession"), r.hits("post")), (1, 2));
}

/// Someone Graph names in no way its answers are known to: the file can't be said to go to everyone.
#[test]
fn someone_who_cant_be_named_keeps_the_file_here() {
    for bare in [false, true] {
        let mut r = clients(|_| {});
        r.fake(|t| {
            let nobody = FakeUser { id: String::new(), ..FakeUser::new("", "Nobody Exemple") };
            t.chat_mut(OFFER).unwrap().members.push(nobody);
            t.outside.bare_members = bare;
        });
        r.send_with(OFFER, "1-1", "Our offer", offer());
        assert_eq!(why(&unsent(&mut r, OFFER)).0, Unsent::MembersUnknown, "no id at all: {bare}");
        assert!(shares(&r).is_empty());
    }
}

/// `/members` says the user alone of a group made elsewhere: its members come with the chat itself.
#[test]
fn a_group_made_elsewhere_that_says_the_user_alone_is_asked_another_way() {
    let mut r = clients(|_| {});
    r.fake(|t| t.outside.members_most = Some(1));
    r.send_with(THEIR_GROUP, "1-1", "Our plan", offer());
    assert!(until(&mut r, |r| r.ops().is_empty()), "{:?}", r.ops());
    assert_eq!((shares(&r), r.held(THEIR_GROUP, "Our plan")), (vec![json!([{"email": VERA}])], 1));
}
