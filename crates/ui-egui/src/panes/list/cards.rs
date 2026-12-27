// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message as a card: the avatar, the sender and the time, the subject and its markers, the
//! preview, and the buttons a row shows under the pointer.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn message_row(
    s: &Session,
    t: &theme::Tokens,
    ui: &mut Ui,
    r: Rect,
    m: &Summary,
    (count, unread_in_thread): (usize, usize),
    sent_view: bool,
    ground: Color32,
    style: &quatrelle_engine::RowStyle,
    acts: &mut Vec<Action>,
) {
    let id = row_id(ui, m);
    let resp = ui.interact(r, id, Sense::click_and_drag());
    // The pointer anywhere on the row, its own buttons included (egui hovers only the button
    // under the pointer, and the buttons must stay while they're pointed at).
    let hovered = ui.rect_contains_pointer(r) && !ui.ctx().is_being_dragged(id) || resp.hovered();
    // Selected, its own message is: what's done on the row is done to it (with the others
    // selected), never to another of its conversation.
    let selected = s.selection.contains(&m.key);
    // A conversation's row stands for all of it: lit while the one message selected is any of
    // its own (an older one, picked in the reading pane's conversation, or opened from
    // elsewhere; no row was lit), and while it's dragged.
    let lit = selected || resp.dragged() || s.row_of_reading(&m.key, count);
    let unread = if count > 1 { unread_in_thread > 0 } else { !m.flags.seen };
    // What the sender check says about the sender: a warning, their address, External (never
    // for the user's own mail, nor in Sent, which lists whom it went to).
    let marks = if sent_view { quatrelle_engine::SenderMarks::default() } else { s.sender_marks(m) };
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::ListItem, true, lit, row_spoken(s, m, &marks, (unread, count), sent_view, &[], &style.names))
    });
    let p = ui.painter_at(r);
    let sel = crate::motion::toward(ui.ctx(), id.with("selected"), lit, crate::motion::NORMAL);
    let hover = crate::motion::toward(ui.ctx(), id.with("hover"), hovered, crate::motion::FAST);
    let fill = crate::motion::mix(under_pointer(t, ground, hover), t.accent_soft, sel);
    p.rect_filled(r.shrink2(vec2(4.0, 1.0)), 6.0, fill);
    if unread {
        p.rect_filled(Rect::from_min_size(r.min + vec2(4.0, 8.0), vec2(3.0, r.height() - 16.0)), 2.0, t.accent);
    }
    row_line(&p, t, r, 8.0);
    // Its text reads on the ground it comes to, not on those it passes through.
    let look = RowLook::of(
        s,
        t,
        m,
        style,
        unread,
        if lit {
            t.accent_soft
        } else if hovered {
            t.hover_row
        } else {
            ground
        },
    );

    let compact = s.prefs.compact;
    let mut x = r.min.x + 14.0;
    let who_addr = if sent_view { m.to.first().cloned().unwrap_or_default() } else { m.from.clone() };
    if !compact {
        let c = egui::pos2(x + 17.0, r.min.y + 26.0);
        // A sender whose picture we have (the directory's) shows it; otherwise their initials.
        match crate::people::address_picture(ui, s, &who_addr.email, 34.0) {
            Some(photo) => photo.round(ui, c, 17.0),
            None => widgets::avatar(ui, c, 17.0, &who_addr.initials(), theme::avatar_color(&who_addr.email, t.dark)),
        }
        x += 44.0;
    }
    let right = r.max.x - 14.0;
    let line1 = r.min.y + if compact { 7.0 } else { 11.0 };
    // Sender (or recipients in Sent) and time.
    let time = crate::i18n::date(&dates::list_time(m.received_at(), &s.clock));
    let time_g = look.line(&p, &time, 12.0, look.date, None);
    let mut tw = time_g.size().x;
    p.galley(egui::pos2(right - tw, line1 + 1.0), time_g, t.dim);
    // A list of several folders' mail: each row says where it is, before its time.
    if let Some(name) = whereabouts(s, m) {
        let fg = p.layout_no_wrap(name, theme::regular(11.5), t.faint);
        let fw = fg.size().x;
        p.galley(egui::pos2(right - tw - 10.0 - fw, line1 + 2.0), fg, t.faint);
        tw += fw + 10.0;
    }
    // From outside the organisation: a small framed tag before the time.
    if marks.external {
        tw += external_mark(ui, &p, t, &resp, right - tw - 10.0, line1) + 10.0;
    }
    let mut name_x = x;
    // The sender doesn't add up: a warning sign before the name (the reading pane says what).
    if marks.warning || marks.scam.is_some() {
        name_x += warning_mark(ui, &p, t, &resp, &marks, name_x, line1 + 1.0);
    }
    let who = if sent_view { tf!("To: {names}", names = addr::display_list(&m.to)) } else { m.from.display().to_string() };
    let who = if count > 1 && !marks.address { format!("{who}  ({count})") } else { who };
    let (who, who_rtl) = crate::bidi::shown(&who);
    let who_right = right - tw - 8.0;
    if marks.address {
        sender_with_address(ui, &p, t, (name_x, who_right, line1), &who, (&look, 14.0), m.from.email.trim(), count);
    } else {
        let who_g = look.line(&p, &who, 14.0, look.who, None);
        // Right-to-left text starts at the right, so that's where it goes when it doesn't fit.
        let who_x = if who_rtl { (who_right - 2.0 - who_g.size().x).max(name_x) } else { name_x };
        let (clip, size) = (p.with_clip_rect(Rect::from_x_y_ranges(name_x..=who_right, r.y_range())), who_g.size());
        clip.galley(egui::pos2(who_x, line1), who_g, look.who);
        if look.strike {
            strike(&clip, egui::pos2(who_x, line1), size, look.who);
        }
    }

    // Subject with markers.
    let line2 = line1 + 19.0;
    let mut icons_w = 0.0;
    let marker = |ic: Icon, color: Color32, w: &mut f32| {
        *w += 18.0;
        let ir = Rect::from_min_size(egui::pos2(right - *w + 3.0, line2 + 1.0), vec2(14.0, 14.0));
        icons::paint(&p, ir, ic, color);
    };
    if !hovered {
        if m.flags.pinned() {
            marker(Icon::Pin, t.accent, &mut icons_w);
        }
        if m.flags.flagged {
            marker(Icon::Flag, t.flag, &mut icons_w);
        } else if m.flags.follow_up_complete() {
            // Marked complete: a tick where the flag was, as Outlook shows it.
            marker(Icon::Done, t.dim, &mut icons_w);
        }
        // Mentioned (`@…` to the account's own address): an @ before the other markers.
        if m.mentioned {
            icons_w += 12.0;
            p.text(egui::pos2(right - icons_w + 6.0, line2 + 8.0), egui::Align2::CENTER_CENTER, "@", theme::bold(13.0), t.accent);
        }
        if m.has_attachments {
            marker(Icon::Attach, t.dim, &mut icons_w);
        }
        // S/MIME, as the header says (checked once it's opened).
        match m.smime {
            quatrelle_engine::model::Smime::Encrypted => marker(Icon::Lock, t.dim, &mut icons_w),
            quatrelle_engine::model::Smime::Signed => marker(Icon::Seal, t.dim, &mut icons_w),
            quatrelle_engine::model::Smime::None => {}
        }
        // Importance the sender set: a red ! for high, a ↓ for low.
        if m.importance != 0 {
            icons_w += 12.0;
            let (mark, color) = if m.importance > 0 { ("!", t.danger) } else { ("↓", t.accent) };
            p.text(egui::pos2(right - icons_w + 6.0, line2 + 8.0), egui::Align2::CENTER_CENTER, mark, theme::bold(13.0), color);
        }
        // What the message is or what was done with it, one icon (S/MIME has its own marks above).
        if let Some(i) = s.list_icon(m, false) {
            marker(icon_column::icon_of(i), icon_column::color_of(i, t), &mut icons_w);
        }
    }
    // Categories, before the markers: by name when asked (#356), in at most four tenths of the
    // line; else a coloured dot each.
    if !hovered && s.prefs.category_names {
        let end = right - icons_w;
        let w = labels::category_labels(s, t, &p, m, (end - (end - x) * 0.4, end), line2, true);
        if w > 0.0 {
            icons_w += w + 4.0;
        }
    } else if !hovered {
        for c in s.categories_of(m).into_iter().rev().take(4) {
            icons_w += 13.0;
            p.circle_filled(egui::pos2(right - icons_w + 7.0, line2 + 8.0), 5.0, theme::category_color(c.color, t.dark));
        }
    }
    // A reply waiting in Drafts: `[Draft]` before the preview (the subject, without one).
    let draft = s.has_draft_reply(m);
    let previews = s.prefs.show_preview && !compact;
    let mut subj_left = x;
    if draft && !previews {
        let g = draft_galley(&p, t, 13.0);
        subj_left += g.size().x + 5.0;
        p.galley(egui::pos2(x, line2), g, t.danger);
    }
    let subject = if m.subject.is_empty() { tl!("(no subject)").to_string() } else { m.subject.clone() };
    let subj_color = look.subject;
    let (subject, subj_rtl) = crate::bidi::shown(&subject);
    let subj_g = look.line(&p, &subject, 13.0, subj_color, None);
    let buttons_w = (s.prefs.row_actions.len().min(quatrelle_engine::ROW_ACTIONS_MAX) as f32) * 24.0 - 2.0;
    let subj_right = right - icons_w.max(if hovered { buttons_w } else { 0.0 }) - 4.0;
    let subj_x = if subj_rtl { (subj_right - subj_g.size().x).max(subj_left) } else { subj_left };
    let subj_p = p.with_clip_rect(Rect::from_x_y_ranges(subj_left..=subj_right, r.y_range()));
    let subj_size = subj_g.size();
    subj_p.galley(egui::pos2(subj_x, line2), subj_g, subj_color);
    if look.strike_subject {
        strike(&subj_p, egui::pos2(subj_x, line2), subj_size, subj_color);
    }
    let preview = preview_shown(s, m);
    if previews && (draft || !preview.is_empty()) {
        let mut pv_left = x;
        if draft {
            let g = draft_galley(&p, t, 12.5);
            pv_left += g.size().x + 5.0;
            p.galley(egui::pos2(x, line2 + 19.0), g, t.danger);
        }
        let (preview, pv_rtl) = crate::bidi::shown(&preview);
        let pv = p.layout_no_wrap(preview.into_owned(), theme::regular(12.5), t.dim);
        let pv_x = if pv_rtl { (right - pv.size().x).max(pv_left) } else { pv_left };
        p.with_clip_rect(Rect::from_x_y_ranges(pv_left..=right, r.y_range())).galley(egui::pos2(pv_x, line2 + 19.0), pv, t.dim);
    }

    // Hover actions: the buttons chosen for a row (File › Options; issue #274), as many as a
    // row has room for.
    let mut clicked_action = false;
    if hovered {
        let mut bx = right - 22.0;
        let in_archive = s.read_only_folder(&m.key.account, &m.key.folder);
        let pinned = m.flags.pinned();
        for action in s.prefs.row_actions.iter().copied().take(quatrelle_engine::ROW_ACTIONS_MAX) {
            // The online archive's mail has no Delete button: it can't be deleted.
            if in_archive && action == quatrelle_engine::RowAction::Delete {
                continue;
            }
            let (ic, tip, cmd, params): (Icon, &str, &'static str, serde_json::Value) = match action {
                quatrelle_engine::RowAction::Delete => (Icon::Delete, tl!("Delete"), "mail.delete", json!({})),
                quatrelle_engine::RowAction::Archive => (Icon::Archive, tl!("Archive"), "mail.archive", json!({})),
                quatrelle_engine::RowAction::Flag => (Icon::Flag, tl!(if m.flags.flagged { "Unflag" } else { "Flag" }), "mail.flag", json!({})),
                quatrelle_engine::RowAction::Read => (
                    if m.flags.seen { Icon::Unread } else { Icon::Read },
                    tl!(if m.flags.seen { "Mark unread" } else { "Mark read" }),
                    "mail.toggleRead",
                    json!({}),
                ),
                quatrelle_engine::RowAction::Pin => (Icon::Pin, tl!(if pinned { "Unpin" } else { "Pin" }), "mail.pin", json!({"on": !pinned})),
            };
            let br = Rect::from_min_size(egui::pos2(bx, line2 - 3.0), vec2(22.0, 22.0));
            let bresp = ui.interact(br, id.with(cmd), Sense::click()).on_hover_text(tip);
            crate::widgets::named(ui, &bresp, tip, true, None);
            if bresp.hovered() {
                ui.painter().rect_filled(br, 4.0, t.border);
            }
            let lit = match action {
                quatrelle_engine::RowAction::Flag => m.flags.flagged.then_some(t.flag),
                quatrelle_engine::RowAction::Pin => pinned.then_some(t.accent),
                _ => None,
            };
            icons::paint(ui.painter(), icons::centered(br, 14.0), ic, lit.unwrap_or(t.dim));
            if bresp.clicked() {
                clicked_action = true;
                if cmd == "mail.delete" {
                    // Delete asks first where it's for good (Deleted Items), as the key does. Shift
                    // doesn't make it so here: it's held to select up to a row, and this button is
                    // under the pointer of any row.
                    acts.push(if selected { Action::DeleteMail { for_good: false } } else { Action::DeleteRow(m.key.clone()) });
                } else if selected {
                    // As the ribbon's: what's selected.
                    acts.push(Action::Run(cmd, params));
                } else {
                    // That message alone, the selection kept (issue #216).
                    acts.push(Action::Run("list.rowAction", json!({"key": m.key.to_id(), "action": action.code()})));
                }
            }
            bx -= 24.0;
        }
    }

    row_input(s, t, ui, &resp, id, m, selected, clicked_action, acts);
}

/// Where the message is, in a list of several folders' mail: in All Inboxes (or All Sent…) the
/// account it's in, as every row's folder is its Inbox (issue #106); in a search over several
/// folders, its folder. At most 24 letters: a folder's name cut at its end, an account's in its
/// middle, as two addresses alike differ at their ends.
fn whereabouts(s: &Session, m: &Summary) -> Option<String> {
    let several =
        s.search.as_ref().is_some_and(|(_, scope)| *scope != SearchScope::Current) || matches!(s.view, quatrelle_engine::View::Unified { .. });
    if !several {
        return None;
    }
    let by_account =
        matches!(s.view, quatrelle_engine::View::Unified { .. }) && s.search.as_ref().is_none_or(|(_, scope)| *scope == SearchScope::Current);
    if by_account {
        return account_short(s, &m.key.account).map(|name| cut_middle(&name, PLACE_MOST));
    }
    Some(short_place(crate::i18n::folder(s.folder(&m.key.account, &m.key.folder)?)))
}

/// A folder's name in as many letters as a row has room for.
pub(crate) fn short_place(name: String) -> String {
    match name.char_indices().nth(PLACE_MOST) {
        Some((at, _)) => format!("{}…", name.get(..at).unwrap_or_default().trim_end()),
        None => name,
    }
}

/// The most letters a row's folder or account takes (issue #106).
const PLACE_MOST: usize = 24;

/// `name` in at most `most` letters: past them, its start and its end with "…" between, the end
/// the longer (an address's domain, a file's name and kind).
fn cut_middle(name: &str, most: usize) -> String {
    let n = name.chars().count();
    if n <= most {
        return name.to_string();
    }
    let keep = most.saturating_sub(1);
    let head = keep / 3;
    let tail = keep - head;
    let start: String = name.chars().take(head).collect();
    let end: String = name.chars().skip(n - tail).collect();
    format!("{start}…{end}")
}

/// An account as a row of All Inboxes names it: its address up to the @, as Favorites names it,
/// unless another account's starts the same, when it's the whole address. One with a name of its
/// own goes by it.
pub(super) fn account_short(s: &Session, id: &str) -> Option<String> {
    let account = s.account(id)?;
    if let Some(name) = account.own_name() {
        return Some(name.to_string());
    }
    let email = &account.config.email;
    let local = |e: &str| e.split('@').next().unwrap_or_default().to_lowercase();
    let mine = local(email);
    let shared = s.accounts.iter().any(|a| a.config.id != id && local(&a.config.email) == mine);
    Some(if shared || mine.is_empty() { email.clone() } else { email.split('@').next().unwrap_or_default().to_string() })
}
