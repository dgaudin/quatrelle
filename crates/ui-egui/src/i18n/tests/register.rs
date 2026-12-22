// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Catalog tests: each language speaks to the user one way and names the calendar and a meeting
//! one way, as most of its catalog does, in the lines of the calendar's options and of meetings.

use super::super::LANGUAGES;

/// The words that one language uses for what the rest of its catalog says otherwise: the
/// familiar "you" where the catalog is formal (Spanish, Dutch), the formal one where it's
/// familiar (Chinese), another word for the calendar (Japanese, traditional Chinese) or for a
/// meeting (Korean, whose invitations say 모임), or for one occurrence of a series (Italian, whose
/// Forward this occurrence says ripetizione).
const ODD: &[(&str, &[&str])] = &[
    ("es", &["tu servidor", "tu buzón", "tu calendario", "tu respuesta", "Tu mensaje"]),
    ("nl", &["je server", "je agenda", "je postvak", "je antwoord", "je bericht", "Je bericht"]),
    ("zh-hans", &["您"]),
    ("zh-hant", &["您", "日曆"]),
    ("ja", &["カレンダー"]),
    ("ko", &["회의"]),
    ("it", &["ricorrenza"]),
];

/// The lines in question: the calendar's options (work days and hours, its weeks, its time
/// zone) and the meetings' cards, forms and refusals.
const LINES: &[&str] = &[
    "Put invitations in the calendar and record answers as they arrive",
    "A new invitation goes in unanswered, and nothing is sent until you answer. Not for Exchange, Microsoft 365 and grommunio accounts: their server does it.",
    "The calendar's weeks start on it",
    "Work time taken from your mailbox",
    "Work time taken from your calendar server",
    "Your server's: the hours run past midnight in this computer's",
    "The organizer didn't take the new time you proposed.",
    "The meeting is at that time already.",
    "The meeting isn't in your calendar.",
    "Proposal accepted: the meeting is at {when} now.",
    "This occurrence of “{meeting}” moves to {when}.",
    "say who to forward it to: not yourself, nor someone already invited",
    "the proposal isn't for a meeting you organize from this account",
    "Exchange refused your answer to {summary}: {error}. Answer it in Outlook on the web.",
    "Exchange refused your answer to {summary}: {error}. Answer it in Outlook on the web. Your message is in Sync Issues › Conflicts.",
    "{item} — your message wasn't sent ({account})",
    "The server refused your answer to {item}, so your message to its organizer wasn't sent.\n\nAccount: {account}\nIn: {place}\nWhen: {when}\n\nYour message:\n\n{note}",
    "Copy your message",
    "Answer again…",
    "Send only the answer",
];

#[test]
fn the_calendar_and_meeting_lines_keep_the_catalogs_register_and_words() {
    for (code, odd) in ODD {
        let Some(lang) = LANGUAGES.iter().find(|l| l.code == *code) else { panic!("no language {code}") };
        let catalog = lang.catalog();
        for key in LINES {
            let line = catalog.get(*key).unwrap_or_else(|| panic!("{code}: no line for {key}"));
            for word in *odd {
                assert!(!line.contains(word), "{code}: “{word}” in “{line}” ({key})");
            }
        }
    }
}
