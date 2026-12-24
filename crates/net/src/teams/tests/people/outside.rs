// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: a conversation begun with someone of another organisation. Not written yet: said so without a
//! request, whoever they are and however they are known.

use quatrelle_model::pim::teams::{outside_address, typed_person};

use super::super::sync::run_as;
use super::*;
use crate::NetError;
use crate::fake_graph::outside::{AWAY, HOME, ME_ID, OTTO, VERA, VERA_ID, ZOE_ID, with_clients};
use crate::teams::TeamsClient;
use crate::teams::graph::OutsideAddress;

/// Someone met in a conversation, and someone known by their address alone.
fn met() -> Person {
    Person { id: VERA_ID.into(), name: "Vera Marzipan".into(), address: VERA.into(), tenant: Some(AWAY.into()), ..Person::default() }
}

fn typed() -> Person {
    typed_person(OTTO, &[]).unwrap()
}

#[test]
fn nobody_outside_is_asked_for_yet_and_it_is_said() {
    let mut r = run_as(with_clients(), HOME, |_| {});
    let zoe = person(ZOE_ID, "Zoe Exemple", false);
    for (local, people) in [("1-1", vec![met()]), ("1-2", vec![typed()]), ("1-3", vec![zoe, typed()])] {
        r.create(local, people, None);
        r.turns(Duration::from_secs(2));
        assert_eq!(r.made().last().unwrap(), &(local.to_string(), Err((NotCreated::Outside, None))));
    }
    assert_eq!(r.hits("createChat"), 0);
}

/// Without the organisation they are of, Graph would take them for someone else, or for nobody.
#[test]
fn the_client_refuses_someone_outside_before_any_request() {
    let server = super::super::serve_teams(with_clients());
    let (c, _) = TeamsClient::connect(&server.base, super::super::TOKEN).unwrap();
    for p in [met(), typed()] {
        assert!(matches!(c.create_chat(ME_ID, &[p], None), Err(NetError::Refused(_))));
    }
    assert_eq!(super::super::hits(&server, "createChat"), 0);
}

/// An address typed is told by its domain, which asks nothing of anyone.
#[test]
fn an_addresss_organisation_is_its_domain() {
    let server = super::super::serve_teams(with_clients());
    let (c, _) = TeamsClient::connect(&server.base, super::super::TOKEN).unwrap();
    let before = c.stats().requests;
    let otto: OutsideAddress = outside_address("otto@Quillworks.example").unwrap();
    assert_eq!(c.organisation_of(&otto).unwrap(), "quillworks.example");
    assert_eq!(c.stats().requests, before);
}
