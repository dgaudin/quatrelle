// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Calendar, People and Tasks on paper (upstream issue #329), as the open message is: an event,
//! a contact, a task, the people and the tasks listed, and the calendar's days, as a PDF handed
//! to the printer or saved. Quatrelle's own words are in the window's language
//! ([`crate::PrintWords::word`]), its dates as Quatrelle writes them. The list of messages prints
//! the same way (`printing/mail.rs`), and each style has its own page setup (`printing/setup.rs`). What a server gave is
//! bounded: so many rows, days and characters, whatever it sent.

use quatrelle_model::dates;
use quatrelle_model::ical::{Attendee, CalEvent};
use quatrelle_model::pim::tasks::TaskStatus;
use quatrelle_model::vcard::Card;
use quatrelle_print as print;

use super::*;
use crate::{AgendaItem, CalMode, MailWords, TodoRef};

mod hours;
mod mail;
mod making;
mod setup;
mod trifold;

pub use mail::{FilesWork, MemosWork, PrintFile, PrintFileIs};
pub use making::{PdfAsked, PdfMaker, PrintPicture, PrintTypeface, all_there};

/// The light grey a list's lines are drawn in, the shade of its heading, the grey of what's
/// said of something under it.
const LINE: [u8; 3] = [0xC8, 0xC8, 0xC8];
const SHADE: [u8; 3] = [0xEE, 0xEE, 0xEE];
const DIM: [u8; 3] = [0x5F, 0x5F, 0x5F];
/// Most people, tasks, guests or events one PDF lists (the rest are left out).
pub(crate) const MAX_ROWS: usize = 5_000;
/// The longest span of days the calendar prints.
pub(crate) const MAX_DAYS: i64 = 366;
/// Most occurrences the calendar's days are printed from (a box counts those past what it holds).
const MAX_EVENTS: usize = 50_000;
/// Most events a day's box is given: more than any holds (the rest are counted in its last line).
const MAX_PER_DAY: usize = 200;
/// Most characters of a title, a place or a name in a list or a box.
const MAX_FIELD: usize = 300;
/// The size of an event in a day's box.
const SMALL: f32 = 8.0;
/// The height of a month's day's box.
const MONTH_BOX: f32 = 84.0;

/// How the calendar prints, as Outlook's print styles: a day to a page, a week to a page, a
/// month to a page, a day with its tasks and its week in three columns (Tri-fold), or the days
/// with something on them listed (Calendar Details).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalStyle {
    Day,
    Week,
    Month,
    TriFold,
    List,
}

impl CalStyle {
    pub const ALL: [CalStyle; 5] = [CalStyle::Day, CalStyle::Week, CalStyle::Month, CalStyle::TriFold, CalStyle::List];

    pub fn code(self) -> &'static str {
        match self {
            CalStyle::Day => "day",
            CalStyle::Week => "week",
            CalStyle::Month => "month",
            CalStyle::TriFold => "trifold",
            CalStyle::List => "list",
        }
    }

    pub fn from_code(code: &str) -> Option<CalStyle> {
        CalStyle::ALL.into_iter().find(|s| s.code() == code)
    }

    /// The style the calendar's view prints in, as Outlook's Print opens on it.
    pub fn of_view(mode: CalMode) -> CalStyle {
        match mode {
            CalMode::Day | CalMode::Schedule => CalStyle::Day,
            CalMode::WorkWeek | CalMode::Week | CalMode::SevenDays => CalStyle::Week,
            CalMode::Month => CalStyle::Month,
        }
    }
}

fn run(text: impl Into<String>) -> print::Run {
    print::Run { text: text.into(), ..Default::default() }
}

fn bold(text: impl Into<String>) -> print::Run {
    print::Run { bold: true, ..run(text) }
}

/// What a server gave, as long as a list or a box prints it.
fn short(text: &str) -> String {
    print::cut(text.trim(), MAX_FIELD).to_string()
}

/// A cell of a list: these lines, a line under it.
fn cell(lines: Vec<Vec<print::Run>>) -> print::Cell {
    print::Cell {
        blocks: vec![print::Block::Text(lines)],
        padding: Some([3.0, 4.0, 3.0, 4.0]),
        borders: [None, None, Some(print::Line { width: 0.5, color: LINE }), None],
        ..Default::default()
    }
}

/// A table across the page.
fn table(rows: Vec<Vec<print::Cell>>, repeat_heading: bool) -> print::Block {
    print::Block::Table(print::Table { rows, width: Some(print::Width::Percent(100.0)), repeat_heading })
}

/// A list: its heading row (said again on each page), then a row for each.
fn listed(heading: Vec<String>, rows: Vec<Vec<print::Run>>) -> print::Block {
    let mut all: Vec<Vec<print::Cell>> = Vec::with_capacity(rows.len() + 1);
    all.push(heading.into_iter().map(|h| print::Cell { background: Some(SHADE), ..cell(vec![vec![bold(h)]]) }).collect());
    all.extend(rows.into_iter().map(|r| r.into_iter().map(|run| cell(vec![vec![run]])).collect()));
    table(all, true)
}

/// A name and an address as a header writes them: `Ann <ann@x>`, or the one there is.
fn who(name: &str, email: &str) -> String {
    match (short(name).as_str(), short(email).as_str()) {
        ("", e) => e.to_string(),
        (n, "") => n.to_string(),
        (n, e) => format!("{n} <{e}>"),
    }
}

/// The name in a template of a name and a value (`Organizer: {name}` → `Organizer`): filled
/// with nothing, without the colon and spaces it then ends with.
fn label_of(template: &str) -> String {
    let filled = MailWords::fill(template, &[("name", ""), ("names", "")]);
    filled.trim().trim_end_matches([':', '：', '\u{A0}', ' ']).trim().to_string()
}

impl Session {
    /// A word of Quatrelle's own, in the window's language.
    fn word(&self, english: &str) -> String {
        (self.mail_words.print.word)(english)
    }

    /// A local day as the reading pane writes one (`Mon 2026-11-30`), in the window's language.
    fn print_day(&self, day: i64) -> String {
        (self.mail_words.date)(&dates::day_label(day))
    }

    /// A local day written out (`Monday, 30 November 2026`), in the window's language.
    fn print_long_day(&self, day: i64) -> String {
        let (y, m, d) = dates::civil_from_days(day);
        let weekday = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"]
            .get(usize::try_from((day + 3).rem_euclid(7)).unwrap_or(0))
            .copied()
            .unwrap_or("");
        let month = self.month_name(m);
        MailWords::fill(
            &self.word("{weekday}, {day} {month} {year}"),
            &[("weekday", &self.word(weekday)), ("day", &d.to_string()), ("month", &month), ("year", &y.to_string())],
        )
    }

    fn month_name(&self, month: u32) -> String {
        self.mail_words.print.months.get(month.saturating_sub(1) as usize).cloned().unwrap_or_default()
    }

    /// A month and its year (`November 2026`), in the window's language.
    fn print_month(&self, year: i64, month: u32) -> String {
        MailWords::fill(&self.word("{month} {year}"), &[("month", &self.month_name(month)), ("year", &year.to_string())])
    }

    /// A time of day (`09:30`).
    fn print_hm(&self, t: i64) -> String {
        let c = dates::civil(t, &self.clock);
        format!("{:02}:{:02}", c.hour, c.minute)
    }

    /// The PDF of a document, in the fonts the window gives.
    pub fn pdf_of(&self, doc: &print::Doc) -> Result<Vec<u8>, CmdError> {
        self.pdf_maker().pdf(doc).map_err(CmdError::Failed)
    }

    /// A document of `style` (the page setup it's laid out with) with this title, header (lines
    /// with nothing to say left out), text and blocks, in the window's language.
    fn print_doc(&self, style: &str, title: &str, header: Vec<(String, String)>, body: &str, blocks: Vec<print::Block>) -> print::Doc {
        let title = if title.trim().is_empty() { self.word("(no title)") } else { short(title) };
        print::Doc {
            header: header.into_iter().filter(|(_, v)| !v.trim().is_empty()).collect(),
            cut: self.mail_words.print.cut.clone(),
            body: body.to_string(),
            blocks,
            setup: self.print_setup(style, &title),
            rtl: self.mail_words.print.rtl,
            title,
            ..Default::default()
        }
    }

    /// How a rule repeats, in words, when it's one of the plain ones (`FREQ=WEEKLY`).
    fn repeats(&self, rule: Option<&str>) -> String {
        let freq = rule.and_then(|r| r.split(';').find_map(|p| p.trim().to_ascii_uppercase().strip_prefix("FREQ=").map(str::to_string)));
        match freq.as_deref() {
            Some("DAILY") => self.word("Every day"),
            Some("WEEKLY") => self.word("Every week"),
            Some("MONTHLY") => self.word("Every month"),
            Some("YEARLY") => self.word("Every year"),
            _ => String::new(),
        }
    }

    /// A guest with their answer: `Bo Lee <bo@x> · Accepted`.
    fn guest(&self, a: &Attendee) -> String {
        let name = who(&a.name, &a.email);
        let answer = match a.partstat.to_ascii_uppercase().as_str() {
            "ACCEPTED" => self.word("Accepted"),
            "TENTATIVE" => self.word("Tentative"),
            "DECLINED" => self.word("Declined"),
            "DELEGATED" => return name,
            _ => self.word("No answer yet"),
        };
        format!("{name} · {answer}")
    }

    /// An occurrence of a repeating event: its own changes when it has some, else the series
    /// moved to it.
    fn occurrence_of(&self, uid: &str, at: i64) -> Option<CalEvent> {
        let (account, master) = self.find_event(uid)?;
        let own = self.pim.get(account).and_then(|p| p.events.iter().find(|e| e.event.uid == master.event.uid && e.event.recurrence_id == Some(at)));
        Some(own.map(|e| e.event.clone()).unwrap_or_else(|| {
            let mut e = master.event.clone();
            let length = e.end.saturating_sub(e.start);
            e.start = at;
            e.end = at.saturating_add(length);
            e
        }))
    }

    /// An event's details as printed: its title; when it starts and ends (its days, all day),
    /// how it repeats, where, who organizes it and who's asked with each one's answer, its
    /// calendar and categories; then its notes. `v`, event.update's params: the event `uid`
    /// (its `occurrence` alone) with the fields given changed as its open form has them,
    /// unsaved (Outlook prints what the form shows); none, a new one of these fields.
    pub fn event_doc(&self, v: &Value) -> Result<print::Doc, CmdError> {
        let found = match p::str(v, "uid") {
            Some(uid) => Some((uid, self.find_event(uid).ok_or_else(|| self.no_event(uid))?)),
            None => None,
        };
        let base = match (found, p::i64(v, "occurrence")) {
            (Some((uid, _)), Some(at)) => self.occurrence_of(uid, at).ok_or_else(|| CmdError::Params(format!("no event `{uid}`")))?,
            (Some((_, (_, stored))), None) => stored.event.clone(),
            (None, _) => CalEvent::default(),
        };
        let e = super::event_from(self, v, base)?;
        // How it repeats: its own rule, else (an occurrence alone) its series'.
        let rule = e.rrule.clone().or_else(|| found.and_then(|(_, (_, stored))| stored.event.rrule.clone()));
        let account = p::str(v, "account").or(found.map(|(_, (a, _))| a));
        let calendar = p::str(v, "calendar").or(found.map(|(_, (_, stored))| stored.calendar.as_str()));
        let mut header = Vec::new();
        if e.all_day {
            // Its days, kept as UTC midnights.
            let first = e.start.div_euclid(86_400);
            let last = e.end.saturating_sub(1).div_euclid(86_400).max(first);
            let days = if last > first { format!("{} – {}", self.print_day(first), self.print_day(last)) } else { self.print_day(first) };
            header.push((self.word("All day"), days));
        } else {
            header.push((self.word("Starts"), self.mail_words.time(e.start, &self.clock)));
            header.push((self.word("Ends"), self.mail_words.time(e.end, &self.clock)));
        }
        header.push((self.word("Repeats"), self.repeats(rule.as_deref())));
        header.push((self.word("Location"), short(&e.location)));
        if let Some(o) = &e.organizer {
            header.push((label_of(&self.word("Organizer: {name}")), who(&o.name, &o.email)));
        }
        let guests: Vec<String> = e.attendees.iter().take(MAX_ROWS).map(|a| self.guest(a)).collect();
        header.push((label_of(&self.word("Attendees: {names}")), guests.join("\n")));
        // Its calendar, by id or name (as event.update names one).
        let calendar = account
            .and_then(|a| self.pim.get(a))
            .and_then(|p| p.calendars.iter().find(|c| calendar.is_some_and(|x| c.id == x || c.name == x)))
            .map(|c| if c.name == "Calendar" { self.word("Calendar") } else { short(&c.name) });
        header.push((self.word("Calendar"), calendar.unwrap_or_default()));
        header.push((self.word("Categories"), e.categories.iter().take(MAX_ROWS).map(|c| short(c)).collect::<Vec<_>>().join(", ")));
        Ok(self.print_doc("memo", &e.summary, header, &e.description, Vec::new()))
    }

    /// What a contact's number is, by its kind.
    fn phone_kind(&self, kind: &str) -> String {
        self.word(match kind {
            "work" | "voice" => "Business",
            "home" => "Home",
            "cell" | "mobile" => "Mobile",
            "fax" => "Fax",
            "pager" => "Pager",
            "" => "Phone",
            _ => "Other",
        })
    }

    /// A contact's details as printed: their name; company and job title, their addresses,
    /// numbers, postal addresses and birthday; then the notes. `v`, contact.update's params:
    /// the contact `uid` (or `ref`) with the fields given changed (unsaved); none, a new one of
    /// these fields.
    pub fn contact_doc(&self, v: &Value) -> Result<print::Doc, CmdError> {
        let base = match crate::session::pim::named_in(v)? {
            Some(who) => self.find_person(&who).ok_or_else(|| self.no_contact(&who))?.card,
            None => Card::default(),
        };
        let c = &super::card_from(v, base)?;
        // Outlook's contact form's details too (upstream #324), each that it has.
        let mut header = vec![
            (self.word("Nickname"), short(&c.nickname)),
            (self.word("Company"), short(&c.org)),
            (self.word("Department"), short(&c.department)),
            (self.word("Job title"), short(&c.title)),
            (self.word("Profession"), short(&c.profession)),
        ];
        header.extend(c.emails.iter().take(MAX_ROWS).map(|e| (self.word("Email"), short(&e.value))));
        header.extend(c.phones.iter().take(MAX_ROWS).map(|ph| (self.phone_kind(&ph.kind), short(&ph.value))));
        header.extend(c.web_pages.iter().take(MAX_ROWS).map(|u| (self.word("Web page"), short(&u.value))));
        header.extend(c.ims.iter().take(MAX_ROWS).map(|u| (self.word("Instant messaging"), short(&u.value))));
        for a in c.addresses.iter().take(MAX_ROWS).filter(|a| !a.is_empty()) {
            let kind = self.word(match a.kind.as_str() {
                "work" => "Business",
                "home" => "Home",
                _ => "Other",
            });
            let place = format!("{} {}", short(&a.postcode), short(&a.city));
            let lines: Vec<String> =
                [short(&a.street), place.trim().to_string(), short(&a.region), short(&a.country)].into_iter().filter(|x| !x.is_empty()).collect();
            header.push((kind, lines.join("\n")));
        }
        header.push((self.word("Birthday"), short(&dates::birthday(&c.birthday))));
        header.push((self.word("Anniversary"), short(&dates::birthday(&c.anniversary))));
        header.push((self.word("Categories"), short(&c.categories.join(", "))));
        Ok(self.print_doc("memo", &c.display(), header, &c.note, Vec::new()))
    }

    /// People as a list, as printed: each one's name, company, first address and first number;
    /// those `whos` name in their order (by what the look-ups take), everyone when it's empty. A uid
    /// several have names none of them ([`Session::printout`] refuses it).
    pub fn people_doc(&self, whos: &[String]) -> print::Doc {
        let everyone = self.people("");
        let people: Vec<&Card> = if whos.is_empty() {
            everyone.iter().map(|p| &p.card).collect()
        } else {
            let mut named: std::collections::HashMap<std::borrow::Cow<str>, Option<&Card>> = std::collections::HashMap::new();
            for p in &everyone {
                named.insert(p.who.as_str().into(), Some(&p.card));
                named.entry(crate::session::pim::by_uid(&p.card.uid)).and_modify(|c| *c = None).or_insert(Some(&p.card));
            }
            whos.iter().filter_map(|w| named.get(w.as_str()).copied().flatten()).collect()
        };
        let first = |v: &[quatrelle_model::vcard::Typed]| v.first().map(|x| short(&x.value)).unwrap_or_default();
        let rows = people
            .iter()
            .take(MAX_ROWS)
            .map(|c| vec![bold(short(&c.display())), run(short(&c.org)), run(first(&c.emails)), run(first(&c.phones))])
            .collect();
        let heading = ["Name", "Company", "Email", "Phone"].map(|h| self.word(h)).to_vec();
        self.print_doc("table", &self.word("Contacts"), Vec::new(), "", vec![listed(heading, rows)])
    }

    fn status_word(&self, s: TaskStatus) -> String {
        self.word(s.label())
    }

    fn priority_word(&self, importance: i8) -> String {
        self.word(match importance {
            i if i > 0 => "High",
            i if i < 0 => "Low",
            _ => "Normal",
        })
    }

    /// A task's day, as a day is written.
    fn task_day(&self, day: Option<i64>) -> String {
        day.map(|d| self.print_day(d)).unwrap_or_default()
    }

    /// A task's details as printed: its title; start and due dates, status (how far along,
    /// under way), priority, reminder and categories; then its notes. `v`, task.update's
    /// params: the task `uid` with the fields given changed as its open form has them
    /// (unsaved); none, a new one of these fields.
    pub fn task_doc(&self, v: &Value) -> Result<print::Doc, CmdError> {
        let mut t = match p::str(v, "uid") {
            Some(uid) => self.find_task(uid).ok_or_else(|| CmdError::Params(format!("no task `{uid}`")))?.task,
            None => quatrelle_model::pim::tasks::Task::default(),
        };
        let change = super::super::tasks::change_of(v, &self.clock)?;
        crate::session::pim::apply_change(&mut t, change, dates::today(&self.clock));
        let mut status = self.status_word(t.status);
        if t.status == TaskStatus::InProgress && t.percent > 0 {
            let done = MailWords::fill(&self.word("{n}% complete"), &[("n", &t.percent.min(100).to_string())]);
            status = format!("{status} · {done}");
        }
        let mut due = self.task_day(t.due);
        if let Some(at) = t.due_time.filter(|_| t.due.is_some()) {
            due.push_str(&format!(" {:02}:{:02}", at / 60, at % 60));
        }
        let header = vec![
            (self.word("Start date"), self.task_day(t.start)),
            (self.word("Due date"), due),
            (self.word("Status"), status),
            (self.word("Priority"), self.priority_word(t.importance)),
            (self.word("Reminder"), t.reminder.map(|at| self.mail_words.time(at, &self.clock)).unwrap_or_default()),
            (self.word("Repeats"), self.repeats(t.rrule.as_deref())),
            (self.word("Categories"), t.categories.iter().take(MAX_ROWS).map(|c| short(c)).collect::<Vec<_>>().join(", ")),
        ];
        Ok(self.print_doc("memo", &t.subject, header, &t.notes, Vec::new()))
    }

    /// A list of My Tasks as printed, as its view shows it (`list`, the To-Do List when none;
    /// those a search finds, `query`; the completed ones too, `completed`): done ones struck
    /// through, each with its due date, status, priority and categories.
    pub fn tasks_doc(&self, list: &str, query: &str, completed: bool) -> print::Doc {
        let list = if list.is_empty() { "todo" } else { list };
        let (view, arrange) = self.task_view(list);
        let rows = self
            .todo_view(list, query, completed, view, arrange)
            .iter()
            .take(MAX_ROWS)
            .map(|r| {
                let title = if r.subject().trim().is_empty() { self.word("(no title)") } else { short(r.subject()) };
                let (status, categories) = match r {
                    TodoRef::Task(t) => (self.status_word(t.task.status), &t.task.categories),
                    TodoRef::Mail(m) => (self.word(if m.complete { "Completed" } else { "Not Started" }), &m.categories),
                };
                vec![
                    print::Run { strike: r.is_complete(), ..run(title) },
                    run(self.task_day(r.due())),
                    run(status),
                    run(self.priority_word(r.importance())),
                    run(categories.iter().take(20).map(|c| short(c)).collect::<Vec<_>>().join(", ")),
                ]
            })
            .collect();
        let heading = ["Subject", "Due date", "Status", "Priority", "Categories"].map(|h| self.word(h)).to_vec();
        self.print_doc("table", &self.word("Tasks"), Vec::new(), "", vec![listed(heading, rows)])
    }

    /// The local days `from` up to `to` as printed, in a style: a day to a page, a week's days
    /// side by side on a page, a month's weeks on a page (the whole months the days are in), a day
    /// with its tasks and its week, or the days with something on them listed. At most [`MAX_DAYS`] days, [`MAX_ROWS`] events.
    pub fn calendar_doc(&self, from: i64, to: i64, style: CalStyle) -> print::Doc {
        let (from, to) = match style {
            // The months the days are in, whole.
            CalStyle::Month => {
                let (y0, m0, _) = dates::civil_from_days(from);
                let (y1, m1, _) = dates::civil_from_days(to.max(from.saturating_add(1)) - 1);
                let first = dates::days_from_civil(y0, m0, 1);
                let after = if m1 == 12 { dates::days_from_civil(y1 + 1, 1, 1) } else { dates::days_from_civil(y1, m1 + 1, 1) };
                (first, after.clamp(first.saturating_add(1), first.saturating_add(MAX_DAYS + 31)))
            }
            _ => (from, to.clamp(from.saturating_add(1), from.saturating_add(MAX_DAYS))),
        };
        // Each month's grid starts on its week's first day (Monday unless another is chosen) on or
        // before its first day, and ends with the week of its last.
        // The Tri-fold style has each day's week too.
        let whole_weeks = matches!(style, CalStyle::Month | CalStyle::TriFold);
        let first_shown = if whole_weeks { self.clock.week_of(from) } else { from };
        let last_shown = if whole_weeks { self.clock.week_of(to.saturating_sub(1)).saturating_add(7) } else { to };
        let items: Vec<AgendaItem> =
            self.agenda(self.local_midnight(first_shown), self.local_midnight(last_shown)).into_iter().take(MAX_EVENTS).collect();
        // What's on a day: what starts before it ends and ends after it starts (a moment on it too),
        // the first [`MAX_PER_DAY`] of it, and how many there are.
        let on = |day: i64| -> (Vec<&AgendaItem>, usize) {
            let (start, end) = (self.local_midnight(day), self.local_midnight(day + 1));
            let (mut first, mut all) = (Vec::new(), 0usize);
            for i in items.iter().filter(|i| i.start < end && (i.end > start || i.start >= start)) {
                if first.len() < MAX_PER_DAY {
                    first.push(i);
                }
                all += 1;
            }
            (first, all)
        };
        let title = match style {
            CalStyle::Month => {
                let ((y0, m0, _), (y1, m1, _)) = (dates::civil_from_days(from), dates::civil_from_days(to - 1));
                if (y0, m0) == (y1, m1) { self.print_month(y0, m0) } else { format!("{} – {}", self.print_month(y0, m0), self.print_month(y1, m1)) }
            }
            _ if to - from == 1 => self.print_long_day(from),
            _ => format!("{} – {}", self.print_day(from), self.print_day(to - 1)),
        };
        let blocks = match style {
            CalStyle::List => vec![self.days_listed(from, to, &on)],
            CalStyle::Day => self.days_alone(from, to, &on),
            CalStyle::Week => self.weeks(from, to, &on),
            CalStyle::Month => self.months(from, to, &on),
            CalStyle::TriFold => self.trifolds(from, to, &on),
        };
        self.print_doc(style.code(), &title, Vec::new(), "", blocks)
    }

    /// An appointment's title, as the calendar shows it: a meeting called off says so.
    fn event_title(&self, i: &AgendaItem) -> String {
        let title = if i.summary.trim().is_empty() { self.word("(no title)") } else { short(&i.summary) };
        if i.cancelled() { MailWords::fill(&self.word("Cancelled: {title}"), &[("title", &title)]) } else { title }
    }

    /// Each day with something on it: a heading, then its events, each its times beside its
    /// title and place (Outlook's Calendar Details).
    fn days_listed<'a>(&self, from: i64, to: i64, on: &dyn Fn(i64) -> (Vec<&'a AgendaItem>, usize)) -> print::Block {
        let mut rows: Vec<Vec<print::Cell>> = Vec::new();
        for day in from..to {
            let (events, _) = on(day);
            if events.is_empty() || rows.len() >= MAX_ROWS {
                continue;
            }
            rows.push(vec![print::Cell { span: 2, background: Some(SHADE), ..cell(vec![vec![bold(self.print_long_day(day))]]) }]);
            for i in events {
                let when = if i.all_day { self.word("All day") } else { format!("{} – {}", self.print_hm(i.start), self.print_hm(i.end)) };
                let mut what = vec![vec![bold(self.event_title(i))]];
                if !i.location.trim().is_empty() {
                    what.push(vec![print::Run { color: Some(DIM), ..run(short(&i.location)) }]);
                }
                rows.push(vec![print::Cell { width: Some(print::Width::Pt(90.0)), ..cell(vec![vec![run(when)]]) }, cell(what)]);
            }
        }
        table(rows, false)
    }

    /// A month's day's box: its heading over its events (its time and title), each on a line,
    /// what doesn't fit counted in its last line.
    fn day_box(&self, heading: Vec<Vec<print::Run>>, (events, all): (Vec<&AgendaItem>, usize), width: f32, height: f32) -> print::Cell {
        let line = Some(print::Line { width: 0.5, color: LINE });
        let mut lines = heading;
        let hidden = all.saturating_sub(events.len());
        for i in events {
            let at = if i.all_day { String::new() } else { format!("{} ", self.print_hm(i.start)) };
            lines.push(vec![
                print::Run { size: Some(SMALL), color: Some(DIM), ..run(at) },
                print::Run { size: Some(SMALL), bold: i.all_day, ..run(self.event_title(i)) },
            ]);
        }
        print::Cell {
            blocks: vec![print::Block::Text(lines)],
            width: Some(print::Width::Percent(width)),
            padding: Some([3.0, 3.0, 3.0, 3.0]),
            borders: [line; 4],
            height: Some(height),
            nowrap: true,
            more: self.word("{n} more"),
            hidden,
            ..Default::default()
        }
    }

    /// A day to a page: its date over its hours ([`Session::days_with_hours`]).
    fn days_alone<'a>(&self, from: i64, to: i64, on: &dyn Fn(i64) -> (Vec<&'a AgendaItem>, usize)) -> Vec<print::Block> {
        let mut blocks = Vec::new();
        for day in from..to {
            if day > from {
                blocks.push(print::Block::PageBreak);
            }
            let heading = print::Run { size: Some(11.0), ..bold(self.print_long_day(day)) };
            blocks.push(self.days_with_hours(vec![(day, vec![vec![heading]])], on));
        }
        blocks
    }

    /// A week to a page: its days side by side over their hours, each under its date.
    fn weeks<'a>(&self, from: i64, to: i64, on: &dyn Fn(i64) -> (Vec<&'a AgendaItem>, usize)) -> Vec<print::Block> {
        let mut blocks = Vec::new();
        for first in (from..to).step_by(7) {
            if first > from {
                blocks.push(print::Block::PageBreak);
            }
            // Its weekday over its date: a seventh of the page is narrow.
            let days = (first..(first + 7).min(to))
                .map(|d| {
                    let label = self.print_day(d);
                    let (name, date) = label.split_once(' ').unwrap_or((label.as_str(), ""));
                    (d, vec![vec![bold(name)], vec![run(date)]])
                })
                .collect();
            blocks.push(self.days_with_hours(days, on));
        }
        blocks
    }

    /// A month to a page: its name, the weekdays' names, then its weeks a row each, the days
    /// around it faint.
    fn months<'a>(&self, from: i64, to: i64, on: &dyn Fn(i64) -> (Vec<&'a AgendaItem>, usize)) -> Vec<print::Block> {
        let mut blocks = Vec::new();
        let mut first = from;
        while first < to {
            let (y, m, _) = dates::civil_from_days(first);
            let after = if m == 12 { dates::days_from_civil(y + 1, 1, 1) } else { dates::days_from_civil(y, m + 1, 1) };
            if first > from {
                blocks.push(print::Block::PageBreak);
                blocks.push(print::Block::Text(vec![vec![print::Run { size: Some(14.0), ..bold(self.print_month(y, m)) }]]));
            }
            let monday = self.clock.week_of(first);
            let sunday_after = self.clock.week_of(after.saturating_sub(1)).saturating_add(7);
            let line = Some(print::Line { width: 0.5, color: LINE });
            let names = (0..7).map(|k| {
                let name = (self.mail_words.date)(&dates::day_label(monday + k)).split(' ').next().unwrap_or_default().to_string();
                print::Cell {
                    blocks: vec![print::Block::Text(vec![vec![bold(name)]])],
                    background: Some(SHADE),
                    borders: [line; 4],
                    width: Some(print::Width::Percent(100.0 / 7.0)),
                    ..Default::default()
                }
            });
            let mut rows = vec![names.collect::<Vec<_>>()];
            for week in (monday..sunday_after).step_by(7) {
                rows.push(
                    (week..week + 7)
                        .map(|d| {
                            let (_, dm, dd) = dates::civil_from_days(d);
                            let heading = print::Run { color: (dm != m).then_some(DIM), ..bold(dd.to_string()) };
                            self.day_box(vec![vec![heading]], on(d), 100.0 / 7.0, MONTH_BOX)
                        })
                        .collect(),
                );
            }
            blocks.push(table(rows, false));
            first = after;
        }
        blocks
    }
}

/// The PDF of `doc` written to the params' `path`.
fn write(s: &Session, v: &Value, doc: &print::Doc) -> CmdResult {
    let path = p::req_str(v, "path")?;
    let bytes = s.pdf_of(doc)?;
    std::fs::write(path, &bytes).map_err(|e| CmdError::Failed(format!("{path}: {e}")))?;
    Ok(json!({"saved": path, "bytes": bytes.len(), "title": doc.title}))
}

/// A day from the params (`YYYY-MM-DD`), else `or`.
fn day(v: &Value, k: &str, or: i64) -> Result<i64, CmdError> {
    match p::str(v, k) {
        None => Ok(or),
        Some(x) => match parse_local(x, &dates::Clock::default()) {
            Some((t, true)) => Ok(t.div_euclid(86_400)),
            _ => Err(CmdError::Params(format!("`{x}` is not a date (YYYY-MM-DD)"))),
        },
    }
}

impl Session {
    /// The calendar's days and style to print from command params: the style the view prints in
    /// and the days on screen (a month view's month) unless they say otherwise.
    pub fn calendar_print_of(&self, v: &Value) -> Result<(i64, i64, CalStyle), CmdError> {
        let style = match p::str(v, "style") {
            None => CalStyle::of_view(self.cal_mode),
            Some(x) => CalStyle::from_code(x).ok_or_else(|| CmdError::Params(format!("`{x}` is not a style (day, week, month, trifold, list)")))?,
        };
        let (first, end) = if self.cal_mode == CalMode::Month {
            let (y, m, _) = dates::civil_from_days(self.cal_day());
            let after = if m == 12 { dates::days_from_civil(y + 1, 1, 1) } else { dates::days_from_civil(y, m + 1, 1) };
            (dates::days_from_civil(y, m, 1), after)
        } else {
            self.cal_days()
        };
        let from = day(v, "from", first)?;
        let last = day(v, "to", end - 1)?;
        if last < from {
            return Err(CmdError::Params("`to` is before `from`".into()));
        }
        if last - from >= MAX_DAYS {
            return Err(CmdError::Params(format!("at most {MAX_DAYS} days are printed at once")));
        }
        Ok((from, last + 1, style))
    }
}

impl Session {
    /// What a print command (`event.exportPdf`…) writes, from its params: what the window prints
    /// through the same params.
    pub fn printout(&self, id: &str, v: &Value) -> Result<print::Doc, CmdError> {
        match id {
            "event.exportPdf" => self.event_doc(v),
            "contact.exportPdf" => self.contact_doc(v),
            "people.exportPdf" => {
                let list = |k: &str| v.get(k).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(MAX_ROWS);
                if list("refs").any(|r| !crate::is_contact_ref(r)) {
                    return Err(CmdError::Params("`refs` are contacts', as contact.list gives them".into()));
                }
                let refs = list("refs").map(str::to_string);
                let whos: Vec<String> = refs.chain(list("uids").map(|uid| crate::session::pim::by_uid(uid).into_owned())).take(MAX_ROWS).collect();
                if let Some(several) = self.several_named(&whos) {
                    return Err(self.no_contact(several));
                }
                Ok(self.people_doc(&whos))
            }
            "task.exportPdf" => self.task_doc(v),
            "tasks.exportPdf" => Ok(self.tasks_doc(
                p::str(v, "list").unwrap_or_default(),
                p::str(v, "query").unwrap_or_default(),
                p::bool(v, "completed").unwrap_or(false),
            )),
            "calendar.exportPdf" => {
                let (from, to, style) = self.calendar_print_of(v)?;
                Ok(self.calendar_doc(from, to, style))
            }
            "messages.exportPdf" => self.messages_doc(v),
            _ => Err(CmdError::Unknown(id.to_string())),
        }
    }
}

/// The command `id`: its printout written to the params' `path`, which agents are asked about
/// (whatever is there is replaced).
macro_rules! saving {
    ($id:literal, $label:literal, $location:literal) => {
        CommandSpec::new($id, $label, $location, |s, v| {
            let doc = s.printout($id, v)?;
            write(s, v, &doc)
        })
        .asks()
    };
}

/// Saving an event, a contact, a task, people, the tasks or the calendar's days as a PDF: what
/// Print does in Calendar, People and Tasks, through the PDF it hands to the printer.
pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        setup::page_setup(),
        CommandSpec::new("messages.exportPdf", "Save messages as PDF", "Mail › Print", |s, v| {
            if p::str(v, "style") == Some("memo") {
                let work = s.memos_work(&s.messages_named(v)?.unwrap_or_else(|| s.own_messages()));
                return s.save_as_pdf(work, v);
            }
            let doc = s.printout("messages.exportPdf", v)?;
            write(s, v, &doc)
        })
        .asks()
        .params(
            r#"{"style"?: "table" (the list; default) | "memo" (each message, one after the other), "keys"?: [string] (these messages, in this order; default: with "table" those listed, with "memo" those selected), "path": string} → the file saved"#,
        ),
        saving!("event.exportPdf", "Save event as PDF", "Calendar › Event › Print").params(
            r#"{"uid"?: string, "occurrence"?: number (an occurrence's start, Unix seconds), "path": string, … the fields of event.update, as its form has them, not saved}"#,
        ),
        saving!("contact.exportPdf", "Save contact as PDF", "People › Print").params(r#"{"uid"?: string (or "ref": string, as contact.list gives it), "path": string, … the fields of contact.update, not saved}"#),
        saving!("people.exportPdf", "Save people as PDF", "People › Print").params(r#"{"uids"?: [string] (or "refs": [string]; in this order; none: everyone), "path": string}"#),
        saving!("task.exportPdf", "Save task as PDF", "Tasks › Task › Print")
            .params(r#"{"uid"?: string, "path": string, … the fields of task.update, as its form has them, not saved}"#),
        saving!("tasks.exportPdf", "Save tasks as PDF", "Tasks › Print").params(
            r#"{"list"?: string (a My Tasks list's id; the To-Do List when none), "query"?: string, "completed"?: bool, "path": string}"#,
        ),
        saving!("calendar.exportPdf", "Save calendar as PDF", "Calendar › Print").params(
            r#"{"from"?: "YYYY-MM-DD", "to"?: "YYYY-MM-DD" (the last day; default: the days on screen), "style"?: "day" | "week" | "month" | "trifold" (a day, its tasks and its week) | "list" (default: the view's), "path": string}"#,
        ),
    ]
}
