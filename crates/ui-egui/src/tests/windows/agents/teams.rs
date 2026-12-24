// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: what the question about an agent's Teams command says, in words: the conversation and how many are
//! in it, whoever is outside the organisation by name and address, the message, the text whole, the files, and
//! who comes in to a meeting. Every command that asks is here, and one that isn't fails. What can't be named, or
//! would reach someone not accepted yet, can't be allowed; what changed since it was asked is asked again. With
//! `QUATRELLE_FRAME_PNG` set to a folder, the questions are painted there: light, dark, narrow and in Arabic.

use std::collections::BTreeSet;

use quatrelle_engine::TeamsCreating;
use quatrelle_engine::mime::teams_text;
use quatrelle_engine::model::Job;
use quatrelle_engine::model::pim::teams::{
    self, Attachment, ChatKind, ChatMessage, ChatRow, Member, NotCreated, OutState, Outgoing, Person, RowPerson, Sender, TeamsMeetingFields, Unsent,
};

use super::super::super::list::follow_up::{Textures, frame_with_size};
use super::sending::agents_in;
use super::talk::{asks, question, waiting};
use super::*;
use crate::conversations::{NEW, draft, open_new_chat};

const OFFER: &str = "19:offer@thread.v2";
const TWO: &str = "19:vera-and-me@unq.gbl.spaces";
const ASKING: &str = "19:desk-and-me@unq.gbl.spaces";
const HOME: &str = "00000000-0000-4000-8000-00000000c0c0";
const AWAY: &str = "00000000-0000-4000-8000-00000000fafa";
const ME: &str = "00000000-0000-4000-8000-0000000000e1";
const ZOE: &str = "00000000-0000-4000-8000-0000000000e2";
const VERA: &str = "00000000-0000-4000-8000-0000000000f1";
const HERS: &str = "vera@client.example";
const PAGE: &str = "https://contoso-my.sharepoint.com/personal/me/offer.pdf?web=1";

fn chat(id: &str, name: &str, kind: ChatKind, members: u32, people: &[(&str, &str, bool)]) -> ChatRow {
    let people = people.iter().map(|(name, by, outside)| RowPerson { name: (*name).into(), known_by: (*by).into(), outside: *outside }).collect();
    ChatRow { id: id.into(), name: name.into(), kind, members, external: true, people, ..ChatRow::default() }
}

fn message(id: &str, who: &str, words: &str) -> ChatMessage {
    let sender = Sender::User { id: who.into(), name: "A name of theirs".into(), identity_type: None, tenant_id: None };
    ChatMessage { id: id.into(), chat: OFFER.into(), sender, body: teams_text(words), ..ChatMessage::default() }
}

/// Agents let in over a Teams with a group open, Zoe, a colleague, and Vera, of another organisation, in it; a
/// conversation of two with Vera; one someone outside began; a file OneDrive refused to Vera; and a meeting.
fn with_teams(name: &str) -> MailApp {
    let (mut a, _ctx) = agents_in(name);
    let s = &mut a.session;
    let t = &mut s.prefs.teams;
    (t.on, t.signed_in, t.meetings) = (true, true, true);
    (t.object_id, t.tenant_id, t.address, t.name) = (ME.into(), HOME.into(), "quixote@contoso.example".into(), "Quixote".into());
    t.drive_host = Some("contoso-my.sharepoint.com".into());
    let rows = vec![
        chat(OFFER, "Offer\u{202E}", ChatKind::Group, 3, &[("Vera\nMarzipan", HERS, true), ("Zoe Exemple", "zoe@contoso.example", false)]),
        chat(TWO, "Vera Marzipan", ChatKind::OneOnOne, 2, &[("Vera Marzipan", HERS, true)]),
        ChatRow {
            stranger: true,
            members_said: true,
            ..chat(ASKING, "Help desk", ChatKind::OneOnOne, 2, &[("Help desk", "desk@quillhelp.onmicrosoft.com", true)])
        },
    ];
    s.teams_apply(teams::Event::Chats { rows });
    s.run("teams.open", &json!({"chat": OFFER})).unwrap();
    let member = |id: &str, name: &str, address: &str, tenant: &str| Member {
        user_id: id.into(),
        name: name.into(),
        address: address.into(),
        kind: "aadUserConversationMember".into(),
        tenant_id: Some(tenant.into()),
        roles: Vec::new(),
    };
    let members = vec![
        member(ME, "Quixote", "quixote@contoso.example", HOME),
        member(ZOE, "Zoe Exemple", "zoe@contoso.example", HOME),
        member(VERA, "Vera Marzipan", HERS, AWAY),
    ];
    s.teams_apply(teams::Event::Members { chat: OFFER.into(), members, web_url: None, first: true });
    let plan = Attachment::File { id: "f1".into(), name: "plan.pdf".into(), url: PAGE.into(), size: None };
    let gone = ChatMessage { deleted: Some(5), ..message("3", ME, "") };
    let messages = vec![message("1", ME, "Who comes?"), ChatMessage { attachments: vec![plan], ..message("2", VERA, "The plan") }, gone];
    s.teams_apply(teams::Event::Messages { chat: OFFER.into(), messages, fresh: true, older: false });
    let vera = Person { id: VERA.into(), name: "Vera Marzipan".into(), address: HERS.into(), tenant: Some(AWAY.into()), ..Person::default() };
    let otto = teams::typed_person("otto@quillworks.example", &[]).unwrap();
    s.run("teams.people", &json!({"query": "e"})).unwrap();
    s.teams_apply(teams::Event::People { query: "e".into(), people: vec![vera, otto], failed: false });
    s.run("teams.send", &json!({"chat": OFFER, "text": "Our offer", "files": [file()]})).unwrap();
    let refused = OutState::NotSent { reason: Unsent::OutsideNotShared, code: None };
    let o = Outgoing { seq: 7, state: refused, refused: vec![HERS.into()], page: Some(PAGE.into()), ..s.teams.outgoing[0].clone() };
    s.teams_apply(teams::Event::Outbox { chat: OFFER.into(), items: vec![o], took: None });
    s.teams_meetings.sent.insert("m1".into(), TeamsMeetingFields { title: "Launch".into(), start: NOW, end: NOW + 3600, ..Default::default() });
    s.take_jobs();
    a
}

fn file() -> String {
    std::env::temp_dir().join("offer.pdf").to_string_lossy().into_owned()
}

fn teams_jobs(a: &mut MailApp) -> Vec<teams::Job> {
    a.session.take_jobs().into_iter().filter_map(|j| if let Job::Teams { job } = j { Some(job) } else { None }).collect()
}

const GROUP: &str = "Conversation: “Offer” (19:offer@thread.v2) · Participants: 3";
const OUT: &str = "Outside your organization: “Vera Marzipan” (vera@client.example)";
const OURS: &str = "Of your organization: “Zoe Exemple” (zoe@contoso.example)";
const PAIR: &str = "Conversation: “Vera Marzipan” (vera@client.example)";
const OUTSIDE: &str = "This person is outside your organization";
const MINE: &str = "Message from “Quixote” (quixote@contoso.example): “Who comes?”";
const PLAN: &str = "Message from “Vera Marzipan” (vera@client.example): “The plan”";
const NOT_ACCEPTED: &str = "You haven't accepted this person yet: until you do, this can't be allowed";
const SHARED: &str = "The files are shared from your OneDrive with people outside your organization, whom OneDrive may add to it as guests";

/// Every command that asks: params that name what is there, and what the question says.
fn every_question() -> Vec<(&'static str, serde_json::Value, Vec<String>)> {
    let own = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let group = |v: &[&str]| own(&[&[GROUP, OUT, OURS], v].concat());
    let offer = format!("File: {}", file());
    let local = quatrelle_engine::model::pim::LOCAL;
    let add = json!({"summary": "Site visit", "start": "2026-12-10T12:00", "account": "sample", "calendar": local, "access": {"lobby": "everyone"}});
    vec![
        (
            "teams.settings",
            json!({"clientId": "c0ffee", "tenant": "elsewhere.example", "on": true, "filesOutside": false}),
            own(&[
                "App (client) ID: c0ffee",
                "Tenant: elsewhere.example",
                "Use Teams in Quatrelle: On",
                "Send files to people outside my organization: Off",
            ]),
        ),
        ("teams.signIn", json!({}), own(&["Open in browser"])),
        ("teams.reopenSignIn", json!({}), own(&["Open in browser"])),
        (
            "teams.signOut",
            json!({"deleteCopy": true}),
            own(&[
                "Sign out of Teams",
                "The copy of your messages kept on this computer is deleted too, with your favorites and what you have read.",
            ]),
        ),
        (
            "teams.picture",
            json!({"kind": "outside", "url": "https://elsewhere.example/p.png"}),
            own(&["Load a picture from https://elsewhere.example/p.png"]),
        ),
        (
            "teams.send",
            json!({"chat": OFFER, "text": "Look\nZoe", "mentions": [[5, 8, ZOE]], "files": [file()]}),
            group(&["Look\n@Zoe (zoe@contoso.example)", SHARED, &offer]),
        ),
        (
            "teams.create",
            json!({"people": ["otto@quillworks.example"], "text": "Hello"}),
            own(&["Outside your organization: otto@quillworks.example", "They may have to accept in Teams before they can answer", "Hello"]),
        ),
        ("teams.call", json!({"video": true}), group(&["Open in Teams: Video call"])),
        ("teams.edit", json!({"chat": OFFER, "message": "1", "text": "Nobody?"}), group(&[MINE, "Nobody?"])),
        ("teams.delete", json!({"chat": OFFER, "message": "1"}), group(&[MINE, "It will be deleted for everyone in this conversation."])),
        ("teams.undelete", json!({"chat": OFFER, "message": "3"}), group(&["Restore"])),
        ("teams.react", json!({"chat": OFFER, "message": "2", "emoji": "👍"}), group(&[PLAN, "React: 👍"])),
        ("teams.retry", json!({"seq": 7}), group(&["Our offer", SHARED, &offer])),
        ("teams.discard", json!({"seq": 7}), group(&["Our offer", &offer])),
        (
            "teams.openFile",
            json!({"chat": OFFER, "message": "2", "attachment": "f1"}),
            group(&[PLAN, "File: plan.pdf", "Open with the system's app"]),
        ),
        ("teams.openInTeams", json!({"chat": TWO}), own(&[PAIR, OUTSIDE, "Open in Teams"])),
        ("teams.setRead", json!({"chat": TWO, "read": false}), own(&[PAIR, OUTSIDE, "Mark as unread"])),
        ("teams.unreadFrom", json!({"chat": OFFER, "message": "2"}), group(&[PLAN, "Mark unread from here"])),
        ("teams.hide", json!({"chat": TWO, "on": true}), own(&[PAIR, "Hide"])),
        ("teams.rename", json!({"chat": OFFER, "name": "Launch"}), group(&["Name: Launch"])),
        (
            "teams.leave",
            json!({"chat": OFFER}),
            group(&["You will no longer receive its messages. To come back, you will have to be invited again."]),
        ),
        ("teams.pin", json!({"chat": OFFER, "message": "2", "on": true}), group(&[PLAN, "Pin"])),
        ("teams.setFavorite", json!({"chat": TWO, "on": true}), own(&[PAIR, "Add to Favorites"])),
        ("teams.setNotify", json!({"chat": TWO, "level": "mentions"}), own(&[PAIR, "Notifications: Mentions only"])),
        ("teams.mute", json!({"chat": TWO, "until": 0}), own(&[PAIR, "Unmute"])),
        ("teams.setArchived", json!({"chat": TWO, "on": true}), own(&[PAIR, "Archive"])),
        ("teams.remind", json!({"chat": OFFER, "message": "2", "at": 0}), group(&[PLAN, "Remove the reminder"])),
        (
            "teams.newInTeams",
            json!({"people": ["otto@quillworks.example"]}),
            own(&["Outside your organization: otto@quillworks.example", "Open in Teams"]),
        ),
        (
            "teams.accept",
            json!({"chat": ASKING}),
            own(&[
                "Conversation: “Help desk” (desk@quillhelp.onmicrosoft.com)",
                OUTSIDE,
                "Their organization has no domain of its own",
                "You haven't accepted this person yet",
                "Their links and files come on, and they can be answered",
            ]),
        ),
        (
            "teams.shareInOneDrive",
            json!({"seq": 7}),
            group(&["Outside your organization: vera@client.example", &offer, &format!("Address: {PAGE}"), "Open in browser"]),
        ),
        (
            "teams.mailInstead",
            json!({"seq": 7}),
            group(&["Outside your organization: vera@client.example", "Our offer", &offer, "An e-mail opens for you to look over: nothing is sent"]),
        ),
        (
            "event.teamsMeeting",
            json!({ "add": add }),
            own(&[
                "Event: “Site visit”, *",
                "Calendar: *",
                "People outside: Anyone with the link comes in directly",
                "Who can present: What my organization decides",
            ]),
        ),
        (
            "calendar.teamsMeetingAccess",
            json!({"lobby": "trusted"}),
            own(&[
                "For every Teams meeting made from now on",
                "People outside: People of trusted organizations come in directly",
                "Who can present: What my organization decides",
            ]),
        ),
    ]
}

/// Each command that asks says, in words, where, to whom and what, by name and address. A new one with no place
/// here fails.
#[test]
fn every_teams_question_says_who_what_and_where() {
    let mut a = with_teams("agents-teams-every");
    let table = every_question();
    let ours = |id: &str| id.starts_with("teams.") || matches!(id, "event.teamsMeeting" | "calendar.teamsMeetingAccess");
    let asked: BTreeSet<&str> = a.session.registry().all().iter().filter(|c| ours(c.id) && c.asks.is_some()).map(|c| c.id).collect();
    assert_eq!(asked, table.iter().map(|(id, ..)| *id).collect(), "every command that asks, each once");
    for (command, params, wanted) in table {
        let (said, can) = question(&mut a, command, &params);
        assert!(can, "{command}: {said:?}");
        for w in wanted {
            let begins = w.strip_suffix('*');
            assert!(said.iter().any(|l| *l == w || begins.is_some_and(|b| l.starts_with(b))), "{command}: {w:?} in {said:?}");
        }
        assert!(!said.iter().any(|l| l.contains('\u{202E}') || l.contains("A name of theirs")), "{command}: {said:?}");
    }
    assert_eq!(teams_jobs(&mut a), [], "asked about, nothing done");
}

/// What changes who comes in to a meeting there already: that alone; asked without a choice, nothing changes.
#[test]
fn a_meeting_there_is_said_as_it_would_change() {
    let mut a = with_teams("agents-teams-meeting");
    let (said, can) = question(&mut a, "event.teamsMeeting", &json!({"access": {"meeting": "m1", "lobby": "onlyMe"}}));
    assert!(can && said.iter().any(|l| l.starts_with("Event: “Launch”, ")) && said.iter().any(|l| l == "People outside: Everyone waits for me"));
    assert!(!said.iter().any(|l| l.starts_with("Who can present")), "{said:?}");
    let (said, can) = question(&mut a, "event.teamsMeeting", &json!({"access": {"meeting": "m1"}}));
    assert!(can && said.iter().any(|l| l == "This only reads who comes in: nothing changes"), "{said:?}");
}

/// Someone not accepted yet, a conversation whose people Teams doesn't say, files kept in the organisation, what
/// isn't there: the question says why, and allowing it does nothing.
#[test]
fn what_teams_cant_be_allowed_is_said_and_isnt_run() {
    let mut a = with_teams("agents-teams-refused");
    let rows = vec![
        chat("19:theirs@thread.v2", "Their plan", ChatKind::Group, 1, &[]),
        chat("19:guest@thread.v2", "Launch", ChatKind::Group, 3, &[("Guest 4", "", true)]),
    ];
    a.session.teams_apply(teams::Event::Chats { rows });
    let no = NOT_ACCEPTED;
    for (command, params, why) in [
        ("teams.send", json!({"chat": ASKING, "text": "x"}), no),
        ("teams.openInTeams", json!({"chat": ASKING}), no),
        (
            "teams.send",
            json!({"chat": "19:theirs@thread.v2", "text": "x"}),
            "Teams doesn't say who is in this conversation, so this can't be allowed",
        ),
        ("teams.send", json!({"chat": "19:guest@thread.v2", "text": "x"}), "Teams gives no address for Guest 4, so this can't be allowed"),
        ("teams.send", json!({"chat": "19:nope@thread.v2", "text": "x"}), "Not found: 19:nope@thread.v2"),
        ("teams.create", json!({"people": ["nina@closed.example"], "text": "x"}), "Not found: nina@closed.example"),
    ] {
        let t = asks(&mut a, command, &params);
        assert!(waiting(&a, t).unnamed && waiting(&a, t).about.iter().any(|l| l == why), "{command}: {:?}", waiting(&a, t).about);
        a.agent_decide(t, true, false);
        assert!(a.agent_decisions().is_empty() && teams_jobs(&mut a).is_empty(), "{command}: not run");
        assert!(a.agent_withdraw(t));
    }
    a.session.prefs.teams.files_outside = false;
    let (said, can) = question(&mut a, "teams.send", &json!({"chat": TWO, "text": "", "files": [file()]}));
    let stay = "Files aren't sent to people outside your organization (File › Options › Teams)";
    assert!(!can && said.iter().any(|l| l == stay), "{said:?}");
}

/// Someone outside whose domain imitates one the user deals with: said in the question, though nothing of the
/// mail was opened yet, nor any stranger looked at, which is what gathers those domains.
#[test]
fn a_lookalike_is_said_in_the_first_question() {
    let mut a = with_teams("agents-teams-lookalike");
    let known = a.session.accounts[0].config.email.rsplit_once('@').unwrap().1.to_string();
    let like = format!("ana@{}", known.replacen('o', "0", 1));
    assert!(like.contains('0'), "{like}");
    let (said, _) = question(&mut a, "teams.newInTeams", &json!({"people": [like]}));
    assert!(said.iter().any(|l| l.starts_with("Careful: ") && l.contains(&known)), "{said:?}");
}

/// One that can't be allowed is said again once something moved, not at every image: what it says is worked out
/// from every person in the conversation.
#[test]
fn a_question_that_cant_be_allowed_is_said_again_once_things_moved() {
    let mut a = with_teams("agents-teams-again");
    let t = asks(&mut a, "teams.send", &json!({"chat": ASKING, "text": "Hello"}));
    a.ui.agents.asks[0].about.push("as it was said".into());
    (0..10).for_each(|_| a.agents_recheck());
    assert!(waiting(&a, t).about.iter().any(|l| l == "as it was said"));
    a.session.run("teams.accept", &json!({"chat": ASKING})).unwrap();
    a.agents_recheck();
    assert!(!waiting(&a, t).unnamed && !waiting(&a, t).about.iter().any(|l| l == "as it was said"));
}

/// Someone outside came in, the words or the name changed, between the question and Allow: it is asked again, as
/// things are now, and runs then.
#[test]
fn what_changed_in_teams_is_asked_again() {
    type Change = fn(&mut MailApp);
    let cases: [(&str, serde_json::Value, Change, &str); 3] = [
        (
            "teams.delete",
            json!({"chat": OFFER, "message": "1"}),
            |a| a.session.teams.window[0].body = teams_text("Everybody comes"),
            "“Everybody comes”",
        ),
        (
            "teams.send",
            json!({"chat": TWO, "text": "4,000"}),
            |a| {
                let otto = RowPerson { name: "Otto Quill".into(), known_by: "otto@quillworks.example".into(), outside: true };
                a.session.teams.rows.iter_mut().filter(|r| r.id == TWO).for_each(|r| r.people = vec![otto.clone()]);
            },
            "(otto@quillworks.example)",
        ),
        ("teams.send", json!({"chat": OFFER, "text": "4,000"}), |a| a.session.teams.rows.iter_mut().for_each(|r| r.members = 90), "Participants: 90"),
    ];
    for (n, (command, params, change, now)) in cases.into_iter().enumerate() {
        let mut a = with_teams(&format!("agents-teams-changed-{n}"));
        let t = asks(&mut a, command, &params);
        change(&mut a);
        a.agent_decide(t, true, false);
        assert!(teams_jobs(&mut a).is_empty() && a.agent_decisions().is_empty(), "{command}: asked again, not run");
        let ask = waiting(&a, t);
        assert!(ask.changed && ask.about.iter().any(|l| l.contains(now)), "{command}: {now:?} in {:?}", ask.about);
        a.agent_decide(t, true, false);
        assert!(matches!(a.agent_decisions().as_slice(), [(_, Ok(_))]), "{command}: as it is now");
        assert_eq!(teams_jobs(&mut a).len(), 1, "{command}");
    }
}

/// A conversation an agent, or a command, begins while the user writes one of their own: theirs stays as it is, its
/// pane open, whatever becomes of the other; and the agent is told how it ended, and why nothing went.
#[test]
fn what_an_agent_begins_leaves_the_users_own_alone() {
    const WORDS: &str = "The budget, for Zoe alone";
    let ends: [(&str, fn(String) -> teams::Event, Result<&str, &str>); 3] = [
        ("held", |local| teams::Event::Created { local, chat: ASKING.into() }, Err("nothing was sent")),
        ("begun", |local| teams::Event::Created { local, chat: TWO.into() }, Ok(TWO)),
        (
            "refused",
            |local| teams::Event::NotCreated { local, why: NotCreated::Outside, code: Some("HTTP 403 Forbidden".into()) },
            Err("nothing was sent"),
        ),
    ];
    for (name, end, told) in ends {
        for by_agent in [true, false] {
            let mut a = with_teams(&format!("agents-teams-own-{name}-{by_agent}"));
            let ctx = egui::Context::default();
            a.session.module = quatrelle_engine::Module::Conversations;
            open_new_chat(&a.session, &mut a.ui.conversations);
            draft(&mut a.ui.conversations, NEW).text = WORDS.into();
            frame(&ctx, &mut a, vec![]);
            let create = json!({"people": ["otto@quillworks.example"], "text": "Hello"});
            if by_agent {
                let t = asks(&mut a, "teams.create", &create);
                a.agent_decide(t, true, false);
            } else {
                a.run("teams.create", create);
            }
            let Some(TeamsCreating::Waiting { local }) = a.session.teams.creating.clone() else { panic!("{name}: asked for") };
            frame(&ctx, &mut a, vec![]);
            assert!(a.agent_decisions().is_empty(), "{name}: not known yet");
            a.session.teams_apply(end(local));
            for _ in 0..3 {
                frame(&ctx, &mut a, vec![]);
            }
            let words = |a: &MailApp, chat: &str| a.ui.conversations.drafts.get(chat).map(|d| d.text.clone()).unwrap_or_default();
            assert!(a.ui.conversations.new_chat.is_some(), "{name}: the user's pane");
            assert_eq!((words(&a, NEW).as_str(), words(&a, ASKING), words(&a, TWO)), (WORDS, String::new(), String::new()), "{name}");
            match (a.agent_decisions().as_slice(), told) {
                ([], _) if !by_agent => {}
                ([(_, Ok(v))], Ok(chat)) => assert_eq!(v["chat"], chat, "{name}"),
                ([(_, Err(why))], Err(said)) => {
                    assert!(why.contains(said) && (name != "held" || why.contains("accept")), "{name}: {why}");
                }
                (other, _) => panic!("{name}: {other:?}"),
            }
        }
    }
}

/// The longest questions and those that can't be allowed, light and dark, in a narrow window, in a longer language
/// and in one written from the right: their buttons are in the window, whole.
#[test]
fn the_questions_in_every_look() {
    let mut a = with_teams("agents-teams-looks");
    let names: Vec<(String, String)> = (0..12).map(|i| (format!("Client {i} Exemple"), format!("client-number-{i}@client.example"))).collect();
    let people: Vec<(&str, &str, bool)> = names.iter().map(|(n, a)| (n.as_str(), a.as_str(), true)).collect();
    a.session.teams_apply(teams::Event::Chats { rows: vec![chat("19:many@thread.v2", "Launch", ChatKind::Group, 13, &people)] });
    let text = "The offer, as we said on Monday. ".repeat(40);
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let (ctx, mut tex) = (egui::Context::default(), Textures::default());
    for (what, command, params) in [
        ("many", "teams.send", json!({"chat": "19:many@thread.v2", "text": text, "files": [file()]})),
        ("send", "teams.send", json!({"chat": OFFER, "text": "The offer", "files": [file()]})),
        ("accept", "teams.accept", json!({"chat": ASKING})),
        ("stranger", "teams.send", json!({"chat": ASKING, "text": "Hello"})),
    ] {
        for (look, dark, language, size) in [
            ("light", false, "en", (1100, 760)),
            ("dark", true, "en", (1100, 760)),
            ("french-narrow", false, "fr", (560, 620)),
            ("arabic", true, "ar", (1100, 760)),
        ] {
            a.ui.dark = Some(dark);
            a.ui.language = language.into();
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, size);
            let ticket = asks(&mut a, command, &params);
            for _ in 0..6 {
                frame_with_size(&ctx, &mut a, &mut tex, vec![], None, size);
            }
            let png = pictures.as_ref().map(|d| d.join(format!("agents-teams-{what}-{look}.png")));
            let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, size);
            for button in ["Allow", "Always allow", "Deny"] {
                let at = text_at(&shapes, crate::i18n::t(button)).unwrap_or_else(|| panic!("{what}, {look}: {button}"));
                assert!(at.x >= 0.0 && at.x < size.0 as f32 && at.y >= 0.0 && at.y < size.1 as f32, "{what}, {look}: {button} at {at:?}");
            }
            // Why it can't be allowed is said once, beside the buttons; what can't be named, in general words.
            let drawn: Vec<String> =
                shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None }).collect();
            let why = drawn.iter().filter(|t| **t == crate::i18n::t(NOT_ACCEPTED)).count();
            assert_eq!(why, usize::from(what == "stranger"), "{look}: {drawn:?}");
            assert!(!drawn.iter().any(|t| *t == crate::i18n::t("What this is about can't be named, so it can't be allowed.")), "{look}");
            assert!(a.agent_withdraw(ticket));
        }
    }
    a.ui.language = "en".into();
    crate::i18n::set_current(crate::i18n::Lang::EN);
}
