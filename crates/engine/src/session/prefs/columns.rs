// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The message list's table's columns as the preferences keep them, those left out and the
//! order they were moved to, read leniently from a saved file a hand or a damaged disk may have
//! changed (#345, #358).

use super::*;

/// The columns of the message list's table that can be left out (View › Add columns): the
/// importance mark, the message's icon, the paperclip, its size, its categories and its flag.
/// The sender, subject and date are always there.
pub const LIST_COLUMNS: [&str; 6] = ["importance", "icon", "attachments", "size", "categories", "flag"];

/// Every column of the message list's table, in Quatrelle's own order (as Outlook's): the
/// checkboxes (shown only when chosen, [`Prefs::checkbox_column`]), the importance mark, the
/// message's icon, the paperclip, the sender (the recipients in Sent), the subject, when it
/// came, its size, its categories and its flag. Moved, they stand in [`Prefs::column_order`]'s.
pub const TABLE_COLUMNS: [&str; 10] =
    ["checkboxes", "importance", "icon", "attachments", "from", "subject", "received", "size", "categories", "flag"];

/// The name in [`TABLE_COLUMNS`] that is `name`, as a `'static` one.
fn known(name: &str) -> Option<&'static str> {
    TABLE_COLUMNS.into_iter().find(|c| *c == name)
}

/// Every column of the table in the order they stand: those `order` names first, in its order
/// (unknown or repeated names left out), and each it doesn't name right after the one before it
/// in Quatrelle's own order (first when it's the first), so a column a later version adds comes
/// where it belongs.
pub fn ordered_columns<S: AsRef<str>>(order: &[S]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::with_capacity(TABLE_COLUMNS.len());
    for name in order.iter().filter_map(|n| known(n.as_ref())) {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    for (i, name) in TABLE_COLUMNS.into_iter().enumerate() {
        if out.contains(&name) {
            continue;
        }
        let at = i.checked_sub(1).and_then(|b| TABLE_COLUMNS.get(b)).and_then(|before| out.iter().position(|c| c == before)).map_or(0, |p| p + 1);
        out.insert(at.min(out.len()), name);
    }
    out
}

/// An order to keep: empty when it's Quatrelle's own, so a later version's own order (with its
/// new columns) still applies.
fn kept_order<S: AsRef<str>>(order: &[S]) -> Vec<String> {
    let full = ordered_columns(order);
    if full == TABLE_COLUMNS { Vec::new() } else { full.into_iter().map(str::to_string).collect() }
}

impl Prefs {
    /// Every column of the table in the order they stand (moved or Quatrelle's own), shown or
    /// left out.
    pub fn table_columns(&self) -> Vec<&'static str> {
        ordered_columns(&self.column_order)
    }

    /// The table's columns put in `order` (the others after their neighbours, as
    /// [`ordered_columns`] places them); nothing kept when it's Quatrelle's own.
    pub fn set_column_order<S: AsRef<str>>(&mut self, order: &[S]) {
        self.column_order = kept_order(order);
    }
}

/// The table's columns' order, as saved: the names this version knows, once each, the others
/// after them in their place ([`ordered_columns`]); a value that isn't a list, Quatrelle's own.
pub(super) fn checked_column_order<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let read = <serde_json::Value as serde::Deserialize>::deserialize(d)?;
    let names: Vec<&str> = read.as_array().map(Vec::as_slice).unwrap_or_default().iter().filter_map(serde_json::Value::as_str).collect();
    Ok(kept_order(&names))
}

/// The table's columns left out, as saved: those this version knows, once each. A column of
/// another version, a name that isn't text or a value that isn't a list is left out, and the
/// other settings are read as ever.
pub(super) fn checked_hidden_columns<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeSet<String>, D::Error> {
    let read = <serde_json::Value as serde::Deserialize>::deserialize(d)?;
    let names = read.as_array().map(Vec::as_slice).unwrap_or_default();
    Ok(names.iter().filter_map(serde_json::Value::as_str).filter_map(|n| LIST_COLUMNS.into_iter().find(|c| *c == n)).map(str::to_string).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A hand-edited or damaged file's columns: unknown names, names that aren't text, the same
    /// one twice and a list of thousands keep only the columns this version knows, once; a value
    /// that isn't a list leaves none out; the other settings are kept.
    #[test]
    fn hostile_hidden_columns_are_read_leniently() {
        let mut names: Vec<serde_json::Value> = (0..5000).map(|i| json!(format!("column{i}"))).collect();
        names.extend([json!("size"), json!("size"), json!(42), json!(null), json!({"a": 1}), json!("subject"), json!("from"), json!("flag")]);
        let (p, unread) = Prefs::from_saved(&json!({"hiddenColumns": names, "keepDays": 250})).unwrap();
        assert_eq!(p.hidden_columns.iter().map(String::as_str).collect::<Vec<_>>(), ["flag", "size"]);
        assert!(unread.is_empty(), "{unread:?}");
        assert_eq!(p.keep_days, 250);
        for odd in [json!("size"), json!(7), json!({"size": true})] {
            let (p, _) = Prefs::from_saved(&json!({"hiddenColumns": odd, "keepDays": 250})).unwrap();
            assert!(p.hidden_columns.is_empty() && p.keep_days == 250, "{odd}");
        }
        // What is saved reads back as it was.
        let p = Prefs { hidden_columns: ["icon".to_string(), "categories".to_string()].into(), ..Default::default() };
        assert_eq!(Prefs::from_saved(&p.to_saved()).map(|(q, _)| q.hidden_columns), Some(p.hidden_columns));
    }

    /// The columns' order: the names it gives first, each it leaves out right after the one
    /// before it in Quatrelle's own order; unknown and repeated names left out.
    #[test]
    fn the_columns_stand_in_the_order_given() {
        assert_eq!(ordered_columns::<&str>(&[]), TABLE_COLUMNS);
        assert_eq!(
            ordered_columns(&["flag", "attachments"]),
            ["checkboxes", "importance", "icon", "flag", "attachments", "from", "subject", "received", "size", "categories"]
        );
        assert_eq!(ordered_columns(&["subject"]), TABLE_COLUMNS, "the others round it, as they stand");
        assert_eq!(
            ordered_columns(&["received", "zoe", "received", "from"]),
            ["checkboxes", "importance", "icon", "attachments", "received", "size", "categories", "flag", "from", "subject"]
        );
        // A column a later version adds before the first comes first: the checkboxes in an order
        // kept before they were there (#358).
        let before = ["flag", "importance", "icon", "attachments", "from", "subject", "received", "size", "categories"];
        assert_eq!(ordered_columns(&before)[..3], ["checkboxes", "flag", "importance"]);
        assert_eq!(
            ordered_columns(&["from", "subject", "received", "size", "categories", "flag", "attachments", "icon"])[..2],
            ["checkboxes", "importance"]
        );
        assert!(kept_order(&TABLE_COLUMNS).is_empty(), "Quatrelle's own is kept as nothing");
        assert!(kept_order(&["flag"]).is_empty(), "the flag alone stands where it did");
        assert_eq!(kept_order(&["flag", "importance"])[..3], ["checkboxes", "flag", "importance"]);
    }

    /// A hand-edited or damaged file's order: unknown names, names that aren't text, the same one
    /// twice and a list of thousands keep the columns this version knows, once each, every
    /// column there; a value that isn't a list, or Quatrelle's own order, keeps nothing.
    #[test]
    fn a_hostile_column_order_is_read_leniently() {
        let mut names: Vec<serde_json::Value> = (0..5000).map(|i| json!(format!("column{i}"))).collect();
        names.extend([json!("flag"), json!(42), json!("flag"), json!(null), json!("size"), json!({"a": 1})]);
        let (p, unread) = Prefs::from_saved(&json!({"columnOrder": names, "keepDays": 250})).unwrap();
        assert!(unread.is_empty() && p.keep_days == 250, "{unread:?}");
        assert_eq!(p.column_order.len(), TABLE_COLUMNS.len(), "every column, once");
        let at = |c: &str| p.column_order.iter().position(|x| x == c);
        assert!(at("flag") < at("size"), "{:?}", p.column_order);
        for odd in [json!("flag"), json!(7), json!({"flag": 0}), json!(TABLE_COLUMNS)] {
            let (p, _) = Prefs::from_saved(&json!({"columnOrder": odd})).unwrap();
            assert!(p.column_order.is_empty(), "{odd}");
            assert_eq!(p.table_columns(), TABLE_COLUMNS);
        }
        // Kept as moved, and left out of the saved file while the columns stand in their own.
        let moved = Prefs { column_order: kept_order(&["flag", "importance"]), ..Default::default() };
        assert!(!moved.column_order.is_empty());
        assert_eq!(Prefs::from_saved(&moved.to_saved()).map(|(q, _)| q.column_order), Some(moved.column_order));
        assert!(Prefs::default().to_saved().get("columnOrder").is_none());
    }
}
