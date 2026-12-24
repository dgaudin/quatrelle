// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: A conversation begun with someone outside the organisation: met already, or known by their address alone; what a
//! refusal leaves, and the ways out of it.

use quatrelle_model::pim::teams::{ChatKind, ChatRow, Member, NotCreated, Op, Person, Sender, typed_person};

use super::*;
use crate::{TeamsCreating, TeamsCreation, TeamsPage};

const ME: &str = "00000000-0000-4000-8000-0000000000e1";
const HOME: &str = "00000000-0000-4000-8000-00000000c0c0";
const ZOE: &str = "00000000-0000-4000-8000-0000000000e2";
const VERA: &str = "00000000-0000-4000-8000-0000000000f1";
const AWAY: &str = "00000000-0000-4000-8000-00000000fafa";
const HERS: &str = "vera@client.example";
const OTTO: &str = "otto@quillworks.example";
const CHAT: &str = "19:chat1@thread.v2";

fn zoe() -> Person {
    Person { id: ZOE.into(), name: "Zoe Exemple".into(), address: "zoe@contoso.example".into(), ..Person::default() }
}

fn vera() -> Person {
    Person { id: VERA.into(), name: "Vera Marzipan".into(), address: HERS.into(), tenant: Some(AWAY.into()), ..Person::default() }
}

/// Vera, as a guest of the directory: another identity.
fn guest() -> Person {
    Person { id: "0000000a-0000-4000-8000-0000000000f1".into(), guest: true, tenant: None, ..vera() }
}

fn otto() -> Person {
    typed_person(OTTO, &[]).unwrap()
}

fn session(rows: Vec<ChatRow>) -> Session {
    let mut s = signed_in(rows);
    let t = &mut s.prefs.teams;
    (t.object_id, t.tenant_id, t.address) = (ME.into(), HOME.into(), "quixote@contoso.example".into());
    s
}

fn found(s: &mut Session, query: &str, people: Vec<Person>) -> Vec<Person> {
    s.run("teams.people", &json!({"query": query})).unwrap();
    s.apply(teams_event(teams::Event::People { query: query.into(), people, failed: false }));
    s.take_jobs();
    s.teams.people.clone().unwrap().people
}

fn with(person: &str, stranger: bool) -> ChatRow {
    ChatRow { id: CHAT.into(), kind: ChatKind::OneOnOne, person: Some(person.into()), members: 2, external: true, stranger, ..row(1, 10) }
}

fn sent(jobs: &[teams::Job]) -> usize {
    jobs.iter().filter(|j| matches!(j, teams::Job::Op { op: Op::Send { .. } })).count()
}

/// Each is asked for as the directory gave them: by their id, or by their address when it is all that is
/// known of them. Only them: an address never given isn't taken, nor one for someone who has an id.
#[test]
fn people_outside_are_chosen_as_they_were_given() {
    let mut s = session(vec![]);
    assert_eq!(found(&mut s, "e", vec![zoe(), vera(), otto(), otto(), vera()]), [zoe(), vera(), otto()], "each once");
    for bad in [json!([HERS]), json!(["nina@closed.example"]), json!([OTTO, "OTTO@quillworks.example"]), json!([""])] {
        assert!(matches!(s.run("teams.create", &json!({"people": bad, "text": "Hello"})), Err(CmdError::Params(_))), "{bad}");
    }
    assert!(teams_jobs(&mut s).is_empty() && s.teams.creating.is_none());
    s.run("teams.create", &json!({"people": [ZOE, VERA, OTTO.to_uppercase()], "text": "Hello", "topic": "Launch"})).unwrap();
    let jobs = teams_jobs(&mut s);
    let [teams::Job::Create { people, topic, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!((people.as_slice(), topic.as_deref()), ([zoe(), vera(), otto()].as_slice(), Some("Launch")));
}

/// Someone met and the same by the address typed are one person, and the user isn't one to write to: refused
/// here, where it is said; Teams would leave the window waiting.
#[test]
fn nobody_is_asked_twice_nor_the_user() {
    let mut s = session(vec![]);
    let hers = typed_person(HERS, &[]).unwrap();
    let mine = typed_person("quixote@contoso.example", &[]).unwrap();
    assert_eq!(found(&mut s, "e", vec![vera(), hers, mine]).len(), 3);
    for twice in [json!([VERA, HERS]), json!(["quixote@contoso.example"]), json!([VERA, VERA.to_uppercase()])] {
        assert!(matches!(s.run("teams.create", &json!({"people": twice, "text": "Hello"})), Err(CmdError::Params(_))), "{twice}");
    }
    assert!(teams_jobs(&mut s).is_empty() && s.teams.creating.is_none());
}

/// A half-known person is nobody: an id without its organisation's, an address that isn't one.
#[test]
fn half_known_people_are_not_offered() {
    let mut s = session(vec![]);
    let bad = vec![
        Person { tenant: Some("client.example".into()), ..vera() },
        Person { address: "vera@client.example,eve@evil.example".into(), ..vera() },
        Person { address: "x')/messages?a=(".into(), ..otto() },
        Person { tenant: Some("evil.example".into()), ..otto() },
        Person { guest: true, ..vera() },
    ];
    assert!(found(&mut s, "vera", bad).is_empty());
}

/// The first message goes once the conversation exists; the refusal keeps nothing here and asks nothing
/// again: what was typed is still the window's.
#[test]
fn the_first_message_goes_to_the_address_typed_or_not_at_all() {
    let mut s = session(vec![]);
    found(&mut s, OTTO, vec![otto()]);
    let ask = json!({"people": [OTTO], "text": "Hello"});
    let local = s.run("teams.create", &ask).unwrap()["creating"].as_str().unwrap().to_string();
    assert_eq!(teams_jobs(&mut s), [teams::Job::Create { local: local.clone(), people: vec![otto()], topic: None }]);
    let code = Some("HTTP 403 Forbidden".to_string());
    s.apply(teams_event(teams::Event::NotCreated { local: local.clone(), why: NotCreated::Outside, code: code.clone() }));
    assert_eq!(s.teams.creating, Some(TeamsCreating::Failed { why: NotCreated::Outside, code: code.clone() }));
    assert_eq!(s.teams_creation(&local), Some(&TeamsCreation::NotMade { why: NotCreated::Outside, code }));
    assert!(teams_jobs(&mut s).is_empty(), "nothing asked again");
    // Sent again by the user, and made this time.
    let local = s.run("teams.create", &ask).unwrap()["creating"].as_str().unwrap().to_string();
    s.apply(teams_event(teams::Event::Chats { rows: vec![with(VERA, false)] }));
    s.take_jobs();
    s.apply(teams_event(teams::Event::Created { local, chat: CHAT.into() }));
    assert_eq!((sent(&teams_jobs(&mut s)), s.teams.open.as_deref()), (1, Some(CHAT)));
}

/// Someone who wrote first and isn't accepted yet isn't offered as who they say they are. Their address
/// typed whole still is, for Graph to say whose it is; were it theirs, nothing goes before they are accepted,
/// and it is said.
#[test]
fn someone_not_accepted_isnt_written_to_by_their_name() {
    let mut s = session(vec![with(VERA, true)]);
    assert!(found(&mut s, "vera", vec![vera()]).is_empty());
    let hers = typed_person(HERS, &[]).unwrap();
    assert_eq!(found(&mut s, HERS, vec![vera(), guest()]), [hers.clone(), guest()]);
    let local = s.run("teams.create", &json!({"people": [HERS], "text": "Hello"})).unwrap()["creating"].as_str().unwrap().to_string();
    assert_eq!(teams_jobs(&mut s), [teams::Job::Create { local: local.clone(), people: vec![hers], topic: None }]);
    s.apply(teams_event(teams::Event::Created { local: local.clone(), chat: CHAT.into() }));
    let jobs = teams_jobs(&mut s);
    assert!(jobs.iter().all(|j| matches!(j, teams::Job::Open { .. } | teams::Job::Pinned { .. })), "nothing sent: {jobs:?}");
    assert!(s.teams.outgoing.is_empty());
    // Shown, at its barrier: what was typed is for its box, whoever typed it knowing it for theirs.
    assert_eq!((s.teams.creating.clone(), s.teams.open.as_deref()), (None, Some(CHAT)));
    assert_eq!(s.teams_creation(&local), Some(&TeamsCreation::HeldBack { chat: CHAT.into() }));
    assert_eq!(s.teams_creation("another"), None);
    assert!(matches!(s.teams_creation_answer(&local), Some(Err(why)) if why.starts_with("nothing was sent") && why.contains("accepted")));
    assert!(s.notices.iter().any(|n| n.text.contains("accept them")), "{:?}", s.notices);
    // Accepted: as anyone.
    let mut s = session(vec![with(VERA, false)]);
    assert_eq!(found(&mut s, "vera", vec![vera()]), [vera()]);
    let v = s.run("teams.create", &json!({"people": [VERA], "text": "Hello"})).unwrap();
    assert_eq!(sent(&teams_jobs(&mut s)), 1);
    assert_eq!(s.teams_creation(v["local"].as_str().unwrap()), Some(&TeamsCreation::Begun { chat: CHAT.into() }));
}

/// Files kept in the organisation: refused before anyone outside is asked, not after.
#[test]
fn a_file_kept_inside_begins_nothing_outside() {
    let mut s = session(vec![]);
    s.prefs.teams.files_outside = false;
    found(&mut s, "e", vec![zoe(), vera(), guest(), otto()]);
    let file = std::env::temp_dir().join("offer.pdf").to_string_lossy().into_owned();
    let to = |people: Value| json!({"people": people, "text": "Hello", "files": [file]});
    for people in [json!([VERA]), json!([OTTO]), json!([guest().id]), json!([ZOE, OTTO])] {
        assert!(matches!(s.run("teams.create", &to(people.clone())), Err(CmdError::Disabled(why)) if why.contains("outside")), "{people}");
    }
    assert!(teams_jobs(&mut s).is_empty() && s.teams.creating.is_none());
    s.run("teams.create", &to(json!([ZOE]))).unwrap();
    assert_eq!(teams_jobs(&mut s).len(), 1, "a colleague's goes");
}

/// Teams' own page to begin a conversation: one of Teams' links, in the user's organisation, with these
/// addresses and nobody else. Nothing is asked of Graph.
#[test]
fn a_conversation_is_begun_in_teams_itself() {
    let mut s = session(vec![]);
    let v = s.run("teams.newInTeams", &json!({"people": ["o'neil+a@client.example", "pia@gmail.com"]})).unwrap();
    let link = format!("https://teams.microsoft.com/l/chat/0/0?tenantId={HOME}&users=o%27neil%2Ba%40client.example,pia%40gmail.com");
    assert_eq!(v, json!({"url": link}));
    assert_eq!(s.take_teams_page(), Some(TeamsPage::Chat(link)));
    assert!(teams_jobs(&mut s).is_empty());
    // Which organisation isn't known: no link that Teams would open in another.
    s.prefs.teams.tenant_id = String::new();
    assert!(matches!(s.run("teams.newInTeams", &json!({"people": [OTTO]})), Err(CmdError::Disabled(_))));
    assert_eq!(s.take_teams_page(), None);
}

/// A mail to them with what was typed, over the signature, for the user to look over. An address is one
/// recipient: what a mail would read as two isn't written to.
#[test]
fn a_mail_is_written_instead() {
    let mut s = sample_session("teams-mail-instead");
    s.prefs.teams.on = true;
    s.prefs.teams.signed_in = true;
    s.take_jobs();
    let v = s.run("teams.mailInstead", &json!({"people": [OTTO, HERS], "text": "Hello,\nthe offer"})).unwrap();
    let c = s.compose.as_ref().unwrap();
    assert_eq!((v["compose"].as_u64(), c.to.as_str(), c.subject.as_str()), (Some(c.id), "otto@quillworks.example; vera@client.example; ", ""));
    assert!(c.body.starts_with("Hello,\nthe offer") && c.attachments.is_empty(), "{:?}", c.body);
    assert!(!s.take_jobs().iter().any(|j| matches!(j, quatrelle_model::Job::Send { .. })), "nothing sent");
    s.compose = None;
    assert!(matches!(s.run("teams.mailInstead", &json!({"people": ["eve@evil.example", "ana;eve@client.example"]})), Err(CmdError::Params(_))));
    assert!(s.compose.is_none());
    done(s);
    // No account to write from.
    assert!(matches!(session(vec![]).run("teams.mailInstead", &json!({"people": [OTTO]})), Err(CmdError::Disabled(_))));
}

/// A group with Vera, a guest and a colleague, open, and a message of `sender`.
fn group(stranger: bool, sender: Sender) -> Session {
    let mut s = session(vec![ChatRow { kind: ChatKind::Group, stranger, ..row(1, 10) }]);
    open(&mut s, CHAT);
    let member = |p: Person| Member {
        user_id: p.id,
        name: p.name,
        address: p.address,
        kind: "aadUserConversationMember".into(),
        tenant_id: Some(p.tenant.unwrap_or_else(|| HOME.into())),
        roles: vec![if p.guest { "guest" } else { "owner" }.into()],
    };
    let nowhere = Member { tenant_id: None, user_id: "00000000-0000-4000-8000-0000000000f9".into(), ..member(zoe()) };
    let unsaid = Member { address: String::new(), user_id: "00000000-0000-4000-8000-0000000000f8".into(), ..member(vera()) };
    let members = vec![member(zoe()), member(vera()), member(guest()), nowhere, unsaid];
    s.apply(teams_event(teams::Event::Members { chat: CHAT.into(), members, web_url: None, first: true }));
    let m = quatrelle_model::pim::teams::ChatMessage { sender, ..msg(CHAT, 1) };
    s.apply(teams_event(teams::Event::Messages { chat: CHAT.into(), messages: vec![m], fresh: true, older: false }));
    s.take_jobs();
    s
}

fn by(id: &str, tenant: Option<&str>) -> Sender {
    Sender::User { id: id.into(), name: "Someone".into(), identity_type: Some("aadUser".into()), tenant_id: tenant.map(Into::into) }
}

/// Answered privately: whoever the conversation's members say, reached as they are. Its members' word goes
/// before the message's; nobody is a colleague because nothing says where they are from.
#[test]
fn a_member_outside_is_answered_privately_as_who_they_are() {
    let reply = json!({"chat": CHAT, "message": msg(CHAT, 1).id});
    for (p, says) in [(vera(), Some(AWAY)), (vera(), None), (vera(), Some(HOME)), (guest(), Some(HOME)), (zoe(), None)] {
        let mut s = group(false, by(&p.id, says));
        let v = s.run("teams.replyPrivately", &reply).unwrap();
        assert_eq!(v["newChat"], json!({"person": p.id, "name": p.name, "address": p.address, "guest": p.guest, "tenant": p.tenant}));
        s.run("teams.create", &json!({"people": [p.id], "text": "Hello"})).unwrap();
        assert!(matches!(&teams_jobs(&mut s)[..], [teams::Job::Create { people, .. }] if people[..] == [p]));
    }
    let refused = |mut s: Session| matches!(s.run("teams.replyPrivately", &reply), Err(CmdError::Disabled(_)));
    // A member of no organisation said, whatever the message says; one without an address to check; someone
    // who isn't a member and is from elsewhere.
    assert!(refused(group(false, by("00000000-0000-4000-8000-0000000000f9", Some(HOME)))));
    assert!(refused(group(false, by("00000000-0000-4000-8000-0000000000f8", Some(AWAY)))));
    assert!(refused(group(false, by("00000000-0000-4000-8000-0000000000f7", Some(AWAY)))));
    assert!(refused(group(false, by("00000000-0000-4000-8000-0000000000f7", None))));
    // Nobody in a conversation a stranger began.
    assert!(refused(group(true, by(ZOE, Some(HOME)))));
}
