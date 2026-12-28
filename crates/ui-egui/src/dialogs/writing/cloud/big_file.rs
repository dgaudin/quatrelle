// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A file of this computer too big for the message, offered as a link to the account's Nextcloud.

use super::*;

/// A file of this computer too big for the message (alone, or with what it carries), offered as
/// a link to the account's Nextcloud.
#[derive(Clone, Debug)]
pub struct BigFileForm {
    pub path: std::path::PathBuf,
    pub size: u64,
}

/// The big file's question: put up on Nextcloud and linked (on this click only), or not.
pub(in crate::dialogs::writing) fn draw_big_file(ui: &mut Ui, f: &mut BigFileForm, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    use quatrelle_engine::model::pim::talk::FILE_MAX_UPLOAD;
    ui.set_width(480.0);
    title(ui, t, "This file is too big to attach");
    let name: String = f.path.file_name().map(|n| shown(&n.to_string_lossy())).unwrap_or_default().chars().take(80).collect();
    let max = u64::try_from(quatrelle_engine::ATTACH_MAX).unwrap_or(u64::MAX);
    let (size, most) = (widgets::size_text(f.size), widgets::size_text(max));
    let why = if f.size > max {
        tf!("{name} is {size}, more than the {max} a message carries.", name = name, size = size, max = most)
    } else {
        tf!("With {name} ({size}), the message would carry more than {max}.", name = name, size = size, max = most)
    };
    ui.add(egui::Label::new(RichText::new(why).color(t.text)).wrap());
    let fits = f.size <= FILE_MAX_UPLOAD;
    if fits {
        ui.label(RichText::new(tl!("Put it on your Nextcloud and attach a link to it?")).color(t.dim));
    } else {
        let over = tf!("It's bigger than Quatrelle puts on Nextcloud ({max}).", max = widgets::size_text(FILE_MAX_UPLOAD));
        ui.add(egui::Label::new(RichText::new(over).color(t.warn)).wrap());
    }
    let (ok, cancel) = buttons(ui, t, "Upload and Share a Link", fits);
    if ok {
        acts.push(Action::Submit("compose.uploadAndLink", json!({"path": f.path.to_string_lossy()})));
    }
    !cancel
}
