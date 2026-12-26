// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: the rows the message list shows (date headings or groups, conversations,
//! pinned mail first), built with the list and kept ([`Session::rows`]); the headings collapsed,
//! their mail hidden under them.

pub mod row_buttons;
use super::nav::NO_ROW;
use super::*;

/// Most headings collapsed or expanded one by one that are remembered: a run of commands can't
/// fill the memory. The oldest goes when the list is full.
const MAX_FOLDED: usize = 2_000;

/// The longest heading's text, in characters: a subject or a sender's name past it (a stranger
/// chooses them) is cut there, so its heading can still be collapsed (`list.collapse` takes no
/// longer).
pub(crate) const HEADING_CHARS: usize = 500;

/// The message list's headings collapsed (View › Expand/Collapse, or a click on one), by the
/// heading's text: their mail is hidden under them. Every heading, but those in `except`; or
/// none, but those. Kept while Quatrelle runs; another arrangement starts with all expanded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Folded {
    all: bool,
    except: BTreeSet<String>,
}

impl Folded {
    /// Whether the heading shown as `heading` is collapsed.
    pub(crate) fn has(&self, heading: &str) -> bool {
        self.all != self.except.contains(heading)
    }

    /// Collapse (`on`) or expand the heading shown as `heading`.
    pub(crate) fn set(&mut self, heading: &str, on: bool) {
        if self.has(heading) == on {
            return;
        }
        if self.except.contains(heading) {
            self.except.remove(heading);
        } else {
            while self.except.len() >= MAX_FOLDED {
                let Some(first) = self.except.iter().next().cloned() else { break };
                self.except.remove(&first);
            }
            self.except.insert(heading.to_string());
        }
    }

    /// Collapse (`on`) or expand every heading.
    pub(crate) fn set_all(&mut self, on: bool) {
        self.all = on;
        self.except.clear();
    }
}

/// The text a heading row is known by (what it shows, before translation).
pub(crate) fn heading_text(row: &Row) -> Option<&str> {
    match row {
        Row::Header(h) => Some(h),
        Row::Group(g) => Some(g),
        Row::Message { .. } => None,
    }
}

/// What a message row stands for: one message of the list, or a conversation (an index into
/// [`Session::threads`]).
enum Stands {
    One(usize),
    Thread(usize),
}

impl Session {
    /// The heading a message goes under in a list arranged by `arrange` (`date`: its row's, a
    /// conversation's newest message's).
    fn heading_for(&self, arrange: Arrange, m: Option<&Summary>, date: i64) -> Row {
        let heading = match arrange {
            Arrange::Date => Row::Header(DateGroup::of(date, &self.clock).label()),
            Arrange::From => Row::Group(m.map(|m| person(Some(&m.from))).unwrap_or_default()),
            Arrange::To => Row::Group(m.map(|m| person(m.to.first())).unwrap_or_default()),
            Arrange::Subject => Row::Group(m.map(|m| m.base_subject()).unwrap_or_default()),
            Arrange::Size => Row::Header(size_group(m.map_or(0, |m| m.size))),
            Arrange::Flag => Row::Header(match m.map(flag_rank) {
                Some(2) => "Flagged",
                Some(1) => "Completed",
                _ => "Not flagged",
            }),
            Arrange::Attachments => Row::Header(if m.is_some_and(|m| m.has_attachments) { "With attachments" } else { "Without attachments" }),
            Arrange::Categories => Row::Group(m.map(|m| self.category_names(m)).unwrap_or_default()),
            Arrange::Account => Row::Group(m.map(|m| self.account_name(m)).unwrap_or_default()),
            Arrange::Type => Row::Header(type_rank(m.map_or(quatrelle_model::MessageKind::Plain, |m| self.kind_of(m))).1),
            Arrange::Importance => Row::Header(importance_group(m.map_or(0, |m| m.importance))),
            Arrange::Sent => Row::Header(DateGroup::of(m.map_or(0, |m| m.date), &self.clock).label()),
            Arrange::Folder => Row::Group(m.map(|m| self.folder_name(m)).unwrap_or_default()),
            Arrange::Cc => Row::Group(m.map(|m| person(m.cc.first())).unwrap_or_default()),
            Arrange::Sensitivity => Row::Header(sensitivity_group(m.map(|m| m.sensitivity).unwrap_or_default())),
            Arrange::Due => Row::Header(due_group(m.and_then(|m| self.follow_up_due(m)), quatrelle_model::dates::today(&self.clock))),
            Arrange::Expires => Row::Header(expiry_group(m.map_or(0, |m| m.expires), self.clock.now)),
        };
        match heading {
            Row::Group(g) if g.trim().is_empty() => Row::Header(match arrange {
                Arrange::Subject => "(no subject)",
                Arrange::Categories => "No category",
                _ => "(nobody)",
            }),
            Row::Group(g) if g.chars().count() > HEADING_CHARS => Row::Group(g.chars().take(HEADING_CHARS).collect()),
            h => h,
        }
    }

    /// The heading the message `key` is shown under (Pinned for mail pinned), its row hidden or
    /// not: what Collapse this group and Expand this group act on.
    pub fn heading_of(&self, key: &MessageKey) -> Option<String> {
        let i = self.index_of(key)?;
        let m = self.list.get(i)?;
        if self.search.is_none() && m.flags.pinned() {
            return Some("Pinned".into());
        }
        let shown = self.prefs.conversations && !self.threads.is_empty();
        let date = if shown { self.thread_at(i).map_or(m.received_at(), |t| t.latest) } else { m.received_at() };
        heading_text(&self.heading_for(self.arrange(), Some(m), date)).map(str::to_string)
    }

    /// Whether the heading shown as `heading` is collapsed, its mail hidden under it.
    pub fn heading_collapsed(&self, heading: &str) -> bool {
        self.folded.has(heading)
    }

    /// Whether any heading of the list is collapsed.
    pub fn any_heading_collapsed(&self) -> bool {
        self.nav.rows.iter().filter_map(heading_text).any(|h| self.folded.has(h))
    }

    /// Collapse (`on`; None: the other way) or expand the heading shown as `heading`, or, with
    /// none, every heading (None: collapse them): the rows are laid out again. Whether it's (or
    /// they're) collapsed now.
    pub fn collapse_headings(&mut self, heading: Option<&str>, on: Option<bool>) -> bool {
        let now = match heading {
            Some(h) => {
                let on = on.unwrap_or(!self.folded.has(h));
                self.folded.set(h, on);
                on
            }
            None => {
                let on = on.unwrap_or(true);
                self.folded.set_all(on);
                on
            }
        };
        self.rebuild_rows();
        self.unchoose_hidden();
        self.revision = self.revision.wrapping_add(1);
        now
    }

    /// What was chosen under a heading collapsed is chosen no more: Delete, Move or Archive would
    /// act on mail no longer on screen. The message read stays open in the reading pane.
    fn unchoose_hidden(&mut self) {
        let shown = |s: &Session, k: &MessageKey| s.index_of(k).and_then(|i| s.nav.msg_pos_of_list.get(i)).is_some_and(|p| *p != NO_ROW);
        let selection = std::mem::take(&mut self.selection);
        self.selection = selection.into_iter().filter(|k| shown(self, k)).collect();
        if self.focus.as_ref().is_some_and(|k| !shown(self, k)) {
            self.focus = self.selection.first().cloned();
        }
        if self.anchor.as_ref().is_some_and(|k| !shown(self, k)) {
            self.anchor = self.focus.clone();
        }
    }

    /// The list as rows with date headings (and conversations, when on); where each message row
    /// is among them; and each message's row, by its place in the list (its place among the
    /// message rows, [`NO_ROW`] for none).
    pub(crate) fn build_rows(&self) -> (Vec<Row>, Vec<u32>, Vec<u32>) {
        let mut out = Vec::with_capacity(self.list.len() + 8);
        let mut out_of = Vec::with_capacity(self.list.len());
        let arrange = self.arrange();
        let mut last: Option<Row> = None;
        let mut hidden = false;
        let mut before: Option<&Summary> = None;
        // Whether the message was given a row: none under a heading collapsed.
        let mut push = |out: &mut Vec<Row>, index: usize, count: usize, unread: usize, date: i64| -> bool {
            let m = self.list.get(index).map(|m| &**m);
            // Under its folder's name, as the one before it when in the same: not looked for again.
            let same = |a: &Summary, b: &Summary| a.key.folder == b.key.folder && a.key.account == b.key.account;
            let as_before = arrange == Arrange::Folder && before.zip(m).is_some_and(|(a, b)| same(a, b));
            before = m;
            let heading = match &last {
                Some(h) if as_before => h.clone(),
                _ => self.heading_for(arrange, m, date),
            };
            if last.as_ref() != Some(&heading) {
                hidden = heading_text(&heading).is_some_and(|h| self.folded.has(h));
                out.push(heading.clone());
                last = Some(heading);
            }
            if !hidden {
                out.push(Row::Message { index, count, unread });
            }
            !hidden
        };
        // Pinned mail first, under its own heading (searches keep plain date order).
        let pins = self.search.is_none();
        let pinned = |i: usize| pins && self.list.get(i).is_some_and(|m| m.flags.pinned());
        let (mut pinned_rows, mut pinned_of) = (Vec::new(), Vec::new());
        if self.prefs.conversations && !self.threads.is_empty() {
            for (ti, t) in self.threads.iter().enumerate() {
                let Some(&newest) = t.messages.iter().max_by_key(|&&i| self.list.get(i).map_or(0, |m| m.received_at())) else { continue };
                let unread = t.messages.iter().filter(|&&i| self.list.get(i).is_some_and(|m| !m.flags.seen)).count();
                if t.messages.iter().any(|&i| pinned(i)) {
                    pinned_rows.push(Row::Message { index: newest, count: t.messages.len(), unread });
                    pinned_of.push(Stands::Thread(ti));
                } else if push(&mut out, newest, t.messages.len(), unread, t.latest) {
                    out_of.push(Stands::Thread(ti));
                }
            }
        } else {
            for (i, m) in self.list.iter().enumerate() {
                if pinned(i) {
                    pinned_rows.push(Row::Message { index: i, count: 1, unread: usize::from(!m.flags.seen) });
                    pinned_of.push(Stands::One(i));
                } else if push(&mut out, i, 1, usize::from(!m.flags.seen), m.received_at()) {
                    out_of.push(Stands::One(i));
                }
            }
        }
        // Pinned mail collapsed: its heading alone.
        if !pinned_rows.is_empty() && self.folded.has("Pinned") {
            pinned_rows.clear();
            pinned_of.clear();
            out.insert(0, Row::Header("Pinned"));
        }
        let rows = if pinned_rows.is_empty() {
            out
        } else {
            pinned_rows.insert(0, Row::Header("Pinned"));
            pinned_rows.extend(out);
            pinned_of.extend(out_of);
            out_of = pinned_of;
            pinned_rows
        };
        // The message rows are in the order `out_of` was pushed, pinned ones first.
        let msg_rows: Vec<u32> =
            rows.iter().enumerate().filter(|(_, r)| matches!(r, Row::Message { .. })).map(|(r, _)| u32::try_from(r).unwrap_or(NO_ROW)).collect();
        let mut of_list = vec![NO_ROW; self.list.len()];
        let mut put = |i: usize, p: u32| {
            if let Some(slot) = of_list.get_mut(i) {
                *slot = p;
            }
        };
        for (p, stands) in out_of.iter().enumerate() {
            // Past u32: no row, looked for instead.
            let Ok(p) = u32::try_from(p) else { break };
            match stands {
                Stands::One(i) => put(*i, p),
                Stands::Thread(t) => self.threads.get(*t).into_iter().flat_map(|t| &t.messages).for_each(|&i| put(i, p)),
            }
        }
        (rows, msg_rows, of_list)
    }
}
