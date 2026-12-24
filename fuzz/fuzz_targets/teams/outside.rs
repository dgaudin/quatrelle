// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! People outside the organisation in Teams: what is typed, what an agent gives and what another
//! organisation's word says of them, a line each, tried as an address, a domain, a file's host, a file's page
//! and a meeting's link. Never a panic, and each check gives a yes or nothing: an address is one name in the
//! quotes of `users('…')` and in a link, whatever it holds; a person is reached one way or not at all; a
//! drive is another organisation's only under `sharepoint.com`; two links join the same meeting only when
//! both are Teams' own.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::addr::trust::url_host;
use quatrelle_model::ical::is_teams_chat_link;
use quatrelle_model::mailto::percent_decode;
use quatrelle_model::pim::teams::{
    OUTSIDE_MAX, Person, Reached, chat_of_meeting, foreign_drive, is_object_id, outside_address, outside_address_ok, own_drive, own_drive_page,
    person_key, person_ok, personal_address, plain_domain, same_meeting, teams_meeting_url, teams_new_chat_link, typed_person,
};

/// The most lines of one input tried.
const LINES: usize = 8;
const OURS: &str = "00000000-0000-4000-8000-00000000c0c0";
const OWN_DOMAIN: &str = "contoso.example";

/// What ends a quoted name, or begins another part of a link.
const MARKS: &[char] = &['\'', ',', ':', '/', '\\', '?', '#', '&', '=', '"', '<', '>', '(', ')', ' '];

fn address(text: &str) {
    let Some(a) = outside_address(text) else {
        assert!(!outside_address_ok(text) && typed_person(text, &[]).is_none() && personal_address(text).is_none());
        assert!(teams_new_chat_link(&[text], OURS).is_none());
        return;
    };
    assert!(a.as_str() == text.trim() && a.as_str().len() <= OUTSIDE_MAX && a.as_str().matches('@').count() == 1, "{a:?}");
    assert!(!a.as_str().chars().any(|c| c.is_control() || c.is_whitespace() || (MARKS.contains(&c) && c != '\'')), "{a:?}");
    assert_eq!(plain_domain(a.domain()).as_deref(), Some(a.domain()));
    // One name inside its quotes, and the same once read back.
    for (encoded, bound) in [(true, a.bound_as(true)), (false, a.bound_as(false))] {
        assert!(bound.is_ascii() && !bound.contains(MARKS) && bound.contains('@') != encoded, "{bound:?}");
        assert_eq!(percent_decode(&bound).replace("''", "'"), a.as_str());
        assert!(!percent_decode(&bound).replace("''", "").contains('\''), "{bound:?}");
    }
    // Someone outside, or a personal account, or one of the organisation: one of the three.
    let own = [OWN_DOMAIN.to_string()];
    let typed = typed_person(text, &own);
    assert_eq!(typed.is_some(), personal_address(text).is_none() && a.domain() != OWN_DOMAIN, "{a:?}");
    if let Some(p) = typed {
        assert!(person_ok(&p) && p.outside() && person_key(&p) == a.as_str().to_ascii_lowercase(), "{p:?}");
        assert_eq!(p.reached(), Some(Reached::Typed { address: a.clone() }));
    }
    if let Some(link) = teams_new_chat_link(&[text, "ana@client.example"], OURS) {
        assert!(is_teams_chat_link(&link), "{link}");
        let users = link.split_once(&format!("?tenantId={OURS}&users=")).map(|(_, users)| users).unwrap_or_default();
        assert!(!users.contains(['&', '=', '#', '?']), "{link}");
        let named: Vec<String> = users.split(',').map(percent_decode).collect();
        assert!(named.first().is_some_and(|n| n == a.as_str()) && named.len() <= 2, "{link}");
    }
}

/// Someone made of these words, whichever they are.
fn person(id: &str, name: &str, address: &str, tenant: Option<&str>, guest: bool) {
    let p = Person { id: id.into(), name: name.into(), address: address.into(), guest, tenant: tenant.map(Into::into) };
    assert!(!person_ok(&p) || p.reached().is_some());
    match p.reached() {
        None => {}
        Some(Reached::Directory { id, .. }) => assert!(is_object_id(id) && !p.outside()),
        Some(Reached::Met { id, organisation }) => {
            assert!(is_object_id(id) && is_object_id(organisation) && outside_address_ok(&p.address) && !p.guest, "{p:?}");
        }
        Some(Reached::Typed { address }) => assert!(p.id.is_empty() && !p.guest && p.tenant.as_deref() == Some(address.domain()), "{p:?}"),
    }
}

fn host(host: &str, own: &str) {
    if foreign_drive(host, Some(own)) {
        assert!(host.to_ascii_lowercase().ends_with(".sharepoint.com") && !own_drive(host, own), "{host:?} {own:?}");
        // It is the host a browser goes to, not a part of another.
        assert_eq!(url_host(&format!("https://{host}/x")).as_deref(), Some(host));
        assert!(!foreign_drive(host, None) && !foreign_drive(host, Some(host)));
    }
}

fn links(a: &str, b: &str) {
    if own_drive_page(a, b) {
        assert!(url_host(a).is_some_and(|h| h.eq_ignore_ascii_case(b)), "{a:?} {b:?}");
    }
    assert_eq!(same_meeting(a, b), same_meeting(b, a));
    if same_meeting(a, b) {
        assert!(teams_meeting_url(a.trim()) && teams_meeting_url(b.trim()) && same_meeting(a, a), "{a:?} {b:?}");
    }
    if chat_of_meeting(a, Some(b), b) || chat_of_meeting(a, None, b) {
        assert!(teams_meeting_url(b.trim()), "{b:?}");
    }
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let lines: Vec<&str> = text.split('\n').take(LINES).collect();
    for a in &lines {
        address(a);
        if let Some(d) = plain_domain(a) {
            assert!(d.is_ascii() && d.contains('.') && !d.contains(MARKS) && plain_domain(&d).as_deref() == Some(d.as_str()), "{d:?}");
        }
        for b in &lines {
            host(a, b);
            links(a, b);
            person(a, "Ana Exemple", b, lines.first().copied(), false);
            person("", a, a, Some(b), data.len() % 2 == 1);
            person(b, a, a, None, true);
        }
    }
});
