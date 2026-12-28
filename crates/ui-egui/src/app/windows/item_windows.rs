// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Contacts, tasks and people's cards in windows of their own, as Outlook opens each item: several
//! at once, moved and sized apart, the main window usable beside them (an address copied from a
//! message into a contact's form). Drawn the way the appointments' windows are. Where the system
//! draws one window only (the browser, a system egui embeds the windows in), a contact stays the
//! main window's dialog, a task the Tasks pane's form and a card the People pane's.
//!
//! What's hostile here: nothing new comes in (the items are the session's), but an item can be
//! changed or deleted elsewhere (a sync, another window) while its window is open: Save then says
//! so instead of putting back what the window opened with, and a task deleted keeps what was
//! typed in its window, to copy.

use super::*;

/// What a window of its own holds.
pub(crate) enum WindowItem {
    /// A contact's form: Save writes it.
    Contact(Box<pim_dialogs::ContactForm>),
    /// A task, written on in place as the Tasks pane's form is (a choice saved as it's made, text
    /// once it's left): its form as typed, filled in from the task once drawn.
    Task { uid: String, form: Option<Box<crate::tasks::TaskForm>> },
    /// Someone's card, only read (an organisation's address book): their number.
    Person(String),
}

/// A window of its own: its number (its viewport's), what it holds, and whether it's to come
/// forward (opened again while open).
pub(crate) struct ItemWindow {
    pub(crate) id: u64,
    pub(crate) item: WindowItem,
    forward: bool,
}

impl ItemWindow {
    /// The contact's form it holds.
    pub(crate) fn contact(&self) -> Option<&pim_dialogs::ContactForm> {
        match &self.item {
            WindowItem::Contact(f) => Some(f),
            _ => None,
        }
    }

    pub(crate) fn contact_mut(&mut self) -> Option<&mut pim_dialogs::ContactForm> {
        match &mut self.item {
            WindowItem::Contact(f) => Some(f),
            _ => None,
        }
    }
}

/// The most dialogs left waiting for the main window's: more are said instead of kept.
const WAITING: usize = 8;

/// What happened to a contact (or an appointment, `event_changed.rs`) since its form opened.
pub(super) enum Moved {
    Deleted,
    /// Changed: what it says now ([`pim_dialogs::ContactForm::stamp`],
    /// [`pim_dialogs::EventForm::stamp_of`]).
    Changed(u64),
}

impl Moved {
    /// What its form says of it on Save.
    pub(super) fn said(&self) -> String {
        match self {
            Moved::Deleted => tl!("It was deleted since you opened it. Copy what you need, then close it.").to_string(),
            Moved::Changed(_) => tl!("It was changed since you opened it. Save again to keep what's here instead.").to_string(),
        }
    }
}

/// A window of its own's viewport.
fn viewport(w: u64) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("item-window", w))
}

impl MailApp {
    /// A dialog that has a window of its own opened there, when the system draws windows apart:
    /// given back otherwise, for the main window.
    pub(crate) fn window_of_its_own(&mut self, d: Dialog) -> Option<Dialog> {
        match d {
            Dialog::Contact(f) if self.ui.own_windows => {
                self.contact_window(f);
                None
            }
            d => Some(d),
        }
    }

    /// The contact's form `f` in a window of its own: the window that has the same contact open
    /// already comes forward instead, as typed there. Its number.
    fn contact_window(&mut self, f: Box<pim_dialogs::ContactForm>) -> u64 {
        let open =
            f.uid.as_deref().and_then(|uid| self.ui.item_windows.iter_mut().find(|w| w.contact().is_some_and(|g| g.uid.as_deref() == Some(uid))));
        if let Some(w) = open {
            w.forward = true;
            return w.id;
        }
        self.item_window(WindowItem::Contact(f))
    }

    /// `item` in a new window of its own: its number.
    fn item_window(&mut self, item: WindowItem) -> u64 {
        self.ui.item_window_ids = self.ui.item_window_ids.wrapping_add(1);
        let id = self.ui.item_window_ids;
        self.ui.item_windows.push(ItemWindow { id, item, forward: false });
        id
    }

    /// Task `uid` in a window of its own: whether it opened (not where windows aren't drawn
    /// apart, nor for one only read).
    pub(crate) fn task_window(&mut self, uid: &str) -> bool {
        if !self.ui.own_windows {
            return false;
        }
        let Some(r) = self.session.task_ref(uid) else { return false };
        if self.session.task_list(r.list).is_some_and(|l| l.read_only) {
            return false;
        }
        match self.ui.item_windows.iter_mut().find(|w| matches!(&w.item, WindowItem::Task { uid: u, .. } if u == uid)) {
            Some(w) => w.forward = true,
            None => {
                self.item_window(WindowItem::Task { uid: uid.to_string(), form: None });
            }
        }
        true
    }

    /// Someone in a window of their own ([`Action::PersonWindow`]): their contact's form, or their
    /// card when it isn't changed here (an address book only read, an Exchange contact group),
    /// the window that has it open already coming forward. Where windows aren't drawn apart,
    /// shown in People when `people`.
    pub(crate) fn person_window(&mut self, uid: String, people: bool) {
        let found = self.session.find_person(&uid).filter(|_| self.ui.own_windows);
        let Some(p) = found else {
            if people {
                self.act(Action::OpenPerson { uid, cards: false });
            }
            return;
        };
        // By what names them alone, however they were named.
        let uid = p.who;
        // A contact group is changed in its own dialog.
        if p.card.is_group() && self.session.group_change_refused(&uid).is_none() {
            return self.act(Action::Dialog(Dialog::edit_contact(&uid, &p.card)));
        }
        if !p.card.is_group() && !self.session.person_read_only(&uid) && self.session.card_change_refused(&uid).is_none() {
            let form = Box::new(pim_dialogs::ContactForm::edit(&uid, &p.card)).with_server_photo(&self.session);
            self.contact_window(form);
            return;
        }
        match self.ui.item_windows.iter_mut().find(|w| matches!(&w.item, WindowItem::Person(u) if *u == uid)) {
            Some(w) => w.forward = true,
            None => {
                self.item_window(WindowItem::Person(uid));
            }
        }
    }

    /// The windows of their own, each frame: a contact's form put in the main window's dialog goes
    /// to one; a dialog they asked for is shown once the main window's is closed; each is drawn,
    /// its actions done as its own ([`Action::ForItem`]), and closed when done.
    pub(crate) fn item_windows(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        if self.ui.own_windows
            && matches!(self.ui.dialog, Some(Dialog::Contact(_)))
            && let Some(Dialog::Contact(f)) = self.ui.dialog.take()
        {
            self.ui.dialog_for = None;
            let w = self.contact_window(f);
            self.contact_picture_moved(w);
        }
        if self.ui.dialog.is_none()
            && let Some(d) = self.ui.dialogs_waiting.pop_front()
        {
            self.ui.dialog = Some(d);
            self.ui.focus_main = true;
        }
        let t = self.ui.tokens;
        let today = quatrelle_engine::model::dates::today(&self.session.clock);
        let mut windows = std::mem::take(&mut self.ui.item_windows);
        let open = windows.len().saturating_sub(1);
        let mut closed: Vec<u64> = Vec::new();
        // A panic in a window is kept here and said at the end; the windows are put back whatever
        // happens (they hold what is being typed).
        let mut caught = None;
        for (n, w) in windows.iter_mut().enumerate() {
            let (title, place_key, size) = match &w.item {
                WindowItem::Contact(f) => (named(&f.name, |name| tf!("{name} – Contact", name = name)), "contact", [640.0, 760.0]),
                WindowItem::Task { uid, form } => {
                    let subject = form.as_ref().map(|f| f.subject.clone()).or_else(|| self.session.task_ref(uid).map(|r| r.task.subject.clone()));
                    (named(&subject.unwrap_or_default(), |name| tf!("{name} – Task", name = name)), "task", [560.0, 640.0])
                }
                WindowItem::Person(uid) => {
                    let name = self.session.person_ref(uid).map(|p| p.card.display()).unwrap_or_default();
                    (named(&name, |name| tf!("{name} – Contact", name = name)), "person", [560.0, 640.0])
                }
            };
            let id = viewport(w.id);
            let zoom = ctx.zoom_factor();
            let mut builder = crate::os_window().with_title(crate::window_title(title)).with_min_inner_size(at_zoom([420.0, 360.0], zoom));
            if first_frame(ctx, id) {
                let step = 28.0 * ((n.min(open)) % 8) as f32;
                builder = match self.ui.places.get(place_key) {
                    Some(p) => WindowPlace { x: p.x + step, y: p.y + step, ..*p }.apply(builder, zoom),
                    None => builder.with_inner_size(at_zoom(size, zoom)),
                };
            }
            if std::mem::take(&mut w.forward) {
                ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
            }
            let (session, places) = (&self.session, &mut self.ui.places);
            let mut mine: Vec<Action> = Vec::new();
            let (keep, close) = ctx
                .show_viewport_immediate(id, builder, |ui, _| {
                    guarded_window(&mut caught, &ui.ctx().clone(), || {
                        let mut place = places.get(place_key).copied();
                        after_open(ui, place);
                        trace_window(ui, place_key);
                        WindowPlace::note(&mut place, ui);
                        if let Some(p) = place {
                            places.insert(place_key.into(), p);
                        }
                        let mut keep = true;
                        let frame = egui::Frame::new().fill(t.surface).inner_margin(egui::Margin::symmetric(16, 12));
                        egui::CentralPanel::default().frame(frame).show(ui, |ui| match &mut w.item {
                            WindowItem::Contact(f) => {
                                let pictures = session.keeps_contact_picture(None, f.uid.as_deref());
                                keep = pim_dialogs::contact(ui, f, pictures, true, &t, &mut mine);
                            }
                            WindowItem::Task { uid, form } => match session.task_ref(uid) {
                                Some(r) => {
                                    let mut kept = form.take().map(|f| *f);
                                    crate::tasks::task_form(session, &mut kept, &t, ui, r, today, &mut mine);
                                    *form = kept.map(Box::new);
                                }
                                None => deleted_task(ui, &t, form.as_deref()),
                            },
                            // Gone from its address book (a sync): nothing left to show.
                            WindowItem::Person(uid) => match session.person_ref(uid) {
                                Some(p) => crate::people::card::person(session, &t, ui, p, &mut mine),
                                None => keep = false,
                            },
                        });
                        let mut close = ui.input(|i| i.viewport().close_requested());
                        // A task changed elsewhere in what was typed here too: said, and the
                        // window stays (closed again, it keeps what it has), as a contact's
                        // window says it on Save.
                        if close
                            && let WindowItem::Task { uid, form: Some(f) } = &mut w.item
                            && let Some(r) = session.task_ref(uid)
                            && f.changed_under(r.task)
                        {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
                            f.refresh(r.task, session, tl!("It was changed since you opened it. Close it again to keep what's here instead."));
                            close = false;
                        }
                        (keep, close)
                    })
                })
                // Panicked: the window stays open, what's typed in it kept.
                .unwrap_or((true, false));
            acts.extend(mine.into_iter().map(|a| Action::ForItem(w.id, Box::new(a))));
            if !keep || close {
                forget_open(ctx, id);
                closed.push(w.id);
                // What was typed in a task's window and not saved yet (the box still being typed
                // in) is saved as it closes.
                if let WindowItem::Task { uid, form: Some(f) } = &w.item
                    && let Some(p) = self.session.task_ref(uid).and_then(|r| f.unsaved(r.task))
                {
                    acts.push(Action::Run("task.update", p));
                }
            }
        }
        windows.retain(|w| !closed.contains(&w.id));
        // A window opened meanwhile (from an action of this frame) is kept too.
        windows.append(&mut self.ui.item_windows);
        self.ui.item_windows = windows;
        self.window_drawn(ctx, caught);
    }

    /// An action from the window `w`: Save done for it, a picture chosen for its form, anything
    /// else as the main window does it, a dialog it asks for waiting for the main window's.
    pub(crate) fn for_item(&mut self, w: u64, a: Action) {
        match a {
            Action::Submit(id, p) => self.item_submit(w, id, p),
            Action::ContactPicture => {
                if self.contact_form_mut(Some(w)).is_none() {
                    return;
                }
                if let Some(p) = self.file_answer_one(FileAsk::Pictures, Action::ForItem(w, Box::new(Action::ContactPicture))) {
                    self.contact_picture_file(p, Some(w));
                }
            }
            a => self.act_beside(a),
        }
    }

    /// `a`, asked from a window of its own: done as the main window does it, but a dialog it
    /// opens doesn't take the place of the one open there (a question about another message, a
    /// form half typed): it waits its turn.
    fn act_beside(&mut self, a: Action) {
        let main = self.ui.dialog.take();
        let main_for = self.ui.dialog_for.take();
        self.act(a);
        let asked = self.ui.dialog.take();
        let asked_for = self.ui.dialog_for.take();
        let Some(main) = main else {
            self.ui.focus_main |= asked.is_some();
            self.ui.dialog = asked;
            self.ui.dialog_for = asked_for;
            return;
        };
        self.ui.dialog = Some(main);
        self.ui.dialog_for = main_for;
        if let Some(d) = asked {
            if self.ui.dialogs_waiting.len() < WAITING {
                self.ui.dialogs_waiting.push_back(d);
            } else {
                self.session.notice(tl!("Finish or close the dialog open in the main window first."), true);
            }
        }
    }

    /// Save in the window `w`: done, the window closes; refused, it says why. A contact changed or
    /// deleted elsewhere since the window opened isn't put back as it was: said instead, and a
    /// contact changed is saved as the window has it at the next Save.
    fn item_submit(&mut self, w: u64, id: &'static str, p: Value) {
        if let Some(said) = self.contact_window_moved_on(w) {
            if let Some(f) = self.contact_form_mut(Some(w)) {
                f.error = Some(said);
            }
            return;
        }
        match self.session.run(id, &p) {
            Ok(v) => {
                if id == "contact.create" {
                    self.ui.person = v.get("ref").and_then(Value::as_str).map(str::to_string);
                }
                self.ui.item_windows.retain(|x| x.id != w);
            }
            Err(e) => {
                let said = crate::i18n::error(e.to_string().trim_start_matches("bad parameters: "));
                match self.contact_form_mut(Some(w)) {
                    Some(f) => f.error = Some(said),
                    None => self.session.notice(said, true),
                }
            }
        }
    }

    /// What the contact's window `w` is to say on Save, its card changed or deleted since it
    /// opened (what it says now kept: Save again writes the window's).
    fn contact_window_moved_on(&mut self, w: u64) -> Option<String> {
        let moved = moved_on(&self.session, self.ui.item_windows.iter().find(|x| x.id == w)?.contact()?)?;
        Some(self.contact_moved(Some(w), moved))
    }

    /// Whether Save in the main window's contact dialog is held, its card changed or deleted since
    /// it opened: said in the dialog.
    pub(crate) fn contact_dialog_moved_on(&mut self) -> bool {
        let Some(Dialog::Contact(f)) = self.ui.dialog.as_ref() else { return false };
        let Some(moved) = moved_on(&self.session, f) else { return false };
        let said = self.contact_moved(None, moved);
        if let Some(Dialog::Contact(f)) = self.ui.dialog.as_mut() {
            f.error = Some(said);
        }
        true
    }

    /// A contact moved to another address book (`answer`: `contact.move`'s; `was`: what named them):
    /// what shows them, or has them open, goes on with them there.
    pub(crate) fn contact_went(&mut self, was: &str, answer: &Value) {
        let Some(now) = answer.get("ref").and_then(Value::as_str) else { return };
        self.ui.people_picked.follow(was, now);
        let windows = self.ui.item_windows.iter_mut().filter_map(|w| match &mut w.item {
            WindowItem::Person(uid) => Some(uid),
            WindowItem::Contact(f) => f.uid.as_mut(),
            WindowItem::Task { .. } => None,
        });
        let dialog = match self.ui.dialog.as_mut() {
            Some(Dialog::Contact(f)) => f.uid.as_mut(),
            Some(Dialog::Group(f)) => f.uid.as_mut(),
            _ => None,
        };
        for uid in windows.chain(dialog).chain(self.ui.person.as_mut()).filter(|uid| *uid == was) {
            *uid = now.to_string();
        }
    }

    /// What's said of a contact `moved` since its form (in the window `w`, or the main window's
    /// dialog) opened; a change taken in, so the next Save keeps the form's.
    fn contact_moved(&mut self, w: Option<u64>, moved: Moved) -> String {
        if let Moved::Changed(now) = moved
            && let Some(f) = self.contact_form_mut(w)
        {
            f.was = Some(now);
        }
        moved.said()
    }
}

/// What became of the card form `f` opened from: deleted, changed, or `None` (as it was, or a new
/// contact).
fn moved_on(s: &Session, f: &pim_dialogs::ContactForm) -> Option<Moved> {
    let (uid, was) = (f.uid.as_deref()?, f.was?);
    match s.find_person(uid) {
        None => Some(Moved::Deleted),
        Some(p) => {
            let now = pim_dialogs::ContactForm::edit(uid, &p.card).stamp();
            (now != was).then_some(Moved::Changed(now))
        }
    }
}

/// A task's window once the task was deleted elsewhere: said, and what was typed in it shown
/// to copy.
fn deleted_task(ui: &mut Ui, t: &Tokens, form: Option<&crate::tasks::TaskForm>) {
    ui.label(RichText::new(tl!("It was deleted since you opened it. Copy what you need, then close it.")).color(t.danger));
    let Some(f) = form else { return };
    ui.add_space(10.0);
    let (mut subject, mut notes) = (f.subject.as_str(), f.notes.as_str());
    ui.add(egui::TextEdit::singleline(&mut subject).font(theme::bold(17.0)).desired_width(f32::INFINITY)).accessible_name(tl!("Subject"));
    ui.add_space(8.0);
    ui.add(egui::TextEdit::multiline(&mut notes).desired_rows(10).desired_width(f32::INFINITY)).accessible_name(tl!("Notes"));
}

/// A window's title: `name`, or Untitled, said by `with`.
fn named(name: &str, with: impl Fn(&str) -> String) -> String {
    let name = name.trim();
    with(if name.is_empty() { tl!("Untitled") } else { name })
}
