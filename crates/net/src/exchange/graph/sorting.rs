// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Graph: how the mailbox sorts its mail — each message's categories (`message.categories`, by
//! name), the list of them with their colours (`outlook/masterCategories`), and whether a message
//! is Focused or Other (`inferenceClassification`, with a sender's override).

use quatrelle_model::organize::{category_name, outlook_color};
use quatrelle_model::{OTHER, is_keyword, keyword_for};

use super::*;

/// Most categories taken from one message, and from the mailbox's list.
const OF_A_MESSAGE: usize = 50;
const OF_THE_LIST: usize = 500;
/// The Inbox's newest messages looked at for the names in use, when the list is refused.
const LOOKED_AT: usize = 200;
/// How many times a message's list is read and written while the server says it changed between.
const ROUNDS: u32 = 3;

/// Why a message's categories weren't written: the server didn't say which it has, and a list
/// written without them would take them off.
pub const CATEGORIES_UNSAID: &str = "Microsoft 365 didn't say which categories a message has, so they weren't changed";

/// A message's names as the server says them, all of them and as they are; `None` when it didn't.
fn names(m: &Value) -> Option<Vec<&str>> {
    m.get("categories")?.as_array()?.iter().map(Value::as_str).collect()
}

/// What Graph's JSON says of a message's categories and of Focused or Other, on its flags.
/// Categories not said are left not said ([`Flags::server_categories`]).
pub(super) fn read(m: &Value, f: &mut Flags) {
    if let Some(said) = m.get("categories").and_then(Value::as_array) {
        let mut found: Vec<String> = Vec::new();
        for k in said.iter().filter_map(Value::as_str).filter_map(category_name).map(keyword_for).filter(|k| is_keyword(k)) {
            if found.len() >= OF_A_MESSAGE {
                break;
            }
            if !found.iter().any(|o| o.eq_ignore_ascii_case(&k)) {
                found.push(k);
            }
        }
        f.take_server_categories(&found);
    }
    if m.get("inferenceClassification").and_then(Value::as_str).is_some_and(|c| c.eq_ignore_ascii_case("other")) {
        f.set_keyword(OTHER, true);
    }
}

/// What the server says (`now`) taken into the flags kept of a message.
pub(super) fn take(kept: &mut Flags, now: &Flags) {
    if let Some(said) = &now.server_categories {
        kept.take_server_categories(said);
    }
    // (Asked for together: where neither was said, it stays where it was.)
    if now.server_categories.is_some() || now.has(OTHER) {
        kept.set_keyword(OTHER, now.has(OTHER));
    }
}

/// Put the category `name` on messages (`/me` or another mailbox, and the id), or take it off.
/// Graph keeps a message's categories as one list: each is read, and written back with the name in
/// it, or without, so those another device put on since stay. One gone is passed over; one refused
/// doesn't leave the others without the change.
pub(super) fn set_category(c: &Client, mut on_these: Vec<(String, String)>, name: &str, on: bool) -> Result<()> {
    let wanted = name.trim().to_lowercase();
    let same = |n: &str| n.trim().to_lowercase() == wanted;
    let mut refused = Ok(());
    for round in 1..=ROUNDS {
        let asked: Vec<(&str, String, Option<Value>)> =
            on_these.iter().map(|(me, id)| ("GET", format!("{me}/messages/{}?$select=id,categories", seg(id)), None)).collect();
        let mut changes = Vec::new();
        let mut of = Vec::new();
        for ((me, id), (status, body)) in on_these.into_iter().zip(c.batch(&asked)?) {
            if status == 404 {
                continue;
            }
            if let Err(e) = status_error_of(status, Some(&body)) {
                refused = refused.and(Err(e));
                continue;
            }
            let Some(mut list) = names(&body) else {
                refused = refused.and(Err(NetError::No(CATEGORIES_UNSAID.into())));
                continue;
            };
            if list.iter().any(|n| same(n)) == on {
                continue;
            }
            if on {
                list.push(name.trim());
            } else {
                list.retain(|n| !same(n));
            }
            changes.push(("PATCH", format!("{me}/messages/{}", seg(&id)), Some(json!({ "categories": list }))));
            of.push((me, id));
        }
        let mut again = Vec::new();
        for (which, (status, body)) in of.into_iter().zip(c.batch(&changes)?) {
            match status {
                // Changed there meanwhile: its list is read again.
                412 if round < ROUNDS => again.push(which),
                404 => {}
                _ => refused = refused.and(status_error_of(status, Some(&body))),
            }
        }
        if again.is_empty() {
            break;
        }
        on_these = again;
        std::thread::sleep(std::time::Duration::from_millis(u64::from(round) * 50));
    }
    refused
}

/// Whether an address can be a sender's, as an override names one.
fn is_address(a: &str) -> bool {
    a.len() <= 320 && a.contains('@') && !a.chars().any(|c| c.is_control() || c.is_whitespace() || "<>\",;".contains(c))
}

/// Put messages in Other (or in Focused), and all mail to come from `sender` when given: an
/// override touches none of the mail already there. Made again after an answer lost, it comes out
/// the same (a second override of one address changes the first).
pub(super) fn set_other(c: &Client, these: Vec<(String, String)>, other: bool, sender: Option<&str>) -> Result<()> {
    let class = if other { "other" } else { "focused" };
    let reqs = these
        .into_iter()
        .map(|(me, id)| ("PATCH", format!("{me}/messages/{}", seg(&id)), Some(json!({ "inferenceClassification": class }))))
        .collect();
    let moved = flags::patch_all(c, reqs);
    let Some(address) = sender else { return moved };
    if !is_address(address) {
        return moved.and(Err(NetError::No("the sender has no address to go by".into())));
    }
    let rule = json!({"classifyAs": class, "senderEmailAddress": {"name": address, "address": address}});
    moved.and(c.post("/me/inferenceClassification/overrides", &rule).map(drop))
}

/// The categories the mailbox offers, each with its colour in Quatrelle's palette (none when it
/// has none there). Where the list is refused, those the Inbox's newest mail carries, without
/// colours.
pub fn master_categories(c: &Client) -> Result<Vec<(String, Option<u8>)>> {
    let listed = match c.all("/me/outlook/masterCategories?$top=100", OF_THE_LIST) {
        Ok(list) => list.iter().filter_map(|v| Some((v.get("displayName")?.as_str()?.to_string(), color_of(v)))).collect(),
        Err(NetError::No(e)) => {
            log::info!(
                "the mailbox's category list was refused ({}); the names its mail carries are taken",
                quatrelle_model::job::refusal_for_log(&e)
            );
            let mail = c.all(&format!("/me/mailFolders/inbox/messages?$top={LOOKED_AT}&$select=id,categories"), LOOKED_AT)?;
            mail.iter().filter_map(names).flatten().map(|n| (n.to_string(), None)).collect::<Vec<_>>()
        }
        Err(e) => return Err(e),
    };
    let mut seen = std::collections::HashSet::new();
    let fit = listed.into_iter().filter_map(|(name, color)| Some((category_name(&name)?.to_string(), color)));
    Ok(fit.filter(|(name, _)| seen.insert(name.to_lowercase())).take(OF_THE_LIST).collect())
}

/// A category's colour: `preset0` to `preset24`, numbered as Exchange's own list numbers them;
/// `none`, or one not known, is none.
fn color_of(v: &Value) -> Option<u8> {
    let color = v.get("color")?.as_str()?.to_ascii_lowercase();
    outlook_color(color.strip_prefix("preset")?.parse().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a stranger or a damaged answer says of categories is bounded, and nothing said isn't
    /// taken for none.
    #[test]
    fn categories_are_read_with_care() {
        let of = |v: Value| flags(&json!({ "categories": v }));
        let f = of(json!(["Work", " work ", "Été", "", "a\u{202e}b", "two\nlines", "x".repeat(300), 7]));
        assert_eq!(f.server_categories.as_deref(), Some(&["work".to_string(), keyword_for("Été")][..]));
        assert!(f.has("work") && f.has(&keyword_for("Été")) && f.keywords.len() == 2, "{f:?}");
        assert_eq!(of(json!((0..5000).map(|i| format!("c{i}")).collect::<Vec<_>>())).keywords.len(), OF_A_MESSAGE);
        assert_eq!(of(Value::Null).server_categories, None);
        assert_eq!(flags(&json!({"id": "m"})).server_categories, None);
        assert_eq!(of(json!([])).server_categories, Some(Vec::new()));
        assert!(flags(&json!({"inferenceClassification": "Other"})).has(OTHER));
        assert!(!flags(&json!({"inferenceClassification": "focused"})).has(OTHER));
    }

    #[test]
    fn a_sender_is_an_address() {
        assert!(is_address("ana@studio.example"));
        for bad in ["", "ana", "a@b\r\nx", "<a@b>", "a b@c", &format!("{}@x", "a".repeat(400))] {
            assert!(!is_address(bad), "{bad:?}");
        }
    }

    #[test]
    fn colours_are_the_presets() {
        let c = |s: &str| color_of(&json!({ "color": s }));
        assert_eq!((c("preset0"), c("Preset7"), c("preset24")), (outlook_color(0), outlook_color(7), outlook_color(24)));
        assert_eq!((c("none"), c("preset25"), c("preset-1"), c("#ff0000")), (None, None, None, None));
    }
}
