// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a conversation asks of the computer's sound ([`SoundAct`]), done with
//! [`Services::audio`](crate::Services::audio); and, at each wake, the window shown or not, where
//! it stands for the screen to draw ([`SoundUi`]), and what no click asks for: the microphone
//! closed (`conversations/writing/voice.rs` says when), a sound fetched played, and what became
//! of the voice messages sent.
//!
//! What is hostile here: a message's sound is a stranger's. Its bytes go to the computer's sound
//! as they are, which knows them by their first ones and has its caps; one that comes once the
//! user is elsewhere, records or is called isn't played.

use quatrelle_engine::model::pim::talk::{VOICE_KEPT, VOICE_MAX};
use quatrelle_engine::{TalkHeard, TalkVoiceSent};

use super::*;
use crate::conversations::writing::voice::{
    ASKED_PAST, Kept, LEFT_MAX, LONGEST, SoundUi, Stage, Taking, UNSEEN_MAX, Voice, Waited, engine, is_left, kept_id, sound_id,
};
use crate::conversations::{ConversationsUi, SoundAct, thread_place};
use crate::panes::talk::file_why_text;
use crate::panes::talk::threads::place_name;
use crate::{Audio, Trouble};

/// How often the screen is drawn while something is recorded or played.
const TICK: std::time::Duration = std::time::Duration::from_millis(100);

impl MailApp {
    /// What was asked, done; what the computer can't do is said. Nothing where there is no sound.
    pub(crate) fn sound_act(&mut self, a: SoundAct) {
        let Some(audio) = self.services.audio() else { return };
        let (c, s) = (&mut self.ui.conversations, &mut self.session);
        match a {
            SoundAct::Record { chat, thread } => record(audio, &mut c.sound, s, chat, thread),
            SoundAct::Stop => {
                // The keyboard goes on from there: to the recording's controls, or to the box.
                let kept = finish(audio, &mut c.sound, s, None);
                (c.sound.to_bar, c.sound.to_box) = (kept, !kept);
            }
            SoundAct::Discard { what, sure } => {
                let now = &mut c.sound;
                let Some(ms) = now.length(what) else { return };
                if ms > ASKED_PAST && !sure {
                    now.asking = Some(what);
                    return;
                }
                now.asking = None;
                now.to_box = true;
                match what {
                    Voice::Now => {
                        now.at = now.taking.take().and_then(|t| t.thread);
                        audio.discard();
                    }
                    Voice::Kept(n) => {
                        now.at = now.of(n).and_then(|k| k.thread.clone());
                        let_go(audio, now, n, true);
                    }
                }
            }
            SoundAct::Keep => c.sound.asking = None,
            SoundAct::Send(n) => send(audio, c, s, n),
            SoundAct::Review(n) => {
                let Some(path) = c.sound.of(n).map(|k| k.path.clone()) else { return };
                let id = kept_id(n);
                if !c.sound.fetched.iter().any(|f| f.id == id) {
                    let Some(bytes) = recorded(&path) else {
                        c.sound.failed.insert(id, tl!("The file couldn't be read").to_string());
                        return;
                    };
                    c.sound.put(id.clone(), bytes);
                }
                play(audio, &mut c.sound, &id);
            }
            SoundAct::Listen { chat, message, attachment } => listen(audio, &mut c.sound, s, &chat, message, attachment),
            SoundAct::Pause => audio.pause(),
            SoundAct::Seek { id, ms } => {
                if audio.playing().is_some_and(|p| p.id == id) {
                    audio.seek(ms);
                }
                if let Some(f) = c.sound.fetched.iter_mut().find(|f| f.id == id) {
                    f.ms = ms;
                }
            }
            SoundAct::Speed(percent) => {
                c.sound.speed = percent;
                audio.speed(percent);
            }
        }
    }

    /// Where the computer's sound is, for the screen, and what follows from it. Called at every
    /// wake: with the window minimized no frame is drawn, and only this closes the microphone.
    pub(crate) fn sound_each_frame(&mut self, ctx: &egui::Context) {
        // The room on screen: none under another page, nor while a new conversation is written in
        // its place.
        let elsewhere = self.session.module != Module::Talk
            || self.ui.backstage.is_some()
            || self.ui.put_away
            || self.ui.conversations.new_talk.is_some()
            || ctx.input(|i| i.viewport().close_requested());
        let room = self.session.talk_chats.open.clone().filter(|_| !elsewhere);
        let thread = self.session.talk_chats.thread.as_ref().filter(|_| room.is_some()).map(|t| t.root.to_string());
        // Minimized, or covered where the system says so.
        let unseen = ctx.input(|i| i.viewport().visible() == Some(false));
        // Another program has the keyboard, or the session is locked: some systems draw it still.
        let left = ctx.input(|i| (i.viewport().focused == Some(false)).then_some(i.time));
        let ring = self.session.talk_ringing().map(|r| (r.chat.clone(), r.since));
        let (now, s) = (&mut self.ui.conversations.sound, &mut self.session);
        let Some(audio) = self.services.audio() else {
            now.here = false;
            return;
        };
        now.here = true;
        let mut trouble = audio.take_trouble();
        let called = ring.is_some() && ring != now.ring;
        now.ring = ring;
        if now.room != room {
            leave(audio, now);
            (now.room, now.keyboard) = (room, None);
        }
        if now.thread != thread {
            // What had the keyboard in the last one is gone with it.
            now.keyboard.take_if(|k| k.is_some());
            now.thread = thread;
        }
        if let Some(take) = &mut now.taking {
            take.left = left.map(|at| take.left.unwrap_or(at));
        }
        let left = left.zip(now.taking.as_ref().and_then(|t| t.left)).is_some_and(|(at, since)| at - since >= LEFT_MAX);
        microphone(audio, now, s, &mut trouble, called || unseen, left);
        if called {
            audio.pause();
            now.wanted = None;
        }
        player(audio, now, s, trouble);
        while let Some(h) = engine::heard(s) {
            arrived(audio, now, h);
        }
        // Let go by the engine without an answer: it isn't waited for.
        now.waiting.retain(|w| engine::fetching(s, &w.message, &w.attachment));
        while let Some(sent) = engine::voice_sent(s) {
            went(audio, now, s, sent);
        }
        if let Some(chat) = now.room.clone() {
            now.come_back(s, &chat);
        }
        now.playing = audio.playing();
        now.escaped = now.escapes();
        if now.taking.is_some() || now.playing.as_ref().is_some_and(|p| !p.paused && !p.ended) {
            ctx.request_repaint_after(TICK);
        }
    }
}

/// The microphone opened for `chat`, or for its `thread`, on the user's click: only for the
/// conversation and the thread on screen (others may have been opened since the click), and one
/// recording at a time.
fn record(audio: &mut dyn Audio, now: &mut SoundUi, s: &mut Session, chat: String, thread: Option<String>) {
    let open = s.talk_chats.open.as_ref() == Some(&chat) && now.on_screen(&chat, thread.as_deref());
    let its_own = thread.is_none() || s.talk_chats.thread.as_ref().map(|t| t.root.to_string()) == thread;
    if now.taking.is_some() || now.in_place(&chat, thread.as_deref()).is_some() || !open || !its_own {
        return;
    }
    (now.wanted, now.refused) = (None, None);
    now.at.clone_from(&thread);
    match audio.record() {
        Ok(()) => {
            now.taking = Some(Taking { chat, thread, ..Default::default() });
            now.to_bar = true;
        }
        Err(t) => now.refused = Some(t.said().to_string()),
    }
}

/// The microphone closed; what was recorded kept where it was said, to be listened to: whether
/// there is any. `why`, when it wasn't by the user's click, is said there, and as a notice when
/// they are elsewhere.
fn finish(audio: &mut dyn Audio, now: &mut SoundUi, s: &mut Session, why: Option<&str>) -> bool {
    let Some(mut take) = now.taking.take() else { return false };
    if now.asking == Some(Voice::Now) {
        now.asking = None;
    }
    if let Some(r) = audio.recording() {
        take.follow(r);
    }
    let here = now.on_screen(&take.chat, take.thread.as_deref());
    now.at.clone_from(&take.thread);
    // Closed before anything was heard: there is nothing to keep.
    let made = if take.ms == 0 {
        audio.discard();
        None
    } else {
        Some(audio.stop())
    };
    match made {
        Some(Ok(path)) => {
            now.numbered = now.numbered.saturating_add(1);
            let Taking { chat, thread, ms, .. } = take;
            now.kept.push(Kept { n: now.numbered, chat, thread, path, ms, why: why.map(str::to_string), ..Default::default() });
            if let Some(why) = why.filter(|_| !here) {
                s.notice(why.to_string(), false);
            }
            true
        }
        Some(Err(t)) if here => {
            now.refused = Some(t.said().to_string());
            false
        }
        Some(Err(t)) => {
            s.notice(t.said().to_string(), true);
            false
        }
        None => false,
    }
}

/// The recording under way, followed; the microphone closed as soon as it is to be: `hide` for a
/// call that begins to ring or a window that can't be seen, `left` for one nobody has used for a
/// while.
fn microphone(audio: &mut dyn Audio, now: &mut SoundUi, s: &mut Session, trouble: &mut Option<Trouble>, hide: bool, left: bool) {
    let heard = audio.recording();
    let Some(take) = now.taking.as_mut() else {
        // Without its bar, no microphone.
        if heard.is_some() {
            audio.discard();
        }
        return;
    };
    take.unseen = take.unseen.saturating_add(1);
    match heard {
        Some(r) => take.follow(r),
        // It may have stopped since the trouble was asked for.
        None => *trouble = trouble.take().or_else(|| audio.take_trouble()),
    }
    let kept = if take.thread.is_some() && !is_left(s, &take.chat, take.thread.as_deref()) {
        tl!("The recording stopped; it is kept in its thread")
    } else {
        tl!("The recording stopped; it is kept in its conversation")
    };
    let on_screen = now.room.as_ref() == Some(&take.chat) && (take.thread.is_none() || now.thread == take.thread);
    if hide || !on_screen || take.unseen > UNSEEN_MAX {
        finish(audio, now, s, Some(kept));
    } else if left {
        finish(audio, now, s, Some(tl!("The recording stopped: Quatrelle wasn't used for a minute")));
    } else if take.ms >= LONGEST {
        finish(audio, now, s, Some(tl!("Recordings stop after 10 minutes")));
    } else if heard.is_none()
        && let Some(t) = trouble.take()
    {
        // It stopped on its own, or never opened: what was recorded until then is kept.
        if !finish(audio, now, s, Some(t.said())) {
            now.refused = Some(t.said().to_string());
        }
    } else if heard.is_none() && take.heard {
        // Without trouble, it was long enough.
        let long = take.ms.saturating_add(1_000) >= LONGEST;
        finish(audio, now, s, Some(if long { tl!("Recordings stop after 10 minutes") } else { kept }));
    }
}

/// Another conversation, another module: the sound stops where it is, and what was asked for this
/// one isn't waited for.
fn leave(audio: &mut dyn Audio, now: &mut SoundUi) {
    audio.pause();
    (now.wanted, now.asking, now.refused) = (None, None, None);
    now.failed.clear();
}

/// The sound played, followed: where it is kept with it, what went wrong said on its player.
fn player(audio: &mut dyn Audio, now: &mut SoundUi, s: &mut Session, trouble: Option<Trouble>) {
    let last = now.playing.take();
    let playing = audio.playing();
    if let Some(p) = &playing
        && let Some(f) = now.fetched.iter_mut().find(|f| f.id == p.id)
    {
        // At its end it is ready to start over.
        f.ms = if p.ended { 0 } else { p.ms };
        f.total = p.total.max(f.total);
    }
    if let Some(t) = trouble {
        match playing.or(last) {
            Some(p) => {
                now.failed.insert(p.id, t.said().to_string());
            }
            None => s.notice(t.said().to_string(), true),
        }
    }
}

/// The sound `id`, there, played from where it was left; never over the microphone.
fn play(audio: &mut dyn Audio, now: &mut SoundUi, id: &str) {
    if now.taking.is_some() {
        return;
    }
    now.failed.remove(id);
    now.wanted = None;
    if audio.playing().is_some_and(|p| p.id == id) {
        return audio.resume();
    }
    let Some(at) = now.fetched.iter().position(|f| f.id == id) else { return };
    // The last used, for `SoundUi::put`.
    let f = now.fetched.remove(at);
    let done = audio.play(id, f.bytes.clone(), f.ms);
    now.fetched.push(f);
    if let Err(t) = done {
        now.failed.insert(id.to_string(), t.said().to_string());
    }
}

/// A message's sound asked for by the user: played when it is there, else fetched first.
fn listen(audio: &mut dyn Audio, now: &mut SoundUi, s: &mut Session, chat: &str, message: String, attachment: String) {
    if now.taking.is_some() || now.room.as_deref() != Some(chat) {
        return;
    }
    // Another conversation's sounds aren't kept with this one's.
    if now.fetched_in.as_deref() != Some(chat) {
        now.fetched.retain(|f| f.id.starts_with('\n'));
        now.waiting.clear();
        now.fetched_in = Some(chat.to_string());
    }
    let id = sound_id(chat, &message, &attachment);
    if now.fetched.iter().any(|f| f.id == id) {
        return play(audio, now, &id);
    }
    audio.pause();
    now.failed.remove(&id);
    match engine::listen(s, &json!({"chat": chat, "message": message, "attachment": attachment})) {
        Ok(_) => {
            now.waiting.retain(|w| w.id != id);
            now.wanted = Some(id.clone());
            now.waiting.push(Waited { id, message, attachment });
        }
        Err(e) => {
            log::info!("talk.listen: {e}");
            now.failed.insert(id, file_why_text(&e.to_string()));
        }
    }
}

/// A sound fetched: played when it is the one the user waits for. One nobody waits for any more
/// is let go.
fn arrived(audio: &mut dyn Audio, now: &mut SoundUi, h: TalkHeard) {
    let Some(at) = now.waiting.iter().position(|w| w.message == h.message && w.attachment == h.attachment) else { return };
    let id = now.waiting.remove(at).id;
    match h.result {
        Ok(bytes) => {
            now.put(id.clone(), bytes.into());
            if now.wanted.as_ref() == Some(&id) {
                play(audio, now, &id);
            }
        }
        Err(why) => {
            log::info!("a sound couldn't be had: {why}");
            now.failed.insert(id, file_why_text(&why));
        }
    }
}

/// A recording's bytes; none when it can't be read or isn't one that could be sent.
fn recorded(path: &std::path::Path) -> Option<std::sync::Arc<[u8]>> {
    let fits = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= VOICE_MAX);
    fits.then(|| std::fs::read(path).ok()).flatten().map(Into::into)
}

/// The recording number `n` no longer kept; its file deleted when the user let it go (once sent, the
/// engine does).
fn let_go(audio: &mut dyn Audio, now: &mut SoundUi, n: u64, delete: bool) {
    let Some(at) = now.kept.iter().position(|k| k.n == n) else { return };
    let gone = now.kept.remove(at);
    let id = kept_id(n);
    if audio.playing().is_some_and(|p| p.id == id) {
        audio.pause();
    }
    now.fetched.retain(|f| f.id != id);
    now.failed.remove(&id);
    if delete && let Err(e) = std::fs::remove_file(&gone.path) {
        log::warn!("a recording let go couldn't be deleted: {e}");
    }
}

/// The recording number `n` sent (`talk.sendVoice`), with the message it answers; refused, it stays
/// and says why.
fn send(audio: &mut dyn Audio, c: &mut ConversationsUi, s: &mut Session, n: u64) {
    let now = &mut c.sound;
    let Some(k) = now.kept.iter_mut().find(|k| k.n == n && k.stage != Stage::Sending) else { return };
    // Where it was said, or nowhere: its thread closed since the click, it waits there.
    let on_screen = now.room.as_ref() == Some(&k.chat) && (k.thread.is_none() || now.thread == k.thread);
    if !on_screen {
        return;
    }
    if audio.playing().is_some_and(|p| p.id == kept_id(n)) {
        audio.pause();
    }
    if k.stage == Stage::Ready {
        // The quote over its bar, the thread's or the conversation's.
        let reading = match &k.thread {
            None => Some(&mut c.reading),
            Some(root) => Some(&mut c.threads.reading).filter(|r| r.place == thread_place(root)),
        };
        k.reply_to = reading.and_then(|r| r.replying.take_if(|(chat, _)| *chat == k.chat)).map(|(_, message)| message);
        now.at.clone_from(&k.thread);
        now.to_box = true;
    }
    let mut params = json!({"chat": k.chat, "path": k.path.to_string_lossy()});
    if let Some(thread) = &k.thread {
        params["thread"] = json!(thread);
    }
    if let Some(message) = &k.reply_to {
        params["replyTo"] = json!(message);
    }
    if c.sendings.quiet(&k.chat) {
        params["silent"] = json!(true);
    }
    match engine::send_recording(s, &params) {
        Ok(v) => (k.stage, k.ask) = (Stage::Sending, v.get("ask").and_then(Value::as_u64)),
        Err(e) => {
            log::info!("talk.sendVoice: {e}");
            k.stage = failed(&e.to_string());
        }
    }
}

/// Why a recording wasn't sent, said under it: nothing more when there is nothing to add.
fn failed(why: &str) -> Stage {
    let said = file_why_text(why);
    Stage::Failed((why != VOICE_KEPT && said != tl!("The file couldn't be sent or saved: try again later")).then_some(said))
}

/// How a recording sent went: no longer kept once the server has it, else kept to be sent again,
/// which is said when its conversation, or its thread, isn't the one on screen. An earlier try than the last may
/// have gone after all (its account had stopped meanwhile): the server has it all the same.
fn went(audio: &mut dyn Audio, now: &mut SoundUi, s: &mut Session, sent: TalkVoiceSent) {
    let it = |k: &Kept| k.ask == Some(sent.ask) || (sent.error.is_none() && k.path == std::path::Path::new(&sent.path));
    let Some(k) = now.kept.iter_mut().find(|k| k.chat == sent.chat && it(k)) else { return };
    let n = k.n;
    match sent.error {
        None => let_go(audio, now, n, false),
        Some(why) => {
            log::info!("a voice message wasn't sent: {why}");
            k.stage = failed(&why);
            if now.room.as_ref() != Some(&sent.chat) || (k.thread.is_some() && now.thread != k.thread) {
                let place = place_name(s, &k.chat, k.thread.as_deref());
                let said = tl!(VOICE_KEPT);
                s.notice(place.map_or_else(|| said.to_string(), |place| format!("{place}: {said}")), true);
            }
        }
    }
}
