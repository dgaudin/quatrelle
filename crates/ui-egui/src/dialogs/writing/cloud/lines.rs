// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the list of the Nextcloud window shows, line by line: the files of the place on screen,
//! filtered by what is typed and sorted; then, while something is typed, what is found in every
//! other folder; and what there is to say of either (on its way, refused, nothing, more).
//!
//! Worked out when something of it changes, not at each frame ([`Lines::of`] keeps the last): a
//! folder holds up to five thousand files.

use std::collections::HashSet;
use std::sync::Arc;

use quatrelle_engine::Listed;
use quatrelle_engine::model::cloud::{CloudEntry, Listing, NO_SEARCH, Place, name_marks, search_term};
use quatrelle_engine::model::search::fold_word;

use super::*;

/// A line's height: a file of the folder shown, one with its folder under its name, a heading,
/// and words.
pub(super) const ROW: f32 = 34.0;
pub(super) const TALL: f32 = 46.0;
const HEAD: f32 = 32.0;
const WORDS: f32 = 58.0;

/// What the list is sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Column {
    Name,
    Modified,
    Size,
}

/// The order of the list; folders first whatever it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sort {
    pub by: Column,
    /// From the last to the first: the newest, the biggest first.
    pub down: bool,
}

impl Sort {
    /// The order a column gives the first time: names from A, the newest and the biggest first.
    pub(super) fn first(by: Column) -> Sort {
        Sort { by, down: by != Column::Name }
    }

    /// The order a place has until another is chosen: the recent files newest first, the others by
    /// name. What is found elsewhere has the same: the columns say how the whole list goes.
    pub(super) fn of(of: &Place) -> Sort {
        Sort::first(if *of == Place::Recent { Column::Modified } else { Column::Name })
    }
}

/// Which listing a line's file is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    /// The place on screen.
    Here,
    /// Found by its name, in another folder.
    Elsewhere,
}

/// What there is to say in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Said {
    /// The place is on its way, wasn't asked, or was refused (why).
    Loading,
    NotAsked,
    Refused(String),
    Empty,
    /// The place holds more than the ones shown.
    MoreHere(usize),
    /// The search is on its way, wasn't asked, or failed (why).
    Searching,
    SearchNotAsked,
    SearchFailed(String),
    NoSearch,
    OneMoreLetter,
    Nothing,
    NothingElse,
    MoreFound(usize),
}

impl Said {
    /// It can be tried again: the place (`true`) or the search.
    pub(super) fn again(&self) -> Option<bool> {
        match self {
            Said::NotAsked | Said::Refused(_) => Some(true),
            Said::SearchNotAsked | Said::SearchFailed(_) => Some(false),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Line {
    Heading(Section),
    /// The file `at` of a listing; `placed` with its folder under its name.
    File {
        from: Section,
        at: usize,
        placed: bool,
    },
    Said(Said),
}

impl Line {
    pub(super) fn height(&self) -> f32 {
        match self {
            Line::Heading(_) => HEAD,
            Line::File { placed: false, .. } => ROW,
            Line::File { placed: true, .. } => TALL,
            Line::Said(_) => WORDS,
        }
    }
}

/// What the lines were worked out from: anything else is what was there before.
#[derive(Clone, PartialEq, Eq)]
struct Key {
    account: String,
    of: Place,
    query: String,
    sort: Option<Sort>,
    asked: bool,
    searches: bool,
    /// The listings read, and where the newest of each stands.
    here: (Option<u64>, State),
    found: (Option<u64>, State),
}

/// Where the newest listing of a place stands.
#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    None,
    Waiting,
    Refused(String),
    Listed,
}

/// The lines of the list.
#[derive(Clone)]
pub(crate) struct Lines {
    key: Key,
    pub(super) lines: Vec<Line>,
    /// Where each starts, and the height of all.
    pub(super) tops: Vec<f32>,
    pub(super) height: f32,
}

impl std::fmt::Debug for Lines {
    // What was typed is in the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Lines({})", self.lines.len())
    }
}

/// The listing of `of` to show: the newest that holds something while the next is on its way,
/// and where the newest stands.
fn newest(s: &Session, account: &str, of: &Place) -> (Option<u64>, State) {
    let mut all = s.cloud.listings.iter().rev().filter(|(_, l)| l.account == account && l.of == *of);
    let Some((ask, last)) = all.next() else { return (None, State::None) };
    match last {
        Listed { listing: Some(_), .. } => (Some(*ask), State::Listed),
        Listed { error: Some(why), .. } => (None, State::Refused(why.clone())),
        _ => (all.find(|(_, l)| l.listing.is_some()).map(|(ask, _)| *ask), State::Waiting),
    }
}

/// What was found for the start of `term`, while `term` itself is on its way: "contrat" is among
/// what "con" found.
fn narrower(s: &Session, account: &str, term: &str) -> Option<u64> {
    let term = fold_word(term);
    let mut all = s.cloud.listings.iter().rev().filter(|(_, l)| l.account == account && l.listing.is_some());
    all.find(|(_, l)| matches!(&l.of, Place::Named(t) if term.starts_with(&*fold_word(t)))).map(|(ask, _)| *ask)
}

fn listing(s: &Session, ask: Option<u64>) -> Option<&Listing> {
    s.cloud.listings.get(&ask?)?.listing.as_ref()
}

/// The places in `entries` of those `keep` keeps, in order: folders first, then by `sort`.
fn ordered(entries: &[CloudEntry], sort: Sort, keep: impl Fn(&CloudEntry) -> bool) -> Vec<usize> {
    let mut at: Vec<usize> = entries.iter().enumerate().filter(|(_, e)| keep(e)).map(|(i, _)| i).collect();
    let of = |i: &usize| entries.get(*i);
    // By name first, for those the column doesn't tell apart.
    at.sort_by_cached_key(|i| of(i).map(|e| fold_word(&e.name).into_owned()));
    match sort.by {
        Column::Name if sort.down => at.reverse(),
        Column::Name => {}
        Column::Modified => at.sort_by_key(|i| of(i).map_or(0, |e| e.modified.unwrap_or(0))),
        Column::Size => at.sort_by_key(|i| of(i).map_or(0, |e| if e.folder { 0 } else { e.size.unwrap_or(0) })),
    }
    if sort.by != Column::Name && sort.down {
        // The other way, those told apart by nothing still from A.
        at.reverse();
        let same = |a: &usize, b: &usize| match (of(a), of(b)) {
            (Some(a), Some(b)) if sort.by == Column::Modified => a.modified == b.modified,
            (Some(a), Some(b)) => a.folder && b.folder || a.folder == b.folder && a.size == b.size,
            _ => false,
        };
        at.chunk_by_mut(same).for_each(<[usize]>::reverse);
    }
    at.sort_by_key(|i| of(i).is_none_or(|e| !e.folder));
    at
}

impl Lines {
    /// The lines of `f`'s list, those worked out before when nothing changed.
    pub(super) fn of(f: &CloudForm, s: &Session) -> Arc<Lines> {
        let here = newest(s, &f.account, &f.here.of);
        let term = search_term(&f.here.query);
        let found = term.as_ref().map_or((None, State::None), |term| {
            let (ask, state) = newest(s, &f.account, &Place::Named(term.clone()));
            let ask = ask.or_else(|| if state == State::Listed { None } else { narrower(s, &f.account, term) });
            (ask, state)
        });
        let key = Key {
            account: f.account.clone(),
            of: f.here.of.clone(),
            query: f.here.query.clone(),
            sort: f.sort,
            asked: f.asked.is_some() && f.asked == term,
            searches: s.cloud_searches(&f.account),
            here,
            found,
        };
        match &f.lines {
            Some(l) if l.key == key => Arc::clone(l),
            _ => Arc::new(Lines::worked_out(key, s, term.as_deref())),
        }
    }

    fn worked_out(key: Key, s: &Session, term: Option<&str>) -> Lines {
        let mut lines = Vec::new();
        let typed = key.query.trim();
        let placed = !matches!(key.of, Place::Folder(_));
        let entries = listing(s, key.here.0).map(|l| l.entries.as_slice()).unwrap_or_default();
        let sort = key.sort.unwrap_or(Sort::of(&key.of));
        let holds = |e: &CloudEntry| typed.is_empty() || name_marks(&shown(&e.name), typed).is_some();
        let here = ordered(entries, sort, holds);
        if !typed.is_empty() && !here.is_empty() {
            lines.push(Line::Heading(Section::Here));
        }
        // There are more than are shown: said before them, not past the last.
        if let Some(l) = listing(s, key.here.0).filter(|l| l.more && !matches!(key.here.1, State::Refused(_))) {
            lines.push(Line::Said(Said::MoreHere(l.entries.len())));
        }
        lines.extend(here.iter().map(|at| Line::File { from: Section::Here, at: *at, placed }));
        match &key.here.1 {
            State::None => lines.push(Line::Said(Said::NotAsked)),
            State::Waiting if key.here.0.is_none() => lines.push(Line::Said(Said::Loading)),
            State::Refused(why) => lines.push(Line::Said(Said::Refused(why.clone()))),
            _ if typed.is_empty() && here.is_empty() => lines.push(Line::Said(Said::Empty)),
            _ => {}
        }
        if !typed.is_empty() {
            let known: HashSet<&str> = here.iter().filter_map(|at| entries.get(*at)).map(|e| e.path.as_str()).collect();
            Self::elsewhere(&mut lines, &key, s, term, &known, typed, sort);
        }
        let mut height = 0.0;
        let tops = lines
            .iter()
            .map(|l| {
                let top = height;
                height += l.height();
                top
            })
            .collect();
        Lines { key, lines, tops, height }
    }

    /// What is found in the other folders, and what there is to say of it.
    fn elsewhere(lines: &mut Vec<Line>, key: &Key, s: &Session, term: Option<&str>, known: &HashSet<&str>, typed: &str, sort: Sort) {
        let refused = matches!(&key.found.1, State::Refused(why) if why == NO_SEARCH);
        if !key.searches || refused {
            lines.push(Line::Said(Said::NoSearch));
            return;
        }
        if term.is_none() {
            // One letter: every name has it.
            if known.is_empty() {
                lines.push(Line::Said(Said::OneMoreLetter));
            }
            return;
        }
        let found = listing(s, key.found.0);
        let entries = found.map(|l| l.entries.as_slice()).unwrap_or_default();
        let exact = key.found.1 == State::Listed;
        // What the server found is taken at its word, once it's for what is typed.
        let wanted = |e: &CloudEntry| !known.contains(e.path.as_str()) && (exact || name_marks(&shown(&e.name), typed).is_some());
        let there = ordered(entries, sort, wanted);
        let none = there.is_empty();
        if !none || !known.is_empty() {
            lines.push(Line::Heading(Section::Elsewhere));
        }
        if exact && let Some(l) = found.filter(|l| l.more) {
            lines.push(Line::Said(Said::MoreFound(l.entries.len())));
        }
        lines.extend(there.into_iter().map(|at| Line::File { from: Section::Elsewhere, at, placed: true }));
        let said = match &key.found.1 {
            State::Listed if none && known.is_empty() => Said::Nothing,
            State::Listed if none => Said::NothingElse,
            State::Listed => return,
            State::Refused(why) => Said::SearchFailed(why.clone()),
            State::Waiting => Said::Searching,
            // Asked, and never taken: too much is waiting, or the account is signed out.
            State::None if key.asked => Said::SearchNotAsked,
            State::None => Said::Searching,
        };
        lines.push(Line::Said(said));
    }

    /// The file on the line `at`, if it is one.
    pub(super) fn entry<'a>(&self, s: &'a Session, at: usize) -> Option<&'a CloudEntry> {
        let Some(Line::File { from, at, .. }) = self.lines.get(at) else { return None };
        let ask = match from {
            Section::Here => self.key.here.0,
            Section::Elsewhere => self.key.found.0,
        };
        listing(s, ask)?.entries.get(*at)
    }

    /// The line of the file `path`.
    pub(super) fn line_of(&self, s: &Session, path: &str) -> Option<usize> {
        (0..self.lines.len()).find(|at| self.entry(s, *at).is_some_and(|e| e.path == path))
    }

    /// Whether the place is still on its way, with nothing of it to show.
    pub(super) fn is_waiting(&self) -> bool {
        self.key.here == (None, State::Waiting)
    }

    /// Whether what was typed is still looked for in the other folders.
    pub(super) fn is_searching(&self) -> bool {
        self.lines.iter().any(|l| matches!(l, Line::Said(Said::Searching)))
    }

    /// The files, by their lines.
    pub(super) fn files(&self) -> impl DoubleEndedIterator<Item = usize> {
        self.lines.iter().enumerate().filter(|(_, l)| matches!(l, Line::File { .. })).map(|(i, _)| i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, folder: bool, modified: i64, size: u64) -> CloudEntry {
        CloudEntry { path: format!("/{name}"), name: name.into(), folder, modified: Some(modified), size: Some(size), ..CloudEntry::default() }
    }

    /// Folders first whatever the column; names whatever the case and accents, and in that order
    /// for those a column doesn't tell apart, either way.
    #[test]
    fn the_columns_keep_folders_first_and_names_in_order() {
        let entries = [
            entry("b.txt", false, 30, 5),
            entry("Zoo", true, 10, 900),
            entry("É.txt", false, 30, 5),
            entry("a.txt", false, 20, 7),
            entry("Art", true, 20, 1),
        ];
        let names = |sort| ordered(&entries, sort, |_| true).into_iter().map(|i| entries[i].name.as_str()).collect::<Vec<_>>();
        let sort = |by, down| Sort { by, down };
        assert_eq!(names(sort(Column::Name, false)), ["Art", "Zoo", "a.txt", "b.txt", "É.txt"]);
        assert_eq!(names(sort(Column::Name, true)), ["Zoo", "Art", "É.txt", "b.txt", "a.txt"]);
        assert_eq!(names(sort(Column::Modified, true)), ["Art", "Zoo", "b.txt", "É.txt", "a.txt"]);
        assert_eq!(names(sort(Column::Modified, false)), ["Zoo", "Art", "a.txt", "b.txt", "É.txt"]);
        assert_eq!(names(sort(Column::Size, true)), ["Art", "Zoo", "a.txt", "b.txt", "É.txt"]);
        assert_eq!(ordered(&entries, Sort::of(&Place::Recent), |e| e.folder), [4, 1]);
    }
}
