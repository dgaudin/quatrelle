// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A mail merge being written: the band under its recipients (how many people it writes to, its
//! fields to put in the text, the file its list is from, what's written where a field is empty,
//! what stops it), one person's message looked at in place of the text, and how far its messages
//! are as they're made. The engine works it all out ([`quatrelle_engine::MergeNow`]).

use std::sync::Arc;

use quatrelle_engine::MergeNow;
use quatrelle_engine::model::merge::{self, Why};

use super::*;

/// What the window keeps of the mail merge being written.
#[derive(Default)]
pub(crate) struct MergeUi {
    /// Where the cursor was last, in the message `id`: in its subject, or its text; and where.
    cursor: Option<(u64, bool, usize)>,
    preview: Option<Preview>,
}

/// One person's message, shown in place of the text.
struct Preview {
    /// What it was made of: the merge as it was worked out, and whose it is.
    of: (usize, usize),
    /// Held, so that what it was made of is told from another at the same place.
    _now: Arc<MergeNow>,
    c: quatrelle_engine::Compose,
    ed: rich_edit::Editor,
}

/// What a frame draws of the merge being written.
pub(super) struct Shown {
    now: Arc<MergeNow>,
    /// Whose message is shown, of how many.
    pub(super) person: Option<usize>,
    /// How many messages are made, of how many, while they are.
    making: Option<(usize, usize)>,
    /// A file's list is being read.
    reading: bool,
}

/// The merge of the message being written, before its form is drawn; `None` for any other message.
pub(super) fn prepare(s: &mut Session, st: &mut UiState) -> Option<Shown> {
    let Some(now) = s.merge_now() else {
        st.merge.preview = None;
        return None;
    };
    let c = s.compose.as_ref()?;
    let (id, people) = (c.id, now.list.people.len());
    let person = c.merge.as_ref().and_then(|m| m.preview).filter(|_| people > 0).map(|n| n.min(people.saturating_sub(1)));
    let of = person.map(|n| (Arc::as_ptr(&now).addr(), n));
    if st.merge.preview.as_ref().map(|p| p.of) != of || st.merge.preview.as_ref().is_some_and(|p| p.c.id != preview_id(id)) {
        st.merge.preview = of.and_then(|of| {
            let c = quatrelle_engine::Compose { id: preview_id(id), ..s.merged(of.1)? };
            Some(Preview { of, _now: now.clone(), ed: rich_edit::Editor::new(c.id), c })
        });
    }
    let person = person.filter(|_| st.merge.preview.is_some());
    Some(Shown { now, person, making: s.merge_progress(id), reading: s.merge_reading(id) })
}

/// The preview's own number: its text boxes aren't the message's.
fn preview_id(id: u64) -> u64 {
    id ^ (1 << 63)
}

/// The cursor's place followed, for a field put in where it was once the keyboard is elsewhere (a
/// menu opened).
pub(super) fn follow_cursor(ui: &Ui, st: &mut UiState, c: &quatrelle_engine::Compose, ed: &rich_edit::Editor) {
    let subject = find::subject_id(c.id);
    if ui.memory(|m| m.has_focus(subject)) {
        let at = rich_edit::caret(ui.ctx(), subject).map_or(usize::MAX, |(_, to)| to);
        st.merge.cursor = Some((c.id, true, at));
    } else if ui.memory(|m| m.has_focus(rich_edit::body_id(c))) {
        st.merge.cursor = Some((c.id, false, ed.sel.end));
    }
}

/// The field `name` put in where the cursor was: the text's start without one (above the
/// signature).
fn put_in(ui: &Ui, st: &UiState, c: &mut quatrelle_engine::Compose, ed: &mut rich_edit::Editor, name: &str) {
    let field = merge::written(name);
    let n = field.chars().count();
    match st.merge.cursor.filter(|(id, _, _)| *id == c.id) {
        Some((id, true, at)) => {
            let at = at.min(c.subject.chars().count());
            let byte = c.subject.char_indices().nth(at).map_or(c.subject.len(), |(b, _)| b);
            c.subject.insert_str(byte, &field);
            let end = at.saturating_add(n);
            rich_edit::set_caret(ui.ctx(), find::subject_id(id), end, end);
            ui.memory_mut(|m| m.request_focus(find::subject_id(id)));
        }
        other => {
            let at = other.map_or(0, |(_, _, at)| at).min(c.body.chars().count());
            quatrelle_engine::cmd::insert_text_at(c, at, &field);
            let end = at.saturating_add(n);
            ed.refocus = Some(end..end);
        }
    }
}

/// The line in To's place when the people are a file's.
pub(super) fn file_row(ui: &mut Ui, t: &Tokens, c: &quatrelle_engine::Compose, shown: &Shown) -> bool {
    let Some(file) = c.merge.as_ref().and_then(|m| m.file.as_ref()).filter(|_| c.to.trim().is_empty()) else { return false };
    ui.horizontal(|ui| {
        ui.add_sized(vec2(label_w(ui), ROW_H), egui::Label::new(RichText::new(tl!("To")).color(t.dim)));
        let text = tf!("The {n} people of {file}", n = shown.now.list.people.len(), file = file.name);
        ui.add(egui::Label::new(RichText::new(text).color(t.text)).truncate());
    });
    true
}

/// The band: what the merge comes to, and what can be done with it.
pub(super) fn band(
    ui: &mut Ui,
    st: &mut UiState,
    c: &mut quatrelle_engine::Compose,
    ed: &mut rich_edit::Editor,
    shown: &Shown,
    acts: &mut Vec<Action>,
) {
    let t = st.tokens;
    let now = &shown.now;
    let people = now.list.people.len();
    egui::Frame::new().fill(t.accent.gamma_multiply(0.10)).corner_radius(6).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::paint(ui.painter(), r, Icon::People, t.accent);
            let said = match people {
                1 => tl!("Mail merge: a message to 1 person").to_string(),
                n => tf!("Mail merge: a message of their own to each of the {n} people", n = n),
            };
            ui.label(RichText::new(said).font(theme::bold(13.0)).color(t.text));
        });
        if let Some((made, of)) = shown.making {
            making(ui, &t, made, of, acts);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let r = widgets::menu_pill(ui, Icon::NewMail, "Insert a field", &t, shown.person.is_none(), false)
                .on_hover_text(tl!("Put in the text or the subject, where the cursor is, what each person's message says there"));
            egui::Popup::menu(&r).show(|ui| {
                widgets::tall_menu(ui, |ui| {
                    let columns = now.list.fields.iter().position(|f| f.is_column());
                    for (n, f) in now.list.fields.iter().enumerate() {
                        if n > 0 && Some(n) == columns {
                            ui.separator();
                        }
                        if ui.button(f.name.as_str()).clicked() {
                            put_in(ui, st, c, ed, &f.name);
                            ui.close();
                        }
                    }
                });
            });
            let on = shown.person.is_some();
            if widgets::pill_button(ui, Icon::Read, if on { "Back to the text" } else { "Preview" }, &t)
                .on_hover_text(tl!("The message as each person gets it, one after the other"))
                .clicked()
                && people > 0
            {
                acts.push(Action::Run("compose.mergePreview", if on { json!({}) } else { json!({"person": 0}) }));
            }
            if widgets::pill_button(ui, Icon::Attach, "Take a list from a file…", &t)
                .on_hover_text(tl!("A CSV file, as a spreadsheet saves one: a row a person, each column a field"))
                .clicked()
            {
                acts.push(Action::PickMergeFile);
            }
            if widgets::pill_button(ui, Icon::Close, "Stop the mail merge", &t)
                .on_hover_text(tl!("The message is an ordinary one again; what's written stays"))
                .clicked()
            {
                acts.push(Action::Run("compose.mergeOff", json!({})));
            }
        });
        // One person's message looked at: the rest is said with the text, the room is for theirs.
        if let Some(n) = shown.person {
            who(ui, &t, now, n, acts);
        } else {
            about_the_list(ui, &t, c, shown, acts);
            empty_fields(ui, &t, c, now);
        }
        if let Some(stop) = now.stop {
            line(ui, &t, Icon::Warning, t.danger, &crate::i18n::sentence(&crate::i18n::error(stop.words())));
        }
    });
}

fn line(ui: &mut Ui, t: &Tokens, icon: Icon, color: egui::Color32, text: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        icons::paint(ui.painter(), r, icon, color);
        ui.add(egui::Label::new(RichText::new(text).color(t.text)).wrap());
    });
}

/// The messages being made: how far they are, and a way out while none has gone.
fn making(ui: &mut Ui, t: &Tokens, made: usize, of: usize, acts: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        let text = tf!("Making the messages: {done} of {total}", done = made, total = of);
        ui.label(RichText::new(&text).color(t.text));
        crate::app::progress_line(ui, t, &text, made, of, 160.0);
        if ui.button(tl!("Cancel")).on_hover_text(tl!("None has gone yet")).clicked() {
            acts.push(Action::Run("compose.mergeCancel", json!({})));
        }
    });
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
}

/// Whose message is shown, and the ones before and after.
fn who(ui: &mut Ui, t: &Tokens, now: &MergeNow, n: usize, acts: &mut Vec<Action>) {
    let people = now.list.people.len();
    ui.horizontal(|ui| {
        let mut go = |ui: &mut Ui, icon: Icon, tip: &'static str, to: Option<usize>| {
            let r = ui.add_enabled_ui(to.is_some(), |ui| widgets::tiny_icon_button(ui, icon, tl!(tip), t)).inner;
            if let Some(to) = to.filter(|_| r.clicked()) {
                acts.push(Action::Run("compose.mergePreview", json!({"person": to})));
            }
        };
        go(ui, Icon::ChevronLeft, "The person before", n.checked_sub(1));
        ui.label(RichText::new(tf!("{n} of {total}", n = n.saturating_add(1), total = people)).color(t.text));
        go(ui, Icon::ChevronRight, "The next person", Some(n.saturating_add(1)).filter(|n| *n < people));
        if let Some(p) = now.list.people.get(n) {
            ui.add(egui::Label::new(RichText::new(p.who.to_string()).color(t.text)).truncate());
        }
    });
}

/// The file the list is from and its addresses' column, who's left out, who's there twice, and
/// what's written as a field and isn't one.
fn about_the_list(ui: &mut Ui, t: &Tokens, c: &quatrelle_engine::Compose, shown: &Shown, acts: &mut Vec<Action>) {
    let now = &shown.now;
    let Some(m) = c.merge.as_ref() else { return };
    if shown.reading {
        line(ui, t, Icon::File, t.accent, tl!("Reading the list…"));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
    if let Some(why) = &m.problem {
        line(ui, t, Icon::Warning, t.danger, &crate::i18n::sentence(&crate::i18n::error(why)));
    }
    if let Some(name) = m.file_gone.as_ref().filter(|_| m.file.is_none()) {
        line(ui, t, Icon::Info, t.accent, &tf!("The list was {file}: a draft doesn't keep it", file = name));
    }
    if let Some(file) = &m.file {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tl!("Their addresses are in the column")).color(t.text));
            let chosen = file.columns.get(file.address).cloned().unwrap_or_default();
            egui::ComboBox::from_id_salt(("merge-column", c.id)).selected_text(widgets::shorten(&chosen, 40)).show_ui(ui, |ui| {
                for (n, name) in file.columns.iter().enumerate() {
                    if ui.selectable_label(n == file.address, name.as_str()).clicked() {
                        acts.push(Action::Run("compose.mergeColumn", json!({"column": name})));
                    }
                }
            });
        });
    }
    if now.groups > 0 {
        line(ui, t, Icon::Info, t.accent, tl!("The people of the contact groups in To come in as you send"));
    }
    if !now.list.left_out.is_empty() {
        line(ui, t, Icon::Warning, t.warn, &left_out(&now.list.left_out));
    }
    if m.file.is_some() && !now.list.twice.is_empty() {
        line(ui, t, Icon::Info, t.accent, &twice(&now.list.twice, true));
    }
    for text in as_they_are(&now.strays, &now.in_links) {
        line(ui, t, Icon::Warning, t.warn, &text);
    }
}

/// For each field someone has nothing for: how many, and what's written in its place.
fn empty_fields(ui: &mut Ui, t: &Tokens, c: &mut quatrelle_engine::Compose, now: &MergeNow) {
    let id = c.id;
    let Some(m) = c.merge.as_mut() else { return };
    for f in now.used.iter().filter(|f| f.missing > 0) {
        ui.horizontal_wrapped(|ui| {
            let l = ui.label(RichText::new(tf!("{field}: empty for {n} people. Write instead:", field = f.name, n = f.missing)).color(t.text));
            let mut text = m.instead.get(&f.name).cloned().unwrap_or_default();
            let edit = egui::TextEdit::singleline(&mut text).id_salt(("merge-instead", id, &f.name)).desired_width(180.0).char_limit(200);
            if ui.add(edit.hint_text(tl!("leave it empty"))).labelled_by(l.id).changed() {
                m.write_instead(&f.name, &text);
            }
        });
    }
}

/// Who isn't written to, and why, in a sentence: a few of them by name.
pub(crate) fn left_out(who: &[merge::LeftOut]) -> String {
    let mut said = Vec::new();
    for (why, words) in [
        (Why::NoAddress, tl!("no address")),
        (Why::NotAnAddress, tl!("not an email address")),
        (Why::Several, tl!("several addresses in one")),
        (Why::Unreadable, tl!("a line that can't be read")),
    ] {
        let of: Vec<&str> = who.iter().filter(|l| l.why == why).map(|l| l.who.as_str()).collect();
        if !of.is_empty() {
            said.push(tf!("{why} ({names})", why = words, names = a_few(&of)));
        }
    }
    tf!("Left out: {n}. {why}", n = who.len(), why = said.join(" · "))
}

/// The addresses there more than once (`each`: each time gets its message, a file's rows).
pub(crate) fn twice(who: &[String], each: bool) -> String {
    let names = a_few(&who.iter().map(String::as_str).collect::<Vec<_>>());
    if each {
        tf!("There more than once, a message for each time: {names}", names = names)
    } else {
        tf!("There more than once, written to once: {names}", names = names)
    }
}

/// What goes as it's written though it looks like a field.
pub(crate) fn as_they_are(strays: &[String], in_links: &[String]) -> Vec<String> {
    let quoted = |names: &[String]| names.iter().map(|n| merge::written(n)).collect::<Vec<_>>().join(", ");
    let strays = (!strays.is_empty()).then(|| tf!("No field has this name, it goes as it is: {names}", names = quoted(strays)));
    let links = (!in_links.is_empty()).then(|| tf!("A field in a link's address isn't filled in: {names}", names = quoted(in_links)));
    strays.into_iter().chain(links).collect()
}

/// The first of `names`, and how many more there are.
fn a_few(names: &[&str]) -> String {
    const FEW: usize = 5;
    let few: Vec<String> = names.iter().take(FEW).map(|n| widgets::shorten(n, 60)).collect();
    let more = names.len().saturating_sub(FEW);
    if more == 0 { few.join(", ") } else { tf!("{names} and {n} more", names = few.join(", "), n = more) }
}

/// The subject one person reads, in place of the one written.
pub(super) fn subject(ui: &mut Ui, st: &UiState) {
    let Some(p) = &st.merge.preview else { return };
    let t = st.tokens;
    ui.horizontal(|ui| {
        ui.add_sized(vec2(label_w(ui), ROW_H), egui::Label::new(RichText::new(tl!("Subject")).color(t.dim)));
        ui.add(egui::Label::new(RichText::new(p.c.subject.as_str()).color(t.text)).truncate());
    });
}

/// The text one person reads, in place of the one written: as the editor shows it, nothing to be
/// changed there.
pub(super) fn text(ui: &mut Ui, st: &mut UiState) {
    let t = st.tokens;
    let Some(p) = &mut st.merge.preview else { return };
    ui.scope(|ui| {
        ui.visuals_mut().disabled_alpha = 1.0;
        ui.disable();
        // What's typed or clicked is nobody's here: the actions it would have are left aside.
        rich_edit::body(ui, &t, &mut p.ed, &mut p.c, None, &mut Vec::new(), None);
    });
}

/// The signature and the tables of the message shown, drawn where they stand, once the session is
/// whole again.
pub(super) fn drawn_in(s: &Session, st: &mut UiState, ui: &mut Ui) {
    let Some(mut p) = st.merge.preview.take() else { return };
    rich_edit::draw_signature(s, st, ui, &mut p.ed, &p.c);
    tables::draw(s, st, ui, &mut p.ed, &p.c);
    st.merge.preview = Some(p);
}
