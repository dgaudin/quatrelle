// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who talks in the sample's chats: the people of its mail and address book, with the id each has on
//! the studio's made-up Nextcloud, in its made-up organisation in Teams, and in its made-up Webex; in both
//! of these the sound lab is an organisation of its own.

use quatrelle_model::pim::talk::{TalkPick, TalkSource};
use quatrelle_model::pim::teams::{Member, Person, RowPerson, Sender};

/// The organisation of the sample's Teams (no real one's id).
pub(super) const TENANT: &str = "5a3e0000-0000-4000-8000-0000000000aa";
/// The sound lab's, an organisation of its own (no real one's id).
const LAB_TENANT: &str = "5a3e0000-0000-4000-8000-0000000000bb";
/// The studio's organisation in the sample's Webex, and the sound lab's (no real one's id).
const STUDIO: &str = "sample-studio";
const SOUND_LAB: &str = "sample-soundlab";

#[derive(Clone, Copy, Debug)]
pub(super) struct Who {
    /// Their id on the studio's Nextcloud.
    pub id: &'static str,
    /// Their id in Teams.
    pub guid: &'static str,
    /// Their id in Webex, and their organisation's.
    pub webex: &'static str,
    pub org: &'static str,
    pub name: &'static str,
    pub email: &'static str,
    /// What the directory says beside their name.
    pub job: &'static str,
}

pub(super) const RILEY: Who = Who {
    id: "riley",
    guid: "5a3e0001-0000-4000-8000-000000000001",
    webex: "sample-riley",
    org: STUDIO,
    name: "Riley Moreno",
    email: "riley@studio.example",
    job: "Production designer",
};
pub(super) const ZOE: Who = Who {
    id: "zoe",
    guid: "5a3e0002-0000-4000-8000-000000000002",
    webex: "sample-zoe",
    org: STUDIO,
    name: "Zoe Park",
    email: "zoe@studio.example",
    job: "Director",
};
pub(super) const SAM: Who = Who {
    id: "sam",
    guid: "5a3e0003-0000-4000-8000-000000000003",
    webex: "sample-sam",
    org: STUDIO,
    name: "Sam Okafor",
    email: "sam@studio.example",
    job: "Editor",
};
pub(super) const JUN: Who = Who {
    id: "jun",
    guid: "5a3e0004-0000-4000-8000-000000000004",
    webex: "sample-jun",
    org: STUDIO,
    name: "Jun Watanabe",
    email: "jun@studio.example",
    job: "Animator",
};
pub(super) const ANA: Who = Who {
    id: "ana",
    guid: "5a3e0005-0000-4000-8000-000000000005",
    webex: "sample-ana",
    org: SOUND_LAB,
    name: "Ana Exemple",
    email: "ana@soundlab.example",
    job: "Sound designer",
};
pub(super) const OPS: Who = Who {
    id: "ops",
    guid: "5a3e0006-0000-4000-8000-000000000006",
    webex: "sample-ops",
    org: STUDIO,
    name: "Studio Ops",
    email: "ops@studio.example",
    job: "Render farm",
};

/// Everyone the directories know.
pub(super) const ALL: [Who; 6] = [RILEY, ZOE, SAM, JUN, ANA, OPS];

impl Who {
    pub(super) fn in_talk(&self) -> Sender {
        Sender::User { id: self.id.into(), name: self.name.into(), identity_type: None, tenant_id: None }
    }

    /// Whether they are of another organisation than the studio.
    pub(super) fn outside(&self) -> bool {
        self.org != STUDIO
    }

    fn tenant(&self) -> &'static str {
        if self.outside() { LAB_TENANT } else { TENANT }
    }

    pub(super) fn in_teams(&self) -> Sender {
        Sender::User { id: self.guid.into(), name: self.name.into(), identity_type: Some("aadUser".into()), tenant_id: Some(self.tenant().into()) }
    }

    pub(super) fn in_webex(&self) -> Sender {
        Sender::User { id: self.webex.into(), name: self.name.into(), identity_type: None, tenant_id: None }
    }

    /// As a space of Webex has them.
    pub(super) fn in_space(&self) -> Member {
        Member {
            user_id: self.webex.into(),
            name: self.name.into(),
            address: self.email.into(),
            kind: String::new(),
            tenant_id: Some(self.org.into()),
            roles: Vec::new(),
        }
    }

    /// As Webex's directory gives them: from outside, for whoever isn't of the studio.
    pub(super) fn in_directory(&self) -> Person {
        Person { id: self.webex.into(), name: self.name.into(), address: self.email.into(), guest: self.outside(), tenant: None }
    }

    /// As a chat of Teams has them. Of the studio, without an address: theirs goes without saying.
    pub(super) fn member(&self) -> Member {
        Member {
            user_id: self.guid.into(),
            name: self.name.into(),
            address: if self.outside() { self.email.into() } else { String::new() },
            kind: "aadUserConversationMember".into(),
            tenant_id: Some(self.tenant().into()),
            roles: Vec::new(),
        }
    }

    /// As a new conversation of Teams has them: found in the directory, or met already for one of another
    /// organisation.
    pub(super) fn person(&self) -> Person {
        let tenant = self.outside().then(|| LAB_TENANT.to_string());
        Person { id: self.guid.into(), name: self.name.into(), address: self.email.into(), guest: false, tenant }
    }

    /// As the row of a chat of Teams says them.
    pub(super) fn in_row(&self) -> RowPerson {
        RowPerson { name: self.name.into(), known_by: self.email.into(), outside: self.outside() }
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
