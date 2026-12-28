// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: the View tab and the options.

use super::*;

mod calendar;
mod defaults;
mod list;
mod notifying;
pub(super) use notifying::told;
mod people;
mod views;
mod week;

pub(super) fn commands() -> Vec<CommandSpec> {
    let mut all = calendar::commands();
    all.extend(defaults::commands());
    all.extend(list::commands());
    all.extend(notifying::commands());
    all.extend(views::commands());
    all.extend(people::commands());
    all.extend(week::commands());
    all.extend(vec![
        // View
        CommandSpec::new("view.readingPane", "Reading pane", "View › Layout", reading_pane).params(r#"{"value": "right"|"bottom"|"off"}"#),
        CommandSpec::new("view.zoom", "Zoom", "View › Zoom", |s, v| {
            let percent = p::u64(v, "percent").ok_or_else(|| CmdError::Params("`percent` is required (50 to 400)".into()))?;
            let (low, high) = (u64::from(*crate::READING_ZOOM.start()), u64::from(*crate::READING_ZOOM.end()));
            let percent = u16::try_from(percent.clamp(low, high)).unwrap_or(100);
            // A message's own window keeps its own.
            if v.get("key").is_some() {
                let k = parse_key(v).ok_or_else(|| CmdError::Params("`key` isn't a message".into()))?;
                return Ok(json!({"percent": s.set_window_zoom(&k, percent)?}));
            }
            s.prefs.reading_zoom = percent;
            Ok(json!({"percent": s.prefs.reading_zoom}))
        })
        .params(r#"{"percent": number (the message read, 50 to 400; 100 as written), "key"?: string (the message of a window of its own: that window's zoom alone)}"#),
        CommandSpec::new("options.composeSize", "Font size for new messages", "File › Options › Mail", |s, v| {
            s.prefs.compose_size = match v.get("size") {
                Some(serde_json::Value::Null) | None => None,
                Some(z) => {
                    let z = z.as_u64().and_then(|z| u8::try_from(z).ok());
                    let ok = quatrelle_mime::rich::font_size(z).ok_or_else(|| CmdError::Params(format!("`size` is one of {:?} or null", quatrelle_mime::rich::SIZES)))?;
                    (ok != quatrelle_mime::rich::DEFAULT_SIZE).then_some(ok)
                }
            };
            Ok(json!({ "size": s.prefs.compose_size }))
        })
        .params(r#"{"size"?: number (points: 8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28 or 36; new messages are written in it, replies and forwards too unless options.writingLook gives them their own) | null (Quatrelle's own, 11)}"#),
        // Upstream issue #305: HTML with nothing formatted too, so what the mail server adds on
        // the way out (an Exchange signature written in HTML) is added as HTML.
        CommandSpec::new("options.composeHtml", "Always send messages as HTML", "File › Options › Mail", |s, v| {
            s.prefs.compose_html = p::bool(v, "on").unwrap_or(!s.prefs.compose_html);
            Ok(json!({"on": s.prefs.compose_html}))
        })
        .params(r#"{"on"?: bool (new messages, replies and forwards go as HTML even with nothing formatted; off: as plain text until something is)}"#),
        // Upstream issue #406: the attachment reminder, as Outlook's, on at first.
        CommandSpec::new("options.attachmentReminder", "Remind me of attachments I mention", "File › Options › Mail", |s, v| {
            s.prefs.attachment_reminder = p::bool(v, "on").unwrap_or(!s.prefs.attachment_reminder);
            Ok(json!({"on": s.prefs.attachment_reminder}))
        })
        .params(r#"{"on"?: bool (a message that says something is attached but has nothing attached is held before it's sent)}"#),
        // Issue #327: a message being written saved in Drafts every so often while it changes.
        CommandSpec::new("options.saveDrafts", "Save drafts as you write", "File › Options › Mail", |s, v| {
            if let Some(n) = v.get("minutes") {
                let n = n.as_u64().filter(|n| *n <= u64::from(crate::SAVE_DRAFTS_MAX));
                let n = n.ok_or_else(|| CmdError::Params(format!("`minutes`: 0 to {}", crate::SAVE_DRAFTS_MAX)))?;
                s.prefs.save_drafts_minutes = u32::try_from(n).unwrap_or(0);
            }
            Ok(json!({"minutes": s.prefs.save_drafts_minutes}))
        })
        .params(r#"{"minutes"?: 0-99 (a message being written is saved this often while it changes; 0: never)}"#),
        CommandSpec::new("options.undoSend", "Let me undo a send", "File › Options › Mail", |s, v| {
            if let Some(n) = v.get("seconds") {
                let n = n.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| crate::UNDO_SEND.contains(n));
                s.prefs.undo_send = n.ok_or_else(|| CmdError::Params(format!("`seconds` is one of {:?}", crate::UNDO_SEND)))?;
            }
            Ok(json!({"seconds": s.prefs.undo_send}))
        })
        .params(r#"{"seconds"?: 0 | 5 | 10 (a message sent from the window waits this long before it goes, for its Send to be undone; 0: it goes at once)}"#),
        CommandSpec::new("options.updateAutomatically", "Update Quatrelle automatically", "File › Options › General", |s, v| {
            s.prefs.update_automatically = p::bool(v, "on").unwrap_or(!s.prefs.update_automatically);
            Ok(json!({"on": s.prefs.update_automatically}))
        })
        .params(r#"{"on"?: bool (a build that updates itself looks for a newer version and downloads it by itself; off: only when File › About's Download asks)}"#)
        // Turned off, security fixes no longer come by themselves.
        .asks_when(|s, v| !p::bool(v, "on").unwrap_or(!s.prefs.update_automatically)),
        CommandSpec::new("view.textSize", "Text size", "File › Options › General", |s, v| {
            s.prefs.text_size = match v.get("percent") {
                Some(serde_json::Value::Null) | None => crate::NORMAL_TEXT,
                Some(z) => z.as_u64().and_then(|z| u16::try_from(z).ok()).filter(|z| crate::TEXT_SIZE_RANGE.contains(z)).ok_or_else(|| {
                    CmdError::Params(format!("`percent` is from {} to {}, or null", crate::TEXT_SIZE_RANGE.start(), crate::TEXT_SIZE_RANGE.end()))
                })?,
            };
            Ok(json!({ "percent": s.prefs.text_size }))
        })
        .params(r#"{"percent"?: number (80 to 200: the whole window's text and controls, larger or smaller) | null (its own size, 100)}"#),
        CommandSpec::new("view.textBigger", "Larger text", "View", |s, _| {
            s.prefs.text_size = crate::text_size_step(s.prefs.text_size, true);
            Ok(json!({ "percent": s.prefs.text_size }))
        })
        .key("Mod+Plus / Mod+Shift+Plus / Mod+Equals"),
        CommandSpec::new("view.textSmaller", "Smaller text", "View", |s, _| {
            s.prefs.text_size = crate::text_size_step(s.prefs.text_size, false);
            Ok(json!({ "percent": s.prefs.text_size }))
        })
        .key("Mod+Minus"),
        CommandSpec::new("view.textNormal", "Text at its own size", "View", |s, _| {
            s.prefs.text_size = crate::NORMAL_TEXT;
            Ok(json!({ "percent": s.prefs.text_size }))
        })
        .key("Mod+0"),
        CommandSpec::new("view.conversations", "Show as conversations", "View › Messages", |s, v| {
            s.leave_elsewhere();
            s.prefs.conversations = p::bool(v, "on").unwrap_or(!s.prefs.conversations);
            s.refresh_list();
            s.rethread_reading();
            Ok(json!({"on": s.prefs.conversations}))
        })
        .params(r#"{"on"?: bool}"#),
        CommandSpec::new("view.expandConversation", "Always show a conversation's messages", "View › Messages", |s, v| {
            s.prefs.expand_conversation = p::bool(v, "on").unwrap_or(!s.prefs.expand_conversation);
            Ok(json!({"on": s.prefs.expand_conversation}))
        })
        .params(r#"{"on"?: bool (the reading pane lists them above the message read, unfolded; default: the other way)}"#),
        CommandSpec::new("view.conversationFolders", "Include mail from other folders", "View › Messages", |s, v| {
            let on = p::bool(v, "on").unwrap_or(!s.prefs.conversation_folders);
            if on != s.prefs.conversation_folders {
                s.leave_elsewhere();
                s.prefs.conversation_folders = on;
                s.rethread_reading();
            }
            Ok(json!({"on": on}))
        })
        .params(r#"{"on"?: bool (a conversation read also shows its messages in the account's other folders, Sent Items first; default: the other way)}"#),
        CommandSpec::new("view.preview", "Message preview", "View › Messages", |s, v| {
            s.prefs.show_preview = p::bool(v, "on").unwrap_or(!s.prefs.show_preview);
            Ok(json!({"on": s.prefs.show_preview}))
        })
        .params(r#"{"on"?: bool}"#),
        CommandSpec::new("view.compact", "Compact list", "View › Layout", |s, v| {
            s.prefs.compact = p::bool(v, "on").unwrap_or(!s.prefs.compact);
            Ok(json!({"on": s.prefs.compact}))
        })
        .params(r#"{"on"?: bool}"#),
        CommandSpec::new("view.todoBar", "To-Do bar", "View › Layout", |s, v| {
            let answer = |bar: crate::session::TodoBar, on: bool| json!({"on": on, "calendar": bar.calendar, "people": bar.people, "tasks": bar.tasks});
            if let Some(on) = p::bool(v, "on") {
                if on {
                    // The old switch on: the parts as they were remembered, else the calendar.
                    let bar = s.prefs.todo_bar_parts.unwrap_or_default();
                    s.prefs.set_todo_bar(bar);
                    return Ok(answer(bar, bar.any()));
                }
                // Off: the bar hides; the parts stay remembered, so switching on restores them.
                let bar = s.prefs.todo_bar();
                s.prefs.todo_bar = false;
                if s.prefs.todo_bar_parts.is_none() {
                    s.prefs.todo_bar_parts = Some(bar);
                }
                return Ok(answer(bar, false));
            }
            let mut bar = s.prefs.todo_bar();
            if p::bool(v, "calendar").is_some() || p::bool(v, "people").is_some() || p::bool(v, "tasks").is_some() {
                if let Some(on) = p::bool(v, "calendar") {
                    bar.calendar = on;
                }
                if let Some(on) = p::bool(v, "people") {
                    bar.people = on;
                }
                if let Some(on) = p::bool(v, "tasks") {
                    bar.tasks = on;
                }
                s.prefs.set_todo_bar(bar);
            } else if bar.any() {
                // The switch, off: the parts stay remembered.
                s.prefs.todo_bar = false;
                if s.prefs.todo_bar_parts.is_none() {
                    s.prefs.todo_bar_parts = Some(bar);
                }
                return Ok(answer(bar, false));
            } else {
                bar = crate::session::TodoBar::default();
                s.prefs.set_todo_bar(bar);
            }
            Ok(answer(bar, bar.any()))
        })
        .params(r#"{"on"?: bool (the old switch: on, the parts as they were remembered, else the calendar; off, none shown — the parts stay remembered), "calendar"?: bool, "people"?: bool, "tasks"?: bool (the parts shown, each remembered); none: switch the bar on (the calendar) or off}"#),
        CommandSpec::new("view.todoBarShares", "To-Do bar parts' heights", "View › Layout", |s, v| {
            // Each part keeps some room, and the last one (the tasks) some too.
            let share = |key: &str| {
                p::u64(v, key)
                    .and_then(|n| u8::try_from(n).ok())
                    .filter(|n| (5..=90).contains(n))
                    .ok_or_else(|| CmdError::Params(format!("`{key}` is a share of the bar's height, 5 to 90 percent")))
            };
            let (calendar, people) = (share("calendar")?, share("people")?);
            if u16::from(calendar) + u16::from(people) > 95 {
                return Err(CmdError::Params("the two shares leave the last part no room".into()));
            }
            s.prefs.todo_bar_shares = Some([calendar, people]);
            Ok(json!({"calendar": calendar, "people": people}))
        })
        .params(r#"{"calendar": number, "people": number (each part's share of the bar's height, 5 to 90 percent; the tasks take the rest, at least 5)}"#),
        CommandSpec::new("view.listLayout", "Message list layout", "View › Layout", |s, v| {
            let value = p::req_str(v, "value")?;
            s.prefs.list_layout =
                crate::session::ListLayout::from_code(value).ok_or_else(|| CmdError::Params(format!("`{value}` isn't auto, cards or table")))?;
            Ok(json!({"value": s.prefs.list_layout.code(), "table": s.list_as_table()}))
        })
        .params(r#"{"value": "auto" (a table when the reading pane is at the bottom or off)|"cards"|"table"}"#),
        CommandSpec::new("view.arrange", "Arrange by", "View › Arrangement", |s, v| {
            let by = p::req_str(v, "by")?;
            let codes = || crate::session::Arrange::EVERY.map(|a| a.code()).join(", ");
            let arrange = crate::session::Arrange::from_code(by).ok_or_else(|| CmdError::Params(format!("`{by}` isn't one of {}", codes())))?;
            // Another arrangement has other headings: it starts with all of them expanded.
            if arrange != s.arrange() {
                s.folded = Default::default();
            }
            // A new arrangement starts in its natural order.
            let reverse = p::bool(v, "reverse").unwrap_or(false);
            s.change_list_look(|l| (l.arrange, l.reverse) = (arrange, reverse));
            s.refresh_list();
            Ok(json!({"by": s.arrange().code(), "reverse": s.reverse_sort()}))
        })
        .params(
            r#"{"by": "date"|"from"|"to"|"categories"|"flag"|"size"|"subject"|"type"|"attachments"|"account"|"importance"|"sent"|"folder"|"cc"|"sensitivity"|"due"|"expires", "reverse"?: bool}"#,
        ),
        CommandSpec::new("list.collapse", "Expand or collapse the list's headings", "View › Arrangement", |s, v| {
            let heading = match v.get("heading") {
                None | Some(Value::Null) => None,
                Some(_) => {
                    let h = p::req_str(v, "heading")?;
                    if h.trim().is_empty() || h.chars().count() > crate::session::HEADING_CHARS {
                        return Err(CmdError::Params("`heading` is the text of one of the list's headings".into()));
                    }
                    Some(h.to_string())
                }
            };
            let collapsed = s.collapse_headings(heading.as_deref(), p::bool(v, "collapsed"));
            Ok(json!({"heading": heading, "collapsed": collapsed}))
        })
        .params(r#"{"heading"?: string (one heading, as the list names it before translation: Today, a sender's name…; none: every heading), "collapsed"?: bool (default: that heading the other way; every heading collapsed)}"#),
        CommandSpec::new("view.column", "Show or hide a column of the list's table", "View › Arrangement", |s, v| {
            let name = p::req_str(v, "name")?;
            // The checkboxes are off until chosen (#358), the others shown until left out.
            if name == "checkboxes" {
                s.prefs.checkbox_column = p::bool(v, "on").unwrap_or(!s.prefs.checkbox_column);
                return Ok(json!({"name": name, "on": s.prefs.checkbox_column}));
            }
            let names = || crate::session::LIST_COLUMNS.into_iter().chain(crate::session::ADDED_COLUMNS);
            let Some(name) = names().find(|c| *c == name) else {
                return Err(CmdError::Params(format!("`{name}` isn't one of checkboxes, {}", names().collect::<Vec<_>>().join(", "))));
            };
            let on = p::bool(v, "on").unwrap_or(!s.list_look().shows(name));
            s.change_list_look(|l| l.show(name, on));
            Ok(json!({"name": name, "on": on}))
        })
        .params(r#"{"name": "checkboxes"|"importance"|"icon"|"attachments"|"from"|"received"|"size"|"categories"|"flag"|"to"|"cc"|"sent"|"folder"|"account"|"sensitivity"|"due"|"expires", "on"?: bool (shown; default: the other way)}"#)
        // Who sent the mail, taken out of the list.
        .asks_when(|s, v| p::str(v, "name") == Some("from") && !p::bool(v, "on").unwrap_or(!s.list_look().shows("from"))),
        CommandSpec::new("view.reverseSort", "Reverse sort", "View › Arrangement", |s, v| {
            let on = p::bool(v, "on").unwrap_or(!s.reverse_sort());
            s.change_list_look(|l| l.reverse = on);
            s.refresh_list();
            Ok(json!({"on": on}))
        })
        .params(r#"{"on"?: bool}"#),
        CommandSpec::new("view.folderPane", "Minimize the folder pane", "View › Layout", |s, v| {
            s.prefs.folder_pane_minimized = p::bool(v, "minimized").unwrap_or(!s.prefs.folder_pane_minimized);
            Ok(json!({"minimized": s.prefs.folder_pane_minimized}))
        })
        .params(r#"{"minimized"?: bool}"#),
        CommandSpec::new("view.collapse", "Collapse or expand in the folder pane", "Folder pane", |s, v| {
            let key = p::req_str(v, "key")?.trim();
            if key.is_empty() || key.len() > 600 {
                return Err(CmdError::Params("`key` names what to collapse: favorites, account:<id> or folder:<account>/<path>".into()));
            }
            let collapse = p::bool(v, "collapsed").unwrap_or(!s.prefs.collapsed.contains(key));
            if collapse {
                // A bounded list: the oldest go first when there are very many.
                while s.prefs.collapsed.len() >= 2_000 {
                    let Some(first) = s.prefs.collapsed.iter().next().cloned() else { break };
                    s.prefs.collapsed.remove(&first);
                }
                s.prefs.collapsed.insert(key.to_string());
            } else {
                s.prefs.collapsed.remove(key);
            }
            Ok(json!({"key": key, "collapsed": collapse}))
        })
        .params(r#"{"key": string (favorites, account:<id> or folder:<account>/<path>), "collapsed"?: bool (default: the other way)}"#),
        CommandSpec::new("view.focused", "Focused Inbox", "View › Messages", |s, v| {
            s.prefs.focused_inbox = p::bool(v, "on").unwrap_or(!s.prefs.focused_inbox);
            s.focus_other = false;
            s.refresh_list();
            Ok(json!({"on": s.prefs.focused_inbox}))
        })
        .params(r#"{"on"?: bool}"#),
        CommandSpec::new("list.focusTab", "Focused / Other", "Message list", |s, v| {
            s.focus_other = match p::req_str(v, "value")? {
                x if x.eq_ignore_ascii_case("other") => true,
                x if x.eq_ignore_ascii_case("focused") => false,
                x => return Err(CmdError::Params(format!("unknown tab `{x}`"))),
            };
            s.selection.clear();
            s.reading = None;
            s.refresh_list();
            Ok(json!({"messages": s.list.len()}))
        })
        .params(r#"{"value": "focused"|"other"}"#),
        CommandSpec::new("view.confirmDelete", "Ask before deleting for good", "File › Options › Mail", |s, v| {
            s.prefs.confirm_permanent_delete = p::bool(v, "on").unwrap_or(!s.prefs.confirm_permanent_delete);
            Ok(json!({"on": s.prefs.confirm_permanent_delete}))
        })
        .params(r#"{"on"?: bool}"#)
        // Off, mail is deleted for good without a word.
        .asks_when(|s, v| !p::bool(v, "on").unwrap_or(!s.prefs.confirm_permanent_delete)),
        CommandSpec::new("view.notifications", "Desktop notifications", "File › Options › Notifications", |s, v| {
            s.prefs.notify = p::bool(v, "on").unwrap_or(!s.prefs.notify);
            Ok(json!({"on": s.prefs.notify}))
        })
        .params(r#"{"on"?: bool}"#),
        CommandSpec::new("view.notifySound", "New mail notification sound", "File › Options › Notifications", |s, v| {
            s.prefs.notify_sound = p::bool(v, "on").unwrap_or(!s.prefs.notify_sound);
            Ok(json!({"on": s.prefs.notify_sound}))
        })
        .params(r#"{"on"?: bool} (a new mail notification sounds the system's new mail sound)"#),
        CommandSpec::new("view.envelope", "Envelope in the notification area", "File › Options › Notifications", |s, v| {
            s.prefs.envelope = p::bool(v, "on").unwrap_or(!s.prefs.envelope);
            Ok(json!({"on": s.prefs.envelope}))
        })
        .params(r#"{"on"?: bool} (an envelope in the notification area while new mail is unread)"#),
        CommandSpec::new("view.keepRunning", "Keep running in the notification area", "File › Options › Mail", |s, v| {
            s.prefs.keep_running = p::bool(v, "on").unwrap_or(!s.prefs.keep_running);
            Ok(json!({"on": s.prefs.keep_running}))
        })
        .params(r#"{"on"?: bool} (closing the window leaves Quatrelle running, its icon in the notification area bringing it back)"#),
        CommandSpec::new("view.remindersOnTop", "Show reminders on top of other windows", "File › Options › Notifications", |s, v| {
            s.prefs.reminders_on_top = p::bool(v, "on").unwrap_or(!s.prefs.reminders_on_top);
            Ok(json!({"on": s.prefs.reminders_on_top}))
        })
        .params(r#"{"on"?: bool} (the Reminders window in a window of its own, over every other)"#),
        CommandSpec::new("view.systemTitleBar", "Use the system title bar", "File › Options › General", |s, v| {
            s.prefs.system_title_bar = p::bool(v, "on").unwrap_or(!s.prefs.system_title_bar);
            Ok(json!({"on": s.prefs.system_title_bar, "atNextStart": true}))
        })
        .params(r#"{"on"?: bool} (Windows, Linux and the BSDs; when Quatrelle starts again)"#),
        CommandSpec::new("calendar.webexRoom", "Webex rooms", "File › Options › Calendar", |s, v| {
            let url = p::req_str(v, "url")?;
            let text = |k: &str| match v.get(k) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(x)) => Ok(Some(x.as_str())),
                Some(_) => Err(CmdError::Params(format!("`{k}` is a string"))),
            };
            let remove = match v.get("remove") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(b)) => *b,
                Some(_) => return Err(CmdError::Params("`remove` is true or false".into())),
            };
            s.prefs.set_webex_room(url, text("was")?, text("name")?, room_lines(v)?, remove)?;
            Ok(json!({"rooms": s.prefs.webex_rooms}))
        })
        .params(r#"{"url": "https://<site>.webex.com/meet/<name>", "was"?: string (the link it had: that room's link changes, in its place), "name"?: string (required for a new room; at most 80 characters), "details"?: string ("\n" between its lines) | [string] (at most 20 lines of 200 characters, copied into the notes after the link), "remove"?: bool (takes the room with that link out)} → {"rooms": [{"name", "url", "details"}]} (adds a room at the end, changes the one with that link, or removes it; the rooms the appointment window's Webex Meeting button offers)"#)
        // The link every invitation sent with that room carries.
        .asks(),
        CommandSpec::new("calendar.teamsMeetingForGuests", "Make every meeting with guests a Teams meeting", "File › Options › Calendar", |s, v| {
            s.prefs.teams_meeting_for_guests = p::bool(v, "on").unwrap_or(!s.prefs.teams_meeting_for_guests);
            Ok(json!({"on": s.prefs.teams_meeting_for_guests}))
        })
        .params(r#"{"on"?: bool} → {"on": bool} (an appointment you organize gets a Teams meeting with its first guest, in its window; without `on`, it switches)"#),
        CommandSpec::new("assistant.settings", "Assistant", "File › Options › Assistant", |s, v| {
            s.set_assistant(p::str(v, "url").unwrap_or_default(), p::str(v, "model").unwrap_or_default(), p::str(v, "key"))
        })
        .params(r#"{"url": string (an OpenAI-compatible server, …/v1; "" for none), "model"?: string, "key"?: string (kept in the keychain; "" forgets it)}"#)
        // Every message the assistant summarises, translates or checks goes to that server.
        .asks(),
        CommandSpec::new("assistant.models", "List the models", "File › Options › Assistant", |s, _| s.list_llm_models())
            .when(|s| if s.prefs.llm_url.trim().is_empty() { Some("set the language model's server first") } else { None }),
        CommandSpec::new("assistant.summarize", "Summarize", "Reading pane", |s, _| s.summarize())
            .when(|s| if s.prefs.llm_url.trim().is_empty() { Some("set a language model in File › Options › Assistant first") } else { None }),
        CommandSpec::new("assistant.suggestReply", "Suggest a reply", "Reading pane", |s, _| s.suggest_reply())
            .when(|s| if s.prefs.llm_url.trim().is_empty() { Some("set a language model in File › Options › Assistant first") } else { None }),
        CommandSpec::new("assistant.suggestFiling", "Suggest where it goes", "Reading pane", |s, _| s.suggest_filing())
            .when(|s| if s.prefs.llm_url.trim().is_empty() { Some("set a language model in File › Options › Assistant first") } else { None }),
        CommandSpec::new("assistant.translate", "Translate", "Reading pane", |s, v| s.translate(p::str(v, "text").map(str::to_string)))
            .when(|s| {
                if s.prefs.llm_url.trim().is_empty() {
                    Some("set a language model in File › Options › Assistant first")
                } else if s.assistant.as_ref().is_some_and(|a| a.answer.is_none()) {
                    Some("an answer is still being waited for")
                } else if s.reading.is_none() {
                    Some("open a message first")
                } else {
                    None
                }
            })
            .params(r#"{"text"?: string (a selection of the message's text, translated alone; absent: the whole message)}"#),
        CommandSpec::new("assistant.replyWithSuggestion", "Reply with this text", "Reading pane", |s, _| s.reply_with_suggestion()),
        CommandSpec::new("assistant.close", "Close", "Reading pane", |s, _| s.close_assistant()),
        CommandSpec::new("assistant.rewrite", "Rewrite", "Message › Review", |s, v| {
            let from = p::u64(v, "from").and_then(|n| usize::try_from(n).ok());
            let to = p::u64(v, "to").and_then(|n| usize::try_from(n).ok());
            s.rewrite(p::str(v, "how").unwrap_or("fix"), from.zip(to))
        })
        .params(
            r#"{"how": "fix"|"shorter"|"formal"|"friendly"|"english", "from"?: number (characters, from 0), "to"?: number (characters, exclusive; from >= to: the whole written text)} (a selection to rewrite; without one, the text written up to the signature or the message quoted; a part too long for one rewrite is refused)"#,
        ),
        CommandSpec::new("assistant.endRewrite", "Use the rewritten text", "Message › Review", |s, v| s.end_rewrite(p::bool(v, "use").unwrap_or(false)))
            .params(r#"{"use": bool} (true: in place of the part it was asked about, returning its new range as "replaced" and "end"; false: let it go)"#),
        CommandSpec::new("assistant.scamCheck", "Spot scams in external mail", "File › Options › Assistant", |s, v| {
            let accounts = match v.get("accounts") {
                None | Some(Value::Null) => None,
                Some(Value::Array(list)) => Some(
                    list.iter().map(|a| a.as_str().map(str::to_string).ok_or_else(|| CmdError::Params("`accounts` is a list of account ids".into()))).collect::<Result<Vec<_>, _>>()?,
                ),
                Some(_) => return Err(CmdError::Params("`accounts` is a list of account ids".into())),
            };
            s.set_scam_check(p::bool(v, "enabled"), accounts, p::i64(v, "dailyCap"))
        })
        .params(r#"{"enabled"?: bool (needs a server and a model set), "accounts"?: [string] (the accounts it applies to, any with a server; turned on with none chosen: the Exchange ones, else all of them), "dailyCap"?: number (1 to 2000 messages a day, 200 by default)} → {"enabled", "accounts", "dailyCap"}"#)
        // On, mail goes to the assistant's server by itself; off or elsewhere, scams aren't spotted.
        .asks(),
        CommandSpec::new("assistant.testScam", "Try the scam check on examples", "File › Options › Assistant", |s, _| s.start_scam_test())
            .params(r#"{} → {"running", "done", "total", "scams", "spotted", "normals", "leftAlone", "unanswered", "misses": [string], "secondsPerMessage"} (twenty messages written for Quatrelle go to the model one at a time; nothing of yours is sent)"#),
        CommandSpec::new("scam.notScam", "Not a scam", "Reading pane", |s, v| {
            let k = parse_key(v).or_else(|| s.reading.as_ref().map(|r| r.key.clone())).ok_or_else(|| CmdError::Params("`key` is required".into()))?;
            s.not_a_scam(&k)
        })
        .params(r#"{"key"?: string (the message on screen when not given)} → {"trusted", "address"} (its verdict goes; the sender is never sent to the model again)"#)
        // A scam warning taken back, and its sender trusted from then on.
        .asks(),
        CommandSpec::new("scam.untrust", "Take back a trusted sender", "File › Options › Assistant", |s, v| s.scam_untrust(p::req_str(v, "address")?))
            .params(r#"{"address": string} → {"removed"}"#),
        CommandSpec::new("scam.verdict", "What the scam check found", "Reading pane", |s, v| {
            let k = parse_key(v).or_else(|| s.reading.as_ref().map(|r| r.key.clone())).ok_or_else(|| CmdError::Params("`key` is required".into()))?;
            Ok(match s.scam_verdict(&k) {
                Some((score, reasons)) => json!({"score": score, "reasons": reasons}),
                None => Value::Null,
            })
        })
        .params(r#"{"key"?: string (the message on screen when not given)} → {"score": 0-100, "reasons": [string]} or null"#),
        CommandSpec::new("view.newMailWindow", "New messages in their own window", "File › Options › Mail", |s, v| {
            s.prefs.new_mail_window = p::bool(v, "on").unwrap_or(!s.prefs.new_mail_window);
            Ok(json!({"on": s.prefs.new_mail_window}))
        })
        .params(r#"{"on"?: bool}"#),
        CommandSpec::new("view.replyWindow", "Replies and forwards in their own window", "File › Options › Mail", |s, v| {
            s.prefs.reply_window = p::bool(v, "on").unwrap_or(!s.prefs.reply_window);
            Ok(json!({"on": s.prefs.reply_window}))
        })
        .params(r#"{"on"?: bool}"#),
        CommandSpec::new("options.ctrlEnter", "What Ctrl+Enter does in a message", "File › Options › Mail", |s, v| {
            if let Some(does) = p::str(v, "does") {
                s.prefs.ctrl_enter = match does {
                    "ask" => crate::CtrlEnter::Ask,
                    "send" => crate::CtrlEnter::Send,
                    "nothing" => crate::CtrlEnter::Nothing,
                    other => return Err(CmdError::Params(format!("`{other}`: Ctrl+Enter asks, sends or does nothing"))),
                };
            }
            Ok(json!({"does": s.prefs.ctrl_enter}))
        })
        .params(r#"{"does"?: "ask"|"send"|"nothing"}"#),
        // AI agents (upstream #255): whether they may use Quatrelle, whether they may ask to run
        // commands, the accounts kept from them, and the commands they may run without the
        // window asking first. None is an agent's own to run.
        CommandSpec::new("options.agents", "Let AI agents use Quatrelle", "File › Options › AI agents", |s, v| {
            s.prefs.agents = p::bool(v, "on").unwrap_or(!s.prefs.agents);
            Ok(json!({"on": s.prefs.agents}))
        })
        .params(r#"{"on"?: bool}"#).asks(),
        CommandSpec::new("options.agentsRun", "Let AI agents ask to run commands", "File › Options › AI agents", |s, v| {
            s.prefs.agents_run = p::bool(v, "on").unwrap_or(!s.prefs.agents_run);
            Ok(json!({"on": s.prefs.agents_run}))
        })
        .params(r#"{"on"?: bool}"#).asks(),
        CommandSpec::new("options.agentsAlwaysAll", "Always allow every command", "File › Options › AI agents", |s, v| {
            s.prefs.agents_always_all = p::bool(v, "on").unwrap_or(!s.prefs.agents_always_all);
            Ok(json!({"on": s.prefs.agents_always_all}))
        })
        .params(r#"{"on"?: bool}"#).asks(),
        CommandSpec::new("options.agentsAccount", "Accounts AI agents read", "File › Options › AI agents", |s, v| {
            let id = p::str(v, "account").ok_or_else(|| CmdError::Params("say which account".into()))?;
            if s.account(id).is_none() {
                return Err(CmdError::Params(format!("no account `{id}`")));
            }
            let on = v.get("on").and_then(serde_json::Value::as_bool).unwrap_or(true);
            s.prefs.agents_hidden.retain(|x| x != id);
            if !on {
                s.prefs.agents_hidden.push(id.to_string());
            }
            Ok(json!({"hidden": s.prefs.agents_hidden}))
        })
        .params(r#"{"account": string (its id), "on"?: bool (agents read it; default true)}"#).asks(),
        CommandSpec::new("options.agentsAlways", "Commands agents run without asking", "File › Options › AI agents", |s, v| {
            match (p::str(v, "allow"), p::str(v, "forget")) {
                (Some(id), _) => {
                    if s.agent_command(id).is_err() {
                        return Err(CmdError::Params(format!("`{id}` isn't a command agents may run")));
                    }
                    if s.registry().get(id).is_some_and(|c| c.asks.is_some()) {
                        return Err(CmdError::Params(format!("`{id}` is never allowed for good: the window asks before it runs")));
                    }
                    if !s.prefs.agents_always.iter().any(|x| x == id) && s.prefs.agents_always.len() < crate::session::AGENTS_ALWAYS_MAX {
                        s.prefs.agents_always.push(id.to_string());
                    }
                }
                (None, Some("")) => s.prefs.agents_always.clear(),
                (None, Some(id)) => s.prefs.agents_always.retain(|x| x != id),
                (None, None) => {}
            }
            Ok(json!({"always": s.prefs.agents_always}))
        })
        .params(r#"{"allow"?: string (a command's id: agents run it without asking), "forget"?: string (one such command's id; "" for all)}"#).asks(),
        // Issue #274: Archive (or Pin) among a row's buttons, as the user chooses.
        CommandSpec::new("options.rowActions", "Buttons on a message in the list", "File › Options › Mail", |s, v| {
            if let Some(given) = v.get("actions") {
                let codes = given.as_array().ok_or_else(|| CmdError::Params("`actions` is a list".into()))?;
                let mut chosen = Vec::new();
                for c in codes {
                    let code = c.as_str().unwrap_or_default();
                    chosen.push(crate::RowAction::from_code(code).ok_or_else(|| CmdError::Params(format!("`{c}` isn't delete, archive, flag, read or pin")))?);
                }
                chosen.sort();
                chosen.dedup();
                if chosen.len() > crate::ROW_ACTIONS_MAX {
                    return Err(CmdError::Params(format!("a row has room for {} buttons", crate::ROW_ACTIONS_MAX)));
                }
                s.prefs.row_actions = chosen;
            }
            Ok(json!({"actions": s.prefs.row_actions}))
        })
        .params(r#"{"actions"?: ["delete"|"archive"|"flag"|"read"|"pin"] (up to 4; [] for none)}"#),
        CommandSpec::new("view.foldersAToZ", "Show all folders A to Z", "Folder › Clean up", |s, v| {
            s.prefs.folders_a_to_z = p::bool(v, "on").unwrap_or(!s.prefs.folders_a_to_z);
            Ok(json!({"on": s.prefs.folders_a_to_z}))
        })
        .params(r#"{"on"?: bool (Inbox, Drafts, Sent Items and Deleted Items at the top, every other folder from A to Z; off: every special folder first)}"#),
        CommandSpec::new("view.favorites", "Show Favorites", "View › Layout", |s, v| {
            s.prefs.show_favorites = p::bool(v, "on").unwrap_or(!s.prefs.show_favorites);
            // Shown, it's open: collapsed, only its heading came back, and the button seemed to
            // do nothing (issue #408).
            if s.prefs.show_favorites {
                s.prefs.collapsed.remove("favorites");
            }
            Ok(json!({"on": s.prefs.show_favorites}))
        })
        .params(r#"{"on"?: bool}"#),
        CommandSpec::new("view.markReadOnOpen", "Mark as read when opened", "File › Options › Mail", |s, v| {
            s.prefs.mark_read_on_open = p::bool(v, "on").unwrap_or(!s.prefs.mark_read_on_open);
            Ok(json!({"on": s.prefs.mark_read_on_open}))
        })
        .params(r#"{"on"?: bool}"#),
        CommandSpec::new("account.keepMail", "Mail kept on this computer", "File › Options › Mail", |s, v| {
            let days = p::u64(v, "days").ok_or_else(|| CmdError::Params("`days` is required (0: all)".into()))?;
            s.prefs.keep_days = u32::try_from(days.min(36_500)).unwrap_or(0);
            s.apply_sync_prefs();
            Ok(json!({"days": s.prefs.keep_days}))
        })
        .params(r#"{"days": number (mail received in the last days kept on this computer, whole; older mail is read on the server; 0: all)}"#),
        CommandSpec::new("account.onlineOnly", "Online only", "File › Options › Mail", |s, v| {
            let id = p::req_str(v, "account")?;
            let mut c = s.account(id).map(|a| a.config.clone()).ok_or_else(|| CmdError::Params(format!("no account `{id}`")))?;
            c.online_only = p::bool(v, "on").unwrap_or(!c.online_only);
            s.update_account(c, None)?;
            let on = s.account(id).is_some_and(|a| a.config.keeps_online());
            Ok(json!({"account": id, "on": on}))
        })
        .params(r#"{"account": string, "on"?: bool (default: the other way; keep none of its mail on this computer, only in memory while Quatrelle runs)}"#),
        // Issue #418: each account's own, as a work account's mail may want them and a home one's not.
        CommandSpec::new("account.readReceipt", "Ask for read receipts", "File › Options › Mail", |s, v| {
            let id = p::req_str(v, "account")?;
            let mut c = s.account(id).map(|a| a.config.clone()).ok_or_else(|| CmdError::Params(format!("no account `{id}`")))?;
            c.read_receipt = p::bool(v, "on").unwrap_or(!c.read_receipt);
            let on = c.read_receipt;
            s.update_account(c, None)?;
            Ok(json!({"account": id, "on": on}))
        })
        .params(r#"{"account": string, "on"?: bool (default: the other way; its new messages, replies and forwards start asking for a read receipt)}"#)
        // A change of the account, as `account.update` and its signature are.
        .asks(),
        CommandSpec::new("note.arrange", "Arrange notes", "Notes › Arrange by", |s, v| {
            s.prefs.notes_order = match p::req_str(v, "by")? {
                "modified" => crate::session::NotesOrder::Modified,
                "title" => crate::session::NotesOrder::Title,
                "color" => crate::session::NotesOrder::Color,
                other => return Err(CmdError::Params(format!("`by` is modified, title or color, not `{other}`"))),
            };
            Ok(json!({"by": p::req_str(v, "by")?}))
        })
        .params(r#"{"by": "modified"|"title"|"color"}"#),
        CommandSpec::new("view.readingOptions", "Reading pane options", "File › Options › Mail", |s, v| {
            if let Some(on) = p::bool(v, "markRead") {
                s.prefs.mark_read_on_open = on;
            }
            match p::str(v, "when") {
                Some("shown") => s.prefs.read_in_pane = crate::session::ReadInPane::Shown,
                Some("left") => s.prefs.read_in_pane = crate::session::ReadInPane::Left,
                Some(other) => return Err(CmdError::Params(format!("`when` is shown or left, not `{other}`"))),
                None => {}
            }
            if let Some(secs) = p::u64(v, "after") {
                s.prefs.read_after_secs = u32::try_from(secs.min(999)).unwrap_or(999);
            }
            let when = match s.prefs.read_in_pane {
                crate::session::ReadInPane::Shown => "shown",
                crate::session::ReadInPane::Left => "left",
            };
            Ok(json!({"markRead": s.prefs.mark_read_on_open, "when": when, "after": s.prefs.read_after_secs}))
        })
        .params(r#"{"markRead"?: bool (in the reading pane at all; opening a message in its own window always does), "when"?: "shown"|"left" (when it's shown, or once another is chosen), "after"?: number (seconds shown first, with "shown")}"#),
        CommandSpec::new("view.animations", "Play animations", "File › Options › General", |s, v| {
            s.prefs.animations = p::bool(v, "on").unwrap_or(!s.prefs.animations);
            Ok(json!({ "on": s.prefs.animations }))
        })
        .params(r#"{"on"?: bool (none: switch)}"#),
        CommandSpec::new("view.photoLocation", "Send where photos were taken", "File › Options › Safety", |s, v| {
            s.prefs.keep_photo_location = p::bool(v, "on").unwrap_or(!s.prefs.keep_photo_location);
            Ok(json!({ "on": s.prefs.keep_photo_location }))
        })
        .params(r#"{"on"?: bool (none: switch; off, the place is taken out of attached photos as they're sent)}"#)
        // On, where a photo was taken goes with it.
        .asks_when(|s, v| p::bool(v, "on").unwrap_or(!s.prefs.keep_photo_location)),
        CommandSpec::new("view.encryptWhenPossible", "Encrypt by itself when everyone can receive it", "File › Options › Safety", |s, v| {
            s.prefs.encrypt_when_possible = p::bool(v, "on").unwrap_or(!s.prefs.encrypt_when_possible);
            Ok(json!({ "on": s.prefs.encrypt_when_possible }))
        })
        .params(r#"{"on"?: bool (none: switch; on, a new message is encrypted while every recipient can receive it, until Encrypt is chosen)}"#).asks(),
        CommandSpec::new("view.cleanLinks", "Open links without their tracking", "File › Options › Safety", |s, v| {
            s.prefs.clean_links = p::bool(v, "on").unwrap_or(!s.prefs.clean_links);
            Ok(json!({ "on": s.prefs.clean_links }))
        })
        .params(r#"{"on"?: bool (none: switch; on, a link opens out of its redirect wrapper and without the tags naming the reader)}"#)
        // Off, a link opened tells its sender who opened it.
        .asks_when(|s, v| !p::bool(v, "on").unwrap_or(!s.prefs.clean_links)),
        CommandSpec::new("view.checkRevocation", "Check whether certificates were withdrawn", "File › Options › Safety", |s, v| {
            s.prefs.check_revocation = p::bool(v, "on").unwrap_or(!s.prefs.check_revocation);
            Ok(json!({ "on": s.prefs.check_revocation }))
        })
        .params(r#"{"on"?: bool (none: switch; on, a signed message's certificate is checked with its authority as it's shown, which tells the authority)}"#).asks(),
        CommandSpec::new("view.senderAddresses", "Show sender addresses in the message list", "File › Options › Safety", |s, v| {
            let show = p::req_str(v, "show")?;
            s.prefs.sender_addresses = crate::SenderAddresses::from_code(show).ok_or_else(|| {
                CmdError::Params(format!("`show` is never, strangers or always, not `{}`", show.chars().take(40).collect::<String>()))
            })?;
            Ok(json!({"show": s.prefs.sender_addresses.code()}))
        })
        .params(r#"{"show": "never"|"strangers"|"always" (strangers: for senders who aren't contacts, written to or in the directory's answers)}"#)
        // Fewer addresses shown, a stranger's hides better behind a familiar name.
        .asks_when(|s, v| {
            let rank = |a: crate::SenderAddresses| crate::SenderAddresses::ALL.iter().position(|x| *x == a);
            p::str(v, "show").and_then(crate::SenderAddresses::from_code).is_none_or(|show| rank(show) < rank(s.prefs.sender_addresses))
        }),
        CommandSpec::new("view.externalTag", "Tag mail from outside the organisation", "File › Options › Safety", external_tag).params(
            r#"{"on"?: bool (none: as it is), "domains"?: [string] | string (the organisation's domains, at most 100, separated by commas or spaces; empty: those of your accounts, mail services left out)}"#,
        )
        // Off, or other domains taken for the organisation's: outside mail no longer says so.
        .asks_when(|_, v| v.get("domains").is_some_and(|d| !d.is_null()) || p::bool(v, "on") == Some(false)),
        CommandSpec::new("emoji.used", "Emoji", "Message › Insert › Emoji", |s, v| {
            let emoji = p::req_str(v, "emoji")?;
            if !s.prefs.emoji_used(emoji) {
                return Err(CmdError::Params(format!("`{emoji}` isn't an emoji")));
            }
            Ok(json!({ "recent": s.prefs.recent_emoji }))
        })
        .params(r#"{"emoji": string (put in a message: first among the recent ones Insert › Emoji shows)}"#),
        CommandSpec::new("view.pictures", "Load pictures from the web", "File › Options › Privacy", |s, v| {
            let value = p::req_str(v, "value")?;
            let to = crate::PictureLoading::from_code(value).ok_or_else(|| CmdError::Params(format!("`{value}` isn't ask, known or always")))?;
            s.set_picture_loading(to)
        })
        .params(r#"{"value": "ask" (only when asked, for a message or a sender)|"known" (also from the people saved in Contacts or written to, and the safe senders)|"always"; mail in Junk Email waits to be asked whatever it says}"#).asks(),
        CommandSpec::new("view.meetingBrowser", "Browser for Teams meetings", "File › Options › Applications", |s, v| {
            let path = match v.get("path") {
                None | Some(Value::Null) => None,
                Some(Value::String(path)) => Some(path.clone()),
                Some(_) => return Err(CmdError::Params("`path` must be a string or null".into())),
            };
            if let Some(path) = &path
                && (path.len() > 4096 || path.chars().any(char::is_control))
            {
                return Err(CmdError::Params("`path` is too long or has control characters".into()));
            }
            s.prefs.meeting_browser = path;
            Ok(json!({ "path": s.prefs.meeting_browser }))
        })
        .params(r#"{"path"?: string|null (none or null: the first Chrome, Chromium or Edge found; empty: the default browser; otherwise the program to run; Teams meetings open in its app window)}"#)
        // The program run at each meeting afterwards.
        .asks(),
        CommandSpec::new("view.meetingProfile", "Browser profile for Teams meetings", "File › Options › Applications", |s, v| {
            let dir = match v.get("dir") {
                None | Some(Value::Null) => None,
                Some(Value::String(dir)) if crate::is_profile_dir(dir) => Some(dir.clone()),
                Some(_) => return Err(CmdError::Params("`dir` must be a profile folder's name or null".into())),
            };
            s.prefs.meeting_profile = dir;
            Ok(json!({ "dir": s.prefs.meeting_profile }))
        })
        .params(r#"{"dir"?: string|null (none or null: the profile the browser used last; otherwise that profile's folder, as "Default" or "Profile 1"; "Quatrelle": one the browser makes for meetings; Teams meetings open in it)}"#),
        CommandSpec::new("view.trustSender", "Show pictures from a sender", "File › Options › Privacy", |s, v| {
            let who = p::req_str(v, "address")?.trim().to_ascii_lowercase();
            if !quatrelle_model::addr::is_valid_email(&who) {
                return Err(CmdError::Params(format!("`{who}` is not an email address")));
            }
            if p::bool(v, "on").unwrap_or(true) {
                s.prefs.trusted_senders.insert(who.clone());
            } else {
                s.prefs.trusted_senders.remove(&who);
            }
            Ok(json!({"trusted": s.prefs.trusted_senders.iter().collect::<Vec<_>>()}))
        })
        .params(r#"{"address": string, "on"?: bool}"#).asks(),
    ]);
    all
}

/// A Webex room's lines given (`details`): a string, `\n` between them, or a list of strings; the
/// blank ones left out and no more taken than one past the most (enough to refuse), whatever
/// their number.
fn room_lines(v: &Value) -> Result<Option<Vec<String>>, CmdError> {
    fn keep<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<String> {
        let blank = |l: &str| l.chars().all(|c| c.is_control() || c.is_whitespace());
        lines.filter(|l| !blank(l)).take(crate::WEBEX_ROOM_LINES_MAX + 1).map(str::to_string).collect()
    }
    match v.get("details") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(x)) => Ok(Some(keep(x.split('\n')))),
        Some(Value::Array(a)) if a.iter().all(Value::is_string) => Ok(Some(keep(a.iter().filter_map(Value::as_str)))),
        Some(_) => Err(CmdError::Params("`details` is the room's lines: a string (\"\\n\" between them) or a list of strings".into())),
    }
}

/// The External tag (issue #29): on or off, and the organisation's domains.
fn external_tag(s: &mut Session, v: &Value) -> CmdResult {
    const MOST: usize = 100;
    if let Some(given) = v.get("domains").filter(|d| !d.is_null()) {
        let words: Vec<&str> = match given {
            Value::String(text) => text.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).collect(),
            Value::Array(list) => {
                list.iter().map(|d| d.as_str().ok_or_else(|| CmdError::Params("`domains` lists domains as text".into()))).collect::<Result<_, _>>()?
            }
            _ => return Err(CmdError::Params("`domains` is a list of domains or a text".into())),
        };
        let mut domains: Vec<String> = Vec::new();
        for w in words.iter().map(|w| w.trim()).filter(|w| !w.is_empty()) {
            let d = quatrelle_model::lookalike::clean_domain(w)
                .ok_or_else(|| CmdError::Params(format!("`{}` isn't a domain", w.chars().take(80).collect::<String>())))?;
            if !domains.contains(&d) {
                if domains.len() >= MOST {
                    return Err(CmdError::Params(format!("at most {MOST} domains")));
                }
                domains.push(d);
            }
        }
        s.prefs.org_domains = domains;
    }
    if let Some(on) = p::bool(v, "on") {
        s.prefs.external_tag = on;
    }
    let organisation: Vec<String> = s.org_domains().into_iter().collect();
    Ok(json!({"on": s.prefs.external_tag, "domains": s.prefs.org_domains, "organisation": organisation}))
}

pub(super) fn reading_pane(s: &mut Session, v: &Value) -> CmdResult {
    s.prefs.reading_pane = match p::req_str(v, "value")?.to_ascii_lowercase().as_str() {
        "right" => ReadingPane::Right,
        "bottom" => ReadingPane::Bottom,
        "off" => ReadingPane::Off,
        other => return Err(CmdError::Params(format!("unknown reading pane position `{other}`"))),
    };
    Ok(json!({"value": p::req_str(v, "value")?}))
}
