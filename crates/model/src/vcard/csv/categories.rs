// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The categories of one cell. Outlook puts a comma or a semicolon between them, and has none in a
//! name; a card can. Such a name is written between quotes (`"Clients, anciens", Studio`), and
//! only such a name is read so: one another program wrote with quotes of its own keeps them.

use std::borrow::Cow;

/// What Google puts between two values, whatever the spaces around it.
const BETWEEN: &str = ":::";

/// Whether a name can't be told from its neighbours, or from a quoted one, as it is.
fn needs_quotes(name: &str) -> bool {
    name.starts_with('"') || name.contains([',', ';']) || name.contains(BETWEEN)
}

/// The names as one cell's text.
pub(super) fn joined(names: &[String]) -> String {
    let quoted = |name: &String| if needs_quotes(name) { format!("\"{}\"", name.replace('"', "\"\"")) } else { name.clone() };
    names.iter().map(quoted).collect::<Vec<_>>().join(", ")
}

/// The name between quotes `text` begins with, and what follows it: `None` when these quotes are
/// the name's own. What is looked at before that is known ends at the next name's quotes, so a
/// long cell is looked at twice, not once for each name.
fn quoted(text: &str) -> Option<(String, &str)> {
    let mut rest = text.strip_prefix('"')?;
    let mut name = String::new();
    loop {
        let (before, after) = rest.split_once('"')?;
        name.push_str(before);
        match after.strip_prefix('"') {
            Some(more) => {
                name.push('"');
                rest = more;
            }
            None => {
                let after = after.trim_start();
                let ends = after.is_empty() || after.starts_with([',', ';']);
                return (ends && needs_quotes(&name)).then_some((name, after.get(1..).unwrap_or_default()));
            }
        }
    }
}

/// A cell's names, as they're written: blank ones too.
pub(super) fn split(cell: &str) -> Vec<Cow<'_, str>> {
    let mut names = Vec::new();
    let mut rest = cell;
    loop {
        rest = rest.trim_start();
        if let Some((name, after)) = quoted(rest) {
            names.push(Cow::Owned(name));
            rest = after;
        } else {
            let (name, after) = rest.split_once([',', ';']).unwrap_or((rest, ""));
            // Google's own separator: what else is in a name is the name's.
            if name.contains(BETWEEN) {
                return cell.split(BETWEEN).map(|name| Cow::Borrowed(name.trim())).collect();
            }
            names.push(Cow::Borrowed(name.trim()));
            rest = after;
        }
        if rest.is_empty() {
            return names;
        }
    }
}
