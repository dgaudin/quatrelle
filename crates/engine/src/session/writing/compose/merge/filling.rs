// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! One person's message of a mail merge: the text as it was written, each field replaced by what
//! the list says of them, in its look; in the subject on one line, in a pasted table's code too.
//! What a value says goes in as text, before any HTML or header is made of it.

use std::borrow::Cow;
use std::ops::Range;

use mime::rich::{fields, mention};
use quatrelle_model::merge::{Found, List, Spot, fill, find, one_line};

use super::*;

/// The fields of a message, found once for all its people.
#[derive(Clone, Debug, Default)]
pub(super) struct Places {
    subject: Vec<Spot>,
    /// Those of the text, and whether each is in a pasted table.
    body: Vec<(Spot, bool)>,
    /// The people mentioned in the text: where, and their address.
    mentions: Vec<(Range<usize>, String)>,
    pub(super) strays: Vec<String>,
    pub(super) in_links: Vec<String>,
}

impl Places {
    pub(super) fn of(c: &Compose, list: &List) -> Places {
        let Found { spots: subject, strays } = find(&c.subject, &list.fields);
        let mut out = Places { subject, strays, ..Default::default() };
        let body = find(&c.body, &list.fields);
        let tables = c.table_places();
        out.body = body
            .spots
            .into_iter()
            .map(|spot| {
                let in_table = tables.iter().any(|(_, at)| at.start <= spot.at.start && spot.at.end <= at.end);
                (spot, in_table)
            })
            .collect();
        out.strays.extend(body.strays);
        dedup(&mut out.strays);
        let mut styles = c.styles.clone();
        styles.fit(&c.body);
        for link in styles.palette.iter().filter_map(|s| s.link.as_deref()) {
            let there = find(link, &list.fields).spots;
            out.in_links.extend(there.iter().filter_map(|s| list.fields.get(s.field)).map(|f| f.name.clone()));
        }
        dedup(&mut out.in_links);
        out.mentions = mentions(&c.body, &styles);
        out
    }

    /// The subject person `n` reads.
    pub(super) fn subject_of(&self, c: &Compose, list: &List, instead: &BTreeMap<String, String>, n: usize) -> String {
        fill(&c.subject, &self.subject, |s| Cow::Owned(one_line(list.say(n, s.field, instead))))
    }

    /// The fields it has, in the order they come, and how many times each.
    pub(super) fn used(&self) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        for field in self.subject.iter().chain(self.body.iter().map(|(s, _)| s)).map(|s| s.field) {
            match out.iter_mut().find(|(f, _)| *f == field) {
                Some((_, times)) => *times = times.saturating_add(1),
                None => out.push((field, 1)),
            }
        }
        out
    }
}

/// Each once, in their order.
fn dedup(names: &mut Vec<String>) {
    let mut seen = HashSet::new();
    names.retain(|n| seen.insert(n.clone()));
}

/// The mentions of `body` (`@Name`, linked to an address).
fn mentions(body: &str, styles: &mime::rich::Styles) -> Vec<(Range<usize>, String)> {
    let chars: Vec<char> = body.chars().collect();
    let mut out = Vec::new();
    let mut from = 0usize;
    while from < chars.len() {
        let look = styles.chars.get(from);
        let to = (from..chars.len()).find(|i| styles.chars.get(*i) != look).unwrap_or(chars.len()).max(from + 1);
        if let Some(link) = look.and_then(|l| styles.palette.get(usize::from(*l))).and_then(|s| s.link.as_ref()) {
            let run: String = chars.get(from..to).unwrap_or_default().iter().collect();
            if mention::is_mention_run(&run, link) {
                let address = link.trim().get(7..).unwrap_or_default().split('?').next().unwrap_or_default();
                out.push((from..to, address.trim().to_string()));
            }
        }
        from = to;
    }
    out
}

/// `c`, as it's written to person `n` of `list`: an ordinary message to them alone.
pub(super) fn filled(c: &Compose, places: &Places, list: &List, instead: &BTreeMap<String, String>, n: usize) -> Compose {
    let mut out = Compose { merge: None, ..c.clone() };
    let line = |s: &Spot| -> Cow<'static, str> { Cow::Owned(one_line(list.say(n, s.field, instead))) };
    out.subject = places.subject_of(c, list, instead, n);
    // Someone else of the list mentioned: by their name alone, their address isn't shown.
    out.styles.fit(&out.body);
    for (at, _) in places.mentions.iter().filter(|(_, address)| list.is_anothers(n, address)) {
        out.styles.restyle(&out.body, at.clone(), |s| mime::rich::Style { link: None, ..s.clone() });
    }
    let said: Vec<(Range<usize>, String)> = places
        .body
        .iter()
        .map(|(s, in_table)| {
            let said = list.say(n, s.field, instead);
            (s.at.clone(), if *in_table { one_line(said) } else { said.to_string() })
        })
        .collect();
    fields::put_in(&mut out.body, &mut out.styles, &said);
    for table in &mut out.tables {
        let there = find(&table.text, &list.fields).spots;
        if there.is_empty() {
            continue;
        }
        table.text = fill(&table.text, &there, line);
        let (code, put) = fields::put_in_code(&table.code, |name| {
            let field = list.fields.iter().position(|f| f.name == name)?;
            Some(one_line(list.say(n, field, instead)))
        });
        table.code = code;
        // Its code and its text don't have the same fields: its text alone goes, filled in.
        if put != there.len() {
            table.text.clear();
        }
    }
    let who = list.people.get(n).map(|p| p.who.clone());
    out.to = who.map(|w| addr::format_field(&[w])).unwrap_or_default();
    (out.cc, out.bcc) = (String::new(), String::new());
    out
}

impl Session {
    /// The message person `n` of the mail merge being written gets, as it stands: what the preview
    /// shows.
    pub fn merged(&mut self, n: usize) -> Option<Compose> {
        let now = self.merge_now()?;
        let c = self.compose.as_ref()?;
        let m = c.merge.as_ref()?;
        now.list.people.get(n)?;
        Some(filled(c, &Places::of(c, &now.list), &now.list, &m.instead, n))
    }
}
