// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what an agent's Teams command would do, as the question about it says it: the conversation,
//! everyone in it by name and address, whoever is outside the organisation said so, the words whole, the
//! files; who comes in to a meeting; and what can't be named, or would reach someone not accepted yet, which
//! nobody can allow.

use quatrelle_mime::teams_text;
use quatrelle_model::lookalike::SenderWarning;
use quatrelle_model::pim::talk::TalkSource;
use quatrelle_model::pim::teams::{
    Attachment, ChatKind, ChatMessage, ChatRow, Lobby, Member, NotifyLevel, OutState, Outgoing, Person, PinnedMessage, Presenters, RowPerson, Sender,
    Unsent, typed_person,
};

use super::*;
use crate::{AgentTalk, AgentTalkDoes as Does, AgentTalkField as Field, AgentTalkSaid as Says};

const HOME: &str = "00000000-0000-4000-8000-00000000c0c0";
const AWAY: &str = "00000000-0000-4000-8000-00000000fafa";
const ME: &str = "00000000-0000-4000-8000-0000000000e1";
const ZOE: &str = "00000000-0000-4000-8000-0000000000e2";
const VERA: &str = "00000000-0000-4000-8000-0000000000f1";
const DESK: &str = "00000000-0000-4000-8000-0000000000f4";
const MINE: &str = "quixote@contoso.example";
const HERS: &str = "vera@client.example";
const OTTO: &str = "otto@quillworks.example";
/// A group of the user, Zoe and Vera, open; a chat of two with Vera; one a stranger began; and a group whose
/// people Teams doesn't say.
const OFFER: &str = "19:offer@thread.v2";
const TWO: &str = "19:vera-and-me@unq.gbl.spaces";
const ASKING: &str = "19:desk-and-me@unq.gbl.spaces";
const THEIRS: &str = "19:theirs@thread.v2";
const LINK: &str = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_a%40thread.v2/0";
const PAGE: &str = "https://contoso-my.sharepoint.com/personal/me/offer.pdf?web=1";

fn known(name: &str, by: &str, outside: bool) -> RowPerson {
    RowPerson { name: name.into(), known_by: by.into(), outside }
}

fn chat(id: &str, name: &str, kind: ChatKind, members: u32, people: Vec<RowPerson>) -> ChatRow {
    ChatRow { id: id.into(), name: name.into(), kind, members, external: true, people, ..row(1, 10) }
}

fn from(id: &str, who: &str, words: &str) -> ChatMessage {
    // The name a message gives is its writer's word.
    let sender = Sender::User { id: who.into(), name: "A name of theirs".into(), identity_type: None, tenant_id: None };
    ChatMessage { sender, body: teams_text(words), ..ChatMessage { id: id.into(), ..msg(OFFER, 1) } }
}

fn at(name: &str) -> String {
    std::env::temp_dir().join(name).to_string_lossy().into_owned()
}

fn asked_session() -> Session {
    let vera = || known("Vera Marzipan", HERS, true);
    let rows = vec![
        chat(OFFER, "Offer", ChatKind::Group, 3, vec![vera(), known("Zoe Exemple", "zoe@contoso.example", false)]),
        ChatRow { person: Some(VERA.into()), ..chat(TWO, "Vera Marzipan", ChatKind::OneOnOne, 2, vec![vera()]) },
        ChatRow {
            stranger: true,
            person: Some(DESK.into()),
            ..chat(ASKING, "Help desk", ChatKind::OneOnOne, 2, vec![known("Help desk", "desk@quillhelp.onmicrosoft.com", true)])
        },
        chat(THEIRS, "Their plan", ChatKind::Group, 1, vec![]),
    ];
    let mut s = signed_in(rows);
    let t = &mut s.prefs.teams;
    (t.object_id, t.tenant_id, t.address, t.name) = (ME.into(), HOME.into(), MINE.into(), "Quixote".into());
    t.drive_host = Some("contoso-my.sharepoint.com".into());
    open(&mut s, OFFER);
    let member = |id: &str, name: &str, address: &str, tenant: &str| Member {
        user_id: id.into(),
        name: name.into(),
        address: address.into(),
        kind: "aadUserConversationMember".into(),
        tenant_id: Some(tenant.into()),
        roles: Vec::new(),
    };
    let members =
        vec![member(ME, "Quixote", MINE, HOME), member(ZOE, "Zoe Exemple", "zoe@contoso.example", HOME), member(VERA, "Vera Marzipan", HERS, AWAY)];
    s.apply(teams_event(teams::Event::Members { chat: OFFER.into(), members, web_url: None, first: true }));
    let file = Attachment::File { id: "f1".into(), name: "plan.pdf".into(), url: PAGE.into(), size: None };
    let gone = ChatMessage { deleted: Some(5), ..from("3", ME, "") };
    let messages = vec![from("1", ME, "Who comes?"), ChatMessage { attachments: vec![file], ..from("2", VERA, "The plan") }, gone];
    s.apply(teams_event(teams::Event::Messages { chat: OFFER.into(), messages, fresh: true, older: false }));
    let excerpt = "The dates".to_string();
    s.teams.pinned = Some((OFFER.into(), vec![PinnedMessage { id: "9".into(), author: "Zoe Exemple".into(), excerpt, at: 1, expires: None }]));
    s.take_jobs();
    s
}

fn about(s: &Session, command: &str, params: Value) -> AgentTalk {
    s.agent_talk(command, &params).unwrap_or_else(|| panic!("{command} says nothing"))
}

fn said(s: &Session, command: &str, params: Value) -> Vec<Says> {
    let a = about(s, command, params.clone());
    assert!(a.named(), "{command} {params}: {a:?}");
    a.said
}

fn does(what: Does) -> Says {
    Says::Does(what)
}

fn field(f: Field, v: &str) -> Says {
    Says::Field(f, v.into())
}

fn text(t: &str) -> Says {
    Says::Text(t.into())
}

fn account() -> Says {
    Says::Account(MINE.into())
}

fn outside(name: &str, id: &str) -> Says {
    Says::Outside { name: name.into(), id: id.into() }
}

fn who(source: TalkSource, name: &str, id: &str) -> Says {
    Says::Who { source, name: name.into(), id: id.into() }
}

fn wrote(id: &str, name: &str, line: &str) -> Says {
    Says::Message { line: line.into(), source: TalkSource::User, name: name.into(), id: id.into(), answered: false }
}

/// The open group, as every question about it begins.
fn offer() -> Vec<Says> {
    let zoe = vec![("Zoe Exemple".to_string(), "zoe@contoso.example".to_string())];
    vec![
        Says::Room { name: "Offer".into(), id: OFFER.into(), people: Some(3) },
        outside("Vera Marzipan", HERS),
        Says::Inside { people: zoe, more: 0 },
    ]
}

fn two() -> Vec<Says> {
    vec![Says::Room { name: "Vera Marzipan".into(), id: HERS.into(), people: None }, does(Does::Outsider)]
}

fn with(first: Vec<Says>, more: impl IntoIterator<Item = Says>) -> Vec<Says> {
    first.into_iter().chain(more).collect()
}

/// A message of the open group that wasn't sent, its file refused to Vera and Otto.
fn unsent(s: &mut Session, reason: Unsent) {
    s.run("teams.send", &json!({"chat": OFFER, "text": "Our offer", "files": [at("offer.pdf")]})).unwrap();
    let o = s.teams.outgoing[0].clone();
    let state = OutState::NotSent { reason, code: None };
    let o = Outgoing { seq: 7, state, refused: vec![HERS.into(), OTTO.into()], page: Some(PAGE.into()), ..o };
    s.apply(teams_event(teams::Event::Outbox { chat: OFFER.into(), items: vec![o], took: None }));
    s.take_jobs();
}

/// Params with which each command says what it would do.
fn every(s: &mut Session) -> Vec<(&'static str, Value)> {
    s.run("teams.people", &json!({"query": "v"})).unwrap();
    let people = vec![Person { id: VERA.into(), name: "Vera Marzipan".into(), address: HERS.into(), tenant: Some(AWAY.into()), ..Person::default() }];
    s.apply(teams_event(teams::Event::People { query: "v".into(), people, failed: false }));
    unsent(s, Unsent::OutsideNotShared);
    s.teams_meetings.sent.insert("m1".into(), teams::TeamsMeetingFields { title: "Launch".into(), start: 1_793_000_000, ..Default::default() });
    let here = |v: Value| {
        let mut p = json!({"chat": OFFER});
        p.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
        p
    };
    vec![
        ("teams.settings", json!({"clientId": "c0ffee", "tenant": "elsewhere.example", "filesOutside": true})),
        ("teams.signIn", json!({})),
        ("teams.reopenSignIn", json!({})),
        ("teams.signOut", json!({"deleteCopy": true})),
        ("teams.picture", json!({"kind": "outside", "url": "https://elsewhere.example/p.png"})),
        ("teams.send", here(json!({"text": "Hello"}))),
        ("teams.create", json!({"people": [VERA], "text": "Hello"})),
        ("teams.call", json!({})),
        ("teams.edit", here(json!({"message": "1", "text": "Hello"}))),
        ("teams.delete", here(json!({"message": "1"}))),
        ("teams.undelete", here(json!({"message": "3"}))),
        ("teams.react", here(json!({"message": "2", "emoji": "👍"}))),
        ("teams.retry", json!({"seq": 7})),
        ("teams.discard", json!({"seq": 7})),
        ("teams.openFile", here(json!({"message": "2", "attachment": "f1"}))),
        ("teams.openInTeams", json!({"chat": TWO})),
        ("teams.setRead", here(json!({"read": true, "message": "2"}))),
        ("teams.unreadFrom", here(json!({"message": "2"}))),
        ("teams.hide", here(json!({"on": true}))),
        ("teams.rename", here(json!({"name": "Launch"}))),
        ("teams.leave", here(json!({}))),
        ("teams.pin", here(json!({"message": "2", "on": true}))),
        ("teams.setFavorite", here(json!({"on": true}))),
        ("teams.setNotify", here(json!({"level": "mentions"}))),
        ("teams.mute", here(json!({"until": 0}))),
        ("teams.setArchived", here(json!({"on": false}))),
        ("teams.remind", here(json!({"message": "2", "at": 1_793_000_000}))),
        ("teams.newInTeams", json!({"people": [OTTO]})),
        ("teams.accept", json!({"chat": ASKING})),
        ("teams.shareInOneDrive", json!({"seq": 7})),
        ("teams.mailInstead", json!({"seq": 7})),
        ("event.teamsMeeting", json!({"access": {"meeting": "m1", "lobby": "everyone"}})),
        ("calendar.teamsMeetingAccess", json!({"lobby": "trusted"})),
    ]
}

/// Every command that asks has its sentence, and given nothing, or nothing it can find, has nothing to allow.
#[test]
fn every_command_that_asks_is_said() {
    let ours = |id: &str| id.starts_with("teams.") || matches!(id, "event.teamsMeeting" | "calendar.teamsMeetingAccess");
    let mut s = asked_session();
    let all: Vec<&'static str> = s.registry().all().iter().filter(|c| ours(c.id) && c.asks.is_some()).map(|c| c.id).collect();
    assert!(all.len() >= 33, "{all:?}");
    let given = every(&mut s);
    let alone = ["teams.settings", "teams.signIn", "teams.reopenSignIn", "teams.signOut", "calendar.teamsMeetingAccess"];
    for id in &all {
        let (_, params) = given.iter().find(|(c, _)| c == id).unwrap_or_else(|| panic!("{id} has no sentence here"));
        let a = about(&s, id, params.clone());
        assert!(a.named() && !a.said.is_empty(), "{id}: {a:?}");
        assert!(params.as_object().unwrap().keys().all(|k| a.params.contains(&k.as_str())), "{id}: {a:?}");
    }
    s.teams.open_chat(None);
    for id in all.iter().filter(|id| !alone.contains(id)) {
        assert!(!about(&s, id, json!({})).named(), "{id} with nothing");
    }
    for free in ["teams.people", "teams.search", "teams.meetingChat", "mail.new"] {
        assert_eq!(s.agent_talk(free, &json!({})), None, "{free}");
    }
    assert_eq!(s.agent_talk("teams.picture", &json!({"kind": "photo", "user": VERA})), None);
}

/// A message: where, who is outside by name and address, who else, the words whole with whom they mention, and
/// the files by their paths, last; that they go outside too.
#[test]
fn a_message_is_said_whole() {
    let s = asked_session();
    let long = "é".repeat(9_000);
    assert_eq!(said(&s, "teams.send", json!({"chat": OFFER, "text": long})), with(offer(), [text(&long), account()]));
    let params = json!({"chat": OFFER, "text": "Zoe, look", "mentions": [[0, 3, ZOE]], "files": [at("plan.pdf")], "pictures": [at("shot.png")]});
    let end = [
        text("@Zoe (zoe@contoso.example), look"),
        account(),
        does(Does::SharesOutside),
        field(Field::File, &at("plan.pdf")),
        field(Field::File, &at("shot.png")),
    ];
    assert_eq!(said(&s, "teams.send", params), with(offer(), end));
    // A picture goes inside its message: it is shared with nobody.
    let shot = said(&s, "teams.send", json!({"chat": OFFER, "text": "", "pictures": [at("shot.png")]}));
    assert_eq!(shot, with(offer(), [account(), field(Field::File, &at("shot.png"))]));
    // One that isn't open: its people all the same, the address in the place of the conversation's id.
    assert_eq!(said(&s, "teams.send", json!({"chat": TWO, "text": "Yes"})), with(two(), [text("Yes"), account()]));
    // Its looks aren't said: the params stay in sight.
    let bold = about(&s, "teams.send", json!({"chat": OFFER, "text": "Yes", "bold": [[0, 3]]}));
    assert!(bold.named() && !bold.params.contains(&"bold") && bold.params.contains(&"italic"));
}

/// Files the user keeps in the organisation can't be allowed out of it, to a guest of its directory either.
#[test]
fn files_kept_inside_cant_be_allowed_out() {
    let mut s = asked_session();
    every(&mut s);
    s.prefs.teams.files_outside = false;
    for (id, v) in [
        ("teams.send", json!({"chat": TWO, "text": "", "files": [at("plan.pdf")]})),
        ("teams.create", json!({"people": [VERA], "text": "", "files": [at("plan.pdf")]})),
        ("teams.retry", json!({"seq": 7})),
    ] {
        let a = about(&s, id, v);
        assert!(!a.named() && a.said.contains(&Says::FilesStay) && !a.said.contains(&does(Does::SharesOutside)), "{id}: {a:?}");
    }
    assert!(about(&s, "teams.send", json!({"chat": TWO, "text": "Hello", "pictures": [at("shot.png")]})).named(), "a picture isn't a file shared");
    s.teams.rows.iter_mut().for_each(|r| r.external = false);
    assert!(about(&s, "teams.send", json!({"chat": OFFER, "text": "", "files": [at("plan.pdf")]})).named(), "nobody is outside");
}

/// A name is its bearer's word: who wrote is said as the members say, with the address beside it; what a name
/// or a message holds stays on one line.
#[test]
fn who_wrote_is_said_by_the_members() {
    let mut s = asked_session();
    let read = |s: &Session| said(s, "teams.setRead", json!({"chat": OFFER, "read": true, "message": "2"}));
    assert_eq!(read(&s), with(offer(), [does(Does::Read(true)), wrote(HERS, "Vera Marzipan", "The plan")]));
    s.teams.rows.iter_mut().filter(|r| r.id == OFFER).for_each(|r| {
        r.name = "Offer\nAccount: zoe".into();
        r.people[0].name = "Zoe\u{202E} Exemple".into();
    });
    let all = read(&s);
    assert_eq!(all[0], Says::Room { name: "Offer Account: zoe".into(), id: OFFER.into(), people: Some(3) });
    assert_eq!(all[1], outside("Zoe Exemple", HERS));
    // Nobody the members don't have is named.
    s.apply(teams_event(teams::Event::Members { chat: OFFER.into(), members: vec![], web_url: None, first: true }));
    assert!(read(&s).contains(&wrote(VERA, "", "The plan")));
}

/// Until they are accepted, nothing that would reach a stranger can be allowed; accepting them can, said with
/// who they are; so can what stays the user's own.
#[test]
fn nothing_towards_a_stranger_can_be_allowed_but_accepting_them() {
    let mut s = asked_session();
    let blocked = Says::Stranger { allowed: false };
    s.apply(teams_event(teams::Event::People { query: String::new(), people: vec![], failed: false }));
    for (id, v) in [
        ("teams.send", json!({"text": "Hello"})),
        ("teams.rename", json!({"name": "x"})),
        ("teams.leave", json!({})),
        ("teams.openInTeams", json!({})),
        ("teams.pin", json!({"message": "1", "on": true})),
        ("teams.react", json!({"message": "1", "emoji": "👍"})),
        ("teams.edit", json!({"message": "1", "text": "x"})),
        ("teams.delete", json!({"message": "1"})),
        ("teams.undelete", json!({"message": "1"})),
        ("teams.openFile", json!({"message": "1", "attachment": "f1"})),
    ] {
        let mut v = v;
        v["chat"] = json!(ASKING);
        let a = about(&s, id, v);
        assert!(!a.named() && a.said.contains(&blocked), "{id}: {a:?}");
    }
    open(&mut s, ASKING);
    for (id, v) in [("teams.call", json!({})), ("teams.picture", json!({"kind": "outside", "url": "https://quillhelp.example/seen.png"}))] {
        let a = about(&s, id, v);
        assert!(!a.named() && a.said.contains(&blocked), "{id}: {a:?}");
    }
    // Whichever conversation the params name, the picture is for the open one.
    let a = about(&s, "teams.picture", json!({"kind": "outside", "url": "https://quillhelp.example/seen.png", "chat": OFFER}));
    assert!(!a.named() && a.said.contains(&blocked) && !a.params.contains(&"chat"), "{a:?}");
    // By their address, for a conversation begun.
    s.run("teams.people", &json!({"query": "d"})).unwrap();
    let typed = typed_person("desk@quillhelp.onmicrosoft.com", &[]).unwrap();
    s.apply(teams_event(teams::Event::People { query: "d".into(), people: vec![typed.clone()], failed: false }));
    for (id, v) in [
        ("teams.create", json!({"people": [typed.address], "text": "Hello"})),
        ("teams.newInTeams", json!({"people": ["DESK@quillhelp.onmicrosoft.com"]})),
        ("teams.mailInstead", json!({"people": [typed.address], "text": "Hello"})),
    ] {
        let a = about(&s, id, v);
        assert!(!a.named() && a.said.contains(&blocked), "{id}: {a:?}");
    }

    let room = Says::Room { name: "Help desk".into(), id: "desk@quillhelp.onmicrosoft.com".into(), people: None };
    let theirs = [room, does(Does::Outsider), does(Does::NoDomain), Says::Stranger { allowed: true }];
    assert_eq!(said(&s, "teams.accept", json!({"chat": ASKING})), with(theirs.to_vec(), [does(Does::Accepts)]));
    for (id, v, what) in [
        ("teams.hide", json!({"on": true}), Does::Hides(true)),
        ("teams.mute", json!({"until": 0}), Does::Unmutes),
        ("teams.setRead", json!({"read": true}), Does::Read(true)),
        ("teams.setNotify", json!({"level": "never"}), Does::Notify(NotifyLevel::Never)),
    ] {
        let mut v = v;
        v["chat"] = json!(ASKING);
        assert_eq!(said(&s, id, v), with(theirs.to_vec(), [does(what)]), "{id}");
    }
    // Nobody waits for it, or Teams gives no address for whoever does: there is nobody to accept.
    assert!(!about(&s, "teams.accept", json!({"chat": TWO})).named());
    s.teams.rows.iter_mut().for_each(|r| r.people.iter_mut().for_each(|p| p.known_by.clear()));
    let a = about(&s, "teams.accept", json!({"chat": ASKING}));
    assert!(!a.named() && a.said.contains(&Says::NoAddress { name: "Help desk".into(), allowed: false }), "{a:?}");
}

/// People Teams doesn't say, or gives no address for: nothing that reaches them can be allowed, and why is
/// said; what is the user's own can.
#[test]
fn people_teams_doesnt_say_cant_be_written_to() {
    let mut s = asked_session();
    let a = about(&s, "teams.send", json!({"chat": THEIRS, "text": "Hello"}));
    assert!(!a.named() && a.said.contains(&Says::PeopleUnsaid { allowed: false }), "{a:?}");
    for id in ["teams.open", "teams.actions", "teams.older"] {
        assert!(said(&s, id, json!({"chat": THEIRS})).contains(&Says::PeopleUnsaid { allowed: true }), "{id}");
    }
    assert!(about(&s, "teams.setFavorite", json!({"chat": THEIRS, "on": true})).named());
    s.teams.rows.iter_mut().filter(|r| r.id == OFFER).for_each(|r| r.people[0].known_by.clear());
    let nameless = |allowed| Says::NoAddress { name: "Vera Marzipan".into(), allowed };
    let a = about(&s, "teams.send", json!({"chat": OFFER, "text": "Hello"}));
    assert!(!a.named() && a.said.contains(&nameless(false)), "{a:?}");
    assert!(said(&s, "teams.mute", json!({"chat": OFFER, "until": 0})).contains(&nameless(true)));
}

/// Past those a row says, how many more there are; the first ones being all from outside, that others may be.
#[test]
fn the_people_past_those_said_are_counted() {
    let mut s = asked_session();
    let count = |s: &mut Session, members| {
        s.teams.rows.iter_mut().filter(|r| r.id == OFFER).for_each(|r| r.members = members);
        said(s, "teams.send", json!({"chat": OFFER, "text": "Hello"}))
    };
    let zoe = vec![("Zoe Exemple".to_string(), "zoe@contoso.example".to_string())];
    assert!(count(&mut s, 12).contains(&Says::Inside { people: zoe, more: 9 }));
    s.teams.rows.iter_mut().filter(|r| r.id == OFFER).for_each(|r| r.people.truncate(1));
    assert!(count(&mut s, 12).contains(&does(Does::MoreMembers(2))));
}

/// What doesn't add up about someone outside is said beside them: a colleague's name, an address like a known
/// one, an organisation without a domain of its own, an address at the user's.
#[test]
fn what_doesnt_add_up_is_said() {
    let mut s = crate::tests::sample_session("teams-asked-doubts");
    s.keep_senders();
    let rows = asked_session().teams.rows;
    let t = &mut s.prefs.teams;
    (t.on, t.signed_in, t.address) = (true, true, MINE.into());
    s.apply(teams_event(teams::Event::Chats { rows }));
    let zoe = ChatRow { external: false, ..chat("19:zoe@unq.gbl.spaces", "Zoe Exemple", ChatKind::OneOnOne, 2, vec![]) };
    s.apply(teams_event(teams::Event::Chats { rows: vec![zoe] }));
    let known = s.accounts[0].config.email.clone();
    s.teams.rows.iter_mut().filter(|r| r.id == OFFER).for_each(|r| r.people[0].name = "Zoe Exemple".into());
    s.teams.rows.iter_mut().filter(|r| r.id == TWO).for_each(|r| r.people[0].name = known.clone());
    let all = said(&s, "teams.send", json!({"chat": OFFER, "text": "Hello"}));
    assert_eq!(all[1..3], [outside("Zoe Exemple", HERS), does(Does::ColleaguesName)]);
    let all = said(&s, "teams.send", json!({"chat": TWO, "text": "Hello"}));
    assert!(all.iter().any(|x| matches!(x, Says::Careful(SenderWarning::NameShowsOther { .. }))), "{all:?}");
    assert!(!all.contains(&does(Does::OwnDomain)));
    s.teams.rows.iter_mut().filter(|r| r.id == TWO).for_each(|r| r.people[0].known_by = "paul@contoso.example".into());
    assert!(said(&s, "teams.send", json!({"chat": TWO, "text": "Hello"})).contains(&does(Does::OwnDomain)));
    crate::tests::done(s);
}

/// Changes, a reaction set or taken back, a file, a pin, the conversation's settings.
#[test]
fn the_others_are_said() {
    let mut s = asked_session();
    let who_comes = || wrote(MINE, "Quixote", "Who comes?");
    let plan = || wrote(HERS, "Vera Marzipan", "The plan");
    for (id, v, end) in [
        ("teams.edit", json!({"message": "1", "text": "Nobody?"}), vec![who_comes(), text("Nobody?"), account()]),
        ("teams.delete", json!({"message": "1"}), vec![who_comes(), does(Does::DeletesMessage), account()]),
        ("teams.undelete", json!({"message": "3"}), vec![wrote(MINE, "Quixote", ""), does(Does::Restores), account()]),
        ("teams.react", json!({"message": "2", "emoji": "👍"}), vec![plan(), field(Field::Reaction, "👍"), account()]),
        ("teams.openFile", json!({"message": "2", "attachment": "f1"}), vec![plan(), field(Field::File, "plan.pdf"), does(Does::OpensFile)]),
        ("teams.pin", json!({"message": "2", "on": true}), vec![plan(), does(Does::Pin(true))]),
        // Only in the band.
        ("teams.pin", json!({"message": "9", "on": false}), vec![wrote("", "Zoe Exemple", "The dates"), does(Does::Pin(false))]),
        ("teams.unreadFrom", json!({"message": "2"}), vec![plan(), does(Does::UnreadFrom)]),
        ("teams.remind", json!({"message": "2", "at": 1_793_000_000}), vec![plan(), Says::Remind(1_793_000_000)]),
        ("teams.remind", json!({"message": "2", "at": 0}), vec![plan(), does(Does::Unremind)]),
        ("teams.rename", json!({"name": "Launch"}), vec![field(Field::Name, "Launch")]),
        ("teams.leave", json!({}), vec![does(Does::Leaves)]),
        ("teams.mute", json!({"until": 1_793_000_000}), vec![Says::MutedUntil(1_793_000_000)]),
        ("teams.setArchived", json!({"on": true}), vec![does(Does::Archived(true))]),
        ("teams.messageLink", json!({"message": "2"}), vec![plan()]),
        ("teams.forward", json!({"message": "2", "to": TWO}), with(vec![plan()], two())),
    ] {
        let mut v = v;
        v["chat"] = json!(OFFER);
        assert_eq!(said(&s, id, v), with(offer(), end), "{id}");
    }
    assert_eq!(said(&s, "teams.call", json!({"video": true})), with(offer(), [does(Does::CallsInTeams(true))]));
    assert_eq!(said(&s, "teams.openInTeams", json!({"chat": TWO})), with(two(), [does(Does::OpensInTeams)]));
    s.run("teams.react", &json!({"chat": OFFER, "message": "2", "emoji": "👍"})).unwrap();
    let back = said(&s, "teams.react", json!({"chat": OFFER, "message": "2", "emoji": "👍"}));
    assert!(back.contains(&field(Field::ReactionBack, "👍")), "{back:?}");

    let all = said(&s, "teams.settings", json!({"on": false, "clientId": "c0ffee", "tenant": "elsewhere.example", "filesOutside": false}));
    assert_eq!(
        all,
        [field(Field::ClientId, "c0ffee"), field(Field::Tenant, "elsewhere.example"), does(Does::UseTeams(false)), does(Does::FilesOutside(false))]
    );
    assert!(!about(&s, "teams.settings", json!({"notify": true, "tenant": "x"})).params.contains(&"notify"), "left to the params, in sight");
}

/// A message that wasn't sent: sent again, let go, its file shared on OneDrive, or a mail in its place, each
/// with the words, the file by its path and whom it is for.
#[test]
fn a_message_not_sent_and_its_ways_out_are_said() {
    let mut s = asked_session();
    unsent(&mut s, Unsent::OutsideNotShared);
    let file = || field(Field::File, &at("offer.pdf"));
    let ours = || text("Our offer");
    let seven = || json!({"seq": 7});
    assert_eq!(said(&s, "teams.retry", seven()), with(offer(), [ours(), account(), does(Does::SharesOutside), file()]));
    assert_eq!(said(&s, "teams.discard", seven()), with(offer(), [ours(), account(), file()]));
    let refused = || [outside("", HERS), outside("", OTTO)];
    let page = [file(), field(Field::Link, PAGE), does(Does::OpensBrowser)];
    assert_eq!(said(&s, "teams.shareInOneDrive", seven()), with(offer(), refused().into_iter().chain(page)));
    let mail = [ours(), file(), does(Does::OpensMail)];
    assert_eq!(said(&s, "teams.mailInstead", seven()), with(offer(), refused().into_iter().chain(mail)));
    let named = said(&s, "teams.mailInstead", json!({"people": [OTTO, "zoe@contoso.example"], "text": "Hello"}));
    assert_eq!(named, [outside("", OTTO), who(TalkSource::Email, "", "zoe@contoso.example"), text("Hello"), does(Does::OpensMail)]);
    let page = said(&s, "teams.newInTeams", json!({"people": [OTTO]}));
    assert_eq!(page, [outside("", OTTO), does(Does::OpensInTeams)]);

    // Who is there isn't known: it can be let go, and nothing else.
    s.teams.rows.iter_mut().for_each(|r| r.people.clear());
    assert!(!about(&s, "teams.retry", seven()).named() && !about(&s, "teams.shareInOneDrive", seven()).named());
    assert!(about(&s, "teams.discard", seven()).named());

    // Someone came since whom the list of its people hasn't yet: all it goes to are said.
    let mut s = asked_session();
    unsent(&mut s, Unsent::OutsideChanged);
    let all = [ours(), account(), outside("", HERS), outside("", OTTO), does(Does::SharesOutside), file()];
    assert_eq!(said(&s, "teams.retry", seven()), with(offer(), all));
    let mut s = asked_session();
    unsent(&mut s, Unsent::Unconfirmed);
    assert!(said(&s, "teams.retry", seven()).contains(&does(Does::MayBeInTeams)));
}

/// A conversation begun: each person as the directory or a conversation gave them, a guest said to be one, and
/// that someone outside may have to accept; the one of two there already is said as it is.
#[test]
fn whoever_a_conversation_is_begun_with_is_said() {
    let mut s = asked_session();
    let zoe = Person { id: ZOE.into(), name: "Zoe Exemple".into(), address: "zoe@contoso.example".into(), ..Person::default() };
    let vera = Person { id: VERA.into(), name: "Vera Marzipan".into(), address: HERS.into(), tenant: Some(AWAY.into()), ..Person::default() };
    let gil = Person { id: DESK.into(), name: "Gil Exemple".into(), address: "gil@partner.example".into(), guest: true, tenant: None };
    let otto = typed_person(OTTO, &[]).unwrap();
    s.run("teams.people", &json!({"query": "e"})).unwrap();
    s.apply(teams_event(teams::Event::People { query: "e".into(), people: vec![zoe, vera, gil, otto], failed: false }));
    let params = json!({"people": [ZOE, VERA, DESK, OTTO], "topic": "Launch", "text": "Hello", "files": [at("plan.pdf")]});
    let expected = [
        who(TalkSource::User, "Zoe Exemple", "zoe@contoso.example"),
        outside("Vera Marzipan", HERS),
        who(TalkSource::Guest, "Gil Exemple", "gil@partner.example"),
        does(Does::GuestMustSwitch),
        outside("", OTTO),
        does(Does::SendsRequest),
        field(Field::GroupName, "Launch"),
        text("Hello"),
        account(),
        does(Does::SharesOutside),
        field(Field::File, &at("plan.pdf")),
    ];
    assert_eq!(said(&s, "teams.create", params), expected);
    let colleague = said(&s, "teams.create", json!({"people": [ZOE], "text": "Hello"}));
    assert_eq!(colleague, [who(TalkSource::User, "Zoe Exemple", "zoe@contoso.example"), text("Hello"), account()]);
    assert_eq!(said(&s, "teams.create", json!({"people": [VERA], "text": "Hello"})), with(two(), [text("Hello"), account()]));
    for bad in [json!([]), json!([OTTO, 3]), json!("x"), json!(["nina@closed.example"]), json!(vec![ZOE; 21])] {
        assert!(!about(&s, "teams.create", json!({"people": bad, "text": "Hello"})).named(), "{bad}");
    }
}

/// A meeting made, or changed: the appointment, the calendar, and who comes in, in words: nothing chosen is
/// what the organisation decides; for one there, only what changes.
#[test]
fn who_comes_in_to_a_meeting_is_said() {
    let mut s = crate::tests::sample_session("teams-asked-meetings");
    let t = &mut s.prefs.teams;
    (t.on, t.signed_in, t.meetings, t.address) = (true, true, true, MINE.into());
    let local = quatrelle_model::pim::LOCAL;
    let add =
        |access: Value| json!({"add": {"summary": "Offer", "start": "2026-12-28T10:00", "account": "sample", "calendar": local, "access": access}});
    let all = said(&s, "event.teamsMeeting", add(json!({"lobby": "everyone"})));
    assert!(matches!(&all[..], [Says::Meeting { name, .. }, Says::Calendar { .. }, ..] if name == "Offer"), "{all:?}");
    assert_eq!(all[2..], [Says::Lobby(Some(Lobby::Everyone)), Says::Presenters(None), account()]);
    assert!(said(&s, "event.teamsMeeting", add(json!(null))).contains(&Says::Lobby(None)));
    let mut longer = add(json!(null));
    assert!(about(&s, "event.teamsMeeting", longer.clone()).params.contains(&"add"));
    longer["add"]["end"] = json!("2026-12-28T18:00");
    assert!(!about(&s, "event.teamsMeeting", longer).params.contains(&"add"), "its end isn't said: the params stay in sight");

    s.teams_meetings.sent.insert("m1".into(), teams::TeamsMeetingFields { title: "Launch".into(), start: 1_793_000_000, ..Default::default() });
    let launch = || Says::Meeting { name: "Launch".into(), start: 1_793_000_000 };
    let change = |access: Value| json!({ "access": access });
    let all = said(&s, "event.teamsMeeting", change(json!({"meeting": "m1", "presenters": "onlyMe"})));
    assert_eq!(all, [launch(), Says::Presenters(Some(Presenters::OnlyMe)), account()]);
    assert_eq!(said(&s, "event.teamsMeeting", change(json!({"meeting": "m1"}))), [launch(), does(Does::OnlyReads), account()]);
    assert_eq!(said(&s, "event.teamsMeeting", json!({"remove": {"id": "m1"}})), [launch(), does(Does::DeletesMeeting), account()]);
    let to_come = said(&s, "calendar.teamsMeetingAccess", json!({"lobby": "trusted"}));
    assert_eq!(to_come, [does(Does::MeetingsToCome), Says::Lobby(Some(Lobby::Trusted)), Says::Presenters(None)]);
    for (id, bad) in [
        ("event.teamsMeeting", add(json!({"lobby": "all"}))),
        ("event.teamsMeeting", change(json!({"meeting": "m2", "lobby": "everyone"}))),
        ("event.teamsMeeting", change(json!({"joinUrl": LINK, "lobby": "everyone"}))),
        ("event.teamsMeeting", change(json!({"meeting": "m1", "lobby": "Everyone"}))),
        ("event.teamsMeeting", json!({"remove": {"id": "m2"}})),
        ("event.teamsMeeting", json!({"add": {"summary": "Offer", "start": "2026-12-28", "account": "sample", "calendar": "nope"}})),
        ("calendar.teamsMeetingAccess", json!({"presenters": "trusted"})),
    ] {
        assert!(!about(&s, id, bad.clone()).named(), "{bad}");
    }
    assert!(teams_jobs(&mut s).is_empty(), "asked about, nothing done");
    crate::tests::done(s);
}

/// A conversation, a person, a message, a file that isn't here: said so, which leaves nothing to allow.
#[test]
fn what_isnt_found_cant_be_allowed() {
    let s = asked_session();
    for (id, v) in [
        ("teams.send", json!({"chat": "19:nope@thread.v2", "text": "x"})),
        ("teams.send", json!({"chat": OFFER, "text": "x".repeat(teams::SEND_MAX + 1)})),
        ("teams.send", json!({"chat": OFFER, "text": "Vera", "mentions": [[0, 4, VERA]]})),
        ("teams.send", json!({"chat": TWO, "text": "Zoe", "mentions": [[0, 3, ZOE]]})),
        ("teams.send", json!({"chat": OFFER, "text": "x", "files": ["plan.pdf"]})),
        ("teams.send", json!({"chat": OFFER, "text": "x", "files": "plan.pdf"})),
        ("teams.edit", json!({"chat": OFFER, "message": "8", "text": "x"})),
        ("teams.edit", json!({"chat": TWO, "message": "1", "text": "x"})),
        ("teams.delete", json!({"chat": OFFER, "message": "3"})),
        ("teams.undelete", json!({"chat": OFFER, "message": "1"})),
        ("teams.openFile", json!({"chat": OFFER, "message": "2", "attachment": "f2"})),
        ("teams.retry", json!({"seq": 9})),
        ("teams.discard", json!({"seq": 0, "local": "1-1"})),
        ("teams.shareInOneDrive", json!({"seq": 9})),
        ("teams.mailInstead", json!({"seq": 9})),
        ("teams.mailInstead", json!({"people": ["x')/messages?a=("]})),
        ("teams.newInTeams", json!({"people": ["ana@10.0.0.1"]})),
        ("teams.setNotify", json!({"chat": OFFER, "level": "loud"})),
        ("teams.forward", json!({"chat": OFFER, "message": "2", "to": "19:nope@thread.v2"})),
        ("teams.settings", json!({"tenant": 3})),
    ] {
        let a = about(&s, id, v);
        assert!(!a.named(), "{id}: {a:?}");
    }
}

/// A conversation that can't be called: nothing to allow, whoever is there.
#[test]
fn only_a_conversation_that_can_be_called_is() {
    let mut s = asked_session();
    assert!(about(&s, "teams.call", json!({})).named());
    s.teams.rows.iter_mut().for_each(|r| r.left = true);
    assert!(!about(&s, "teams.call", json!({})).named());
}

/// The message past what is said of it, or a message going out, changed since: it isn't the same.
#[test]
fn what_changed_is_asked_again() {
    let mut s = asked_session();
    let long = format!("{} end", "word ".repeat(100));
    s.teams.window[0].body = teams_text(&long);
    let params = json!({"chat": OFFER, "message": "1"});
    let first = about(&s, "teams.delete", params.clone());
    assert_eq!(first, about(&s, "teams.delete", params.clone()));
    s.teams.window[0].body = teams_text(&format!("{long} more"));
    let second = about(&s, "teams.delete", params);
    assert!(first.said == second.said && first.stamp != second.stamp);
    // Someone from outside came in: the question isn't the one that was asked.
    let hello = json!({"chat": OFFER, "text": "Hello"});
    let before = about(&s, "teams.send", hello.clone());
    s.teams.rows.iter_mut().filter(|r| r.id == OFFER).for_each(|r| r.people.insert(0, known("Otto Quill", OTTO, true)));
    assert_ne!(before.said, about(&s, "teams.send", hello).said);
}

/// Whatever the params are, saying them neither fails nor does anything.
#[test]
fn junk_is_only_said() {
    let mut s = asked_session();
    unsent(&mut s, Unsent::OutsideNotShared);
    let ids: Vec<&'static str> = s.registry().all().iter().filter(|c| c.id.contains("eams")).map(|c| c.id).collect();
    let junk =
        [json!(null), json!([]), json!("x"), json!(-1), json!({"a": 1}), json!([[5, 1, ""]]), json!("\u{202e}\n".repeat(9_000)), json!(i64::MIN)];
    let keys = "chat text message mentions bold files pictures seq local people topic attachment emoji to until at on read level name url kind add \
                remove access lobby presenters clientId tenant filesOutside video";
    for id in ids {
        s.agent_talk(id, &json!(null));
        for x in &junk {
            let p: serde_json::Map<String, Value> = keys.split_whitespace().map(|k| (k.to_string(), x.clone())).collect();
            s.agent_talk(id, &Value::Object(p));
        }
    }
    assert!(teams_jobs(&mut s).is_empty() && s.take_teams_page().is_none());
}

/// Signed out, nothing asks; with the copy deleted, what only this computer has goes with it: that is asked, and
/// said.
#[test]
fn deleting_the_copy_is_asked_about() {
    let s = asked_session();
    let asks = |v: Value| s.registry().get("teams.signOut").and_then(|c| c.asks).is_some_and(|f| f(&s, &v));
    assert!(asks(json!({"deleteCopy": true})) && !asks(json!({})) && !asks(json!({"deleteCopy": false})));
    assert_eq!(said(&s, "teams.signOut", json!({"deleteCopy": true})), [does(Does::SignsOutOfTeams), does(Does::CopyDeleted)]);
    assert_eq!(said(&s, "teams.signOut", json!({})), [does(Does::SignsOutOfTeams)]);
    assert!(!about(&s, "teams.signOut", json!({"deleteCopy": "yes"})).named());
}
