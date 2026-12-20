// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Scheduling a meeting: the rooms to pick from (Outlook's Room Finder) and when people and
//! rooms are busy (its Scheduling Assistant). An Exchange or Microsoft 365 account asks its
//! server ([`Job::GetRooms`], [`Job::GetAvailability`], answered by events while the form stays
//! responsive), and so does an account whose calendars are on a CalDAV server for its rooms and
//! equipment; every other account is answered at once from the calendars kept here. What was
//! asked is kept, so the form draws from it frame after frame and asks once per window.

use quatrelle_model::ical::{self, CalEvent};
use quatrelle_model::pim::work_hours::WorkHours;
use quatrelle_model::pim::{StoredEvent, shared_calendar_id, shared_calendar_owner};
use quatrelle_model::scheduling::{
    Availability, BusyKind, BusySlot, MAX_PEOPLE, MAX_ROOMS, MAX_SLOTS, MAX_WINDOW, REFUSAL_MAX, Room, RoomList, is_rooms_group, lists_kept,
    merge_slots, rooms_kept, short_line, within_window,
};

use super::mailboxes::people::{ROOMS_EVERY, ROOMS_RETRY};
use super::*;

mod next_free;
pub use next_free::{NEXT_FREE_DAYS, NextFree};
mod schedule;
pub use schedule::{Lane, RowSource, SCHEDULE_DAYS_MAX, SCHEDULE_ROWS_MAX, SCHEDULE_WAIT, ScheduleRow, busy_kind};

/// Something asked of the server: on its way, here, or refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fetched<T> {
    Loading,
    Ready(T),
    Failed(String),
}

impl<T> Fetched<T> {
    /// Its name in commands' answers.
    pub fn state(&self) -> &'static str {
        match self {
            Fetched::Loading => "loading",
            Fetched::Ready(_) => "ready",
            Fetched::Failed(_) => "failed",
        }
    }
}

/// The rooms an account offers: the server's lists and their rooms, with those the calendar
/// knows after them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoomFinder {
    pub lists: Vec<RoomList>,
    pub rooms: Vec<Room>,
    /// The server offered no room lists (none set up, or no server): the rooms are those the
    /// calendar knows.
    pub from_calendar: bool,
}

/// Free/busy windows kept at most; past that they're all let go (asked again as needed).
const FREE_BUSY_MAX: usize = 400;

fn key(account: &str, email: &str, from: i64, to: i64) -> (String, String, i64, i64) {
    (account.to_string(), email.trim().to_ascii_lowercase(), from, to)
}

impl Session {
    /// Whether an account's server offers rooms and free/busy (Exchange, Microsoft 365).
    pub fn server_schedules(&self, account: &str) -> bool {
        self.account(account).is_some_and(|a| !a.is_local() && (a.config.ews.is_some() || a.config.graph.is_some()))
    }

    /// Whether an account's calendars are on a CalDAV server, found already, which may list its
    /// rooms and equipment (a password account's: Exchange and OAuth sign-ins have their own way,
    /// Google's none).
    pub fn dav_lists_rooms(&self, account: &str) -> bool {
        self.account(account).is_some_and(|a| {
            let c = &a.config;
            !a.is_local() && c.ews.is_none() && c.graph.is_none() && c.oauth.is_none() && !quatrelle_model::google_mailbox(&c.imap.host, &c.smtp.host)
        }) && self.pim.get(account).is_some_and(|p| p.caldav_home.as_deref().is_some_and(|h| !h.is_empty()))
    }

    /// Whether an account's server is asked for its rooms: Exchange's and Microsoft 365's room
    /// lists, or a CalDAV server's rooms and equipment.
    pub fn server_lists_rooms(&self, account: &str) -> bool {
        self.server_schedules(account) || self.dav_lists_rooms(account)
    }

    /// The rooms an account knows from its calendars alone: the mailboxes of the calendars
    /// Outlook keeps in its rooms group ("Rooms", or "Salles" in a French Outlook), and every
    /// room or resource booked in a meeting kept here. What a server with no room lists set up
    /// still has to offer.
    pub fn calendar_rooms(&self, account: &str) -> Vec<Room> {
        let Some(p) = self.pim.get(account) else { return Vec::new() };
        let mut out: Vec<Room> = Vec::new();
        let mut add = |email: &str, name: &str| {
            let email = email.trim().to_ascii_lowercase();
            if email.contains('@') && !out.iter().any(|r| r.email == email) && out.len() < MAX_ROOMS {
                let name = if name.trim().is_empty() { email.clone() } else { name.trim().to_string() };
                out.push(Room { email, name, ..Default::default() });
            }
        };
        for c in p.calendars.iter().filter(|c| is_rooms_group(&c.group)) {
            if let Some(email) = shared_calendar_owner(&c.id) {
                add(email, &c.name);
            }
        }
        for a in p.events.iter().flat_map(|e| e.event.attendees.iter()).filter(|a| a.is_resource()) {
            add(&a.email, &a.name);
        }
        out.sort_by_cached_key(|r| r.name.to_lowercase());
        out
    }

    /// What's known of an account's rooms.
    pub fn rooms_now(&self, account: &str) -> Option<&Fetched<RoomFinder>> {
        self.rooms.get(account)
    }

    /// Ask for an account's rooms (`refresh`: again): the server's, with the calendar's after
    /// them once they come; an account with no server for it has the calendar's at once, and
    /// they are its room set too (what tells a room from a person in every field).
    pub fn request_rooms(&mut self, account: &str, refresh: bool) -> CmdResult {
        if self.account(account).is_none() {
            return Err(CmdError::Params(format!("no account `{account}`")));
        }
        if refresh || !self.rooms.contains_key(account) {
            if self.server_lists_rooms(account) {
                self.rooms.insert(account.to_string(), Fetched::Loading);
                self.ask_rooms(account);
            } else {
                let rooms = self.calendar_rooms(account);
                self.set_room_set(account, &rooms, false);
                self.rooms.insert(account.to_string(), Fetched::Ready(RoomFinder { lists: Vec::new(), rooms, from_calendar: true }));
            }
        }
        Ok(self.rooms_json(account))
    }

    /// Ask the room lists of the accounts that are online and haven't been asked for a day (or,
    /// after a failure, for ten minutes): they tell rooms from people. Quiet: a Room Finder that
    /// holds rooms stays as it is while they come.
    pub(crate) fn refresh_rooms_due(&mut self) {
        if self.prefs.work_offline {
            return;
        }
        let now = self.clock.now;
        let due: Vec<String> = self
            .accounts
            .iter()
            .filter(|a| matches!(a.status, SyncStatus::Online { .. } | SyncStatus::Syncing { .. }) && self.server_lists_rooms(&a.config.id))
            .filter(|a| match self.people.rooms_asked.get(&a.config.id) {
                None => true,
                Some(&(at, failed)) => now.saturating_sub(at) >= if failed { ROOMS_RETRY } else { ROOMS_EVERY },
            })
            .map(|a| a.config.id.clone())
            .collect();
        for account in due {
            self.people.rooms_asked.insert(account.clone(), (now, false));
            if !self.rooms.contains_key(&account) {
                self.rooms.insert(account.clone(), Fetched::Loading);
            }
            self.ask_rooms(&account);
        }
    }

    fn rooms_json(&self, account: &str) -> Value {
        let mut v = serde_json::json!({"account": account, "state": self.rooms.get(account).map_or("none", Fetched::state)});
        match self.rooms.get(account) {
            Some(Fetched::Failed(e)) => v["error"] = serde_json::json!(e),
            Some(Fetched::Ready(f)) => {
                v["fromCalendar"] = serde_json::json!(f.from_calendar);
                v["lists"] = serde_json::json!(f.lists.iter().map(|l| serde_json::json!({"name": l.name, "email": l.email})).collect::<Vec<_>>());
                v["rooms"] = serde_json::json!(
                    f.rooms
                        .iter()
                        .map(|r| serde_json::json!({"name": r.name, "email": r.email, "list": r.list, "equipment": r.equipment}))
                        .collect::<Vec<_>>()
                );
            }
            _ => {}
        }
        v
    }

    /// The server's answer about rooms, the calendar's added after them: a server with no
    /// lists set up (or one that refused) still offers what the calendar knows. What it gave is
    /// kept as any server's answer is: capped, each room once, with an address that is one.
    pub(crate) fn rooms_answered(&mut self, account: &str, lists: Vec<RoomList>, rooms: Vec<Room>, error: Option<String>) {
        // An answer for an account removed meanwhile.
        if self.account(account).is_none() {
            return;
        }
        let (lists, mut rooms) = (lists_kept(lists), rooms_kept(rooms));
        let error = error.map(|e| short_line(&e, REFUSAL_MAX));
        let failed = error.is_some() && rooms.is_empty();
        self.people.rooms_out.remove(account);
        self.people.rooms_asked.insert(account.to_string(), (self.clock.now, failed));
        let known = self.calendar_rooms(account);
        // A failed ask never touches a room set the server gave: rooms stay rooms.
        let keep_set = failed && self.people.rooms_from_server.contains(account);
        if failed {
            // The server's text is not logged: it can carry names.
            log::info!("{account}: rooms from the server failed; {} the calendar knows", known.len());
            // A Room Finder holding the server's rooms keeps them too.
            if matches!(self.rooms.get(account), Some(Fetched::Ready(f)) if !f.from_calendar) {
                return;
            }
            if known.is_empty() {
                // Nothing known: refused, unless a Room Finder already holds something.
                if !matches!(self.rooms.get(account), Some(Fetched::Ready(_))) {
                    self.rooms.insert(account.to_string(), Fetched::Failed(error.unwrap_or_default()));
                }
                return;
            }
        }
        let from_calendar = rooms.is_empty();
        for r in known {
            if !rooms.iter().any(|x| x.email == r.email) && rooms.len() < MAX_ROOMS {
                rooms.push(r);
            }
        }
        if !keep_set {
            self.set_room_set(account, &rooms, !from_calendar);
        }
        self.rooms.insert(account.to_string(), Fetched::Ready(RoomFinder { lists, rooms, from_calendar }));
    }

    /// What's known of when someone (or a room) is busy over a window.
    pub fn availability_now(&self, account: &str, email: &str, from: i64, to: i64) -> Option<&Fetched<Availability>> {
        self.free_busy.get(&key(account, email, from, to))
    }

    /// When `email` works, as their server gave it with their free/busy time: from the latest
    /// window answered that said it.
    pub fn work_of(&self, account: &str, email: &str) -> Option<&WorkHours> {
        let email = email.trim().to_ascii_lowercase();
        self.free_busy
            .iter()
            .filter(|(k, _)| k.0 == account && k.1 == email)
            .filter_map(|(k, v)| match v {
                Fetched::Ready(a) => a.work.as_ref().map(|w| ((k.2, k.3), w)),
                _ => None,
            })
            .max_by_key(|(window, _)| *window)
            .map(|(_, w)| w)
    }

    /// Where someone works between `from` and `to`: a colleague's hours when their server gave
    /// them, else the user's own.
    pub fn person_work_spans(&self, account: &str, email: &str, from: i64, to: i64) -> Vec<(i64, i64)> {
        match self.work_of(account, email) {
            Some(hours) => hours.spans(from, to),
            None => self.work_spans(from, to),
        }
    }

    /// Ask when these people and rooms are busy between `from` and `to`: once per window
    /// (`refresh`: again); what's known already answers at once, as does an account with no
    /// server for it, from the calendars kept here.
    pub fn request_availability(&mut self, account: &str, emails: &[String], from: i64, to: i64, refresh: bool) -> CmdResult {
        if self.account(account).is_none() {
            return Err(CmdError::Params(format!("no account `{account}`")));
        }
        if to <= from {
            return Err(CmdError::Params("the window ends before it starts".into()));
        }
        if to - from > MAX_WINDOW {
            return Err(CmdError::Params("availability is read two months at a time at most".into()));
        }
        let mut emails: Vec<String> = emails.iter().map(|e| e.trim().to_ascii_lowercase()).filter(|e| e.contains('@') && e.len() < 320).collect();
        emails.dedup();
        emails.truncate(MAX_PEOPLE);
        if emails.is_empty() {
            return Err(CmdError::Params("`emails` is needed: whose availability".into()));
        }
        let wanted: Vec<String> = emails.iter().filter(|e| refresh || !self.free_busy.contains_key(&key(account, e, from, to))).cloned().collect();
        if !wanted.is_empty() {
            if self.free_busy.len() + wanted.len() > FREE_BUSY_MAX {
                self.free_busy.clear();
                self.free_busy_asked.clear();
            }
            if self.server_schedules(account) {
                for e in &wanted {
                    self.free_busy.insert(key(account, e, from, to), Fetched::Loading);
                    self.free_busy_asked.insert(key(account, e, from, to), self.clock.now);
                }
                self.jobs.push(Job::GetAvailability { account: account.to_string(), emails: wanted, from, to });
            } else {
                // Other people's calendars, set aside away from the calendar: read for this.
                let aside = self.set_aside(account);
                for e in &wanted {
                    let a = self.local_availability(account, e, from, to, &aside);
                    self.free_busy.insert(key(account, e, from, to), Fetched::Ready(a));
                }
            }
        }
        let people: Vec<Value> = emails.iter().map(|e| self.availability_json(account, e, from, to)).collect();
        Ok(serde_json::json!({"account": account, "from": from, "to": to, "people": people}))
    }

    fn availability_json(&self, account: &str, email: &str, from: i64, to: i64) -> Value {
        let known = self.free_busy.get(&key(account, email, from, to));
        let mut v = serde_json::json!({"email": email, "state": known.map_or("none", Fetched::state)});
        match known {
            Some(Fetched::Failed(e)) => v["error"] = serde_json::json!(e),
            Some(Fetched::Ready(a)) => {
                if let Some(e) = &a.error {
                    v["error"] = serde_json::json!(e);
                }
                v["busy"] = serde_json::json!(
                    a.slots
                        .iter()
                        .map(|s| serde_json::json!({"start": s.start, "end": s.end, "kind": s.kind.code(), "subject": s.subject}))
                        .collect::<Vec<_>>()
                );
            }
            _ => {}
        }
        v
    }

    /// The server's answer about a window: each address it names that was asked about takes
    /// its entry, its stretches kept within the window ([`within_window`]); one never asked
    /// about (or forgotten since: asked again as needed) is let go, so a server can't fill the
    /// memory. Those it doesn't name are left as they are: two requests can be out for one
    /// window (a guest added while the first is on its way), each answered on its own. An
    /// answer that names no one and failed fails everyone still waiting on the window.
    pub(crate) fn availability_answered(&mut self, account: &str, from: i64, to: i64, people: Vec<Availability>, error: Option<String>) {
        let error = error.map(|e| short_line(&e, REFUSAL_MAX));
        if people.is_empty() {
            let Some(e) = error else { return };
            let waiting: Vec<(String, String, i64, i64)> = self
                .free_busy
                .iter()
                .filter(|(k, v)| k.0 == account && k.2 == from && k.3 == to && matches!(v, Fetched::Loading))
                .map(|(k, _)| k.clone())
                .collect();
            for k in waiting {
                self.free_busy_asked.remove(&k);
                self.free_busy.insert(k, Fetched::Failed(e.clone()));
            }
            return;
        }
        for p in people.into_iter().take(MAX_PEOPLE) {
            let k = key(account, &p.email, from, to);
            if !p.email.contains('@') || !self.free_busy.contains_key(&k) {
                continue;
            }
            self.free_busy_asked.remove(&k);
            let p = within_window(p, from, to);
            let v = match (&p.error, &error) {
                // Refused as a whole: a failure, to be asked again on purpose.
                (Some(_), Some(e)) => Fetched::Failed(e.clone()),
                _ => Fetched::Ready(p),
            };
            self.free_busy.insert(k, v);
        }
    }

    /// When someone is busy, from the calendars kept here: the account's own calendars for
    /// their owner, the calendar opened by their address for anyone else (a room's, a
    /// colleague's), and nothing for someone whose calendar isn't here.
    fn local_availability(&self, account: &str, email: &str, from: i64, to: i64, aside: &[StoredEvent]) -> Availability {
        let none = |why: &str| Availability { email: email.to_string(), slots: Vec::new(), error: Some(why.to_string()), ..Default::default() };
        let Some(p) = self.pim.get(account) else { return none("no calendar on this computer") };
        let mine = self.account(account).is_some_and(|a| a.config.email.eq_ignore_ascii_case(email) || a.config.username.eq_ignore_ascii_case(email));
        let theirs = shared_calendar_id(email);
        let calendars: Vec<&str> = p
            .calendars
            .iter()
            .filter(|c| if mine { shared_calendar_owner(&c.id).is_none() && !c.id.starts_with("public:") } else { c.id == theirs })
            .map(|c| c.id.as_str())
            .collect();
        if calendars.is_empty() {
            return none("their calendar isn't on this computer");
        }
        let events: Vec<CalEvent> =
            p.events.iter().chain(aside).filter(|e| calendars.contains(&e.calendar.as_str())).map(|e| e.event.clone()).collect();
        let mut slots = Vec::new();
        for o in ical::occurrences(&events, from - 86_400, to + 86_400) {
            let Some(e) = events.get(o.event) else { continue };
            if e.status.eq_ignore_ascii_case("CANCELLED") {
                continue;
            }
            let (start, end) = if e.all_day { (self.clock.utc(o.start), self.clock.utc(o.end)) } else { (o.start, o.end) };
            if start >= to || end <= from {
                continue;
            }
            // Their own answer to a meeting: declined takes no time, tentative shows as such.
            let answer = e.attendees.iter().find(|a| a.email.eq_ignore_ascii_case(email)).map(|a| a.partstat.as_str()).unwrap_or("");
            if answer == "DECLINED" {
                continue;
            }
            // And how it shows (Outlook's Show As): free time isn't taken.
            let kind = match e.show_as {
                ical::ShowAs::Free => continue,
                ical::ShowAs::OutOfOffice => BusyKind::OutOfOffice,
                ical::ShowAs::WorkingElsewhere => BusyKind::WorkingElsewhere,
                _ if e.show_as == ical::ShowAs::Tentative || e.status.eq_ignore_ascii_case("TENTATIVE") || answer == "TENTATIVE" => {
                    BusyKind::Tentative
                }
                _ => BusyKind::Busy,
            };
            slots.push(BusySlot { start, end, kind, subject: e.summary.clone() });
            if slots.len() >= MAX_SLOTS {
                break;
            }
        }
        Availability { email: email.to_string(), slots: merge_slots(slots), error: None, ..Default::default() }
    }
}
