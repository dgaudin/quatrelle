// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Dialogs: an Exchange mailbox's delegates (File › Info › Account › Delegates). What's listed is
//! what the server said last ([`Session::delegates`], read each time the window opens); the window
//! edits a copy of it — someone added by their address, their level in each folder, the meeting
//! requests, what's private, someone taken off, and where the requests go — then shows what
//! changes, each person by their whole address with what they'll be able to do, and writes only on
//! a second click. The server is then read again: what it refused, didn't keep or left to someone
//! taken off is said. A list that changed there meanwhile comes back with the same changes made
//! on it, to be looked at and confirmed again.

use quatrelle_engine::model::job::{
    DELEGATES_CHANGED, Delegate, DelegateChange, DelegateDoing, DelegateFolder, DelegateGap, DelegateLevel, DelegateRefusal, Delegates,
    MeetingDelivery, delegate_changes,
};

use super::*;
use crate::dialogs::folders::address_field;

/// The window on a mailbox's delegates: the list as edited here, from the server's last answer.
#[derive(Clone, Debug)]
pub struct DelegatesForm {
    pub account: String,
    pub list: Delegates,
    /// The answer (its revision) the list was taken from; none yet.
    pub taken: Option<u64>,
    /// The delegate picked, by their key.
    pub selected: Option<String>,
    /// The address being added, and the address book to pick it from (shown on asking).
    pub adding: String,
    pub book: bool,
    pub search: AddressSearch,
    /// The summary is shown, before the write.
    pub reviewing: bool,
    pub error: Option<String>,
}

/// Ask the server for `account`'s delegates and open the window on them.
pub(crate) fn open_delegates(account: &str, acts: &mut Vec<Action>) {
    acts.push(Action::Run("delegates.open", json!({"account": account})));
    acts.push(Action::Dialog(Dialog::Delegates(Box::new(DelegatesForm {
        account: account.to_string(),
        list: Delegates::default(),
        taken: None,
        selected: None,
        adding: String::new(),
        book: false,
        search: AddressSearch::new(),
        reviewing: false,
        error: None,
    }))));
}

/// Whom a delegate is: their name and always their whole address, else what the server names them
/// by.
fn who_text(d: &Delegate) -> String {
    let id = if d.address.is_empty() { &d.sid } else { &d.address };
    match (d.name.is_empty() || d.name.eq_ignore_ascii_case(id), id.is_empty()) {
        (true, _) => id.clone(),
        (false, true) => d.name.clone(),
        (false, false) => format!("{} <{id}>", d.name),
    }
}

/// [`who_text`] on one line of the list: a name too long is cut, never the address after it.
fn who_line(d: &Delegate) -> String {
    match d.name.char_indices().nth(NAME_SHOWN) {
        Some((at, _)) => who_text(&Delegate { name: format!("{}…", d.name.get(..at).unwrap_or_default().trim_end()), ..d.clone() }),
        None => who_text(d),
    }
}

/// The most characters of a name in the list.
const NAME_SHOWN: usize = 40;

/// A folder's name, as Outlook's default folders are called (its Journal isn't the watch's).
fn folder_name(f: DelegateFolder) -> &'static str {
    crate::i18n::tc("Outlook folder", f.label())
}

/// A delegate's rights on one line: the folders where they have some, then the rest.
fn rights_line(d: &Delegate) -> String {
    let mut parts: Vec<String> = DelegateFolder::ALL
        .into_iter()
        .filter(|f| d.levels.get(*f) != DelegateLevel::None)
        .map(|f| tf!("{folder}: {level}", folder = folder_name(f), level = tl!(d.levels.get(f).label())))
        .collect();
    if parts.is_empty() {
        parts.push(tl!("No right in any folder").to_string());
    }
    if d.copies {
        parts.push(tl!("copies of the meeting requests").to_string());
    }
    if d.private {
        parts.push(tl!("private items").to_string());
    }
    parts.join(" · ")
}

/// What a level lets someone do in a folder.
fn meaning(level: DelegateLevel) -> &'static str {
    match level {
        DelegateLevel::None => tl!("no right left in it"),
        DelegateLevel::Reviewer => tl!("reads everything in it"),
        DelegateLevel::Author => tl!("reads everything in it, adds to it, and changes what they added"),
        DelegateLevel::Editor => tl!("reads, adds, changes and deletes everything in it"),
        // Never given from here.
        DelegateLevel::Custom => tl!(level.label()),
    }
}

/// The lines of the summary about one change, and whether each is a warning.
fn change_lines(c: &DelegateChange) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let (who, was) = match c {
        DelegateChange::Added { who } => {
            out.push((tf!("Added: {who}", who = who_text(who)), false));
            (who, None)
        }
        DelegateChange::Changed { who, was } => {
            out.push((tf!("Changed: {who}", who = who_text(who)), false));
            (who, Some(was))
        }
        DelegateChange::Removed { who } => {
            out.push((tf!("Taken off: {who}", who = who_text(who)), false));
            // The six a delegate has a level in: another folder shared with them stays so.
            let about = tl!(
                "Loses every right in the calendar, the tasks, the Inbox, the contacts, the notes and the journal, and no longer sends mail in your name. Rights given in other folders stay."
            );
            out.push((about.to_string(), false));
            return out;
        }
        DelegateChange::Delivery { to, .. } => {
            out.push((tf!("Your meeting requests: {to}", to = tl!(to.label())), false));
            return out;
        }
    };
    let before = |f: DelegateFolder| was.map_or(DelegateLevel::None, |w| w.levels.get(f));
    for f in DelegateFolder::ALL.into_iter().filter(|f| before(*f) != who.levels.get(*f)) {
        let level = who.levels.get(f);
        out.push((tf!("{folder}: {level} ({meaning})", folder = folder_name(f), level = tl!(level.label()), meaning = meaning(level)), false));
    }
    match (was.is_some_and(|w| w.copies), who.copies) {
        (false, true) => out.push((tl!("Receives a copy of your meeting requests, and can answer them for you").to_string(), false)),
        (true, false) => out.push((tl!("No longer receives your meeting requests").to_string(), false)),
        _ => {}
    }
    match (was.is_some_and(|w| w.private), who.private) {
        (false, true) => out.push((tl!("Sees your private items").to_string(), false)),
        (true, false) => out.push((tl!("No longer sees your private items").to_string(), false)),
        _ => {}
    }
    if was.is_none() {
        out.push((tl!("Can send mail in your name, whatever their levels").to_string(), true));
    }
    // A level of None or their own there gives them nothing more from here.
    if before(DelegateFolder::Inbox) == DelegateLevel::None && who.levels.inbox != DelegateLevel::None {
        out.push((tl!("Will be able to read your mail").to_string(), true));
    }
    out
}

/// Where the server's answer isn't what was asked, in words.
fn gap_text(g: &DelegateGap) -> String {
    match g {
        DelegateGap::Level { who, folder, asked, got } => tf!(
            "{who}, {folder}: asked {asked}, the server gives {got}",
            who = who_text(who),
            folder = folder_name(*folder),
            asked = tl!(asked.label()),
            got = tl!(got.label())
        ),
        DelegateGap::Copies { who, asked: true } => {
            tf!("{who}: the server didn't keep that they receive copies of your meeting requests", who = who_text(who))
        }
        DelegateGap::Copies { who, asked: false } => {
            tf!("{who}: the server still sends them copies of your meeting requests", who = who_text(who))
        }
        DelegateGap::Private { who, asked: true } => tf!("{who}: the server didn't keep that they see your private items", who = who_text(who)),
        DelegateGap::Private { who, asked: false } => tf!("{who}: the server still shows them your private items", who = who_text(who)),
        DelegateGap::Missing { who } => tf!("{who}: asked for, the server doesn't list them", who = who_text(who)),
        DelegateGap::Kept { who } => tf!("{who}: taken off, the server still lists them", who = who_text(who)),
        DelegateGap::Extra { who } => tf!("{who}: not asked for, the server lists them", who = who_text(who)),
        DelegateGap::Delivery { asked, got: Some(got) } => {
            tf!("Your meeting requests: asked “{asked}”, the server says “{got}”", asked = tl!(asked.label()), got = tl!(got.label()))
        }
        DelegateGap::Delivery { asked, got: None } => {
            tf!("Your meeting requests: asked “{asked}”, the server didn't keep it", asked = tl!(asked.label()))
        }
        DelegateGap::Still { who, folder, level } => tf!(
            "{who}: taken off, and still has rights in {folder} ({level}). Take them away in that folder's permissions.",
            who = who_text(who),
            folder = folder_name(*folder),
            level = tl!(level.label())
        ),
        DelegateGap::Unchecked => {
            tl!("Whether those taken off still have rights in your folders couldn't be read: look at each folder's permissions.").to_string()
        }
    }
}

/// Something the server refused, and for whom.
fn refusal_text(r: &DelegateRefusal) -> String {
    let error = crate::i18n::error(&r.why);
    match (&r.who, r.doing) {
        (Some(who), DelegateDoing::Add) => tf!("Not added: {who} ({error})", who = who_text(who), error = error),
        (Some(who), DelegateDoing::Remove) => tf!("Not taken off: {who} ({error})", who = who_text(who), error = error),
        (Some(who), _) => tf!("Not changed: {who} ({error})", who = who_text(who), error = error),
        (None, _) => tf!("Where your meeting requests go wasn't changed ({error})", error = error),
    }
}

fn wrapped(ui: &mut Ui, text: RichText) {
    ui.add(egui::Label::new(text).wrap());
}

/// What the last reading or writing came to: refusals, what the server didn't do, and why it
/// failed.
fn outcome(ui: &mut Ui, t: &Tokens, v: &quatrelle_engine::DelegatesView, error: Option<&String>) {
    for r in &v.refused {
        wrapped(ui, RichText::new(refusal_text(r)).color(t.danger));
    }
    match &v.gaps {
        Some(gaps) if gaps.is_empty() && v.refused.is_empty() && v.error.is_none() => {
            ui.label(RichText::new(tl!("The server did as asked: what's listed is what it has now.")).color(t.dim));
        }
        Some(gaps) if !gaps.is_empty() => {
            wrapped(ui, RichText::new(tl!("The server didn't do all that was asked; what's listed is what it has now:")).color(t.warn));
            for g in gaps {
                wrapped(ui, RichText::new(gap_text(g)).color(t.warn));
            }
        }
        _ => {}
    }
    match v.error.as_ref().or(error) {
        Some(e) if e == DELEGATES_CHANGED => wrapped(ui, RichText::new(crate::i18n::error(e)).color(t.warn)),
        Some(e) => wrapped(ui, RichText::new(tf!("The server said: {error}", error = crate::i18n::error(e))).color(t.danger)),
        None => {}
    }
}

/// The delegate picked: their level in each folder, the meeting requests, what's private.
fn rights_editor(ui: &mut Ui, t: &Tokens, d: &mut Delegate) {
    let mut custom = false;
    egui::Grid::new("delegate-levels").num_columns(4).spacing(vec2(14.0, 6.0)).show(ui, |ui| {
        for (i, f) in DelegateFolder::ALL.into_iter().enumerate() {
            let now = d.levels.get(f);
            custom |= now == DelegateLevel::Custom;
            let mut level = now;
            let label = ui.label(folder_name(f));
            egui::ComboBox::from_id_salt(("delegate-level", f.id()))
                .width(150.0)
                .selected_text(tl!(now.label()))
                .show_ui(ui, |ui| {
                    for l in DelegateLevel::GIVEN {
                        ui.selectable_value(&mut level, l, tl!(l.label()));
                    }
                })
                .response
                .labelled_by(label.id);
            if level != now {
                d.set_level(f, level);
            }
            if i % 2 == 1 {
                ui.end_row();
            }
        }
    });
    if custom {
        wrapped(
            ui,
            RichText::new(tl!("Custom rights were given on the folder itself: they stay as they are unless you choose a level."))
                .color(t.dim)
                .small(),
        );
    }
    let may = d.may_receive_copies() || d.copies;
    ui.add_enabled_ui(may, |ui| ui.checkbox(&mut d.copies, tl!("Receives copies of my meeting requests")));
    if !may {
        ui.label(RichText::new(tl!("Only an editor of your calendar can receive them.")).color(t.dim).small());
    }
    ui.checkbox(&mut d.private, tl!("Can see my private items"));
}

/// Where the meeting requests go, for the whole mailbox: a choice once someone receives copies.
fn delivery_choice(ui: &mut Ui, t: &Tokens, list: &mut Delegates) {
    ui.label(RichText::new(tl!("My meeting requests go to")).strong());
    let copied = list.copied();
    ui.add_enabled_ui(copied, |ui| {
        for to in MeetingDelivery::GIVEN {
            ui.radio_value(&mut list.delivery, Some(to), tl!(to.label()));
        }
    });
    let said = match (copied, list.delivery) {
        (false, _) => tl!("No delegate receives copies of them."),
        (true, None) => tl!("The server doesn't say where they go."),
        (true, Some(MeetingDelivery::NoForward)) => tl!(MeetingDelivery::NoForward.label()),
        _ => return,
    };
    ui.label(RichText::new(said).color(t.dim).small());
}

/// The list as `delegates.save` takes it: those the server can't be told of stay as they are.
fn params(list: &Delegates, confirm: bool) -> serde_json::Value {
    let people: Vec<serde_json::Value> = list
        .people
        .iter()
        .filter(|d| d.nameable())
        .map(|d| {
            let mut p = json!({"address": d.address, "sid": d.sid, "name": d.name, "copies": d.copies, "private": d.private});
            for f in DelegateFolder::ALL {
                p[f.id()] = serde_json::to_value(d.levels.get(f)).unwrap_or_default();
            }
            p
        })
        .collect();
    json!({"delegates": people, "delivery": list.delivery, "confirm": confirm})
}

pub(super) fn draw(ui: &mut Ui, f: &mut DelegatesForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(660.0_f32.min(ui.ctx().content_rect().width() - 80.0));
    title(ui, t, "Delegates");
    let own = s.account(&f.account).map(|a| a.config.email.clone()).unwrap_or_default();
    ui.label(RichText::new(&own).color(t.dim));
    ui.add_space(6.0);
    let close = |acts: &mut Vec<Action>| acts.push(Action::Run("delegates.close", json!({})));
    let Some(v) = s.delegates.as_ref().filter(|v| v.account == f.account) else {
        outcome_of_nothing(ui, t, f.error.as_ref());
        return close_row(ui);
    };
    // A new answer from the server: its list, as it said; or the same changes on it, when it had
    // changed there, for the summary to be looked at again.
    if f.taken != Some(v.revision) && !v.loading && !v.writing {
        f.list = v.again.clone().or_else(|| v.read.clone()).unwrap_or_default();
        f.taken = Some(v.revision);
        f.selected = f.selected.take().filter(|k| f.list.get(k).is_some());
        f.reviewing = v.again.is_some();
        f.error = None;
    }
    if v.loading || v.writing {
        ui.horizontal(|ui| {
            ui.spinner();
            let what = if v.writing { tl!("Writing to the server, then reading it again…") } else { tl!("Reading the delegates on the server…") };
            ui.label(RichText::new(what).color(t.dim));
        });
        let open = close_row(ui);
        if !open {
            close(acts);
        }
        return open;
    }
    let Some(read) = v.read.as_ref() else {
        outcome(ui, t, v, f.error.as_ref());
        ui.label(RichText::new(tl!("What the server has now isn't known: read it again.")).color(t.dim));
        return button_row(ui, |ui| {
            let shut = ui.button(tl!("Close")).clicked() || enter(ui);
            if ui.button(tl!("Read again")).clicked() {
                acts.push(Action::Run("delegates.reread", json!({})));
            }
            if shut {
                close(acts);
            }
            !shut
        });
    };
    if f.reviewing {
        return review(ui, f, v, read, t, acts);
    }
    wrapped(ui, RichText::new(tl!("They act for you in this mailbox, and can send mail in your name: only add people you trust.")).color(t.dim));
    ui.add_space(4.0);
    let locked = read.unwritable();
    if let Some(why) = locked {
        wrapped(ui, RichText::new(crate::i18n::error(why)).color(t.warn));
    }
    listed(ui, t, f, read, locked.is_some());
    ui.separator();
    if let Some(d) = f.selected.as_ref().and_then(|k| f.list.people.iter_mut().find(|d| d.key() == *k)) {
        ui.label(RichText::new(who_text(d)).strong());
        if d.nameable() {
            ui.add_enabled_ui(locked.is_none(), |ui| rights_editor(ui, t, d));
        } else {
            let why = "the server gives nothing to name this delegate by: change them in Outlook";
            wrapped(ui, RichText::new(crate::i18n::error(why)).color(t.warn));
        }
        ui.separator();
    }
    ui.add_enabled_ui(locked.is_none(), |ui| add_someone(ui, t, f, read, &own, acts));
    ui.add_space(6.0);
    // Outlook's choice as the first one starts receiving copies.
    f.list.settle(read);
    ui.add_enabled_ui(locked.is_none(), |ui| delivery_choice(ui, t, &mut f.list));
    ui.add_space(6.0);
    outcome(ui, t, v, f.error.as_ref());
    let changed = !delegate_changes(read, &f.list).is_empty();
    ui.add_space(6.0);
    button_row(ui, |ui| {
        let ready = changed && locked.is_none();
        if widgets::primary_button(ui, "Review the changes", t, ready).clicked() || (ready && enter(ui)) {
            f.error = None;
            f.reviewing = true;
        }
        if ui.button(tl!("Read again")).clicked() {
            acts.push(Action::Run("delegates.reread", json!({})));
        }
        let shut = ui.button(tl!("Close")).clicked();
        if shut {
            close(acts);
        }
        !shut
    })
}

/// The window without the server's answer behind it (it never could be asked, or it was closed).
fn outcome_of_nothing(ui: &mut Ui, t: &Tokens, error: Option<&String>) {
    match error {
        Some(e) => wrapped(ui, RichText::new(crate::i18n::error(e)).color(t.danger)),
        None => {
            ui.label(RichText::new(tl!("These delegates aren't open any more.")).color(t.dim));
        }
    }
}

/// Changes, person by person: who, then what each means.
fn change_list(ui: &mut Ui, t: &Tokens, changes: &[DelegateChange]) {
    for c in changes {
        let mut lines = change_lines(c).into_iter();
        if let Some((head, _)) = lines.next() {
            wrapped(ui, RichText::new(head).color(t.text).strong());
        }
        ui.indent("delegate-change", |ui| {
            for (line, warn) in lines {
                wrapped(ui, RichText::new(line).color(if warn { t.warn } else { t.text }));
            }
        });
        ui.add_space(4.0);
    }
}

/// What changes, person by person, before it's written.
fn review(ui: &mut Ui, f: &mut DelegatesForm, v: &quatrelle_engine::DelegatesView, read: &Delegates, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    if v.again.is_some() {
        outcome(ui, t, v, None);
        ui.add_space(6.0);
        // Someone another hand let in is what this window has to show first.
        if !v.meanwhile.is_empty() {
            ui.label(RichText::new(tl!("What changed on the server meanwhile, and isn't yours:")).color(t.warn).strong());
            ui.add_space(4.0);
            egui::ScrollArea::vertical().id_salt("delegates-meanwhile").max_height(160.0).show(ui, |ui| change_list(ui, t, &v.meanwhile));
            ui.add_space(4.0);
        }
    }
    let changes = delegate_changes(read, &f.list);
    ui.label(RichText::new(tl!("What writing to the server changes:")).strong());
    ui.add_space(4.0);
    egui::ScrollArea::vertical().id_salt("delegates-summary").max_height(320.0).show(ui, |ui| {
        if changes.is_empty() {
            ui.label(RichText::new(tl!("Nothing changes.")).color(t.dim));
        }
        change_list(ui, t, &changes);
    });
    ui.add_space(6.0);
    wrapped(ui, RichText::new(tl!("The server is read again after, and what it kept is shown.")).color(t.dim).small());
    let mut open = true;
    button_row(ui, |ui| {
        // A double click on the button before, where this one now is, isn't a yes to the summary.
        let write = widgets::primary_button(ui, "Write to the server", t, !changes.is_empty());
        if write.clicked() && !write.double_clicked() && !write.triple_clicked() {
            acts.push(Action::Run("delegates.save", params(&f.list, true)));
            f.reviewing = false;
        }
        if ui.button(tl!("Back")).clicked() {
            f.reviewing = false;
        }
        if ui.button(tl!("Close")).clicked() {
            acts.push(Action::Run("delegates.close", json!({})));
            open = false;
        }
    });
    open
}

/// The delegates, as the server listed them (and as changed here), one picked by a click; and
/// what isn't listed.
fn listed(ui: &mut Ui, t: &Tokens, f: &mut DelegatesForm, read: &Delegates, locked: bool) {
    let mut remove = None;
    egui::ScrollArea::vertical().id_salt("delegates-list").max_height(180.0).auto_shrink([false, true]).show(ui, |ui| {
        if f.list.people.is_empty() {
            ui.label(RichText::new(tl!("No delegate.")).color(t.dim));
        }
        for d in &f.list.people {
            let key = d.key();
            let on = f.selected.as_ref() == Some(&key);
            ui.horizontal(|ui| {
                if ui.selectable_label(on, who_line(d)).clicked() {
                    f.selected = Some(key.clone());
                }
                if on && !locked && d.nameable() && ui.small_button(tl!("Take off")).clicked() {
                    remove = Some(key.clone());
                }
            });
            ui.indent(("delegate-rights", &key), |ui| wrapped(ui, RichText::new(rights_line(d)).color(t.dim).small()));
        }
    });
    if let Some(key) = remove {
        f.list.people.retain(|d| d.key() != key);
        f.selected = None;
    }
    if read.unread > 0 {
        let n = read.unread;
        wrapped(ui, RichText::new(tf!("Delegates the server can't tell about (removed accounts, mostly): {n}", n = n)).color(t.warn).small());
    }
    if read.unset {
        let about = tl!("This mailbox has no delegate settings yet. Someone an administrator lets write in your name isn't listed.");
        wrapped(ui, RichText::new(about).color(t.dim).small());
    }
}

/// Someone added by their address, typed or picked from the address book, with the rights Outlook
/// proposes.
fn add_someone(ui: &mut Ui, t: &Tokens, f: &mut DelegatesForm, read: &Delegates, own: &str, acts: &mut Vec<Action>) {
    ui.label(RichText::new(tl!("Add someone")).strong());
    let address = address_field(ui, t, &mut f.adding, &mut f.book, &mut f.search, "delegates-book", acts);
    let known = |a: &str| f.list.people.iter().any(|d| d.address.eq_ignore_ascii_case(a));
    let room = f.list.people.len() < quatrelle_engine::model::job::MAX_DELEGATES;
    let ok = room && address.as_deref().is_some_and(|a| !known(a) && !own.eq_ignore_ascii_case(a));
    // Enter in the field adds who is typed there; it's the window's only once the field is empty.
    let typed = ok && ui.is_enabled() && enter(ui);
    if (ui.add_enabled(ok, egui::Button::new(tl!("Add"))).clicked() || typed)
        && let Some(address) = address
    {
        // Taken off here a moment ago: as the server lists them.
        let new = Delegate::new(address);
        let d = read.get(&new.key()).cloned().unwrap_or(new);
        f.selected = Some(d.key());
        f.list.people.push(d);
        f.adding.clear();
    }
}
