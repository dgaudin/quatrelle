// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The window (`MailApp`), in parts: each continues `impl MailApp` with what it draws or does.

mod actions;
mod agents;
mod alt_code;
mod attached;
pub(crate) mod chrome;
mod costs;
mod dropped;
mod file_dialogs;
mod frame;
mod keys;
mod meetings;
mod sending;
pub(crate) mod source;
mod updates;
mod webex;
mod windows;

#[cfg(test)]
pub(crate) use agents::AgentAsk;
pub use agents::{AGENTS_OFF, AgentAnswer, AgentLogLine, AgentOutcome, Agents};

pub(crate) use actions::cleaned_on_written_host;
pub(crate) use actions::{PictureAsk, mail_button_words};
pub use alt_code::alt_codes;
pub use chrome::MIN_WINDOW_SIZE;
pub(crate) use chrome::{ProgressWindow, SearchDrop, progress_line, scope_label};
#[cfg(test)]
pub(crate) use chrome::{close_all_items, tabs_of};
pub(crate) use chrome::{junk_menu, quick_steps_menu, run_quick_step};
pub(crate) use costs::Merging;
pub(crate) use file_dialogs::FileDialogs;
pub use file_dialogs::PrintForm;
pub(crate) use frame::DesktopLook;
pub(crate) use frame::FrameGuard;
pub use frame::FramePart;
pub(crate) use frame::PaneSizes;
#[cfg(test)]
pub(crate) use frame::WHEEL_NOTCH;
#[cfg(test)]
pub(crate) use frame::zoom_for as frame_zoom;
pub(crate) use frame::{Caught, guarded_window};
#[cfg(test)]
pub(crate) use frame::{PanicAt, panic_if};
pub use keys::browser_claims_key;
pub(crate) use keys::delete_from_window;
pub(crate) use keys::own_menu;
#[cfg(test)]
pub(crate) use keys::text_box_menu;
pub(crate) use keys::{advanced_search_asked, key_tips, keymap, panes, people_box_drawn};
pub use keys::{picked_input, plain_paste_input};
pub(crate) use keys::{take_menu_pasted, take_plain_pasted};
#[cfg(test)]
pub(crate) use meetings::{PageOutcome, ProfileKind, page_line};
pub(crate) use meetings::{meeting_browser, meeting_profile};
#[cfg(test)]
pub(crate) use windows::WindowItem;
pub(crate) use windows::{ItemWindow, at_zoom, forget_open, title_bars_in};
pub use windows::{WindowPlace, after_open};
