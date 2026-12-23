// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who talks in the sample's chats: the people of its mail and address book, with the id each has on
//! the studio's made-up Nextcloud and in its made-up organisation in Teams.

use quatrelle_model::pim::talk::{TalkPick, TalkSource};
use quatrelle_model::pim::teams::{Member, Person, Sender};

/// The organisation of the sample's Teams (no real one's id).
pub(super) const TENANT: &str = "5a3e0000-0000-4000-8000-0000000000aa";

#[derive(Clone, Copy, Debug)]
pub(super) struct Who {
    /// Their id on the studio's Nextcloud.
    pub id: &'static str,
    /// Their id in Teams.
    pub guid: &'static str,
    pub name: &'static str,
    pub email: &'static str,
    /// What the directory says beside their name.
    pub job: &'static str,
}

pub(super) const RILEY: Who = Who {
    id: "riley",
    guid: "5a3e0001-0000-4000-8000-000000000001",
    name: "Riley Moreno",
    email: "riley@studio.example",
    job: "Production designer",
};
pub(super) const ZOE: Who =
    Who { id: "zoe", guid: "5a3e0002-0000-4000-8000-000000000002", name: "Zoe Park", email: "zoe@studio.example", job: "Director" };
pub(super) const SAM: Who =
    Who { id: "sam", guid: "5a3e0003-0000-4000-8000-000000000003", name: "Sam Okafor", email: "sam@studio.example", job: "Editor" };
pub(super) const JUN: Who =
    Who { id: "jun", guid: "5a3e0004-0000-4000-8000-000000000004", name: "Jun Watanabe", email: "jun@studio.example", job: "Animator" };
pub(super) const ANA: Who =
    Who { id: "ana", guid: "5a3e0005-0000-4000-8000-000000000005", name: "Ana Exemple", email: "ana@soundlab.example", job: "Sound designer" };
pub(super) const OPS: Who =
    Who { id: "ops", guid: "5a3e0006-0000-4000-8000-000000000006", name: "Studio Ops", email: "ops@studio.example", job: "Render farm" };

/// Everyone the directories know.
pub(super) const ALL: [Who; 6] = [RILEY, ZOE, SAM, JUN, ANA, OPS];

impl Who {
    pub(super) fn in_talk(&self) -> Sender {
        Sender::User { id: self.id.into(), name: self.name.into(), identity_type: None, tenant_id: None }
    }

    pub(super) fn in_teams(&self) -> Sender {
        Sender::User { id: self.guid.into(), name: self.name.into(), identity_type: Some("aadUser".into()), tenant_id: Some(TENANT.into()) }
    }

    /// As a chat of Teams has them. Without an address: nobody can be called from the sample.
    pub(super) fn member(&self) -> Member {
        Member {
            user_id: self.guid.into(),
            name: self.name.into(),
            address: String::new(),
            kind: "aadUserConversationMember".into(),
            tenant_id: Some(TENANT.into()),
            roles: Vec::new(),
        }
    }

    pub(super) fn person(&self) -> Person {
        Person { id: self.guid.into(), name: self.name.into(), address: self.email.into(), guest: false }
    }

    pub(super) fn pick(&self) -> TalkPick {
        TalkPick { source: TalkSource::User, id: self.id.into(), name: self.name.into(), detail: self.job.into() }
    }
}

/// Those a directory finds for `query`: by a part of their name or address, the user left out.
pub(super) fn found(query: &str) -> impl Iterator<Item = &'static Who> {
    let wanted = query.trim().to_lowercase();
    ALL.iter().filter(move |w| w.id != RILEY.id && (w.name.to_lowercase().contains(&wanted) || w.email.contains(&wanted)))
}
