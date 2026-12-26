// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The print page's choices, down its side: the printer and how many copies, what is printed and
//! in which style, which pages, on which sides, how the pages are set up (kept for each style),
//! and the attachments.

use egui::{ComboBox, Id};
use quatrelle_engine::PageMark;
use quatrelle_engine::model::dates;
use serde_json::{Value, json};

use super::attached::{Attached, Printed};
use super::*;

pub(super) fn show(ui: &mut Ui, s: &Session, page: &mut PrintPage, t: &Tokens, acts: &mut Vec<Action>) {
    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
    title(ui, t);
    head(ui, page, t);
    if !page.downloads {
        printer(ui, page, t);
    }
    what(ui, s, page, t);
    pages(ui, page, t);
    setup(ui, page, t, acts);
    files(ui, page, t);
    ui.add_space(8.0);
    others(ui, page, t);
}

/// The name of a group of choices.
fn group(ui: &mut Ui, t: &Tokens, name: &str) -> Id {
    ui.add_space(10.0);
    ui.label(RichText::new(name).font(theme::bold(13.0)).color(t.text)).id
}

/// Print, how many copies, and how it goes.
fn head(ui: &mut Ui, page: &mut PrintPage, t: &Tokens) {
    // In the browser, the PDF is what's printed: from the viewer it opens in.
    if page.downloads {
        if widgets::accent_button(ui, Icon::Print, "Download as a PDF", t, ready(page)).clicked() {
            page.ask = Some(Ask::Save);
        }
        line(ui, tl!("It's printed from the PDF viewer it opens in"), t.dim);
        return error(ui, page, t);
    }
    // No way to the printers but the system's window.
    if page.printers == Printers::NoWay {
        if page.window {
            if widgets::accent_button(ui, Icon::Print, "Print…", t, ready(page)).clicked() {
                page.ask = Some(Ask::Window);
            }
            line(ui, tl!("The system's window asks which printer, and how many copies"), t.dim);
        } else {
            line(ui, tl!("There's no way to a printer from here: save a PDF, and print it from its viewer"), t.dim);
        }
        return error(ui, page, t);
    }
    ui.horizontal(|ui| {
        if page.sending {
            ui.add(egui::Spinner::new().color(t.accent));
            ui.label(tl!("Sending to the printer…"));
            if ui.button(tl!("Cancel")).clicked() {
                page.ask = Some(Ask::Stop);
            }
            return;
        }
        // Never one nobody chose: a printer on the network announces itself.
        let on = page.has_printer() && ready(page);
        let print = widgets::accent_button(ui, Icon::Print, "Print", t, on);
        if print.clicked() {
            page.ask = Some(Ask::Print);
        }
        // Ctrl+P, then Enter: the keyboard is on Print once there's something to print, as Outlook's
        // page has it, unless something else has it already. It comes back after the pages were
        // laid out again: a button that can't be pressed lets go of it.
        if on {
            page.keyboard_on_print = print.has_focus();
        } else if std::mem::take(&mut page.keyboard_on_print) {
            page.keyboard_to_print = true;
        }
        if on && page.keyboard_to_print {
            page.keyboard_to_print = false;
            if ui.ctx().memory(|m| m.focused().is_none()) {
                print.request_focus();
            }
        }
        ui.add_space(4.0);
        let label = ui.label(RichText::new(tl!("Copies")).color(t.dim)).id;
        ui.add(egui::DragValue::new(&mut page.copies).range(1..=quatrelle_engine::print::MAX_COPIES).speed(0.05)).labelled_by(label);
    });
    if let Some(n) = page.count().filter(|_| !page.sending) {
        let said = if n == 1 { tl!("1 page").to_string() } else { tf!("{n} pages", n = n) };
        line(ui, &said, t.dim);
    }
    if page.printer.is_none() && matches!(&page.printers, Printers::Found(p) if !p.is_empty()) {
        line(ui, tl!("No printer is chosen: pick the one to print on"), t.text);
    }
    error(ui, page, t);
}

/// Whether what's shown can be sent, as it is.
fn ready(page: &PrintPage) -> bool {
    page.up_to_date() && page.picked().is_ok()
}

fn error(ui: &mut Ui, page: &PrintPage, t: &Tokens) {
    for e in [&page.broken, &page.error].into_iter().flatten() {
        line(ui, e, t.danger);
    }
    if page.left_out > 0 {
        line(ui, &tf!("{n} of the messages aren't in it: their text isn't on this computer", n = page.left_out), t.warn);
    }
    if page.alone {
        line(ui, tl!("A message here is too complex to be printed as it reads: only its text is"), t.warn);
    }
    if page.cut {
        line(ui, &tf!("Only its first {n} pages are here: one document holds no more", n = quatrelle_engine::print::MAX_PAGES), t.warn);
    }
}

/// Which printer.
fn printer(ui: &mut Ui, page: &mut PrintPage, t: &Tokens) {
    if page.printers == Printers::NoWay {
        return;
    }
    let label = group(ui, t, tl!("Printer"));
    ui.horizontal(|ui| {
        match &page.printers {
            Printers::Found(list) if !list.is_empty() => {
                let shown = page.printer.as_deref().map(shown_name).unwrap_or_else(|| tl!("Choose a printer").to_string());
                let mut picked = None;
                let combo =
                    ComboBox::from_id_salt("print-printer").width(ui.available_width() - 34.0).truncate().selected_text(shown).show_ui(ui, |ui| {
                        for p in list {
                            let on = page.printer.as_deref() == Some(p.id.as_str());
                            let name = shown_name(&p.id);
                            let name = if p.default { tf!("{name} (default)", name = name) } else { name };
                            if ui.selectable_label(on, name).clicked() && !on {
                                picked = Some(p.id.clone());
                            }
                        }
                    });
                combo.response.labelled_by(label);
                if let Some(id) = picked {
                    page.choose(&id);
                }
            }
            Printers::Found(_) => line(ui, tl!("This computer has no printer"), t.dim),
            Printers::Unknown => line(ui, tl!("The printers couldn't be looked for"), t.danger),
            _ => {
                ui.add(egui::Spinner::new().size(14.0).color(t.dim));
                ui.label(RichText::new(tl!("Looking for the printers…")).color(t.dim));
            }
        }
        if widgets::tiny_icon_button(ui, Icon::Sync, "Look for printers again", t).clicked() {
            page.ask = Some(Ask::Printers);
        }
    });
}

/// A printer's name on screen: on one line, nothing in it that hides or turns what it says (one
/// on the network chose it).
pub(crate) fn shown_name(id: &str) -> String {
    quatrelle_engine::model::pim::teams::short_line(&id.replace('_', " "), 60)
}

/// What's printed, in which style.
fn what(ui: &mut Ui, s: &Session, page: &mut PrintPage, t: &Tokens) {
    let before = (page.what.style(), page.changed);
    match &mut page.what {
        What::Mail { open, selected, table, only_selected } => {
            // A message's own window prints that message.
            if page.at != Place::Main {
                return;
            }
            group(ui, t, tl!("Style"));
            let memo = open.is_some() || !selected.is_empty();
            ui.horizontal(|ui| {
                if ui.add_enabled(memo, egui::Button::selectable(!*table, tl!("Memo"))).clicked() {
                    *table = false;
                }
                if ui.add(egui::Button::selectable(*table, tl!("Table"))).clicked() {
                    *table = true;
                }
            });
            if *table {
                page.changed |= ui.radio_value(only_selected, false, tl!("The whole list")).changed();
                let n = selected.len();
                ui.add_enabled_ui(n > 0, |ui| {
                    page.changed |= ui.radio_value(only_selected, true, tf!("The selected messages ({n})", n = n)).changed();
                });
            } else if selected.len() > 1 {
                line(ui, &tf!("The {n} selected messages, each on a new page", n = selected.len()), t.dim);
            }
        }
        What::Calendar { from, to, style } => {
            let label = group(ui, t, tl!("Style"));
            let combo = ComboBox::from_id_salt("print-style").width(ui.available_width()).selected_text(tl!(style_name(*style))).show_ui(ui, |ui| {
                for x in CalStyle::ALL {
                    ui.selectable_value(style, x, tl!(style_name(x)));
                }
            });
            combo.response.labelled_by(label);
            let today = dates::today(&s.clock);
            let was = (from.clone(), to.clone());
            egui::Grid::new("print-days").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                ui.label(tl!("From"));
                crate::pim_dialogs::pickers::date(ui, t, "print-from", from, today);
                ui.end_row();
                ui.label(tl!("To"));
                crate::pim_dialogs::pickers::date(ui, t, "print-to", to, today);
                ui.end_row();
            });
            page.changed |= was != (from.clone(), to.clone());
        }
        What::People { picked, only_picked, .. } => {
            group(ui, t, tl!("Style"));
            page.changed |= one_or_all(ui, only_picked, picked.is_some(), ("Everyone listed", "The selected contact only"));
        }
        What::Tasks { picked, only_picked, .. } => {
            group(ui, t, tl!("Style"));
            page.changed |= one_or_all(ui, only_picked, picked.is_some(), ("Every task listed, as shown", "The selected task only"));
        }
        What::Form { .. } => {}
    }
    page.changed |= before.0 != page.what.style();
}

fn one_or_all(ui: &mut Ui, only: &mut bool, picked: bool, (all, one): (&str, &str)) -> bool {
    let a = ui.radio_value(only, false, tl!(all)).changed();
    let b = ui.add_enabled_ui(picked, |ui| ui.radio_value(only, true, tl!(one)).changed()).inner;
    a || b
}

fn style_name(style: CalStyle) -> &'static str {
    match style {
        CalStyle::Day => "Day",
        CalStyle::Week => "Week",
        CalStyle::Month => "Month",
        CalStyle::TriFold => "Day, tasks and week in three columns",
        CalStyle::List => "List",
    }
}

/// Which pages, and on which sides of the paper.
fn pages(ui: &mut Ui, page: &mut PrintPage, t: &Tokens) {
    group(ui, t, tl!("Pages"));
    ui.radio_value(&mut page.some, false, tl!("All pages"));
    ui.horizontal(|ui| {
        let some = ui.radio_value(&mut page.some, true, tl!("Pages")).id;
        let field = ui
            .add(egui::TextEdit::singleline(&mut page.ranges).desired_width(ui.available_width()).char_limit(200).hint_text("1-3, 5"))
            .labelled_by(some);
        if field.changed() {
            page.some = true;
        }
    });
    if let Err(wrong) = page.picked().map(|_| ()) {
        line(ui, tl!(wrong), t.danger);
    }
    // Not where the printer says it prints on one side, nor where the system's window asks it.
    let both = page.abilities.as_ref().and_then(|a| a.two_sided) != Some(false);
    if page.downloads || page.printers == Printers::NoWay || !both {
        return;
    }
    let label = group(ui, t, tl!("Sides"));
    let name = |s: Sides| match s {
        Sides::One => tl!("One side"),
        Sides::LongEdge => tl!("Both sides, turned on the long edge"),
        Sides::ShortEdge => tl!("Both sides, turned on the short edge"),
    };
    let combo = ComboBox::from_id_salt("print-sides").width(ui.available_width()).truncate().selected_text(name(page.sides)).show_ui(ui, |ui| {
        for x in [Sides::One, Sides::LongEdge, Sides::ShortEdge] {
            ui.selectable_value(&mut page.sides, x, name(x));
        }
    });
    combo.response.labelled_by(label);
}

/// A paper's name and size, in millimetres or, where Letter is the paper, inches.
fn paper_name(code: &str, inches: bool) -> String {
    let name = match code {
        "a4" => "A4",
        "a3" => "A3",
        "a5" => "A5",
        "b5" => "B5 (JIS)",
        "letter" => tl!("Letter (US)"),
        "legal" => tl!("Legal (US)"),
        "executive" => tl!("Executive (US)"),
        "tabloid" => tl!("Tabloid (US)"),
        other => other,
    };
    let Some((w, h)) = Paper::named(code).map(Paper::tenths_of_mm) else { return name.to_string() };
    if inches {
        let inch = |v: u32| {
            let s = format!("{:.2}", f64::from(v) / 254.0);
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        };
        format!("{name}, {} × {} in", inch(w), inch(h))
    } else {
        format!("{name}, {} × {} mm", w.div_euclid(10), h.div_euclid(10))
    }
}

/// The margins offered by name, in tenths of a millimetre.
const MARGINS: [(&str, u16); 3] = [("Narrow", 100), ("Normal", 200), ("Wide", 300)];

fn margins_name(name: &str) -> &'static str {
    match name {
        "Narrow" => crate::i18n::tc("margins", "Narrow"),
        "Normal" => crate::i18n::tc("margins", "Normal"),
        _ => crate::i18n::tc("margins", "Wide"),
    }
}

/// How the style's pages are set up: each change is kept, for this style.
fn setup(ui: &mut Ui, page: &mut PrintPage, t: &Tokens, acts: &mut Vec<Action>) {
    let style = page.what.style();
    let inches = page.paper == Paper::LETTER;
    let mut change = |v: Value| {
        let mut v = v;
        v["style"] = json!(style);
        acts.push(Action::Run("print.pageSetup", v));
    };
    group(ui, t, tl!("Page setup"));
    ui.horizontal(|ui| {
        for (landscape, name) in [(false, tl!("Portrait")), (true, tl!("Landscape"))] {
            if ui.add(egui::Button::selectable(page.setup.landscape == landscape, name)).clicked() && page.setup.landscape != landscape {
                change(json!({"landscape": landscape}));
            }
        }
    });
    let used = page.paper_used().code().unwrap_or("a4");
    let wide = ui.available_width();
    let label = ui.label(RichText::new(tl!("Paper")).color(t.dim).size(12.0)).id;
    let combo = ComboBox::from_id_salt("print-paper").width(wide).truncate().selected_text(paper_name(used, inches)).show_ui(ui, |ui| {
        let offered = |code: &str| page.abilities.as_ref().is_none_or(|a| a.papers.is_empty() || a.papers.contains(&code));
        for (code, ..) in Paper::SIZES.iter().filter(|(c, ..)| offered(c) || *c == used) {
            if ui.selectable_label(used == *code, paper_name(code, inches)).clicked() {
                change(json!({"paper": code}));
            }
        }
    });
    combo.response.labelled_by(label);
    let label = ui.label(RichText::new(tl!("Margins")).color(t.dim).size(12.0)).id;
    let now = MARGINS.iter().find(|(_, m)| page.setup.margins == [*m; 4]);
    let combo =
        ComboBox::from_id_salt("print-margins").width(wide).selected_text(now.map_or(tl!("My own"), |(n, _)| margins_name(n))).show_ui(ui, |ui| {
            for (name, m) in MARGINS {
                if ui.selectable_label(page.setup.margins == [m; 4], margins_name(name)).clicked() {
                    change(json!({"margins": f64::from(m) / 10.0}));
                }
            }
        });
    combo.response.labelled_by(label);
    // How a message's body is printed: as it reads, or its text alone.
    if matches!(page.what, What::Mail { table: false, .. }) {
        let mut text = page.setup.text;
        let said = tl!("Without its layout, its pictures and its colours");
        if ui.checkbox(&mut text, tl!("Text only")).on_hover_text(said).changed() {
            change(json!({"text": text}));
        }
        let mut links = page.setup.links && !text;
        if ui.add_enabled(!text, egui::Checkbox::new(&mut links, tl!("The addresses of links, beside them"))).changed() {
            change(json!({"links": links}));
        }
    }
    let more = if page.more { tl!("Fewer choices") } else { tl!("More choices…") };
    if ui.add(egui::Button::new(more).frame(false)).clicked() {
        page.more = !page.more;
    }
    if !page.more {
        return;
    }
    // Each margin by itself.
    let unit = if inches { 254.0 } else { 10.0 };
    egui::Grid::new("print-margin-each").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
        for (key, name) in [("top", tl!("Top")), ("bottom", tl!("Bottom")), ("left", tl!("Left")), ("right", tl!("Right"))] {
            let i = match key {
                "top" => 0,
                "right" => 1,
                "bottom" => 2,
                _ => 3,
            };
            let mut v = f64::from(page.setup.margins[i]) / unit;
            let label = ui.label(name).id;
            let field = egui::DragValue::new(&mut v)
                .range(0.0..=f64::from(quatrelle_engine::MARGIN_MAX) / unit)
                .speed(if inches { 0.01 } else { 0.2 })
                .max_decimals(if inches { 2 } else { 1 })
                .suffix(if inches { " in" } else { " mm" })
                .update_while_editing(false);
            if ui.add(field).labelled_by(label).changed() {
                change(json!({"margins": {key: v * unit / 10.0}}));
            }
            ui.end_row();
        }
    });
    for (key, name, marks) in [("header", tl!("Over each page"), &page.setup.header), ("footer", tl!("Under each page"), &page.setup.footer)] {
        ui.label(RichText::new(name).color(t.dim).size(12.0));
        for (i, place) in [tl!("Left"), tl!("Middle"), tl!("Right")].into_iter().enumerate() {
            if let Some(new) = mark(ui, (key, i), place, &marks[i]) {
                let mut all: Vec<Value> = marks.iter().map(PageMark::to_value).collect();
                if let Some(slot) = all.get_mut(i) {
                    *slot = new.to_value();
                }
                change(json!({key: all}));
            }
        }
    }
    if ui.button(tl!("As it was at first")).clicked() {
        change(json!({"reset": true}));
    }
}

/// What's said at one place over or under each page; the new choice, once made.
fn mark(ui: &mut Ui, (key, i): (&str, usize), place: &str, now: &PageMark) -> Option<PageMark> {
    let name = |m: &PageMark| match m {
        PageMark::None => tl!("Nothing"),
        PageMark::Page => tl!("The page number"),
        PageMark::PageOf => tl!("The page number and how many"),
        PageMark::Date => tl!("The day and time it's printed"),
        PageMark::Name => tl!("My name"),
        PageMark::Title => tl!("The title"),
        PageMark::Text(_) => tl!("My own text"),
    };
    let mut new = None;
    let typed = Id::unique(("print-mark", key, i));
    ui.horizontal(|ui| {
        let label = ui.add_sized([58.0, 20.0], egui::Label::new(place).truncate()).id;
        // Being typed: its box stays while it's still empty.
        let typing: Option<String> = ui.data(|d| d.get_temp(typed));
        let shown = if typing.is_some() { tl!("My own text") } else { name(now) };
        let combo = ComboBox::from_id_salt((key, i)).width(ui.available_width()).truncate().selected_text(shown).show_ui(ui, |ui| {
            for (_, m) in PageMark::PLAIN {
                if ui.selectable_label(typing.is_none() && *now == m, name(&m)).clicked() {
                    ui.data_mut(|d| d.remove::<String>(typed));
                    new = Some(m);
                }
            }
            if ui.selectable_label(typing.is_some() || matches!(now, PageMark::Text(_)), tl!("My own text")).clicked() && typing.is_none() {
                let text = if let PageMark::Text(t) = now { t.clone() } else { String::new() };
                ui.data_mut(|d| d.insert_temp(typed, text));
            }
        });
        combo.response.labelled_by(label);
    });
    let text = if let PageMark::Text(t) = now { Some(t.clone()) } else { None };
    let typing: Option<String> = ui.data(|d| d.get_temp(typed));
    if let Some(mut text) = typing.or(text) {
        let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(f32::INFINITY).char_limit(quatrelle_engine::PAGE_TEXT_MAX));
        widgets::named(ui, &field, tl!("My own text"), true, None);
        if field.changed() {
            ui.data_mut(|d| d.insert_temp(typed, text.clone()));
        }
        // Kept once it's left, not at each letter.
        if field.lost_focus() {
            ui.data_mut(|d| d.remove::<String>(typed));
            new = Some(PageMark::text(&text));
        }
    }
    new.filter(|m| m != now)
}

/// The attachments printed too: how each will.
fn files(ui: &mut Ui, page: &mut PrintPage, t: &Tokens) {
    let Some(memo) = page.what.with_files() else { return };
    let names = memo.files.clone();
    group(ui, t, tl!("Attachments"));
    let label = if names.len() == 1 { tl!("Print the attachment too").to_string() } else { tf!("Print the {n} attachments too", n = names.len()) };
    if ui.checkbox(&mut page.files, label).changed() {
        page.changed = true;
    }
    if !page.files {
        return;
    }
    let made = match &page.attached {
        Attached::Made(m) => m,
        _ => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0).color(t.dim));
                ui.label(RichText::new(tl!("Getting the attachments ready…")).color(t.dim));
            });
            return;
        }
    };
    for (name, how) in &made.files {
        let name = widgets::one_line(ui, name, theme::regular(12.0), t.text, ui.available_width()).text().to_string();
        let (said, color) = match how {
            Printed::Whole => (name, t.dim),
            Printed::First(n, total) => (tf!("{name}: the first {n} pages of {total}", name = name, n = n, total = total), t.warn),
            Printed::NotDrawn => (tf!("{name}: not printed, open it to print it from its own program", name = name), t.warn),
            Printed::Unreadable => (tf!("{name}: not printed, it can't be read", name = name), t.warn),
        };
        line(ui, &said, color);
    }
}

/// The other ways: the system's window, a PDF.
fn others(ui: &mut Ui, page: &mut PrintPage, t: &Tokens) {
    if page.downloads {
        return;
    }
    let ready = ready(page) && !page.sending;
    ui.add_enabled_ui(ready, |ui| {
        if page.window && page.printers != Printers::NoWay && link(ui, t, Icon::Print, "The system's print window…") {
            page.ask = Some(Ask::Window);
        }
        if link(ui, t, Icon::File, "Save as PDF…") {
            page.ask = Some(Ask::Save);
        }
        if link(ui, t, Icon::PopOut, "Open in the PDF viewer") {
            page.ask = Some(Ask::View);
        }
    });
}
