// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The message's links to files of the user's Nextcloud, as pieces under its attachments: each
//! names its file and sums up its link (its rights, a lock for a password, its last day), or
//! says it is being made, isn't checked, or failed and why. Its right-click menu changes its
//! rights, makes it a copy, tries it again or removes it; its × removes it.
//!
//! What is hostile here: the file's name and the server's word on a failure (from the server or
//! a draft), drawn on one line without control or bidi characters, cut.

use quatrelle_engine::model::cloud::{COPY_MAX, LINK_LOOSER};
use quatrelle_engine::{Compose, LinkAttachment, LinkState};

use super::*;

/// A piece's height, as an attachment's.
const CHIP_H: f32 = 28.0;
/// The narrowest a name is cut to before the link's last day is left to the hover.
const NAME_MIN: f32 = 60.0;

/// The link pieces of the message `c`, in a grid like its attachments'.
pub(super) fn link_chips(ui: &mut Ui, t: &Tokens, c: &Compose, acts: &mut Vec<Action>) {
    if c.links.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        ui.add_space(send_col(ui) + label_w(ui));
        ui.vertical(|ui| {
            let n = c.links.len();
            widgets::chip_grid(ui, egui::Id::unique(("compose-links", c.id)), n, 220.0, 320.0, CHIP_H, 2, |ui, i, w| {
                if let Some(l) = c.links.get(i) {
                    chip(ui, t, l, w, acts);
                }
            });
        });
    });
}

/// What a piece says of its link: the words, whether they tell of a trouble, a lock (with a
/// password), and the link's last day.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Summary {
    pub text: String,
    pub trouble: bool,
    pub busy: bool,
    pub lock: bool,
    pub expires: Option<String>,
}

pub(super) fn summary(l: &LinkAttachment) -> Summary {
    let lock = l.shared.as_ref().is_some_and(|s| s.protected) && !matches!(l.state, LinkState::Failed(_) | LinkState::Making);
    let mut s = Summary { text: String::new(), trouble: false, busy: false, lock, expires: None };
    match &l.state {
        // Put up from the computer first, then linked.
        LinkState::Making if l.upload.is_some() && l.path.is_empty() => (s.text, s.busy) = (tl!("uploading the file…").into(), true),
        LinkState::Making => (s.text, s.busy) = (tl!("making the link…").into(), true),
        LinkState::Unverified => (s.text, s.trouble) = (tl!("link not checked").into(), true),
        LinkState::Failed(why) => (s.text, s.trouble) = (tf!("failed: {why}", why = said(why)), true),
        LinkState::Ready => {
            let edit = l.shared.as_ref().is_some_and(|s| s.rights.edit);
            s.text = if edit { tl!("link · can edit") } else { tl!("link · read only") }.into();
        }
    }
    if matches!(l.state, LinkState::Ready | LinkState::Unverified) {
        s.expires = l.shared.as_ref().and_then(|x| x.rights.expires.as_deref()).map(|d| tf!("expires {date}", date = day(d)));
    }
    s
}

/// A day `YYYY-MM-DD` as the interface's language writes it (as it came when it isn't one).
fn day(d: &str) -> String {
    let mut parts = d.splitn(3, '-');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(year), Some(month), Some(day)) if d.len() == 10 && d.bytes().all(|b| b.is_ascii_digit() || b == b'-') => {
            tf!("{day}/{month}/{year}", day = day, month = month, year = year)
        }
        _ => one_line(d),
    }
}

fn one_line(s: &str) -> String {
    quatrelle_engine::model::pim::teams::one_line(s).chars().take(300).collect()
}

/// A text the engine says of a link (why it failed, why Send waits) in the interface's
/// language: its own known words translated, a server's text on one line, as it came.
pub(crate) fn said(text: &str) -> String {
    match text {
        "This link is gone" => tl!("This link is gone").into(),
        LINK_LOOSER => tl!("The server didn't keep the limits asked of this link, so it was taken off").into(),
        "The server didn't keep the limits asked of this link, and it couldn't be taken off: remove it in Nextcloud" => {
            tl!("The server didn't keep the limits asked of this link, and it couldn't be taken off: remove it in Nextcloud").into()
        }
        "This isn't the link Quatrelle made" => tl!("This isn't the link Quatrelle made").into(),
        "The server put the file where Quatrelle can't link it" => tl!("The server put the file where Quatrelle can't link it").into(),
        "links are being made" => tl!("links are being made").into(),
        "files from Nextcloud are being attached" => tl!("files from Nextcloud are being attached").into(),
        other => crate::i18n::error(&one_line(other)),
    }
}

/// One link's piece: its icon, name and summary, its menu and its ×.
fn chip(ui: &mut Ui, t: &Tokens, l: &LinkAttachment, w: f32, acts: &mut Vec<Action>) {
    let name = one_line(&l.name);
    let s = summary(l);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, CHIP_H), Sense::click());
    let x_rect = Rect::from_center_size(egui::pos2(rect.right() - 15.0, rect.center().y), vec2(22.0, 22.0));
    let x = ui.interact(x_rect, resp.id.with("remove"), Sense::click()).on_hover_text(tl!("Remove"));
    widgets::named(ui, &x, &format!("{}: {}", tl!("Remove"), name), true, None);
    let border = if s.trouble { t.danger.gamma_multiply(0.7) } else { t.faint.gamma_multiply(0.55) };
    let p = ui.painter().clone();
    p.rect(rect, 4.0, if resp.hovered() { t.hover_row } else { t.surface }, egui::Stroke::new(1.0, border), egui::StrokeKind::Inside);
    if x.hovered() {
        p.rect_filled(x_rect, 3.0, t.hover);
    }
    icons::paint(&p, icons::centered(x_rect, 11.0), Icon::Close, if x.hovered() { t.text } else { t.dim });
    let ir = Rect::from_center_size(egui::pos2(rect.left() + 15.0, rect.center().y), vec2(14.0, 14.0));
    if s.busy {
        egui::Spinner::new().color(t.dim).paint_at(ui, ir);
    } else {
        icons::paint(&p, ir, Icon::Link, if s.trouble { t.danger } else { t.dim });
    }
    // From the right: the last day, the lock, the summary; the name has what is left.
    let small = theme::regular(11.5);
    let start = ir.right() + 6.0;
    let mut right = x_rect.left() - 4.0;
    let color = if s.trouble { t.danger } else { t.dim };
    let summary_g = widgets::one_line(ui, &s.text, small.clone(), color, ((right - start) * 0.6).max(1.0));
    let mut marks = summary_g.size().x;
    let expires_g = s.expires.as_deref().map(|e| widgets::one_line(ui, e, small.clone(), t.dim, 200.0));
    let lock_w = if s.lock { 18.0 } else { 0.0 };
    marks += lock_w;
    let expires_g = expires_g.filter(|g| right - start - marks - g.size().x - 12.0 >= NAME_MIN);
    if let Some(g) = expires_g {
        right -= g.size().x;
        p.galley(egui::pos2(right, rect.center().y - g.size().y / 2.0), g.clone(), t.dim);
        right -= 6.0;
    }
    if s.lock {
        let lr = Rect::from_center_size(egui::pos2(right - 7.0, rect.center().y), vec2(12.0, 12.0));
        icons::paint(&p, lr, Icon::Lock, t.dim);
        right -= lock_w;
    }
    right -= summary_g.size().x;
    p.galley(egui::pos2(right, rect.center().y - summary_g.size().y / 2.0), summary_g.clone(), color);
    let name_g = widgets::one_line(ui, &name, theme::regular(12.0), t.text, (right - 6.0 - start).max(1.0));
    p.galley(egui::pos2(start, rect.center().y - name_g.size().y / 2.0), name_g, t.text);
    let mut hover = format!("{name}\n{}", s.text);
    if s.lock {
        hover = format!("{hover}\n{}", tl!("protected by a password"));
    }
    if let Some(e) = &s.expires {
        hover = format!("{hover}\n{e}");
    }
    let link = json!({"link": l.local});
    let made = matches!(l.state, LinkState::Ready | LinkState::Unverified) && l.shared.is_some() && l.ask.is_none();
    resp.on_hover_text(hover).context_menu(|ui| {
        if ui.add_enabled(made, egui::Button::new(tl!("Link Rights…"))).clicked() {
            acts.push(Action::LinkRights(l.local));
            ui.close();
        }
        // A file bigger than a message carries stays a link.
        let copies = !l.path.is_empty() && l.ask.is_none() && l.size.is_none_or(|n| n <= COPY_MAX);
        if ui.add_enabled(copies, egui::Button::new(tl!("Attach a Copy Instead"))).clicked() {
            acts.push(Action::Run("compose.linkToCopy", link.clone()));
            ui.close();
        }
        if matches!(l.state, LinkState::Failed(_) | LinkState::Unverified)
            && ui.add_enabled(l.ask.is_none(), egui::Button::new(tl!("Try Again"))).clicked()
        {
            acts.push(Action::Run("compose.retryLink", link.clone()));
            ui.close();
        }
        if ui.button(tl!("Remove")).clicked() {
            acts.push(Action::Run("compose.removeLink", link.clone()));
            ui.close();
        }
    });
    if x.clicked() {
        acts.push(Action::Run("compose.removeLink", link));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quatrelle_engine::model::cloud::{LinkId, LinkRights, SharedLink};

    fn shared(edit: bool, protected: bool, expires: Option<&str>) -> Option<SharedLink> {
        let rights = LinkRights { edit, expires: expires.map(str::to_string), ..LinkRights::default() };
        Some(SharedLink { at: LinkId::default(), rights, protected })
    }

    /// Each state says itself; the lock and the last day only for a link made.
    #[test]
    fn a_piece_sums_up_its_link() {
        let mut l = LinkAttachment { name: "Plan.pdf".into(), path: "/Plan.pdf".into(), ..LinkAttachment::default() };
        assert_eq!(summary(&l), Summary { text: "making the link…".into(), trouble: false, busy: true, lock: false, expires: None });
        l.upload = Some("/tmp/big.iso".into());
        l.path.clear();
        assert_eq!(summary(&l).text, "uploading the file…");
        (l.state, l.shared) = (LinkState::Ready, shared(true, true, Some("2027-01-20")));
        let s = summary(&l);
        assert_eq!((s.text.as_str(), s.lock, s.expires.as_deref()), ("link · can edit", true, Some("expires 20/01/2027")));
        l.state = LinkState::Failed(LINK_LOOSER.into());
        let s = summary(&l);
        assert!(s.trouble && !s.lock && s.expires.is_none());
        assert_eq!(s.text, format!("failed: {LINK_LOOSER}"));
        l.state = LinkState::Failed("weird\u{202E}\nserver word".into());
        assert!(!summary(&l).text.contains('\u{202E}') && !summary(&l).text.contains('\n'), "on one line, no bidi");
    }

    /// The known words are those the engine and the network say (a change there is seen here).
    #[test]
    fn the_known_reasons_are_the_engines() {
        let engine = include_str!("../../../../engine/src/session/writing/compose/cloud.rs").replace("\r\n", "\n");
        let links = include_str!("../../../../engine/src/session/writing/compose/links.rs").replace("\r\n", "\n");
        let net = include_str!("../../../../net/src/protocols/nextcloud/cloud/links.rs").replace("\r\n", "\n");
        let all = [engine, links, net].concat();
        for known in [
            "This link is gone",
            "The server didn't keep the limits asked of this link, and it couldn't be taken off: remove it in Nextcloud",
            "This isn't the link Quatrelle made",
            "The server put the file where Quatrelle can't link it",
            "links are being made",
            "files from Nextcloud are being attached",
        ] {
            assert!(all.contains(&format!("\"{known}\"")), "no longer said by the engine: {known}");
        }
        assert_eq!(said("The server didn't keep the limits asked of this link, so it was taken off"), LINK_LOOSER);
        assert_eq!(said("Nextcloud answered 500"), "Nextcloud answered 500", "an unknown text as it came");
        // In another language, each known text is translated.
        crate::i18n::set_current(crate::i18n::Lang::from_code("fr").unwrap_or(crate::i18n::Lang::EN));
        let known = [
            "This link is gone",
            LINK_LOOSER,
            "The server didn't keep the limits asked of this link, and it couldn't be taken off: remove it in Nextcloud",
            "This isn't the link Quatrelle made",
            "The server put the file where Quatrelle can't link it",
            "links are being made",
            "files from Nextcloud are being attached",
        ];
        let untranslated: Vec<&str> = known.into_iter().filter(|k| said(k) == *k).collect();
        crate::i18n::set_current(crate::i18n::Lang::EN);
        assert!(untranslated.is_empty(), "{untranslated:?}");
    }
}
