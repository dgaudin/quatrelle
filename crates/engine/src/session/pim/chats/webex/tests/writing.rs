// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of what is written in Webex, by the jobs it makes and the events that answer them: messages and
//! changes (`sending.rs`, `changing.rs`), new conversations, files, and what an agent's command would do.

use quatrelle_mime::teams_text;
use quatrelle_model::pim::teams::{Attachment, OutKind, OutState, Outgoing, Person, ThreadMark, Unsent};
use quatrelle_model::pim::webex::{AppLink, app_link};
use serde_json::Value;

use super::*;

mod adrift;
mod asked;
mod changing;
mod files;
mod pictures;
mod sending;
mod starting;

const ROOF: &str = "Uk9PTTE";
const GARDEN: &str = "Uk9PTTI";
const DIRECT: &str = "Uk9PTTM";
const BRUNO: &str = "UEVPUExFL2JydW5v";
/// Messages of the roof's space.
const MINE: &str = "TTE";
const THEIRS: &str = "TTI";
const REPLY: &str = "TTM";
const SHARED: &str = "TTQ";
const FILE: &str = "RklMRQ";

fn message(id: &str, who: &WebexMe, words: &str, created: i64) -> ChatMessage {
    ChatMessage {
        id: id.into(),
        chat: ROOF.into(),
        sender: Sender::User { id: who.id.clone(), name: who.name.clone(), identity_type: None, tenant_id: None },
        body: teams_text(words),
        created,
        ..ChatMessage::default()
    }
}

fn shared(name: &str) -> Attachment {
    Attachment::Shared {
        id: FILE.into(),
        name: name.into(),
        path: Some("https://api.example.com/v1/contents/RklMRQ".into()),
        link: None,
        size: None,
        mime: None,
        preview: None,
        audio: false,
        voice: false,
        no_save: false,
    }
}

/// The roof's space open, with Karim of another organisation and Bruno; a garden's; a direct with Karim.
fn writing(name: &str) -> Session {
    let mut s = running(name);
    let link = app_link(AppLink::Im, &karim().address);
    let direct = ChatRow { kind: ChatKind::OneOnOne, person: Some(karim().id), link, external: true, ..row(DIRECT, "Karim Exemple") };
    let roof = ChatRow { members: 3, ..row(ROOF, "Roof") };
    says(&mut s, Said::Chats { rows: vec![roof, row(GARDEN, "Garden"), direct], whole: true });
    s.webex_show(Some(ROOF.into()));
    let member = |id: &str, name: &str, address: &str, org: &str| Member {
        user_id: id.into(),
        name: name.into(),
        address: address.into(),
        tenant_id: Some(org.into()),
        ..Member::default()
    };
    let members = vec![
        member(&me().id, "Ana Exemple", "ana@studio.example", &me().org),
        member(&karim().id, "Karim Exemple", "karim@fabrikam.example", &karim().org),
        member(BRUNO, "Bruno Exemple", "bruno@studio.example", &me().org),
    ];
    says(&mut s, Said::Opened { chat: ROOF.into(), members, may_write: MayWrite::Yes });
    let reply =
        ChatMessage { thread: Some(ThreadMark { root: "Um9vdA".into(), ..ThreadMark::default() }), ..message(REPLY, &karim(), "Moi aussi", 3) };
    let file = ChatMessage { attachments: vec![shared("plan.pdf")], ..message(SHARED, &me(), "Le plan", 4) };
    let messages = vec![message(MINE, &me(), "Qui vient ?", 1), message(THEIRS, &karim(), "Moi", 2), reply, file];
    says(&mut s, Said::Messages { chat: ROOF.into(), messages, fresh: true, older: false });
    asked(&mut s);
    s
}

fn run(s: &mut Session, command: &str, params: Value) -> Result<Value, CmdError> {
    s.run(command, &params)
}

fn disabled(why: &str) -> Result<Value, CmdError> {
    Err(CmdError::Disabled(why.into()))
}

fn refused(why: &str) -> Result<Value, CmdError> {
    Err(CmdError::Params(why.into()))
}

fn not_sent(reason: Unsent) -> OutState {
    OutState::NotSent { reason, code: None }
}

/// What is shown going out, as the worker lists it: numbered, in `state`.
fn listed(o: &Outgoing, state: OutState) -> Outgoing {
    Outgoing { seq: 7, state, ..o.clone() }
}

fn outbox(s: &mut Session, outgoing: Vec<Outgoing>) {
    says(s, Said::Outbox { outgoing, firsts: vec![] });
}

/// The states of what is shown going out.
fn states(s: &Session) -> Vec<OutState> {
    s.webex_chats.outgoing.iter().map(|o| o.state.clone()).collect()
}
