// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: an open space of Webex's. Its head (who is outside, how many are in it), a message answered
//! with its quote, what a message offers (no reaction), what stands in the box's place where the user
//! can't write, what may be in Webex though its answer was lost, a card, the files. With
//! `QUATRELLE_FRAME_PNG` set to a folder, spaces of both kinds are painted there, light, dark and in
//! Arabic.

use quatrelle_engine::ChatService;
use quatrelle_engine::model::pim::teams::{Attachment, Mention, OutKind, OutState, Outgoing, Quote, Reaction, Run, ThreadMark, Unsent};

use super::*;
use crate::conversations::TeamsAct;

/// Karim's message, and the user's own.
fn two() -> Vec<ChatMessage> {
    vec![from("TTE", KARIM, "Karim Exemple", 1, "Here is the plan"), from("TTI", &me().id, "Ana Exemple", 2, "Thirty-five percent")]
}

/// `m`, an answer to `root`, quoting it as `quote` has it.
fn answering(m: ChatMessage, root: &str, quote: Quote) -> ChatMessage {
    ChatMessage { quoted: Some(quote), thread: Some(ThreadMark { root: root.into(), ..Default::default() }), ..m }
}

fn quote(id: &str, who: &str, name: &str, line: &str) -> Quote {
    Quote { id: id.into(), sender: from("", who, name, 0, "").sender, line: line.into(), ..Default::default() }
}

fn file(id: &str, name: &str, link: Option<&str>) -> Attachment {
    Attachment::Shared {
        id: id.into(),
        name: name.into(),
        path: None,
        link: link.map(str::to_string),
        size: (!name.is_empty()).then_some(2_100_000),
        mime: None,
        preview: None,
        audio: false,
        voice: false,
        no_save: false,
    }
}

fn going(local: &str, words_of: &str, state: OutState) -> Outgoing {
    Outgoing {
        seq: 7,
        local: local.into(),
        chat: ROOF.into(),
        body: para(vec![words(words_of)]),
        mentions: Vec::new(),
        what: OutKind::Send,
        state,
        parts: Vec::new(),
        thread: None,
        title: None,
        ..Default::default()
    }
}

/// The bar over the message that says `text`: the pointer goes on it.
fn bar_over(ctx: &egui::Context, a: &mut MailApp, text: &str) -> Drawn {
    let at = pane(ctx, a, vec![]).text(text).center();
    pane(ctx, a, vec![Event::PointerMoved(at)]);
    pane(ctx, a, vec![])
}

/// A click on a button of that bar.
fn bar_button(ctx: &egui::Context, a: &mut MailApp, text: &str, button: &str) -> Vec<Action> {
    let at = bar_over(ctx, a, text).control(button).unwrap_or_else(|| panic!("no {button} on {text:?}")).center();
    click(ctx, a, at)
}

/// A group says how many are in it and who, "External" whole before each who is; a conversation of two
/// doesn't count, and a space Webex can't name says so, in the list too.
#[test]
fn the_head_says_who_is_in_it() {
    let (mut a, dir, ctx) = roof("webex-head", two());
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(seen.text("External").right() <= seen.text("Roof").left(), "{:?}", seen.texts);
    let at = seen.text("Members: 3").center();
    click(&ctx, &mut a, at);
    let seen = pane(&ctx, &mut a, vec![]);
    let line_of = |name: &str| seen.texts.iter().filter(|(t, r)| t == name && r.right() > at.x - 200.0 && r.top() > at.y).map(|(_, r)| *r).next();
    let karim = line_of("Karim Exemple").expect("in the list");
    let marks: Vec<_> = seen.texts.iter().filter(|(t, r)| t == "External" && (r.center().y - karim.center().y).abs() < 6.0).collect();
    assert!(marks.iter().any(|(_, r)| r.right() <= karim.left()), "{:?}", seen.texts);
    let bruno = line_of("Bruno Lemaire").expect("in the list");
    assert!(!seen.texts.iter().any(|(t, r)| t == "External" && (r.center().y - bruno.center().y).abs() < 6.0), "of the organisation");
    let _ = std::fs::remove_dir_all(dir);

    let (mut a, dir, ctx) = with_karim("webex-head-two", two());
    assert!(!pane(&ctx, &mut a, vec![]).texts.iter().any(|(t, _)| t.starts_with("Members")));
    a.session.webex_chats.rows[0].name.clear();
    let named = texts(&ctx, &mut a);
    assert_eq!(named.iter().filter(|(t, _)| t == "Title unavailable").count(), 2, "in the list and over the messages: {named:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// While nobody checked who the other person of two is, the head and the list say so before the name they
/// chose; a group says nothing there, but where more are in it than were read, its members do.
#[test]
fn what_nobody_checked_is_said() {
    let (mut a, dir, ctx) = with_karim("webex-head-unchecked", two());
    a.session.webex_chats.members = Default::default();
    (a.session.webex_chats.rows[0].external, a.session.webex_chats.rows[0].unchecked) = (false, true);
    let all = texts(&ctx, &mut a);
    let at = |text: &str| all.iter().filter(|(t, _)| t == text).map(|(_, r)| *r).collect::<Vec<_>>();
    let (marks, names) = (at("Not checked"), at("Karim Exemple"));
    assert_eq!((marks.len(), at("External").len()), (2, 0), "in the list and over the messages: {all:?}");
    for mark in marks {
        assert!(names.iter().any(|n| (n.center().y - mark.center().y).abs() < 6.0 && mark.right() <= n.left()), "{all:?}");
    }
    let _ = std::fs::remove_dir_all(dir);

    let says = "Only 3 members are known: others may be outside your organisation";
    for (unchecked, count) in [(true, "Members: 3+"), (false, "Members: 3")] {
        let (mut a, dir, ctx) = roof("webex-head-more", two());
        (a.session.webex_chats.rows[0].external, a.session.webex_chats.rows[0].unchecked) = (false, unchecked);
        let seen = pane(&ctx, &mut a, vec![]);
        let at = seen.text(count).center();
        let beside = |text: &str| seen.texts.iter().any(|(t, r)| t == text && (r.center().y - at.y).abs() < 20.0);
        assert!(!beside("Not checked") && !beside("External"), "{:?}", seen.texts);
        click(&ctx, &mut a, at);
        assert_eq!(pane(&ctx, &mut a, vec![]).has(says), unchecked);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// ⋯ is the space's own menu: with one other person whose address is known, it opens the conversation, or
/// calls them, in the Webex application; in a group it can't.
#[test]
fn a_conversation_of_two_can_be_called_in_the_application() {
    for (two_of_them, there) in [(true, true), (false, false)] {
        let (mut a, dir, ctx) = if two_of_them { with_karim("webex-call", two()) } else { roof("webex-call-group", two()) };
        let more = pane(&ctx, &mut a, vec![]).control("More actions").expect("the head's ⋯").center();
        click(&ctx, &mut a, more);
        let seen = pane(&ctx, &mut a, vec![]);
        assert!(seen.has("Mark as unread"), "{:?}", seen.texts);
        assert_eq!((seen.has("Open in Webex"), seen.has("Call in Webex")), (there, there), "{:?}", seen.texts);
        if there {
            let acts = click(&ctx, &mut a, seen.text("Call in Webex").center());
            let picked = acts.into_iter().find_map(|x| if let Action::ChatPick(p) = x { Some(p) } else { None }).expect("picked");
            let asked = crate::conversations::picked(&mut a.ui.conversations, &mut a.session, picked);
            assert!(matches!(asked, Some(Action::Run("webex.call", p)) if p == json!({"chat": ROOF})));
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Hostile: a name of another organisation, as long as it likes and turned around, neither pushes
/// "External" away, nor ⋯ out of the pane, nor turns anything.
#[test]
fn no_name_pushes_a_mark_away() {
    let long = format!("Bruno Lemaire\u{202E}\n{}", "x".repeat(400));
    let (mut a, dir, ctx) = roof("webex-long-names", vec![from("TTE", KARIM, &long, 1, "Here is the plan")]);
    a.session.webex_chats.rows[0].name = long.clone();
    a.session.webex_chats.members = [member(&me().id, "Ana Exemple", Some(&me().org)), member(KARIM, &long, None)].into_iter().collect();
    let quoting = answering(from("TTM", KARIM, &long, 3, "And another"), "TTE", quote("TTE", KARIM, &long, &long));
    a.session.webex_chats.window.push_back(quoting);
    for _ in 0..3 {
        pane(&ctx, &mut a, vec![]);
    }
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(!seen.texts.iter().any(|(t, _)| t.contains('\u{202E}') || t.contains('\n')), "{:?}", seen.texts);
    assert!(seen.texts.iter().all(|(_, r)| r.right() <= size().x), "{:?}", seen.texts);
    let marks = seen.texts.iter().filter(|(t, _)| t == "External").count();
    assert_eq!(marks, 4, "over the messages, on the sender, on the quote and on their next message: {:?}", seen.texts);
    assert!(seen.control("More actions").is_some_and(|r| r.right() <= size().x));
    let _ = std::fs::remove_dir_all(dir);
}

/// "Reply" quotes the message over the box, named as its member is, and Enter sends the words with
/// `replyTo`. An answer to an answer goes to the first of its thread, while the window holds it.
#[test]
fn an_answer_goes_to_the_first_message_of_its_thread() {
    let mut messages = two();
    // Before the members were read, its author was known by their address.
    messages[0].sender = from("", KARIM, "karim@fabrikam.example", 0, "").sender;
    messages.push(answering(from("TTM", BRUNO, "Bruno Lemaire", 3, "What slope?"), "TTE", quote("TTE", KARIM, "Karim Exemple", "Here is the plan")));
    messages.push(answering(from("TTQ", BRUNO, "Bruno Lemaire", 4, "And the gutters?"), "GONE", quote("GONE", "", "", "")));
    let (mut a, dir, ctx) = roof("webex-reply", messages);
    let mut answered = |to: &str| {
        bar_button(&ctx, &mut a, to, "Reply");
        let seen = pane(&ctx, &mut a, vec![]);
        focus(&ctx, &mut a);
        let sent = asked(&typed(&ctx, &mut a, vec![super::text("Yes"), enter()]), "webex.send");
        assert_eq!(sent.len(), 1, "{to}");
        (seen, sent[0].clone())
    };
    let (seen, sent) = answered("Thirty-five percent");
    assert!(seen.has("Replying to Ana Exemple"));
    assert_eq!(sent, json!({"chat": ROOF, "text": "Yes", "bold": [], "italic": [], "replyTo": "TTI"}));
    // (Its bar is over the message, not over the quote of it.)
    let (seen, sent) = answered("What slope?");
    assert!(seen.has("Replying to Bruno Lemaire"), "the message answered is the one quoted: {:?}", seen.texts);
    assert_eq!(sent["replyTo"], "TTE");
    // The first isn't in the window: the engine finds it from the answer.
    assert_eq!(answered("And the gutters?").1["replyTo"], "TTQ");
    // The quote goes with the message.
    focus(&ctx, &mut a);
    let sent = asked(&typed(&ctx, &mut a, vec![super::text("More"), enter()]), "webex.send");
    assert!(sent[0].get("replyTo").is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// A quote names who wrote it, "External" before the name for someone outside, and says what it quotes;
/// with nothing left of the message, that it was an older one, on one line.
#[test]
fn a_quote_says_who_and_what_or_that_it_is_older() {
    let quoting = |id: &str, secs, text: &str, q| answering(from(id, BRUNO, "Bruno Lemaire", secs, text), "TTE", q);
    let deleted = Quote { deleted: true, ..quote("TTE", BRUNO, "Bruno Lemaire", "never shown") };
    let messages = vec![
        quoting("TTM", 3, "What slope?", quote("TTE", KARIM, "Karim Exemple", "Here is the plan")),
        quoting("TTQ", 4, "And the gutters?", quote("OLD", "", "", "")),
        quoting("TTU", 5, "All right", deleted),
        quoting("TTY", 6, "Which one?", quote("TTE", BRUNO, "Bruno Lemaire", "")),
    ];
    let (mut a, dir, ctx) = roof("webex-quotes", messages);
    let seen = pane(&ctx, &mut a, vec![]);
    let (name, line) = (seen.text("Karim Exemple"), seen.text("Here is the plan"));
    assert!(name.bottom() <= line.top() + 2.0, "{name:?} {line:?}");
    let marks = seen.texts.iter().filter(|(t, r)| t == "External" && (r.center().y - name.center().y).abs() < 6.0);
    assert!(marks.map(|(_, r)| r.right()).any(|right| right <= name.left()), "{:?}", seen.texts);
    assert!(seen.has("File"), "a message without words: {:?}", seen.texts);
    assert!(seen.has("An older message") && seen.has("This message was deleted") && !seen.has("never shown"));
    // A click goes nowhere while its message isn't here, then to it.
    let at = seen.text("An older message").center();
    click(&ctx, &mut a, at);
    assert_eq!(a.ui.conversations.reading.quote_target, None);
    a.session.webex_chats.window.push_front(from("OLD", KARIM, "Karim Exemple", 1, "Long ago"));
    pane(&ctx, &mut a, vec![]);
    let at = pane(&ctx, &mut a, vec![]).text("An older message").center();
    click(&ctx, &mut a, at);
    assert_eq!(a.ui.conversations.reading.quote_target.as_deref(), Some("OLD"));
    let _ = std::fs::remove_dir_all(dir);
}

/// What a message offers: Reply and Copy, and on the user's own Edit and Delete; no reaction, whatever
/// the message carries, nor how far anyone has read. Deleting is asked first, and can't be undone.
#[test]
fn a_message_offers_no_reaction_and_deleting_is_asked() {
    let mut messages = two();
    messages[0].reactions = vec![Reaction { emoji: "👍".into(), users: vec![BRUNO.into()], ..Default::default() }];
    let (mut a, dir, ctx) = roof("webex-bar", messages);
    let seen = bar_over(&ctx, &mut a, "Here is the plan");
    assert!(seen.control("Reply").is_some() && seen.control("Copy").is_some());
    assert!(seen.control("Edit").is_none() && seen.control("Delete").is_none(), "another's");
    let seen = bar_over(&ctx, &mut a, "Thirty-five percent");
    for own in ["Reply", "Copy", "Edit", "Delete"] {
        assert!(seen.control(own).is_some(), "{own}");
    }
    for emoji in quatrelle_engine::model::pim::teams::QUICK_REACTIONS {
        assert!(seen.control(emoji).is_none() && !seen.has(emoji), "{emoji}");
    }
    assert!(seen.control("More reactions").is_none());
    assert!(asked(&bar_button(&ctx, &mut a, "Thirty-five percent", "Delete"), "webex.delete").is_empty(), "asked first");
    let question = pane(&ctx, &mut a, vec![]);
    assert!(question.has("Delete this message?") && question.has("This can't be undone."));
    let at = question.text("Delete").center();
    assert_eq!(asked(&click(&ctx, &mut a, at), "webex.delete"), [json!({"chat": ROOF, "message": "TTI"})]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Where the user can't write, why, in the box's place; nothing is answered there, and what the box held
/// comes back with it.
#[test]
fn where_the_user_cant_write_why_is_in_the_boxs_place() {
    let (mut a, dir, ctx) = roof("webex-closed", two());
    focus(&ctx, &mut a);
    typed(&ctx, &mut a, vec![super::text("A draft")]);
    let foot = pane(&ctx, &mut a, vec![]).text("A draft");
    let whys = [
        (MayWrite::Moderators, "Only moderators write here"),
        (MayWrite::ReadOnly, "This conversation is read-only"),
        (MayWrite::Unreadable, "Webex doesn't let this space be read here"),
    ];
    for (may_write, why) in whys {
        a.session.webex_chats.may_write = may_write;
        for _ in 0..2 {
            pane(&ctx, &mut a, vec![]);
        }
        let seen = pane(&ctx, &mut a, vec![]);
        assert!((seen.text(why).center().y - foot.center().y).abs() < 24.0, "{why}: {:?}", seen.texts);
        assert!(!seen.has("A draft") && seen.has("Here is the plan"), "{why}: the messages stay");
        assert!(bar_over(&ctx, &mut a, "Here is the plan").control("Reply").is_none(), "{why}");
        for (other, said) in whys {
            assert_eq!(seen.has(said), other == may_write);
        }
    }
    // Nothing was kept of it: said where the messages would be.
    a.session.webex_chats.window.clear();
    pane(&ctx, &mut a, vec![]);
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(seen.text("Webex doesn't let this space be read here").bottom() < foot.top() - 200.0 && !seen.has("Open in Teams"));
    a.session.webex_chats.may_write = MayWrite::Yes;
    pane(&ctx, &mut a, vec![]);
    assert!(pane(&ctx, &mut a, vec![]).has("A draft"));
    let _ = std::fs::remove_dir_all(dir);
}

/// One whose answer was lost isn't said "Not sent": it may be in Webex, and the user decides. One that
/// was refused is; both are named by their local id.
#[test]
fn what_isnt_confirmed_offers_retry_and_delete() {
    let (mut a, dir, ctx) = roof("webex-unconfirmed", two());
    let not = |reason, code: Option<&str>| OutState::NotSent { reason, code: code.map(str::to_string) };
    for (reason, why, not_sent) in [
        (Unsent::Unconfirmed, "Not confirmed: it may be in Webex", false),
        (Unsent::Refused, "Webex refused it (400)", true),
        (Unsent::TooLong, "This message is too long for Webex", true),
        (Unsent::Left, "You're no longer in this conversation", true),
    ] {
        a.session.webex_chats.outgoing = vec![going("w-1", "On my way", not(reason, (reason == Unsent::Refused).then_some("400")))];
        pane(&ctx, &mut a, vec![]);
        let seen = pane(&ctx, &mut a, vec![]);
        assert!(seen.has(why), "{why}: {:?}", seen.texts);
        assert_eq!(seen.has("Not sent"), not_sent, "{why}");
        assert!(!seen.texts.iter().any(|(t, _)| t.contains("Teams") || t.contains("Talk")), "{:?}", seen.texts);
        for (button, id) in [("Retry", "webex.retry"), ("Delete", "webex.discard")] {
            let at = seen.text(button).center();
            assert_eq!(asked(&click(&ctx, &mut a, at), id)[0]["local"], "w-1", "{why}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A card shows the words its message has in its stead, and where it is used; there is no button to a
/// page.
#[test]
fn a_card_shows_its_words_and_where_it_is_used() {
    let card = ChatMessage { attachments: vec![Attachment::Card], ..from("TTE", KARIM, "Karim Exemple", 1, "Pick a slot: Monday or Tuesday") };
    let (mut a, dir, ctx) = roof("webex-card", vec![card]);
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(seen.text("Pick a slot: Monday or Tuesday").bottom() <= seen.text("This card is used in Webex").top());
    assert!(!seen.texts.iter().any(|(t, _)| t.contains("Teams")), "{:?}", seen.texts);
    let _ = std::fs::remove_dir_all(dir);
}

/// Two of Webex's ids may differ by their capitals alone: each is someone else. Whoever has the user's in
/// other capitals isn't them, nor is a member's name given to another.
#[test]
fn ids_that_differ_by_their_capitals_are_two_people() {
    let (other_me, other_bruno) = (me().id.to_lowercase(), BRUNO.to_lowercase());
    let mention = |id: u32, text: &str, user: &str| Mention { id, text: text.into(), user_id: Some(user.into()) };
    let to = |id: u32, text: &str| Run { text: text.into(), mention: Some(id), ..Default::default() };
    let asks = ChatMessage {
        mentions: vec![mention(0, "Dana", &other_me), mention(1, "Elia", &other_bruno)],
        ..of("TTQ", KARIM, "Karim Exemple", 4, para(vec![to(0, "Dana"), words(" and "), to(1, "Elia")]))
    };
    let messages = vec![
        from("TTE", BRUNO, "Bruno Lemaire", 1, "From Bruno"),
        from("TTI", &other_bruno, "Elia Exemple", 2, "From someone else"),
        from("TTM", &other_me, "Dana Exemple", 3, "Not from the user"),
        asks,
    ];
    let (mut a, dir, ctx) = roof("webex-capitals", messages);
    let seen = pane(&ctx, &mut a, vec![]);
    for wanted in ["Bruno Lemaire", "Elia Exemple", "Dana Exemple", "Dana and Elia"] {
        assert!(seen.has(wanted), "{wanted}: {:?}", seen.texts);
    }
    assert!((seen.text("Not from the user").left() - seen.text("From Bruno").left()).abs() < 1.0, "not on the user's side");
    // Once they're members, by their own names, wherever they come in the list.
    let two = [member(&other_bruno, "Elia Membre", None), member(&other_me, "Dana Membre", None)];
    let all: Vec<Member> = a.session.webex_chats.members.iter().cloned().chain(two).collect();
    a.session.webex_chats.members = all.into_iter().collect();
    let seen = pane(&ctx, &mut a, vec![]);
    for wanted in ["Bruno Lemaire", "Elia Membre", "Dana Membre", "Dana Membre and Elia Membre"] {
        assert!(seen.has(wanted), "{wanted}: {:?}", seen.texts);
    }
    focus(&ctx, &mut a);
    typed(&ctx, &mut a, vec![text("@dana")]);
    let acts = typed(&ctx, &mut a, vec![enter(), text("hello"), enter()]);
    assert_eq!(asked(&acts, "webex.send")[0]["mentions"], json!([[0, 11, other_me]]), "offered: it isn't the user");
    let _ = std::fs::remove_dir_all(dir);
}

/// A mention of the user, or of everyone, which is for them too, is lit as theirs; a colleague's isn't.
#[test]
fn a_mention_of_everyone_is_the_users_too() {
    let to = |id: u32, text: &str| Run { text: text.into(), mention: Some(id), ..Default::default() };
    let mention = |id: u32, text: &str, user: &str| Mention { id, text: text.into(), user_id: Some(user.into()) };
    let m = ChatMessage {
        mentions: vec![mention(0, "Ana", &me().id), mention(1, "Your manager", "all"), mention(2, "Bruno", BRUNO)],
        ..of("TTE", KARIM, "Karim Exemple", 1, para(vec![to(0, "Ana"), words(" and "), to(1, "Your manager"), words(" and "), to(2, "Bruno")]))
    };
    let (mut a, dir, ctx) = roof("webex-mentions-lit", vec![m]);
    let accent = a.ui.tokens.accent;
    let shapes = frame_shapes(&ctx, &mut a, vec![], size());
    let mut flat_shapes = Vec::new();
    shapes.into_iter().for_each(|s| flat(s, &mut flat_shapes));
    let galley = flat_shapes.iter().find_map(|s| match s {
        egui::Shape::Text(t) if t.galley.text() == "Ana Exemple and Everyone and Bruno Lemaire" => Some(t.galley.clone()),
        _ => None,
    });
    let galley = galley.expect("the message's words, each member by their own name, everyone as such whatever its writer called it");
    let lit: Vec<&str> = galley
        .job
        .sections
        .iter()
        .filter(|x| x.format.background == accent)
        .filter_map(|x| galley.job.text.get(x.byte_range.start.0..x.byte_range.end.0))
        .collect();
    assert_eq!(lit, ["Ana Exemple", "Everyone"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Hostile: a link to the Webex application in someone's message isn't a link here, whatever it asks.
#[test]
fn a_messages_link_to_the_application_is_only_words() {
    let link = |text: &str, url: &str| Run { text: text.into(), link: Some(url.into()), ..Default::default() };
    let own = app_link(webex::AppLink::Call, "karim@fabrikam.example").unwrap();
    let runs = vec![link("call me", &own), words(" "), link("or here", "webexteams://im?email=a@b.example&sip=c")];
    let (mut a, dir, ctx) = roof("webex-hostile-links", vec![of("TTE", KARIM, "Karim Exemple", 1, para(runs))]);
    let at = pane(&ctx, &mut a, vec![]).text("call me or here");
    for x in [at.left() + 12.0, at.right() - 12.0] {
        let acts = click(&ctx, &mut a, egui::pos2(x, at.center().y));
        assert!(!acts.iter().any(|x| matches!(x, Action::OpenUrl(_) | Action::OpenWebexApp(_))), "nothing opens");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A file: "Open" and "Save as…" ask Webex for it; until its name comes it is "File"; its address is
/// never offered, nor asked for.
#[test]
fn a_file_is_opened_and_saved_from_its_card() {
    let mut m = from("TTE", KARIM, "Karim Exemple", 1, "Here is the plan");
    m.attachments = vec![file("Q09OVEVOVC8x", "plan.pdf", Some("https://api.studio.example/v1/contents/Q09OVEVOVC8x"))];
    let (mut a, dir, ctx) = roof("webex-files", vec![m.clone()]);
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(seen.has("plan.pdf") && !seen.texts.iter().any(|(t, _)| t.contains("browser") || t.contains("api.studio")), "{:?}", seen.texts);
    let acts = click(&ctx, &mut a, seen.text("Open").center());
    assert_eq!(asked(&acts, "webex.download"), [json!({"message": "TTE", "attachment": "Q09OVEVOVC8x"})]);
    let saved = |acts: Vec<Action>| {
        let of = |x| {
            if let Action::Teams(TeamsAct::SaveShared { service, attachment, name, unscanned, .. }) = x {
                Some((service, attachment, name, unscanned))
            } else {
                None
            }
        };
        acts.into_iter().find_map(of).expect("asked of the window")
    };
    let acts = click(&ctx, &mut a, seen.text("Save as…").center());
    assert_eq!(saved(acts), (ChatService::Webex, "Q09OVEVOVC8x".into(), "plan.pdf".into(), false));
    m.attachments = vec![file("Q09OVEVOVC8x", "", None)];
    a.session.webex_chats.window = [m].into();
    pane(&ctx, &mut a, vec![]);
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(seen.has("File") && !seen.texts.iter().any(|(t, _)| t.contains("this kind of file")), "nothing is known of it yet: {:?}", seen.texts);
    let _ = std::fs::remove_dir_all(dir);
}

/// Spaces of both kinds, one closed to all but its moderators, light, dark and in Arabic.
#[test]
fn the_space_in_light_dark_and_arabic() {
    let mut plan = from("TTE", KARIM, "Karim Exemple", 1, "Here is the plan for the roof");
    plan.attachments = vec![file("Q09OVEVOVC8x", "plan.pdf", None)];
    let asks = vec![words("Can you confirm the slope, "), Run { text: "Ana".into(), mention: Some(0), ..Default::default() }, words("?")];
    let mut asks = of("TTM", BRUNO, "Bruno Lemaire", 420, para(asks));
    asks.mentions = vec![Mention { id: 0, text: "Ana".into(), user_id: Some(me().id) }];
    let mine = ChatMessage { edited: Some(NOW * 1000), ..from("TTQ", &me().id, "Ana Exemple", 900, "Yes, thirty-five percent") };
    let card = ChatMessage { attachments: vec![Attachment::Card], ..from("TTU", KARIM, "Karim Exemple", 1000, "Pick a slot: Monday or Tuesday") };
    let older = answering(from("TTY", BRUNO, "Bruno Lemaire", 1100, "Tuesday for me"), "OLD", quote("OLD", "", "", ""));
    let messages = vec![plan, answering(asks, "TTE", quote("TTE", KARIM, "Karim Exemple", "Here is the plan for the roof")), mine, card, older];
    let (mut a, dir, ctx) = roof("webex-frames", messages);
    let mut looks = Looks::default();
    looks.all(&ctx, &mut a, "group", |seen| {
        for text in ["Roof", "plan.pdf", "Can you confirm the slope, Ana Exemple?", "This card is used in Webex", "An older message"] {
            assert!(shown(seen, text), "{text}: {seen:?}");
        }
    });
    a.session.webex_chats.outgoing = vec![
        going("w-1", "I'll bring the samples", OutState::NotSent { reason: Unsent::Unconfirmed, code: None }),
        going("w-2", "See you there", OutState::NotSent { reason: Unsent::Refused, code: Some("400".into()) }),
        going("w-3", "At nine", OutState::Waiting),
    ];
    a.ui.conversations.reading.replying = Some((ROOF.into(), "TTM".into()));
    looks.all(&ctx, &mut a, "answering", |seen| {
        for text in ["Replying to Bruno Lemaire", "Not confirmed: it may be in Webex", "Not sent", "Sending…"] {
            assert!(shown(seen, text), "{text}: {seen:?}");
        }
    });
    a.ui.conversations.reading.replying = None;
    a.session.webex_chats.outgoing.clear();
    a.session.webex_chats.may_write = MayWrite::Moderators;
    looks.all(&ctx, &mut a, "moderators", |seen| assert!(shown(seen, "Only moderators write here"), "{seen:?}"));
    let _ = std::fs::remove_dir_all(dir);

    let (mut a, dir, ctx) = with_karim("webex-frames-two", two());
    let mut looks = Looks::default();
    looks.all(&ctx, &mut a, "direct", |seen| assert!(shown(seen, "Thirty-five percent"), "{seen:?}"));
    let _ = std::fs::remove_dir_all(dir);
}
