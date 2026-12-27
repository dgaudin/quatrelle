// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A calendar or contacts file opened with Quatrelle or imported: what it holds, asked about before
//! anything is added, and the account's calendar or address book it goes to.

use super::*;

/// An account's calendar or address book, by their ids: where a file's events or people go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilePlace {
    pub account: String,
    pub place: String,
}

impl FilePlace {
    /// As the engine takes it; nothing known yet, where new ones go.
    pub(crate) fn as_file_into(&self) -> quatrelle_engine::FileInto<'_> {
        let given = |s: &'_ str| !s.is_empty();
        quatrelle_engine::FileInto {
            account: Some(self.account.as_str()).filter(|a| given(a)),
            place: Some(self.place.as_str()).filter(|p| given(p) && given(&self.account)),
        }
    }

    /// A command's params with it.
    pub(crate) fn params(&self, path: &str) -> serde_json::Value {
        let into = self.as_file_into();
        let mut params = json!({"path": path});
        for (key, value) in [("account", into.account), ("place", into.place)] {
            if let Some(value) = value {
                params[key] = json!(value);
            }
        }
        params
    }
}

/// What a calendar or contacts file opened with Quatrelle holds, as `file.open` answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileHolds {
    /// Where the file is, and its own name.
    pub path: String,
    pub name: String,
    /// A calendar file (its events), else a contacts file (its people).
    pub calendar: bool,
    /// How many would be added, and the first few's titles or names.
    pub count: u64,
    pub titles: Vec<String>,
    /// Those left out: already there, not readable, past the most one file adds.
    pub already: u64,
    pub unreadable: u64,
    pub more: u64,
    /// CSV columns nobody recognized, bounded and cleaned before they are shown.
    pub ignored: Vec<String>,
    /// A browser-picked file's bytes, kept for `file.add`; `None` for a native path.
    pub picked: Option<Vec<u8>>,
    /// The calendar or address book they would go to, and its account.
    pub into: String,
    pub account: String,
    /// The same by their ids: what `file.add` is given, another once one is picked.
    pub to: FilePlace,
}

/// One unrecognized column's name, bounded and unable to disguise the consent text.
fn ignored_column(column: &str) -> String {
    column
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        })
        .take(160)
        .collect()
}

impl FileHolds {
    /// From `file.open`'s answer for a calendar or a contacts file.
    pub fn from_answer(v: &serde_json::Value) -> FileHolds {
        let text = |k: &str| v.get(k).and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
        let count = |k: &str| v.get(k).and_then(serde_json::Value::as_u64).unwrap_or(0);
        let titles =
            v.get("titles").and_then(serde_json::Value::as_array).map(|l| l.iter().filter_map(|t| t.as_str().map(str::to_string)).take(5).collect());
        let ignored = v
            .get("ignored")
            .and_then(serde_json::Value::as_array)
            .map(|columns| {
                columns.iter().filter_map(serde_json::Value::as_str).take(256).map(ignored_column).filter(|column| !column.is_empty()).collect()
            })
            .unwrap_or_default();
        FileHolds {
            path: text("path"),
            name: text("name"),
            calendar: text("kind") == "calendar",
            count: count("count"),
            titles: titles.unwrap_or_default(),
            already: count("already"),
            unreadable: count("unreadable"),
            more: count("more"),
            ignored,
            picked: None,
            into: text("into"),
            account: text("account"),
            to: FilePlace { account: text("accountId"), place: text("place") },
        }
    }

    /// From a browser-picked contacts file's answer, with the bytes `file.add` will need again.
    pub fn from_picked_answer(v: &serde_json::Value, name: String, data: Vec<u8>) -> FileHolds {
        let mut held = FileHolds::from_answer(v);
        held.path.clear();
        held.name = name;
        held.picked = Some(data);
        held
    }
}

/// The calendars, or the address books, of every account a file's events or people can go in, each
/// with its name: none shared with the user to be read only, nor the book made for contact groups.
fn places(s: &Session, calendars: bool) -> Vec<(FilePlace, String)> {
    let place = |account: &str, place: &str| FilePlace { account: account.into(), place: place.into() };
    if calendars {
        return crate::pim_dialogs::writable_calendars(s).into_iter().map(|(account, id, name)| (place(&account, &id), name)).collect();
    }
    let accounts = s.accounts.len();
    let books = s.accounts.iter().filter_map(|a| Some((&a.config, &s.pim.get(&a.config.id)?.books)));
    books
        .flat_map(|(a, books)| {
            let into = books.iter().filter(|b| !b.read_only && b.id != quatrelle_engine::GROUPS_BOOK);
            into.map(move |b| (place(&a.id, &b.id), crate::people::book_label(b, &a.email, accounts)))
        })
        .collect()
}

/// Where they go: said, or chosen when there's more than one place. Another picked, the file is
/// read again for what is there already.
fn destination(ui: &mut Ui, f: &FileHolds, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    let all = places(s, f.calendar);
    if all.len() < 2 {
        ui.label(RichText::new(tf!("They go to {place} ({account}).", place = f.into, account = f.account)).color(t.text));
        return;
    }
    let label = ui.label(RichText::new(tl!(if f.calendar { "Calendar" } else { "Address book" })).color(t.dim).small()).id;
    let shown = all.iter().find(|(p, _)| *p == f.to).map_or_else(|| format!("{} ({})", f.into, f.account), |(_, name)| name.clone());
    let width = ui.available_width().min(400.0);
    let list = egui::ComboBox::from_id_salt("file-place").width(width).truncate().selected_text(shown).show_ui(ui, |ui| {
        for (place, name) in &all {
            if ui.selectable_label(*place == f.to, name).clicked() && *place != f.to {
                acts.push(Action::FileInto(place.clone()));
            }
        }
    });
    list.response.labelled_by(label);
}

/// A calendar or contacts file: what it holds, where it would go, and what is left out.
pub(super) fn draw(ui: &mut Ui, f: &mut FileHolds, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(460.0);
    let (most, held) = if f.calendar {
        title(ui, t, "Add these events to your calendar?");
        (quatrelle_engine::MAX_FILE_EVENTS, tf!("Events in {file}: {n}", file = f.name, n = f.count))
    } else {
        title(ui, t, "Add these people to your contacts?");
        (quatrelle_engine::MAX_FILE_CARDS, tf!("People in {file}: {n}", file = f.name, n = f.count))
    };
    ui.label(RichText::new(held).color(t.text));
    for line in &f.titles {
        ui.label(RichText::new(format!("• {}", widgets::shorten(line, 60))).color(t.dim).small());
    }
    ui.add_space(4.0);
    // (Everyone is there already: they may not be in another account.)
    if f.count > 0 || f.already > 0 {
        destination(ui, f, s, t, acts);
    }
    if f.already > 0 {
        ui.label(RichText::new(tf!("Already there, left as they are: {n}", n = f.already)).color(t.dim).small());
    }
    if f.unreadable > 0 {
        ui.label(RichText::new(tf!("Left out because they couldn't be read: {n}", n = f.unreadable)).color(t.dim).small());
    }
    if f.more > 0 {
        ui.label(RichText::new(tf!("Left out because one file adds {max} at most: {n}", max = most, n = f.more)).color(t.dim).small());
        ui.label(RichText::new(tl!("Open the file again afterwards to add them.")).color(t.dim).small());
    }
    if !f.ignored.is_empty() {
        let columns = f.ignored.join(", ");
        egui::ScrollArea::vertical().max_height(96.0).show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(tf!("Ignored columns: {columns}", columns = columns)).color(t.dim).small()).wrap());
        });
    }
    ui.add_space(4.0);
    if f.calendar {
        ui.label(RichText::new(tl!("Nobody is invited: the guests the file names are left out.")).color(t.dim).small());
    }
    ui.label(RichText::new(tl!("Add a file only when you know where it comes from.")).color(t.dim).small());
    let (ok, cancel) = buttons(ui, t, "Add", f.count > 0);
    if ok {
        if let Some(data) = f.picked.take() {
            acts.push(Action::AddPickedContacts(f.name.clone(), data, f.to.clone()));
        } else {
            acts.push(Action::AddFile(f.path.clone(), f.to.clone()));
        }
        return false;
    }
    !cancel
}
