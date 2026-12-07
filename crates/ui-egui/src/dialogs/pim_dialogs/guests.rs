// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A meeting's guests, listed by their answers above its notes (issue #384): the organizer
//! first (once, though Exchange lists them among the guests too), then those who accepted, said
//! maybe, declined and haven't answered, each group with how many, each guest with their photo
//! (the one the address book keeps for their address, read here only) or their initials, and
//! their address on hover.

use quatrelle_engine::model::{EmailAddress, addr};

use super::*;

/// A guest of a meeting opened, as its answers list them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Guest {
    /// Their name (their address when they have none), and address.
    pub name: String,
    pub email: String,
    /// Their answer (`ACCEPTED`, `NEEDS-ACTION`…).
    pub answer: String,
}

/// The answers' groups, in their order ([`partstat_label`]'s words): each guest is in one.
const ANSWERS: [&str; 4] = ["Accepted", "Tentative", "Declined", "No answer yet"];

/// Who a meeting's guests are, by their answers (issue #384): above the notes, where it's seen
/// without scrolling past them (it was a line of text under them). Read, so not dimmed with the
/// fields of a calendar that can't be changed.
pub(super) fn answers(ui: &mut Ui, s: &Session, t: &Tokens, f: &EventForm) {
    if f.attendees.is_empty() {
        return;
    }
    let host = f.organizer.as_deref().and_then(|o| addr::parse_list(o).ok()).and_then(|l| l.into_iter().next());
    // The organizer among their guests (Exchange lists them) is listed once, as the organizer.
    let hosting = |g: &Guest| host.as_ref().is_some_and(|h| h.email.eq_ignore_ascii_case(&g.email));
    form_row(ui, t, true, Some(Icon::People), "Guests", |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            if let Some(h) = &host {
                people(ui, s, t, tl!("Organizer"), &[(h.display().to_string(), h.clone())]);
            }
            for answer in ANSWERS {
                let these: Vec<(String, EmailAddress)> = f
                    .attendees
                    .iter()
                    .filter(|g| partstat_label(&g.answer) == answer && !hosting(g))
                    .map(|g| (guest_shown(g), EmailAddress::new(if g.name == g.email { "" } else { &g.name }, &g.email)))
                    .collect();
                if !these.is_empty() {
                    let head = tf!("{answer}: {n}", answer = tl!(answer), n = widgets::count_text(these.len() as u64));
                    people(ui, s, t, &head, &these);
                }
            }
        });
    });
}

/// How a guest is shown: their name, or their address when they have none.
fn guest_shown(g: &Guest) -> String {
    if g.name == g.email { g.email.clone() } else { g.name.clone() }
}

/// The longest a guest's name is shown in the list (their whole name and address on hover).
const NAME_MAX: usize = 48;

/// A group of guests (what's shown, who) after its heading, side by side as many as fit on a
/// line (a line a group, as long as they fit: a guest a line made a form of a dozen guests a
/// page long): each their photo or initials, and their name.
fn people(ui: &mut Ui, s: &Session, t: &Tokens, head: &str, these: &[(String, EmailAddress)]) {
    const PHOTO: f32 = 20.0;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(16.0, 4.0);
        ui.label(RichText::new(head).font(theme::bold(12.0)).color(t.dim));
        for (shown, who) in these {
            ui.horizontal(|ui| {
                let text = widgets::shorten(shown, NAME_MAX);
                let galley = ui.painter().layout_no_wrap(text.clone(), theme::regular(13.0), t.text);
                let (r, resp) = ui.allocate_exact_size(vec2(PHOTO + 6.0 + galley.size().x, PHOTO + 4.0), Sense::hover());
                let side = PHOTO.min(r.height());
                let pic = egui::Rect::from_center_size(egui::pos2(r.left() + PHOTO / 2.0, r.center().y), vec2(side, side));
                // Their photo where the address book keeps one for their address (read here
                // only, nothing is asked of the network), their initials otherwise.
                match crate::people::address_picture(ui, s, &who.email) {
                    Some(tex) => {
                        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                        ui.painter().image(tex.id(), pic, uv, egui::Color32::WHITE);
                    }
                    None => widgets::avatar(ui, pic.center(), PHOTO / 2.0, &who.initials(), theme::avatar_color(&who.email, t.dark)),
                }
                ui.painter().galley(egui::pos2(r.left() + PHOTO + 6.0, r.center().y - galley.size().y / 2.0), galley, t.text);
                let hover = if who.name.is_empty() || who.email.is_empty() { shown.clone() } else { format!("{shown} <{}>", who.email) };
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
                resp.on_hover_text(hover);
            });
        }
    });
}
