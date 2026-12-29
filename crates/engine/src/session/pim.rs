// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Calendar and People: each account's events and contacts, kept in its cache (`pim.json`).
//! Accounts whose server offers CalDAV / CardDAV sync them (see `net::dav`); the others, and the
//! sample mailbox, keep a calendar and an address book on this computer.

use quatrelle_model::dates::{civil_from_days, days_from_civil};
use quatrelle_model::ical::{self, CalEvent};
use quatrelle_model::pim::{LOCAL, Pim, StoredCard, StoredEvent, Tombstone, is_todo_task, kept_with_own, todo_task_list};
use quatrelle_model::vcard::Card;

use super::*;

pub use quatrelle_model::pim::PIM_DOC;

mod calendars;
mod chats;
mod conflicts;
mod deleting;
mod files;
mod find;
mod moving;
mod notes;
mod opened;
mod parking;
pub(crate) mod people;
mod reminders;
mod syncing;
mod tasks;
pub(crate) mod web;
mod webex;

pub(crate) use calendars::WorkSync;
pub use calendars::{
    CALENDAR_COPY_MAX, CALENDAR_MAIL_DAYS, CALENDAR_MAIL_EVENTS, CalendarRefusal, CalendarWay, CopyRefusal, GroupRefusal, MailedDays,
    NextcloudAccount, NextcloudState, PALETTE_COLOR, PALETTE_COLORS, RemovalRefusal, SOMEONE_ELSES_ERRORS, TALK_ASKS_MAX, TalkAsk, TalkState,
};
pub(crate) use chats::Created;
pub(crate) use chats::TeamsPrivately;
pub(crate) use chats::WebexWantedFile;
pub(crate) use chats::default_settings as default_teams_settings;
#[cfg(test)]
pub(crate) use chats::row_scans as teams_row_scans;
pub use chats::{
    ActionGroup, AgentTalk, AgentTalkDoes, AgentTalkField, AgentTalkSaid, Announced, ChatAction, ChatActionId, ChatMembers, ChatService, Groups,
    IDLE_AWAY_SECS, OpenThread, PICTURE_BYTES_MAX, PICTURES_MAX, PRESENCE_MAX, PollMaking, Polls, PrivateReply, RingChange, Settling, ShownReaction,
    TALK_INVITATIONS_MAX, TALK_KNOWN_MAX, TALK_NEEDS_NETWORK, TALK_NO_CHAT, TALK_ONLY_ONE, TALK_SEARCH_AGAIN, TALK_TOO_LONG, TEAMS_ATTACH_AGAIN,
    TEAMS_FILES_KEPT, TEAMS_FILES_STAY, TEAMS_HITS_MAX, TEAMS_LEAVE_MISSING, TEAMS_LEAVE_NEEDS, TEAMS_LEFT, TEAMS_LOCAL_REFUSALS,
    TEAMS_MAY_BE_IN_TEAMS, TEAMS_MEETING_ASKS_MAX, TEAMS_NEEDS_NETWORK, TEAMS_NO_CALL, TEAMS_NOTHING_LEFT, TEAMS_PEOPLE_KEPT, TEAMS_RANGES_MAX,
    TEAMS_STRANGER, TEAMS_TOO_LONG, TEAMS_TOO_MANY, TEAMS_TOO_MANY_DOWNLOADS, TEAMS_TOO_MANY_FILES, TalkBegun, TalkChats, TalkEntering, TalkFollowed,
    TalkFoundPeople, TalkHeard, TalkLaterLeft, TalkLaters, TalkListed, TalkMembers, TalkNoted, TalkParcel, TalkParcelLeft, TalkRing, TalkSaved,
    TalkSavedHow, TalkSearch, TalkSearchGroup, TalkShared, TalkSharedList, TalkStarted, TalkStarting, TalkUnsent, TalkVoiceSent, TeamsAnnouncement,
    TeamsAuto, TeamsAutoAsk, TeamsCreating, TeamsCreation, TeamsFileState, TeamsFound, TeamsMeetingAsk, TeamsMeetingPath, TeamsMeetingsState,
    TeamsOpen, TeamsOutsider, TeamsOutsiders, TeamsPage, TeamsPeople, TeamsSaved, TeamsSettling, TeamsState, bounded_status, chat_change_in,
    teams_could_run, teams_open,
};
pub use chats::{
    WEBEX_MAY_BE_THERE, WEBEX_MODERATORS, WEBEX_NEEDS_NETWORK, WEBEX_TEN_EDITS, WEBEX_TOO_LONG, WebexChats, WebexFound, WebexNewSend, WebexStarting,
};
pub use conflicts::{CONFLICTS, ConflictWords, SYNC_ISSUES};
pub(crate) use deleting::{hold_unsent, written_quietly};
pub use files::FilesComing;
pub use find::{EVENT_HITS_MAX, EventHit, EventWhen};
pub use notes::NoteRef;
pub(crate) use opened::FromFile;
pub use opened::{ContactsCsv, ContactsVcf, FileInto, MAX_CONTACTS_FILE, MAX_FILE_CARDS, MAX_FILE_EVENTS, contacts_file_refusals};
pub use people::named::is_contact_ref;
pub(crate) use people::named::{account_of_ref, by_uid, card_ref, named_in};
use people::photos::own_key;
pub use people::{
    BookRefusal, BookServer, FlagChange, GROUPS_BOOK, GroupChange, GroupNews, GroupPeople, GroupRow, KeptGroup, MAX_CONTACT_FLAGS, MAX_GROUP_NAME,
    MAX_GROUP_NOTE, Person, PersonRef, SEVERAL_CONTACTS, SEVERAL_GROUPS,
};
#[cfg(test)]
pub(crate) use reminders::chat_reminder_key;
pub(crate) use reminders::is_chat_key;
pub use reminders::{ChatReminder, DueReminder};
pub(crate) use tasks::apply_change;
pub use tasks::{
    CATEGORY_HEADINGS_MAX, DAILY_TASKS_MAX, DAYS_ALONE, EXCHANGE_SKIPS, FlaggedMail, LIST_READ_ONLY, LinkWork, STEP_DEPTH_MAX, TASK_FOLDS_MAX,
    TASK_HEADINGS, TASK_MESSAGE_GONE, TODO_COUNTS_FROM_DUE, TODO_DOESNT_KEEP, TaskAt, TaskChange, TaskHeading, TaskKeeps, TaskLine, TaskList,
    TaskListRefusal, TaskListServer, TaskRef, TodoRef, due_by_day,
};
pub(crate) use tasks::{DiskScan, LinkLook};
pub use webex::{WebexAsk, WebexState};

/// The part of the app on screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Module {
    #[default]
    Mail,
    Calendar,
    People,
    /// Outlook's Notes.
    Notes,
    /// Outlook's Tasks.
    Tasks,
    /// Teams chats: shown only while Teams is on and signed in (else Mail is).
    Conversations,
    /// Nextcloud Talk's conversations: shown while an account is signed in to a Nextcloud server.
    Talk,
    /// Webex's spaces: shown while its chat is on and allowed (File › Options › Webex).
    Webex,
}

/// How much of the calendar is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CalMode {
    Day,
    /// Monday to Friday (Outlook's Work Week).
    WorkWeek,
    #[default]
    Week,
    Month,
    /// Seven days from the day shown, whatever day of the week it is (Outlook's Next 7 Days).
    SevenDays,
    /// The day shown across, a row for each calendar shown or each member of the calendar group
    /// opened (Outlook's Schedule View): see `scheduling/schedule.rs`.
    Schedule,
}

impl CalMode {
    /// The modes `calendar.view` takes, by name.
    pub fn from_code(code: &str) -> Option<CalMode> {
        Some(match code {
            "day" => CalMode::Day,
            "workWeek" | "workweek" => CalMode::WorkWeek,
            "week" => CalMode::Week,
            "month" => CalMode::Month,
            "sevenDays" => CalMode::SevenDays,
            "schedule" => CalMode::Schedule,
            _ => return None,
        })
    }

    pub fn code(self) -> &'static str {
        match self {
            CalMode::Day => "day",
            CalMode::WorkWeek => "workWeek",
            CalMode::Week => "week",
            CalMode::Month => "month",
            CalMode::SevenDays => "sevenDays",
            CalMode::Schedule => "schedule",
        }
    }
}

/// One occurrence of an event, ready to draw. Times are Unix seconds; all-day events start at
/// local midnight of their first day.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgendaItem {
    pub account: String,
    pub calendar: String,
    pub uid: String,
    /// When this occurrence starts as the event's rule has it (names it for edits).
    pub occurrence: i64,
    pub recurring: bool,
    pub summary: String,
    pub location: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub color: u8,
    /// The colour of its first category (an index into the category palette), which Outlook
    /// draws an appointment in rather than its calendar's.
    pub category: Option<u8>,
    /// `TENTATIVE`, `CANCELLED` (a meeting someone else called off: [`AgendaItem::cancelled`])…
    pub status: String,
    /// The user's reply is awaited (`NEEDS-ACTION`).
    pub needs_reply: bool,
    /// Its reminder, in minutes before the start (a negative one after it); `None`: none.
    pub reminder: Option<i64>,
    /// It can be dragged to another time: its calendar can be changed, and it's the user's own
    /// (not a meeting someone else organizes).
    pub movable: bool,
    /// A meeting the user organizes, with guests to tell of a change.
    pub organized: bool,
    /// Private: the people a calendar is shared with see it as a busy time only.
    pub private: bool,
    /// How it shows the user's time.
    pub show_as: quatrelle_model::ical::ShowAs,
    /// The user's answer (`ACCEPTED`, `TENTATIVE`, `DECLINED` or `NEEDS-ACTION`) when it's a
    /// meeting someone else organizes in a calendar the user can write; `None` otherwise.
    pub answer: Option<String>,
}

impl AgendaItem {
    /// A meeting someone else called off, kept in the calendar until the user removes it.
    pub fn cancelled(&self) -> bool {
        self.status.eq_ignore_ascii_case("CANCELLED")
    }
}

/// A calendar colour of this or above is an account's colour ([`Session::calendar_color`]).
pub const ACCOUNT_COLOR: u8 = 16;

/// The day's events (in order of start), each with its lane and how many lanes its group has: a
/// group is the events that overlap one another, directly or through others, and shares the
/// column among itself alone, as Outlook draws them (a morning meeting keeps the whole column
/// when three overlap in the afternoon). An event is taken as long as it's drawn: `least`
/// seconds at least (a short one is drawn taller). The day and week views' print lays them out
/// with it (upstream issue #329); the window keeps its own lanes, across the whole day.
pub fn side_by_side<'a>(todays: &[&'a AgendaItem], least: i64) -> Vec<(&'a AgendaItem, usize, usize)> {
    let mut out: Vec<(&AgendaItem, usize, usize)> = Vec::with_capacity(todays.len());
    // The group being laid out: where it starts in `out`, each lane's end, and its own end.
    let (mut first, mut lane_end, mut group_end): (usize, Vec<i64>, i64) = (0, Vec::new(), i64::MIN);
    let close = |out: &mut Vec<(&AgendaItem, usize, usize)>, first: usize, lanes: usize| {
        for o in out.iter_mut().skip(first) {
            o.2 = lanes;
        }
    };
    for it in todays {
        if !lane_end.is_empty() && it.start >= group_end {
            close(&mut out, first, lane_end.len());
            first = out.len();
            lane_end.clear();
            group_end = i64::MIN;
        }
        let end = it.end.max(it.start.saturating_add(least));
        let lane = lane_end.iter().position(|e| *e <= it.start).unwrap_or(lane_end.len());
        match lane_end.get_mut(lane) {
            Some(e) => *e = end,
            None => lane_end.push(end),
        }
        group_end = group_end.max(end);
        out.push((*it, lane, 0));
    }
    close(&mut out, first, lane_end.len());
    out
}

impl Session {
    pub(crate) fn load_pim(&mut self) {
        let Some(store) = self.store.clone() else { return };
        let (mut unread, mut withheld) = (Vec::new(), Vec::new());
        for a in &self.accounts {
            let mut p: Pim = match store.load_account_doc(&a.config.id, PIM_DOC) {
                Ok(p) => p,
                Err(e) => {
                    log::warn!("{}: calendar and contacts couldn't be read: {e}", a.config.id);
                    unread.push(a.config.id.clone());
                    Pim::default()
                }
            };
            p.read_as(store.load_account_doc(&a.config.id, quatrelle_model::pim::PIM_READING_DOC).unwrap_or_default());
            p.ensure_defaults();
            if Self::withhold_kept(&store, &a.config.id, &mut p) {
                withheld.push(a.config.id.clone());
            }
            // Cached before the To Do read was remembered as its own flag: an account whose cache
            // already holds a To Do list or a To Do task was read on To Do.
            if a.config.graph.is_some()
                && (p.task_lists.iter().any(|l| todo_task_list(&l.id).is_some()) || p.tasks.iter().any(|t| is_todo_task(&t.href)))
            {
                p.todo_read = true;
            }
            // Caches written before the per-field cut flags: the legacy `partial` meant something
            // was cut, which field isn't known — none of them is written back, and the task
            // isn't copied whole on a move.
            for t in &mut p.tasks {
                if t.partial {
                    t.cut = quatrelle_model::pim::tasks::TaskCut { notes: true, categories: true, recurrence: true, unreadable: true };
                    t.partial = false;
                }
                // Caches written before the changed-fields bits: a task waiting to be sent has
                // none, and would be acknowledged without a PATCH. Every field is taken for changed
                // (the fields the read cut still don't go).
                // Changed or made in a CalDAV server's list by a version that kept tasks here alone:
                // it goes now.
                if !t.dirty && t.changed != 0 && quatrelle_model::pim::is_dav_task_list(&t.list) {
                    t.dirty = true;
                }
                if t.dirty && !t.href.is_empty() && t.changed == 0 {
                    t.changed = quatrelle_model::pim::tasks::CH_ALL;
                }
            }
            // Cached before Quatrelle read `CONFERENCE`: the line kept becomes the conference.
            p.events.iter_mut().for_each(|e| e.event.adopt_kept_conference());
            // Other people's appointments not among the calendar's: set aside when it was last
            // left (brought back when it's shown; see `parking.rs`).
            if p.events.iter().all(|e| kept_with_own(&e.calendar)) {
                self.parked.insert(a.config.id.clone());
            }
            self.pim.insert(a.config.id.clone(), p);
        }
        if !unread.is_empty() {
            self.notice("Calendar and contacts couldn't be read: changes to them won't be saved", true);
        }
        self.pim_unread.extend(unread);
        withheld.iter().for_each(|a| self.write_pim(a));
        // Away from the calendar from the start: set aside at once.
        self.away_from_calendar = Some(self.clock.now.saturating_sub(parking::PARK_AFTER));
    }

    pub(crate) fn save_pim(&mut self, account: &str) {
        self.forget_contacts();
        self.forget_local_expansions();
        self.write_pim(account);
    }

    /// [`Session::save_pim`] when the contacts didn't change: the address book isn't worked out
    /// again.
    pub(crate) fn write_pim(&mut self, account: &str) {
        self.pim_revision = self.pim_revision.wrapping_add(1);
        // What couldn't be read isn't written over with what's shown in its place.
        if self.pim_unread.contains(account) {
            return;
        }
        let (Some(store), Some(p)) = (&self.store, self.pim.get(account)) else { return };
        if let Err(e) = store.save_account_doc(account, PIM_DOC, p) {
            self.notice_with("calendar and contacts could not be saved: {error}", &[("error", &e.to_string())], true);
            return;
        }
        // Saved with the appointments brought back from where they were set aside: no longer there.
        if self.aside_on_disk.remove(account)
            && let Err(e) = store.save_account_doc(account, quatrelle_model::pim::PARKED_DOC, &Vec::<StoredEvent>::new())
        {
            log::warn!("{account}: the appointments set aside stay on disk too: {e}");
        }
        // Saved with what an import brought in: it goes from the import's document. Not while one runs, which
        // writes it.
        if self.import_taken.contains(account) && !self.importing.contains_key(account) {
            match store.remove_account_doc(account, quatrelle_model::IMPORT_PIM_DOC) {
                Ok(()) => drop(self.import_taken.remove(account)),
                Err(e) => log::warn!("{account}: what its import brought in stays on disk too: {e}"),
            }
        }
    }

    /// An account's calendars and address books (made on first use).
    pub fn pim_mut(&mut self, account: &str) -> &mut Pim {
        self.pim.entry(account.to_string()).or_insert_with(|| {
            let mut p = Pim { version: quatrelle_model::pim::PIM_VERSION, ..Default::default() };
            p.ensure_defaults();
            p
        })
    }

    /// The account new events and people go to: the one on screen, else the first.
    pub(crate) fn pim_account(&self, wanted: Option<&str>) -> Result<String, CmdError> {
        match wanted {
            Some(a) if self.account(a).is_some() => Ok(a.to_string()),
            Some(a) => Err(CmdError::Params(format!("no account `{a}`"))),
            None => self.current_account().map(|a| a.config.id.clone()).ok_or_else(|| CmdError::Disabled("add an account first".into())),
        }
    }

    // ----- the calendar view -----

    /// Show the calendar arranged so (Day… Schedule view), kept in the settings for next time.
    pub fn set_cal_mode(&mut self, mode: CalMode) {
        self.cal_mode = mode;
        self.prefs.calendar_look.mode = mode.code().to_string();
    }

    /// The Unix time a local day starts.
    pub fn local_midnight(&self, day: i64) -> i64 {
        self.clock.midnight(day)
    }

    /// Move the calendar: to a date, today, or by `step` days, weeks or months (its mode).
    pub fn cal_goto(&mut self, date: Option<&str>, step: i64) -> CmdResult {
        let mut d = self.cal_day();
        match date.map(str::trim) {
            Some("today") | Some("") => d = quatrelle_model::dates::today(&self.clock),
            Some(s) => {
                d = parse_local(s, &Clock::default())
                    .map(|(t, _)| t.div_euclid(86_400))
                    .ok_or_else(|| CmdError::Params(format!("`{s}` is not a date (YYYY-MM-DD)")))?;
            }
            None => {}
        }
        let step = step.clamp(-1200, 1200);
        d = match self.cal_mode {
            CalMode::Day | CalMode::Schedule => d + step,
            CalMode::Week | CalMode::WorkWeek | CalMode::SevenDays => d + 7 * step,
            CalMode::Month => {
                let (y, m, day) = civil_from_days(d);
                let total = i64::from(m) - 1 + step;
                let (yy, mm) = (y + total.div_euclid(12), u32::try_from(total.rem_euclid(12) + 1).unwrap_or(1));
                days_from_civil(yy, mm, day.min(28))
            }
        };
        self.cal_day = Some(d);
        let (y, m, dd) = civil_from_days(d);
        Ok(serde_json::json!({"date": format!("{y:04}-{m:02}-{dd:02}"), "mode": self.cal_mode}))
    }

    /// The key a calendar is shown or hidden under (`Prefs::hidden_calendars`).
    pub fn calendar_key(account: &str, calendar: &str) -> String {
        format!("{account}/{calendar}")
    }

    /// A calendar asked for by name (someone's opened, one subscribed to): ticked, and back in the
    /// list when it had been removed from it.
    pub(crate) fn show_calendar_asked_for(&mut self, account: &str, calendar: &str) {
        let key = Session::calendar_key(account, calendar);
        self.prefs.hidden_calendars.remove(&key);
        if self.prefs.removed_calendars.remove(&key) {
            self.pim_revision = self.pim_revision.wrapping_add(1);
        }
    }

    /// Whether a calendar is shown (ticked) in the calendar: not hidden, nor removed from the list.
    pub fn calendar_shown(&self, account: &str, calendar: &str) -> bool {
        !self.prefs.hidden_calendars.contains(&Session::calendar_key(account, calendar)) && !self.calendar_removed(account, calendar)
    }

    /// Whether a calendar was removed from the list on this computer ([`Session::remove_calendar`]).
    pub fn calendar_removed(&self, account: &str, calendar: &str) -> bool {
        !self.prefs.removed_calendars.is_empty() && self.prefs.removed_calendars.contains(&Session::calendar_key(account, calendar))
    }

    /// Calendars come ticked when they're an account's own, in a calendar group or not, or opened
    /// here by address; others' that come with Outlook's calendar groups, and public folders',
    /// come unticked the first time they're seen (a dozen colleagues' weeks at once are slow to
    /// draw and hard to read), as Outlook leaves them until they're ticked. Run after a sync and
    /// once the settings are read, or found missing at the first start (the calendars kept on this
    /// computer were seen before the settings came).
    pub fn note_new_calendars(&mut self) {
        let seen: Vec<(String, bool)> = self
            .pim
            .iter()
            .flat_map(|(a, p)| {
                p.calendars
                    .iter()
                    .map(move |c| (Session::calendar_key(a, &c.id), (!c.group.is_empty() && !c.is_own()) || c.id.starts_with("public:")))
            })
            .collect();
        for (key, others) in seen {
            if self.prefs.known_calendars.insert(key.clone()) && others {
                self.prefs.hidden_calendars.insert(key);
            }
        }
    }

    /// What each Exchange account's next calendar sync reads, as Outlook does: away from the
    /// calendar, its own calendar only; in it, the calendars ticked. Opening the calendar, or
    /// ticking one, reads what wasn't read at once.
    pub(crate) fn update_calendar_reading(&mut self) {
        self.park_calendars();
        let own_only = self.module != crate::Module::Calendar;
        let accounts: Vec<String> =
            self.accounts.iter().filter(|a| a.config.ews.is_some() || a.config.graph.is_some()).map(|a| a.config.id.clone()).collect();
        for a in accounts {
            let Some(p) = self.pim.get(&a) else { continue };
            let not_read: Vec<String> = p.calendars.iter().filter(|c| !self.calendar_shown(&a, &c.id)).map(|c| c.id.clone()).collect();
            // Removed from the list: never read, in the calendar or away from it.
            let removed: Vec<String> = p.calendars.iter().filter(|c| self.calendar_removed(&a, &c.id)).map(|c| c.id.clone()).collect();
            if p.own_only == own_only && p.not_read == not_read && p.removed == removed {
                continue;
            }
            // Opening the calendar reads every calendar ticked; one just ticked is read alone (a
            // colleague's), or with the rest (a public folder's), and one subscribed to by its
            // link isn't the server's to read.
            let opened = p.own_only && !own_only;
            let ticked: Vec<String> = if own_only {
                Vec::new()
            } else {
                p.not_read.iter().filter(|c| !not_read.contains(c) && !quatrelle_model::pim::is_web_calendar(c)).cloned().collect()
            };
            let p = self.pim_mut(&a);
            p.own_only = own_only;
            p.not_read = not_read;
            p.removed = removed;
            // In a document of its own: the calendar isn't written again for it (nor the address
            // book worked out again), at each switch between the calendar and the mail.
            let reading = p.reading();
            if let Some(store) = &self.store
                && let Err(e) = store.save_account_doc(&a, quatrelle_model::pim::PIM_READING_DOC, &reading)
            {
                log::warn!("{a}: which calendars to read couldn't be kept: {e}");
            }
            if opened || ticked.iter().any(|c| quatrelle_model::pim::shared_calendar_owner(c).is_none()) {
                log::info!("{a}: the calendars to read now (the calendar opened, or a public folder's ticked)");
                self.jobs.push(Job::SyncCalendars { account: a.clone(), calendars: Vec::new() });
            } else if !ticked.is_empty() {
                log::info!("{a}: {} calendars ticked, read alone", ticked.len());
                self.jobs.push(Job::SyncCalendars { account: a.clone(), calendars: ticked });
            }
        }
    }

    /// The calendars shown, in the order the side pane lists them: (account, id, name, colour).
    pub fn shown_calendars(&self) -> Vec<(String, String, String, u8)> {
        self.accounts
            .iter()
            .flat_map(|a| {
                self.ordered_calendars(&a.config.id)
                    .into_iter()
                    .map(move |c| (a.config.id.clone(), c.id.clone(), c.name.clone(), self.calendar_color(a, c)))
            })
            .filter(|(a, c, _, _)| self.calendar_shown(a, c))
            .collect()
    }

    /// The occurrences overlapping `[from, to)`, by start, from every calendar that's shown.
    /// (Each with its calendar's colour: [`Session::calendar_color`].)
    pub fn agenda(&self, from: i64, to: i64) -> Vec<AgendaItem> {
        self.agenda_of(from, to, &|account, calendar| self.calendar_shown(account, calendar))
    }

    /// [`Session::agenda`] of the calendars `wanted` takes (account, calendar id), shown or not.
    pub fn agenda_of(&self, from: i64, to: i64, wanted: &dyn Fn(&str, &str) -> bool) -> Vec<AgendaItem> {
        let mut out = Vec::new();
        for (account, p) in &self.pim {
            let Some(acc) = self.account(account) else { continue };
            let mine = self.mine(account);
            for cal in p.calendars.iter().filter(|c| wanted(account, &c.id)) {
                let stored: Vec<&StoredEvent> = p.events.iter().filter(|e| e.calendar == cal.id).collect();
                // Borrowed, not copied: this runs each frame the calendar is drawn, and an
                // imported event can carry files.
                let events: Vec<&CalEvent> = stored.iter().map(|e| &e.event).collect();
                // All-day events are dates, not times: widen the window by a day each way. A
                // meeting someone else called off stays, as Outlook keeps it, until the user
                // removes it (`event.removeCancelled`); the user's own is gone.
                let kept = |e: &CalEvent| self.organized_by_other(account, e);
                for o in ical::occurrences_keeping(&events, from.saturating_sub(86_400), to.saturating_add(86_400), &kept) {
                    let Some(e) = events.get(o.event) else { continue };
                    let (start, end) = if e.all_day { (self.clock.utc(o.start), self.clock.utc(o.end)) } else { (o.start, o.end) };
                    if start >= to || end.max(start.saturating_add(1)) <= from {
                        continue;
                    }
                    // Answered only in the user's own calendars: in a colleague's, even one the
                    // user may change, the meeting isn't the user's to answer, and awaits no
                    // answer there either (their time it takes isn't tentative for it).
                    let answered_here = !cal.read_only && cal.is_own();
                    // Called off: no answer is awaited any more. Answered (the answer shown):
                    // none either, whatever the guest list says ([`ical::awaits_answer`]).
                    let cancelled = e.status.eq_ignore_ascii_case("CANCELLED");
                    let needs_reply = answered_here && !cancelled && ical::awaits_answer(e, mine.of(e));
                    // The user's own meeting is theirs to move, and its guests theirs to tell, on
                    // their own copy: on a guest's, it's that guest's copy ([`Session::guests_copy`]).
                    let organizer_is_me = mine.organizes(e);
                    let guests = stored.get(o.event).is_some_and(|s| p.guests_copy(s)) && organizer_is_me;
                    let answer = if answered_here { self.answer_to(e, mine.of(e)) } else { None };
                    out.push(AgendaItem {
                        private: e.private,
                        show_as: e.show_as,
                        answer,
                        movable: !cal.read_only
                            && !stored.get(o.event).is_some_and(|s| p.withheld(s))
                            && (e.attendees.is_empty() || e.organizer.is_none() || (organizer_is_me && !guests)),
                        organized: organizer_is_me && !guests && self.has_guests(e),
                        account: account.clone(),
                        calendar: cal.id.clone(),
                        uid: e.uid.clone(),
                        occurrence: e.recurrence_id.unwrap_or(o.start),
                        recurring: e.rrule.is_some() || e.recurrence_id.is_some(),
                        summary: e.summary.clone(),
                        location: e.location.clone(),
                        start,
                        end,
                        all_day: e.all_day,
                        color: self.calendar_color(acc, cal),
                        category: e.categories.first().map(|c| self.category_color_of(c)),
                        status: e.status.clone(),
                        needs_reply,
                        reminder: e.reminder,
                    });
                }
            }
        }
        out.sort_by(|a, b| (b.all_day, a.start, &a.summary).cmp(&(a.all_day, b.start, &b.summary)));
        out
    }

    /// The To-Do bar's appointments overlapping `[from, to)`, as [`Session::agenda`] has them, of
    /// each account's main calendar whether it's ticked in the calendar or not (upstream #433:
    /// unticked there to look at colleagues' alone, it emptied the bar), and of its others, a
    /// subscribed one (holidays) too, as they're ticked: one hidden for its noise stays hidden
    /// (upstream #509). Someone else's that Microsoft 365 lists among the account's own follows
    /// its tick too; any other's is never there.
    pub fn todo_appointments(&self, from: i64, to: i64) -> Vec<AgendaItem> {
        self.agenda_of(from, to, &|account, cal| {
            (kept_with_own(cal) || quatrelle_model::pim::is_web_calendar(cal))
                && (self.calendar_shown(account, cal) || (self.main_calendar(account) == Some(cal) && !self.calendar_removed(account, cal)))
        })
    }

    /// An account's main calendar: the one its server says is, else the first of its own that
    /// takes new events.
    fn main_calendar(&self, account: &str) -> Option<&str> {
        let own = |c: &&quatrelle_model::pim::CalendarInfo| c.is_own();
        let all = &self.pim.get(account)?.calendars;
        all.iter().filter(own).find(|c| c.main).or_else(|| all.iter().filter(own).find(|c| !c.read_only)).map(|c| c.id.as_str())
    }

    /// The user's answer to the meeting `e` as `account` has it (`NEEDS-ACTION`: still awaited),
    /// `None` when it isn't one they answer: their own, or an appointment.
    pub fn answer_given(&self, account: &str, e: &CalEvent) -> Option<String> {
        let mine = self.mine(account);
        self.answer_to(e, mine.of(e)).or_else(|| ical::awaits_answer(e, mine.of(e)).then(|| "NEEDS-ACTION".into()))
    }

    /// The user's answer to a meeting someone else organizes: the organizer is known and isn't
    /// the user, or isn't known and the user has answered. Their own answer when set, else their
    /// guest line's, else awaited.
    fn answer_to(&self, e: &CalEvent, mine: &[String]) -> Option<String> {
        let theirs = match &e.organizer {
            Some(o) => !mine.contains(&super::invite::without_mailto(&o.email).to_ascii_lowercase()),
            None => !e.my_answer.is_empty(),
        };
        if !theirs || (e.attendees.is_empty() && e.my_answer.is_empty()) {
            return None;
        }
        if !e.my_answer.is_empty() {
            return Some(e.my_answer.clone());
        }
        let line = e.attendees.iter().find(|a| mine.contains(&super::invite::without_mailto(&a.email).to_ascii_lowercase()));
        Some(line.map(|a| a.partstat.clone()).filter(|p| !p.is_empty()).unwrap_or_else(|| "NEEDS-ACTION".into()))
    }

    /// A category's colour by its name: the one made with that name (mail and events share
    /// them), else one picked from the name (a category from the server Quatrelle has no colour
    /// for still gets the same one every time).
    pub fn category_color_of(&self, name: &str) -> u8 {
        if let Some(c) = self.prefs.categories.iter().find(|c| c.name.eq_ignore_ascii_case(name.trim())) {
            return c.color;
        }
        let h = name.trim().to_lowercase().bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ u32::from(b));
        u8::try_from(h % 8).unwrap_or(0)
    }

    pub(super) fn new_uid(&mut self) -> String {
        let n = self.fresh_id();
        format!("{:016x}-{n}@quatrelle", self.seed)
    }

    /// Add an event; returns its uid. Events in a server calendar are sent there.
    pub fn create_event(&mut self, account: Option<&str>, calendar: Option<&str>, mut e: CalEvent) -> CmdResult {
        let account = self.pim_account(account)?;
        check_event(&e)?;
        if e.uid.trim().is_empty() {
            e.uid = self.new_uid();
        }
        let p = self.pim_mut(&account);
        let cal = match calendar {
            Some(c) => p
                .calendars
                .iter()
                .find(|x| x.id == c || x.name.eq_ignore_ascii_case(c))
                .ok_or_else(|| CmdError::Params(format!("no calendar `{c}`")))?,
            None => p.default_calendar().ok_or_else(|| CmdError::Disabled("no calendar to add to".into()))?,
        };
        if cal.read_only {
            return Err(CmdError::Params(format!("{} can't be changed", cal.name)));
        }
        let id = cal.id.clone();
        let uid = e.uid.clone();
        p.events.retain(|x| x.event.uid != uid);
        p.events.push(StoredEvent {
            calendar: id.clone(),
            href: String::new(),
            etag: String::new(),
            event: e,
            dirty: id != LOCAL,
            ..Default::default()
        });
        self.after_pim_change(&account, id != LOCAL);
        Ok(serde_json::json!({"uid": uid, "account": account}))
    }

    /// Change an event (all of its occurrences).
    pub fn update_event(&mut self, uid: &str, change: impl FnOnce(&mut CalEvent)) -> CmdResult {
        let (account, at, real) = self
            .find_event_index(uid)
            .and_then(|(a, at)| self.pim.get(a).and_then(|p| p.events.get(at)).map(|e| (a.to_string(), at, e.event.uid.clone())))
            .ok_or_else(|| self.no_event(uid))?;
        let stored = self.pim.get(&account).and_then(|p| p.events.get(at));
        // A guest's copy asks no one again, and leaves the version the organizer set.
        let guests = stored.is_some_and(|s| self.guests_copy(&account, s));
        let others = guests || stored.is_some_and(|s| self.organized_by_other(&account, &s.event));
        if let Some(refused) = stored.and_then(|e| self.read_only_refusal(&account, &e.calendar).or_else(|| self.withheld_refusal(&account, e))) {
            return Err(refused);
        }
        let mine = self.mine(&account);
        let p = self.pim_mut(&account);
        let Some(stored) = p.events.get_mut(at) else {
            return Err(CmdError::Params(format!("no event `{uid}`")));
        };
        let _ = &real;
        let mut e = stored.event.clone();
        change(&mut e);
        check_event(&e)?;
        // Moved, the user's meeting asks its guests to answer again; a new version of it only
        // for a change that makes one (RFC 5546 §2.1.4: not its title or notes alone).
        if !guests {
            Self::guests_answer_again(&mine, &stored.event, &mut e);
        }
        if !others && ical::significant_change(&stored.event, &e) {
            e.sequence = e.sequence.saturating_add(1);
        }
        let remote = stored.calendar != LOCAL;
        let (was, is) = (reminders::reminder_of(&stored.event), reminders::reminder_of(&e));
        stored.change_to(e, remote);
        self.reminder_changed(&account, &real, was, is);
        self.after_pim_change(&account, remote);
        Ok(serde_json::json!({"uid": real}))
    }

    /// Save, and ask for a sync when the server has something to learn (once: a second one
    /// asked for meanwhile would start before the first one's results are in, and send its new
    /// items again).
    pub(crate) fn after_pim_change(&mut self, account: &str, remote: bool) {
        self.save_pim(account);
        if remote && self.account(account).is_some_and(|a| !a.is_local()) {
            log::info!("{account}: a change to send to the calendars, contacts or tasks");
            self.ask_pim_sync(account);
        }
    }

    /// A calendars' and contacts' sync for this account, unless one is waiting to go.
    pub(crate) fn ask_pim_sync(&mut self, account: &str) {
        let job = Job::SyncDav { account: account.to_string() };
        if !self.jobs.contains(&job) {
            self.jobs.push(job);
        }
    }
}

pub(crate) fn check_event(e: &CalEvent) -> Result<(), CmdError> {
    if e.summary.trim().is_empty() {
        return Err(CmdError::Params("give the event a title".into()));
    }
    if e.end < e.start {
        return Err(CmdError::Params("the event ends before it starts".into()));
    }
    if e.end.saturating_sub(e.start) > 366 * 86_400 {
        return Err(CmdError::Params("an event can last a year at most".into()));
    }
    Ok(())
}

/// Unix seconds a time given to a command must stay within, either side of 1970 (about 12,000
/// years): a calendar's sums with times past it overflow.
pub(crate) const MAX_SECONDS: i64 = 400_000_000_000;

/// A local date (`YYYY-MM-DD`, all day) or date and time (`YYYY-MM-DDTHH:MM`, or with a space),
/// or Unix seconds, as (Unix seconds, all day). `offset` is the local UTC offset; all-day dates
/// come back at UTC midnight (as events keep them).
pub fn parse_local(s: &str, clock: &Clock) -> Option<(i64, bool)> {
    let s = s.trim();
    if let Ok(n) = s.parse::<i64>() {
        return (-MAX_SECONDS..MAX_SECONDS).contains(&n).then_some((n, false));
    }
    let num = |a: usize, b: usize| s.get(a..b).filter(|x| x.bytes().all(|c| c.is_ascii_digit())).and_then(|x| x.parse::<i64>().ok());
    let (y, m, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    if s.get(4..5) != Some("-") || s.get(7..8) != Some("-") || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let day = days_from_civil(y, u32::try_from(m).ok()?, u32::try_from(d).ok()?);
    if s.len() == 10 {
        return Some((day * 86_400, true));
    }
    if !matches!(s.get(10..11), Some("T" | " ")) {
        return None;
    }
    let (h, mi) = (num(11, 13)?, num(14, 16)?);
    if h > 23 || mi > 59 || s.get(13..14) != Some(":") {
        return None;
    }
    Some((clock.utc(day * 86_400 + h * 3600 + mi * 60), false))
}
