// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What an agent's ask is about, in words (issue #255: only the JSON was shown): the event, the
//! messages, whom to, the account; for what reaches past the mailbox, where it goes (the server
//! a password would go to, the address fetched, the program run, the file written); and whether
//! the words say every param, or the details must stay open.

use super::*;

/// A contact, or a contact group, and whose address book it's in: two accounts can have the same.
fn contact(s: &quatrelle_engine::Session, p: quatrelle_engine::PersonRef<'_>) -> [String; 2] {
    let name = p.card.display();
    let what = if p.card.is_group() { tf!("Contact group: “{name}”", name = name) } else { tf!("Contact: “{name}”", name = name) };
    let whose = s.account(p.account).map_or(p.account, |a| a.config.email.as_str());
    [what, tf!("In the address book of {account}", account = whose)]
}

impl MailApp {
    /// What a row's own button takes, for one that takes the whole row.
    fn row_named(&self, command: &str, params: &Value) -> Vec<quatrelle_engine::model::MessageKey> {
        let whole = command == "list.rowAction" && matches!(params.get("action").and_then(Value::as_str), Some("delete" | "archive"));
        let key = params.get("key").and_then(Value::as_str).filter(|_| whole).and_then(quatrelle_engine::model::MessageKey::from_id);
        key.map(|k| self.session.row_stands_for(&k)).unwrap_or_default()
    }

    /// What a command acts on as things are, beyond what its params name: the messages selected
    /// (all of them) or the one open, when it names none; the Quick Step it does, as it is now
    /// (adapted from upstream 9d94ce4f, GHSA-j6hp-9m89-5m2c: a step changed or put in another's
    /// place was allowed with the question asked before). The draft a Send sends is compared by
    /// its digest, made off the window's thread (`digest.rs`).
    pub(super) fn acts_on(&self, command: &str, params: &Value) -> Vec<String> {
        let s = &self.session;
        let mut out = Vec::new();
        let named = params.get("key").is_some() || params.get("keys").is_some();
        let registry = s.registry();
        let spec = registry.get(command);
        if !named && spec.is_some_and(|c| c.on_selection) {
            out.extend(s.acted_on().iter().map(quatrelle_engine::model::MessageKey::to_id));
        }
        if !named && spec.is_some_and(|c| c.asks.is_some()) {
            out.extend(s.reading.as_ref().map(|r| r.key.to_id()));
        }
        out.extend(self.row_named(command, params).iter().map(quatrelle_engine::model::MessageKey::to_id));
        out.extend(s.agent_talk(command, params).map(|a| a.stamp).unwrap_or_default());
        if command == "edit.undo" {
            out.extend(s.agent_undo().map(|u| u.stamp));
        }
        if runs_quick_step(command) {
            out.push(serde_json::to_string(&self.quick_step_asked(command, params)).unwrap_or_default());
        }
        out
    }

    /// The Quick Step `command` does (`quickStep.run` with `params`, or `quickStep.N`), as the
    /// list is now.
    fn quick_step_asked(&self, command: &str, params: &Value) -> Option<&quatrelle_engine::QuickStep> {
        let (name, index) = if command == "quickStep.run" {
            (params.get("name").and_then(Value::as_str), params.get("index").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok()))
        } else {
            (None, Some(command.strip_prefix("quickStep.")?.parse::<usize>().ok()?.checked_sub(1)?))
        };
        self.session.quick_step_asked(name, index)
    }

    /// What a command's params name, in words: the event or task, the occurrence, the
    /// messages, whom to, the account — and, for the commands that reach past the mailbox,
    /// what they are about: who a message is sent to, where a file goes, whom a folder is
    /// shared with, which rule runs, which server, address or program. Only what's found here:
    /// the JSON says the rest, and the second value says whether there is any (every param said
    /// in words, but the secrets the JSON masks anyway). Whom it writes to comes first (the
    /// notification shows the first lines), and each line stays one ([`one_line`]). What the
    /// conversations' commands do is the engine's to say (`talk.rs`); `held` is the sound one of them would send.
    pub(super) fn told(&self, command: &str, params: &Value, held: Option<&voice::Held>) -> About {
        let mut about = match self.session.agent_talk(command, params) {
            Some(asked) => {
                let when = |t: i64| crate::i18n::date(&quatrelle_engine::model::dates::full_time(t, &self.session.clock));
                let mut about = talk::in_words(&asked, held, when);
                about.every = params.as_object().is_none_or(|o| o.keys().all(|k| about.params.contains(&k.as_str())));
                about
            }
            None => {
                let (lines, every) = self.in_words(command, params);
                About { lines, every, ..About::default() }
            }
        };
        about.lines.iter_mut().for_each(|l| *l = one_line(l));
        about
    }

    fn in_words(&self, command: &str, params: &Value) -> (Vec<String>, bool) {
        let s = &self.session;
        // Send takes the message being written: what goes is that message, and only it is said.
        if command == "compose.send" {
            let said = s.compose.as_ref().map(|c| sending(s, c)).unwrap_or_default();
            return (said, params.as_object().is_none_or(serde_json::Map::is_empty));
        }
        let text = |k: &str| params.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        let when = |t: i64| crate::i18n::date(&quatrelle_engine::model::dates::full_time(t, &s.clock));
        let mut out = Vec::new();
        let mut said: Vec<&'static str> = Vec::new();
        // An invitation, a meeting changed, an answer, a vote: mail with no message shown.
        let told = s.agent_writes_to(command, params);
        if !told.is_empty() {
            out.push(tf!("To: {who}", who = counted(&told)));
            said.extend(["attendees", "optional", "rooms"]);
        }
        let event = |e: &quatrelle_engine::model::ical::CalEvent| tf!("Event: “{name}”, {when}", name = e.summary, when = when(e.start));
        if let Some(uid) = text("uid") {
            // In the copy the command takes, when two accounts or calendars have one.
            if let Some((_, e)) = s.find_event_copy(text("account").unwrap_or_default(), text("calendar").unwrap_or_default(), uid) {
                out.push(event(&e.event));
                said.push("uid");
            } else if let Some(t) = s.task_ref(uid) {
                out.push(tf!("Task: “{name}”", name = t.task.subject));
                said.push("uid");
            } else if let Some(p) = s.agents_contact(params) {
                out.extend(contact(s, p));
                said.push("uid");
            }
        } else if let Some(p) = s.agents_contact(params) {
            // (A reference is long, and says nothing to read.)
            out.extend(contact(s, p));
            said.push("ref");
        } else if command.starts_with("invite.")
            && let Some(i) = s.invite()
        {
            // The open invitation's.
            out.push(event(&i.event));
        }
        if let Some(at) = params.get("occurrence").and_then(Value::as_i64) {
            out.push(tf!("This occurrence: {when}", when = when(at)));
            said.push("occurrence");
        }
        let keys: Vec<&str> = params.get("keys").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        let named: Vec<&str> = text("key").into_iter().chain(keys.iter().copied()).collect();
        let mut found = 0;
        for k in named.iter().take(5) {
            if let Some(m) = quatrelle_engine::model::MessageKey::from_id(k).and_then(|k| s.summary(&k)) {
                let from = if m.from.name.is_empty() { m.from.email.as_str() } else { m.from.name.as_str() };
                out.push(tf!("Message: “{subject}”, from {from}", subject = m.subject, from = from));
                found += 1;
            }
        }
        // A row deleted or archived by its button goes whole.
        let row = self.row_named(command, params).len();
        if row > 1 {
            out.push(tf!("{n} messages in this conversation", n = row));
        }
        // Each message named, said: none past the first five, none that isn't here.
        if found == named.len() && params.get("keys").is_none_or(|k| k.as_array().is_some_and(|a| a.len() == keys.len())) {
            said.extend(["key", "keys"]);
        }
        // A command on the selected messages that names none: those selected now.
        let names = params.get("key").is_some() || params.get("keys").is_some();
        if !names && s.registry().get(command).is_some_and(|c| c.on_selection) {
            // Whole conversations, where the command takes their rows so.
            let acted = if Session::takes_rows(command) { s.acted_on() } else { s.own_messages() };
            if acted.len() > 1 {
                out.push(tf!("{n} messages selected", n = acted.len()));
            }
            for m in acted.iter().take(5).filter_map(|k| s.summary(k)) {
                let from = if m.from.name.is_empty() { m.from.email.as_str() } else { m.from.name.as_str() };
                out.push(tf!("Message: “{subject}”, from {from}", subject = m.subject, from = from));
            }
        }
        if let Some(to) = text("to") {
            // (An invitation forwarded: said already, first.)
            if told.is_empty() {
                out.push(tf!("To: {who}", who = to));
            }
            said.push("to");
        }
        if let Some(a) = text("account").and_then(|a| s.account(a)) {
            out.push(tf!("Account: {email}", email = a.config.email));
            said.push("account");
        } else if command.starts_with("account.")
            && let Some(email) = text("email")
        {
            // An account being added or checked, by its address.
            out.push(tf!("Account: {email}", email = email));
            said.push("email");
        }
        if command == "edit.undo" {
            out.extend(undoing::in_words(s));
        }
        out.extend(servers(command, params, &mut said));
        out.extend(self.what_it_does(command, params, &mut said));
        let every = params
            .as_object()
            .is_none_or(|o| o.keys().all(|k| said.contains(&k.as_str()) || SECRET_PARAMS.iter().any(|x| k.eq_ignore_ascii_case(x))));
        (out, every)
    }

    /// What the command does, in words, for the ones that reach past the mailbox; the params it
    /// says go in `said`.
    fn what_it_does(&self, command: &str, params: &Value, said: &mut Vec<&'static str>) -> Vec<String> {
        let s = &self.session;
        let text = |k: &str| params.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        let mut out = Vec::new();
        let path = text("path").or_else(|| text("dir")).map(str::to_string);
        let mut path_said = |out: &mut Vec<String>, line: String| {
            out.push(line);
            said.extend(["path", "dir"]);
        };
        match command {
            "calendar.share" | "contacts.share" => {
                if let (Some(email), level) = (text("email"), text("level").unwrap_or("")) {
                    out.push(tf!("Share with {email} as {level}", email = email, level = level));
                    said.extend(["email", "level"]);
                }
            }
            "calendar.answerInvitation" => {
                let invitation = text("id").and_then(|id| s.invitations.as_ref()?.waiting(id));
                if let (Some(i), Some(accept)) = (invitation, params.get("accept").and_then(Value::as_bool)) {
                    let name = if i.calendar.is_empty() { tl!("Calendar") } else { i.calendar.as_str() };
                    out.push(if accept {
                        tf!("Accept the calendar “{calendar}” that {who} shares", calendar = name, who = i.address)
                    } else {
                        tf!("Decline the calendar “{calendar}” that {who} shares", calendar = name, who = i.address)
                    });
                    said.extend(["id", "accept"]);
                }
            }
            "pgp.backup" => {
                if let Some(p) = &path {
                    path_said(&mut out, tf!("Back up the private key to {path}", path = p));
                }
            }
            "pgp.exportPublic" => {
                if let Some(p) = &path {
                    path_said(&mut out, tf!("Export the public key to {path}", path = p));
                }
            }
            "pgp.import" | "pgp.importPublic" | "security.import" | "rules.import" | "file.open" | "file.add" | "file.addToFolder"
            | "account.importPst" => {
                if let Some(p) = &path {
                    path_said(&mut out, tf!("Import from {path}", path = p));
                }
            }
            "messages.saveAs"
            | "message.saveAs"
            | "message.exportPdf"
            | "event.exportPdf"
            | "contact.exportPdf"
            | "people.exportPdf"
            | "task.exportPdf"
            | "tasks.exportPdf"
            | "calendar.exportPdf"
            | "messages.exportPdf"
            | "loose.save"
            | "loose.saveAttachment"
            | "event.saveFile"
            | "contact.saveFile"
            | "compose.saveAttachment"
            | "attachment.save"
            | "attachment.saveAll"
            | "rules.export"
            | "account.exportPst" => {
                if let Some(p) = &path {
                    path_said(&mut out, tf!("Save to {path}", path = p));
                }
            }
            "contacts.exportCsv" | "contacts.exportVcf" => {
                if let Some(p) = &path {
                    path_said(&mut out, tf!("Save to {path}", path = p));
                }
                let book = text("account").zip(text("book")).map(|(account, book)| (account.to_string(), book.to_string()));
                let scope = crate::ContactsScope { query: text("query").unwrap_or_default().to_string(), book };
                // (Whose they are is said when it's a book there is: else the command refuses it.)
                if let Some(n) = s.contacts_to_export(&scope.query, text("account"), text("book")) {
                    out.push(tf!("Contacts to export: {n}.", n = n));
                    out.extend(scope.said(s));
                    said.extend(["query", "book"]);
                }
            }
            "view.meetingBrowser" => match params.get("path") {
                None | Some(Value::Null) => path_said(&mut out, tl!("The first Chrome, Chromium or Edge found").to_string()),
                Some(Value::String(p)) if p.trim().is_empty() => path_said(&mut out, tl!("The default browser").to_string()),
                Some(Value::String(p)) => path_said(&mut out, tf!("Program to run: {path}", path = p.trim())),
                Some(_) => {}
            },
            "folder.delete" => {
                if let Some(f) = text("folder") {
                    out.push(tf!("Folder: {folder}", folder = f));
                    said.push("folder");
                }
                if params.get("permanent").and_then(Value::as_bool) == Some(true) {
                    out.push(tl!("Delete permanently?").to_string());
                }
                said.push("permanent");
            }
            "view.trustSender" => {
                if let Some(a) = text("address") {
                    out.push(tf!("Show pictures from {address}", address = a));
                    said.push("address");
                }
            }
            "view.pictures" | "message.showPictures" | "loose.showPictures" => {
                if let Some(v) = text("value").or_else(|| (params.get("always").and_then(Value::as_bool) == Some(true)).then_some("always")) {
                    out.push(tf!("Load pictures: {value}", value = v));
                    said.extend(["value", "always"]);
                }
            }
            // The rule that runs, by its name as it is now.
            "rules.run" => {
                let index = params.get("index").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok());
                if let Some(r) = index.and_then(|i| s.rules.get(i)) {
                    out.push(tf!("Run “{name}”", name = r.name));
                    said.push("index");
                }
            }
            // The step that runs, by its name as it is now: by its place too.
            c if runs_quick_step(c) => {
                if let Some(q) = self.quick_step_asked(c, params) {
                    out.push(tf!("Run “{name}”", name = q.name));
                    said.extend(["name", "index"]);
                } else if let Some(n) = text("name") {
                    out.push(tf!("Run “{name}”", name = n));
                    said.push("name");
                }
            }
            _ => {}
        }
        out
    }
}

/// Whether `command` does a Quick Step: `quickStep.run`, or `quickStep.N`.
fn runs_quick_step(command: &str) -> bool {
    command == "quickStep.run" || command.strip_prefix("quickStep.").is_some_and(|n| n.parse::<usize>().is_ok())
}

/// A line of the question, on one line and read in its own order: a line break in a subject or a
/// name someone else wrote made a line of its own, read as one of the question's, and a mark that
/// turns the reading direction hid what followed.
pub(super) fn one_line(line: &str) -> String {
    let plain: String = line.chars().filter(|c| !turns(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether `c` is a mark that turns the reading direction.
pub(super) fn turns(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{061C}')
}

/// People, addresses or names in a line: how many first when there are several, which a line cut
/// short or scrolled still says.
fn counted(all: &[String]) -> String {
    let list = all.join(", ");
    if all.len() > 1 { format!("({}) {list}", all.len()) } else { list }
}

/// The first ten `names`, and how many more there are.
fn first_named(names: &[&str]) -> String {
    let first = names.iter().take(10).copied().collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(10) {
        0 => first,
        n => format!("{first}, {}", tf!("and {n} more", n = n)),
    }
}

/// What a Send sends, in words (adapted from upstream 9d94ce4f, GHSA-j6hp-9m89-5m2c: it said
/// "To" with every recipient together, and nothing of Bcc, where replies go, when, the files,
/// nor how it's signed and encrypted): to, cc and bcc each, where replies go, from whom, when it
/// goes, the subject, the files (the first by name, how many more, what they weigh), the files
/// its links open on the user's cloud, how many pictures, and whether it's signed and encrypted.
fn sending(s: &quatrelle_engine::Session, c: &quatrelle_engine::Compose) -> Vec<String> {
    let mut out = Vec::new();
    // As they read; a list that doesn't is said as it was typed.
    let list = |t: &str| match quatrelle_engine::model::addr::parse_list(t) {
        Ok(people) => counted(&people.iter().map(ToString::to_string).collect::<Vec<_>>()),
        Err(_) => t.trim().to_string(),
    };
    let (to, cc, bcc, replies) = (list(&c.to), list(&c.cc), list(&c.bcc), list(&c.reply_to));
    if !to.is_empty() {
        out.push(tf!("To: {who}", who = to));
    }
    if !cc.is_empty() {
        out.push(tf!("Cc: {who}", who = cc));
    }
    if !bcc.is_empty() {
        out.push(tf!("Bcc: {who}", who = bcc));
    }
    if !replies.is_empty() {
        out.push(tf!("Replies go to: {who}", who = replies));
    }
    let from =
        if c.from.trim().is_empty() { s.account(&c.account).map(|a| a.config.email.clone()).unwrap_or_default() } else { c.from.trim().to_string() };
    if !from.is_empty() {
        out.push(tf!("From: {who}", who = from));
    }
    if let Some(t) = c.send_after {
        out.push(tf!("Will be sent on {when}", when = crate::i18n::date(&quatrelle_engine::model::dates::full_time(t, &s.clock))));
    }
    // Its sensitivity, its expiry, a delivery receipt, and where its copy goes (or that none's kept).
    out.extend(crate::dialogs::options_said(Some(s), c, &s.clock));
    if !c.subject.trim().is_empty() {
        out.push(tf!("Subject: {subject}", subject = c.subject.trim()));
    }
    if !c.attachments.is_empty() {
        let names: Vec<&str> = c.attachments.iter().map(|a| a.name.as_str()).collect();
        let weight = c.attachments.iter().fold(0usize, |n, a| n.saturating_add(a.data.len()));
        let names = format!("{} ({})", first_named(&names), crate::widgets::human_size(weight));
        out.push(tf!("Attachments ({n}): {names}", n = c.attachments.len(), names = names));
    }
    // Whoever gets the message opens these on the user's cloud, a whole folder too.
    if !c.links.is_empty() {
        let paths: Vec<&str> = c.links.iter().map(|l| if l.path.is_empty() { l.name.as_str() } else { l.path.as_str() }).collect();
        out.push(format!("{} {}", tl!("Files shared as links:"), first_named(&paths)));
    }
    if !c.inline.is_empty() {
        out.push(tf!("Pictures in the text: {n}", n = c.inline.len()));
    }
    out.push(
        match (c.sign, c.encrypt) {
            (true, true) => tl!("Signed and encrypted"),
            (true, false) => tl!("Signed, not encrypted"),
            (false, true) => tl!("Encrypted, not signed"),
            (false, false) => tl!("Neither signed nor encrypted"),
        }
        .to_string(),
    );
    out
}

/// The servers, addresses and sign-ins `params` names, in words, wherever a password, the
/// mailbox or what an agent read may go (`account.add`, `.update` and `.check`; the assistant and
/// Webex settings; a subscription, a room); the params said go in `said`.
fn servers(command: &str, params: &Value, said: &mut Vec<&'static str>) -> Vec<String> {
    let text = |k: &str| params.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
    let mut out = Vec::new();
    for (host, port, incoming) in [("imapHost", "imapPort", true), ("popHost", "popPort", true), ("smtpHost", "smtpPort", false)] {
        let Some(h) = text(host) else { continue };
        let at = match params.get(port).and_then(Value::as_u64) {
            Some(n) => {
                said.push(port);
                format!("{h}:{n}")
            }
            None => h.to_string(),
        };
        out.push(if incoming { tf!("Incoming mail server: {host}", host = at) } else { tf!("Outgoing mail server: {host}", host = at) });
        said.push(host);
    }
    if let Some(a) = text("ews") {
        out.push(tf!("Exchange server: {address}", address = a));
        said.push("ews");
    }
    if let Some(a) = text("jmap") {
        out.push(tf!("JMAP server: {address}", address = a));
        said.push("jmap");
    }
    if let Some(u) = text("username") {
        out.push(tf!("Sign in as {user}", user = u));
        said.push("username");
    }
    for k in ["clientId", "oauthClientId"] {
        if let Some(id) = text(k) {
            out.push(tf!("App (client) ID: {id}", id = id));
            said.push(k);
        }
    }
    for k in ["tenant", "oauthTenant"] {
        if let Some(t) = text(k) {
            out.push(tf!("Tenant: {tenant}", tenant = t));
            said.push(k);
        }
    }
    // The organisation's own OpenID Connect sign-in page: named by its host, as that is where
    // the sign-in (and the token it gives) goes.
    if let Some(i) = text("oidcIssuer") {
        let host = i.split_once("://").map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(rest)).unwrap_or(i);
        out.push(tf!("Sign-in page: {host}", host = host));
        said.push("oidcIssuer");
    }
    if let Some(id) = text("oidcClientId") {
        out.push(tf!("App (client) ID: {id}", id = id));
        said.push("oidcClientId");
    }
    if let Some(site) = text("site") {
        out.push(tf!("Webex site: {site}", site = site));
        said.push("site");
    }
    let url = text("url");
    match (command, url) {
        ("assistant.settings", Some(u)) => out.push(tf!("The assistant's server: {address}", address = u)),
        ("calendar.subscribe", Some(u)) => out.push(tf!("Subscribe to {address}", address = u)),
        ("calendar.webexRoom", Some(u)) => out.push(tf!("Webex room: {address}", address = u)),
        _ => {}
    }
    if url.is_some() && matches!(command, "assistant.settings" | "calendar.subscribe" | "calendar.webexRoom") {
        said.push("url");
    }
    if command == "assistant.settings"
        && let Some(m) = text("model")
    {
        out.push(tf!("Model: {model}", model = m));
        said.push("model");
    }
    if command == "account.trustDomain"
        && let Some(d) = text("domain")
    {
        out.push(tf!("Let the account sign in at {domain}", domain = d));
        said.push("domain");
    }
    out
}
