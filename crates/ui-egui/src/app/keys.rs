// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Keyboard shortcuts, Outlook's and the user's own, dispatched to commands.

use crate::*;

mod anywhere;
pub(crate) mod key_tips;
pub(crate) mod keymap;
pub(crate) mod panes;
mod text_menu;

use keymap::Bound;

pub(crate) use anywhere::{advanced_search_asked, people_box_drawn};
pub(crate) use text_menu::{own_menu, text_box_menu};
pub use text_menu::{picked_input, plain_paste_input};
pub(crate) use text_menu::{take_menu_pasted, take_plain_pasted};

impl MailApp {
    pub(crate) fn shortcuts(&mut self, ctx: &egui::Context) {
        let f10 = self.ui.keymap.key("F10").is_some() || self.ui.keymap.in_pair("F10");
        key_tips::prepare(ctx, f10, self.ui.tokens);
        self.ui.peek.keys(ctx, self.ui.dialog.is_none() && self.ui.backstage.is_none());
        // A message's text had the keyboard last frame (it says so again while it keeps it).
        let text_keys = std::mem::take(&mut self.ui.text_selection.keys);
        if self.ui.backstage.is_none() {
            self.ui.backstage_typing = false;
            crate::backstage::forget_teams_sign_out(ctx);
            crate::backstage::forget_webex_question(ctx);
        }
        if self.ui.dialog.is_some() {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                // Escape on the question about another domain is a no: the safe answer.
                if let Some(Dialog::TrustDomain { account, site }) = &self.ui.dialog {
                    let refusal = json!({"account": account, "domain": site});
                    self.run("account.refuseDomain", refusal);
                }
                // On the question about purging, Escape keeps everything and stays in the list
                // (the dialog's own pass answers it); from the list, it closes it.
                if matches!(&self.ui.dialog, Some(Dialog::Recover(f)) if f.confirming.is_some()) {
                    return;
                }
                if matches!(&self.ui.dialog, Some(Dialog::Recover(_))) {
                    self.run("folder.recoverClose", json!({}));
                }
                // The people of a conversation, its settings, its messages to be sent later, the open
                // ones: Escape is first a menu's, the question's or the search's, which their window
                // answers; else it closes there.
                if matches!(&self.ui.dialog, Some(Dialog::TalkMembers(_) | Dialog::TalkRules(_) | Dialog::TalkLater(_) | Dialog::TalkEntering(_))) {
                    return;
                }
                // Nextcloud's files: Escape empties the search first, else the window closes there.
                if matches!(&self.ui.dialog, Some(Dialog::CloudFiles(_))) {
                    return;
                }
                // A sign-in page waited for in the browser: the window answers Escape, back to its fields.
                if self.ui.dialog.as_ref().is_some_and(|d| d.waits_for_a_page(&self.session)) {
                    return;
                }
                // A folder's permissions are forgotten with their window (never kept).
                if matches!(&self.ui.dialog, Some(Dialog::Permissions(_) | Dialog::Share(_))) {
                    self.run("folder.closePermissions", json!({}));
                }
                if matches!(&self.ui.dialog, Some(Dialog::Delegates(_))) {
                    self.run("delegates.close", json!({}));
                }
                if matches!(&self.ui.dialog, Some(Dialog::Invitations)) {
                    self.run("calendar.closeInvitations", json!({}));
                }
                if matches!(&self.ui.dialog, Some(Dialog::Subscriptions(_))) {
                    self.run("folder.closeSubscriptions", json!({}));
                }
                // My templates: Escape is its Cancel, what it changed put back.
                let mut back = Vec::new();
                match &mut self.ui.dialog {
                    Some(Dialog::Templates(f)) => f.put_back(&self.session, &mut back),
                    // A question about a rule: a no, the rule's form back.
                    Some(Dialog::RuleAsk(f)) => f.put_back(&mut back),
                    // A sign-in made in the browser to check an account goes with its window.
                    Some(d @ (Dialog::AddAccount(_) | Dialog::EditAccount(_))) => {
                        d.leave_the_page(&self.session, &mut back);
                    }
                    _ => {}
                }
                self.ui.dialog = None;
                for a in back {
                    self.act(a);
                }
            }
            return;
        }
        if self.ui.backstage.is_some() {
            // Esc in one of its fields leaves the field; on Teams' Sign out question, or Webex's about
            // its copy, it's the question's (Cancel); from elsewhere, the page.
            if ctx.input(|i| i.key_pressed(Key::Escape))
                && !std::mem::take(&mut self.ui.backstage_typing)
                && !crate::backstage::teams_sign_out_asked(ctx)
                && !crate::backstage::webex_question_asked(ctx)
            {
                self.ui.backstage = None;
            }
            return;
        }
        // Fold the ribbon away, or back (Outlook's Ctrl+F1).
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F1)) {
            self.ui.ribbon_collapsed = !self.ui.ribbon_collapsed;
        }
        let typing = ctx.text_edit_focused();
        let in_menu = key_tips::in_menu(ctx);
        // The keys that send the mail being written (Ctrl+Enter, Alt+S) send it only from one of
        // its fields. In Conversations none is on screen (the mail is drawn in Mail, or in a window
        // of its own whose keys are its own): there they never send it, from the box, a bubble,
        // the list or a search alike (a reply in Teams is never an e-mail).
        let mail_send = self.session.module != Module::Conversations;
        // A press anywhere but on an attachment hands the keyboard back from the attachments and
        // clears their selection; not one in a menu over them (Save Selected… is one).
        if ctx.input(|i| i.pointer.primary_pressed()) && !self.ui.attachment_hovered {
            let in_menu =
                ctx.input(|i| i.pointer.interact_pos()).and_then(|p| ctx.layer_id_at(p)).is_some_and(|l| l.order != egui::Order::Background);
            if !in_menu {
                self.ui.attachments_active = false;
                self.ui.attachment_selected = None;
            }
        }
        self.ui.attachment_hovered = false;
        // Text selected in a message (its body, headers): Ctrl+A and Ctrl+C are the text's.
        let text_selected = ctx.plugin_opt::<egui::text_selection::LabelSelectionState>().is_some_and(|p| p.lock().has_selection());
        let reg = self.session.registry();
        let now = ctx.input(|i| i.time);
        let keymap = &self.ui.keymap;
        let known = |c: &str| keymap.key(c).is_some() || keymap.in_pair(c) || reg.by_shortcut(c).is_some();
        let pressed: Vec<(Key, egui::Modifiers)> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    // The digit row by where it is: with Shift, or on a layout whose top row types
                    // other characters (AZERTY), Ctrl+Shift+1 is still 1, not `!` or `&`.
                    egui::Event::Key { key, physical_key, pressed: true, modifiers, .. } => {
                        let digit = physical_key.filter(|p| {
                            matches!(
                                p,
                                Key::Num0 | Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 | Key::Num7 | Key::Num8 | Key::Num9
                            )
                        });
                        // A punctuation key with Shift comes as the character it types
                        // (Ctrl+Shift+/ as `?`): where that names no shortcut, the key where it
                        // is (`Ctrl+Shift+/` in keymap.json); one that names one keeps it (Ctrl
                        // and + typed with Shift for a larger text).
                        let key = digit.unwrap_or(*key);
                        let placed = physical_key.filter(|p| modifiers.shift && *p != key && punctuation(*p));
                        let key = match placed {
                            Some(p) if !known(&combo_of(key, *modifiers)) && known(&combo_of(p, *modifiers)) => p,
                            _ => key,
                        };
                        Some((key, *modifiers))
                    }
                    egui::Event::Cut if cut_is_shift_delete(i.modifiers) => Some((Key::Delete, egui::Modifiers::SHIFT)),
                    _ => None,
                })
                .collect()
        });
        // A key held down repeats faster than a frame is drawn: the presses of Down or Up (J,
        // K, with Shift too) queued in a row go as one step of so many messages, so only the
        // message landed on is read, and a frame costs one step whatever the repeat rate.
        let mut runs: Vec<(Key, egui::Modifiers, String, i64)> = Vec::new();
        for (key, m) in pressed {
            let combo = combo_of(key, m);
            let step = |c: &str| step_of(&reg, keymap, c);
            if let Some(last) = runs.last_mut()
                && let Some(id) = step(&combo)
                && step(&last.2) == Some(id)
            {
                last.3 = last.3.saturating_add(1);
                continue;
            }
            runs.push((key, m, combo, 1));
        }
        for (key, m, combo, n) in runs {
            // The first of two of the user's keys waits for this one: any key the window takes
            // for itself first lets it go.
            let first = self.ui.second_key.take();
            // The user's own keys come before the module's Ctrl+N and Mail's Ctrl+P.
            let own = {
                let k = &self.ui.keymap;
                k.key(&combo).is_some() || k.begins_pair(&combo) || first.as_ref().is_some_and(|(f, _)| k.pair(f, &combo).is_some())
            };
            let plain = !(m.command || m.ctrl || m.alt);
            // The browser's own (its address bar, its whole screen).
            if cfg!(target_arch = "wasm32") && matches!(key, Key::F6 | Key::F11) {
                continue;
            }
            // Single keys type text when a text box has focus.
            if typing && plain && !panes::beside_typing(key, m.shift) {
                continue;
            }
            // Nor do they act on the messages behind a menu that has the keyboard, or from another
            // pane F6 went to.
            if plain && in_menu {
                continue;
            }
            if plain
                && !typing
                && !own
                && !panes::beside_typing(key, m.shift)
                && let Some(pane) = panes::elsewhere(ctx)
            {
                if let Some((id, params)) = panes::plain_key(pane, self.session.module, &combo) {
                    self.run(id, params);
                }
                continue;
            }
            // Writing a message: its own keys (formatting, Ctrl+R aligns right…), not the main
            // window's; Ctrl+Shift+B opens the address book from any of its boxes.
            if typing && let Some(c) = self.session.compose.as_ref().filter(|c| compose_inline(c, ctx)) {
                if combo == "Mod+Shift+B" {
                    let d = Dialog::select_names(c, "to");
                    self.ask_about_message(d);
                }
                let opens = !plain && reg.by_shortcut(&combo).is_some_and(|c| anywhere::from_anywhere(c.id));
                if !matches!(combo.as_str(), "Mod+S" | "Mod+Enter")
                    && !(opens || plain && panes::beside_typing(key, m.shift) && key != Key::Escape && key != Key::F9)
                {
                    continue;
                }
            }
            // Shift+F10: the menu of the open conversation, in Talk, in Conversations and in Webex.
            if combo == "Shift+F10" && !own && matches!(self.session.module, Module::Talk | Module::Conversations | Module::Webex) {
                self.ui.conversations.menu_on_open = true;
                continue;
            }
            // Ctrl+N: the shown module's new item, as Outlook's.
            if combo == "Mod+N" && self.session.module != Module::Mail && !own {
                self.new_item();
                continue;
            }
            // Ctrl+E: the shown module's search; in Conversations, the box over its list. Webex's spaces
            // aren't searched: the key isn't kept for the mail's box.
            if combo == "Mod+E" {
                if self.session.module == Module::Conversations {
                    self.ui.conversations.focus_search = true;
                } else if self.session.module == Module::Talk {
                    self.ui.talk_search.focus = true;
                } else if self.session.module != Module::Webex {
                    self.ui.focus_search = true;
                }
                continue;
            }
            // Ctrl+P is File › Print on what the module shows: in Mail the message read or the
            // list, not while a message is written here. Taken, so a message's window drawn inside
            // this one (the browser) doesn't print its own too.
            if combo == "Mod+P"
                && !own
                && match self.session.module {
                    Module::Mail => !self.session.all_composes().any(|c| compose_inline(c, ctx)),
                    Module::Calendar | Module::People | Module::Tasks => self.ui.dialog.is_none(),
                    _ => false,
                }
            {
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::P));
                self.act(Action::Print);
                continue;
            }
            if combo == "Escape" {
                // The find bar shown under the message closes first (not from the search box).
                if self.ui.find.pane.shown(ctx) && !self.ui.search_focused {
                    self.ui.find.pane.close();
                    continue;
                }
                // Escape lets go of selected attachments first.
                if self.ui.attachment_selected.as_ref().is_some_and(|(_, v)| !v.is_empty()) {
                    self.ui.attachment_selected = None;
                    self.ui.attachments_active = false;
                    continue;
                }
                // In the Calendar, wherever the focus is (the box, a switch, the list), it empties
                // the calendar's search: the days come back.
                if self.session.module == Module::Calendar && !self.ui.cal_search.query.is_empty() {
                    self.ui.cal_search.query.clear();
                    continue;
                }
                // In Conversations, the delete question's first (a no), then a new conversation's
                // (a popup over it closes, the people listed go, else it closes, what was written
                // let go), then the box's while it offers people or edits a message (it closes the
                // offer, or lets the edit go): the search stays as it is.
                if self.session.module == Module::Conversations
                    && conversations::takes_escape(ctx, &self.ui.conversations, self.session.teams.open.as_deref())
                {
                    conversations::escape_new_chat(ctx, &self.session, &mut self.ui.conversations);
                    continue;
                }
                // In Webex, a new conversation's, then the same questions' and its box's.
                if self.session.module == Module::Webex && conversations::new_chat::escape_webex(ctx, &self.session, &mut self.ui.conversations) {
                    continue;
                }
                if self.session.module == Module::Webex
                    && conversations::takes_escape(ctx, &self.ui.conversations, self.session.webex_chats.open.as_deref())
                {
                    continue;
                }
                // In Talk, a recording in the box's place takes it: let go, or asked about first.
                if self.session.module == Module::Talk && conversations::writing::voice::takes_escape(&self.ui.conversations.sound) {
                    continue;
                }
                // In Talk, a new conversation's, the same way.
                if self.session.module == Module::Talk && conversations::new_chat::escape_talk(ctx, &self.session, &mut self.ui.conversations) {
                    continue;
                }
                // In Talk, the column of what was shared goes.
                if self.session.module == Module::Talk && crate::panes::talk::shared::escape(ctx, &self.session, &mut self.ui.conversations) {
                    continue;
                }
                // Or that of its threads.
                if self.session.module == Module::Talk
                    && let Some(acts) = crate::panes::talk::threads::escape(ctx, &self.session, &mut self.ui.conversations)
                {
                    acts.into_iter().for_each(|a| self.act(a));
                    continue;
                }
                // Or the threads followed, which have the conversations' place in the list.
                if self.session.module == Module::Talk
                    && !typing
                    && let Some(back) = crate::panes::talk::threads::followed::escape(&self.session)
                {
                    self.act(back);
                    continue;
                }
                // In Conversations, it empties its search: the list comes back.
                if self.session.module == Module::Conversations && !self.ui.conversations.query.is_empty() {
                    self.ui.conversations.query.clear();
                    self.ui.conversations.search_due = None;
                    self.run("teams.search", json!({"query": ""}));
                    continue;
                }
                // Escape in the reading pane's subject box puts the box away alone (issue #392).
                let subject_box = self.session.module == Module::Mail
                    && self.session.reading.as_ref().is_some_and(|r| crate::reading::subject_box_holds(ctx, false, &r.key));
                if subject_box {
                    continue;
                }
                if self.session.search.is_some() {
                    self.ui.search_text.clear();
                    self.run("search.clear", json!({}));
                }
                continue;
            }
            // In a text box these edit the text (select all, undo, redo).
            if typing && matches!(combo.as_str(), "Mod+A" | "Mod+Z" | "Mod+Y" | "Mod+Shift+Z") {
                continue;
            }
            // Ctrl+A in the attachments selects them all, as Outlook's does.
            if combo == "Mod+A" && self.ui.attachments_active {
                self.select_all_attachments();
                continue;
            }
            if text_selected && matches!(combo.as_str(), "Mod+A" | "Mod+C") {
                continue;
            }
            // Clicked into a message's text: Ctrl+A, the copy and Shift with the arrows, Home
            // and End (Ctrl too) select in it, not in the message list (from upstream 0eeb5d6a).
            if text_keys && text_key(&combo) {
                continue;
            }
            if let Some((id, given)) = self.bound(&reg, &combo, first, now) {
                if !mail_send && id == "compose.send" {
                    continue;
                }
                if id == "compose.send" {
                    self.send_by_key(ctx, &combo);
                    continue;
                }
                // A message just sent waits to go: its Send is what's undone, in every module (it's
                // said over them all).
                if id == "edit.undo" && !self.session.held_sends().is_empty() {
                    self.run("compose.undoSend", json!({}));
                    continue;
                }
                // Another module shown (Calendar, People, Tasks, Notes): the keys that act on the
                // messages still selected in Mail don't (Delete in the Calendar is the grid's).
                if self.session.module != Module::Mail && acts_on_mail(id) {
                    continue;
                }
                // Nor does Ctrl+Z in a chat, where nothing done can be undone: it put back, unseen,
                // the last mail deleted or moved.
                if id == "edit.undo" && matches!(self.session.module, Module::Conversations | Module::Talk | Module::Webex) {
                    continue;
                }
                // Alt+↑/↓ go through the conversations only where they're shown.
                if id.starts_with("teams.") && self.session.module != Module::Conversations {
                    continue;
                }
                if id == "search.run" {
                    continue;
                }
                if matches!(id, "mail.delete" | "mail.deleteForGood") {
                    let for_good = id == "mail.deleteForGood";
                    // A message's page of its own (the browser): its message, not the list's
                    // selection.
                    if let Some(k) = self.ui.page_message.clone() {
                        for a in delete_from_window(&k, for_good) {
                            self.act(a);
                        }
                        continue;
                    }
                    self.act(Action::DeleteMail { for_good });
                    continue;
                }
                if given.is_none() && self.opens_by_key(ctx, id) {
                    continue;
                }
                if matches!(id, "mail.move" | "mail.copy") {
                    self.ui.dialog = Some(if id == "mail.copy" { Dialog::copy_to() } else { Dialog::move_to() });
                    continue;
                }
                // Page Up and Page Down go as many rows as the list shows (with Shift too: the
                // plain ones are `list.pageUp`, a small p, which `ends_with("PageUp")` missed).
                let page = matches!(id, "list.pageUp" | "list.pageDown" | "list.extendPageUp" | "list.extendPageDown");
                let params = if let Some(given) = given {
                    given
                } else if page {
                    json!({"rows": self.ui.list_page})
                } else if steps(id) {
                    json!({"by": n})
                } else {
                    json!({})
                };
                // A ready-made Quick Step not set up yet asks for its setting first.
                if let Some(i) = id.strip_prefix("quickStep.").and_then(|n| n.parse::<usize>().ok()).and_then(|n| n.checked_sub(1)) {
                    let act = super::run_quick_step(&self.session, i);
                    if matches!(act, Action::Dialog(_)) && !self.session.selection.is_empty() {
                        self.act(act);
                        continue;
                    }
                }
                self.run(id, params);
                // The text size keys say where they leave it, as a switch says on or off.
                if matches!(id, "view.textSize" | "view.textBigger" | "view.textSmaller" | "view.textNormal") {
                    let percent = self.session.prefs.text_size;
                    self.session.notice(tf!("Text size: {percent}%", percent = percent), false);
                }
                if moves_focus(id) {
                    self.ui.scroll_to_focus = true;
                }
                if matches!(id, "teams.next" | "teams.previous") {
                    self.ui.conversations.scroll_to_open = true;
                    conversations::leave_new_chat(&mut self.ui.conversations);
                }
            }
        }
    }

    /// What a key runs, with the params the user's own keys give it (issue #348): the second of
    /// two of theirs (the `first` pressed within [`keymap::SECOND_KEY_WAIT`]), else one of theirs,
    /// else Quatrelle's shortcut. `None` for nothing: a key taken away, or the first of two,
    /// which waits for the second.
    fn bound(
        &mut self,
        reg: &quatrelle_engine::Registry,
        combo: &str,
        first: Option<(String, f64)>,
        now: f64,
    ) -> Option<(&'static str, Option<Value>)> {
        let first = first.filter(|(_, at)| now - at <= keymap::SECOND_KEY_WAIT).map(|(first, _)| first);
        let mine = match first.and_then(|first| self.ui.keymap.pair(&first, combo)) {
            Some(b) => Some(b.clone()),
            None if self.ui.keymap.begins_pair(combo) => {
                self.ui.second_key = Some((combo.to_string(), now));
                return None;
            }
            None => self.ui.keymap.key(combo).cloned(),
        };
        match mine {
            Some(Bound::Run { id, params }) => Some((id, params)),
            Some(Bound::Off) => None,
            None => reg.by_shortcut(combo).map(|spec| (spec.id, None)),
        }
    }

    /// Ctrl+Enter and Alt+S send the message being written beside the list, as its Send button
    /// does (the message's own drawing sends it: names still being looked up, an encryption
    /// that can't be, a missing subject asked about), and only from the message: in Mail, with
    /// no dialog over it, not with the search box's keys, and with the keyboard in the message
    /// or nowhere (a box beside it has it for its own). From the Calendar, Contacts, a search
    /// being typed, a half-written message went.
    fn send_by_key(&mut self, ctx: &egui::Context, combo: &str) {
        let pass = ctx.cumulative_pass_nr();
        let area = self.ui.compose_area.filter(|(at, _)| at.saturating_add(3) > pass).map(|(_, r)| r);
        let in_it = ctx.memory(|m| m.focused()).is_none_or(|id| match (area, ctx.read_response(id)) {
            (Some(area), Some(r)) => area.contains(r.rect.center()),
            _ => false,
        });
        let here = self.session.module == Module::Mail && !self.ui.search_focused && self.ui.dialog.is_none() && in_it;
        let Some(id) = self.session.compose.as_ref().filter(|c| here && !c.sending && compose_inline(c, ctx)).map(|c| c.id) else { return };
        // Ctrl+Enter asks first, or does nothing, as set; Alt+S sends as ever.
        if combo == "Mod+Enter" {
            match self.session.prefs.ctrl_enter {
                quatrelle_engine::CtrlEnter::Ask => {
                    self.ask_about_message(Dialog::CtrlEnter { remember: false });
                    return;
                }
                quatrelle_engine::CtrlEnter::Nothing => return,
                quatrelle_engine::CtrlEnter::Send => {}
            }
        }
        self.ui.send_asked = Some((id, pass));
    }

    /// New Task by a key, what's being typed beside the list kept.
    fn new_task(&mut self) {
        let mut acts = Vec::new();
        self.ui.tasks.new_task(&self.session, &mut acts);
        for a in acts {
            self.act(a);
        }
    }

    /// The shown module's new item (Ctrl+N), as its ribbon's New button makes it: a message, an
    /// appointment (at the half hour or the day selected), a contact, a task, a note, a
    /// conversation (which needs no mail account).
    fn new_item(&mut self) {
        if self.session.accounts.is_empty() && self.session.module != Module::Conversations {
            return;
        }
        match self.session.module {
            Module::Mail => self.run("mail.new", json!({})),
            Module::Calendar => {
                let new = calendar::new_event(&self.session, self.ui.cal_pick.as_ref());
                self.act(new);
            }
            Module::People => self.ui.dialog = Some(Dialog::new_contact()),
            Module::Tasks => self.new_task(),
            Module::Conversations => conversations::open_new_chat(&self.session, &mut self.ui.conversations),
            Module::Talk => conversations::open_new_talk(&self.session, &mut self.ui.conversations),
            Module::Webex => conversations::open_new_webex(&self.session, &mut self.ui.conversations),
            Module::Notes => {
                let mut acts = Vec::new();
                notes::new_note(&mut acts);
                for a in acts {
                    self.act(a);
                }
            }
        }
    }

    /// Deleting from Deleted Items is permanent: ask first.
    pub fn needs_delete_confirm(&self) -> bool {
        question(&self.session, &self.session.acted_on(), false).is_some()
    }

    /// Delete the mail selected ([`Action::DeleteMail`]): the question first where it's for good
    /// and the option says so, else at once.
    pub(crate) fn delete_mail(&mut self, for_good: bool) {
        match question(&self.session, &self.session.acted_on(), for_good) {
            Some(d) => self.ui.dialog = Some(d),
            None => self.run(if for_good { "mail.deleteForGood" } else { "mail.delete" }, json!({})),
        }
    }

    /// Yes to deleting the mail selected for good, `asked` about ([`Action::DeleteAsked`]): all that
    /// goes was in the number said. More by now (a message joined the conversation selected): it's
    /// asked again.
    pub(crate) fn delete_asked(&mut self, asked: &[MessageKey]) {
        let now = self.session.acted_on();
        let counted: std::collections::HashSet<&MessageKey> = asked.iter().collect();
        match question(&self.session, &now, true).filter(|_| !now.iter().all(|k| counted.contains(k))) {
            Some(d) => self.ui.dialog = Some(d),
            None => self.run("mail.delete", json!({"permanent": true})),
        }
    }

    /// Delete one row of the list (a conversation's: all its messages there), whatever is selected ([`Action::DeleteRow`]): the question
    /// first as for the selection.
    pub(crate) fn delete_row(&mut self, key: &MessageKey) {
        let row = self.session.row_stands_for(key);
        match question(&self.session, &row, false) {
            Some(Dialog::ConfirmDelete { count, exchange, .. }) => {
                self.ui.dialog = Some(Dialog::ConfirmDelete {
                    count,
                    exchange,
                    asked: Vec::new(),
                    keys: row.iter().map(MessageKey::to_id).collect(),
                    refused: false,
                });
            }
            _ => self.run("list.rowAction", json!({"key": key.to_id(), "action": "delete"})),
        }
    }
}

/// What deleting these messages asks first, as the option says (on unless turned off):
/// Delete for good (Shift+Delete) does, and Delete when all of them are in Deleted Items (their
/// mailbox's own), or in another mailbox opened here that has none, where it's for good too. Not
/// in the Outbox: deleting there only keeps a message from being sent. None: they go at once.
/// The question says when Exchange keeps them all a while.
fn question(s: &Session, keys: &[MessageKey], for_good: bool) -> Option<Dialog> {
    let in_trash = |k: &MessageKey| s.account(&k.account).is_some_and(|a| a.deletes_for_good(&k.folder));
    let exchange = |k: &MessageKey| s.account(&k.account).is_some_and(|a| a.config.ews.is_some() || a.config.graph.is_some());
    let mut any = false;
    let mut all_in_trash = true;
    let mut all_outbox = true;
    let mut all_exchange = true;
    for k in keys {
        // The online archive's mail isn't deleted: no question, the command says so.
        if s.read_only_folder(&k.account, &k.folder) {
            return None;
        }
        any = true;
        all_in_trash &= in_trash(k);
        let outbox = s.outbox_entry(k).is_some();
        all_outbox &= outbox;
        // An Outbox message was never on the server: nothing keeps it.
        all_exchange &= !outbox && exchange(k);
    }
    let asks = s.prefs.confirm_permanent_delete && any && if for_good { !all_outbox } else { all_in_trash };
    asks.then_some(Dialog::ConfirmDelete { count: keys.len(), exchange: all_exchange, asked: keys.to_vec(), keys: Vec::new(), refused: false })
}

/// Delete (or, `for_good`, Shift+Delete) on the message of a window of its own, or of the
/// browser's page for one: that message, wherever the main window's list is, asked first in that
/// window as in the list, the main window's selection left as it is; the window closes once it's
/// gone.
pub(crate) fn delete_from_window(key: &MessageKey, for_good: bool) -> Vec<Action> {
    vec![Action::InWindow(key.clone(), Box::new(Action::DeleteMail { for_good }))]
}

/// A command whose shortcut acts on the messages selected in Mail, or moves through its list:
/// delete, archive, reply, forward, move, read/unread, flag, Quick Steps, select all, next and
/// previous. New mail, Send / Receive, Search, the modules and the address book act anywhere, and
/// Undo but in the chats.
fn acts_on_mail(id: &str) -> bool {
    (id.starts_with("mail.") && !matches!(id, "mail.new" | "mail.sync")) || id.starts_with("quickStep.") || id.starts_with("list.")
}

/// The keys a message's text takes while it has the keyboard.
fn text_key(combo: &str) -> bool {
    let shifted = combo.strip_prefix("Mod+").unwrap_or(combo).strip_prefix("Shift+");
    matches!(combo, "Mod+A" | "Mod+C") || shifted.is_some_and(|k| matches!(k, "Left" | "Right" | "Up" | "Down" | "Home" | "End"))
}

/// Shift+Delete on Windows, which egui hands over as Cut (a clipboard shortcut there), not as
/// the key: a Cut with Shift down and neither Ctrl nor Alt (Ctrl+X is a Cut too).
pub(crate) fn cut_is_shift_delete(m: egui::Modifiers) -> bool {
    cfg!(target_os = "windows") && m.shift && !(m.command || m.ctrl || m.alt)
}

/// A shortcut as the registry names it: `Mod+Shift+Down`.
fn combo_of(key: Key, m: egui::Modifiers) -> String {
    let mut combo = String::new();
    if m.command || m.ctrl {
        combo.push_str("Mod+");
    }
    if m.alt {
        combo.push_str("Alt+");
    }
    if m.shift {
        combo.push_str("Shift+");
    }
    combo.push_str(match key {
        Key::ArrowDown => "Down",
        Key::ArrowUp => "Up",
        Key::Enter => "Enter",
        k => k.name(),
    });
    combo
}

/// In the browser: whether a key pressed (the `KeyboardEvent`'s `key` and its modifiers) is
/// Quatrelle's, the browser's own action for it held back. Ctrl (⌘ on a Mac) with a key that runs
/// a command, and a function key that does: Ctrl+R replies, where the browser reloaded the page
/// and what was open went. Never a key that types, nor copy, cut and paste (the browser's events
/// for them carry the clipboard), nor AltGr's Ctrl and Alt together.
pub fn browser_claims_key(key: &str, ctrl: bool, alt: bool, shift: bool, meta: bool) -> bool {
    thread_local! {
        // Every key pressed asks: the commands are listed once.
        static REGISTRY: quatrelle_engine::Registry = quatrelle_engine::cmd::registry();
    }
    let Some(k) = Key::from_name(key).or_else(|| Key::ALL.iter().copied().find(|k| k.name().eq_ignore_ascii_case(key))) else {
        return false;
    };
    if ctrl && alt {
        return false;
    }
    let function = k.name().strip_prefix('F').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if !(ctrl || meta || function) {
        return false;
    }
    // F6 goes to the address bar and F11 to the whole screen: the browser keeps those two.
    if matches!(k, Key::F6 | Key::F11) {
        return false;
    }
    let combo = combo_of(k, egui::Modifiers { alt, ctrl, shift, mac_cmd: meta, command: ctrl || meta });
    !matches!(combo.as_str(), "Mod+C" | "Mod+X" | "Mod+V" | "Mod+Shift+V") && REGISTRY.with(|reg| reg.by_shortcut(&combo).is_some())
}

/// The command a key goes a message at a time with, the user's own or Quatrelle's, if it does:
/// none for one of two keys, each press of which goes alone, nor for one given its params.
fn step_of(reg: &quatrelle_engine::Registry, keymap: &keymap::Keymap, combo: &str) -> Option<&'static str> {
    if keymap.in_pair(combo) {
        return None;
    }
    let id = match keymap.key(combo) {
        Some(Bound::Run { id, params: None }) => Some(*id),
        Some(_) => None,
        None => reg.by_shortcut(combo).map(|spec| spec.id),
    };
    id.filter(|id| steps(id))
}

/// The keys that type punctuation, where Shift types another character on them.
fn punctuation(k: Key) -> bool {
    matches!(
        k,
        Key::Slash
            | Key::Backslash
            | Key::Comma
            | Key::Period
            | Key::Semicolon
            | Key::Quote
            | Key::OpenBracket
            | Key::CloseBracket
            | Key::Minus
            | Key::Equals
            | Key::Backtick
    )
}

/// The commands that go a message at a time (`{"by": n}`: so many at once).
fn steps(id: &str) -> bool {
    matches!(id, "list.next" | "list.prev" | "list.extendNext" | "list.extendPrev")
}

/// Whether a command moves the list's focus (which is then scrolled into view).
pub(crate) fn moves_focus(id: &str) -> bool {
    matches!(id, "list.next" | "list.prev" | "list.first" | "list.last" | "list.pageUp" | "list.pageDown") || id.starts_with("list.extend")
}
