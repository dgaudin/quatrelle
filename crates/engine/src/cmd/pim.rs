// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: calendar, people and notes.

use super::*;
use crate::session::invite::Telling;
use crate::session::pim::MAX_SECONDS;
use quatrelle_model::addr::Accepts;

mod card;
mod contacts;
mod groups;
mod printing;
mod sharing;
mod talk;
mod talk_chat;
mod talk_messages;
mod talk_people;
mod talk_polls;
mod talk_presence;
mod talk_rooms;
mod talk_threads;

pub(super) use card::card_from;
use card::picture_kept;

pub use printing::{CalStyle, FilesWork, MemosWork, PdfAsked, PdfMaker, PrintFile, PrintFileIs, PrintPicture, PrintTypeface, all_there};
pub(crate) use talk::meeting_given;
pub(crate) use talk_rooms::{rule_given, up_to};

pub(super) fn commands() -> Vec<CommandSpec> {
    let mut all = contacts::commands();
    all.extend(groups::commands());
    all.extend(sharing::commands());
    all.extend(printing::commands());
    all.extend(talk::commands());
    all.extend(talk_chat::commands());
    all.extend(talk_presence::commands());
    all.extend(talk_rooms::commands());
    all.extend(talk_messages::commands());
    all.extend(talk_polls::commands());
    all.extend(talk_threads::commands());
    all.extend(talk_people::commands());
    all.extend(vec![
        // Accounts
        // Calendar and People
        CommandSpec::new("view.module", "Mail, Calendar, People, Tasks, Notes, Conversations, Talk or Webex", "Navigation", |s, v| {
            s.module = match p::req_str(v, "name")? {
                "mail" => crate::Module::Mail,
                "calendar" => crate::Module::Calendar,
                "people" => crate::Module::People,
                "notes" => crate::Module::Notes,
                "tasks" => crate::Module::Tasks,
                "conversations" if !(s.prefs.teams.on && s.prefs.teams.signed_in) => {
                    return Err(CmdError::Disabled("switch Teams on and sign in, in File › Options › Teams, first".into()));
                }
                "conversations" => crate::Module::Conversations,
                "talk" if !s.talk_available() => {
                    return Err(CmdError::Disabled("sign in to a Nextcloud server in File › Info first".into()));
                }
                "talk" => crate::Module::Talk,
                "webex" => match s.webex_unavailable() {
                    Some(why) => return Err(CmdError::Disabled(why.into())),
                    None => crate::Module::Webex,
                },
                other => return Err(CmdError::Params(format!("unknown module `{other}`"))),
            };
            Ok(json!({"module": s.module}))
        })
        .params(r#"{"name": "mail"|"calendar"|"people"|"tasks"|"notes"|"conversations" (Teams on and signed in)|"talk" (an account signed in to a Nextcloud server)|"webex" (its messaging on and allowed)}"#),
        // Outlook's keys for its modules: Ctrl+1 Mail, Ctrl+2 Calendar, Ctrl+3 People, Ctrl+4
        // Tasks, Ctrl+5 Notes.
        CommandSpec::new("view.mail", "Mail", "Navigation", |s, _| {
            s.module = crate::Module::Mail;
            Ok(json!({"module": s.module}))
        })
        .key("Mod+1"),
        CommandSpec::new("view.calendar", "Calendar", "Navigation", |s, _| {
            s.module = crate::Module::Calendar;
            Ok(json!({"module": s.module}))
        })
        .key("Mod+2"),
        CommandSpec::new("view.people", "People", "Navigation", |s, _| {
            s.module = crate::Module::People;
            Ok(json!({"module": s.module}))
        })
        .key("Mod+3"),
        CommandSpec::new("view.tasks", "Tasks", "Navigation", |s, _| {
            s.module = crate::Module::Tasks;
            Ok(json!({"module": s.module}))
        })
        .key("Mod+4"),
        CommandSpec::new("view.notes", "Notes", "Navigation", |s, _| {
            s.module = crate::Module::Notes;
            Ok(json!({"module": s.module}))
        })
        .key("Mod+5"),
        CommandSpec::new("calendar.view", "Day, week or month", "Calendar › View", |s, v| {
            let mode = p::req_str(v, "mode")?;
            let mode = crate::CalMode::from_code(mode).ok_or_else(|| CmdError::Params(format!("unknown view `{mode}`")))?;
            // The date checked before anything changes: a wrong one leaves the view as it was.
            let date = p::str(v, "date");
            if let Some(d) = date.map(str::trim).filter(|d| !d.is_empty() && *d != "today") {
                parse_local(d, &quatrelle_model::dates::Clock::default()).ok_or_else(|| CmdError::Params(format!("`{d}` is not a date (YYYY-MM-DD)")))?;
            }
            s.set_cal_mode(mode);
            s.cal_goto(date, 0)
        })
        .params(r#"{"mode": "day"|"workWeek"|"week"|"month"|"sevenDays" (seven days from the day shown)|"schedule" (the day across, a row a calendar: calendar.schedule), "date"?: "YYYY-MM-DD"|"today" (the day to show)} (kept for next time)"#),
        CommandSpec::new("calendar.goto", "Go to a date", "Calendar › Go to", |s, v| s.cal_goto(p::str(v, "date"), p::i64(v, "step").unwrap_or(0)))
            .params(r#"{"date"?: "YYYY-MM-DD"|"today", "step"?: number (days, weeks or months, as on screen)}"#),
        CommandSpec::new("calendar.events", "Events", "Calendar", |s, v| {
            s.bring_back_aside();
            let (d0, d1) = s.cal_days();
            let from = p::str(v, "from").and_then(|x| parse_local(x, &s.clock)).map_or(s.local_midnight(d0), |(t, all_day)| if all_day { s.clock.utc(t) } else { t });
            let to = p::str(v, "to").and_then(|x| parse_local(x, &s.clock)).map_or(s.local_midnight(d1), |(t, all_day)| if all_day { s.clock.utc(t.saturating_add(86_400)) } else { t });
            let mut items = s.agenda(from, to);
            // What's shown: the work week's days alone, when it skips some.
            if p::str(v, "from").is_none() && p::str(v, "to").is_none() {
                let days: Vec<(i64, i64)> = s.cal_day_list().into_iter().map(|d| (s.local_midnight(d), s.local_midnight(d + 1))).collect();
                items.retain(|i| days.iter().any(|(a, b)| i.start < *b && i.end.max(i.start + 1) > *a));
            }
            Ok(json!(items.iter().map(|i| json!({
                "uid": i.uid, "summary": i.summary, "location": i.location, "start": i.start, "end": i.end, "allDay": i.all_day,
                "occurrence": i.occurrence, "recurring": i.recurring, "account": i.account, "calendar": i.calendar,
                "needsReply": i.needs_reply, "status": i.status, "movable": i.movable, "organized": i.organized,
                "private": i.private, "showAs": i.show_as.param(), "answer": i.answer,
            })).collect::<Vec<_>>()))
        })
        .params(r#"{"from"?: date or date-time, "to"?: …} (default: what the calendar shows)"#),
        CommandSpec::new("calendar.search", "Search the calendar", "Calendar › Search", |s, v| {
            // Other people's calendars shown are searched, what's set aside of them too (as
            // `calendar.events` reads them); those not ticked aren't.
            s.bring_back_aside();
            let when = match p::str(v, "when") {
                Some(w) => crate::EventWhen::from_code(w).ok_or_else(|| CmdError::Params(format!("`{w}` is not all, upcoming or past")))?,
                None => crate::EventWhen::All,
            };
            let limit = p::u64(v, "limit").map_or(200, |n| usize::try_from(n).unwrap_or(usize::MAX)).clamp(1, crate::EVENT_HITS_MAX);
            let hits = s.find_events(p::str(v, "query").unwrap_or_default(), when, p::str(v, "account"), p::str(v, "calendar"), limit);
            Ok(json!(hits.iter().map(|h| json!({
                "uid": h.uid, "account": h.account, "calendar": h.calendar, "summary": h.summary, "location": h.location,
                "start": h.start, "end": h.end, "allDay": h.all_day, "occurrence": h.occurrence, "recurring": h.recurring,
                "upcoming": h.upcoming, "categories": h.categories, "private": h.private, "showAs": h.show_as.param(),
            })).collect::<Vec<_>>()))
        })
        .params(
            r#"{"query": words, "quoted phrases", location:, subject:, notes:, organizer:/from:, attendee:/to:, category:, is:private, is:recurring, after:/before: YYYY-MM-DD, "when"?: "all"|"upcoming"|"past", "account"?: string, "calendar"?: string (id or name; default: every calendar shown), "limit"?: number (1 to 1000; default 200)}"#,
        ),
        CommandSpec::new("event.create", "New event", "Calendar › New event", |s, v| {
            let mut e = event_from(s, v, quatrelle_model::ical::CalEvent::default())?;
            let account = match p::str(v, "account") {
                Some(a) => a.to_string(),
                None => s.current_account().map(|a| a.config.id.clone()).ok_or_else(|| CmdError::Disabled("add an account first".into()))?,
            };
            // With guests, the user organizes it.
            if !e.attendees.is_empty() && e.organizer.is_none() {
                e.organizer = Some(organizer_of(s, &account));
            }
            // Exchange Online makes a Teams meeting only in a Microsoft 365 mailbox's calendar.
            e.teams_online &= s.teams_online_kept(&account, p::str(v, "calendar"));
            let r = s.create_event(Some(&account), p::str(v, "calendar"), e.clone())?;
            s.webex_follow(None, &e);
            s.talk_follow(&account, None, &e);
            s.teams_meeting_follow(None, &e);
            // The guests are invited: by the server where it does that, else by mail.
            if let Some(uid) = r.get("uid").and_then(Value::as_str).map(str::to_string) {
                s.tell_guests(&account, &uid, None, true, false)?;
            }
            Ok(r)
        })
        .params(r#"{"summary": string, "start": "YYYY-MM-DD[THH:MM]", "end"?: …, "allDay"?: bool, "location"?: string, "description"?: string, "repeat"?: "daily"|"weekly"|"monthly"|"yearly"|RRULE, "attendees"?: "a@x, Name <b@y>" (invited by mail), "optional"?: … (invited as optional), "rooms"?: "Room <room@x>, …" (rooms booked, from calendar.rooms; the location unless given), "categories"?: [string] | "Work, Clients" (colour it as those categories), "reminder"?: number (minutes before the start; 0 when it starts, up to four weeks) | "none" | null (none), "showAs"?: "free"|"workingElsewhere"|"tentative"|"busy"|"outOfOffice", "private"?: bool, "responses"?: bool (the guests are asked to answer; default true), "newTimes"?: bool (they may propose another time; default true), "account"?: string, "calendar"?: string, "webexId"?: string (the Webex meeting the appointment is for, from webex.createMeeting's answer), "talkLink"?: string (the Talk meeting the appointment is for, the link of talk.createMeeting's answer in this session or the one it has, any other refused; "" removes it, talk.deleteMeeting deletes it), "teamsMeetingId"?: string ("" removes it), "teamsOnline"?: bool (true: Exchange Online makes it a Teams meeting as it's saved, kept only in a Microsoft 365 mailbox's calendar; once there, false is refused), "conference"?: {"url": string, "label"?: string} | null (where to join it online, its calendar's CONFERENCE: a web link; the same link keeps its label unless one is given; null takes it out)}"#).asks_when(|s, v| writes("event.create", s, v)).key("Mod+Shift+A"),
        CommandSpec::new("reminders.list", "Reminders", "File › Reminders", |s, _| {
            let now = s.clock.now;
            Ok(json!(s
                .due_reminders(now)
                .iter()
                .map(|r| json!({
                    "key": r.key, "uid": r.uid, "account": r.account, "summary": r.summary, "location": r.location,
                    "start": r.start, "end": r.end, "allDay": r.all_day, "occurrence": r.occurrence, "due": r.due,
                    "chat": r.chat.as_ref().map(|c| json!({
                        "service": c.service, "chat": c.chat, "message": c.message, "sender": c.sender, "guest": c.guest,
                        "conversation": c.conversation,
                    })),
                }))
                .collect::<Vec<_>>()))
        })
        .params(r#"(the reminders due now; a conversation's message's has "chat": {"service", "chat", "message", "sender", "guest", "conversation"}, opened by talk.openHit for Talk's, by teams.open with its message for Teams')"#),
        CommandSpec::new("reminders.dismiss", "Dismiss", "Reminders", |s, v| {
            let now = s.clock.now;
            let key = p::str(v, "key");
            if let Some(k) = key
                && !s.due_reminders(now).iter().any(|r| r.key == k)
            {
                return Err(CmdError::Params(format!("no reminder `{k}` is due")));
            }
            let n = s.dismiss_reminders(key, now);
            Ok(json!({ "dismissed": n }))
        })
        .params(r#"{"key"?: string (one reminder; none: every one due)}"#),
        CommandSpec::new("reminders.snooze", "Snooze", "Reminders", |s, v| {
            let now = s.clock.now;
            let key = p::req_str(v, "key")?.to_string();
            let Some(r) = s.due_reminders(now).into_iter().find(|r| r.key == key) else {
                return Err(CmdError::Params(format!("no reminder `{key}` is due")));
            };
            // Minutes from now, or `"beforeStart": n` (n minutes before it starts, as Outlook's
            // "0 minutes before start").
            let until = match (p::i64(v, "minutes"), p::i64(v, "beforeStart")) {
                (Some(m), _) if (1..=quatrelle_model::ical::REMINDER_MAX_MINUTES).contains(&m) => now + m * 60,
                (None, Some(b)) if (0..=quatrelle_model::ical::REMINDER_MAX_MINUTES).contains(&b) && r.start - b * 60 > now => r.start - b * 60,
                (None, Some(_)) => return Err(CmdError::Params("that time has passed".into())),
                _ => return Err(CmdError::Params("`minutes` from 1 to four weeks, or `beforeStart`".into())),
            };
            // A conversation's: a new reminder on the server, the old one due until it took it.
            if r.chat.is_some() {
                s.snooze_chat_reminder(&key, until)?;
            } else {
                s.snooze_reminder(&key, until);
            }
            Ok(json!({ "key": key, "until": until }))
        })
        .params(r#"{"key": string, "minutes"?: 1…40320 | "beforeStart"?: minutes before the event starts} (a conversation's message's: Talk's, a new reminder set on its server, due until the server took it; Teams', its new time kept on this computer at once)"#)
        // A conversation's sets a new reminder, as `talk.remind` and `teams.remind` do: asked.
        .asks_when(|_, v| p::str(v, "key").is_some_and(crate::session::pim::is_chat_key)),
        CommandSpec::new("event.update", "Edit event", "Calendar › Event", |s, v| {
            let uid = p::req_str(v, "uid")?.to_string();
            let (account, current, calendar, guests) = s
                .find_event(&uid)
                .map(|(a, e)| (a.to_string(), e.event.clone(), e.calendar.clone(), s.guests_copy(a, e)))
                .ok_or_else(|| s.no_event(&uid))?;
            let mut e = event_from(s, v, current.clone())?;
            if guests {
                s.same_guests(&current, &mut e)?;
            }
            // Marked here: only in a Microsoft 365 mailbox's calendar (one read so stays so).
            if !current.teams_online {
                e.teams_online &= s.teams_online_kept(&account, Some(&calendar));
            }
            // A lone appointment given guests is the user's to organize, as a new one is. One read
            // with guests or an answer of the user's is a colleague's, whatever the server left out.
            if !e.attendees.is_empty() && current.organizer.is_none() && current.attendees.is_empty() && current.my_answer.is_empty() {
                e.organizer = Some(organizer_of(s, &account));
            }
            let r = s.update_event(&uid, |x| *x = e.clone())?;
            // Not from a guest's copy: the meeting itself is as it was.
            if !guests {
                s.webex_follow(Some(&current), &e);
                s.talk_follow(&account, Some(&current), &e);
                s.teams_meeting_follow(Some(&current), &e);
            }
            // The user's own meeting: the guests hear of the change.
            if let Some((account, real)) = s.find_event(&uid).map(|(a, e)| (a.to_string(), e.event.uid.clone())) {
                s.tell_guests(&account, &real, None, p::bool(v, "send").unwrap_or(true), true)?;
            }
            Ok(r)
        })
        .params(r#"{"uid": string, "account"?: string (whose copy, when two of the user's accounts have one), "calendar"?: string (whose copy, when a colleague's calendar opened here has one too: a calendar's id or name, as calendar.events gives it; default the account's own, then one you may change), "send"?: bool (the guests of a meeting you organize hear of the change; default true), … the fields of event.create to change}"#).asks_when(|s, v| writes("event.update", s, v)),
        CommandSpec::new("event.move", "Move event", "Calendar › Event", |s, v| {
            let uid = p::req_str(v, "uid")?.to_string();
            let occurrence = p::i64(v, "occurrence");
            let master = s.find_event(&uid).map(|(_, e)| e.event.clone()).ok_or_else(|| s.no_event(&uid))?;
            // How long it is now: that occurrence's own length when it has one of its own.
            let current = occurrence
                .and_then(|at| s.find_event(&uid).and_then(|(a, _)| s.pim.get(a)).and_then(|p| p.events.iter().find(|e| e.event.uid == master.uid && e.event.recurrence_id == Some(at))))
                .map_or_else(|| master.clone(), |e| e.event.clone());
            let when = |k: &str| -> Result<Option<(i64, bool)>, CmdError> {
                match p::str(v, k) {
                    Some(x) => parse_local(x, &s.clock).map(Some).ok_or_else(|| CmdError::Params(format!("`{x}` is not a date (YYYY-MM-DD or YYYY-MM-DDTHH:MM)"))),
                    // Unix seconds, within the years a date written out can name (sums with one past
                    // them overflowed: a panic in a debug build, a time long past in a release one).
                    None => match v.get(k).and_then(Value::as_i64) {
                        Some(n) if !(-MAX_SECONDS..MAX_SECONDS).contains(&n) => Err(CmdError::Params(format!("`{k}`: {n} is no time a calendar has"))),
                        n => Ok(n.map(|n| (n, false))),
                    },
                }
            };
            let (mut start, _) = when("start")?.ok_or_else(|| CmdError::Params("`start` is needed".into()))?;
            let mut end = match when("end")? {
                Some((t, all_day)) => if all_day && current.all_day { t.saturating_add(86_400) } else { t },
                None => start.saturating_add(current.end.saturating_sub(current.start)),
            };
            if current.all_day {
                // Times kept in the calendar's file are whatever it holds: none overflows here.
                start = start.saturating_sub(start.rem_euclid(86_400));
                end = end.saturating_sub(end.rem_euclid(86_400)).max(start.saturating_add(86_400));
            } else if end < start {
                // An end dragged past the start (upstream issue #318: the start kept before it).
                return Err(CmdError::Params("the end comes before the start".into()));
            }
            s.move_event(&uid, occurrence, start, end, p::bool(v, "send").unwrap_or(true))
        })
        .params(r#"{"uid": string, "account"?: string (whose copy, when two of the user's accounts have one), "calendar"?: string (whose copy, when a colleague's calendar opened here has one too: a calendar's id or name, as calendar.events gives it; default the account's own, then one you may change), "start": "YYYY-MM-DD[THH:MM]" | unix seconds, "end"?: … (else as long as before), "occurrence"?: unix seconds (that occurrence of a recurring event alone, as calendar.events names it), "send"?: bool (the guests of a meeting you organize hear of it; default true)}"#).asks_when(|s, v| writes("event.move", s, v)),
        CommandSpec::new("event.delete", "Delete event", "Calendar › Event", |s, v| {
            let uid = p::req_str(v, "uid")?.to_string();
            // Where it was kept, decided before it's gone: a server that schedules hears of it first.
            let before = s.find_event(&uid).map(|(a, e)| (a.to_string(), e.event.clone(), e.calendar.clone(), e.href.clone()));
            let occurrence = p::i64(v, "occurrence");
            // The guests told unless asked not to (issue #235: as Outlook, the window asks first),
            // with the user's own words when they wrote some.
            let notify = p::bool(v, "notify") != Some(false);
            // A guest's copy of the user's meeting: it alone goes, the meeting stays on.
            let guests = s.find_event(&uid).is_some_and(|(a, e)| s.guests_copy(a, e));
            let before = before.filter(|_| !guests);
            let r = s.delete_event(&uid, occurrence, notify)?;
            if let Some((account, e, _, _)) = &before {
                s.webex_gone(e, occurrence);
                s.talk_gone(account, e, occurrence);
                s.teams_meeting_gone(e, occurrence);
            }
            if let Some((account, mut e, calendar, href)) = before
                && organized_by_me(s, &account, &e)
                && notify
            {
                if let Some(m) = p::str(v, "message") {
                    e.description = m.chars().take(10_000).collect();
                }
                let one = occurrence.filter(|_| e.rrule.is_some());
                // The whole meeting, on Exchange: the server tells the guests it's off as it deletes
                // it, under the meeting's own UID. Mailed from here, the cancellation carried a UID
                // their calendars don't know (and Microsoft 365 sent its own as well).
                if one.is_none() && s.server_tells_guests(&account) {
                    return Ok(r);
                }
                // One occurrence, on Exchange: the server cancels it as it deletes that
                // occurrence, as the whole meeting; a second one from here made two (and one
                // mailed from here reached grommunio's guests as a message with a file).
                if one.is_some() && s.server_cancels_occurrences(&account) {
                    return Ok(r);
                }
                // One occurrence off: the guests are told of that one.
                if let Some(at) = one {
                    let len = e.end.saturating_sub(e.start);
                    e.recurrence_id = Some(at);
                    e.rrule = None;
                    e.start = at;
                    e.end = at.saturating_add(len);
                }
                e.sequence = e.sequence.saturating_add(1);
                s.tell_guests_off(&account, &e, &calendar, &href)?;
            }
            Ok(r)
        })
        .params(r#"{"uid": string, "account"?: string (whose copy, when two of the user's accounts have one), "calendar"?: string (whose copy, when a colleague's calendar opened here has one too: a calendar's id or name, as calendar.events gives it; default the account's own, then one you may change), "occurrence"?: unix seconds (only that occurrence), "notify"?: bool (the guests of one's own meeting told: default true; Exchange tells them itself), "message"?: string (said in the cancellation)}"#).asks(),
        // A meeting its organizer called off stays in the calendar, as Outlook keeps it, until
        // the user removes it: here and on the server, no one told (the organizer knows).
        CommandSpec::new("event.removeCancelled", "Remove from calendar", "Calendar › Event", |s, v| {
            let uid = p::req_str(v, "uid")?.to_string();
            let Some(part) = s.cancelled_part(&uid, p::i64(v, "occurrence")) else {
                if s.find_event(&uid).is_none() {
                    return Err(s.no_event(&uid));
                }
                return Err(CmdError::Disabled("only a meeting its organizer cancelled is removed from the calendar: delete this one".into()));
            };
            let r = s.delete_event(&uid, part, false)?;
            Ok(json!({"removed": r["deleted"], "occurrence": part}))
        })
        .params(r#"{"uid": string, "occurrence"?: unix seconds (the occurrence you are on, as calendar.events names it: removed alone when only it was cancelled), "account"?: string (whose copy, when two of the user's accounts have one), "calendar"?: string (whose copy: a calendar's id or name, as calendar.events gives it)}"#).asks(),
        CommandSpec::new("invite.respond", "Answer the invitation", "Reading pane › Invitation", |s, v| {
            s.respond_to_invite(p::req_str(v, "answer")?, &Telling::from_params(v)?)
        })
            .params(r#"{"answer": "accepted"|"tentative"|"declined", "send"?: bool (the organizer is sent the answer; default true, false keeps it in the calendar), "note"?: string (a few words to the organizer, sent with the answer: 8000 characters at most)}"#)
            .when(has_reading).asks(),
        // A request received for someone else, answered in their name on the meeting in their
        // calendar. They're named by the address the user was shown: never whoever it turns out to be.
        CommandSpec::new("invite.respondFor", "Answer in someone else's name", "Reading pane › Invitation", |s, v| {
            s.respond_for(p::req_str(v, "for")?, p::req_str(v, "answer")?, &Telling::from_params(v)?)
        })
            .params(r#"{"for": string (whom the request was received for: their address, as its card shows it), "answer": "accepted"|"tentative"|"declined", "send"?: bool (the organizer is sent the answer; default true, false keeps it in their calendar), "note"?: string (a few words to the organizer, sent with the answer: 8000 characters at most)} (Exchange and grommunio; what came of it comes in after)"#)
            .when(has_reading).asks(),
        CommandSpec::new("invite.lookAgain", "Look again at their calendar", "Reading pane › Invitation", |s, _| s.look_again())
            .params("(a request received for someone else: how the meeting is in their calendar now)")
            .when(has_reading).asks(),
        CommandSpec::new("invite.apply", "Update the calendar", "Reading pane › Invitation", |s, _| s.apply_invite())
            .params("(an answer from a guest, or a cancellation)")
            .when(has_reading).asks(),
        CommandSpec::new("event.respond", "Answer an invitation", "Calendar › Event", |s, v| {
            let uid = p::req_str(v, "uid")?.to_string();
            s.respond_to_event(&uid, p::req_str(v, "answer")?, &Telling::from_params(v)?)
        })
        .params(r#"{"uid": string, "account"?: string (whose copy, when two of the user's accounts have one), "calendar"?: string (whose copy, when a colleague's calendar opened here has one too: a calendar's id or name, as calendar.events gives it; default the account's own, then one you may change), "answer": "accepted"|"tentative"|"declined", "send"?: bool (the organizer is sent the answer; default true, false keeps it in the calendar), "note"?: string (a few words to the organizer, sent with the answer: 8000 characters at most)}"#).asks(),
        // A meeting the user is invited to, forwarded to someone else (issue #234), by the account
        // whose calendar or open invitation holds it (issue #469). Every refusal comes before
        // anything is sent; one's own meeting takes more guests in its form.
        CommandSpec::new("invite.forward", "Forward meeting", "Reading pane › Invitation", |s, v| {
            let to = crate::session::invite::forward_list(p::req_str(v, "to")?)?;
            s.forward_meeting(to, p::str(v, "uid"), p::str(v, "account"), p::i64(v, "occurrence"))
        })
        .params(r#"{"to": string (addresses, as a recipient box has them), "uid"?: string (a meeting in the calendar; else the open invitation's), "account"?: string (whose copy, when two of the user's accounts have one; else the one whose calendar or open invitation holds it), "calendar"?: string (whose copy, when a colleague's calendar opened here has one too: a calendar's id or name, as calendar.events gives it; default the account's own, then one you may change), "occurrence"?: unix seconds (that occurrence of a series alone, as calendar.events names it)}"#)
        .asks(),
        // A new time proposed to the organizer of a meeting the user is invited to, with a tentative
        // answer or a decline (issue #238). Every refusal comes before anything is answered or sent.
        CommandSpec::new("invite.propose", "Propose new time", "Reading pane › Invitation", |s, v| {
            // Unix seconds, or a date written out (the range is the session's to check).
            let time = |k: &str| match p::str(v, k) {
                Some(x) => parse_local(x, &s.clock).map(|(t, _)| Some(t)).ok_or_else(|| CmdError::Params(format!("`{k}` is not a date (YYYY-MM-DD or YYYY-MM-DDTHH:MM)"))),
                None => Ok(p::i64(v, k)),
            };
            let (start, end) = (time("start")?.ok_or_else(|| CmdError::Params("`start` is required".into()))?, time("end")?);
            s.propose_time(start, end, p::str(v, "uid"), p::str(v, "answer"))
        })
        .params(r#"{"start": unix seconds|string, "end"?: unix seconds|string (else as long as the meeting), "uid"?: string (a meeting in the calendar; else the open invitation's), "answer"?: "tentative"|"declined" (default tentative)}"#)
        .asks(),
        // A guest's proposal of a new time for the user's meeting, taken: the meeting moves and its
        // guests hear of it. Every refusal comes before anything changes or is sent.
        CommandSpec::new("invite.acceptProposal", "Accept proposal", "Reading pane › Invitation", |s, _| s.accept_proposal())
            .params("(a guest's proposal of a new time, in the open message)")
            .when(has_reading).asks(),
        CommandSpec::new("contact.list", "People", "People", |s, v| {
            let q = p::str(v, "query").unwrap_or_default();
            Ok(json!(s.people(q).iter().map(|x| json!({"uid": x.card.uid, "name": x.card.display(), "emails": x.card.emails, "phones": x.card.phones, "org": x.card.org, "title": x.card.title, "account": x.account})).collect::<Vec<_>>()))
        })
        .key("F11")
        .params(r#"{"query"?: string}"#),
        CommandSpec::new("contact.addressBook", "Address book", "Message › Names", |s, v| {
            let source = p::str(v, "source").map_or_else(|| s.prefs.address_book.clone(), str::to_string);
            if s.for_agent() && source.starts_with("directory:") {
                return Err(CmdError::Failed("the organisation's address book is listed by `directory.list`, which asks the user; another is named by `source`".into()));
            }
            let list = s.address_book(&source, p::str(v, "query").unwrap_or_default());
            Ok(json!(list.iter().map(|a| json!({"name": a.name, "email": a.email})).collect::<Vec<_>>()))
        })
        .key("Mod+Shift+B")
        .params(r#"{"query"?: string, "source"?: "all" | "people" | "book:<account>:<book id>" (default: the one it opens with)}"#),
        CommandSpec::new("contact.defaultBook", "Address book to open with", "Message › Names › Address Book", |s, v| {
            let source = p::req_str(v, "source")?.trim().to_string();
            if source != "all" && source != "people" && !s.address_books().iter().any(|(b, _, _)| *b == source) {
                return Err(CmdError::Params(format!("no address book `{source}`")));
            }
            s.prefs.address_book = source;
            Ok(json!({"source": s.prefs.address_book}))
        })
        .params(r#"{"source": "all" | "people" | "book:<account>:<book id>"}"#),
        CommandSpec::new("contact.create", "New contact", "People › New contact", |s, v| {
            picture_kept(s, p::str(v, "account"), None, v)?;
            let c = card_from(v, quatrelle_model::vcard::Card::default())?;
            s.create_card(p::str(v, "account"), c)
        })
        .key("Mod+Shift+C")
        .params(
            r#"{"name": string, "given"?: string, "middle"?: string, "family"?: string, "prefix"?: string, "suffix"?: string, "emails"?: [string] | "a, b", "phones"?: [string | {"value": string, "kind"?: "work"|"home"|"cell"|"fax"|"pager"}], "addresses"?: [{"kind"?: "work"|"home", "street"?, "city"?, "region"?, "postcode"?, "country"?}], "birthday"?: "YYYY-MM-DD" | "", "org"?: string, "department"?: string, "office"?: string, "title"?: string, "profession"?: string, "manager"?: string, "assistant"?: string, "webPages"?: [string | {"value": string, "kind"?: "work"|"home"}], "ims"?: [string | {"value": string, "kind"?: "work"|"home"}], "web"?: string (the first web page), "im"?: string (the first IM address), "nickname"?: string, "spouse"?: string, "anniversary"?: "YYYY-MM-DD" | "", "note"?: string, "categories"?: [string] | "a, b", "photo"?: "data:image/png;base64,…" | "", "account"?: string}"#,
        )
        // A contact's address is one the sender check knows.
        .asks_when(gives_addresses),
        CommandSpec::new("contact.update", "Edit contact", "People › Contact", |s, v| {
            let uid = p::req_str(v, "uid")?.to_string();
            picture_kept(s, None, Some(&uid), v)?;
            let current = s.find_person(&uid).map(|x| x.card).ok_or_else(|| CmdError::Params(format!("no contact `{uid}`")))?;
            let c = card_from(v, current)?;
            s.update_card_picture(&uid, p::str(v, "photo").is_some(), |x| *x = c)
        })
        .params(r#"{"uid": string, … the fields of contact.create to change}"#)
        .asks_when(gives_addresses),
        CommandSpec::new("contact.delete", "Delete contact", "People › Contact", |s, v| {
            let uid = p::req_str(v, "uid")?.to_string();
            s.delete_card(&uid)
        })
        .params(r#"{"uid": string}"#)
        // Gone for good, from its server too: nothing brings it back.
        .asks(),
        CommandSpec::new("contact.favorite", "Add to Favorites", "People › Contact", |s, v| {
            s.favorite_person(p::req_str(v, "email")?, p::bool(v, "on"))
        })
        .params(r#"{"email": string, "on"?: bool (else the opposite of how they stand)}"#),
        CommandSpec::new("contact.photo", "Contact picture", "People › Contact", |s, v| {
            match p::str(v, "uid") {
                Some(uid) => s.fetch_card_photo(uid),
                None => s.fetch_person_photo(p::str(v, "account"), p::str(v, "email").unwrap_or_default()),
            }
        })
        .params(r#"{"uid": string (a contact's own picture, else the directory's)} or {"email": string, "account"?: string} (that of the contact at that address, else the one Exchange's directory keeps for it)"#),
        CommandSpec::new("contact.fromMessage", "Add sender to contacts", "Reading pane", |s, _| {
            let from = s.reading.as_ref().and_then(|r| r.parsed.as_ref()).map(|p| p.from.clone()).ok_or_else(|| CmdError::Disabled("open a message first".into()))?;
            if from.email.trim().is_empty() {
                s.whole_here()?;
            }
            if let Some(existing) = s.people(&from.email).into_iter().find(|x| x.card.emails.iter().any(|e| e.value.eq_ignore_ascii_case(&from.email))) {
                return Ok(json!({"uid": existing.card.uid, "existing": true}));
            }
            let card = quatrelle_model::vcard::Card {
                name: from.name.clone(),
                emails: vec![quatrelle_model::vcard::Typed { value: from.email.clone(), kind: String::new() }],
                ..Default::default()
            };
            let account = s.reading.as_ref().map(|r| r.key.account.clone());
            s.create_card(account.as_deref(), card)
        })
        .when(has_reading)
        .asks(),
        CommandSpec::new("account.compact", "Compact Now", "File › Info › Mailbox settings", |s, v| s.compact_data_file(p::str(v, "account")))
            .params(r#"{"account"?: string} (its data file; the space freed inside it goes back to the disk, as Outlook's Compact Now)"#),
        CommandSpec::new("account.folderSizes", "Folder Size", "File › Info › Mailbox settings", |s, v| s.folder_sizes(p::str(v, "account")))
            .params(r#"{"account"?: string} (each folder's size here and on the server, as Outlook's Folder Size; the answers come in after)"#),
        CommandSpec::new("note.list", "Notes", "Notes", |s, v| {
            let list: Vec<Value> = s
                .notes(p::str(v, "query").unwrap_or(""))
                .into_iter()
                .map(|n| {
                    let note = &n.note;
                    json!({"uid": note.uid, "text": note.text, "color": note.color, "modified": note.modified, "width": note.width, "height": note.height, "account": n.account})
                })
                .collect();
            Ok(json!({"notes": list}))
        })
        .params(r#"{"query"?: string}"#),
        CommandSpec::new("note.create", "New note", "Notes", |s, v| {
            let color = p::u64(v, "color").and_then(|c| u8::try_from(c).ok());
            s.create_note(p::str(v, "account"), p::str(v, "text").unwrap_or(""), color, note_size(v)?)
        })
        .params(r#"{"text"?: string, "color"?: 0|1|2|3|4 (blue, green, pink, yellow, white), "width"?: 160..4000, "height"?: 120..4000 (its window's size, both or neither; else the usual size), "account"?: string}"#),
        CommandSpec::new("note.update", "Edit note", "Notes", |s, v| {
            let color = p::u64(v, "color").and_then(|c| u8::try_from(c).ok());
            s.update_note(p::req_str(v, "uid")?, p::str(v, "text"), color, note_size(v)?)
        })
        .params(r#"{"uid": string, "text"?: string, "color"?: 0|1|2|3|4, "width"?: 160..4000, "height"?: 120..4000 (its window's size, both or neither)}"#),
        CommandSpec::new("note.delete", "Delete note", "Notes", |s, v| s.delete_note(p::req_str(v, "uid")?)).params(r#"{"uid": string}"#).asks(),
    ]);
    all
}

/// A note's window size from command params: `width` and `height` together, each a whole
/// number of pixels within its bounds; anything else refused.
fn note_size(v: &Value) -> Result<Option<(u16, u16)>, CmdError> {
    use quatrelle_model::pim::{NOTE_MAX_SIDE, NOTE_MIN_HEIGHT, NOTE_MIN_WIDTH};
    let side = |k: &str, min: u16| -> Result<Option<u16>, CmdError> {
        let Some(x) = v.get(k) else { return Ok(None) };
        let n = x.as_u64().or_else(|| x.as_f64().filter(|f| f.is_finite() && *f >= 0.0 && f.fract() == 0.0).map(|f| f as u64));
        n.and_then(|n| u16::try_from(n).ok())
            .filter(|n| (min..=NOTE_MAX_SIDE).contains(n))
            .map(Some)
            .ok_or_else(|| CmdError::Params(format!("`{k}` is a whole number from {min} to {NOTE_MAX_SIDE}")))
    };
    match (side("width", NOTE_MIN_WIDTH)?, side("height", NOTE_MIN_HEIGHT)?) {
        (Some(w), Some(h)) => Ok(Some((w, h))),
        (None, None) => Ok(None),
        _ => Err(CmdError::Params("`width` and `height` go together".into())),
    }
}

/// The user, as the organizer of a meeting in `account`.
fn organizer_of(s: &Session, account: &str) -> quatrelle_model::ical::Attendee {
    let (name, email) = s.account(account).map(|a| (a.config.name.clone(), a.config.email.clone())).unwrap_or_default();
    quatrelle_model::ical::Attendee { email, name, partstat: "ACCEPTED".into(), rsvp: false, cutype: String::new(), role: String::new() }
}

/// Why an appointment Exchange Online made a Teams meeting can't be made a plain one again.
const TEAMS_ONLINE_KEPT: &str = "Microsoft 365 keeps an online meeting once it is made";

/// The most guests in one of a meeting's lists (its guests, those who needn't come, its rooms): as
/// many as a server's lists are read with. Cut to fewer (200), those past the cut were taken off the
/// meeting on the server too as it was saved (adapted from upstream 9243904a).
const GUESTS_MAX: usize = 500;

/// Whether a conference's link is a Webex room's or a scheduled Webex meeting's.
fn webex_link(url: &str) -> bool {
    quatrelle_model::ical::is_webex_link(url) || quatrelle_model::ical::webex_join_host(url).is_some()
}

/// The Webex an event holds: its scheduled meeting's id, and its conference's link when that is
/// Webex's.
fn webex_of(e: &quatrelle_model::ical::CalEvent) -> (Option<String>, Option<String>) {
    (e.webex_id.clone(), e.conference.as_ref().map(|c| c.url.clone()).filter(|u| webex_link(u)))
}

/// An event from command params, starting from `e` (what's not given stays).
pub(super) fn event_from(s: &Session, v: &Value, mut e: quatrelle_model::ical::CalEvent) -> Result<quatrelle_model::ical::CalEvent, CmdError> {
    let when = |k: &str| -> Result<Option<(i64, bool)>, CmdError> {
        match p::str(v, k) {
            Some(x) => {
                parse_local(x, &s.clock).map(Some).ok_or_else(|| CmdError::Params(format!("`{x}` is not a date (YYYY-MM-DD or YYYY-MM-DDTHH:MM)")))
            }
            // Unix seconds, within the years a date written out can name (sums with one past
            // them overflowed: a panic in a debug build, a time long past in a release one).
            None => match v.get(k).and_then(Value::as_i64) {
                Some(n) if !(-MAX_SECONDS..MAX_SECONDS).contains(&n) => Err(CmdError::Params(format!("`{k}`: {n} is no time a calendar has"))),
                n => Ok(n.map(|n| (n, false))),
            },
        }
    };
    let length = e.end.saturating_sub(e.start);
    let was_all_day = e.all_day;
    if let Some((t, all_day)) = when("start")? {
        e.start = t;
        e.all_day = p::bool(v, "allDay").unwrap_or(all_day);
        e.end = t.saturating_add(length.max(if e.all_day { 86_400 } else { 3600 }));
    } else if let Some(a) = p::bool(v, "allDay") {
        e.all_day = a;
    }
    if let Some((t, all_day)) = when("end")? {
        // An all-day end date is the last day shown: the event ends the day after.
        e.end = if all_day && e.all_day { t.saturating_add(86_400) } else { t };
    }
    if e.all_day {
        // Times kept in the calendar's file are whatever it holds: none overflows here.
        e.start = e.start.saturating_sub(e.start.rem_euclid(86_400));
        e.end = e.end.saturating_sub(e.end.rem_euclid(86_400)).max(e.start.saturating_add(86_400));
    } else if e.tzid.is_empty()
        && (e.uid.is_empty() || v.get("start").is_some() || v.get("end").is_some() || e.all_day != was_all_day)
        && let Some(zone) = s.clock.zone.and_then(|z| z.name())
    {
        // In the user's zone: it repeats at the same time of day there, summer or winter. Only
        // when the time is being set, or the event is new (no uid yet): a zoneless series repeats at the same UTC time, and an edit
        // of anything else (Show As, Private, categories...) mustn't give it a zone, or its
        // occurrences across a summer/winter change would move by an hour.
        e.tzid = zone.to_string();
    }
    for (k, field) in [("summary", &mut e.summary), ("location", &mut e.location), ("description", &mut e.description)] {
        if let Some(x) = p::str(v, k) {
            *field = x.chars().take(10_000).collect();
        }
    }
    // The guests (required and optional people) and the rooms booked (resource attendees, which
    // book themselves on Exchange): each list replaces its own kind and leaves the others as they
    // were.
    for (key, resource, optional) in [("attendees", false, false), ("optional", false, true), ("rooms", true, false)] {
        let Some(list) = p::str(v, key) else { continue };
        let people = quatrelle_model::addr::parse_list(list).map_err(|bad| CmdError::Params(format!("not an email address: {bad}")))?;
        // The list the meeting has goes through whole, as the form sends it at each save: it came
        // with more (a calendar server's, a file's).
        let kind = |a: &quatrelle_model::ical::Attendee| a.is_resource() == resource && (resource || a.is_optional() == optional);
        let as_it_is = || {
            let now: Vec<&str> = e.attendees.iter().filter(|a| kind(a)).map(|a| a.email.as_str()).collect();
            now.len() == people.len() && now.iter().zip(&people).all(|(a, b)| a.eq_ignore_ascii_case(&b.email))
        };
        if people.len() > GUESTS_MAX && !as_it_is() {
            return Err(CmdError::Params(format!("`{key}`: at most {GUESTS_MAX} people")));
        }
        // Best effort, by the rooms field's own rule: a kind the session knows that Rooms doesn't
        // take, even typed in full (a list, a group, a folder), is no room. An address it doesn't
        // know goes through (the server has the last word).
        if resource && let Some(a) = people.iter().find(|a| !Accepts::ROOMS.takes_typed(s.addressee_kind(None, &a.email))) {
            return Err(CmdError::Params(format!("not a room: {}", a.email)));
        }
        let before = std::mem::take(&mut e.attendees);
        let (mine, others): (Vec<_>, Vec<_>) = before.into_iter().partition(kind);
        let mut kept: Vec<quatrelle_model::ical::Attendee> = people
            .into_iter()
            .map(|a| {
                let known = mine.iter().find(|b| b.email.eq_ignore_ascii_case(&a.email));
                quatrelle_model::ical::Attendee {
                    partstat: known.map_or_else(|| "NEEDS-ACTION".to_string(), |k| k.partstat.clone()),
                    rsvp: known.is_none_or(|k| k.rsvp),
                    // A room booked is a `ROOM`, equipment the server listed a `RESOURCE`.
                    cutype: known.map_or_else(
                        || match resource {
                            true if s.is_equipment(None, &a.email) => "RESOURCE".to_string(),
                            true => "ROOM".to_string(),
                            false => String::new(),
                        },
                        |k| k.cutype.clone(),
                    ),
                    role: if optional { quatrelle_model::ical::OPTIONAL.to_string() } else { String::new() },
                    email: a.email,
                    name: a.name,
                }
            })
            .collect();
        // A room named without its name keeps the one it had.
        for a in kept.iter_mut().filter(|a| a.name.is_empty()) {
            if let Some(known) = mine.iter().find(|b| b.email.eq_ignore_ascii_case(&a.email)) {
                a.name = known.name.clone();
            }
        }
        e.attendees = if resource { others.into_iter().chain(kept).collect() } else { kept.into_iter().chain(others).collect() };
    }
    // A meeting in a room is held there: the rooms' names become the place, unless a place was
    // given with them (the form always gives one). Equipment is no place.
    if p::str(v, "rooms").is_some() && p::str(v, "location").is_none() {
        let names: Vec<&str> = e
            .attendees
            .iter()
            .filter(|a| a.is_resource() && !s.is_equipment(None, &a.email))
            .map(|a| if a.name.is_empty() { a.email.as_str() } else { a.name.as_str() })
            .collect();
        if !names.is_empty() {
            e.location = names.join("; ");
        }
    }
    if let Some(list) = categories(v) {
        e.categories = list;
    }
    // Its reminder: minutes before the start (0: when it starts), `null` or "none" for none,
    // nothing for "leave it as it is". It's the event's own field (`CalEvent::reminder`: read and
    // written as its `VALARM`, and to Exchange), never an alarm left among its `extra` lines.
    match v.get("reminder") {
        Some(Value::Null) => e.reminder = None,
        Some(Value::String(x)) if matches!(x.trim(), "" | "none") => e.reminder = None,
        Some(x) => match x.as_i64().or_else(|| x.as_str().and_then(|t| t.trim().parse().ok())) {
            Some(m) if (0..=quatrelle_model::ical::REMINDER_MAX_MINUTES).contains(&m) => e.reminder = Some(m),
            _ => return Err(CmdError::Params("`reminder` is minutes before the start (0 to four weeks) or none".into())),
        },
        None => {}
    }
    // Outlook's Show As, Private, and what the guests are asked (Response Options).
    if let Some(x) = p::str(v, "showAs") {
        e.show_as = quatrelle_model::ical::ShowAs::from_param(x)
            .ok_or_else(|| CmdError::Params(format!("`{x}`: show as free, workingElsewhere, tentative, busy or outOfOffice")))?;
    }
    let webex_before = webex_of(&e);
    if let Some(id) = p::str(v, "webexId") {
        if !id.is_empty() && !quatrelle_model::ical::valid_webex_id(id) {
            return Err(CmdError::Params("`webexId` is not a Webex meeting id".into()));
        }
        e.webex_id = Some(id).filter(|id| !id.is_empty()).map(str::to_string);
    }
    // The Talk meeting made for it (`talk.createMeeting`'s answer, its link); "" takes it out.
    // Only the appointment's own meeting or one made in this session: a link brought from
    // anywhere else would make Quatrelle act on a conversation nobody asked it to follow.
    if let Some(link) = p::str(v, "talkLink") {
        if !link.is_empty() && quatrelle_model::talk_link_parts(link).is_none() {
            return Err(CmdError::Params("`talkLink` is not a Talk meeting's link (https://…/call/…)".into()));
        }
        if !link.is_empty() && e.talk_link.as_deref() != Some(link) && !s.talk.sent.contains_key(link) {
            return Err(CmdError::Params("`talkLink` is neither this appointment's Talk meeting nor one talk.createMeeting made".into()));
        }
        e.talk_link = Some(link).filter(|l| !l.is_empty()).map(str::to_string);
    }
    // The Teams meeting made for it (`event.teamsMeeting`'s answer); "" takes it out.
    if let Some(id) = p::str(v, "teamsMeetingId") {
        if !id.is_empty() && !quatrelle_model::pim::teams::valid_teams_meeting_id(id) {
            return Err(CmdError::Params("`teamsMeetingId` is not a Teams meeting id".into()));
        }
        e.teams_meeting_id = Some(id).filter(|id| !id.is_empty()).map(str::to_string);
    }
    // Made a Teams meeting by Exchange Online (`true`), which `event.create` and `event.update`
    // keep only in a Microsoft 365 mailbox's calendar. Once it's there, it can't be taken off.
    let marking = match v.get("teamsOnline") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(true)) => !e.teams_online,
        Some(Value::Bool(false)) if e.teams_online => return Err(CmdError::Params(TEAMS_ONLINE_KEPT.into())),
        Some(Value::Bool(false)) => false,
        Some(_) => return Err(CmdError::Params("`teamsOnline` is true or false".into())),
    };
    e.teams_online |= marking;
    // Exchange Online's meeting and one asked of Teams never go together: refused when the params
    // bring either.
    if e.teams_online && e.teams_meeting_id.is_some() && (marking || p::str(v, "teamsMeetingId").is_some_and(|id| !id.is_empty())) {
        return Err(CmdError::Params("a Teams meeting Exchange Online makes and one Quatrelle asked for don't go together: remove one first".into()));
    }
    // Where to join it online (RFC 7986 `CONFERENCE`): `null` takes it out. The link it has
    // already keeps the features its calendar named, and its label unless one is given.
    let refused = || CmdError::Params("`conference` is {\"url\": a web link, \"label\"?: string} or null".into());
    match v.get("conference") {
        None => {}
        Some(Value::Null) => e.conference = None,
        Some(Value::Object(c)) => {
            let url = c.get("url").and_then(Value::as_str).ok_or_else(refused)?;
            let label = match c.get("label") {
                None | Some(Value::Null) => None,
                Some(Value::String(l)) => Some(l.as_str()),
                Some(_) => return Err(refused()),
            };
            let mut new = quatrelle_model::ical::Conference::new(url, label.unwrap_or("")).ok_or_else(refused)?;
            if let Some(had) = e.conference.as_ref().filter(|had| had.url == new.url) {
                new.features = had.features.clone();
                if label.is_none() {
                    new.label = had.label.clone();
                }
            }
            e.conference = Some(new);
        }
        Some(_) => return Err(refused()),
    }
    // A Teams meeting and a Webex meeting or room exclude each other: nothing falls back to the
    // other unseen. Refused only when the params bring one of them, so that an event read with
    // both can still be changed.
    let brings = |k: &str| v.get(k).is_some_and(|x| !x.is_null() && x.as_str() != Some(""));
    let webex = e.webex_id.is_some() || e.conference.as_ref().is_some_and(|c| webex_link(&c.url));
    if e.teams_meeting_id.is_some() && webex && ["teamsMeetingId", "webexId", "conference"].into_iter().any(brings) {
        return Err(CmdError::Params("a Teams meeting and a Webex meeting or room don't go together: remove one first".into()));
    }
    // So do the mark for Exchange Online and a Webex meeting or room: refused when the params
    // bring the mark beside one, or a Webex the marked event didn't have. One read with both (a
    // tenant may make every meeting a Teams one) is still saved while its Webex stays as it was.
    let (id, link) = webex_of(&e);
    let new = |now: Option<String>, was: &Option<String>| now.is_some() && now != *was;
    if e.teams_online && webex && (marking || new(id, &webex_before.0) || new(link, &webex_before.1)) {
        return Err(CmdError::Params("a Teams meeting and a Webex meeting or room don't go together: remove one first".into()));
    }
    if let Some(b) = p::bool(v, "private") {
        e.private = b;
        if !b {
            e.private_kind = Default::default();
        }
    }
    if let Some(b) = p::bool(v, "responses") {
        e.no_responses = !b;
    }
    if let Some(b) = p::bool(v, "newTimes") {
        e.no_new_times = !b;
    }
    match p::str(v, "repeat").map(str::trim) {
        // No repeat: none of a file's added dates either.
        Some("" | "none" | "never") => (e.rrule, e.rdates) = (None, Vec::new()),
        Some(r @ ("daily" | "weekly" | "monthly" | "yearly")) => e.rrule = Some(format!("FREQ={}", r.to_ascii_uppercase())),
        Some(r) if r.to_ascii_uppercase().starts_with("FREQ=") && r.len() < 500 => e.rrule = Some(r.to_string()),
        Some(r) => return Err(CmdError::Params(format!("`{r}` is not a repeat"))),
        None => {}
    }
    Ok(e)
}

/// The categories given (`[string]` or `"Work, Clients"`), at most 20 of 100 characters.
pub(super) fn categories(v: &Value) -> Option<Vec<String>> {
    let mut list: Vec<String> = match v.get("categories")? {
        Value::String(x) => x.split([',', ';']).map(str::trim).filter(|c| !c.is_empty()).map(str::to_string).collect(),
        Value::Array(a) => a.iter().filter_map(Value::as_str).map(str::trim).filter(|c| !c.is_empty()).map(str::to_string).collect(),
        _ => return None,
    };
    list.dedup();
    Some(list.into_iter().take(20).map(|c| c.chars().take(100).collect()).collect())
}

/// Whether `contact.create` or `contact.update` with `v` gives a contact addresses: the sender
/// check takes a contact's for known, and their mail's web pictures may load by themselves.
fn gives_addresses(_s: &Session, v: &Value) -> bool {
    v.get("emails").is_some_and(|e| !e.is_null())
}

/// Whether the event's command `id` writes to someone, run with `v` as things are: guests
/// invited, or those of the user's meeting told of its change ([`Session::agent_writes_to`]).
fn writes(id: &str, s: &Session, v: &Value) -> bool {
    !s.agent_writes_to(id, v).is_empty()
}

/// The user organizes this event and it has guests to tell.
pub(super) fn organized_by_me(s: &Session, account: &str, e: &quatrelle_model::ical::CalEvent) -> bool {
    s.organizes_in(account, e)
}
