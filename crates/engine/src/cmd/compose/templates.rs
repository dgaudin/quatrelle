// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: My templates (upstream issue #327), pieces of text with a title kept for the person,
//! and one put into the message being written (Message › Include and Insert › Include).

use quatrelle_mime::rich::Styles;

use crate::Template;

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("templates.list", "My templates", "Message › Include › My templates", |s, _| {
            let list: Vec<Value> = s.templates().iter().map(|t| json!({"title": t.title, "text": t.text, "formatted": !t.html.is_empty()})).collect();
            Ok(json!({ "templates": list }))
        }),
        CommandSpec::new("templates.save", "Save template", "Message › Include › My templates", save_template).params(
            r#"{"title": string (one line, at most 200 characters), "text": string, "html"?: string (its look: bold, colours, lists, links; the text then comes from it; pictures are left out), "was"?: string (its title before, renamed)}"#,
        ),
        CommandSpec::new("templates.remove", "Delete template", "Message › Include › My templates", |s, v| s.remove_template(p::req_str(v, "title")?))
            .params(r#"{"title": string}"#)
            .asks(),
        CommandSpec::new("compose.insertTemplate", "Insert template", "Message › Include › My templates", |s, v| {
            let at = p::u64(v, "at").and_then(|n| usize::try_from(n).ok());
            s.insert_template(p::req_str(v, "title")?, at)
        })
        .params(r#"{"title": string, "at"?: number (the character it goes at; default the message's start)} (answers {"end": number})"#)
        .when(has_compose),
    ]
}

/// Longest text and HTML taken in (a template keeps less).
const TAKEN_MAX: usize = 1 << 21;

fn save_template(s: &mut Session, v: &Value) -> CmdResult {
    let title = p::req_str(v, "title")?;
    let text: String = p::req_str(v, "text")?.chars().take(TAKEN_MAX).collect();
    let (text, styles) = match p::str(v, "html").filter(|h| !h.trim().is_empty()) {
        Some(html) => {
            let html: String = html.chars().take(TAKEN_MAX).collect();
            let (t, st) = quatrelle_mime::signature_html(&html);
            if t.trim().is_empty() { (text.clone(), Styles::plain(&text)) } else { (t, st) }
        }
        None => (text.clone(), Styles::plain(&text)),
    };
    if crate::template_title(title).is_none() {
        return Err(CmdError::Params("a template needs a title".into()));
    }
    let t = Template::new(title, &text, &styles).ok_or_else(|| CmdError::Params("a template needs some text".into()))?;
    s.set_template(t, p::str(v, "was"))
}
