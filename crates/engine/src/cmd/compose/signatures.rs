// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: the named signatures (one list for every account), which of them each account's new
//! messages and its replies get, and one put in the message being written (Message › Signature).

use quatrelle_mime::InlinePicture;
use quatrelle_mime::rich::Styles;
use quatrelle_mime::rich::signatures::free_name;

use super::*;
use crate::session::{Eyes, Spot};
use crate::{NamedSignature, SignatureUse};

/// The longest text and HTML taken in, in characters.
const TEXT_MAX: usize = 10_000;
const HTML_MAX: usize = 200_000;
/// Most palette entries a signature's styles may bring (a hostile caller aside, a few dozen).
const LOOKS_MAX: usize = 1000;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("signatures.list", "Signatures", "Message › Include › Signature", list),
        CommandSpec::new("signatures.save", "Save signature", "Message › Include › Signature", save)
            .params(r#"{"name": string (one line, at most 100 characters), "signature"?: string (its text; needed for a new one), "styles"?: object, "html"?: string (its look as HTML: bold, colours, sizes, links; the text then comes from it), "rawHtml"?: string (written in HTML, sent as it is, cleaned), "pictures"?: [object] (the pictures its text names, as the editor keeps them), "was"?: string (its name before, renamed)} (each account that uses it adds it as it is now)"#)
            // What messages go out with, and its web pictures fetched at once.
            .asks(),
        CommandSpec::new("signatures.duplicate", "Duplicate signature", "Message › Include › Signature", duplicate)
            .params(r#"{"name": string, "as"?: string (the copy's name; default the same, numbered)}"#)
            .asks(),
        CommandSpec::new("signatures.remove", "Delete signature", "Message › Include › Signature", remove)
            .params(r#"{"name": string} (an account that used it adds none there; answers which: {"newMessages": [account], "replies": [account]})"#)
            .asks(),
        CommandSpec::new("account.signatures", "Signatures of an account", "Message › Include › Signature", account_signatures)
            .params(r#"{"account": string, "newMessages"?: string|null (the name of the signature its new messages get; null: none; absent: as it was), "replies"?: string|null (the same for its replies and forwards)}"#)
            .asks(),
        CommandSpec::new("compose.insertSignature", "Insert signature", "Message › Include › Signature", insert).params(
            r#"{"signature"?: string|null (the name of the one put in; null: the message's is taken out; default the account's), "at"?: number (the character it goes at when the message has none; default the end of what's written)} (the one in the message is replaced where it stands, as it was put in: one changed by hand is left, and the new one goes in besides; answers {"inserted": number|null, "end": number, "cursor": number (where a cursor at `at` goes)})"#,
        ),
    ]
}

fn list(s: &mut Session, _: &Value) -> CmdResult {
    let users = |id: &str, reply: bool| -> Vec<String> {
        s.accounts.iter().map(|a| a.config.id.clone()).filter(|a| s.account_signature(a, reply).is_some_and(|x| x.id == id)).collect()
    };
    let list: Vec<Value> = s
        .signatures()
        .iter()
        .map(|x| {
            json!({
                "name": x.name,
                "text": if x.is_html() { x.words() } else { x.text.clone() },
                "formatted": !x.styles.is_plain(),
                "writtenInHtml": x.is_html(),
                "pictures": x.pictures.len(),
                "newMessages": users(&x.id, false),
                "replies": users(&x.id, true),
            })
        })
        .collect();
    Ok(json!({ "signatures": list }))
}

/// The signature `name` names, and its place in the list.
fn named(s: &Session, name: &str) -> Result<(usize, NamedSignature), CmdError> {
    let found = s.signature_named(name).map(|x| x.id.clone());
    let at =
        s.signatures().iter().position(|x| Some(&x.id) == found.as_ref()).ok_or_else(|| CmdError::Params("no signature has that name".into()))?;
    s.signatures().get(at).cloned().map(|x| (at, x)).ok_or_else(|| CmdError::Params("no signature has that name".into()))
}

/// The signature's look from `styles` (the editor's own, as JSON) or `html`: the text and styles
/// a message shows.
fn look(v: &Value) -> Result<(String, Styles), CmdError> {
    let text: String = p::str(v, "signature").unwrap_or_default().chars().take(TEXT_MAX).collect();
    if let Some(given) = v.get("styles").filter(|st| !st.is_null()) {
        let mut styles: Styles = serde_json::from_value(given.clone()).map_err(|e| CmdError::Params(format!("styles: {e}")))?;
        styles.palette.truncate(LOOKS_MAX);
        styles.fit(&text);
        return Ok((text, styles));
    }
    if let Some(html) = p::str(v, "html").filter(|h| !h.trim().is_empty()) {
        let (read, styles) = quatrelle_mime::signature_html(&html.chars().take(HTML_MAX).collect::<String>());
        if !read.trim().is_empty() && !styles.is_plain() {
            let read: String = read.chars().take(TEXT_MAX).collect();
            let mut styles = styles;
            styles.fit(&read);
            return Ok((read, styles));
        }
    }
    let styles = Styles::plain(&text);
    Ok((text, styles))
}

/// What a signature says and shows, as `account.setSignature` and `signatures.save` are given
/// it, `had` being the pictures it had (they stay while its text or its HTML names them);
/// `None` when there are no words.
fn content(v: &Value, had: &[InlinePicture]) -> Result<Option<NamedSignature>, CmdError> {
    let mut pictures: Vec<InlinePicture> = v.get("pictures").and_then(|p| serde_json::from_value(p.clone()).ok()).unwrap_or_default();
    for p in had {
        if !pictures.iter().any(|q| q.cid == p.cid) {
            pictures.push(p.clone());
        }
    }
    if let Some(html) = p::str(v, "rawHtml").filter(|h| !h.trim().is_empty()) {
        return crate::signature_from_html(&html.chars().take(HTML_MAX).collect::<String>(), pictures).map(Some);
    }
    let (text, styles) = look(v)?;
    crate::signature_from_text(&text, styles, pictures)
}

/// `account.setSignature`: the account's own signature, and where it's added (Outlook's New
/// messages and Replies/forwards).
pub(in crate::cmd) fn set_signature(s: &mut Session, v: &Value) -> CmdResult {
    let id = p::req_str(v, "account")?.to_string();
    p::req_str(v, "signature")?;
    let had = s.account(&id).ok_or_else(|| CmdError::Params(format!("no account `{id}`")))?.config.signature_id.clone();
    let had = s.signatures().iter().find(|x| x.id == had).map(|x| x.pictures.clone()).unwrap_or_default();
    let sig = content(v, &had)?;
    s.set_account_signature(&id, sig, p::bool(v, "newMessages"), p::bool(v, "replies"))?;
    // Its pictures on the web: fetched and kept with it.
    s.fetch_signature_pictures();
    let name = s.account(&id).and_then(|a| s.signatures().iter().find(|x| x.id == a.config.signature_id).map(|x| x.name.clone()));
    Ok(json!({ "account": id, "name": name }))
}

fn save(s: &mut Session, v: &Value) -> CmdResult {
    let name = crate::signature_name(p::req_str(v, "name")?).ok_or_else(|| CmdError::Params("a signature needs a name".into()))?;
    // Renamed, or the one of that name, changed; else a new one.
    let was = match p::str(v, "was") {
        Some(was) => Some(named(s, was)?),
        None => named(s, &name).ok(),
    };
    let given = ["signature", "html", "rawHtml"].into_iter().any(|k| p::str(v, k).is_some());
    let had = was.as_ref().map(|(_, x)| x.pictures.clone()).unwrap_or_default();
    let mut list = s.signatures().as_ref().clone();
    let same = |was: &(usize, NamedSignature)| was.1.clone();
    let sig = if given { content(v, &had)? } else { was.as_ref().map(same) };
    let sig = sig.ok_or_else(|| CmdError::Params(crate::SIGNATURE_NEEDS_WORDS.into()))?;
    match was {
        Some((at, was)) => {
            if let Some(slot) = list.get_mut(at) {
                *slot = NamedSignature { id: was.id, name: name.clone(), ..sig };
            }
        }
        None => {
            let id = s.signature_id(&list);
            list.push(NamedSignature { id, name: name.clone(), ..sig });
        }
    }
    s.save_signatures(list, &[])?;
    Ok(json!({ "name": name }))
}

fn duplicate(s: &mut Session, v: &Value) -> CmdResult {
    let (at, sig) = named(s, p::req_str(v, "name")?)?;
    let mut list = s.signatures().as_ref().clone();
    let name = match p::str(v, "as") {
        Some(name) => crate::signature_name(name).ok_or_else(|| CmdError::Params("a signature needs a name".into()))?,
        None => free_name(&sig.name, &list.iter().map(|x| x.name.as_str()).collect::<Vec<_>>()),
    };
    let id = s.signature_id(&list);
    list.insert(at.saturating_add(1).min(list.len()), NamedSignature { id, name: name.clone(), ..sig });
    s.keep_signatures(list, &[])?;
    Ok(json!({ "name": name }))
}

fn remove(s: &mut Session, v: &Value) -> CmdResult {
    let (at, sig) = named(s, p::req_str(v, "name")?)?;
    let users = |reply: bool| -> Vec<String> {
        s.accounts.iter().map(|a| a.config.id.clone()).filter(|a| s.account_signature(a, reply).is_some_and(|x| x.id == sig.id)).collect()
    };
    let (new, replies) = (users(false), users(true));
    let mut list = s.signatures().as_ref().clone();
    list.remove(at);
    s.keep_signatures(list, &[])?;
    Ok(json!({ "removed": sig.name, "newMessages": new, "replies": replies }))
}

fn account_signatures(s: &mut Session, v: &Value) -> CmdResult {
    let account = p::req_str(v, "account")?.to_string();
    if s.account(&account).is_none() {
        return Err(CmdError::Params(format!("no account `{account}`")));
    }
    let now = s.signature_use(&account);
    let chosen = |key: &str, now: Option<String>| match v.get(key) {
        None => Ok(now),
        Some(Value::Null) => Ok(None),
        Some(Value::String(name)) => named(s, name).map(|(_, x)| Some(x.id)),
        Some(_) => Err(CmdError::Params(format!("`{key}` is a signature's name, or null"))),
    };
    let uses = SignatureUse { new: chosen("newMessages", now.new)?, replies: chosen("replies", now.replies)? };
    s.keep_signatures(s.signatures().as_ref().clone(), &[(account.clone(), uses)])?;
    let name = |reply: bool| s.account_signature(&account, reply).map(|x| x.name.clone());
    Ok(json!({ "account": account, "newMessages": name(false), "replies": name(true) }))
}

/// A signature into the message being written: in place of the one there, wherever the cursor
/// is, else at the cursor on a line of its own; or that one taken out.
fn insert(s: &mut Session, v: &Value) -> CmdResult {
    let c = s.compose.as_ref().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
    let sig = match v.get("signature") {
        Some(Value::Null) => None,
        Some(Value::String(name)) => Some(named(s, name)?.1),
        Some(_) => return Err(CmdError::Params("`signature` is a signature's name, or null".into())),
        None => {
            let own = s.signature_to_insert(&c.account, c.mode.is_some()).cloned();
            Some(own.ok_or_else(|| CmdError::Params("this account has no signature yet: make one with Signatures…".into()))?)
        }
    };
    let at = p::u64(v, "at").map(|a| usize::try_from(a).unwrap_or(usize::MAX));
    s.choose_signature(sig.as_ref(), Spot::At(at), Eyes::Off).map(|(put, _)| put)
}
