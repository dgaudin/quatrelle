// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of what is announced, and of the settings kept on this computer that decide it.

use quatrelle_model::pim::teams::{MAX_ID, SetReminder};

use super::*;

/// A new message in `chat`, a group.
pub(super) fn news(chat: &str, message: &str) -> News {
    News {
        chat: chat.into(),
        message: message.into(),
        sender: "Karim Exemple".into(),
        external: true,
        app: false,
        mentions_me: false,
        chat_name: Some("Roof".into()),
        direct: false,
        hidden: false,
        text: "Here is the plan".into(),
        at: AT,
        ..Default::default()
    }
}

/// `news` come one after the other, and what is announced of them within the minute.
fn told(s: &mut Session, news: Vec<News>) -> Vec<String> {
    says(s, Said::News { news });
    let mut told: Vec<String> = s.take_webex_announcements().into_iter().map(|a| a.message).collect();
    for _ in 0..6 {
        s.clock.now += 10;
        told.extend(s.take_webex_announcements().into_iter().map(|a| a.message));
    }
    told
}

fn kept(chat: &str, level: NotifyLevel, muted_until: i64) -> Said {
    Said::Kept { chats: vec![LocalChat { chat: chat.into(), level, muted_until, ..LocalChat::default() }] }
}

/// Announced once, with who and where, on one line; nothing of the space looked at, which is out of
/// sight as soon as the window is in the background.
#[test]
fn a_message_is_announced_once_unless_looked_at() {
    let mut s = listed("webex-news-once");
    s.webex_show(Some(ROOF.into()));
    s.webex_focus(true);
    assert_eq!(told(&mut s, vec![news(ROOF, "TQ1")]), [""; 0]);
    s.webex_focus(false);
    says(&mut s, Said::News { news: vec![News { sender: "Karim\nExemple".into(), ..news(ROOF, "TQ2") }] });
    let a = s.take_webex_announcements();
    assert_eq!((a.len(), a[0].sender.as_str(), a[0].chat_name.as_deref(), a[0].external), (1, "Karim Exemple", Some("Roof"), true));
    assert_eq!((a[0].chat.as_str(), a[0].text.as_str(), a[0].count), (ROOF, "Here is the plan", 1));
    assert_eq!(told(&mut s, vec![news(ROOF, "TQ2")]), [""; 0], "said again");
    // One waiting its turn as the window comes back isn't told: it was seen.
    says(&mut s, Said::News { news: vec![news(ROOF, "TQ3"), news(ROOF, "TQ4")] });
    assert_eq!(s.take_webex_announcements().len(), 1);
    assert!(s.webex_next_announcement().is_some());
    s.webex_focus(true);
    assert_eq!((s.webex_next_announcement(), told(&mut s, vec![])), (None, vec![]));
    // Behind another module, its open space is as any other.
    s.module = Module::Mail;
    s.webex_focus(true);
    assert_eq!(told(&mut s, vec![news(ROOF, "TQ5")]), ["TQ5"]);
    done(s);
}

/// Hostile: ids no space or message has, a space hidden: nothing.
#[test]
fn news_that_cant_be_placed_is_let_go() {
    let mut s = listed("webex-news-bounds");
    let long = "m".repeat(MAX_ID);
    let wrong = vec![news("", "TQ1"), news("a/b", "TQ1"), news(ROOF, ""), news(ROOF, &long), News { hidden: true, ..news(ROOF, "TQ1") }];
    assert_eq!(told(&mut s, wrong), [""; 0]);
    done(s);
}

/// "Mentions only" keeps a plain message quiet and tells one that names the user, or everyone; "Nothing"
/// and a mute keep all of it; "All messages" beats the card's own rule.
#[test]
fn a_spaces_level_decides() {
    let mut s = listed("webex-news-level");
    let everyone = |id: &str| News { mentions_me: true, text: "@all lunch".into(), ..news(ROOF, id) };
    says(&mut s, kept(ROOF, NotifyLevel::Mentions, 0));
    assert_eq!(told(&mut s, vec![news(ROOF, "TQ1"), everyone("TQ2")]), ["TQ2"]);
    says(&mut s, kept(ROOF, NotifyLevel::Never, 0));
    assert_eq!(told(&mut s, vec![everyone("TQ3")]), [""; 0]);
    let until = s.clock.now + 3_600;
    says(&mut s, kept(ROOF, NotifyLevel::All, until));
    assert_eq!(told(&mut s, vec![everyone("TQ4")]), [""; 0], "muted");
    s.clock.now = until;
    assert_eq!(told(&mut s, vec![news(ROOF, "TQ5")]), ["TQ5"], "the mute is over");
    // The card: one-to-one conversations and mentions alone; then nothing at all.
    s.run("notify.source", &json!({"source": "webex", "of": "direct"})).unwrap();
    let direct = News { direct: true, chat_name: None, ..news(GARDEN, "TQ7") };
    assert_eq!(told(&mut s, vec![news(GARDEN, "TQ6")]), [""; 0]);
    assert_eq!(told(&mut s, vec![direct]), ["TQ7"]);
    assert_eq!(told(&mut s, vec![news(ROOF, "TQ8")]), ["TQ8"], "its own level: all");
    s.run("notify.source", &json!({"source": "webex", "show": false})).unwrap();
    assert_eq!(told(&mut s, vec![news(ROOF, "TQ9")]), [""; 0]);
    done(s);
}

/// Do not disturb: nothing, then or afterwards.
#[test]
fn do_not_disturb_keeps_it_quiet() {
    let mut s = listed("webex-news-quiet");
    says(&mut s, Said::News { news: vec![news(ROOF, "TQ1"), news(ROOF, "TQ2")] });
    let clock = s.clock;
    s.prefs.notifying.quiet.begin(crate::SilenceFor::Hour, &clock);
    assert!(s.silence().is_some());
    assert_eq!(s.take_webex_announcements().len(), 0, "what was held is let go");
    says(&mut s, Said::News { news: vec![news(ROOF, "TQ3")] });
    s.prefs.notifying.quiet.end(&clock);
    assert_eq!(told(&mut s, vec![news(ROOF, "TQ1"), news(ROOF, "TQ3")]), [""; 0], "each was taken in");
    assert_eq!(told(&mut s, vec![news(ROOF, "TQ4")]), ["TQ4"]);
    done(s);
}

/// A setting shows at once, whatever the worker says of a change before it; its word stands in the end.
#[test]
fn a_setting_shows_at_once() {
    let mut s = listed("webex-keep");
    let keep = |setting| Asked::Keep { chat: GARDEN.into(), setting };
    let garden = |favorite| Said::Kept { chats: vec![LocalChat { chat: GARDEN.into(), favorite, ..LocalChat::default() }] };
    s.run("webex.setFavorite", &json!({"chat": GARDEN, "on": true})).unwrap();
    s.run("webex.setNotify", &json!({"chat": GARDEN, "level": "never"})).unwrap();
    assert_eq!(asked(&mut s), [keep(ChatSetting::Favorite(true)), keep(ChatSetting::Notify(NotifyLevel::Never))]);
    let flags = |s: &Session| s.webex_chats.row(GARDEN).map(|r| (r.favorite, r.muted)).unwrap();
    assert_eq!((ids(&s)[0], flags(&s)), (GARDEN, (true, true)), "first, and quiet");
    says(&mut s, garden(true));
    assert_eq!(flags(&s), (true, true), "the second is on its way still");
    // A row said meanwhile, as the worker had it before.
    says(&mut s, Said::Chats { rows: vec![at(GARDEN, "Garden", 1, 0)], whole: false });
    assert_eq!(flags(&s), (true, true));
    says(&mut s, garden(true));
    assert_eq!(flags(&s), (true, false), "it wasn't kept: the worker's word stands");
    says(&mut s, garden(false));
    assert_eq!((ids(&s)[0], flags(&s)), (ROOF, (false, false)));
    assert!(s.webex_keep(GARDEN, ChatSetting::Archived(true)).is_err() && s.webex_keep("Uk9PTTM", ChatSetting::Favorite(true)).is_err());
    asked(&mut s);
    // A mute ends by itself.
    let until = s.clock.now + 60;
    s.run("webex.mute", &json!({"chat": GARDEN, "until": until})).unwrap();
    assert!(flags(&s).1);
    s.clock.now = until;
    s.webex_focus(true);
    assert!(!flags(&s).1);
    done(s);
}

/// Hostile: the settings read back of a file: ids no space has, too many, what Webex has none of.
#[test]
fn settings_read_back_are_bounded() {
    let mut s = listed("webex-keep-bounds");
    let chat = |id: String| LocalChat { chat: id, favorite: true, archived: true, muted_until: -5, ..LocalChat::default() };
    let mut chats = vec![
        chat("a/b".into()),
        chat(ROOF.into()),
        LocalChat { chat: GARDEN.into(), archived: true, reminders: vec![SetReminder::default()], ..LocalChat::default() },
    ];
    chats.extend((0..5_000).map(|n| chat(format!("Uk{n}"))));
    says(&mut s, Said::Kept { chats });
    let c = &s.webex_chats;
    assert_eq!((c.keeping.local.len(), c.local("a/b"), c.local(GARDEN)), (MAX_SPACES, None, None));
    assert_eq!(c.local(ROOF).map(|l| (l.favorite, l.archived, l.muted_until)), Some((true, false, 0)));
    assert_eq!(ids(&s), [ROOF, GARDEN], "none hidden");
    done(s);
}
