// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What the window was asked to do (`Action`), done; new mail announced.

use crate::conversations::writing::looking;
use crate::*;

mod asking;
mod attachments;
mod cloud;
mod contact_picture;
pub(crate) use contact_picture::PictureAsk;
mod pictures;
mod sound;
mod submitting;
mod teams;
mod templates;

impl MailApp {
    /// New mail and Teams' new messages: desktop notifications, and the unread count in the window
    /// title.
    pub(crate) fn announce(&mut self, ctx: &egui::Context) {
        self.ask_waiting();
        self.open_files_come();
        let news = self.session.take_new_mail();
        if !news.is_empty() {
            // Issue #4: the system keeps its notifications (Windows, in its history): one for an
            // account kept online only names neither sender nor subject.
            let private = news.iter().any(|m| self.session.account(&m.key.account).is_some_and(|a| a.config.keeps_online()));
            let (title, body) = match news.as_slice() {
                _ if private => (
                    if news.len() == 1 { tl!("New message").to_string() } else { tf!("{n} new messages", n = news.len()) },
                    tl!("Open Quatrelle to read it.").to_string(),
                ),
                [m] if !self.session.prefs.notifying.mail_text => (m.from.display().to_string(), tl!("New message").to_string()),
                [m] => (m.from.display().to_string(), if m.subject.is_empty() { tl!("(no subject)").to_string() } else { m.subject.clone() }),
                many => {
                    let mut who: Vec<&str> = Vec::new();
                    for m in many.iter().rev() {
                        let n = m.from.display();
                        if !who.contains(&n) {
                            who.push(n);
                        }
                    }
                    let names = match who.as_slice() {
                        [a] => (*a).to_string(),
                        [a, b] => tf!("{a} and {b}", a = a, b = b),
                        [a, b, ..] => tf!("{a}, {b} and others", a = a, b = b),
                        [] => String::new(),
                    };
                    (tf!("{n} new messages", n = many.len()), tf!("From {names}", names = names))
                }
            };
            // Only the system notification and the title's unread count announce mail. No
            // RequestUserAttention: Windows keeps that highlight on the taskbar until focus returns.
            // Clicked, it shows the newest of them (issue #273). With the system's new mail sound
            // unless that's turned off (issue #308).
            let newest = news.iter().max_by_key(|m| m.date).map(|m| m.key.clone());
            self.services.notify_mail(&title, &body, newest, self.session.prefs.notify_sound);
            self.ui.mail_noted.extend(news.iter().map(|m| m.key.clone()));
            let excess = self.ui.mail_noted.len().saturating_sub(200);
            self.ui.mail_noted.drain(..excess);
        }
        // The new-mail notifications go once the mail they announced is read (here or
        // elsewhere), deleted or moved away: a dock counts the notifications left up.
        if !self.ui.mail_noted.is_empty() {
            let now = ctx.input(|i| i.time);
            if now - self.ui.mail_checked >= 1.0 {
                self.ui.mail_checked = now;
                if !self.session.still_unread(&self.ui.mail_noted) {
                    self.ui.mail_noted.clear();
                    self.services.withdraw_mail();
                }
            }
        }
        // Teams' new messages, as the engine decides. A window that gains the focus isn't put away
        // any more (a second launch shows it again too), unless the same pass put it away (its
        // close button clicked while another window had the focus).
        if self.ui.put_away && ctx.input(|i| i.events.contains(&egui::Event::WindowFocused(true)) && !i.viewport().close_requested()) {
            self.ui.put_away = false;
        }
        // Nobody looks at the open chat while the window is put away or minimized, nor while the
        // File page or a new conversation (closed or set aside first) is drawn in its place.
        conversations::new_chat_each_frame(&mut self.session, &mut self.ui.conversations);
        conversations::prepared_each_frame(&mut self.session, &mut self.ui.conversations);
        // Nor at its last messages while it is scrolled up.
        for service in quatrelle_engine::ChatService::ALL {
            conversations::say_end_shown(&mut self.session, &self.ui.conversations, service);
        }
        let away = self.ui.put_away || self.ui.backstage.is_some() || ctx.input(|i| i.viewport().minimized == Some(true));
        conversations::announce(&mut self.session, &mut *self.services, ctx, away || self.ui.conversations.new_chat.is_some());
        crate::panes::talk::threads::each_wake(&mut self.session, &mut self.ui.conversations);
        crate::panes::talk::announce(&mut self.session, &mut *self.services, ctx, away || self.ui.conversations.new_talk.is_some());
        let hidden = away || self.ui.conversations.new_webex.is_some();
        crate::panes::webex::announce(&mut self.session, &mut self.ui.conversations, &mut *self.services, ctx, hidden);
        crate::panes::talk::status::idle(&mut self.session, &mut self.ui, ctx);
        crate::panes::talk::members::each_wake(&mut self.session, &self.ui, ctx);
        crate::panes::talk::rules::each_wake(&mut self.session, &self.ui, ctx);
        crate::panes::talk::entering::each_wake(&mut self.session, &mut self.ui);
        crate::panes::talk::later::each_wake(&mut self.session, &mut self.ui);
        self.teams_pages();
        self.teams_files();
        if looking::waits(&self.ui.conversations) {
            ctx.request_repaint_after(looking::AGAIN);
        }
        self.sound_each_frame(ctx);
        let unread = self.session.inbox_unread();
        let view = match self.session.module {
            Module::Mail => view_title(&self.session),
            Module::Calendar => tl!("Calendar").to_string(),
            Module::People => tl!("People").to_string(),
            Module::Notes => tl!("Notes").to_string(),
            Module::Tasks => tl!("Tasks").to_string(),
            // Drawn with the module's panes.
            Module::Conversations | Module::Talk | Module::Webex => String::new(),
        };
        let base = tl!(&self.ui.title_base).to_string();
        let title = if self.session.view == quatrelle_engine::View::Empty {
            base.to_string()
        } else if unread > 0 {
            format!("({unread}) {view} – {base}")
        } else {
            format!("{view} – {base}")
        };
        // A folder's name is the server's: NUL taken out, as a subject's ([`crate::window_title`]).
        let title = crate::window_title(title);
        if title != self.ui.title_shown {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.ui.title_shown = title;
        }
        // The same count on Quatrelle's icon in a dock, there from the start.
        if self.ui.unread_told != Some(unread) {
            self.services.unread_count(unread);
            self.ui.unread_told = Some(unread);
        }
        // Quatrelle's icon in the notification area: there while closing the window leaves
        // Quatrelle running, and the envelope (its red dot) while mail that arrived is unread.
        // Clicked, the window comes back, on the Inbox for new mail, as Outlook's envelope does.
        let new = self.session.new_unread();
        let icon = TrayIcon {
            shown: self.session.prefs.keep_running || new > 0,
            new,
            tip: match new {
                0 => String::new(),
                1 => tl!("New message").to_string(),
                n => tf!("{n} new messages", n = n),
            },
            open: tl!("Open Quatrelle").to_string(),
            quit: tl!("Exit").to_string(),
        };
        if icon != self.ui.tray_shown {
            self.services.show_tray(&icon);
            self.ui.tray_shown = icon;
        }
        match self.services.take_tray_action() {
            Some(TrayAction::Open) => {
                if new > 0 {
                    self.run("mail.showNew", json!({}));
                }
                self.bring_forward(ctx);
            }
            Some(TrayAction::Quit) => {
                self.quit();
                ctx.request_repaint();
            }
            None => {}
        }
    }

    /// The main window back in front: shown again if it was closed into the notification area,
    /// out of the taskbar if minimized.
    pub(crate) fn bring_forward(&mut self, ctx: &egui::Context) {
        for c in [egui::ViewportCommand::Visible(true), egui::ViewportCommand::Minimized(false), egui::ViewportCommand::Focus] {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, c);
        }
        self.ui.focus_main = true;
        self.ui.put_away = false;
        ctx.request_repaint();
    }

    /// Close Quatrelle (File › Exit, the icon's Exit): what's being written is asked about first,
    /// as for any close, and the window doesn't stay in the notification area.
    pub fn quit(&mut self) {
        self.ui.quitting = true;
        self.ui.close_now = true;
    }

    pub(crate) fn act(&mut self, a: Action) {
        // What saves the open message or its files, its text alone here, is refused before
        // asking where: there'd be nothing to save there.
        if matches!(
            a,
            Action::SaveAttachment(_)
                | Action::SaveAttachments(_)
                | Action::SaveAll
                | Action::SaveMessage
                | Action::ExportPdf
                | Action::Print
                | Action::QuickPrint
                | Action::PrintAsPdf
        ) && let Some(why) = self.session.reading.as_ref().filter(|r| r.text_first).map(crate::reading::still_coming)
        {
            self.session.notice(why, true);
            return;
        }
        if matches!(
            a,
            Action::ExportPdf
                | Action::Print
                | Action::QuickPrint
                | Action::PrintPreview
                | Action::PrintAsPdf
                | Action::PrintItem(_)
                | Action::PrintItemAsPdf(_)
        ) {
            self.paper_for_pdfs();
        }
        match a {
            // Done to the message whose window asked; a dialog it opens shows there.
            Action::ForCompose(id, inner) => {
                if self.use_compose(id) {
                    let its_own =
                        matches!(*inner, Action::Dialog(ref d) if d.for_compose()) || matches!(*inner, Action::AttachItem(_) | Action::CloudBrowse);
                    self.act(*inner);
                    if its_own {
                        self.ui.dialog_for = Some(id);
                    }
                }
            }
            Action::SendConfirmed => self.ui.send_confirmed = self.session.compose.as_ref().map(|c| c.id),
            Action::Quit => self.quit(),
            Action::CloseAnyway => {
                // A draft kept now that comes back unsaved stops the close (`frame/closing.rs`).
                self.ui.returned_at_close.get_or_insert(self.session.drafts_returned);
                // The question answered was of the messages being written: no draft keeps a voice
                // message, so what closing would lose of them is still said.
                if !self.ui.voices_told && self.ask_about_lost(true) {
                    // Its answer comes back here.
                } else if self.ask_about_update() {
                    // What becomes of an update is still said before Quatrelle goes; its answer closes
                    // (and Cancel there leaves the next close asking everything again).
                    self.ask_update_on_close();
                } else {
                    self.ui.closing_anyway = true;
                    self.ui.close_now = true;
                }
            }
            // Committed only once nothing stops the close (`frame.rs`): a message being written can
            // still be kept, and Cancel there leaves Quatrelle as it was.
            Action::RestartToUpdate => {
                if self.ui.update.ready().is_some() {
                    self.ui.restart_wanted = true;
                    self.ui.update_answered = true;
                    self.ui.close_now = true;
                }
            }
            Action::UpdateNow(page) => self.update_now(page),
            Action::UpdateOnClose(install) => {
                if !install {
                    self.services.keep_update_for_later();
                }
                self.ui.update_answered = true;
                self.ui.closing_anyway = true;
                self.ui.close_now = true;
            }
            Action::Run(id @ ("attachment.preview" | "message.headers"), p) => match self.session.run(id, &p) {
                Ok(v) => self.ui.dialog = Some(Dialog::preview(&v, &self.session.clock)),
                Err(e) => self.session.notice(e.to_string(), true),
            },
            // A message's source in its window, brought to the front (asked for again while open).
            Action::Run("message.source", p) => match self.session.run("message.source", &p) {
                Ok(v) => self.ui.raise_source = v.get("key").and_then(Value::as_str).and_then(MessageKey::from_id),
                Err(e) => self.session.notice(e.to_string(), true),
            },
            // A task made from a message (⋯ › Create task): made, then shown in Tasks.
            Action::TaskFromMessage(p) => match self.session.run("task.create", &p) {
                Ok(v) => {
                    if let Some(uid) = v.get("uid").and_then(Value::as_str) {
                        self.session.module = quatrelle_engine::Module::Tasks;
                        self.ui.tasks.selected = Some(uid.to_string());
                    }
                }
                Err(e) => self.session.notice(e.to_string(), true),
            },
            // An appointment dragged somewhere: said where, with the way back.
            Action::Run("event.move", p) => match self.session.run("event.move", &p) {
                Ok(v) => self.moved_event(&v),
                Err(e) => self.session.notice(e.to_string(), true),
            },
            // What the conversation's box asked for and the engine refused: a message or an edit
            // goes back in the box, why said under it in the interface's language (not a notice).
            Action::Run(
                id @ ("teams.send" | "teams.edit" | "teams.retry" | "teams.discard" | "teams.create" | "webex.send" | "webex.edit" | "webex.retry"
                | "webex.discard" | "webex.startWith"),
                p,
            ) => self.box_asks(id, &p),
            // As Teams': what Talk's box asked for and the engine refused goes back in the box, the
            // files and the time it was to go with it.
            Action::Run(
                id @ ("talk.send" | "talk.sendFiles" | "talk.schedule" | "talk.startThread" | "talk.attach" | "talk.retry" | "talk.discard"
                | "talk.startWith"),
                p,
            ) => {
                if let Err(e) = self.session.run(id, &p) {
                    log::info!("{id}: {e}");
                    conversations::refused(&mut self.ui.conversations, self.session.talk_chats.open.as_deref(), id, &p, &e);
                    // Its box may have closed since Enter.
                    let what = match id {
                        "talk.send" | "talk.startThread" => tl!("This message couldn't be sent"),
                        "talk.sendFiles" | "talk.attach" => tl!("These files couldn't be shared"),
                        "talk.schedule" => tl!("This message couldn't be scheduled"),
                        _ => "",
                    };
                    let of = |k: &str| p.get(k).and_then(Value::as_str);
                    if let Some(chat) = of("chat").filter(|_| !what.is_empty()) {
                        self.say_if_away(chat, of("thread"), what);
                    }
                }
            }
            // What the window of a conversation's people asked for and the engine refused is said
            // in it: it stays open.
            Action::Run(id @ ("talk.people" | "talk.members" | "talk.addPeople" | "talk.removePerson" | "talk.setModerator"), p)
                if matches!(self.ui.dialog, Some(Dialog::TalkMembers(_))) =>
            {
                match self.session.run(id, &p) {
                    Err(quatrelle_engine::CmdError::Params(why)) if why == quatrelle_engine::TALK_SEARCH_AGAIN => {
                        self.refused(tl!("Search for these people again"));
                    }
                    Err(e) => self.refused(&e.to_string()),
                    Ok(_) => {}
                }
            }
            // A poll made, voted in or ended, a setting, a scheduled message changed, a conversation
            // joined, and refused: said in its window, else as a notice (also when it isn't possible
            // now, which other buttons only log).
            Action::Run(
                id @ ("talk.createPoll" | "talk.vote" | "talk.closePoll" | "talk.configure" | "talk.reschedule" | "talk.unschedule"
                | "talk.openRooms" | "talk.joinRoom" | "talk.note" | "talk.renameThread" | "talk.notifyThread"),
                mut p,
            ) => {
                let ran = self.session.run(id, &p);
                // A conversation's password may be among them: wiped once read.
                crate::wipe_strings(&mut p);
                match ran {
                    Err(
                        quatrelle_engine::CmdError::Disabled(why) | quatrelle_engine::CmdError::Params(why) | quatrelle_engine::CmdError::Failed(why),
                    ) => {
                        self.refused(&why);
                    }
                    Err(e) => self.refused(&e.to_string()),
                    Ok(_) => {}
                }
            }
            // A Teams page asked for opens at once (no frame may follow before the next input).
            Action::Run(id @ ("teams.openInTeams" | "teams.reopenSignIn" | "teams.call" | "teams.newInTeams"), p) => {
                self.run(id, p);
                self.teams_pages();
            }
            // A private reply (Teams) to someone no chat of two is listed with: the new
            // conversation's pane opens with them and the quote. Nothing is made yet.
            Action::Run("teams.replyPrivately", p) => match self.session.run("teams.replyPrivately", &p) {
                Ok(v) => conversations::begin_private_chat(&self.session, &mut self.ui.conversations, &v),
                Err(e) => log::info!("teams.replyPrivately: {e}"),
            },
            Action::ChatPick(p) => {
                if let Some(next) = conversations::picked(&mut self.ui.conversations, &mut self.session, p) {
                    self.act(next);
                }
            }
            Action::Teams(a) => self.teams_act(a),
            Action::Sound(a) => self.sound_act(a),
            Action::Run(id, p) => {
                // A Search Folder isn't a search typed in: the box is left empty.
                if matches!(id, "search.clear" | "searchFolder.open") {
                    self.ui.search_text.clear();
                }
                // An appointment deleted: nothing selected in the calendar any more.
                if matches!(id, "event.delete" | "event.removeCancelled") {
                    self.ui.cal_pick = None;
                }
                let thread = matches!(id, "talk.openThread" | "talk.closeThread").then(|| p.clone());
                self.run(id, p);
                if let Some(p) = thread {
                    crate::panes::talk::threads::ran(&self.session, &mut self.ui.conversations, id, &p);
                }
                // Opened from behind a new conversation (the list, a search, a reminder, a
                // notification): it takes the pane's place.
                if matches!(id, "talk.open" | "talk.openAt" | "talk.openHit" | "talk.openThread") {
                    conversations::new_chat::leave_talk(&mut self.ui.conversations);
                }
                if id == "webex.open" {
                    conversations::new_chat::leave_webex(&mut self.ui.conversations);
                }
                if super::keys::moves_focus(id) {
                    self.ui.scroll_to_focus = true;
                }
            }
            // As the mail list opens one: to the Mail module, so a message opened from the
            // Tasks module or the To-Do bar is shown there, not left in the module it came from.
            Action::Open(k) => {
                self.session.module = quatrelle_engine::Module::Mail;
                self.session.open_any(&k);
            }
            Action::OpenAlone(k) => {
                self.session.module = quatrelle_engine::Module::Mail;
                self.session.open_alone(&k);
            }
            // Opened here, it's the main window's (or the message in the reading pane's), whatever
            // window a dialog before it was for: a question for one message must never be
            // answered for another.
            Action::Dialog(d) => {
                let d = match d {
                    Dialog::Contact(f) => Dialog::Contact(f.with_server_photo(&self.session)),
                    d => d,
                };
                // A contact's form has a window of its own, the main window's dialog left as it is.
                if let Some(d) = self.window_of_its_own(d) {
                    self.ui.dialog_for = None;
                    self.dialog_over_its_list(d);
                }
            }
            Action::DeleteMail { for_good } => self.delete_mail(for_good),
            Action::DeleteAsked(asked) => self.delete_asked(&asked),
            Action::DeleteRow(key) => self.delete_row(&key),
            Action::Refuse(why) => self.session.notice(why, true),
            Action::FocusSearch if self.session.module == Module::Talk => self.ui.talk_search.focus = true,
            Action::FocusSearch => self.ui.focus_search = true,
            Action::FindInMessage => self.ui.find.pane.open(),
            Action::NewNote => match self.session.run("note.create", &json!({})) {
                Ok(v) => {
                    if let Some(note) = v.get("uid").and_then(Value::as_str).and_then(|uid| self.session.note(uid)) {
                        self.ui.notes_query.clear();
                        notes::open(&mut self.ui, note);
                    }
                }
                Err(e) => self.session.notice(e.to_string(), true),
            },
            Action::NewTask { subject, list } => {
                let mut p = json!({"subject": subject});
                if let Some(l) = list {
                    p["list"] = json!(l);
                }
                match self.session.run("task.create", &p) {
                    Ok(v) => {
                        if let Some(uid) = v.get("uid").and_then(Value::as_str) {
                            self.ui.tasks.selected = Some(uid.to_string());
                        }
                    }
                    Err(e) => self.session.notice(e.to_string(), true),
                }
            }
            Action::OpenTask(uid) if self.task_window(&uid) => {}
            Action::TaskWindow(uid) => {
                self.task_window(&uid);
            }
            Action::PersonWindow { uid, people } => self.person_window(uid, people),
            Action::OpenTask(uid) => {
                self.session.module = Module::Tasks;
                self.ui.tasks.query.clear();
                self.ui.tasks.selected = Some(uid.clone());
                self.ui.focus_main = true;
            }
            Action::OpenPerson { uid, cards } => {
                self.session.module = Module::People;
                self.ui.people_query.clear();
                self.ui.people_book = None;
                self.ui.person = Some(uid.clone());
                self.run("contacts.view", json!({"view": if cards { "cards" } else { "people" }}));
                self.ui.focus_main = true;
            }
            Action::Search(q) => {
                self.ui.search_text = q.clone();
                self.ui.tab = RibbonTab::Search;
                self.run("search.run", json!({"query": q, "scope": "all", "index": SEARCH_INDEX_BUDGET}));
            }
            Action::FocusMain => self.ui.focus_main = true,
            Action::Backstage(p) => self.ui.backstage = Some(backstage::Backstage::new(p)),
            card @ (Action::WebexOptions | Action::TeamsOptions) => {
                // A section each.
                let section = if matches!(card, Action::WebexOptions) { "webex" } else { "teams" };
                self.ui.backstage = Some(backstage::Backstage::at(backstage::Page::Options, section));
                self.ui.teams_scroll.set(section == "teams");
                // Asked from an appointment's window: Options is behind it.
                self.ui.focus_main = true;
            }
            Action::NotificationsOptions => {
                self.ui.backstage = Some(backstage::Backstage::at(backstage::Page::Options, "notifications"));
                self.ui.focus_main = true;
            }
            Action::TryNotification => {
                self.services.notify(tl!("Quatrelle"), tl!("This is what a notification from Quatrelle looks like."));
            }
            Action::NextcloudInfo(account) => {
                let mut b = backstage::Backstage::at(backstage::Page::Info, "nextcloud");
                b.account = Some(account);
                self.ui.backstage = Some(b);
                // Asked from an appointment's window: File is behind it.
                self.ui.focus_main = true;
            }
            Action::InWindow(key, inner) => self.act_in_window(key, *inner),
            Action::StepWindow(key, by) => self.step_window(&key, by),
            Action::PickAccountDataFile => {
                if let Some(path) = self.file_answer_one(FileAsk::DataFile, Action::PickAccountDataFile)
                    && let Some(dialogs::Dialog::AddAccount(f)) = self.ui.dialog.as_mut()
                {
                    f.pst = path.to_string_lossy().into_owned();
                }
            }
            Action::OpenDataFile => {
                if let Some(path) = self.file_answer_one(FileAsk::DataFile, Action::OpenDataFile) {
                    match self.session.run("account.importPst", &json!({"path": path.to_string_lossy()})) {
                        Ok(_) => {
                            self.ui.backstage = None;
                            self.session.notice(tf!("Opening {file}…", file = path.file_name().unwrap_or_default().to_string_lossy()), false);
                        }
                        Err(e) => self.session.notice(e.to_string(), true),
                    }
                }
            }
            Action::NewDataFile => self.new_data_file(),
            Action::ResumeImport(account) => self.resume_import(account),
            Action::ExportDataFile(account) => self.export_data_file(account, false),
            Action::AddToDataFile(account) => self.export_data_file(account, true),
            Action::ExportRules => {
                if let Some(path) = self.file_answer_one(FileAsk::Save("Quatrelle rules.json".into()), Action::ExportRules) {
                    match self.session.run("rules.export", &json!({"path": path.to_string_lossy()})) {
                        Ok(v) => {
                            let n = v.get("rules").and_then(Value::as_u64).unwrap_or(0);
                            let file = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                            self.session.notice(tf!("Rules saved in {file}: {n}", n = n, file = file), false);
                        }
                        Err(e) => self.session.notice(e.to_string(), true),
                    }
                }
            }
            // The browser's picker answers later (with the file's bytes).
            Action::ImportCertificate(account) if self.services.pick_later(&format!("certificate:{account}")) => {}
            Action::ImportCertificate(account) => {
                if let Some(path) = self.file_answer_one(FileAsk::Certificate, Action::ImportCertificate(account.clone())) {
                    self.ui.dialog = Some(Dialog::Certificate {
                        account,
                        path: path.to_string_lossy().into_owned(),
                        data: None,
                        password: quatrelle_engine::model::Secret::field(),
                    });
                }
            }
            Action::UnlockCertificate(account) => {
                self.ui.dialog =
                    Some(Dialog::Certificate { account, path: String::new(), data: None, password: quatrelle_engine::model::Secret::field() });
            }
            Action::Pgp(ask) => self.pgp_ask(ask),
            Action::UseSmartCard(account) => {
                let module = self.session.card_search().modules.first().cloned().unwrap_or_default();
                self.ui.dialog = Some(Dialog::SmartCard { account, module, pin: quatrelle_engine::model::Secret::field() });
            }
            Action::ImportRules => {
                if let Some(path) = self.file_answer_one(FileAsk::Rules, Action::ImportRules) {
                    match self.session.run("rules.import", &json!({"path": path.to_string_lossy()})) {
                        Ok(v) => {
                            let n = v.get("added").and_then(Value::as_u64).unwrap_or(0);
                            let off = v.get("turnedOff").and_then(Value::as_u64).unwrap_or(0);
                            let text = if off > 0 {
                                tf!("Rules imported: {n} ({off} turned off, as their account isn't on this computer)", n = n, off = off)
                            } else {
                                tf!("Rules imported: {n}", n = n)
                            };
                            self.session.notice(text, false);
                        }
                        Err(e) => self.session.notice(e.to_string(), true),
                    }
                }
            }
            Action::OpenFolder(path) => {
                if let Err(e) = self.services.open_path(&path) {
                    self.session.notice(e, true);
                }
            }
            Action::MoveDataFolder => {
                if let Some(to) = self.file_answer_one(FileAsk::Folder, Action::MoveDataFolder) {
                    match self.services.move_data_folder(Some(&to)) {
                        Ok(Some(target)) if self.ui.data_folder.as_ref().is_some_and(|(d, _)| *d == target) => {
                            self.ui.pending_move = None;
                        }
                        Ok(target) => {
                            self.ui.pending_move = target;
                            self.session.notice(tl!("Your mail moves there the next time Quatrelle starts.").to_string(), false);
                        }
                        Err(e) => self.session.notice(e, true),
                    }
                }
            }
            Action::CancelDataMove => {
                if let Err(e) = self.services.move_data_folder(None) {
                    self.session.notice(e, true);
                }
                self.ui.pending_move = None;
            }
            // What's done with the open message's files (`actions/attachments.rs`).
            a @ (Action::DragOut(_)
            | Action::OpenInCraft(..)
            | Action::SaveAttachment(_)
            | Action::OpenAttachment(_)
            | Action::OpenAttachmentNow(_)
            | Action::OpenComposeAttachment(_)
            | Action::OpenComposeAttachmentNow(_)
            | Action::OpenAttachedMessage(_)
            | Action::OpenLooseAttachment { .. }
            | Action::SaveLooseAttachment { .. }
            | Action::SaveLoose(_)
            | Action::ShowAttachedPictures { .. }
            | Action::SaveAll
            | Action::SaveAttachments(_)) => self.attachment_act(a),
            Action::ForEvent(w, id, p) => self.for_event(w, id, p),
            Action::ForItem(w, a) => self.for_item(w, *a),
            Action::ForWebex(w, p) => self.for_webex(w, p),
            Action::ForTeamsMeeting(w, p) => self.for_teams_meeting(w, p),
            Action::ForTalk(w, p) => self.for_talk(w, p),
            Action::DialogOk => self.dialog_ok(),
            Action::SaveWithDomain(domain, mut settings) => match self.session.run("account.trustDomain", &domain) {
                Ok(_) => {
                    if let Some(Dialog::EditAccount(f)) = self.ui.dialog.as_mut() {
                        f.trust_add.clear();
                    }
                    self.act(Action::Submit("account.update", settings));
                }
                Err(e) => {
                    crate::wipe_strings(&mut settings);
                    self.refused(&e.to_string());
                }
            },
            // A contact changed or deleted elsewhere since its form opened: said, not put back.
            Action::Submit("contact.update", _) if self.contact_dialog_moved_on() => {}
            Action::Submit(id @ ("event.update" | "event.respond" | "event.delete"), p) if self.event_dialog_held(id, &p) => {}
            // The params may carry what was typed (the account's password): wiped once read.
            Action::Submit(id, mut p) => {
                self.submit(id, &p);
                crate::wipe_strings(&mut p);
            }
            Action::SetDark(d) => self.ui.dark = d,
            Action::ShowFormatted(key, on) => self.ui.shown_as.set(&key, on, self.session.prefs.show_html),
            Action::ShowMarkdown(key, on) => self.ui.shown_as.set_markdown(&key, on),
            Action::SetSystemAccent(on) => self.ui.system_accent = on,
            Action::SetLanguage(l) => self.ui.language = l,
            Action::OpenUrl(url) => self.open_link(&url),
            Action::OpenWebexApp(link) => self.open_webex_app(&link),
            Action::OpenMeeting(url) => self.open_meeting(&url),
            Action::OpenItemFile(f) => self.item_file(f, true, false),
            Action::OpenItemFileNow(f) => self.item_file(f, true, true),
            Action::SaveItemFile(f) => self.item_file(f, false, false),
            Action::MakeMeetingProfile => self.make_meeting_profile(),
            Action::OpenShare(link) => self.open_share(&link),
            Action::AddFile(path) => self.add_file(&path),
            Action::SignInAgain(id) => self.sign_in_again(&id),
            Action::Print | Action::QuickPrint | Action::PrintAsPdf | Action::ExportPdf if self.services.downloads() => {
                let name = format!("{}.pdf", self.message_file_name());
                match self.session.message_pdf() {
                    Ok(b) => self.services.download(&name, &b),
                    Err(e) => return self.session.notice(e.to_string(), true),
                }
                // No print window in the browser: printed from its PDF viewer.
                if !matches!(a, Action::ExportPdf) {
                    self.session.notice(tl!("Downloaded as a PDF: print it from the viewer"), false);
                }
            }
            Action::SaveMessage if self.services.downloads() => {
                let name = format!("{}.eml", self.message_file_name());
                match self.session.message_source() {
                    Ok(b) => self.services.download(&name, &b),
                    Err(e) => self.session.notice(e.to_string(), true),
                }
            }
            Action::InsertPicture if self.services.pick_later("picture") => {}
            Action::AttachFiles if self.services.pick_later("attach") => {}
            // The browser's picker answers later (with the file's bytes).
            Action::ContactPicture if !matches!(self.ui.dialog, Some(Dialog::Contact(_))) => {}
            Action::ContactPicture if self.services.pick_later("contact-picture") => {}
            // The system's print window, else the PDF opened in the viewer (`file_dialogs/printing.rs`).
            Action::Print => self.print(),
            Action::QuickPrint => self.quick_print(),
            Action::PrintPreview => self.print_preview(),
            Action::PrintAsPdf => self.print_as_pdf(),
            // Calendar, People and Tasks (`file_dialogs/printing.rs`).
            Action::PrintAsk => self.print_ask(),
            Action::PrintItem(what) => self.print_item(what),
            Action::PrintItemAsPdf(what) => self.print_item_as_pdf(what),
            Action::ExportPdf | Action::SaveMessage => {
                let pdf = matches!(a, Action::ExportPdf);
                let (ext, id) = if pdf { ("pdf", "message.exportPdf") } else { ("eml", "message.saveAs") };
                let again = if pdf { Action::ExportPdf } else { Action::SaveMessage };
                if let Some(path) = self.file_answer_one(FileAsk::Save(format!("{}.{ext}", self.message_file_name())), again) {
                    match self.session.run(id, &json!({"path": path.to_string_lossy()})) {
                        Ok(_) => self.session.notice(tf!("Saved {path}", path = path.display()), false),
                        Err(e) => self.session.notice(e.to_string(), true),
                    }
                }
            }
            Action::SaveSelected => {
                let keys = if self.session.selection.is_empty() {
                    self.session.reading.iter().map(|r| r.key.clone()).collect()
                } else {
                    self.session.own_messages()
                };
                self.save_messages(keys);
            }
            Action::SaveMessages(keys) => self.save_messages(keys),
            Action::EditSignature { account, insert } => {
                self.ui.dialog = Some(Dialog::Signature(Box::new(dialogs::SignatureForm::new(&self.session, &account, insert))));
            }
            Action::Templates { new, text } => {
                self.ui.dialog = Some(Dialog::Templates(Box::new(dialogs::TemplatesForm::new(&self.session, new, text.map(|t| *t)))));
            }
            Action::SaveTemplate { params, then } => self.save_template(&params, then),
            Action::InsertSignature => {
                let r = self.session.run("compose.insertSignature", &json!({"at": self.picture_at()}));
                match r {
                    Ok(v) => {
                        // The cursor after it.
                        let end = v.get("end").and_then(serde_json::Value::as_u64).and_then(|e| usize::try_from(e).ok()).unwrap_or(0);
                        if let Some(ed) = self.ui.editor.as_mut() {
                            ed.refocus = Some(end..end);
                        }
                    }
                    Err(e) => self.session.notice(e.to_string(), true),
                }
            }
            Action::SignaturePicture => {
                for p in self.file_answer(FileAsk::Pictures, Action::SignaturePicture).unwrap_or_default() {
                    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "picture.png".into());
                    let mime = quatrelle_engine::mime::mime_from_name(&name);
                    let data = match std::fs::metadata(&p) {
                        Ok(m) if m.len() > 500 * 1024 => {
                            self.session.notice(format!("{name}: a signature picture is 500 KB at most"), true);
                            continue;
                        }
                        _ => std::fs::read(&p),
                    };
                    let (Ok(data), true) = (data, mime.starts_with("image/")) else {
                        self.session.notice(format!("{name} isn't a picture that can be read"), true);
                        continue;
                    };
                    let cid = self.session.new_cid();
                    if let Some(Dialog::Signature(f)) = self.ui.dialog.as_mut() {
                        let at = f.compose.body.chars().count();
                        f.compose.inline.push(quatrelle_engine::mime::InlinePicture { cid: cid.clone(), name, mime: mime.to_string(), data });
                        quatrelle_engine::cmd::insert_picture_at(&mut f.compose, at, &cid, None);
                    }
                }
            }
            Action::InsertPicture => {
                for p in self.file_answer(FileAsk::Pictures, Action::InsertPicture).unwrap_or_default() {
                    let size = rich_edit::own_size_of(&p);
                    self.insert_picture(json!({"path": p.to_string_lossy()}), size);
                }
            }
            Action::ContactPicture => {
                if let Some(p) = self.file_answer_one(FileAsk::Pictures, Action::ContactPicture) {
                    // Read and decoded off the window's thread; larger than a picture is read,
                    // or not read at all, is refused as it's decoded.
                    self.contact_picture_file(p, None);
                }
            }
            Action::PastePicture => {
                // Formatted text that came with a picture (from Word or a web page) was pasted
                // as text.
                let text = rich_edit::clipboard_html_once().0.is_some_and(|h| !quatrelle_engine::mime::pasted_html(&h).0.trim().is_empty());
                if !text && let Some(png) = self.services.clipboard_picture() {
                    let size = rich_edit::own_size(&png);
                    self.insert_picture(json!({"name": "pasted.png", "data": png}), size);
                    if let Some(ed) = self.ui.editor.as_mut() {
                        ed.pastes.unpasted = None;
                    }
                } else if self.ui.editor.as_ref().is_some_and(|ed| ed.pastes.unpasted.is_some()) {
                    // The text pasted with it goes in instead (next frame), as text.
                    log::info!("paste into the message: no picture to read off the clipboard: the text pasted goes in instead");
                }
            }
            Action::PasteImage(png) => {
                let size = rich_edit::own_size(&png);
                self.insert_picture(json!({"name": "pasted.png", "data": png}), size);
            }
            // Read at the start of the next frame, which has the context the fonts belong to.
            Action::LoadTypeface(name) => self.ui.load_typefaces.push(name),
            Action::AttachItem(kind) => {
                if let Some(c) = &self.session.compose {
                    self.ui.dialog = Some(Dialog::attach_item(&self.session, c, kind));
                }
            }
            Action::CloudBrowse => self.cloud_browse(),
            Action::AttachFiles => {
                let paths = self.file_answer(FileAsk::Attach, Action::AttachFiles).unwrap_or_default();
                self.attach_or_offer(paths);
            }
            Action::AttachPaths(paths) => self.attach_or_offer(paths),
            Action::LinkRights(link) => self.link_rights(link),
        }
    }

    /// An account just added (issue #466: the window closed and nothing said so): a notice says
    /// it's there, and its Inbox opens, its mail coming in. Added from the File page, that page
    /// shows it.
    fn account_added(&mut self, account: &str) {
        let Some(config) = self.session.account(account).map(|a| a.config.clone()) else { return };
        self.session.notice(tf!("Account added: {address}", address = config.email), false);
        if let Some(page) = self.ui.backstage.as_mut() {
            page.account = Some(account.to_string());
        }
        self.run("view.module", json!({"name": "mail"}));
        self.session.open_view(quatrelle_engine::View::Folder { account: account.to_string(), folder: "INBOX".into() });
    }

    /// An appointment was moved (`event.move`'s answer): where to, and that Undo puts it back.
    pub(super) fn moved_event(&mut self, v: &Value) {
        let Some(start) = v.get("start").and_then(Value::as_i64) else { return };
        let all_day = v.get("allDay").and_then(Value::as_bool).unwrap_or(false);
        // An all-day event's start is a UTC midnight; a timed one's a moment, said locally.
        let when = if all_day {
            calendar::long_date(start.div_euclid(86_400))
        } else {
            let day = self.session.clock.local(start).div_euclid(86_400);
            format!("{} {}", calendar::long_date(day), calendar::hm(start, &self.session))
        };
        self.session.notice(tf!("Moved to {when}. Ctrl+Z puts it back.", when = when), false);
    }

    /// What a submit its command refused says: on the dialog's own error line, or as a notice when
    /// it has none (Select Names, a question) or none is open. Never dropped.
    fn refused(&mut self, error: &str) {
        // Quatrelle's own wording in the catalogs, a server's text as it came.
        let said = crate::i18n::error(error.trim_start_matches("bad parameters: "));
        let shown = self.ui.dialog.as_mut().is_some_and(|d| d.set_error(said.clone()));
        if !shown {
            self.session.notice(said, true);
        }
    }

    pub(crate) fn sign_in_again(&mut self, id: &str) {
        let Some((config, status)) = self.session.account(id).map(|a| (a.config.clone(), a.status.clone())) else { return };
        // Waiting for a yes to another domain: the question again (it was closed, or answered late).
        if let SyncStatus::NeedsTrust { site } = &status {
            self.ui.dialog = Some(Dialog::trust_domain(id, site));
            return;
        }
        // Signed in with this computer's session: nothing to type, it's tried again.
        if config.signs_in_with_session() {
            return self.run("mail.sync", json!({}));
        }
        // Microsoft took the sign-in but won't open the mailbox: say why, and what helps.
        if let SyncStatus::Error { error } = &status
            && error.starts_with(quatrelle_engine::model::MICROSOFT_IMAP_CLOSED)
        {
            self.ui.dialog =
                Some(Dialog::MailboxClosed { account: id.to_string(), email: config.email.clone(), error: error.clone(), sending: false });
            return;
        }
        // A Microsoft account with a password, which Microsoft refuses: Sign in with Microsoft.
        if config.oauth.is_some()
            || quatrelle_engine::model::microsoft_password_account(&config)
                && quatrelle_engine::model::microsoft_sign_in_possible(&config, &self.session.oauth_available)
        {
            self.run("account.signIn", json!({"account": id}));
        } else {
            self.ui.dialog = Some(Dialog::password(&config));
        }
    }

    /// Follow a link from a message: only web pages and mail addresses, never local files or
    /// other schemes. A web address its cleaning took to another host (out of a wrapper) opens
    /// only if a browser may be handed it ([`launchable_link`]): nothing looked at it as the
    /// message wrote it. One on the host written (as written, or its tracking left out) goes as it
    /// always did.
    ///
    /// [`launchable_link`]: quatrelle_engine::model::ical::launchable_link
    pub(crate) fn open_link(&mut self, url: &str) {
        // Where it really goes, without what says who clicked (File › Options › Safety).
        let cleaned = if self.session.prefs.clean_links { quatrelle_engine::mime::clean_link(url) } else { url.to_string() };
        let u = cleaned.trim();
        let lower = u.to_ascii_lowercase();
        if quatrelle_engine::model::mailto::is_mailto(u) {
            // A new message as the link writes it (RFC 6068): its subject too, which a list's
            // unsubscribe address often needs ("?subject=unsubscribe").
            self.run("mail.mailto", json!({"url": u}));
        } else if let Some(share) = quatrelle_engine::mime::share_link(u) {
            // A network share: opened once the user says so, unless its server is trusted (one on
            // a stranger's server can ask for their sign-in).
            let Some((server, path)) = quatrelle_engine::mime::share_parts(&share) else { return };
            if self.session.prefs.trusted_share_servers.contains(&server) {
                self.open_share(&share);
            } else {
                self.ui.dialog = Some(Dialog::OpenShare { link: share, server, path, always: false });
            }
        } else if (lower.starts_with("https://") || lower.starts_with("http://"))
            && !cleaned_on_written_host(u, url)
            && !quatrelle_engine::model::ical::launchable_link(u)
        {
            self.session.notice(tf!("Links like {link} aren't opened", link = widgets::shorten(u, 40)), true);
        } else if lower.starts_with("https://") || lower.starts_with("http://") {
            if let Err(e) = self.services.open_url(u) {
                self.session.notice(tf!("The link couldn't be opened: {error}", error = e), true);
            }
        } else {
            self.session.notice(tf!("Links like {link} aren't opened", link = widgets::shorten(u, 40)), true);
        }
    }

    /// Open a network share (`file://server/share/…`) the way the system does.
    pub(crate) fn open_share(&mut self, link: &str) {
        if let Err(e) = self.services.open_url(link) {
            self.session.notice(tf!("The share couldn't be opened: {error}", error = e), true);
        }
    }

    /// A file name for the open message (its subject, made safe).
    /// Messages (those selected, else the open one) as `.eml` files: one where the user says,
    /// several in a folder chosen, each under its subject; in the browser, each downloaded.
    fn save_messages(&mut self, keys: Vec<MessageKey>) {
        let ids: Vec<String> = keys.iter().map(MessageKey::to_id).collect();
        let saved = if self.services.downloads() {
            let mut n = 0usize;
            for k in &keys {
                if let Some(raw) = self.session.source_of(k) {
                    self.services.download(&self.session.message_file(k, "eml"), &raw);
                    n += 1;
                }
            }
            Ok(json!({"saved": vec![Value::Null; n], "missing": keys.len() - n}))
        } else if let [k] = keys.as_slice() {
            let ask = FileAsk::Save(self.session.message_file(k, "eml"));
            let Some(path) = self.file_answer_one(ask, Action::SaveMessages(keys.clone())) else { return };
            self.session.run("messages.saveAs", &json!({"keys": ids, "path": path.to_string_lossy()})).inspect(|_| {
                self.session.notice(tf!("Saved {path}", path = path.display()), false);
            })
        } else {
            if keys.is_empty() {
                return;
            }
            let Some(dir) = self.file_answer_one(FileAsk::Folder, Action::SaveMessages(keys.clone())) else { return };
            self.session.run("messages.saveAs", &json!({"keys": ids, "dir": dir.to_string_lossy()})).inspect(|v| {
                let n = v.get("saved").and_then(Value::as_array).map_or(0, Vec::len);
                self.session.notice(tf!("Saved {n} messages in {folder}", n = n, folder = dir.display()), false);
            })
        };
        match saved {
            Ok(v) => {
                let missing = v.get("missing").and_then(Value::as_u64).unwrap_or(0);
                if missing > 0 {
                    self.session.notice(tf!("{n} not saved: not on this computer yet", n = missing), true);
                }
            }
            Err(e) => self.session.notice(e.to_string(), true),
        }
    }

    pub(crate) fn message_file_name(&self) -> String {
        let subject = self.session.reading.as_ref().and_then(|r| r.parsed.as_ref()).map(|p| p.subject.clone()).unwrap_or_default();
        let name = quatrelle_engine::mime::title_filename(if subject.trim().is_empty() { "message" } else { &subject });
        name.chars().take(80).collect()
    }
}

/// Whether `cleaned`, what cleaning made of the link `written` (File › Options › Safety), is on
/// the host written: the address itself, untouched, or both hosts read and the same (whatever
/// their capitals). A host that can't be read, on either side (a `\` in the address, say), isn't
/// the same: what the address carries is checked before it's opened. The mail's links and a
/// conversation's go by this one rule.
pub(crate) fn cleaned_on_written_host(cleaned: &str, written: &str) -> bool {
    let host = |s: &str| quatrelle_engine::model::addr::trust::url_host(s).map(|h| h.to_ascii_lowercase());
    cleaned == written.trim() || matches!((host(cleaned), host(written)), (Some(x), Some(y)) if x == y)
}
