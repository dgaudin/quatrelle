// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The words of the meeting mail Quatrelle writes (issue #235): invitations and their updates,
//! cancellations and answers, in the language the window is in (the window gives them; English
//! here, for the CLI and tests). Each is a template with `{name}`s filled in.

/// What meeting mail says, by template.
#[derive(Clone, Debug)]
pub struct MailWords {
    pub invitation: String,
    pub updated: String,
    pub cancelled: String,
    pub cancelled_on: String,
    pub cancelled_body: String,
    pub cancelled_on_body: String,
    pub when: String,
    pub place: String,
    pub forward: String,
    pub forwarded_body: String,
    pub accepted: String,
    pub tentative: String,
    pub declined: String,
    pub accepted_body: String,
    pub tentative_body: String,
    pub declined_body: String,
    pub proposed: String,
    pub proposed_body: String,
    /// A date as Quatrelle writes it (`Tue 2026-11-24 17:00`), in the window's language.
    pub date: fn(&str) -> String,
    /// The five categories a new profile starts with, by name (`organize::default_categories`).
    pub categories: [String; 5],
    /// A printed message's header and notes (Print, Save as PDF; upstream issue #291).
    pub print: PrintWords,
}

/// The words a printed message, event, contact, task or list has of Quatrelle's own, in the
/// window's language.
#[derive(Clone, Debug)]
pub struct PrintWords {
    pub from: String,
    pub to: String,
    pub cc: String,
    pub date: String,
    pub attachments: String,
    /// At the end of a message too long for the pages.
    pub cut: String,
    /// Before the text of one that couldn't be laid out as it reads.
    pub alone: String,
    /// One of [`PRINT_WORDS`] in the window's language (as it is, in English).
    pub word: fn(&str) -> String,
    /// The months' names, January first.
    pub months: [String; 12],
    /// The window's language is written from the right: lists and headers start there.
    pub rtl: bool,
    /// A size as people read it there (`12 KB`).
    pub size: fn(u64) -> String,
    /// A folder's and a category's name as the window shows it (`Inbox`, `Work`: a name of the
    /// user's own stays).
    pub folder: fn(&str) -> String,
    pub category: fn(&str) -> String,
}

/// The English words Calendar, People and Tasks print with, each translated by
/// [`PrintWords::word`] (upstream issue #329).
pub const PRINT_WORDS: &[&str] = &[
    "(no title)",
    "{n} more",
    "(no subject)",
    "Accepted",
    "All day",
    "Anniversary",
    "Attendees: {names}",
    "Birthday",
    "Business",
    "Account",
    "Calendar",
    "Cancelled: {title}",
    "Categories",
    "Company",
    "Cc",
    "Completed",
    "Confidential",
    "Contacts",
    "Declined",
    "Deferred",
    "Department",
    "Due date",
    "Email",
    "Flagged",
    "From",
    "Ends",
    "Expires",
    "In folder",
    "Personal",
    "Private",
    "Sensitivity",
    "Sent on",
    "Every day",
    "Every month",
    "Every week",
    "Every year",
    "Fax",
    "High",
    "Home",
    "In Progress",
    "Instant messaging",
    "Job title",
    "Location",
    "Low",
    "Mobile",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
    "Name",
    "Nickname",
    "No answer yet",
    "Normal",
    "Not Started",
    "Organizer: {name}",
    "Other",
    "Pager",
    "Phone",
    "Priority",
    "Profession",
    "Reminder",
    "Received",
    "Repeats",
    "Size",
    "Start date",
    "Starts",
    "Status",
    "Subject",
    "Tasks",
    "Tentative",
    "To",
    "To do",
    "Waiting on someone else",
    "Web page",
    "{month} {year}",
    "{n}% complete",
    "{weekday}, {day} {month} {year}",
];

/// The months' names in English.
pub const MONTH_NAMES: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

impl Default for PrintWords {
    fn default() -> Self {
        let s = |x: &str| x.to_string();
        PrintWords {
            from: s("From"),
            to: s("To"),
            cc: s("Cc"),
            date: s("Date"),
            attachments: s("Attachments"),
            cut: s("(The rest of the message didn't fit in this document.)"),
            alone: s("(This message is too complex to be printed as it reads: here is its text alone.)"),
            word: same,
            months: MONTH_NAMES.map(String::from),
            rtl: false,
            size: |bytes| format!("{} KB", bytes.div_ceil(1024)),
            folder: same,
            category: same,
        }
    }
}

fn same(s: &str) -> String {
    s.to_string()
}

impl Default for MailWords {
    fn default() -> Self {
        let s = |x: &str| x.to_string();
        MailWords {
            invitation: s("Invitation: {summary}"),
            updated: s("Updated: {summary}"),
            cancelled: s("Cancelled: {summary}"),
            cancelled_on: s("Cancelled: {summary} ({when})"),
            cancelled_body: s("{summary} has been cancelled."),
            cancelled_on_body: s("{summary} on {when} has been cancelled."),
            when: s("When: {when}"),
            place: s("Where: {place}"),
            forward: s("Fwd: {summary}"),
            forwarded_body: s("{who} forwarded you this meeting, organized by {organizer}."),
            accepted: s("Accepted: {summary}"),
            tentative: s("Tentative: {summary}"),
            declined: s("Declined: {summary}"),
            accepted_body: s("{who} accepted the invitation to {summary}."),
            tentative_body: s("{who} tentatively accepted the invitation to {summary}."),
            declined_body: s("{who} declined the invitation to {summary}."),
            proposed: s("New time proposed: {summary}"),
            proposed_body: s("{who} proposes a new time for {summary}: {when}."),
            date: same,
            categories: [s("Important"), s("Work"), s("Personal"), s("To do"), s("Later")],
            print: PrintWords::default(),
        }
    }
}

impl MailWords {
    /// A template with its `{name}`s filled in (a value's own braces are left as they are).
    pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
        crate::fill(template, values)
    }

    /// A time as meeting mail writes it: Quatrelle's way, in the window's language.
    pub fn time(&self, t: i64, clock: &quatrelle_model::dates::Clock) -> String {
        (self.date)(&quatrelle_model::dates::full_time(t, clock))
    }

    /// The `When:` line, and the `Where:` one when there's a place.
    pub fn when_where(&self, when: &str, place: &str) -> String {
        let mut out = MailWords::fill(&self.when, &[("when", when)]);
        if !place.is_empty() {
            out.push('\n');
            out.push_str(&MailWords::fill(&self.place, &[("place", place)]));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_template_is_filled_and_nothing_else() {
        assert_eq!(MailWords::fill("Invitation: {summary}", &[("summary", "Mix {v2}")]), "Invitation: Mix {v2}");
        assert_eq!(
            MailWords::fill("{who} declined the invitation to {summary}.", &[("who", "Ann"), ("summary", "Bo")]),
            "Ann declined the invitation to Bo."
        );
        assert_eq!(MailWords::fill("{unknown} {", &[("who", "x")]), "{unknown} {");
        assert_eq!(MailWords::fill("", &[]), "");
        let w = MailWords::default();
        assert_eq!(w.when_where("Tue 2026-11-24 17:00", ""), "When: Tue 2026-11-24 17:00");
        assert_eq!(w.when_where("x", "Room 2"), "When: x\nWhere: Room 2");
    }
}
