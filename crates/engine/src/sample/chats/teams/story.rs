// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the studio says to each other in the sample's Teams: the festival's form, Thursday's
//! review, the render farm's weekend. Every word written here.

use quatrelle_mime::teams_html;
use quatrelle_model::pim::teams::{Attachment, ChatKind, ChatMessage, LocalChat, Mention, NotifyLevel, Reaction};

use super::super::cast::{JUN, OPS, RILEY, SAM, Who, ZOE};
use super::{Chat, FILES_HOST, POSTER, PROOF, chat_of};

/// The chat to open first.
pub(in crate::sample) const FESTIVAL: &str = "19:sample-festival";
const FARM: &str = "19:sample-farm";
pub(super) const PROOF_NAME: &str = "festival-poster-proof.pdf";

/// `who` says `html`, `ago` minutes before `now` (seconds since 1970).
fn say(chat: &mut Chat, who: &Who, now: i64, ago: i64, html: &str) {
    // Each a moment after the one before, so that no two have the same number.
    let created = (now - ago * 60) * 1000 + i64::try_from(chat.messages.len()).unwrap_or(0);
    let (id, of) = (created.to_string(), chat.row.id.clone());
    let body = teams_html(html, &of, &id);
    chat.messages.push(ChatMessage { id, chat: of, sender: who.in_teams(), created, modified: created, body, ..ChatMessage::default() });
}

/// `change` made to the last message of `chat`.
fn last(chat: &mut Chat, change: impl FnOnce(&mut ChatMessage)) {
    if let Some(m) = chat.messages.last_mut() {
        change(m);
    }
}

fn react(chat: &mut Chat, emoji: &str, people: &[&Who]) {
    let users = people.iter().map(|w| w.guid.into()).collect();
    last(chat, |m| m.reactions.push(Reaction { emoji: emoji.into(), users, ..Reaction::default() }));
}

/// The last message names `who`, as its `<at id="0">` does.
fn names(chat: &mut Chat, who: &Who) {
    last(chat, |m| m.mentions.push(Mention { id: 0, text: who.name.into(), user_id: Some(who.guid.into()) }));
}

/// Everything in it is read, but for its last `unread` messages.
fn read_but(chat: &mut Chat, unread: usize) {
    let read = chat.messages.len().saturating_sub(unread);
    chat.read_to = chat.messages.get(read.saturating_sub(1)).map_or(0, |m| m.created);
}

/// The chats of the studio, and what is kept of them on this computer.
pub(super) fn chats(now: i64) -> (Vec<Chat>, Vec<LocalChat>) {
    let mut festival = chat_of(FESTIVAL, Some("Festival submission"), ChatKind::Group, &[&RILEY, &ZOE, &SAM, &JUN]);
    let f = &mut festival;
    say(f, &ZOE, now, 60 * 27, "<p>We're in the short list of films they'd like to see finished. So: let's finish it 🦊</p>");
    react(f, "🎉", &[&SAM, &JUN, &RILEY]);
    say(
        f,
        &ZOE,
        now,
        185,
        "<p>The festival's form asks for <b>three things</b> before the end of the month:</p>\
         <ol><li>a screener, <i>8 minutes at most</i>, in stereo</li><li>the poster, in A2 and as a square</li><li>a synopsis of 50 words</li></ol>\
         <p>Who takes what?</p>",
    );
    react(f, "👍", &[&SAM, &JUN, &RILEY]);
    say(f, &SAM, now, 171, "<p>The screener is mine. It's exporting now, with version 3 of the sound mix.</p>");
    react(f, "❤️", &[&ZOE]);
    say(f, &SAM, now, 150, "<p>And for page two of the form, the proof the print shop sent this morning:</p>");
    let size = u64::try_from(crate::sample::sample_pdf().len()).ok();
    let url = format!("https://{FILES_HOST}/film/{PROOF_NAME}");
    last(f, |m| m.attachments.push(Attachment::File { id: PROOF.into(), name: PROOF_NAME.into(), url, size }));
    say(
        f,
        &RILEY,
        now,
        52,
        "<p>The synopsis, in one breath:</p><blockquote>Each night a young fox keeps one lantern lit above a city that has forgotten the dark. \
         Tonight the wind is up, and the oil is low.</blockquote>",
    );
    react(f, "👏", &[&ZOE, &JUN]);
    say(
        f,
        &ZOE,
        now,
        47,
        "<p><at id=\"0\">Riley Moreno</at> I wouldn't touch a word. There's room for twenty more, and it needs <b>none</b> of them.</p>",
    );
    names(f, &RILEY);
    say(f, &JUN, now, 15, "<p>And the <b>square poster</b>. I kept the top quiet, for the title:</p>");
    last(f, |m| m.attachments.push(Attachment::Hosted { id: POSTER.into() }));
    react(f, "😍", &[&ZOE, &SAM, &RILEY]);
    react(f, "🦊", &[&ZOE]);
    say(f, &RILEY, now, 8, "<p>Perfect. I'll fill in the form tonight and send you all the draft.</p>");
    react(f, "🙏", &[&ZOE]);
    read_but(f, 0);
    f.pinned = f.messages.get(1).map(|m| m.id.clone()).into_iter().collect();

    let mut sam = chat_of("19:sample-sam", None, ChatKind::OneOnOne, &[&RILEY, &SAM]);
    say(&mut sam, &RILEY, now, 60 * 5, "<p>Is the projector in the small screening room behaving again?</p>");
    say(&mut sam, &SAM, now, 60 * 4 + 50, "<p>Tried it this morning: sharp to the corners. I've booked the room from 2 pm on Thursday.</p>");
    react(&mut sam, "🎬", &[&RILEY]);
    say(&mut sam, &SAM, now, 21, "<p>Do you want the frames on the big table, or up on the wall?</p>");
    read_but(&mut sam, 1);

    let mut zoe = chat_of("19:sample-zoe", None, ChatKind::OneOnOne, &[&RILEY, &ZOE]);
    say(
        &mut zoe,
        &ZOE,
        now,
        60 * 7,
        "<p>Could you look at the title card before the review? I can't tell any more whether it's warm or just <i>orange</i>.</p>",
    );
    say(&mut zoe, &RILEY, now, 60 * 6 + 30, "<p>It's warm. But I'd let the fox's ear cross the letter N.</p>");
    react(&mut zoe, "❤️", &[&ZOE]);
    read_but(&mut zoe, 0);

    let mut review = chat_of("19:sample-review", Some("Storyboard review"), ChatKind::Meeting, &[&RILEY, &ZOE, &SAM]);
    say(
        &mut review,
        &ZOE,
        now,
        60 * 6,
        "<p>For Thursday:</p><ul><li>the new frames, scenes 4 to 7</li><li>the two endings, one after the other</li><li>what is left to do before March</li></ul>",
    );
    react(&mut review, "👍", &[&RILEY, &SAM]);
    read_but(&mut review, 0);

    let mut jun = chat_of("19:sample-jun", None, ChatKind::OneOnOne, &[&RILEY, &JUN]);
    say(&mut jun, &JUN, now, 60 * 30, "<p>Which green for the back alley, the bottle one or the <s>awful</s> brave one?</p>");
    say(&mut jun, &RILEY, now, 60 * 29 + 45, "<p>The brave one! It makes the lantern warmer.</p>");
    react(&mut jun, "😆", &[&JUN]);
    read_but(&mut jun, 0);

    let mut farm = chat_of(FARM, Some("Render farm"), ChatKind::Group, &[&RILEY, &OPS, &SAM, &JUN]);
    say(
        &mut farm,
        &OPS,
        now,
        60 * 32,
        "<p>The farm is offline from Saturday 08:00 to Sunday 20:00. Long renders go in before Friday evening, like this:</p>\
         <pre>queue add sc07 --frames 1-192 --before friday</pre>",
    );
    say(&mut farm, &JUN, now, 60 * 31, "<p>Scene 7 is queued. All 192 frames of it.</p>");
    read_but(&mut farm, 0);

    let local = vec![
        LocalChat { chat: FESTIVAL.into(), favorite: true, ..LocalChat::default() },
        LocalChat { chat: FARM.into(), level: NotifyLevel::Never, ..LocalChat::default() },
    ];
    let mut all = vec![festival, sam, zoe, review, jun, farm];
    all.iter_mut().for_each(Chat::sum_up);
    (all, local)
}
