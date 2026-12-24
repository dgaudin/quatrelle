// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The sample's chats: what they show, that whatever is done in them is answered at once and stays
//! here, and that no other account ever has anything of them.

use quatrelle_model::AccountConfig;
use quatrelle_model::dates::Clock;
use quatrelle_model::pim::talk::{Job as TalkJob, row_id};
use quatrelle_model::pim::teams::{Attachment, ChatKind, Presence, Status, TeamsSettings};
use quatrelle_store::Store;
use serde_json::{Value, json};

use super::*;
use crate::{ChatActionId, ChatService};

mod spaces;

/// A Tuesday, in the afternoon.
const NOW: i64 = 1_791_902_000;

/// The sample mailbox with its chats, on `store`.
fn sample_on(store: &Store) -> Session {
    crate::sample::seed_if_empty(store, NOW).unwrap();
    let mut s = Session::open(Some(store.clone()), Clock::new(NOW, 0));
    give_chats(&mut s);
    s
}

fn sample() -> Session {
    sample_on(&Store::memory())
}

/// A session with an account of one's own, on a server.
fn own_account() -> Session {
    let store = Store::memory();
    let mine = AccountConfig {
        id: "a1".into(),
        email: "ana@example.org".into(),
        imap: quatrelle_model::ServerConfig { host: "mail.example.org".into(), ..Default::default() },
        ..Default::default()
    };
    store.save_accounts(std::slice::from_ref(&mine)).unwrap();
    Session::open(Some(store), Clock::new(NOW, 0))
}

fn film() -> String {
    row_id(SAMPLE_ACCOUNT, talk::story::FILM)
}

fn of_the_chats(j: &Job) -> bool {
    matches!(j, Job::Talk { .. } | Job::Teams { .. }) || webex::is_webex(j)
}

/// Run `id`, and what it asked answered: nothing of the chats is left for the network.
fn run(s: &mut Session, id: &str, params: Value) -> Value {
    let said = s.run(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"));
    let left = s.take_jobs();
    assert!(!left.iter().any(of_the_chats), "{id}: {left:?}");
    said
}

/// The last message of the open Talk conversation.
fn last(s: &Session) -> quatrelle_model::pim::teams::ChatMessage {
    s.talk_chats.window.back().unwrap().clone()
}

#[test]
fn the_sample_has_its_talk_and_its_teams_at_once() {
    let mut s = sample();
    assert_eq!((&s.talk_chats.status, &s.teams.status), (&Status::UpToDate, &Status::UpToDate));
    assert!(s.talk_available() && s.sample_teams());
    let names: Vec<&str> = s.talk_listed().iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names.first(), Some(&"Short film"), "the favourite first");
    for name in ["Zoe Park", "Sound mix", "Festival poster", "Jun Watanabe", "My notes"] {
        assert!(names.contains(&name), "{name} in {names:?}");
    }
    assert_eq!(s.talk_chats.unread_badge().as_deref(), Some("2"));
    assert_eq!(s.teams.unread_badge(false).as_deref(), Some("1"));
    let chats = s.teams_listed(false);
    assert_eq!(chats.first().map(|r| (r.name.as_str(), r.favorite)), Some(("Festival submission", true)));
    assert!(chats.iter().any(|r| r.kind == ChatKind::Meeting) && chats.iter().any(|r| r.kind == ChatKind::OneOnOne));
    assert!(!s.take_jobs().iter().any(of_the_chats), "the network is asked nothing");
}

#[test]
fn the_film_s_conversation_shows_what_talk_has() {
    let mut s = sample();
    run(&mut s, "talk.open", json!({"chat": film()}));
    let window: Vec<_> = s.talk_chats.window.iter().cloned().collect();
    let shared = |f: &dyn Fn(&Attachment) -> bool| window.iter().flat_map(|m| &m.attachments).any(f);
    assert!(window.iter().any(|m| m.quoted.as_ref().is_some_and(|q| q.image.is_some())), "an answer that quotes a picture");
    assert!(window.iter().any(|m| m.mentions.iter().any(|x| x.user_id.as_deref() == Some("riley"))), "the user is named");
    assert!(window.iter().any(|m| m.reactions.len() == 2 && m.reactions.iter().any(|r| r.mine && r.count == 4)));
    assert!(shared(&|a| matches!(a, Attachment::Shared { preview: Some(_), .. })));
    assert!(shared(&|a| matches!(a, Attachment::Shared { name, .. } if name.ends_with(".csv"))));
    let [thread] = s.talk_chats.threads_of(&film()) else { panic!("one thread") };
    assert_eq!((thread.replies, thread.fresh.any()), (4, false));
    assert!(!window.iter().any(|m| m.body.plain().contains("I have a tune")), "its replies are its own");
    assert_eq!((s.talk_chats.people_count, s.talk_chats.pinned.as_ref().map(|(_, l)| l.len())), (5, Some(0)));
    let room = s.talk_chats.room(&film()).unwrap();
    assert_eq!((room.read_by_others.to_string(), room.scheduled), (window.last().unwrap().id.clone(), 1), "read by everyone, one message waits");
    assert!(s.talk_chats.threads_of(&row_id(SAMPLE_ACCOUNT, "soundmix")).is_empty(), "another's are read as it opens");
    // The thread's poll, asked for as its card is drawn.
    let root = thread.root.clone();
    run(&mut s, "talk.openThread", json!({"chat": film(), "thread": root}));
    run(&mut s, "talk.poll", json!({"chat": film(), "poll": "71"}));
    let voted = s.talk_chats.polls.known.get(&71).unwrap().clone();
    assert_eq!((voted.votes, voted.voters, voted.mine), (Some(vec![1, 0, 4]), Some(5), vec![2]));
}

#[test]
fn what_is_written_in_talk_is_there_and_stays_here() {
    let mut s = sample();
    run(&mut s, "talk.open", json!({"chat": film()}));
    let to = last(&s).id;
    run(&mut s, "talk.send", json!({"text": "See you on @Jun's roof", "mentions": [[11, 15, "jun"]], "replyTo": to}));
    let said = last(&s);
    assert_eq!((said.body.plain().as_str(), said.quoted.as_ref().map(|q| q.id.clone())), ("See you on @Jun Watanabe's roof", Some(to)));
    assert!(s.talk_chats.outgoing.is_empty() && s.talk_chats.unsent == 0, "nothing waits to go");
    assert_eq!(s.talk_chats.row(&film()).unwrap().last_line, "See you on @Jun Watanabe's roof");
    // Changed, reacted to, then deleted.
    run(&mut s, "talk.edit", json!({"chat": film(), "message": said.id, "text": "See you there"}));
    assert!(last(&s).edited.is_some() && last(&s).body.plain() == "See you there");
    for (on, count) in [(true, 1), (false, 0)] {
        assert_eq!(run(&mut s, "talk.react", json!({"chat": film(), "message": said.id, "emoji": "🦊"}))["on"], on);
        assert_eq!(last(&s).reactions.len(), count);
    }
    run(&mut s, "talk.delete", json!({"chat": film(), "message": said.id}));
    assert!(last(&s).deleted.is_some() && s.talk_chats.outgoing.is_empty());
    // In the thread, which is read from then on.
    let root = s.talk_chats.threads_of(&film())[0].root.clone();
    run(&mut s, "talk.openThread", json!({"chat": film(), "thread": root}));
    assert_eq!(s.talk_chats.thread.as_ref().map(|t| (t.window.len(), t.loading)), Some((4, false)));
    run(&mut s, "talk.send", json!({"text": "Lovely light", "thread": root}));
    assert_eq!(s.talk_chats.thread.as_ref().and_then(|t| t.window.back()).map(|m| m.body.plain()).as_deref(), Some("Lovely light"));
    assert_eq!(s.talk_chats.threads_of(&film())[0].replies, 5);
    // A vote, changed.
    run(&mut s, "talk.poll", json!({"chat": film(), "poll": "71"}));
    for (options, votes) in [(json!([1]), vec![1, 1, 3]), (json!([2]), vec![1, 0, 4]), (json!([]), vec![1, 0, 3])] {
        run(&mut s, "talk.vote", json!({"chat": film(), "poll": "71", "options": options}));
        assert_eq!(s.talk_chats.polls.known.get(&71).unwrap().votes, Some(votes));
    }
    run(&mut s, "talk.createPoll", json!({"chat": film(), "question": "Tea?", "options": ["Yes", "Always"]}));
    assert!(matches!(last(&s).attachments.as_slice(), [Attachment::Poll { question, .. }] if question == "Tea?"));
    // Later: it waits, then is said when its time comes.
    let room = row_id(SAMPLE_ACCOUNT, "soundmix");
    run(&mut s, "talk.open", json!({"chat": room}));
    run(&mut s, "talk.schedule", json!({"chat": room, "text": "Good night", "at": NOW + 3_600}));
    assert_eq!(s.talk_chats.room(&room).unwrap().scheduled, 1);
    s.set_clock(NOW + 3_601, 0);
    s.take_jobs();
    assert_eq!((last(&s).body.plain().as_str(), s.talk_chats.room(&room).unwrap().scheduled), ("Good night", 0));
}

#[test]
fn a_conversation_is_begun_and_left_in_the_sample() {
    let mut s = sample();
    s.module = crate::Module::Talk;
    run(&mut s, "talk.people", json!({"account": SAMPLE_ACCOUNT, "query": "ops"}));
    run(&mut s, "talk.startWith", json!({"account": SAMPLE_ACCOUNT, "people": [{"source": "user", "id": "ops"}], "text": "Is the farm up?"}));
    let begun = s.take_talk_started().unwrap();
    assert_eq!(s.talk_chats.row(&begun.chat).map(|r| (r.name.as_str(), r.last_line.as_str())), Some(("Studio Ops", "Is the farm up?")));
    run(&mut s, "talk.leave", json!({"chat": begun.chat}));
    assert!(s.talk_chats.row(&begun.chat).is_none());
}

#[test]
fn what_is_written_in_teams_is_there_and_stays_here() {
    let mut s = sample();
    let chat = teams::story::FESTIVAL;
    run(&mut s, "teams.open", json!({"chat": chat}));
    assert_eq!((s.teams.members().len(), s.teams.pinned.as_ref().map(|(_, l)| l.len())), (4, Some(1)));
    let before = s.teams.window.len();
    run(&mut s, "teams.send", json!({"chat": chat, "text": "The draft is in your mailbox"}));
    let said = s.teams.window.back().unwrap().clone();
    assert_eq!((s.teams.window.len(), said.body.plain().as_str()), (before + 1, "The draft is in your mailbox"));
    assert!(s.teams.outgoing.is_empty() && s.teams.unsent == 0);
    let at = json!({"chat": chat, "message": said.id});
    let with = |more: Value| {
        let mut p = at.clone();
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    run(&mut s, "teams.edit", with(json!({"text": "The draft is with you"})));
    run(&mut s, "teams.react", with(json!({"emoji": "👍"})));
    let now = s.teams.window.back().unwrap();
    assert!(now.edited.is_some() && now.body.plain() == "The draft is with you" && now.reactions.len() == 1);
    run(&mut s, "teams.delete", at.clone());
    assert!(s.teams.window.back().unwrap().deleted.is_some());
    run(&mut s, "teams.undelete", at);
    assert_eq!(s.teams.window.back().unwrap().body.plain(), "The draft is with you");
    // Who is there, a picture, a search, a new chat.
    let sam = cast::SAM.guid;
    run(&mut s, "teams.visible", json!({"users": [sam]}));
    assert_eq!(s.teams.presence.get(sam), Some(&Presence::Busy));
    run(&mut s, "teams.picture", json!({"kind": "photo", "user": sam}));
    assert!(s.teams.take_pictures().iter().any(|(_, bytes)| bytes.starts_with(b"\x89PNG")));
    run(&mut s, "teams.search", json!({"query": "synopsis"}));
    assert_eq!(s.teams.found.as_ref().map(|f| f.hits.len()), Some(2));
    run(&mut s, "teams.people", json!({"query": "ana"}));
    run(&mut s, "teams.create", json!({"people": [cast::ANA.guid], "text": "Hello Ana"}));
    let made = s.take_teams_created().unwrap();
    assert_eq!(s.teams.row(&made).map(|r| (r.name.as_str(), r.last_line.as_str())), Some(("Ana Exemple", "Hello Ana")));
}

/// Ana is of another organisation than the studio: said so wherever she is, with her address, and written to as
/// anyone. An address nobody there has, a page of Teams' and a meeting want a server: said, and nothing goes out.
#[test]
fn someone_outside_is_in_teams_and_what_wants_a_server_says_so() {
    let mut s = sample();
    let no_server = |r: crate::CmdResult| matches!(r, Err(crate::CmdError::Disabled(why)) if why == SAMPLE_NO_SERVER);
    let found = |s: &mut Session, query: &str| {
        run(s, "teams.people", json!({"query": query}));
        s.teams.people.clone().unwrap().people
    };
    let ana = found(&mut s, "ana").pop().unwrap();
    assert!(ana.outside() && ana.address == cast::ANA.email && !found(&mut s, "sam")[0].outside());
    run(&mut s, "teams.create", json!({"people": [ana.id], "text": "Hello Ana"}));
    let made = s.take_teams_created().unwrap();
    let row = s.teams.row(&made).unwrap();
    assert!(row.external && !row.stranger && row.people.len() == 1 && row.people[0].outside && row.people[0].known_by == ana.address);
    assert_eq!(s.teams_outsiders().people.iter().map(|o| o.address.as_str()).collect::<Vec<_>>(), [cast::ANA.email]);
    assert!(s.teams_callable().is_none() && s.run("teams.call", &json!({})).is_err());

    let nina = found(&mut s, "nina@closed.example");
    assert!(nina.len() == 1 && nina[0].id.is_empty() && found(&mut s, "nobody@studio.example").is_empty(), "{nina:?}");
    found(&mut s, "nina@closed.example");
    assert!(no_server(s.run("teams.create", &json!({"people": [nina[0].address], "text": "Hello"}))) && s.teams.creating.is_none());
    assert!(no_server(s.run("teams.newInTeams", &json!({"people": [nina[0].address]}))));
    let add = json!({"add": {"summary": "x", "start": "2026-12-24T10:00", "account": SAMPLE_ACCOUNT, "calendar": quatrelle_model::pim::LOCAL}});
    assert!(no_server(s.run("event.teamsMeeting", &add)) && no_server(s.run("event.teamsMeeting", &json!({"access": {"meeting": "m1"}}))));
    assert!(s.open_urls.is_empty() && s.take_teams_page().is_none() && !s.take_jobs().iter().any(|j| matches!(j, Job::Teams { .. })));
}

/// Each window, column and menu of Talk that waits for its server is answered, whatever is asked.
#[test]
fn everything_that_waits_for_talk_is_answered() {
    let mut s = sample();
    let (chat, message) = (film(), {
        run(&mut s, "talk.open", json!({"chat": film()}));
        last(&s).id
    });
    run(&mut s, "talk.shared", json!({"chat": chat}));
    assert!(
        s.talk_chats.shared.waiting.is_none()
            && s.talk_chats.shared.told
            && s.talk_chats.shared.of(quatrelle_model::pim::talk::SharedKind::Voice).is_some()
    );
    run(&mut s, "talk.members", json!({"chat": chat}));
    let people = s.talk_chats.groups.members.clone().unwrap();
    assert!(!people.waiting && people.people.len() == 5);
    let jun = people.people.iter().find(|p| p.id == "jun").unwrap().attendee;
    run(&mut s, "talk.setModerator", json!({"chat": chat, "person": jun, "on": true}));
    run(&mut s, "talk.people", json!({"account": SAMPLE_ACCOUNT, "query": "ops", "chat": chat}));
    run(&mut s, "talk.addPeople", json!({"chat": chat, "people": [{"source": "user", "id": "ops"}]}));
    run(&mut s, "talk.removePerson", json!({"chat": chat, "person": jun}));
    let people = s.talk_chats.groups.members.clone().unwrap();
    assert!(!people.adding && people.changing.is_empty() && people.refused.is_none() && people.people.len() == 5);
    run(&mut s, "talk.scheduled", json!({"chat": chat}));
    run(&mut s, "talk.followedThreads", json!({"show": true}));
    assert!(s.talk_chats.followed.waiting.is_empty() && s.talk_chats.followed.list.len() == 2);
    let root = s.talk_chats.threads_of(&chat)[0].root.clone();
    run(&mut s, "talk.renameThread", json!({"chat": chat, "thread": root, "title": "The end"}));
    run(&mut s, "talk.notifyThread", json!({"chat": chat, "thread": root, "level": "never"}));
    assert_eq!(s.talk_chats.threads_of(&chat)[0].title.as_deref(), Some("The end"));
    run(&mut s, "talk.search", json!({"query": "fox"}));
    let found = s.talk_chats.search.as_ref().unwrap();
    assert!(found.groups.iter().all(|g| !g.hits.is_empty() && g.error.is_none()), "{found:?}");
    run(&mut s, "talk.reactors", json!({"chat": chat, "message": message}));
    run(&mut s, "talk.mentionsFor", json!({"search": "zo"}));
    run(&mut s, "talk.predefinedStatuses", json!({}));
    assert!(s.talk_chats.predefined.as_ref().is_some_and(|(_, _, list)| list.len() == 5));
    // What changes the conversation is settled at once.
    for (id, params) in [
        ("talk.setFavorite", json!({"chat": chat, "on": false})),
        ("talk.setRead", json!({"chat": chat, "read": false})),
        ("talk.setNotify", json!({"chat": chat, "level": "mentions"})),
        ("talk.pin", json!({"chat": chat, "message": message, "on": true})),
        ("talk.remind", json!({"chat": chat, "message": message, "at": NOW + 7_200})),
        ("talk.rename", json!({"chat": chat, "name": "The film"})),
        ("talk.configure", json!({"chat": chat, "readOnly": true})),
        ("talk.configure", json!({"chat": chat, "readOnly": false})),
        ("talk.setArchived", json!({"chat": chat, "on": true})),
        ("talk.clearHistory", json!({"chat": chat})),
    ] {
        run(&mut s, id, params);
        assert!(s.talk_chats.settling.is_empty(), "{id}");
    }
    let room = s.talk_chats.room(&chat).unwrap();
    assert!(!room.favorite && room.archived && !room.read_only && room.name == "The film" && s.talk_chats.window.is_empty());
    assert!(s.notices.iter().all(|n| !n.error), "{:?}", s.notices);
}

/// Every command, whatever its params, with the chats there too; what is asked is always answered.
#[test]
fn every_command_survives_junk_params_in_the_chats() {
    let mut s = sample();
    let ours = |id: &&str| ["talk.", "teams.", "webex."].iter().any(|of| id.starts_with(of));
    let ids: Vec<&str> = s.registry().all().iter().map(|c| c.id).filter(ours).collect();
    let film = film();
    let junk = [
        json!(null),
        json!({"chat": film, "message": "x", "text": 5, "options": [9e300, -1], "poll": "71", "thread": -4, "at": -1}),
        json!({"chat": film, "message": "20110", "text": "\u{0}", "emoji": "", "account": "sample", "name": "", "on": 3}),
        json!({"chat": teams::story::FESTIVAL, "message": "1", "text": "@", "users": [1, null], "people": ["x"], "query": "\"("}),
        json!({"account": "nobody", "id": 9, "ask": -2, "file": "../../x", "kind": "hosted", "attachment": "", "picture": {}}),
        json!({"chat": webex::story::BAKERY, "message": "sample-1", "text": "*<@all>*", "address": "x@y.example", "mentions": [[0, 9, "all"]], "level": "all"}),
        json!({"chat": webex::story::BAKERY, "read": false, "on": true, "until": NOW + 60, "local": "webex-0-0", "summary": "x", "start": "2026-12-24T10:00"}),
    ];
    for id in ids {
        for open in [json!({"chat": null}), json!({"chat": film})] {
            let _ = s.run("talk.open", &open);
            let _ = s.run("webex.open", &json!({"chat": webex::story::BAKERY}));
            for p in &junk {
                let said = s.run(id, p);
                assert!(!matches!(&said, Err(crate::CmdError::Failed(why)) if why.contains("failed unexpectedly")), "{id} {p}: it panicked");
                let left = s.take_jobs();
                assert!(!left.iter().any(|j| matches!(j, Job::Talk { .. }) || (s.sample_webex() && webex::is_webex(j))), "{id} {p}: {left:?}");
            }
        }
        if s.talk_chats.room(&film).is_none() || !s.sample_teams() || !s.sample_webex() || !s.prefs.webex_chat.on {
            s = sample();
        }
    }
}

/// What only a server could do isn't offered, and never opens anything.
#[test]
fn nothing_offers_to_call_or_to_open_a_page() {
    let mut s = sample();
    let never = [ChatActionId::JoinCall, ChatActionId::CopyLink, ChatActionId::MailLink, ChatActionId::Call, ChatActionId::OpenInTeams];
    let rooms: Vec<String> = s.talk_chats.rows.iter().map(|r| r.id.clone()).collect();
    for room in rooms {
        run(&mut s, "talk.open", json!({"chat": room}));
        let offered: Vec<_> = s.chat_actions(ChatService::Talk, Some(&room)).into_iter().filter(|a| a.possible).map(|a| a.id).collect();
        assert!(!never.iter().any(|n| offered.contains(n)), "{room}: {offered:?}");
        assert!(s.run("talk.joinCall", &json!({})).is_err() && s.run("talk.link", &json!({})).is_err());
    }
    let chats: Vec<String> = s.teams.rows.iter().map(|r| r.id.clone()).collect();
    for chat in chats {
        run(&mut s, "teams.open", json!({"chat": chat}));
        let offered: Vec<_> = s.chat_actions(ChatService::Teams, Some(&chat)).into_iter().filter(|a| a.possible).map(|a| a.id).collect();
        assert!(!never.iter().any(|n| offered.contains(n)), "{chat}: {offered:?}");
        assert!(s.run("teams.call", &json!({"video": false})).is_err() && s.run("teams.openInTeams", &json!({})).is_err());
    }
    assert!(s.open_urls.is_empty() && s.take_teams_page().is_none());
    // A room for a customer has a link to give: it says that there is no server.
    s.run("talk.newWithMail", &json!({"name": "Print Shop"})).unwrap();
    s.take_jobs();
    assert_eq!(s.take_talk_error().as_deref(), Some(SAMPLE_NO_SERVER));
}

/// The files shared open from the folder of files handed to other apps, as a real one does.
#[test]
fn a_shared_file_is_handed_over_and_a_sound_is_heard() {
    let mut s = sample();
    run(&mut s, "talk.open", json!({"chat": film()}));
    let (message, id) = s
        .talk_chats
        .window
        .iter()
        .find_map(|m| {
            m.attachments.iter().find_map(|a| {
                matches!(a, Attachment::Shared { name, .. } if name.ends_with(".csv")).then(|| {
                    (
                        m.id.clone(),
                        match a {
                            Attachment::Shared { id, .. } => id.clone(),
                            _ => String::new(),
                        },
                    )
                })
            })
        })
        .unwrap();
    run(&mut s, "talk.download", json!({"message": message, "attachment": id}));
    let saved = s.take_talk_saved().unwrap();
    assert_eq!(std::fs::read_to_string(&saved.path).unwrap(), art::SHOTS);
    let _ = std::fs::remove_file(&saved.path);
    let root = s.talk_chats.threads_of(&film())[0].root.clone();
    run(&mut s, "talk.openThread", json!({"chat": film(), "thread": root}));
    let voice = s
        .talk_chats
        .thread
        .as_ref()
        .unwrap()
        .window
        .iter()
        .find(|m| m.attachments.iter().any(|a| matches!(a, Attachment::Shared { voice: true, .. })))
        .unwrap();
    let Some(Attachment::Shared { id, size, .. }) = voice.attachments.first() else { panic!("a sound") };
    assert_eq!(*size, Some(art::tune_wav().len() as u64), "the size it says");
    let asked = json!({"chat": film(), "message": voice.id, "attachment": id});
    run(&mut s, "talk.listen", asked);
    assert!(art::tune_wav().starts_with(b"RIFF"));
    assert!(art::rooftop_png().starts_with(b"\x89PNG") && art::poster_png().starts_with(b"\x89PNG"));
}

/// An account of one's own never has anything of the sample's chats.
#[test]
fn an_account_of_ones_own_sees_nothing_of_it() {
    let mut s = own_account();
    let before = (s.prefs.teams.clone(), s.take_jobs(), (s.prefs.webex_chat.clone(), s.prefs.webex_client_id.clone()));
    assert!(before.1.iter().any(|j| matches!(j, Job::Start { .. })), "its own work goes to the network");
    give_chats(&mut s);
    assert!(s.sample_chats.is_none() && s.take_jobs().is_empty());
    assert_eq!((&s.prefs.teams, (s.prefs.webex_chat.clone(), s.prefs.webex_client_id.clone())), (&before.0, before.2));
    assert!(!s.sample_webex() && !s.prefs.webex_signed_in && s.webex_chats.rows.is_empty());
    assert!(!s.talk_available() && !s.sample_teams() && s.talk_chats.rows.is_empty() && s.teams.rows.is_empty());
    assert!(s.nextcloud_of("a1").is_none());
}

/// Beside the sample, another account's own Talk and a real Teams go to the network, untouched.
#[test]
fn what_is_for_another_account_goes_on_to_the_network() {
    let mut s = sample();
    let theirs = |account: &str, base: &str| Job::Talk {
        job: TalkJob::Start { account: account.into(), base: base.into(), user: "ana".into(), threads: false },
    };
    let open = |account: &str| Job::Talk { job: TalkJob::Open { account: account.into(), room: Some("k9z".into()), focused: true } };
    let mail = Job::SyncAll { account: SAMPLE_ACCOUNT.into() };
    let jobs = vec![theirs("a1", SERVER), open("a1"), mail.clone()];
    jobs.iter().for_each(|j| s.push_job(j.clone()));
    assert_eq!(s.take_jobs(), jobs);
    // The sample's account given a Nextcloud of its own: its worker's from then on.
    let own = vec![theirs(SAMPLE_ACCOUNT, "https://cloud.example.org"), open(SAMPLE_ACCOUNT)];
    own.iter().for_each(|j| s.push_job(j.clone()));
    assert_eq!(s.take_jobs(), own);
    // Signed out of the sample's Teams, a sign-in is Microsoft's.
    s.run("teams.signOut", &json!({})).unwrap();
    assert!(s.take_jobs().is_empty() && !s.sample_teams() && s.teams.rows.is_empty());
    let sign_in =
        Job::Teams { job: quatrelle_model::pim::teams::Job::SignIn { client_id: "c".into(), tenant: "t".into(), meetings: false, leave: false } };
    s.push_job(sign_in.clone());
    assert_eq!(s.take_jobs(), [sign_in]);
}

/// Nothing of them is kept: not in the settings, nor among the accounts.
#[test]
fn nothing_of_it_is_saved() {
    let store = Store::memory();
    let mut s = sample_on(&store);
    run(&mut s, "talk.open", json!({"chat": film()}));
    run(&mut s, "talk.send", json!({"text": "Only here"}));
    let kept = serde_json::to_string(&s.settings_to_save().to_saved()).unwrap();
    assert!(!kept.contains(cast::RILEY.guid) && !kept.contains(cast::TENANT), "{kept}");
    assert_eq!(s.settings_to_save().teams, TeamsSettings { ..crate::Prefs::default().teams });
    s.run("account.setSignature", &json!({"account": SAMPLE_ACCOUNT, "signature": "Riley"})).unwrap();
    assert!(store.load_accounts().unwrap().iter().all(|a| a.nextcloud.is_none() && a.nextcloud_user.is_none()));
    // The settings read after it (as the window does) leave it in place; a real sign-in found there wins.
    s.prefs = s.settings_to_save();
    s.teams_start();
    s.talk_start();
    s.take_jobs();
    assert!(s.sample_teams() && s.teams.status == Status::UpToDate && s.talk_available());
    s.prefs.teams = TeamsSettings { on: true, signed_in: true, object_id: "someone".into(), ..TeamsSettings::default() };
    assert!(!s.teams.rows.is_empty());
    s.teams_start();
    assert!(!s.sample_teams());
    assert!(s.teams.rows.is_empty() && s.teams.open.is_none(), "the studio's chats aren't among the real ones");
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::Teams { job: quatrelle_model::pim::teams::Job::Start { .. } })), "Microsoft's");
}

/// The sample's account removed, its chats go with it.
#[test]
fn the_chats_go_with_the_sample_s_account() {
    let mut s = sample();
    s.module = crate::Module::Webex;
    s.run("webex.open", &json!({"chat": webex::story::BAKERY})).unwrap();
    s.run("account.remove", &json!({"account": SAMPLE_ACCOUNT})).unwrap();
    assert!(!s.take_jobs().iter().any(webex::is_webex));
    assert!(s.sample_chats.is_none() && !s.talk_available() && !s.prefs.teams.signed_in);
    assert!(s.talk_chats.rows.is_empty() && s.teams.rows.is_empty() && s.webex_chats.rows.is_empty());
    assert!(!s.prefs.webex_signed_in && s.prefs.webex_client_id.is_empty() && s.webex_unavailable().is_some());
    assert_eq!(s.module, crate::Module::Mail);
}
