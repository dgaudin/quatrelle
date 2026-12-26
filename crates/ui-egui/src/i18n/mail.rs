// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What the meeting mail Quatrelle writes says, in the window's language (issue #235:
//! invitations, updates, cancellations and answers went in English, dates too): the engine's
//! templates, translated here, and the default categories.

use quatrelle_engine::MailWords;

/// The words for the current language.
pub fn mail_words() -> MailWords {
    MailWords {
        invitation: tl!("Invitation: {summary}").into(),
        updated: tl!("Updated: {summary}").into(),
        cancelled: tl!("Cancelled: {summary}").into(),
        cancelled_on: tl!("Cancelled: {summary} ({when})").into(),
        cancelled_body: tl!("{summary} has been cancelled.").into(),
        cancelled_on_body: tl!("{summary} on {when} has been cancelled.").into(),
        when: tl!("When: {when}").into(),
        place: tl!("Where: {place}").into(),
        forward: tl!("Fwd: {summary}").into(),
        forwarded_body: tl!("{who} forwarded you this meeting, organized by {organizer}.").into(),
        accepted: tl!("Accepted: {summary}").into(),
        tentative: tl!("Tentative: {summary}").into(),
        declined: tl!("Declined: {summary}").into(),
        accepted_body: tl!("{who} accepted the invitation to {summary}.").into(),
        tentative_body: tl!("{who} tentatively accepted the invitation to {summary}.").into(),
        declined_body: tl!("{who} declined the invitation to {summary}.").into(),
        proposed: tl!("New time proposed: {summary}").into(),
        proposed_body: tl!("{who} proposes a new time for {summary}: {when}.").into(),
        date: super::date,
        categories: [tl!("Important"), tl!("Work"), tl!("Personal"), tl!("To do"), tl!("Later")].map(String::from),
        print: quatrelle_engine::PrintWords {
            from: tl!("From").into(),
            to: tl!("To").into(),
            cc: tl!("Cc").into(),
            date: tl!("Date").into(),
            attachments: tl!("Attachments").into(),
            cut: tl!("(The rest of the message didn't fit in this document.)").into(),
            alone: tl!("(This message is too complex to be printed as it reads: here is its text alone.)").into(),
            // Calendar, People and Tasks' words, each in the catalogs (`PRINT_WORDS`).
            word: |e| crate::i18n::t(e).to_string(),
            months: quatrelle_engine::MONTH_NAMES.map(|m| crate::i18n::tc("month", m).to_string()),
            rtl: crate::i18n::current().rtl(),
            size: crate::widgets::size_text,
            folder: |name| crate::i18n::tc("folder", name).to_string(),
            category: |name| crate::i18n::category(name).to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, set_current};

    /// Every template keeps the names it's filled with, in every language (a translation that
    /// lost `{summary}` would send a subject without the meeting's name).
    #[test]
    fn every_language_keeps_the_names_filled_in() {
        let english = MailWords::default();
        let pairs = |w: &MailWords| {
            vec![
                w.invitation.clone(),
                w.updated.clone(),
                w.cancelled.clone(),
                w.cancelled_on.clone(),
                w.cancelled_body.clone(),
                w.cancelled_on_body.clone(),
                w.when.clone(),
                w.place.clone(),
                w.forward.clone(),
                w.forwarded_body.clone(),
                w.accepted.clone(),
                w.tentative.clone(),
                w.declined.clone(),
                w.accepted_body.clone(),
                w.tentative_body.clone(),
                w.declined_body.clone(),
                w.proposed.clone(),
                w.proposed_body.clone(),
            ]
        };
        let names = |s: &str| {
            let mut n: Vec<String> = s.split('{').skip(1).filter_map(|x| x.split_once('}').map(|(a, _)| a.to_string())).collect();
            n.sort();
            n
        };
        set_current(Lang::EN);
        let en = mail_words();
        assert_eq!(pairs(&en), pairs(&english), "English as the engine's own");
        for lang in Lang::for_picker() {
            set_current(lang);
            let w = mail_words();
            for (theirs, ours) in pairs(&w).iter().zip(pairs(&english)) {
                assert_eq!(names(theirs), names(&ours), "{}: {theirs}", lang.code());
            }
        }
        set_current(Lang::EN);
    }
}
