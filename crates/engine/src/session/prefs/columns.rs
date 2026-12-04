// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The message list's table's columns as the preferences keep them, read leniently from a
//! saved file a hand or a damaged disk may have changed (#345).

use super::*;

/// The columns of the message list's table that can be left out (View › Add columns): the
/// importance mark, the message's icon, the paperclip, its size, its categories and its flag.
/// The sender, subject and date are always there.
pub const LIST_COLUMNS: [&str; 6] = ["importance", "icon", "attachments", "size", "categories", "flag"];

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
}
