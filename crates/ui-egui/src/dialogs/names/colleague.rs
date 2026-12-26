// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A colleague's card, from the organisation's address book: their job, where to reach them,
//! their manager and the people they manage, each opened by a click. Asked of the server when
//! it's opened, never before; without the server, what this computer keeps of them.

use quatrelle_engine::CardState;
use quatrelle_engine::model::Addressee;
use quatrelle_engine::model::addr::directory::{Colleague, ColleagueCard, DirectoryNo, PhoneKind};

use super::directory::day;
use super::*;
use crate::icons;

/// The most cards gone back through.
const TRAIL: usize = 50;

/// The card open.
#[derive(Clone, Debug, Default)]
pub struct ColleagueForm {
    pub account: String,
    pub who: EmailAddress,
    /// Those it was reached through, to go back to.
    trail: Vec<EmailAddress>,
    /// The address book it was opened from, open again when it closes.
    pub book: Option<Box<AddressSearch>>,
}

impl ColleagueForm {
    pub fn new(account: &str, who: EmailAddress) -> ColleagueForm {
        ColleagueForm { account: account.to_string(), who, ..Default::default() }
    }

    /// The question their card needs.
    pub fn ask(&self) -> Action {
        Action::Run("directory.card", json!({"account": self.account, "address": self.who.email}))
    }

    fn go(&mut self, who: EmailAddress, acts: &mut Vec<Action>) {
        let before = std::mem::replace(&mut self.who, who);
        if self.trail.len() < TRAIL {
            self.trail.push(before);
        }
        acts.push(self.ask());
    }
}

/// The button that opens the card of someone of the organisation, on what already shows them:
/// nothing for anyone else.
pub(crate) fn button(ui: &mut Ui, s: &Session, t: &Tokens, account: Option<&str>, who: &EmailAddress, acts: &mut Vec<Action>) -> bool {
    let Some(account) = s.colleague_account(account, &who.email) else { return false };
    let clicked = widgets::pill_button(ui, Icon::AddressBook, "Organisation details", t).clicked();
    if clicked {
        open(ColleagueForm::new(&account, who.clone()), acts);
    }
    clicked
}

/// Open a card, and ask for it.
pub(super) fn open(f: ColleagueForm, acts: &mut Vec<Action>) {
    acts.push(f.ask());
    acts.push(Action::Dialog(Dialog::Colleague(Box::new(f))));
}

/// Whether it stays open.
pub(in crate::dialogs) fn draw(ui: &mut Ui, f: &mut ColleagueForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width((ui.ctx().content_rect().width() - 80.0).clamp(280.0, 460.0));
    let state = s.card_known(&f.account, &f.who.email);
    let kept = s.colleague_kept(&f.account, &f.who.email);
    let line = match state {
        Some(CardState::Known(c)) => c.who.clone(),
        _ => kept
            .as_ref()
            .map_or_else(|| Colleague { name: f.who.name.clone(), address: f.who.email.clone(), ..Default::default() }, |(c, _)| c.clone()),
    };
    // Someone's name: never translated.
    crate::dialogs::title_as(ui, t, line.display());
    let what = [line.title.as_str(), line.department.as_str(), line.company.as_str()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>();
    if !what.is_empty() {
        ui.add(egui::Label::new(RichText::new(what.join(" · ")).color(t.dim)).wrap());
    }
    let note = match state {
        None | Some(CardState::Asked) => Some(tl!("Loading…").to_string()),
        Some(CardState::NoOne) => Some(tl!("The organisation's address book has no one at this address.").to_string()),
        Some(CardState::No(DirectoryNo::Failed { why })) => {
            Some(tf!("The address book couldn't be reached: {error}", error = crate::i18n::error(why)))
        }
        Some(CardState::No(_)) => Some(tl!("This server doesn't give its people's details.").to_string()),
        // Another address of theirs, or someone else: what's shown, and written to, is what the server has.
        Some(CardState::Known(c)) if !c.who.address.eq_ignore_ascii_case(f.who.email.trim()) => {
            Some(tf!("For {address}, the address book gives this person, whose address is another.", address = f.who.email))
        }
        Some(CardState::Known(_)) => None,
    };
    if let Some(note) = note {
        ui.add(egui::Label::new(RichText::new(note).color(t.faint).small()).wrap());
    }
    if let (Some((_, at)), Some(CardState::No(_))) = (&kept, state) {
        ui.label(RichText::new(tf!("As it was on {date}, kept on this computer", date = day(s, *at))).color(t.faint).small());
    }
    ui.add_space(8.0);
    let card = match state {
        Some(CardState::Known(c)) => (**c).clone(),
        _ => ColleagueCard { phones: numbers(&line), who: line, ..Default::default() },
    };
    let went = details(ui, t, &card, acts);
    if let Some(a) = went.filter(|a| !a.address.is_empty()) {
        f.go(a.email(), acts);
    }
    ui.add_space(8.0);
    let mut stays = true;
    let who = EmailAddress::new(card.who.display(), card.who.address.clone());
    button_row(ui, |ui| {
        if ui.button(tl!("Close")).clicked() {
            stays = false;
        }
        if widgets::primary_button(ui, "New message", t, !who.email.is_empty()).clicked() {
            acts.push(Action::Run("mail.new", json!({"to": who.to_string()})));
            f.book = None;
            stays = false;
        }
        if s.person_by_email(&who.email).is_none() && ui.button(tl!("Add to contacts")).clicked() {
            acts.push(Action::Dialog(Dialog::contact_from(&who)));
            f.book = None;
            stays = false;
        }
        if !f.trail.is_empty()
            && ui.button(tl!("Back")).clicked()
            && let Some(before) = f.trail.pop()
        {
            f.who = before;
            acts.push(f.ask());
        }
    });
    if !stays && let Some(book) = f.book.take() {
        acts.push(Action::Dialog(Dialog::AddressBook(book)));
    }
    stays
}

fn numbers(c: &Colleague) -> Vec<(PhoneKind, String)> {
    [(PhoneKind::Work, &c.phone), (PhoneKind::Mobile, &c.mobile)].into_iter().filter(|(_, n)| !n.is_empty()).map(|(k, n)| (k, n.clone())).collect()
}

fn phone_kind(kind: PhoneKind) -> &'static str {
    match kind {
        PhoneKind::Work => tl!("Business"),
        PhoneKind::Mobile => tl!("Mobile"),
        PhoneKind::Home => crate::i18n::tc("kind", "Home"),
        PhoneKind::Fax => tl!("Fax"),
        PhoneKind::Pager => tl!("Pager"),
        PhoneKind::Assistant => tl!("Assistant"),
        PhoneKind::Other => tl!("Other"),
    }
}

/// What the card says; the manager or the report clicked.
fn details(ui: &mut Ui, t: &Tokens, card: &ColleagueCard, acts: &mut Vec<Action>) -> Option<Addressee> {
    let line = |ui: &mut Ui, icon: Icon, value: &str, kind: &str| {
        if value.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            icons::paint(ui.painter(), r, icon, t.accent);
            ui.add(egui::Label::new(RichText::new(value).color(t.text)).wrap());
            if !kind.is_empty() {
                ui.label(RichText::new(kind).color(t.faint).small());
            }
        });
    };
    if !card.who.address.is_empty() {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            icons::paint(ui.painter(), r, Icon::Unread, t.accent);
            if ui.link(&card.who.address).on_hover_text(tl!("Send email")).clicked() {
                let who = EmailAddress::new(card.who.name.clone(), card.who.address.clone());
                acts.push(Action::Run("mail.new", json!({"to": who.to_string()})));
            }
        });
    }
    for (kind, number) in &card.phones {
        line(ui, Icon::Phone, number, phone_kind(*kind));
    }
    line(ui, Icon::Location, &card.who.office, tl!("Office"));
    line(ui, Icon::Location, &card.postal, "");
    line(ui, Icon::Person, &card.assistant, tl!("Assistant"));
    let mut went = None;
    let heading = |ui: &mut Ui, label: &str| {
        ui.add_space(8.0);
        ui.label(RichText::new(label).font(theme::bold(12.5)).color(t.dim));
    };
    let mut person = |ui: &mut Ui, a: &Addressee| {
        if a.address.is_empty() {
            ui.label(RichText::new(a.display()).color(t.text));
        } else if ui.link(a.display()).on_hover_text(&a.address).clicked() {
            went = Some(a.clone());
        }
    };
    if let Some(m) = &card.manager {
        heading(ui, tl!("Manager"));
        person(ui, m);
    }
    if !card.reports.is_empty() {
        heading(ui, &tf!("People they manage ({n})", n = card.reports.len()));
        egui::ScrollArea::vertical().id_salt("reports").max_height(120.0).auto_shrink([false, true]).show(ui, |ui| {
            for a in &card.reports {
                person(ui, a);
            }
            if card.more_reports {
                ui.label(RichText::new(tl!("The server has others.")).color(t.faint).small());
            }
        });
    }
    if !card.notes.is_empty() {
        heading(ui, tl!("Notes"));
        ui.add(egui::Label::new(RichText::new(&card.notes).color(t.text)).wrap());
    }
    went
}
