// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: writing messages, and attachments.

use quatrelle_model::MessageKey;

use super::*;

mod again;
mod cloud;
mod finding;
mod saving;
mod templates;
pub(super) use saving::{export_pdf, message_headers, refuse_runnable, save_message, save_messages};
pub(crate) use saving::{mark_from_internet, write_file};
use saving::{preview_attachment, save_all_attachments, save_attachment};

pub(super) fn commands() -> Vec<CommandSpec> {
    let mut all = vec![
        // Compose
        CommandSpec::new("compose.list", "Messages being written", "Message", |s, _| {
            let active = s.compose.as_ref().map(|c| c.id);
            Ok(json!(s.all_composes().map(|c| json!({"id": c.id, "subject": c.subject, "to": c.to, "active": Some(c.id) == active})).collect::<Vec<_>>()))
        }),
        CommandSpec::new("compose.activate", "Switch to a message being written", "Message", |s, v| {
            let id = p::u64(v, "id").ok_or_else(|| CmdError::Params("`id` is required (from compose.list)".into()))?;
            if s.activate_compose(id) { Ok(json!({"active": id})) } else { Err(CmdError::Params(format!("no message {id} is being written"))) }
        })
        .params(r#"{"id": number (from compose.list)}"#),
        CommandSpec::new("compose.keepAll", "Keep the messages being written", "Closing Quatrelle", |s, _| {
            let kept = s.keep_drafts();
            Ok(json!({ "kept": kept }))
        }),
        CommandSpec::new("compose.update", "Edit message", "Message", compose_update)
            .params(r#"{"to"?: string, "cc"?: string, "bcc"?: string, "subject"?: string, "body"?: string, "marks"?: bool (the body uses **bold**, *italic*, - lists…), "account"?: string, "from"?: string (who it's from: a shared mailbox the account opens, or another address it may send from; empty: the account's own), "importance"?: "high"|"normal"|"low", "readReceipt"?: bool, "replyTo"?: string (where replies go), "sendAfter"?: number (Unix seconds: held in the Outbox until then; 0 sends at once), "sensitivity"?: "normal"|"personal"|"private"|"confidential", "expires"?: number (Unix seconds; 0: never), "deliveryReceipt"?: bool, "sentCopy"?: "usual"|"none"|{"folder": string (a folder of the same account, its path)}, "voting"?: string (voting buttons, `;`-separated: "Approve;Reject"; Exchange accounts), "followUp"?: {"due"?: "today"|"tomorrow"|"thisWeek"|"nextWeek"|"none"|"YYYY-MM-DD", "reminder"?: "YYYY-MM-DDTHH:MM"|"none"} (its copy in Sent flagged so, until a reply) | false}"#)
            .when(has_compose),
        CommandSpec::new("compose.mailTips", "What the server says about the recipients", "Message", compose_mail_tips)
            .params(r#"{"refresh"?: bool (ask again, even if this set of recipients was asked about)}"#)
            .when(has_compose),
        CommandSpec::new("compose.language", "Language", "Message › Review", |s, v| {
            let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
            let lang = p::str(v, "language").unwrap_or("").trim().to_ascii_lowercase();
            if lang.len() > 16 || !lang.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_')) {
                return Err(CmdError::Params("`language` is a code such as `fr`, `en` or `all`".into()));
            }
            c.language = lang;
            Ok(json!({"language": c.language}))
        })
        .params(r#"{"language": string (`fr`, `en`… as the dictionaries are named; `all`: every dictionary; empty: the interface's language)}"#)
        .when(has_compose),
        CommandSpec::new("compose.checkNames", "Check Names", "Message › Names", check_names).when(has_compose),
        CommandSpec::new("compose.chooseName", "Choose who a name means", "Message › Names", choose_name)
            .params(r#"{"token": string (the name as typed), "email"?: string (the person meant; neither it nor itemId: leave the name as typed), "name"?: string, "kind"?: kind code, "itemId"?: string (a contact group's)}"#)
            .when(has_compose),
        CommandSpec::new("contacts.directory", "Search the directory", "Message › Names", search_directory).params(
            r#"{"query": string (the start of a name, a first or last name, an alias or an address), "account"?: string (an Exchange account)}"#,
        ),
        CommandSpec::new("compose.replaceText", "Replace a stretch of the message", "Message", compose_replace_text)
            .params(
                r#"{"from": number (byte offset), "to": number, "text": string, "field"?: "body" (default) | "subject" (the subject: byte offsets into it)}"#,
            )
            .when(has_compose),
        CommandSpec::new("compose.mention", "Mention someone in the text", "Message", |s, v| {
            let email = p::req_str(v, "email")?.trim().to_string();
            let name = p::req_str(v, "name")?.trim().to_string();
            let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
            if c.sending {
                return Err(CmdError::Disabled("the message is being sent".into()));
            }
            let subject = match p::str(v, "field") {
                None | Some("body") => false,
                Some("subject") => true,
                Some(_) => return Err(CmdError::Params("`field` is \"body\" or \"subject\"".into())),
            };
            let n = if subject { c.subject.chars().count() } else { c.body.chars().count() };
            let at = p::u64(v, "at").map_or(n, |a| usize::try_from(a).unwrap_or(n).min(n));
            let end = if subject { c.insert_subject_mention(&email, &name, at)? } else { c.insert_mention(&email, &name, at)? };
            Ok(json!({ "at": end, "to": c.to }))
        })
        .params(
            r#"{"email": string, "name": string, "at"?: number (the cursor, just after the `@…` typed; default the end of the text), "field"?: "body" (default) | "subject"} (the `@…` becomes `@name`, in the text as a mailto link, in the subject as plain text, and the person goes in To unless already in To or Cc; answers {"at": where the cursor goes, "to": the To field})"#,
        )
        .when(has_compose),
        CommandSpec::new("spelling.add", "Add a word to the dictionary", "Message", |s, v| {
            let word = p::req_str(v, "word")?.trim().to_lowercase();
            if word.is_empty() || word.chars().count() > 64 {
                return Err(CmdError::Params("a word is needed".into()));
            }
            if !s.prefs.spelling.iter().any(|w| w.eq_ignore_ascii_case(&word)) {
                s.prefs.spelling.push(word.clone());
                s.prefs.spelling.sort();
            }
            Ok(json!({"word": word, "words": s.prefs.spelling}))
        })
        .params(r#"{"word": string}"#),
        CommandSpec::new("spelling.remove", "Remove a word from the dictionary", "Message", |s, v| {
            let word = p::req_str(v, "word")?.trim().to_lowercase();
            s.prefs.spelling.retain(|w| !w.eq_ignore_ascii_case(&word));
            Ok(json!({"word": word, "words": s.prefs.spelling}))
        })
        .params(r#"{"word": string}"#),
        CommandSpec::new("compose.attach", "Attach file", "Message › Insert", attach).params(r#"{"path": string} | {"name": string, "data": [bytes]}"#).when(has_compose).asks_when(|_, v| v.get("path").is_some()),
        // What another program put on the clipboard as HTML: its tables stay tables (issue #268).
        CommandSpec::new("compose.pasteHtml", "Paste", "Message", |s, v| {
            let html = p::req_str(v, "html")?;
            let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
            let n = c.body.chars().count();
            let at = p::u64(v, "at").map_or(n, |a| usize::try_from(a).unwrap_or(n).min(n));
            let parts = quatrelle_mime::pasted_tables(html).unwrap_or_else(|| {
                let (text, styles) = quatrelle_mime::rich::from_rich(&quatrelle_mime::html_to_rich(html));
                vec![quatrelle_mime::Pasted::Text(text, styles)]
            });
            let cursor = c.paste_parts(at..at, parts);
            Ok(json!({ "at": cursor, "tables": c.table_places().len() }))
        })
        .params(r#"{"html": string (as another program puts it on the clipboard: its tables stay tables, sent as they are), "at"?: number (the character it goes in at; default the end)} (answers {"at": where the cursor goes, "tables": the message's tables})"#)
        .when(has_compose),
        CommandSpec::new("compose.attachItem", "Attach item", "Message › Insert", attach_item)
            .params(r#"{"kind": "message" | "contact" | "event", "id": string}"#)
            .when(has_compose),
        // Messages dragged from the list onto the message (issue #270).
        CommandSpec::new("compose.attachMessages", "Attach messages", "Message › Insert", attach_messages)
            .params(r#"{"keys"?: [string] (the messages' keys; the selected ones when left out)} (each attached whole, an .eml, as Forward as attachment attaches one)"#)
            .when(has_compose),
        CommandSpec::new("compose.insertPicture", "Insert picture", "Message › Insert", insert_picture)
            .params(r#"{"path": string} | {"name": string, "data": [bytes]}, "insert"?: bool (default true), "at"?: number (character; default the end), "width"?: number (CSS pixels it's shown and sent at; default its own width), "line"?: bool (on a line of its own), "quoteCell"?: number (into that block of text of the original under a reply, `at` counted in it)"#)
            .when(has_compose).asks_when(|_, v| v.get("path").is_some()),
        CommandSpec::new("compose.resizePicture", "Picture size", "Message › Picture", resize_picture)
            .params(r#"{"cid": string, "width"?: number (CSS pixels; 0 or none: its own width)}"#)
            .when(has_compose),
        CommandSpec::new("compose.format", "Plain text / Formatted", "Message › Format", |s, v| {
            let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
            c.plain = p::bool(v, "plain").unwrap_or(!c.plain);
            Ok(json!({"plain": c.plain}))
        })
        .params(r#"{"plain"?: bool}"#)
        .when(has_compose),
        CommandSpec::new("compose.removeAttachment", "Remove attachment", "Message › Insert", remove_attachment).params(r#"{"index": number}"#).when(has_compose),
        CommandSpec::new("compose.saveAttachment", "Save attachment", "Message › Insert", save_compose_attachment)
            .params(r#"{"index": number, "path": string, "open"?: bool (saved to be opened by another app: never a file that runs code)}"#)
            .when(has_compose).asks(),
        CommandSpec::new("compose.send", "Send", "Message", |s, v| {
            s.send_compose(p::bool(v, "allowEmptySubject").unwrap_or(false), p::bool(v, "checked").unwrap_or(false))
        })
        .key("Mod+Enter / Alt+S")
        .params(r#"{"allowEmptySubject"?: bool, "checked"?: bool (without it, a message to a lookalike address, showing many people each other's addresses, or saying something is attached with nothing attached is held, and the answer is {"check": [...]}; the user's to say, refused from an AI agent)}"#)
        .when(can_send_compose).asks(),
        CommandSpec::new("compose.hideRecipients", "Put everyone in Bcc", "Message", |s, _| s.hide_recipients()).when(has_compose),
        CommandSpec::new("compose.saveDraft", "Save draft", "Message", |s, _| s.save_draft()).key("Mod+S").when(has_compose),
        CommandSpec::new("compose.discard", "Discard", "Message", discard)
            .when(has_compose)
            // What was written is lost, and its copies in Drafts are deleted for good.
            .asks_when(|s, _| s.compose_written() || s.compose.as_ref().is_some_and(|c| c.draft.is_some() || !c.saved_id.is_empty())),
        CommandSpec::new("compose.popOut", "Pop out", "Message", |s, _| {
            let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
            c.window = true;
            Ok(json!({"window": true}))
        })
        .when(has_compose),
        CommandSpec::new("compose.popIn", "Pop in", "Message", |s, _| {
            let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
            c.window = false;
            Ok(json!({"window": false}))
        })
        .when(has_compose),
        CommandSpec::new("compose.close", "Close", "Message", close_compose)
            .params(r#"{"save"?: bool (keep it in Drafts; default true)}"#)
            .when(has_compose)
            // Unsaved, what was written is lost.
            .asks_when(|s, v| p::bool(v, "save") == Some(false) && s.compose_written()),
        CommandSpec::new("draft.edit", "Edit draft", "Message list › Drafts", |s, v| {
            let k = key_param(s, v)?;
            s.edit_draft(&k)
        })
        .params(r#"{"key": "account:validity:uid:folder"}"#),
        CommandSpec::new("contacts.suggest", "Suggest recipients", "Message › To", |s, v| {
            let q = p::req_str(v, "query")?.to_string();
            let max = crate::MAX_SUGGESTIONS;
            let limit = p::u64(v, "limit").map_or(max, |n| usize::try_from(n).unwrap_or(max).clamp(1, max));
            // The whole book first, as a command has no frames to read it a slice at a time by.
            s.contacts_whole();
            let field = crate::FieldId { window: 0, name: "cli" };
            let found = s.people_suggest(field, None, &quatrelle_model::addr::Accepts::RECIPIENTS, &q);
            let list: Vec<Value> = found
                .iter()
                .take(limit)
                .map(|x| {
                    let mut o = super::people::suggestion_json(x);
                    let c = s.known_contact(&x.who.address);
                    o["address"] = json!(x.who.text());
                    o["sent"] = json!(c.map_or(0, |c| c.sent));
                    o["received"] = json!(c.map_or(0, |c| c.received));
                    o
                })
                .collect();
            Ok(json!(list))
        })
        .params(r#"{"query": string, "limit"?: number (at most 8)} → [{"name", "email", "address", "sent", "received", "kind", "source"}]"#),
        // Outlook's × beside a suggestion.
        CommandSpec::new("contacts.forget", "Remove from suggestions", "Message › To", |s, v| {
            let email = p::req_str(v, "email")?.trim().to_string();
            if !email.contains('@') {
                return Err(CmdError::Params(format!("`{email}` isn't an email address")));
            }
            Ok(json!({ "email": email, "removed": s.forget_contact(&email) }))
        })
        .params(r#"{"email": string} (stays out of the suggestions until written to)"#),
        // Attachments
        CommandSpec::new("attachment.save", "Save attachment", "Reading pane", save_attachment)
            .params(r#"{"index": number, "path": string, "open"?: bool (saved to be opened by another app: never a file that runs code)}"#)
            .when(has_reading).asks(),
        CommandSpec::new("attachment.saveAll", "Save all attachments", "Reading pane", save_all_attachments).params(r#"{"dir": string, "indices"?: [number] (only these attachments)}"#).when(has_reading).asks(),
        CommandSpec::new("attachment.preview", "Preview attachment", "Reading pane", preview_attachment).params(r#"{"index": number}"#).when(has_reading).asks(),
    ];
    // Files of the user's Nextcloud, as links or copies.
    all.extend(cloud::commands());
    // Find and Replace in the message (Format Text › Editing).
    all.extend(finding::commands());
    // My templates (upstream issue #327).
    all.extend(templates::commands());
    // A message sent again, or made the start of a new one.
    all.extend(again::commands());
    all
}

pub(super) fn compose_mail_tips(s: &mut Session, v: &Value) -> CmdResult {
    s.request_mail_tips(p::bool(v, "refresh").unwrap_or(false))
}

pub(super) fn compose_update(s: &mut Session, v: &Value) -> CmdResult {
    let account = p::str(v, "account").map(str::to_string);
    if let Some(a) = &account
        && s.account(a).is_none()
    {
        return Err(CmdError::Params(format!("no account `{a}`")));
    }
    // Flagged to follow up once sent, as Follow Up › a day flags a message: read before anything
    // changes.
    let follow_up = super::home::sent_follow_up(s, v)?;
    // A read receipt follows the account it's from (issue #418), unless it was changed by hand.
    let receipt_was = s.compose.as_ref().map(|c| s.read_receipt_from(&c.account));
    let receipt_now = account.as_deref().map(|a| s.read_receipt_from(a));
    let options = s.options_asked(account.as_deref(), v)?;
    let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
    if c.sending {
        return Err(CmdError::Disabled("the message is being sent".into()));
    }
    c.options = options;
    let cap = |x: &str| x.chars().take(1 << 20).collect::<String>();
    for (k, field) in [("to", &mut c.to), ("cc", &mut c.cc), ("bcc", &mut c.bcc), ("subject", &mut c.subject)] {
        if let Some(x) = p::str(v, k) {
            *field = cap(x);
        }
    }
    if let Some(x) = p::str(v, "body") {
        if p::bool(v, "marks").unwrap_or(false) {
            let (text, styles) = quatrelle_mime::rich::from_markup(&cap(x));
            c.body = text;
            c.styles = styles;
        } else {
            c.set_text(cap(x));
        }
    }
    if !c.bcc.is_empty() {
        c.show_cc = true;
    }
    if let Some(i) = p::str(v, "importance") {
        c.importance = match i {
            "high" => 1,
            "low" => -1,
            "normal" => 0,
            other => return Err(CmdError::Params(format!("importance `{other}` isn't high, normal or low"))),
        };
    }
    if let Some(r) = p::bool(v, "readReceipt") {
        c.read_receipt = r;
    }
    if let Some(x) = p::str(v, "voting") {
        c.voting = x
            .split(';')
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .take(32)
            .map(|c| c.chars().take(255).collect::<String>())
            .collect::<Vec<_>>()
            .join(";");
    }
    if let Some(x) = p::str(v, "replyTo") {
        c.reply_to = cap(x);
    }
    if let Some(at) = p::i64(v, "sendAfter") {
        c.send_after = (at > 0).then_some(at);
    }
    if let Some(f) = follow_up {
        c.follow_up = f;
    }
    // Another account: from its own address, unless `from` says otherwise.
    if let Some(a) = &account {
        if *a != c.account
            && p::bool(v, "readReceipt").is_none()
            && receipt_was == Some(c.read_receipt)
            && let Some(r) = receipt_now
        {
            c.read_receipt = r;
        }
        c.account = a.clone();
        c.from.clear();
    }
    let id = c.id;
    if let Some(from) = p::str(v, "from") {
        s.set_compose_from(None, from)?;
    }
    Ok(json!({"compose": id}))
}

/// Largest attachment accepted (most servers refuse messages over 25–35 MB).
pub const ATTACH_MAX: usize = 25 << 20;

/// A file from `path`, or `name` and `data` (bytes), at most 25 MB.
pub(super) fn file_param(v: &Value) -> Result<(String, Vec<u8>), CmdError> {
    let (name, data) = if let Some(path) = p::str(v, "path") {
        let pb = std::path::PathBuf::from(path);
        let data = read_capped(path, ATTACH_MAX as u64).map_err(|e| match e {
            CmdError::Params(m) if m.ends_with("too big") => CmdError::Failed(format!("{path} is larger than 25 MB")),
            other => other,
        })?;
        (pb.file_name().and_then(|n| n.to_str()).unwrap_or("attachment").to_string(), data)
    } else {
        let name = p::req_str(v, "name")?.to_string();
        let data = p::bytes(v, "data", ATTACH_MAX)
            .map_err(|e| match e {
                CmdError::Params(m) if m.ends_with("too big") => CmdError::Failed("attachments are limited to 25 MB".into()),
                other => other,
            })?
            .ok_or_else(|| CmdError::Params("`path`, or `name` and `data`, are required".into()))?;
        (name, data)
    };
    if data.len() > ATTACH_MAX {
        return Err(CmdError::Failed("attachments are limited to 25 MB".into()));
    }
    Ok((name, data))
}

/// What a message being written carries, in bytes.
pub(crate) fn compose_size(c: &crate::Compose) -> usize {
    c.attachments.iter().map(|a| a.data.len()).sum::<usize>() + c.inline.iter().map(|p| p.data.len()).sum::<usize>()
}

pub(super) fn attach(s: &mut Session, v: &Value) -> CmdResult {
    let (name, data) = file_param(v)?;
    let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
    let total: usize = compose_size(c) + data.len();
    if total > ATTACH_MAX {
        return Err(CmdError::Failed("attachments are limited to 25 MB in total".into()));
    }
    let name = sanitize_filename(&name);
    let mime = mime_from_name(&name).to_string();
    c.attachments.push(OutAttachment { name: name.clone(), mime, data, ..Default::default() });
    Ok(json!({"attached": name, "count": c.attachments.len()}))
}

/// Attach an item, as Outlook's Attach Item: a message (its key) as an `.eml`, a contact (its
/// uid) as a `.vcf`, an appointment (its uid) as an `.ics`.
pub(super) fn attach_item(s: &mut Session, v: &Value) -> CmdResult {
    let kind =
        p::str(v, "kind").and_then(crate::ItemKind::from_code).ok_or_else(|| CmdError::Params("`kind` is message, contact or event".into()))?;
    let id = p::req_str(v, "id")?;
    let a = s.item_attachment(kind, id)?;
    let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
    if compose_size(c) + a.data.len() > ATTACH_MAX {
        return Err(CmdError::Failed("attachments are limited to 25 MB in total".into()));
    }
    let name = a.name.clone();
    c.attachments.push(a);
    Ok(json!({"attached": name, "count": c.attachments.len()}))
}

/// Most messages attached at once.
const ATTACH_MESSAGES_MAX: usize = 100;

/// Messages attached whole, each an `.eml` named by its subject, as Forward as attachment attaches
/// one: those `keys` names, else the selected ones (issue #270: dragged from the list onto the
/// message). None is attached unless all are: one still to download is said.
pub(super) fn attach_messages(s: &mut Session, v: &Value) -> CmdResult {
    let keys: Vec<MessageKey> = match v.get("keys") {
        Some(list) => {
            let list = list.as_array().ok_or_else(|| CmdError::Params("`keys` is a list of message keys".into()))?;
            list.iter()
                .map(|k| k.as_str().and_then(MessageKey::from_id).ok_or_else(|| CmdError::Params(format!("not a message key: {k}"))))
                .collect::<Result<_, _>>()?
        }
        None => s.own_messages(),
    };
    if keys.is_empty() {
        return Err(CmdError::Disabled("select the messages to attach".into()));
    }
    if keys.len() > ATTACH_MESSAGES_MAX {
        return Err(CmdError::Failed(format!("at most {ATTACH_MESSAGES_MAX} messages are attached at once")));
    }
    let mut found: Vec<OutAttachment> = Vec::new();
    let mut size = s.compose.as_ref().map(compose_size).ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
    for key in &keys {
        let subject = s.summary(key).map(|m| m.subject.trim().to_string()).unwrap_or_default();
        let shown = if subject.is_empty() { "a message".to_string() } else { format!("“{subject}”") };
        let data = s.kept_or_held(key).ok_or_else(|| CmdError::Failed(format!("{shown} is still downloading: open it, then try again")))?;
        size = size.saturating_add(data.len());
        if size > ATTACH_MAX {
            return Err(CmdError::Failed("attachments are limited to 25 MB in total".into()));
        }
        let name = title_filename(&format!("{}.eml", if subject.is_empty() { "message" } else { subject.as_str() }));
        found.push(OutAttachment::message(name, data));
    }
    let names: Vec<String> = found.iter().map(|a| a.name.clone()).collect();
    let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
    c.attachments.extend(found);
    Ok(json!({"attached": names, "count": c.attachments.len()}))
}

/// Place a picture in the text. With `"insert": false` the mark isn't added to the text (the
/// editor puts it at the cursor itself).
pub(super) fn insert_picture(s: &mut Session, v: &Value) -> CmdResult {
    let (name, data) = file_param(v)?;
    let name = sanitize_filename(&name);
    let mime = mime_from_name(&name).to_string();
    if !mime.starts_with("image/") {
        return Err(CmdError::Params(format!("{name} isn't a picture")));
    }
    let cid = s.new_cid();
    let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
    if compose_size(c) + data.len() > ATTACH_MAX {
        return Err(CmdError::Failed("pictures and attachments are limited to 25 MB in total".into()));
    }
    c.inline.push(quatrelle_mime::InlinePicture { cid: cid.clone(), name, mime, data });
    c.plain = false;
    if !p::bool(v, "insert").unwrap_or(true) {
        return Ok(json!({"cid": cid}));
    }
    let place = |c: &mut crate::session::Compose| {
        let n = c.body.chars().count();
        let mut at = p::u64(v, "at").and_then(|a| usize::try_from(a).ok()).unwrap_or(n).min(n);
        // On a line of its own (a screenshot, from upstream 865a712): a line break before it and
        // after it, where there's text there.
        if p::bool(v, "line").unwrap_or(false) {
            if at > 0 && c.body.chars().nth(at - 1) != Some('\n') {
                insert_text_at(c, at, "\n");
                at += 1;
            }
            if c.body.chars().nth(at).is_some_and(|ch| ch != '\n') {
                insert_text_at(c, at, "\n");
            }
        }
        insert_picture_at(c, at, &cid, picture_width(v));
        at
    };
    // Into a block of text of the original under a reply, where its cursor is (from upstream
    // 4a966444).
    let at = match p::u64(v, "quoteCell").and_then(|n| usize::try_from(n).ok()) {
        Some(n) => c.in_quote_cell(n, place).ok_or_else(|| CmdError::Params(format!("the quote has no block of text {n}")))?,
        None => place(c),
    };
    Ok(json!({"cid": cid, "end": at + 1}))
}

/// Text into the message at character `at`, in the look of what's before it.
fn insert_text_at(c: &mut crate::session::Compose, at: usize, text: &str) {
    let old = c.body.clone();
    let byte = old.char_indices().nth(at).map_or(old.len(), |(b, _)| b);
    c.body.insert_str(byte, text);
    let mut styles = std::mem::take(&mut c.styles);
    let around = styles.style(at.saturating_sub(1)).for_typing();
    styles.edit_at(&old, &c.body, &around, Some(at + text.chars().count()));
    c.styles = styles;
}

/// Narrowest and widest a picture is set to, in CSS pixels.
pub const PICTURE_WIDTHS: std::ops::RangeInclusive<u16> = 16..=4000;

/// The `width` asked for a picture, within [`PICTURE_WIDTHS`]; `None` (its own width) when
/// there's none, or 0.
fn picture_width(v: &Value) -> Option<u16> {
    let w = p::u64(v, "width").filter(|w| *w > 0)?;
    Some(u16::try_from(w).unwrap_or(u16::MAX).clamp(*PICTURE_WIDTHS.start(), *PICTURE_WIDTHS.end()))
}

/// Show and send picture `cid` at another width (Outlook's picture handles and its Size), or
/// at its own again (from upstream 865a712).
pub(super) fn resize_picture(s: &mut Session, v: &Value) -> CmdResult {
    use quatrelle_mime::rich::{PICTURE, Style};
    let cid = p::req_str(v, "cid")?;
    let width = picture_width(v);
    let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
    c.styles.fit(&c.body);
    let at: Vec<usize> =
        c.body.chars().enumerate().filter(|(i, ch)| *ch == PICTURE && c.styles.style(*i).picture.as_deref() == Some(cid)).map(|(i, _)| i).collect();
    if at.is_empty() {
        return Err(CmdError::Params(format!("no picture `{cid}` in the message")));
    }
    let mut styles = std::mem::take(&mut c.styles);
    for i in at {
        styles.restyle(&c.body, i..i + 1, |s| Style { picture_width: width, ..s.clone() });
    }
    c.styles = styles;
    Ok(json!({"cid": cid, "width": width}))
}

/// The account's signature into the message being written, at character `at` (else the end),
/// on a line of its own (after a `-- ` line when the preferences ask for one): Outlook's
/// Insert › Signature.
pub(super) fn insert_signature(s: &mut Session, v: &Value) -> CmdResult {
    use quatrelle_mime::rich::Style;
    let account = s.compose.as_ref().map(|c| c.account.clone()).ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
    let rich = s.signature_rich(&account);
    let pictures = s.signature_pictures(&account);
    if rich.0.trim().is_empty() {
        return Err(CmdError::Params("this account has no signature yet: make one with Signatures…".into()));
    }
    // One written in HTML stands as itself, drawn and sent as written.
    let html = s.html_signature(&account);
    let sig = if html.is_some() { quatrelle_mime::rich::SIGNATURE.to_string() } else { rich.0.trim_end().to_string() };
    let block = s.signature_in_message(&sig);
    let dashes = s.prefs.signature_dashes;
    // For a picture the signature put in before still stands under the same `cid:` with other
    // data: the one put in now takes a `cid:` of its own (#440), salted so two inserts in a row
    // don't collide either.
    let salt = s.random();
    let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
    let old = c.body.clone();
    // The pictures the text showed before: those of the signature taken out go below.
    let shown_before = quatrelle_mime::rich::pictures(&old, &c.styles);
    // The signature put in before, still there as it was, is replaced (as choosing a signature
    // in Outlook replaces the one there); otherwise it goes in at the cursor.
    let there = if c.signature.is_empty() { None } else { old.rfind(&c.signature).map(|b| (b, b + c.signature.len())) };
    let (start, stop, text) = match there {
        Some((b, e)) => (b, e, block.clone()),
        None => {
            let n = old.chars().count();
            let at = p::u64(v, "at").and_then(|a| usize::try_from(a).ok()).unwrap_or(n).min(n);
            let b = old.char_indices().nth(at).map_or(old.len(), |(b, _)| b);
            let before = if at > 0 && old.chars().nth(at - 1) != Some('\n') { "\n" } else { "" };
            (b, b, format!("{before}{block}\n"))
        }
    };
    c.signature = block;
    c.body.replace_range(start..stop, &text);
    let at = old.get(..start).unwrap_or("").chars().count();
    let end = at + text.chars().count();
    let mut styles = std::mem::take(&mut c.styles);
    styles.edit_at(&old, &c.body, &Style::default(), Some(end));
    c.styles = styles;
    // This message's tag for its signature pictures' `cid:`s: the one it has, or a fresh one.
    let had: Option<String> = (!c.signature_tag.is_empty()).then(|| c.signature_tag.clone());
    let mut tag = had.clone().unwrap_or_else(|| format!("{salt:012x}"));
    // Another picture where the one taken out had one under the tag's `cid:`: a tag of its own,
    // as the window draws a picture once, by its `cid:` (#440: switched to a signature with
    // another logo, the first's stayed). The same one put in again keeps its tag.
    let collide = had.is_some()
        && pictures.iter().any(|p| {
            let cid = quatrelle_mime::rich::message_signature_cid(&p.cid, &tag);
            c.inline.iter().any(|q| q.cid == cid && q.data != p.data)
        });
    if collide {
        tag = format!("{:012x}", salt ^ 0xFFFF_FFFF_FFFF);
    }
    let mut html = html;
    let mut rich = rich;
    let mut pictures = pictures;
    let mut renamed: Vec<(String, String)> = Vec::new();
    for p in pictures.iter_mut() {
        let eff = quatrelle_mime::rich::message_signature_cid(&p.cid, &tag);
        if eff != p.cid {
            if let Some(h) = html.as_mut() {
                *h = h.replace(&format!("cid:{}", p.cid), &format!("cid:{eff}"));
            }
            renamed.push((std::mem::replace(&mut p.cid, eff.clone()), eff));
        }
    }
    // One made in the editor names its pictures in its styles: renamed there too, or its text
    // would show a picture the message doesn't carry.
    for st in rich.1.palette.iter_mut() {
        if let Some(cid) = st.picture.as_mut()
            && let Some((_, eff)) = renamed.iter().find(|(was, _)| was == cid)
        {
            *cid = eff.clone();
        }
    }
    let old_html = std::mem::take(&mut c.signature_html);
    c.signature_tag = tag;
    match html {
        Some(html) => c.signature_html = html,
        None => crate::session::style_signature(c, &rich, dashes),
    }
    crate::session::add_pictures(c, pictures);
    // The pictures of the signature taken out go, named by its HTML or by its styles (those
    // the text, styled anew, still shows stay).
    let shown = quatrelle_mime::rich::pictures(&c.body, &c.styles);
    c.inline.retain(|p| {
        let cid = format!("cid:{}\"", p.cid);
        let was_there = old_html.contains(&cid) || shown_before.contains(&p.cid);
        !was_there || c.signature_html.contains(&cid) || shown.contains(&p.cid)
    });
    Ok(json!({"inserted": at, "end": end}))
}

/// Look a name up in the organisation's directory (Exchange's Global Address List): who it has,
/// once it has answered (`searching` until then).
fn search_directory(s: &mut Session, v: &Value) -> CmdResult {
    let query = p::req_str(v, "query")?.trim().to_string();
    if query.is_empty() {
        return Err(CmdError::Params("`query` is empty".into()));
    }
    let account = s.directory_account(p::str(v, "account")).ok_or_else(|| CmdError::Disabled("the directory is an Exchange account's".into()))?;
    s.search_directory(&account, &query, false);
    Ok(match s.directory_found(&account, &query) {
        Some(f) if !s.directory_searching(&account, &query) => {
            let people: Vec<Value> = f.people.iter().map(|p| json!({"name": p.name, "email": p.address, "kind": p.kind.code()})).collect();
            json!({"account": account, "people": people, "more": f.more, "error": f.error})
        }
        _ => json!({"account": account, "searching": true}),
    })
}

/// Outlook's Check Names ([`Session::check_names`]).
pub(super) fn check_names(s: &mut Session, _: &Value) -> CmdResult {
    s.check_names()
}

/// The person meant by a name several people fit ([`Session::choose_name`]).
fn choose_name(s: &mut Session, v: &Value) -> CmdResult {
    let token = p::req_str(v, "token")?.to_string();
    let person = super::people::chosen(v)?;
    s.choose_name(&token, person)
}

/// Put picture `cid` into the text at character `at`, `width` CSS pixels wide (`None`: its own).
pub fn insert_picture_at(c: &mut crate::session::Compose, at: usize, cid: &str, width: Option<u16>) {
    use quatrelle_mime::rich::{PICTURE, Style};
    let old = c.body.clone();
    let byte = old.char_indices().nth(at).map_or(old.len(), |(b, _)| b);
    c.body.insert(byte, PICTURE);
    let mut styles = std::mem::take(&mut c.styles);
    styles.edit_at(&old, &c.body, &Style::default(), Some(at + 1));
    styles.restyle(&c.body, at..at + 1, |s| Style { picture: Some(cid.to_string()), picture_width: width, ..s.clone() });
    c.styles = styles;
}

/// A file of the message being written saved at `path`: to be opened by another app (`open`), as
/// one of a message read is ([`save_loose_attachment`]), never one that could run a program.
pub(super) fn save_compose_attachment(s: &mut Session, v: &Value) -> CmdResult {
    let index = p::u64(v, "index").and_then(|i| usize::try_from(i).ok()).ok_or_else(|| CmdError::Params("`index` is required".into()))?;
    let path = p::req_str(v, "path")?;
    let open = p::bool(v, "open").unwrap_or(false);
    if open {
        refuse_runnable(path)?;
    }
    let c = s.compose.as_ref().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
    let a = c.attachments.get(index).ok_or_else(|| CmdError::Params(format!("no attachment {index}")))?;
    write_file(std::path::Path::new(path), &a.data, open).map_err(|e| CmdError::Failed(format!("{path}: {e}")))?;
    Ok(json!({ "saved": path, "bytes": a.data.len() }))
}

pub(super) fn remove_attachment(s: &mut Session, v: &Value) -> CmdResult {
    let i = p::u64(v, "index").ok_or_else(|| CmdError::Params("`index` is required".into()))?;
    let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
    let i = usize::try_from(i).map_err(|_| CmdError::Params("bad index".into()))?;
    if i >= c.attachments.len() {
        return Err(CmdError::Params(format!("no attachment {i}")));
    }
    let a = c.attachments.remove(i);
    Ok(json!({"removed": a.name}))
}

/// Close the message being written: kept in Drafts (unless `save` is false or nothing was
/// written), as closing a message window in Outlook offers.
pub(super) fn close_compose(s: &mut Session, v: &Value) -> CmdResult {
    let c = s.compose.clone().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
    let written = s.compose_written();
    let saved = if p::bool(v, "save").unwrap_or(true) && written && !c.sending {
        s.save_draft()?;
        true
    } else {
        false
    };
    s.let_go_compose();
    s.mail_tips.remove(&c.id);
    // Its links go, but those a copy kept in Drafts carries; one being sent keeps them.
    if !saved && !c.sending {
        s.cloud_let_go(&c, true);
    }
    if saved {
        s.notice("Saved in Drafts", false);
    }
    Ok(json!({"closed": c.id, "saved": saved}))
}

/// Discard the message being written, as Outlook's Discard: the copies kept in Drafts go too.
/// One being sent keeps them until it's gone: refused, it opens again as it was.
pub(super) fn discard(s: &mut Session, _: &Value) -> CmdResult {
    let c = s.let_go_compose();
    if let Some(c) = &c {
        s.mail_tips.remove(&c.id);
        if !c.sending {
            s.remove_saved_copies(c);
            s.cloud_let_go(c, false);
        }
    }
    Ok(json!({"discarded": c.map(|c| c.id)}))
}
