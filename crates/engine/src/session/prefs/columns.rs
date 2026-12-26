// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The message list's table's columns as the preferences keep them, those left out, those added,
//! the order they were moved to and the widths they were dragged to, read leniently from a saved
//! file a hand or a damaged disk may have changed (#345, #358); and, in `look`, which of them the
//! list shown has: every folder's, or the folder's own.

use super::*;

mod look;
pub use look::{FOLDER_LISTS_MAX, ListLook};

/// The columns of the message list's table shown until they're left out (View › Add columns): the
/// importance mark, the message's icon, the paperclip, the sender (the recipients in Sent), when
/// it came, its size, its categories and its flag. The subject is always there.
pub const LIST_COLUMNS: [&str; 8] = ["importance", "icon", "attachments", "from", "received", "size", "categories", "flag"];

/// The columns shown only once they're added: the recipients and those copied, when it was sent,
/// the folder and the account it's in, how its sender asked for it to be treated, when its
/// follow-up is due and when it expires.
pub const ADDED_COLUMNS: [&str; 8] = ["to", "cc", "sent", "folder", "account", "sensitivity", "due", "expires"];

/// Every column of the message list's table, in Quatrelle's own order (as Outlook's): the
/// checkboxes (shown only when chosen, [`Prefs::checkbox_column`]), the marks, the people, the
/// subject, the times, then the rest. Moved, they stand in [`Prefs::column_order`]'s.
pub const TABLE_COLUMNS: [&str; 18] = [
    "checkboxes",
    "importance",
    "icon",
    "attachments",
    "from",
    "to",
    "cc",
    "subject",
    "received",
    "sent",
    "size",
    "folder",
    "account",
    "categories",
    "sensitivity",
    "due",
    "expires",
    "flag",
];

/// The least and the most a column can be dragged to, in points; `None` for one that has a width of
/// its own (the marks) or takes what the others leave (the subject).
pub fn column_bounds(name: &str) -> Option<(u16, u16)> {
    match name {
        "from" | "to" | "cc" => Some((60, 600)),
        "received" | "sent" | "expires" | "due" => Some((70, 320)),
        "size" => Some((40, 160)),
        "categories" | "folder" | "account" | "sensitivity" => Some((50, 320)),
        _ => None,
    }
}

/// `width` as column `name` can have it: a number, brought within its bounds.
pub fn column_width(name: &str, width: f64) -> Option<u16> {
    let (least, most) = column_bounds(name)?;
    // Finite and within the bounds: the cast loses nothing but the fraction.
    width.is_finite().then(|| width.round().clamp(f64::from(least), f64::from(most)) as u16)
}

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

/// An order as saved: the names this version knows, once each, the others after them in their
/// place ([`ordered_columns`]); a value that isn't a list, Quatrelle's own.
fn read_order(v: &Value) -> Vec<String> {
    let names: Vec<&str> = v.as_array().map(Vec::as_slice).unwrap_or_default().iter().filter_map(Value::as_str).collect();
    kept_order(&names)
}

/// Names as saved: those among `known`, once each. A column of another version, a name that isn't
/// text or a value that isn't a list is left out.
fn read_names(v: &Value, known: &[&str]) -> BTreeSet<String> {
    let names = v.as_array().map(Vec::as_slice).unwrap_or_default();
    names.iter().filter_map(Value::as_str).filter(|n| known.contains(n)).map(str::to_string).collect()
}

/// Widths as saved, width by width: one that isn't a number is left out alone, one out of bounds
/// brought within them, a column this version doesn't know passed over.
pub(crate) fn read_widths(v: &Value) -> BTreeMap<String, u16> {
    let width = |c: &str| v.get(c).and_then(Value::as_f64).and_then(|w| column_width(c, w));
    TABLE_COLUMNS.into_iter().filter_map(|c| width(c).map(|w| (c.to_string(), w))).collect()
}

pub(super) fn checked_column_order<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(read_order(&<Value as serde::Deserialize>::deserialize(d)?))
}

pub(super) fn checked_hidden_columns<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeSet<String>, D::Error> {
    Ok(read_names(&<Value as serde::Deserialize>::deserialize(d)?, &LIST_COLUMNS))
}

pub(super) fn checked_added_columns<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeSet<String>, D::Error> {
    Ok(read_names(&<Value as serde::Deserialize>::deserialize(d)?, &ADDED_COLUMNS))
}

pub(super) fn checked_column_widths<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, u16>, D::Error> {
    Ok(read_widths(&<Value as serde::Deserialize>::deserialize(d)?))
}

pub(super) fn checked_folder_lists<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, ListLook>, D::Error> {
    Ok(look::read_folder_lists(&<Value as serde::Deserialize>::deserialize(d)?))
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
        names.extend([json!("size"), json!("size"), json!(42), json!(null), json!({"a": 1}), json!("subject"), json!("to"), json!("flag")]);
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
            [
                "checkboxes",
                "importance",
                "icon",
                "flag",
                "attachments",
                "from",
                "to",
                "cc",
                "subject",
                "received",
                "sent",
                "size",
                "folder",
                "account",
                "categories",
                "sensitivity",
                "due",
                "expires"
            ]
        );
        assert_eq!(ordered_columns(&["subject"]), TABLE_COLUMNS, "the others round it, as they stand");
        assert_eq!(
            ordered_columns(&["received", "zoe", "received", "from"]),
            [
                "checkboxes",
                "importance",
                "icon",
                "attachments",
                "received",
                "sent",
                "size",
                "folder",
                "account",
                "categories",
                "sensitivity",
                "due",
                "expires",
                "flag",
                "from",
                "to",
                "cc",
                "subject"
            ]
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
            assert_eq!(p.shared_look().columns(), TABLE_COLUMNS);
        }
        // Kept as moved, and left out of the saved file while the columns stand in their own.
        let moved = Prefs { column_order: kept_order(&["flag", "importance"]), ..Default::default() };
        assert!(!moved.column_order.is_empty());
        assert_eq!(Prefs::from_saved(&moved.to_saved()).map(|(q, _)| q.column_order), Some(moved.column_order));
        assert!(Prefs::default().to_saved().get("columnOrder").is_none());
    }

    /// The columns added and the widths, from a hand-edited or damaged file: names this version
    /// knows as ones to add, once; each width a number within its bounds; the rest left out, and
    /// the other settings kept.
    #[test]
    fn hostile_added_columns_and_widths_are_read_leniently() {
        let saved = json!({
            "addedColumns": ["to", "size", "zoe", 4, "to", "expires"],
            "columnWidths": {"from": 1e300, "received": -5, "size": "wide", "to": 120.4, "flag": 90, "zoe": 80, "cc": null},
            "keepDays": 250
        });
        let (p, unread) = Prefs::from_saved(&saved).unwrap();
        assert!(unread.is_empty() && p.keep_days == 250, "{unread:?}");
        assert_eq!(p.added_columns.iter().map(String::as_str).collect::<Vec<_>>(), ["expires", "to"]);
        let widths: Vec<(&str, u16)> = p.column_widths.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        assert_eq!(widths, [("from", 600), ("received", 70), ("to", 120)]);
        for odd in [json!("to"), json!(7), json!(null)] {
            let (p, _) = Prefs::from_saved(&json!({"addedColumns": odd, "columnWidths": odd, "keepDays": 250})).unwrap();
            assert!(p.added_columns.is_empty() && p.column_widths.is_empty() && p.keep_days == 250, "{odd}");
        }
        let plain = Prefs::default().to_saved();
        assert!(plain.get("addedColumns").is_none() && plain.get("columnWidths").is_none() && plain.get("folderLists").is_none());
    }

    /// A folder's own columns read field by field: one damaged starts from its default, the
    /// others stay; a place that isn't one, or that isn't a look, is passed over; no more than
    /// are kept.
    #[test]
    fn hostile_folder_lists_are_read_field_by_field() {
        let saved = json!({"folderLists": {
            "folder:a/INBOX": {"hidden": "size", "added": ["cc", 3], "order": ["zoe", "flag", "attachments"], "widths": {"cc": 90, "to": "x"}, "arrange": "sideways", "reverse": true},
            "folder:a/Sent": 7,
            "nowhere": {"reverse": true},
            "all:inbox": {"arrange": "size", "later": {"deep": [1]}}
        }, "keepDays": 250});
        let (p, unread) = Prefs::from_saved(&saved).unwrap();
        assert!(unread.is_empty() && p.keep_days == 250, "{unread:?}");
        assert_eq!(p.folder_lists.keys().map(String::as_str).collect::<Vec<_>>(), ["all:inbox", "folder:a/INBOX"]);
        let own = &p.folder_lists["folder:a/INBOX"];
        assert!(own.hidden.is_empty() && own.shows("cc") && own.reverse && own.arrange == Arrange::Date);
        let at = |name: &str| own.columns().iter().position(|c| *c == name);
        assert!(at("flag") < at("attachments"), "{:?}", own.columns());
        assert_eq!((own.widths.get("cc"), own.widths.len()), (Some(&90), 1));
        assert_eq!(p.folder_lists["all:inbox"].arrange, Arrange::Size);
        let many: serde_json::Map<String, Value> = (0..2_000).map(|i| (format!("folder:a/{i}"), json!({"reverse": true}))).collect();
        let (p, _) = Prefs::from_saved(&json!({"folderLists": many})).unwrap();
        assert_eq!(p.folder_lists.len(), FOLDER_LISTS_MAX);
        for odd in [json!("to"), json!([1]), json!(null)] {
            assert!(Prefs::from_saved(&json!({"folderLists": odd})).unwrap().0.folder_lists.is_empty(), "{odd}");
        }
    }
}
