// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What an Undo an agent asks for takes back, in the question's words: how many messages go back
//! and between which folders, which copies go to Deleted Items or for good.

use quatrelle_engine::agents::{UndoPlace, UndoSaid};

use super::*;

/// The most lines it takes: past them, how many more there are.
const LINES: usize = 5;

/// The next Undo in words, a line for each thing it does; none when there is nothing to undo.
pub(super) fn in_words(s: &Session) -> Vec<String> {
    let does = s.agent_undo().map(|u| u.does).unwrap_or_default();
    let mut out: Vec<String> = does.iter().take(LINES).map(|d| line(s, d)).collect();
    if let Some(more) = does.len().checked_sub(LINES).filter(|n| *n > 0) {
        out.push(tf!("and {n} more", n = more));
    }
    out
}

fn account(s: &Session, id: &str) -> String {
    s.account(id).map_or_else(|| id.to_string(), |a| a.shown_name().to_string())
}

/// `Inbox (me@example.com)`; the account alone when the folder isn't known.
fn place(s: &Session, (id, path): &UndoPlace) -> String {
    match s.folder(id, path) {
        Some(f) => format!("{} ({})", i18n::folder(f), account(s, id)),
        None => account(s, id),
    }
}

fn line(s: &Session, does: &UndoSaid) -> String {
    match does {
        UndoSaid::Back { n, from, to } => tf!("Messages going back: {n}, from {from} to {to}", n = n, from = place(s, from), to = place(s, to)),
        UndoSaid::Trash { n, account: a } => tf!("Copies going to Deleted Items: {n}, in {account}", n = n, account = account(s, a)),
        UndoSaid::ForGood { n, account: a } => tf!("Copies deleted for good: {n}, in {account}", n = n, account = account(s, a)),
        UndoSaid::Marks { n } => tf!("Messages getting back the marks they had: {n}", n = n),
        UndoSaid::Event { name, start } => {
            let when = i18n::date(&quatrelle_engine::model::dates::full_time(*start, &s.clock));
            tf!("“{name}” goes back to {when}", name = name, when = when)
        }
        UndoSaid::Subject(subject) => tf!("The subject goes back to “{subject}”", subject = subject),
    }
}
