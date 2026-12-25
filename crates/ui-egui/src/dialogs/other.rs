// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Dialogs: previews, calendars and people.

use super::*;
use crate::look::portraits::Place;
use quatrelle_engine::mime::OpenRisk;

mod kinds;
mod shortcut_list;
pub use shortcut_list::ShortcutList;

/// The question before a file opens in another program (a message's attachment, an
/// appointment's or a contact's file): its name and what opening it can do; Open and Cancel.
fn risky_question(ui: &mut Ui, t: &Tokens, name: &str, risk: OpenRisk) -> (bool, bool) {
    ui.set_width(440.0);
    title(ui, t, "Open this file?");
    ui.label(RichText::new(name).font(theme::bold(14.0)).color(t.text));
    ui.add_space(4.0);
    let why = match risk {
        OpenRisk::WebPage => tl!("Opening it in a browser can run its scripts and load content from the internet."),
        OpenRisk::Macros => tl!("It can run macros: open it only if you trust the sender."),
        OpenRisk::Unknown => tl!("Its name doesn't say what kind of file it is: the program that opens it can run what's in it."),
    };
    ui.add(egui::Label::new(RichText::new(why).color(t.dim)).wrap());
    danger_buttons(ui, t, "Open", true)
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

/// A calendar or contacts file: what it holds, where it would go, and what is left out.
fn add_from_file(ui: &mut Ui, f: &mut FileHolds, t: &Tokens, acts: &mut Vec<Action>) -> bool {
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
    if f.count > 0 {
        ui.label(RichText::new(tf!("They go to {place} ({account}).", place = f.into, account = f.account)).color(t.text));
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
            acts.push(Action::AddPickedContacts(f.name.clone(), data));
        } else {
            acts.push(Action::AddFile(f.path.clone()));
        }
        return false;
    }
    !cancel
}

pub(super) fn draw(ui: &mut Ui, d: &mut Dialog, s: &Session, pics: &mut crate::reading::Pictures, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    match d {
        Dialog::ConfirmDeleteContact { uid, name } => {
            ui.set_width(380.0);
            if name.trim().is_empty() {
                title(ui, t, "Delete this contact?");
            } else {
                title(ui, t, &tf!("Delete “{name}”?", name = name));
            }
            ui.label(RichText::new(tl!("This contact will be deleted, along with everything kept about them. This can't be undone.")).color(t.dim));
            let (ok, cancel) = danger_buttons(ui, t, "Delete", true);
            if ok {
                acts.push(Action::Run("contact.delete", json!({"uid": uid})));
                return false;
            }
            !cancel
        }
        // A rule the server runs, deleted there for every program that reads the mailbox: the
        // engine takes it only confirmed, so it's asked here first, naming it.
        Dialog::ConfirmDeleteServerRule { account, id, name, back, replace_copy } => {
            ui.set_width(400.0);
            title(ui, t, &tf!("Delete the rule “{name}” from the server?", name = name));
            ui.label(RichText::new(tl!("The server stops running it, whichever program reads this mailbox. This can't be undone.")).color(t.dim));
            // Exchange deletes it only once Outlook's own copy of the rules is gone (issue #214):
            // one question for both.
            if *replace_copy {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(tl!(
                        "Outlook's own copy of this mailbox's rules is replaced first: the rules Outlook keeps turned off, or runs only while it's open on a computer, will be lost with it."
                    ))
                    .color(t.dim),
                );
            }
            let (ok, cancel) = danger_buttons(ui, t, "Delete", true);
            if ok {
                if *replace_copy {
                    acts.push(Action::Run("rules.replaceOutlookCopy", json!({"account": account})));
                }
                acts.push(Action::Run("rules.server.delete", json!({"account": account, "id": id, "confirmed": true})));
            }
            if (ok || cancel) && *back {
                acts.push(Action::Dialog(Dialog::Rules));
            }
            !(ok || cancel)
        }
        // Delete on an appointment of a series, as Outlook asks: this one, or all of them?
        Dialog::DeleteOccurrence { uid, occurrence, name, copy } => {
            // As wide as its buttons need in the language shown (upstream #376: in Russian the
            // series' word was cut off), 380 at least.
            let need = widgets::primary_button_w(ui, "Cancel")
                + widgets::plain_button_w(ui, "Delete the series")
                + widgets::plain_button_w(ui, "Delete this occurrence")
                + 2.0 * ui.spacing().item_spacing.x;
            ui.set_width(need.ceil().max(380.0));
            title(ui, t, &tf!("Delete “{name}”?", name = name));
            ui.add_space(10.0);
            // A meeting the user organizes with guests: how they're told is asked first (issue
            // #235), unless their server tells them itself.
            let asks = s.find_event_copy(&copy.account, &copy.calendar, uid).is_some_and(|(account, e)| {
                s.organizes(&e.event) && !s.guests_copy(account, e) && !e.event.attendees.is_empty() && !s.server_tells_guests(account)
            });
            let mut keep = true;
            // Deleting can't be taken back: Cancel is the default button (`danger_buttons`).
            button_row(ui, |ui| {
                if widgets::primary_button(ui, "Cancel", t, true).clicked() {
                    keep = false;
                }
                if ui.button(tl!("Delete the series")).clicked() {
                    if asks {
                        acts.push(Action::Dialog(Dialog::CancelMeeting(crate::pim_dialogs::CancelForm::new(uid, name, None, copy))));
                    } else {
                        acts.push(Action::Run("event.delete", copy.named(json!({"uid": uid}))));
                    }
                    keep = false;
                }
                if ui.button(tl!("Delete this occurrence")).clicked() {
                    if asks {
                        acts.push(Action::Dialog(Dialog::CancelMeeting(crate::pim_dialogs::CancelForm::new(uid, name, Some(*occurrence), copy))));
                    } else {
                        acts.push(Action::Run("event.delete", copy.named(json!({"uid": uid, "occurrence": occurrence}))));
                    }
                    keep = false;
                }
            });
            keep && !enter(ui)
        }
        Dialog::OpenShare { link, server, path, always } => {
            ui.set_width(460.0);
            title(ui, t, "Open a network share?");
            ui.label(RichText::new(tf!("This link opens {path} on the server {server}.", path = path, server = server)).color(t.text));
            ui.add_space(4.0);
            ui.label(
                RichText::new(tl!("The server can ask for your sign-in: open a share only when you trust the person who sent the link."))
                    .color(t.dim)
                    .small(),
            );
            // A program there is never started from a link, whoever the server is.
            if quatrelle_engine::mime::share_runs_code(link) {
                ui.add_space(4.0);
                ui.label(RichText::new(tl!("This file could run a program: it is shown in its folder, not opened.")).color(t.dim).small());
            }
            ui.add_space(6.0);
            ui.checkbox(always, tl!("Don't ask again for this server"));
            let (ok, cancel) = danger_buttons(ui, t, "Open", true);
            if ok {
                if *always {
                    acts.push(Action::Run("link.trustShareServer", json!({"server": server})));
                }
                acts.push(Action::OpenShare(link.clone()));
                return false;
            }
            !cancel
        }
        Dialog::RiskyAttachment { key, index, name, risk } => {
            let (ok, cancel) = risky_question(ui, t, name, *risk);
            if ok {
                acts.push(Action::InWindow(key.clone(), Box::new(Action::OpenAttachmentNow(*index))));
                return false;
            }
            !cancel
        }
        Dialog::RiskyComposeAttachment { compose, index, name, risk } => {
            let (ok, cancel) = risky_question(ui, t, name, *risk);
            if ok {
                acts.push(Action::ForCompose(*compose, Box::new(Action::OpenComposeAttachmentNow(*index))));
                return false;
            }
            !cancel
        }
        Dialog::RiskyItemFile { item, risk } => {
            let (ok, cancel) = risky_question(ui, t, &item.file_name(), *risk);
            if ok {
                acts.push(Action::OpenItemFileNow(item.clone()));
                return false;
            }
            !cancel
        }
        Dialog::AddFromFile(f) => add_from_file(ui, f, t, acts),
        Dialog::PicturePreview { key, index, name } => {
            let w = (ui.ctx().content_rect().width() * 0.75).clamp(360.0, 1200.0);
            let h = (ui.ctx().content_rect().height() * 0.7).max(240.0);
            ui.set_width(w);
            title(ui, t, name);
            // Its message's text alone here: the picture comes with the whole of it.
            let most = crate::reading::OPENED_PX;
            let fitted = |own: egui::Vec2| crate::reading::fitted(own, vec2(w, h));
            let place = |own| Some(Place { at: fitted(own), near: true });
            let got = if s.text_first(key) {
                crate::reading::Got::Pending
            } else {
                pics.fitting(ui.ctx(), key, *index, crate::reading::Want::Big(most), place)
            };
            match got {
                crate::reading::Got::Ready(tex, own) => {
                    ui.vertical_centered(|ui| ui.add(egui::Image::new(&tex).maintain_aspect_ratio(false).fit_to_exact_size(fitted(own))));
                }
                crate::reading::Got::Pending | crate::reading::Got::Unseen(_) => {
                    ui.vertical_centered(|ui| ui.spinner());
                }
                crate::reading::Got::Failed => {
                    ui.label(RichText::new(tl!("This picture can't be shown.")).color(t.dim));
                }
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(tl!("Open")).clicked() {
                    acts.push(Action::InWindow(key.clone(), Box::new(Action::OpenAttachment(*index))));
                }
                close_row(ui)
            })
            .inner
        }
        Dialog::Preview { title: name, header, text, warning } => {
            let w = (ui.ctx().content_rect().width() * 0.7).clamp(360.0, 900.0);
            ui.set_width(w);
            title(ui, t, name);
            if let Some(warning) = warning {
                crate::reading::sender_warning(t, ui, warning);
            }
            for (k, v) in header.iter() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(k.as_str()).color(t.dim).small());
                    ui.label(RichText::new(v.as_str()).small());
                });
            }
            ui.add_space(6.0);
            let h = (ui.ctx().content_rect().height() * 0.6).max(200.0);
            egui::ScrollArea::both().max_height(h).auto_shrink([false, true]).show(ui, |ui| {
                let mut shown = text.as_str();
                ui.add(
                    egui::TextEdit::multiline(&mut shown).font(egui::FontId::monospace(13.0)).desired_width(f32::INFINITY).frame(egui::Frame::NONE),
                );
            });
            ui.add_space(6.0);
            button_row(ui, |ui| {
                let keep = !ui.button(tl!("Close")).clicked() && !enter(ui);
                if ui.button(tl!("Copy")).clicked() {
                    ui.ctx().copy_text(text.clone());
                }
                keep
            })
        }
        Dialog::Certificate { account, path, data, password } => {
            ui.set_width(420.0);
            let unlock = path.is_empty() && data.is_none();
            title(ui, t, if unlock { "Unlock certificate" } else { "Import certificate" });
            let file = path.rsplit(['/', '\\']).next().unwrap_or(path.as_str()).to_string();
            let ask = if unlock {
                tl!("Your certificate's password, to use it in this browser until the page is closed:").to_string()
            } else {
                tf!("The password {file} was saved with:", file = file)
            };
            ui.add(egui::Label::new(RichText::new(ask).color(t.dim)).wrap());
            ui.add_space(8.0);
            let r = crate::look::secret_box::add(ui, egui::TextEdit::singleline(&mut *password.0).desired_width(f32::INFINITY), None);
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(if cfg!(target_arch = "wasm32") {
                        tl!("The browser keeps the file, locked with its password; the password itself isn't kept.")
                    } else {
                        tl!("Its private key is kept in the system's keychain, not in Quatrelle's files.")
                    })
                    .color(t.faint)
                    .small(),
                )
                .wrap(),
            );
            let (ok, cancel) = buttons(ui, t, if unlock { "Unlock" } else { "Import" }, true);
            if ok {
                let params = match data {
                    Some(d) => json!({"account": account, "data": d, "password": password.0.as_str()}),
                    None if unlock => json!({"account": account, "kept": true, "password": password.0.as_str()}),
                    None => json!({"account": account, "path": path, "password": password.0.as_str()}),
                };
                acts.push(Action::Run("security.import", params));
                return false;
            }
            !cancel
        }
        Dialog::SmartCard { account, module, pin } => smart_card(ui, s, t, acts, account, module, pin),
        Dialog::SubscribeCalendar { url, name, google, error } => {
            ui.set_width(440.0);
            title(ui, t, "Subscribe to a calendar");
            if google.is_some() {
                let how = tl!(
                    "With an app password, Google lets mail apps read mail only, not the calendar. Its secret address shows it here, read-only: in Google Calendar's settings on the web, pick your calendar, then Integrate calendar, and copy the secret address in iCal format. Anyone who has that address can read the calendar."
                );
                ui.add(egui::Label::new(RichText::new(how).color(t.text)).wrap());
                ui.add_space(4.0);
                if ui.link(tl!("Open Google Calendar's settings")).clicked() {
                    acts.push(Action::OpenUrl("https://calendar.google.com/calendar/r/settings".into()));
                }
                ui.add_space(8.0);
            }
            ui.add(
                egui::Label::new(
                    RichText::new(tl!(
                        "Paste the calendar's link (iCal or webcal://). It shows beside yours, read-only, and is read again every few hours."
                    ))
                    .color(t.dim),
                )
                .wrap(),
            );
            ui.add_space(8.0);
            let r = ui.add(egui::TextEdit::singleline(url).hint_text("webcal://example.com/calendar.ics").desired_width(f32::INFINITY));
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            ui.add_space(6.0);
            ui.label(RichText::new(tl!("Name (optional)")).color(t.dim).small());
            ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
            if let Some(e) = error {
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(e.as_str()).color(t.danger).small()).wrap());
            }
            let ready = quatrelle_engine::model::pim::calendar_link(url).is_some();
            let (ok, cancel) = buttons(ui, t, "Subscribe", ready);
            if ok {
                let mut v = json!({"url": url.trim(), "name": name.trim()});
                if let (Some(account), Some(v)) = (google, v.as_object_mut()) {
                    v.insert("account".into(), json!(account));
                }
                acts.push(Action::Submit("calendar.subscribe", v));
            }
            !cancel
        }
        Dialog::Event(f) => crate::pim_dialogs::event(ui, f, s, t, acts),
        // A picture only where the card keeps one (upstream issue #307).
        Dialog::Contact(f) => {
            let pictures = s.keeps_contact_picture(None, f.uid.as_deref());
            crate::pim_dialogs::contact(ui, f, pictures, false, t, acts)
        }
        Dialog::Snooze(f) => crate::pim_dialogs::snooze(ui, f, s, t, acts),
        Dialog::CancelMeeting(f) => crate::pim_dialogs::cancel(ui, f, t, acts),
        Dialog::Shortcuts(f) => shortcut_list::draw(ui, f, t),
        Dialog::Print(f) => print(ui, f, s, t, acts),
        // Every other kind is shown by its own group (`body`).
        _ => true,
    }
}

/// A certificate on a smart card: the card's module and PIN, the certificates it has, one chosen.
fn smart_card(
    ui: &mut Ui,
    s: &Session,
    t: &Tokens,
    acts: &mut Vec<Action>,
    account: &str,
    module: &mut String,
    pin: &mut quatrelle_engine::model::Secret,
) -> bool {
    ui.set_width(460.0);
    title(ui, t, "Use a smart card");
    ui.add(egui::Label::new(RichText::new(tl!("The module your card came with (OpenSC's reads most cards):")).color(t.dim)).wrap());
    ui.add_space(4.0);
    ui.add(egui::TextEdit::singleline(module).hint_text("opensc-pkcs11").desired_width(f32::INFINITY));
    ui.add_space(8.0);
    ui.label(RichText::new(tl!("The card's PIN")).color(t.dim));
    let r = crate::look::secret_box::add(ui, egui::TextEdit::singleline(&mut *pin.0).desired_width(f32::INFINITY), None);
    ui.add_space(8.0);
    let search = s.card_search();
    ui.horizontal(|ui| {
        let ready = !module.trim().is_empty() && !search.searching;
        // Enter in the PIN looks for the certificates (taken, so the dialog's Close isn't pressed).
        let enter = r.lost_focus() && ready && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        if ui.add_enabled(ready, egui::Button::new(tl!("Find certificates"))).clicked() || enter {
            acts.push(Action::Run("security.findKeys", json!({"module": module.trim(), "pin": pin.0.as_str()})));
        }
        if cfg!(target_os = "macos") && ui.add_enabled(!search.searching, egui::Button::new(tl!("Look in the Keychain"))).clicked() {
            acts.push(Action::Run("security.findKeys", json!({"keychain": true})));
        }
    });
    if search.searching {
        ui.add_space(6.0);
        ui.label(RichText::new(tl!("Looking…")).color(t.faint).small());
    }
    if let Some(e) = &search.error {
        ui.add_space(6.0);
        ui.add(egui::Label::new(RichText::new(tl!(e)).color(t.danger).small()).wrap());
    }
    let mut chosen = false;
    for (i, k) in search.keys.iter().enumerate() {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let info = quatrelle_engine::smime::cert::info(&k.cert).ok();
            ui.vertical(|ui| {
                ui.label(RichText::new(&k.label).color(t.text));
                if let Some(info) = &info {
                    let who = info.emails.first().cloned().unwrap_or_else(|| info.name.clone());
                    ui.label(RichText::new(format!("{who} · {} · {}", info.issuer, info.key)).color(t.faint).small());
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tl!("Use")).clicked() {
                    acts.push(Action::Run("security.useKey", json!({"account": account, "index": i, "pin": pin.0.as_str()})));
                    chosen = true;
                }
            });
        });
    }
    ui.add_space(4.0);
    ui.add(
        egui::Label::new(RichText::new(tl!("The key stays on the card; its PIN is kept in the system's keychain.")).color(t.faint).small()).wrap(),
    );
    !chosen && close_row(ui)
}

impl Dialog {
    /// The preview of an attachment, from `attachment.preview`'s answer; or a message's
    /// headers, from `message.headers`'.
    pub fn preview(v: &serde_json::Value, clock: &quatrelle_engine::model::dates::Clock) -> Dialog {
        let get = |k: &str| v.get(k).and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        let mut header = Vec::new();
        if get("kind") == "message" {
            header.push((tl!("From").to_string(), get("from")));
            header.push((tl!("To").to_string(), get("to")));
            if let Some(d) = v.get("date").and_then(serde_json::Value::as_i64).filter(|d| *d > 0) {
                header.push((tl!("Date").to_string(), crate::i18n::date(&quatrelle_engine::model::dates::full_time(d, clock))));
            }
        }
        let mut text = get("text");
        if v.get("truncated").and_then(serde_json::Value::as_bool).unwrap_or(false) {
            text.push_str("\n… (the rest isn't shown: open the file to see it all)");
        }
        let title = match get("kind").as_str() {
            "headers" => tl!("Message headers").to_string(),
            "message" if !get("subject").is_empty() => get("subject"),
            _ => get("name"),
        };
        let warning = v.get("warning").and_then(|w| serde_json::from_value(w.clone()).ok());
        Dialog::Preview { title, header, text, warning }
    }
}

/// File › Print in Calendar, People and Tasks (Ctrl+P there), as Outlook's print page asks it:
/// the calendar's style (a day, a week or a month to a page, or a list) and its first and last
/// days; the people or tasks listed, or the one picked alone.
#[derive(Clone, Debug)]
pub struct PrintForm {
    pub module: quatrelle_engine::Module,
    pub style: quatrelle_engine::CalStyle,
    /// The first and last days, `YYYY-MM-DD`.
    pub from: String,
    pub to: String,
    /// The people listed (uids, in their order).
    pub listed: Vec<String>,
    /// The task list shown: its id, its search, the completed ones too.
    pub list: (String, String, bool),
    /// The one picked (a contact's or a task's uid), if any.
    pub picked: Option<String>,
    /// It alone, not the list.
    pub only_picked: bool,
    pub error: Option<String>,
}

impl PrintForm {
    fn new(module: quatrelle_engine::Module) -> PrintForm {
        PrintForm {
            module,
            style: quatrelle_engine::CalStyle::Day,
            from: String::new(),
            to: String::new(),
            listed: Vec::new(),
            list: Default::default(),
            picked: None,
            only_picked: false,
            error: None,
        }
    }

    /// The calendar's days `first` to `last` in a style.
    pub fn calendar(first: i64, last: i64, style: quatrelle_engine::CalStyle) -> PrintForm {
        let day = quatrelle_engine::model::dates::day_string;
        PrintForm { style, from: day(first), to: day(last), ..PrintForm::new(quatrelle_engine::Module::Calendar) }
    }

    /// The people listed, or the one picked.
    pub fn people(listed: Vec<String>, picked: Option<String>) -> PrintForm {
        PrintForm { listed, picked, ..PrintForm::new(quatrelle_engine::Module::People) }
    }

    /// The tasks listed, or the one picked.
    pub fn tasks(list: &str, query: &str, completed: bool, picked: Option<String>) -> PrintForm {
        PrintForm { list: (list.to_string(), query.to_string(), completed), picked, ..PrintForm::new(quatrelle_engine::Module::Tasks) }
    }

    /// What it prints.
    fn what(&self) -> crate::PrintWhat {
        use crate::PrintWhat;
        use quatrelle_engine::Module;
        match (self.module, self.picked.clone().filter(|_| self.only_picked)) {
            (Module::Calendar, _) => PrintWhat::Calendar { from: self.from.trim().into(), to: self.to.trim().into(), style: self.style },
            (Module::People, Some(uid)) => PrintWhat::Contact(uid),
            (Module::People, None) => PrintWhat::People(self.listed.clone()),
            (_, Some(uid)) => PrintWhat::Task(uid),
            (_, None) => PrintWhat::Tasks { list: self.list.0.clone(), query: self.list.1.clone(), completed: self.list.2 },
        }
    }
}

fn print(ui: &mut Ui, f: &mut PrintForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    use quatrelle_engine::{CalStyle, Module};
    ui.set_width(400.0);
    title(ui, t, "Print");
    match f.module {
        Module::Calendar => {
            ui.label(RichText::new(tl!("Style")).color(t.dim));
            ui.horizontal(|ui| {
                for (style, label) in [(CalStyle::Day, "Day"), (CalStyle::Week, "Week"), (CalStyle::Month, "Month"), (CalStyle::List, "List")] {
                    if ui.selectable_label(f.style == style, tl!(label)).clicked() {
                        f.style = style;
                    }
                }
            });
            ui.add_space(6.0);
            let today = quatrelle_engine::model::dates::today(&s.clock);
            egui::Grid::new("print-days").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                ui.label(tl!("From"));
                crate::pim_dialogs::pickers::date(ui, t, "print-from", &mut f.from, today);
                ui.end_row();
                ui.label(tl!("To"));
                crate::pim_dialogs::pickers::date(ui, t, "print-to", &mut f.to, today);
                ui.end_row();
            });
        }
        Module::People | Module::Tasks => {
            let (all, one) = if f.module == Module::People {
                ("Everyone listed", "The selected contact only")
            } else {
                ("Every task listed, as shown", "The selected task only")
            };
            ui.radio_value(&mut f.only_picked, false, tl!(all));
            ui.add_enabled_ui(f.picked.is_some(), |ui| ui.radio_value(&mut f.only_picked, true, tl!(one)));
        }
        _ => {}
    }
    if let Some(e) = &f.error {
        ui.label(RichText::new(e.as_str()).color(t.danger).small());
    }
    let (ok, cancel) = buttons(ui, t, "Print", true);
    if ok {
        let what = f.what();
        // The days are checked first: what's wrong with them is said here, the window kept.
        if let crate::PrintWhat::Calendar { from, to, style } = &what
            && let Err(e) = s.calendar_print_of(&json!({"from": from, "to": to, "style": style.code()}))
        {
            f.error = Some(e.to_string());
            return true;
        }
        acts.push(Action::PrintItem(what));
        return false;
    }
    !cancel
}
