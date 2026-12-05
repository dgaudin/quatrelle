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
    pub accepted: String,
    pub tentative: String,
    pub declined: String,
    pub accepted_body: String,
    pub tentative_body: String,
    pub declined_body: String,
    /// A date as Quatrelle writes it (`Tue 2026-11-24 17:00`), in the window's language.
    pub date: fn(&str) -> String,
    /// The five categories a new profile starts with, by name (`organize::default_categories`).
    pub categories: [String; 5],
    /// A printed message's header and notes (Print, Save as PDF; upstream issue #291).
    pub print: PrintWords,
}

/// The words a printed message has of Quatrelle's own, in the window's language.
#[derive(Clone, Debug)]
pub struct PrintWords {
    pub from: String,
    pub to: String,
    pub cc: String,
    pub date: String,
    pub attachments: String,
    /// At the end of a message too long for the pages.
    pub cut: String,
}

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
            accepted: s("Accepted: {summary}"),
            tentative: s("Tentative: {summary}"),
            declined: s("Declined: {summary}"),
            accepted_body: s("{who} accepted the invitation to {summary}."),
            tentative_body: s("{who} tentatively accepted the invitation to {summary}."),
            declined_body: s("{who} declined the invitation to {summary}."),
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
