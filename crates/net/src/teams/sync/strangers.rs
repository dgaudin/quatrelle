// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who writes for the first time from another organisation, and the user's word on them.
//!
//! A chat's record says whether the user knows who is in it (`ChatRecord::vetted`). One new to the copy
//! isn't known yet ([`first_word`]); it is as soon as the user's own message is met in it, wherever it
//! comes from (a read, the history, the list's last message), or once they accept ([`vet`]). While it
//! isn't, a chat of two or a group with someone outside is a stranger's ([`is_strangers`]): its row says
//! so ([`ChatRow::stranger`]), and so does the news of what someone outside writes in it. A meeting's
//! chat never is: one comes in it by the meeting. Nor is a chat kept before this was: nothing is asked
//! of the user about people they have known for long.
//!
//! What is hostile here: all of it is a stranger's doing. What it protects: only the user's own id, as
//! Graph gives it on a message, or their gesture, makes them known; who is outside is what the members
//! prove ([`is_internal`]), so a chat whose members Graph refuses is a stranger's too. Until then nothing
//! tells them that somebody is there: what is read is read here alone ([`unseen`]), and accepting asks
//! nothing of Teams but to mark read what was.
//!
//! [`ChatRow::stranger`]: quatrelle_model::pim::teams::ChatRow::stranger
//! [`read_members`]: reads::read_members

use quatrelle_model::pim::teams::outside::assumed::made_here;
use quatrelle_model::pim::teams::{
    ChatKind, ChatMessage, ChatSetting, Job, MAX_MEMBERS, Member, MessageKind, News, Op, Outcome, Picture, is_internal, one_line, outside_address_ok,
};

use super::*;

/// The failures running of a chat's members after which Graph is taken not to say them.
const FAILS_UNSAID: u32 = 3;

/// What is known of a chat new to the copy, as the list gives it: that the user hasn't said yet who is
/// in it, unless its last message is theirs. While the copy is made for the first time, that is asked
/// only of a chat of two whose last message is someone else's and less than thirty days old (its history
/// may show a message of the user's still); of the others, nothing.
pub(super) fn first_word(w: &Worker, listed: &Chat) -> Option<bool> {
    let last = listed.preview.as_ref();
    let me = w.settings.object_id.as_str();
    if last.is_some_and(|p| of_user(&p.sender, me)) {
        return Some(true);
    }
    let since = w.copy.as_ref().is_some_and(|c| c.listed());
    let lately = || last.is_some_and(|p| reads::theirs(&p.sender, me) && recent(Some(p.at), server_ms(w), MONTH_MS));
    (since || (listed.kind == ChatKind::OneOnOne && lately())).then_some(false)
}

/// Whether a chat is a stranger's: of two or a group, with someone outside the organisation `tenant` (or
/// whose members aren't known), and the user (`me`) neither wrote in it nor accepted.
pub(crate) fn is_strangers(r: &ChatRecord, me: &str, tenant: &str) -> bool {
    r.vetted == Some(false) && matches!(r.chat.kind, ChatKind::OneOnOne | ChatKind::Group) && with_outsiders(&r.chat, me, tenant)
}

/// Graph was asked who is in `chat` and failed `fails` times running, though it answers: past [`FAILS_UNSAID`], that is
/// taken for its answer, that it doesn't say, for whoever waits there not to wait for ever ([`ChatRow::members_said`]).
/// It goes on being asked.
///
/// [`ChatRow::members_said`]: quatrelle_model::pim::teams::ChatRow::members_said
pub(super) fn not_said(w: &mut Worker, chat: &str, fails: u32) {
    let Some(copy) = &w.copy else { return };
    let Some(mut r) = copy.chat(chat).filter(|r| fails >= FAILS_UNSAID && !r.asked) else { return };
    r.asked = true;
    if let Err(e) = copy.put_chat(&r) {
        log::warn!("teams: that who is in a conversation isn't said couldn't be kept: {}", kind(&NetError::Store(e)));
    }
    dirty(w, chat);
}

/// Who is in `chat` read from Graph now, kept, and its row said: a chat no stranger is in, as the copy has it, may
/// have one by now. Whether Graph said it, the copy having those of before else; `None`: it isn't over (as
/// [`read_members`]), and is called again.
pub(crate) fn who_is_there(w: &mut Worker, chat: &str, now: Instant) -> crate::Result<Option<bool>> {
    if !reads::read_members(w, chat, None, now)? {
        return Ok(None);
    }
    dirty(w, chat);
    flush(w);
    Ok(Some(w.sync.members_named))
}

/// Whether someone in a chat besides the user isn't proven of the organisation; so while its members aren't
/// known, or not all of them ([`is_whole`]), or nobody but the user is said where someone else must be
/// ([`lone`]).
pub(crate) fn with_outsiders(c: &Chat, me: &str, tenant: &str) -> bool {
    !is_whole(&c.kind, &c.members, me)
        || lone(c, &c.members, me, tenant)
        || c.members.iter().any(|m| !m.user_id.eq_ignore_ascii_case(me) && !is_internal(m, tenant))
}

/// Whether `members`, said of the chat `c`, are nobody but the user (`me`) where that can't be all: in a chat of
/// two, or in one that isn't known to be made in the user's organisation (`tenant`), whose people another
/// organisation may keep to itself ([`assumed::MEMBERS_BY_EXPAND`]). A group everyone left, or a meeting nobody was
/// asked to, has the user alone.
///
/// [`assumed::MEMBERS_BY_EXPAND`]: quatrelle_model::pim::teams::outside::assumed::MEMBERS_BY_EXPAND
pub(crate) fn lone(c: &Chat, members: &[Member], me: &str, tenant: &str) -> bool {
    let ours = made_here(c.tenant_id.as_deref(), tenant);
    (c.kind == ChatKind::OneOnOne || !ours) && members.iter().all(|m| m.user_id.eq_ignore_ascii_case(me))
}

/// Whether `members` is all of the people of a chat of that kind: the user (`me`) is one of them, and in a chat of
/// two there is another. Of a list without them, only some are known: Graph said no more, or they are those who
/// wrote ([`add_writers`]).
pub(crate) fn is_whole(kind: &ChatKind, members: &[Member], me: &str) -> bool {
    !me.is_empty() && members.iter().any(|m| m.user_id.eq_ignore_ascii_case(me)) && (*kind != ChatKind::OneOnOne || members.len() >= 2)
}

/// Whether `messages` hold one the user (`me`) wrote.
pub(crate) fn users_word(messages: &[ChatMessage], me: &str) -> bool {
    messages.iter().any(|m| m.kind == MessageKind::Message && of_user(&m.sender, me))
}

/// Whether `m` is a message of someone else's than the user (`me`).
pub(crate) fn others_word(m: &ChatMessage, me: &str) -> bool {
    m.kind == MessageKind::Message && reads::theirs(&m.sender, me)
}

/// Whether someone else than the user wrote in the chat, as far as the copy goes: its last message, or one of
/// its last two pages.
pub(crate) fn someone_wrote(w: &Worker, r: &ChatRecord) -> bool {
    let me = w.settings.object_id.as_str();
    let last = r.chat.preview.as_ref().is_some_and(|p| reads::theirs(&p.sender, me));
    last || w.copy.as_ref().is_some_and(|c| c.last_pages(&r.chat.id, 2).iter().any(|m| others_word(m, me)))
}

fn of_user(s: &Sender, me: &str) -> bool {
    matches!(s, Sender::User { id, .. } if !me.is_empty() && id.eq_ignore_ascii_case(me))
}

/// The address of `sender` when they are outside the organisation and Graph's own list of the members has
/// a sound one for them; else empty. Never what a message says.
pub(super) fn address_of(members: &[Member], sender: &str, tenant: &str) -> String {
    let member = members.iter().find(|m| m.user_id.eq_ignore_ascii_case(sender));
    member.filter(|m| !is_internal(m, tenant) && outside_address_ok(&m.address)).map(|m| m.address.clone()).unwrap_or_default()
}

/// The people of a chat whose members Graph won't give: those who wrote its last message and `messages`,
/// put among `people` each once, by their name and id alone, so that nothing is proven of them. The user
/// (`me`) isn't: a list they aren't in is what says that it isn't whole.
pub(super) fn add_writers(people: &mut Vec<Member>, last: Option<&Sender>, messages: &[ChatMessage], me: &str) {
    for sender in last.into_iter().chain(messages.iter().map(|m| &m.sender)) {
        if let Sender::User { id, name, .. } = sender
            && !of_user(sender, me)
            && people.len() < MAX_MEMBERS
            && !people.iter().any(|m| m.user_id.eq_ignore_ascii_case(id))
        {
            people.push(Member { user_id: id.clone(), name: one_line(name), ..Member::default() });
        }
    }
}

/// [`Job::Vet`]: the user accepts whoever wrote to them from outside in `chat`. Kept in the copy, and its
/// row said, online or not. When all of it was read here, it is marked read in Teams then: they may know
/// now. Nothing for a chat that waits for no such word.
///
/// [`Job::Vet`]: quatrelle_model::pim::teams::Job::Vet
pub(crate) fn vet(w: &mut Worker, chat: &str) {
    let Some(copy) = &w.copy else { return };
    let Some(mut r) = copy.chat(chat).filter(|r| r.vetted == Some(false)) else { return };
    let read = r.read_here.is_some() && r.unread.is_empty();
    r.known();
    if let Err(e) = copy.put_chat(&r) {
        log::warn!("teams: that someone outside was accepted couldn't be kept: {}", kind(&NetError::Store(e)));
        return;
    }
    log::info!("teams: conversation {}: accepted", w.hashed(chat));
    if read {
        crate::teams::outbox::queue(w, Op::MarkRead { chat: chat.to_string() });
    }
    dirty(w, chat);
    flush(w);
}

/// A job of the engine's about a stranger's chat that would let them know something of the user, done here
/// alone, or refused; any other is given back. Read or unread, it is so on this computer
/// (`ChatRecord::read_here`): Teams would show them that it was read. A name and a pin, which everyone in
/// the chat sees, are refused; so is what would go to them (a message, a reaction, a change of one), and what
/// would be fetched from them (a file, its image, a picture from elsewhere asked for in their chat): the engine
/// does that already, and this is the second lock.
pub(crate) fn unseen(w: &mut Worker, job: Job) -> Option<Job> {
    let about = match &job {
        Job::Op {
            op:
                Op::MarkRead { chat }
                | Op::Send { chat, .. }
                | Op::Edit { chat, .. }
                | Op::Delete { chat, .. }
                | Op::React { chat, .. }
                | Op::Undelete { chat, .. },
        }
        | Job::File { chat, .. } => Some(chat.clone()),
        Job::Setting { chat, setting } if !matches!(setting, ChatSetting::Hidden(_)) => Some(chat.clone()),
        Job::Picture { picture: Picture::Outside { .. }, chat } => chat.clone(),
        Job::Picture { picture: Picture::File { chat, .. }, .. } => Some(chat.clone()),
        Job::Retry { seq } => w.copy.as_ref().and_then(|c| c.op_at(*seq)).map(|o| o.chat),
        _ => None,
    };
    let Some(mut r) = about.and_then(|chat| w.copy.as_ref()?.chat(&chat)) else { return Some(job) };
    if !is_strangers(&r, &w.settings.object_id, &w.settings.tenant_id) {
        return Some(job);
    }
    let job = match job {
        Job::Op { op } if !matches!(op, Op::MarkRead { .. }) => {
            crate::teams::outbox::withheld(w, op);
            return None;
        }
        Job::File { chat, message, attachment, .. } => {
            crate::teams::files::withheld(w, chat, message, attachment);
            return None;
        }
        Job::Picture { picture, .. } => {
            log::warn!("teams: a picture from elsewhere, or a file's, isn't fetched for a conversation not accepted yet");
            w.say(Event::NoPicture { picture });
            return None;
        }
        Job::Retry { .. } => {
            log::warn!("teams: nothing is sent again to a conversation not accepted yet");
            // The window has it going out: said as it is.
            crate::teams::outbox::say_chat(w, &r.chat.id);
            return None;
        }
        job => job,
    };
    let taken = match &job {
        Job::Setting { setting: ChatSetting::Unread | ChatSetting::ReadUpTo { .. }, .. } => {
            r.read_here = None;
            true
        }
        Job::Op { .. } | Job::Setting { setting: ChatSetting::Read | ChatSetting::ReadTo { .. }, .. } => {
            let last = r.chat.preview.iter().map(|p| p.at).chain(r.unread.iter().map(|(_, at)| *at)).max();
            r.read_here = r.read_here.max(last);
            r.unread.clear();
            true
        }
        _ => false,
    };
    if taken
        && let Some(copy) = &w.copy
        && let Err(e) = copy.put_chat(&r)
    {
        log::warn!("teams: that a conversation was read here couldn't be kept: {}", kind(&NetError::Store(e)));
    }
    dirty(w, &r.chat.id);
    flush(w);
    if let Job::Setting { chat, setting } = job {
        let outcome = if taken { Outcome::Done } else { Outcome::Refused { code: 0 } };
        w.say(Event::SettingDone { chat, setting, outcome });
    }
    None
}

/// Of what is news in a chat, what is to be said: a stranger is announced once, whatever they write next
/// and whenever Quatrelle starts again.
pub(super) fn once(w: &Worker, r: &ChatRecord, mut news: Vec<News>) -> Vec<News> {
    if !news.iter().any(|n| n.stranger) {
        return news;
    }
    let mut said = r.announced;
    news.retain(|n| !n.stranger || !std::mem::replace(&mut said, true));
    if !r.announced
        && let Some(copy) = &w.copy
        && let Err(e) = copy.put_chat(&ChatRecord { announced: true, ..r.clone() })
    {
        log::warn!("teams: that someone outside was announced couldn't be kept: {}", kind(&NetError::Store(e)));
    }
    news
}
