// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What an Undo an agent asks for takes back: the last change made, said in the question, and
//! what tells it from any other, so that a yes is never for a change made meanwhile.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use quatrelle_model::{MessageKey, Op};

use crate::Session;
use crate::session::Undo;

/// The most changes made together that are looked through for what they did.
const DEEP: usize = 4;

/// An account and a folder's path in it.
pub type UndoPlace = (String, String);

/// One thing an Undo does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoSaid {
    /// This many messages go back.
    Back { n: usize, from: UndoPlace, to: UndoPlace },
    /// This many copies go to the Deleted Items of `account`.
    Trash { n: usize, account: String },
    /// This many copies are deleted for good: `account` has no Deleted Items.
    ForGood { n: usize, account: String },
    /// This many messages get back the marks they had.
    Marks { n: usize },
    /// An event goes back to when it was (Unix seconds).
    Event { name: String, start: i64 },
    /// A message gets back the subject it had.
    Subject(String),
}

/// What the next Undo is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentUndo {
    /// What tells it from another.
    pub stamp: String,
    pub does: Vec<UndoSaid>,
}

impl Session {
    /// What the next Undo takes back; none when there is nothing to undo.
    pub fn agent_undo(&self) -> Option<AgentUndo> {
        let last = self.undo.last()?;
        let stamp = match last {
            // Its number, which no other has: what it still has to take back changes as it goes.
            Undo::Transfer { gesture, .. } => format!("transfer {gesture}"),
            u => {
                let mut h = DefaultHasher::new();
                format!("{u:?}").hash(&mut h);
                format!("{:016x}", h.finish())
            }
        };
        let mut does = Vec::new();
        self.undo_says(last, 0, &mut does);
        Some(AgentUndo { stamp, does })
    }

    fn undo_says(&self, u: &Undo, deep: usize, out: &mut Vec<UndoSaid>) {
        match u {
            Undo::Move { account, to, back } => {
                let from = (account.clone(), to.clone());
                went_back(back.iter().map(|(_, folder)| (from.clone(), (account.clone(), folder.clone()))), out);
            }
            Undo::Archive { account, back } => {
                went_back(back.iter().map(|(k, folder)| ((k.account.clone(), k.folder.clone()), (account.clone(), folder.clone()))), out);
            }
            Undo::PutBack { account, to, ids } => {
                let archives = (self.archives_id().unwrap_or_default(), String::new());
                out.push(UndoSaid::Back { n: ids.len(), from: (account.clone(), to.clone()), to: archives });
            }
            Undo::Transfer { gesture, also } => {
                out.extend(self.transfer_says(*gesture));
                for u in also.iter().filter(|_| deep < DEEP) {
                    self.undo_says(u, deep.saturating_add(1), out);
                }
            }
            Undo::Copy { account, to, made } => out.extend(self.copies_go(account, to, made.len())),
            Undo::Ops { ops, .. } => out.push(marks(ops.iter())),
            Undo::FollowUp { ops, .. } => out.push(marks(ops.iter().flat_map(|(_, ops)| ops))),
            Undo::EventMove { account, calendar, uid, start, .. } => {
                let name = self.find_event_copy(account, calendar, uid).map(|(_, e)| e.event.summary.clone()).unwrap_or_default();
                out.push(UndoSaid::Event { name, start: *start });
            }
            Undo::Subject { subject, .. } => out.push(UndoSaid::Subject(subject.clone())),
        }
    }

    /// Where `n` copies in `folder` of `account` go; none where they stay (its Deleted Items).
    pub(crate) fn copies_go(&self, account: &str, folder: &str, n: usize) -> Option<UndoSaid> {
        let a = self.account(account).filter(|_| n > 0)?;
        match a.folder_beside(folder, quatrelle_model::FolderRole::Trash) {
            Some(trash) if trash.path == folder => None,
            None if a.is_local() => Some(UndoSaid::ForGood { n, account: account.to_string() }),
            _ => Some(UndoSaid::Trash { n, account: account.to_string() }),
        }
    }
}

/// Messages going back, each from a place to another, counted by both.
pub(crate) fn went_back(each: impl Iterator<Item = (UndoPlace, UndoPlace)>, out: &mut Vec<UndoSaid>) {
    let mut by: BTreeMap<(UndoPlace, UndoPlace), usize> = BTreeMap::new();
    for places in each {
        let n = by.entry(places).or_default();
        *n = n.saturating_add(1);
    }
    out.extend(by.into_iter().map(|((from, to), n)| UndoSaid::Back { n, from, to }));
}

fn marks<'a>(ops: impl Iterator<Item = &'a Op>) -> UndoSaid {
    let of: BTreeSet<&MessageKey> = ops.flat_map(Op::keys).collect();
    UndoSaid::Marks { n: of.len() }
}
