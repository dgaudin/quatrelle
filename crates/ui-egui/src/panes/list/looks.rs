// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How a row's text is drawn: Quatrelle's own looks (unread, expired), and over them what the
//! person's rules give it (conditional formatting). The rules are looked at once for a row, then
//! again only when the list, the rules or the minute change; a colour is brought to one that
//! reads on the row's ground, whatever it is.

use std::collections::HashMap;
use std::sync::Arc;

use quatrelle_engine::model::organize::Category;
use quatrelle_engine::{FormatRule, RowStyle};

use super::*;

/// What the rules give the rows drawn, kept while nothing they look at changes.
#[derive(Default)]
pub(crate) struct RowStyles {
    /// The list's revision, and the minute (a message expires, a follow-up is late, by the clock).
    at: (u64, i64),
    rules: Vec<FormatRule>,
    categories: Vec<Category>,
    kept: HashMap<(MessageKey, bool), Arc<RowStyle>>,
    /// How many rows the rules were looked at for.
    #[cfg(test)]
    pub(crate) worked_out: usize,
}

/// The most rows kept: far more than are drawn at once.
const KEPT_MAX: usize = 4096;

impl RowStyles {
    /// Before a frame's rows: what was kept goes when what it came from changed.
    pub(crate) fn begin(&mut self, s: &Session) {
        if !s.formats_rows() {
            if !self.kept.is_empty() {
                *self = RowStyles::default();
            }
            return;
        }
        let at = (s.revision, s.clock.now.div_euclid(60));
        if self.at != at || self.rules != s.prefs.formatting || self.categories != s.prefs.categories || self.kept.len() > KEPT_MAX {
            self.at = at;
            self.rules.clone_from(&s.prefs.formatting);
            self.categories.clone_from(&s.prefs.categories);
            self.kept.clear();
        }
    }

    /// What the rules give `m`'s row, `unread` or not.
    pub(crate) fn of(&mut self, s: &Session, m: &Summary, unread: bool) -> Arc<RowStyle> {
        if !s.formats_rows() {
            return Arc::default();
        }
        let key = (m.key.clone(), unread);
        if let Some(kept) = self.kept.get(&key) {
            return kept.clone();
        }
        #[cfg(test)]
        {
            self.worked_out += 1;
        }
        let style = Arc::new(s.row_style(m, unread));
        self.kept.insert(key, style.clone());
        style
    }
}

/// How a row's text is drawn.
pub(super) struct RowLook {
    bold: bool,
    italic: bool,
    /// All of its text struck, or its subject alone (a message that has expired).
    pub strike: bool,
    pub strike_subject: bool,
    pub who: Color32,
    pub subject: Color32,
    pub date: Color32,
    /// The other cells'.
    pub rest: Color32,
}

impl RowLook {
    /// `m`'s, on the ground `ground` it's drawn on.
    pub(super) fn of(s: &Session, t: &theme::Tokens, m: &Summary, style: &RowStyle, unread: bool, ground: Color32) -> RowLook {
        let l = &style.look;
        let (unread, expired) = (unread && s.prefs.unread_look, s.prefs.expired_look && has_expired(s, m));
        let color = l.color.map(|c| theme::readable_on(t, theme::category_color(c, t.dark), if ground.a() == 0 { t.surface } else { ground }));
        let subject = if expired {
            t.dim
        } else if unread {
            t.accent
        } else {
            t.text
        };
        RowLook {
            bold: unread || l.bold,
            italic: l.italic,
            strike: l.strike,
            strike_subject: l.strike || expired,
            who: color.unwrap_or(t.text),
            subject: color.unwrap_or(subject),
            date: color.unwrap_or(if unread { t.accent } else { t.dim }),
            rest: color.unwrap_or(t.dim),
        }
    }

    pub(super) fn font(&self, size: f32) -> egui::FontId {
        if self.bold { theme::bold(size) } else { theme::regular(size) }
    }

    /// `text` on one line, cut short with "…" past `most` points when it says so.
    pub(super) fn line(&self, p: &egui::Painter, text: &str, size: f32, color: Color32, most: Option<f32>) -> Arc<egui::Galley> {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), self.font(size), color);
        job.sections.iter_mut().for_each(|s| s.format.italics = self.italic);
        if let Some(w) = most {
            job.wrap = egui::text::TextWrapping::truncate_at_width(w.max(1.0));
        }
        p.layout_job(job)
    }
}
