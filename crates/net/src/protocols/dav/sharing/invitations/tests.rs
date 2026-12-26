// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Invitations as hostile text: whole or not at all, on one line, bounded, given back escaped.

use super::*;

fn message(uid: &str, by: &str, name: &str, state: &str) -> String {
    format!(
        "<x:notification xmlns=\"DAV:\" xmlns:x=\"{CS}\"><x:dtstamp>20261201T100000Z</x:dtstamp><x:invite-notification><x:uid>{uid}</x:uid><href>mailto:me@studio.example</href>\
         <x:{state}/><x:access><x:read/></x:access><x:hosturl><href>/cal/ana/work/</href></x:hosturl>\
         <x:organizer><href>{by}</href><x:common-name>{name}</x:common-name></x:organizer><x:summary>{name}</x:summary></x:invite-notification></x:notification>"
    )
}

#[test]
fn an_invitation_is_read_whole_or_not_at_all() {
    let good = message("u1", "mailto:ana@studio.example", "Ana", "invite-noresponse");
    let (i, state) = invitation_in(&good).expect("read");
    assert_eq!(
        (i.uid.as_str(), i.host.as_str(), i.address.as_str(), i.write, state),
        ("u1", "/cal/ana/work/", "ana@studio.example", false, InvitationState::Waiting)
    );
    for cut in 0..good.len() - 1 {
        assert!(good.get(..cut).is_none_or(|t| invitation_in(t).is_none()), "cut at {cut}");
    }
    for (state, is) in
        [("invite-accepted", InvitationState::Accepted), ("invite-declined", InvitationState::Declined), ("invite-deleted", InvitationState::Gone)]
    {
        assert_eq!(invitation_in(&message("u1", "mailto:a@x.example", "Ana", state)).unwrap().1, is);
    }
    assert!(invitation_in(&message("u1", "mailto:a@x.example", "Ana", "invite-later")).is_none(), "a state it doesn't have");
    // Who it's from is what's answered: hidden characters there, or in what's given back, and it isn't listed.
    assert!(invitation_in(&message("u1", "mailto:a\u{202e}@x.example", "Ana", "invite-noresponse")).is_none());
    assert!(invitation_in(&message("u\u{200b}1", "mailto:a@x.example", "Ana", "invite-noresponse")).is_none());
    assert!(invitation_in(&message(&"u".repeat(ID_BYTES + 1), "mailto:a@x.example", "Ana", "invite-noresponse")).is_none());
    let (i, _) = invitation_in(&message("u1", "mailto:a@x.example", &format!("A\u{202e}na\nx{}", "y".repeat(5000)), "invite-noresponse")).unwrap();
    assert!(i.from.chars().count() <= PERMISSION_NAME_CHARS && !i.from.contains(['\n', '\u{202e}']), "{:?}", i.from);
}

#[test]
fn a_listing_is_bounded_and_whole() {
    let one = |n: usize| {
        format!(
            "<response><href>/n/{n}.xml</href><propstat><prop><x:notificationtype><x:invite-notification/></x:notificationtype></prop></propstat></response>"
        )
    };
    let all: String = (0..MAX_SHARE_INVITATIONS + 1).map(one).collect();
    let xml = format!("<multistatus xmlns=\"DAV:\" xmlns:x=\"{CS}\">{all}</multistatus>");
    let (hrefs, more) = notifications_in(&xml).unwrap();
    assert!(hrefs.len() == MAX_SHARE_INVITATIONS && more);
    assert!(notifications_in(xml.get(..xml.len() - 20).unwrap()).is_err(), "cut midway");
}

#[test]
fn an_answer_gives_back_what_came_escaped() {
    let i = ShareInvitation {
        uid: "a<b>&\"".into(),
        host: "/cal/a&b/".into(),
        to: "mailto:me@studio.example".into(),
        calendar: "</cs:invite-reply>".into(),
        ..Default::default()
    };
    let doc = crate::ews::parse(&reply_xml(&i, Some(&i.calendar)));
    let r = doc.child("invite-reply").unwrap();
    assert_eq!(r.text_of("in-reply-to"), Some(i.uid.as_str()));
    assert_eq!(r.child("hosturl").and_then(|h| h.text_of("href")), Some(i.host.as_str()));
    assert!(r.child("invite-accepted").is_some() && r.child("invite-declined").is_none());
    assert_eq!(r.text_of("summary"), Some(i.calendar.as_str()));
}
