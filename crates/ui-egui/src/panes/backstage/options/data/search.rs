// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The File page: Options › Search: whether the files attached are searched too, and what that
//! takes on this computer.

use super::*;

pub(in crate::panes::backstage) fn search(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let o = Rows(&t);
    // Where the window has no lane to read them on (the browser), there's nothing to choose.
    if !s.files_lane() {
        o.group(ui, tl!("Attachments"), Some(tl!("In the browser, the files attached to messages aren't searched.")), &mut |_| {});
        return;
    }
    o.group(
        ui,
        tl!("Attachments"),
        Some(tl!(
            "PDF, Word, Excel, PowerPoint, OpenDocument, text and web files, and attached messages. Only those already on this computer are read: nothing is downloaded for it, and a protected file is left out."
        )),
        &mut |ui| {
            let on = s.prefs.search_in_files;
            o.setting(
                ui,
                true,
                tl!("Search inside attachments"),
                Some(tl!(
                    "Their text is read while you're away from the window, never in Junk Email, and kept on this computer: about 5 MB for 1,000 files. A number is found only in a phrase with other words. Type infile: before a word to look only in them."
                )),
                &mut |ui| o.switch(ui, on, tl!("Search inside attachments"), "search.files", acts),
            );
            let bytes = s.files_kept_size();
            if bytes.is_none() {
                // Measured off the window's thread; the answer is here in a frame or two.
                acts.push(Action::Run("search.files", json!({})));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            }
            if !on {
                return;
            }
            let room = bytes.map_or_else(|| "…".to_string(), widgets::size_text);
            let about = if s.files_being_read() { Some(tl!("Being read now")) } else { None };
            o.setting(ui, false, tl!("Room it takes on this computer"), about, &mut |ui| {
                ui.label(RichText::new(&room).color(t.dim));
            });
            // What isn't found is said.
            let (folders, messages) = s.files_left_out();
            for (n, said) in [
                (folders, tl!("Folders left out of the search: the words of their attachments would take too much memory")),
                (messages, tl!("Messages whose attachments have more words than are kept: some aren't found")),
            ] {
                if n > 0 {
                    o.setting(ui, false, said, None, &mut |ui| {
                        ui.label(RichText::new(n.to_string()).color(t.dim));
                    });
                }
            }
            if s.files_progress().0 == quatrelle_engine::FilesStep::Stopped {
                o.setting(ui, false, tl!("An attachment took too long to read. The others are read once Quatrelle is started again."), None, &mut |_| {});
            }
        },
    );
}
