// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An Exchange server found from an address, against mail servers that ask for one sign-in or
//! another: what is taken for one, what isn't, and what the question says.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::ews::TEST_BASES;
use crate::fakes::fake_oidc::announcing::{Announced, BASIC, Doc, Front, bearer};

/// The names the servers are reached under; each serves on this computer.
const NAMED: &str = "autodiscover.exchange.example.org";
const PLAIN: &str = "exchange.example.org";

const AUTHORITY: &str = "https://mail.exchange.example.org/adfs/oauth2/authorize";

fn front(status: u16, challenges: &[&str], ews: Option<u16>) -> Front {
    let challenges = challenges.iter().map(ToString::to_string).collect();
    Front::start(|_| Announced { status, ews, ..Announced::new(challenges, Doc::Status(404)) })
}

/// What a search finds for an address whose Autodiscover hosts are these, each under its name.
fn search(fronts: &[(&Front, &str)]) -> (String, Option<Found>) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    crate::stream::test_loopback(&[NAMED, PLAIN]);
    let email = format!("ana{}@exchange.example.org", NEXT.fetch_add(1, Ordering::Relaxed));
    let urls = fronts.iter().map(|(f, host)| f.autodiscover(host)).collect();
    TEST_BASES.lock().unwrap().push((email.clone(), urls));
    let found = found(&email);
    (email, found)
}

/// What only an Exchange server asks for is one, at the name Autodiscover has; `Basic` alone is one
/// when EWS asks too, and a mail host's Autodiscover, which has none, isn't.
#[test]
fn an_exchange_server_is_told_from_a_mail_host() {
    let page = bearer(AUTHORITY);
    let plain_bearer = "Bearer realm=\"mail\"";
    for (what, status, challenges, ews, is) in [
        ("NTLM", 401, vec!["NTLM"], Some(404), true),
        ("Negotiate, NTLM", 401, vec!["Negotiate", "NTLM"], Some(404), true),
        ("a sign-in page", 401, vec![page.as_str()], Some(404), true),
        ("Basic, and EWS", 401, vec![BASIC], Some(401), true),
        ("Basic, no EWS", 401, vec![BASIC], Some(404), false),
        ("Basic, EWS sent elsewhere", 401, vec![BASIC], Some(302), false),
        ("a Bearer that names no page", 401, vec![plain_bearer], Some(404), false),
        ("no kind of sign-in", 401, vec![], Some(404), false),
        ("settings given to anyone", 200, vec![], Some(404), false),
        ("nothing there", 404, vec![], Some(404), false),
    ] {
        let f = front(status, &challenges, ews);
        let (email, found) = search(&[(&f, NAMED)]);
        assert_eq!(found.is_some(), is, "{what}");
        if let Some(found) = found {
            assert_eq!((found.config.ews.as_deref(), found.unverified), (Some(AUTODISCOVER), false), "{what}");
            assert_eq!(found.config.imap, AccountConfig::guess(&email).imap, "{what}: IMAP's usual names, for whoever picks it");
        }
    }
}

/// The domain's plain address may be a web site that asks anyone to sign in: EWS must be there.
#[test]
fn a_web_site_that_asks_to_sign_in_is_no_exchange_server() {
    for (ews, is) in [(404, false), (401, true)] {
        let f = front(401, &["Negotiate", "NTLM"], Some(ews));
        assert_eq!(search(&[(&f, PLAIN)]).1.is_some(), is, "EWS answering {ews}");
    }
}

/// A host that asks for a sign-in whatever is asked of it says nothing by it.
#[test]
fn a_host_wholly_behind_a_sign_in_is_no_exchange_server() {
    for everywhere in [false, true] {
        let challenges = vec![BASIC.to_string()];
        let f = Front::start(|_| Announced { ews: Some(401), everywhere, ..Announced::new(challenges, Doc::Status(404)) });
        assert_eq!(search(&[(&f, NAMED)]).1.is_none(), everywhere);
    }
}

/// The second host is asked when the first asks for no sign-in; the first that does stands.
#[test]
fn the_first_host_that_asks_for_a_sign_in_stands() {
    let (nothing, host, exchange) = (front(404, &[], None), front(401, &[BASIC], Some(404)), front(401, &["NTLM"], None));
    assert!(search(&[(&nothing, NAMED), (&exchange, PLAIN)]).1.is_some());
    let asked = exchange.seen().len();
    assert!(search(&[(&host, NAMED), (&exchange, PLAIN)]).1.is_none());
    assert_eq!(exchange.seen().len(), asked, "not asked once the first said");
    assert!(search(&[]).1.is_none() && found("no address").is_none() && found("ana@localhost").is_none());
}

/// No credential, no cookie, no name, and not the address: only that the domain is asked.
#[test]
fn a_search_says_neither_who_asks_nor_any_credential() {
    let f = front(401, &[BASIC], Some(401));
    let (email, found) = search(&[(&f, NAMED)]);
    assert!(found.is_some());
    let seen = f.seen();
    assert_eq!(seen.len(), 3, "Autodiscover, then EWS, then a path that isn't there");
    for request in seen {
        let low = request.to_ascii_lowercase();
        assert!(!low.contains("authorization") && !low.contains("cookie") && !low.contains(email.split('@').next().unwrap()), "{request}");
    }
}
