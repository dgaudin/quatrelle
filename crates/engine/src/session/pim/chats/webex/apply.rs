// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the Webex worker reports. An event of another start than the last (`run`) is let go: a worker
//! that is ending, or one started before, still says what it had to. But the answer to one thing asked (a
//! conversation begun, a search, a file, an image) names what it answers: given under a start before this one, the
//! person the same, it is taken, or what waits for it would without end.
//!
//! The rows and the members are bounded again as they come in: by count, their ids and links checked,
//! their names on one line. A list said whole but empty takes nothing away: the worker says itself which
//! space is gone.

use std::collections::HashSet;

use quatrelle_model::pim::teams::{LOCAL_MAX, Member, NotCreated, OUTBOX_MAX, PEOPLE_FOUND, Person, one_line};
use quatrelle_model::pim::webex::{Event, First, MAX_SPACE_MEMBERS, MAX_SPACES, app_link_ok, webex_address_ok, webex_id_ok};

use super::*;

/// A row as it is kept; none for one whose id can't be a space's.
fn bounded(r: ChatRow) -> Option<ChatRow> {
    webex_id_ok(&r.id).then(|| ChatRow {
        name: one_line(&r.name),
        last_line: one_line(&r.last_line),
        person: r.person.filter(|p| webex_id_ok(p)),
        link: r.link.filter(|l| app_link_ok(l)),
        // Webex has neither: a row that said so would be shown nowhere.
        hidden: false,
        archived: false,
        ..r
    })
}

impl Session {
    /// An event of the worker's start `run`.
    pub fn webex_apply(&mut self, run: u64, event: Event) {
        self.stir();
        let c = &self.webex_chats;
        let answers = matches!(event, Event::Started { .. } | Event::People { .. } | Event::File { .. } | Event::Preview { .. });
        if c.running.is_none() || !(run == c.run || answers && (c.first_run..c.run).contains(&run)) {
            return;
        }
        match event {
            Event::Status { status, again } => self.webex_status(status, again),
            Event::Chats { rows, whole } => self.webex_rows(rows, whole),
            Event::Kept { chats } => self.webex_kept(chats),
            Event::Gone { chat } => self.webex_gone_from(&chat),
            Event::Opened { chat, members, may_write } => self.webex_opened(&chat, members, may_write),
            Event::Messages { chat, messages, fresh, older } => self.webex_messages(&chat, messages, fresh, older),
            Event::Changed { chat, messages } => self.webex_changed(&chat, messages),
            Event::Outbox { outgoing, firsts } => self.webex_outbox(outgoing, firsts),
            Event::News { news } => self.webex_news(news),
            Event::People { ask, people, failed } => self.webex_found(ask, people, failed),
            Event::Started { local, result } => self.webex_started(&local, result),
            Event::File { chat, message, attachment, outcome } => self.webex_file(&chat, &message, &attachment, outcome),
            Event::Preview { chat, attachment, answer } => self.webex_previewed(chat, attachment, answer),
        }
    }

    fn webex_status(&mut self, status: Status, again: Option<i64>) {
        let c = &mut self.webex_chats;
        if status == Status::UpToDate && c.status != Status::UpToDate {
            // The page asked for while Webex couldn't be reached may be asked for again.
            c.reading.asked_before = None;
        }
        if status == Status::UpToDate {
            c.previews.again(|_| true);
        }
        (c.status, c.again) = (status, again);
    }

    fn webex_rows(&mut self, rows: Vec<ChatRow>, whole: bool) {
        let now = self.clock.now;
        // The last word on each.
        let given: HashMap<String, ChatRow> = rows.into_iter().filter_map(bounded).map(|r| (r.id.clone(), r)).collect();
        if given.is_empty() {
            return;
        }
        let c = &mut self.webex_chats;
        let gone: Vec<String> = c.rows.iter().filter(|r| whole && !given.contains_key(&r.id)).map(|r| r.id.clone()).collect();
        c.rows.retain(|r| !given.contains_key(&r.id));
        c.rows.extend(given.into_values());
        self.webex_drop(&gone);
        let c = &mut self.webex_chats;
        c.arrange(now);
        c.rows.truncate(MAX_SPACES);
        // One that is listed now has its own back.
        c.remake_outgoing();
        // A message counted after it was shown is read all the same.
        self.webex_came_on_screen();
    }

    fn webex_gone_from(&mut self, chat: &str) {
        self.webex_drop(&[chat.to_string()]);
    }

    /// The spaces `gone`: their rows, what was kept of them, their news waiting; the open one is closed.
    fn webex_drop(&mut self, gone: &[String]) {
        let ids: HashSet<&str> = gone.iter().map(String::as_str).collect();
        let c = &mut self.webex_chats;
        c.rows.retain(|r| !ids.contains(r.id.as_str()));
        for chat in &ids {
            c.keeping.forget(chat);
            c.announcer.forget(chat);
            c.writing.forget(chat);
        }
        c.outgoing_changed();
        if c.open.as_deref().is_some_and(|o| ids.contains(o)) {
            self.webex_show(None);
        }
    }

    fn webex_opened(&mut self, chat: &str, members: Vec<Member>, may_write: MayWrite) {
        let c = &mut self.webex_chats;
        if c.open.as_deref() != Some(chat) {
            return;
        }
        let known = members.into_iter().filter(|m| webex_id_ok(&m.user_id)).take(MAX_SPACE_MEMBERS);
        c.members = known.map(|m| Member { name: one_line(&m.name), address: one_line(&m.address), ..m }).collect();
        c.may_write = may_write;
    }

    /// Everything going out: the open space's is shown, the messages of every space counted.
    fn webex_outbox(&mut self, outgoing: Vec<Outgoing>, firsts: Vec<First>) {
        let known = |local: &str| (1..=LOCAL_MAX).contains(&local.len());
        // What the worker keeps, and what it didn't take, which it tells after.
        let most = OUTBOX_MAX.saturating_mul(2);
        let said = outgoing.into_iter().filter(|o| known(&o.local)).take(most).collect();
        let whom = |f: First| First { name: one_line(&f.name), address: Some(f.address).filter(|a| webex_address_ok(a)).unwrap_or_default(), ..f };
        let r = &mut self.webex_chats.reading;
        (r.firsts, r.told_outbox) = (firsts.into_iter().filter(|f| known(&f.local)).take(most).map(whom).collect(), true);
        if self.prefs.webex_chat.waiting != 0 {
            self.prefs.webex_chat.waiting = 0;
        }
        self.webex_outbox_said(said);
    }

    /// What the directory found, for the ask still waited for: the window's, or an agent's, which isn't
    /// shown.
    fn webex_found(&mut self, ask: u64, people: Vec<Person>, failed: bool) {
        let me = &self.prefs.webex_chat.me.id;
        let c = &mut self.webex_chats;
        let agents = c.starts.agent_answered(ask);
        let window = c.found.as_mut().filter(|f| f.waiting && f.ask == ask);
        if window.is_none() && !agents {
            return;
        }
        let others = people.into_iter().filter(|p| webex_id_ok(&p.id) && p.id != *me).take(PEOPLE_FOUND);
        let people: Vec<Person> = others.map(|p| Person { name: one_line(&p.name), address: one_line(&p.address), ..p }).collect();
        c.starts.remember(&people);
        if let Some(f) = window {
            (f.people, f.failed, f.waiting) = (people, failed, false);
        }
    }

    /// The first message of a new conversation went, or didn't.
    fn webex_started(&mut self, local: &str, result: Result<String, NotCreated>) {
        let c = &mut self.webex_chats;
        if !matches!(&c.starting, Some(WebexStarting::Waiting { local: l }) if l == local) {
            return;
        }
        c.starting = match result {
            Ok(chat) if webex_id_ok(&chat) => {
                c.reading.started = Some(chat);
                None
            }
            // It went, to a space that can't be named: nothing says it may be written again.
            Ok(_) => Some(WebexStarting::Failed { why: NotCreated::Unconfirmed }),
            Err(why) => Some(WebexStarting::Failed { why }),
        };
    }
}
