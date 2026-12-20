// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The calendar's Schedule view (Outlook's): each calendar shown, or each member of the calendar
//! group opened, a row, the day across. A row whose appointments are here (the user's own
//! calendars, those shown, every calendar of an account with no server to ask) is drawn from
//! them; a colleague's whose appointments aren't (a group's member left unticked, on Exchange or
//! Microsoft 365) from the free/busy its server gives, asked as the Scheduling Assistant asks it
//! ([`Session::request_availability`]).
//!
//! What's hostile here: the server's answer, which may hold any number of stretches, outside the
//! window or the wrong way round, about people never asked about (kept to the window, merged and
//! capped where it's taken in: `availability_answered`), or never come (said late after
//! [`SCHEDULE_WAIT`], never blocking). What's bounded: [`SCHEDULE_ROWS_MAX`] rows, and
//! [`SCHEDULE_DAYS_MAX`] days asked about at once.

use std::collections::BTreeMap;

use quatrelle_model::pim::{CalendarInfo, is_web_calendar, shared_calendar_owner};

use crate::{AgendaItem, parse_local};

use super::*;

/// The most rows the Schedule view draws (a group's members past them are counted).
pub const SCHEDULE_ROWS_MAX: usize = 50;
/// The most days `calendar.schedule` asks about at once.
pub const SCHEDULE_DAYS_MAX: i64 = 31;
/// Seconds a server's free/busy is awaited before its row says it hasn't come.
pub const SCHEDULE_WAIT: i64 = 60;

/// Where a row's time comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowSource {
    /// The appointments of its calendar, kept here.
    Events,
    /// The free/busy its account's server gives for its owner.
    FreeBusy,
}

impl RowSource {
    pub fn code(self) -> &'static str {
        match self {
            RowSource::Events => "events",
            RowSource::FreeBusy => "freeBusy",
        }
    }
}

/// A row of the Schedule view: a calendar, whose it is, and where its time comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduleRow {
    pub account: String,
    pub calendar: String,
    pub name: String,
    pub color: u8,
    /// Whose it is: a colleague's or a room's address, the account's own for its calendars;
    /// empty when that can't be told (a public folder's, one subscribed to by its link).
    pub email: String,
    /// The user's own calendar: a meeting prepared on its row invites nobody.
    pub own: bool,
    /// A room's (Outlook keeps them in its rooms group): a meeting prepared on its row books it.
    pub room: bool,
    pub source: RowSource,
}

/// What a row shows over a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lane<'a> {
    /// Its appointments ([`Session::schedule_agenda`]).
    Events,
    /// When its owner is busy, as the server said.
    Busy(&'a [BusySlot]),
    /// Not asked for yet: `calendar.schedule` asks.
    NotAsked,
    Loading,
    /// Asked [`SCHEDULE_WAIT`] seconds ago or more, and not come.
    Late,
    /// Refused, or failed, and why (the server's words, or the worker's).
    Failed(&'a str),
    /// Its account's server can't be asked for free/busy.
    CantAsk,
    /// Whose calendar it is can't be told: there's no one to ask about.
    NoAddress,
}

impl Lane<'_> {
    /// Its name in commands' answers.
    pub fn state(&self) -> &'static str {
        match self {
            Lane::Events | Lane::Busy(_) => "ready",
            Lane::NotAsked | Lane::Loading => "loading",
            Lane::Late => "late",
            Lane::Failed(_) => "failed",
            Lane::CantAsk => "cantAsk",
            Lane::NoAddress => "noAddress",
        }
    }
}

/// How an appointment takes its calendar's owner's time, as the Schedule view draws it: free
/// when it's cancelled or declined, tentative while unanswered or tentative, else as it shows.
pub fn busy_kind(item: &AgendaItem) -> BusyKind {
    if item.status.eq_ignore_ascii_case("CANCELLED") || item.answer.as_deref() == Some("DECLINED") {
        return BusyKind::Free;
    }
    match item.show_as {
        ical::ShowAs::Free => BusyKind::Free,
        ical::ShowAs::OutOfOffice => BusyKind::OutOfOffice,
        ical::ShowAs::WorkingElsewhere => BusyKind::WorkingElsewhere,
        ical::ShowAs::Tentative => BusyKind::Tentative,
        ical::ShowAs::Busy if item.needs_reply || item.status.eq_ignore_ascii_case("TENTATIVE") || item.answer.as_deref() == Some("TENTATIVE") => {
            BusyKind::Tentative
        }
        ical::ShowAs::Busy => BusyKind::Busy,
    }
}

/// An address free/busy can be asked about (as `request_availability` takes them).
fn askable(email: &str) -> bool {
    email.contains('@') && email.len() < 320
}

impl Session {
    /// The calendar groups a Schedule view can open, account by account: the server's in its
    /// order, then those its calendars name that it didn't list (account id, name).
    pub fn schedule_groups(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for a in &self.accounts {
            let id = a.config.id.as_str();
            let Some(p) = self.pim.get(id) else { continue };
            let named = self.ordered_calendars(id).into_iter().map(|c| c.group.as_str());
            for g in p.calendar_groups.iter().map(String::as_str).chain(named) {
                if !g.trim().is_empty() && !out.iter().any(|(x, y)| x == id && y.eq_ignore_ascii_case(g)) {
                    out.push((id.to_string(), g.to_string()));
                }
            }
        }
        out
    }

    /// Whether `group` of `account` is one the Schedule view opens: a group the server keeps, or
    /// one its calendars name. Not the headings that only gather calendars on screen (My
    /// calendars, Shared calendars): `calendar.schedule` refuses them.
    pub fn schedule_group_known(&self, account: &str, group: &str) -> bool {
        self.schedule_groups().iter().any(|(a, g)| a == account && g.eq_ignore_ascii_case(group))
    }

    /// The calendar group the Schedule view opened (account id, name), while it's still there.
    pub fn schedule_group(&self) -> Option<(&str, &str)> {
        let look = &self.prefs.calendar_look;
        let (account, group) = (look.schedule_account.as_str(), look.schedule_group.as_str());
        if group.is_empty() {
            return None;
        }
        self.schedule_groups().iter().any(|(a, g)| a == account && g.eq_ignore_ascii_case(group)).then_some((account, group))
    }

    /// Open a calendar group in the Schedule view (`None`: the calendars shown again): the
    /// account named, else the first with a group of that name. Kept for next time.
    pub fn open_schedule_group(&mut self, wanted: Option<(Option<&str>, &str)>) -> Result<(), CmdError> {
        let Some((account, group)) = wanted else {
            self.prefs.calendar_look.schedule_account.clear();
            self.prefs.calendar_look.schedule_group.clear();
            return Ok(());
        };
        if let Some(a) = account
            && self.account(a).is_none()
        {
            return Err(CmdError::Params(format!("no account `{a}`")));
        }
        let found = self
            .schedule_groups()
            .into_iter()
            .find(|(a, g)| account.is_none_or(|x| x == a) && g.eq_ignore_ascii_case(group.trim()))
            .ok_or_else(|| CmdError::Params(format!("no calendar group `{}`", group.chars().take(80).collect::<String>())))?;
        (self.prefs.calendar_look.schedule_account, self.prefs.calendar_look.schedule_group) = found;
        Ok(())
    }

    /// The Schedule view's rows, in the side pane's order: the members of the group opened, or
    /// the calendars shown; [`SCHEDULE_ROWS_MAX`] at most, with how many more there are.
    pub fn schedule_rows(&self) -> (Vec<ScheduleRow>, usize) {
        let mut rows: Vec<ScheduleRow> = Vec::new();
        let mut all = 0usize;
        let mut add = |row: ScheduleRow| {
            all += 1;
            if rows.len() < SCHEDULE_ROWS_MAX {
                rows.push(row);
            }
        };
        match self.schedule_group() {
            Some((account, group)) => {
                if let Some(a) = self.account(account) {
                    for c in self.ordered_calendars(account).into_iter().filter(|c| c.group.eq_ignore_ascii_case(group)) {
                        add(self.schedule_row(a, c));
                    }
                }
            }
            None => {
                for a in &self.accounts {
                    for c in self.ordered_calendars(&a.config.id).into_iter().filter(|c| self.calendar_shown(&a.config.id, &c.id)) {
                        add(self.schedule_row(a, c));
                    }
                }
            }
        }
        (rows, all.saturating_sub(SCHEDULE_ROWS_MAX))
    }

    /// A calendar as a row: its appointments when they're here (the user's own, one shown, one
    /// subscribed to by its link, any calendar of an account with no server to ask), else its
    /// owner's free/busy.
    fn schedule_row(&self, a: &AccountState, c: &CalendarInfo) -> ScheduleRow {
        let account = a.config.id.as_str();
        // Microsoft 365 lists some colleagues' calendars among the account's own (`not_own`).
        let own = crate::session::pim::own_calendar(&c.id) && !c.not_own;
        let email = match shared_calendar_owner(&c.id) {
            Some(owner) => owner.to_string(),
            None if own => a.config.email.trim().to_ascii_lowercase(),
            None => String::new(),
        };
        let asks_server = a.config.ews.is_some() || a.config.graph.is_some();
        let here = own || !asks_server || is_web_calendar(&c.id) || self.calendar_shown(account, &c.id);
        ScheduleRow {
            account: account.to_string(),
            calendar: c.id.clone(),
            name: c.name.clone(),
            color: self.calendar_color(a, c),
            email,
            own,
            room: !own && is_rooms_group(&c.group),
            source: if here { RowSource::Events } else { RowSource::FreeBusy },
        }
    }

    /// The appointments of the rows drawn from them, over `from`..`to`.
    pub fn schedule_agenda(&self, rows: &[ScheduleRow], from: i64, to: i64) -> Vec<AgendaItem> {
        let wanted =
            |account: &str, calendar: &str| rows.iter().any(|r| r.source == RowSource::Events && r.account == account && r.calendar == calendar);
        self.agenda_of(from, to, &wanted)
    }

    /// What row `row` shows over `from`..`to`.
    pub fn schedule_lane(&self, row: &ScheduleRow, from: i64, to: i64) -> Lane<'_> {
        if row.source == RowSource::Events {
            return Lane::Events;
        }
        if !askable(&row.email) {
            return Lane::NoAddress;
        }
        if !self.server_schedules(&row.account) {
            return Lane::CantAsk;
        }
        let k = key(&row.account, &row.email, from, to);
        match self.free_busy.get(&k) {
            None => Lane::NotAsked,
            Some(Fetched::Loading) => {
                let late = self.free_busy_asked.get(&k).is_some_and(|at| self.clock.now.saturating_sub(*at) >= SCHEDULE_WAIT);
                if late { Lane::Late } else { Lane::Loading }
            }
            Some(Fetched::Failed(e)) => Lane::Failed(e),
            Some(Fetched::Ready(a)) => match &a.error {
                Some(e) => Lane::Failed(e),
                None => Lane::Busy(&a.slots),
            },
        }
    }

    /// Where row `row`'s owner works over `from`..`to`, to shade the rest: the user's own hours
    /// on their calendars, a colleague's or a room's as their server gave them with their
    /// free/busy time, else the user's own.
    pub fn row_work_spans(&self, row: &ScheduleRow, from: i64, to: i64) -> Vec<(i64, i64)> {
        if row.own || !askable(&row.email) {
            return self.work_spans(from, to);
        }
        self.person_work_spans(&row.account, &row.email, from, to)
    }

    /// Whether the work hours of row `row`'s owner are still to be asked of the account's server
    /// over `from`..`to`: a calendar someone else shares, drawn from its appointments here, whose
    /// owner's hours (they come with their free/busy time, in their own zone) aren't known, nor
    /// asked for that window.
    pub fn owner_unasked(&self, row: &ScheduleRow, from: i64, to: i64) -> bool {
        row.source == RowSource::Events
            && !row.own
            && askable(&row.email)
            && self.server_schedules(&row.account)
            && self.work_of(&row.account, &row.email).is_none()
            && self.availability_now(&row.account, &row.email, from, to).is_none()
    }

    /// The Schedule view over `days` days from `date` (the day shown at first): its rows and
    /// their time; the free/busy of those whose appointments aren't here asked of their servers
    /// where it isn't known yet (`refresh`: again), and that of the owners of calendars shared
    /// with the user, for their work hours, one request an account.
    pub fn request_schedule(&mut self, date: Option<&str>, days: i64, refresh: bool) -> CmdResult {
        if !(1..=SCHEDULE_DAYS_MAX).contains(&days) {
            return Err(CmdError::Params(format!("`days` is 1 to {SCHEDULE_DAYS_MAX}")));
        }
        let day = match date.map(str::trim) {
            None | Some("") => self.cal_day(),
            Some("today") => quatrelle_model::dates::today(&self.clock),
            Some(d) => parse_local(d, &Clock::default())
                .map(|(t, _)| t.div_euclid(86_400))
                .ok_or_else(|| CmdError::Params(format!("`{d}` is not a date (YYYY-MM-DD)")))?,
        };
        let (from, to) = (self.clock.midnight(day), self.clock.midnight(day.saturating_add(days)));
        let (rows, more) = self.schedule_rows();
        let mut asking: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for r in &rows {
            let wanted = matches!(self.schedule_lane(r, from, to), Lane::NotAsked)
                || (refresh && r.source == RowSource::FreeBusy && askable(&r.email))
                || self.owner_unasked(r, from, to);
            if wanted && self.server_schedules(&r.account) {
                asking.entry(r.account.clone()).or_default().push(r.email.clone());
            }
        }
        for (account, emails) in asking {
            // Only a window or addresses it won't take fail here: those rows say it.
            if let Err(e) = self.request_availability(&account, &emails, from, to, refresh) {
                log::info!("{account}: the Schedule view's free/busy wasn't asked for: {e}");
            }
        }
        let items = self.schedule_agenda(&rows, from, to);
        let out: Vec<Value> = rows.iter().map(|r| self.schedule_row_json(r, &items, from, to)).collect();
        let (y, m, d) = quatrelle_model::dates::civil_from_days(day);
        let group = self.schedule_group().map(|(a, g)| serde_json::json!({"account": a, "name": g}));
        Ok(
            serde_json::json!({"date": format!("{y:04}-{m:02}-{d:02}"), "days": days, "from": from, "to": to, "group": group, "more": more, "rows": out}),
        )
    }

    fn schedule_row_json(&self, r: &ScheduleRow, items: &[AgendaItem], from: i64, to: i64) -> Value {
        let lane = self.schedule_lane(r, from, to);
        let mut v = serde_json::json!({
            "name": r.name, "account": r.account, "calendar": r.calendar, "email": r.email, "own": r.own, "room": r.room,
            "source": r.source.code(), "state": lane.state(),
        });
        let busy: Vec<Value> = match lane {
            Lane::Events => items
                .iter()
                .filter(|i| i.account == r.account && i.calendar == r.calendar)
                .take(MAX_SLOTS)
                .map(|i| {
                    let mut b = serde_json::json!({"start": i.start, "end": i.end, "kind": busy_kind(i).code(), "uid": i.uid, "allDay": i.all_day});
                    // A colleague's private appointment: only how it takes their time.
                    if !(i.private && !r.own) {
                        b["subject"] = serde_json::json!(i.summary);
                    }
                    b
                })
                .collect(),
            Lane::Busy(slots) => {
                slots.iter().map(|s| serde_json::json!({"start": s.start, "end": s.end, "kind": s.kind.code(), "subject": s.subject})).collect()
            }
            Lane::Failed(e) => {
                v["error"] = serde_json::json!(e);
                Vec::new()
            }
            _ => Vec::new(),
        };
        v["busy"] = serde_json::json!(busy);
        let work: Vec<Value> = self.row_work_spans(r, from, to).iter().map(|(a, b)| serde_json::json!({"start": a, "end": b})).collect();
        v["work"] = serde_json::json!(work);
        v
    }
}
