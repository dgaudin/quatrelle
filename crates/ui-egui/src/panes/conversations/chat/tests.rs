// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of a conversation's messages grouped by sender.

use super::*;

fn from(sender: Sender) -> ChatMessage {
    ChatMessage { sender, ..Default::default() }
}

/// A user, a guest and a user of another server with the same id are three senders: a guest's
/// message after a user's of the same id gets its own name line (marked as a guest's), never
/// read as the user's.
#[test]
fn senders_of_different_kinds_never_share_a_group() {
    let id = "a@x.example".to_string();
    let user = from(Sender::User { id: id.clone(), name: "Ana".into(), identity_type: None, tenant_id: None });
    let guest = from(Sender::Guest { id: id.clone(), name: "Ana".into() });
    let federated = from(Sender::Federated { id: id.clone(), name: "Ana".into(), server: "https://x.example".into() });
    let keys = [sender_key(Service::Talk, &user), sender_key(Service::Talk, &guest), sender_key(Service::Talk, &federated)];
    assert_ne!(keys[0], keys[1], "user and guest");
    assert_ne!(keys[0], keys[2], "user and federated user");
    assert_ne!(keys[1], keys[2], "guest and federated user");
    // The same user is one sender, whatever the case its id comes in.
    let again = from(Sender::User { id: "A@X.example".into(), name: "Ana".into(), identity_type: None, tenant_id: None });
    assert_eq!(sender_key(Service::Talk, &user), sender_key(Service::Talk, &again));
}
