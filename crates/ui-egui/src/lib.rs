// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Quatrelle's egui front end: the familiar three-pane mail layout (folders, message list,
//! reading pane) with a simplified ribbon, search box, inline compose and account dialogs.
//!
//! The UI is thin: it reads [`Session`] state and changes it through commands (by id), so the
//! toolbar, menus, shortcuts and agents all behave the same. The network sits behind
//! [`Backend`] and platform services (file dialogs, opening files, the clock) behind
//! [`Services`], so nothing here depends on threads, sockets or a windowing crate.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

/// An interface string in the current language (see [`i18n`]).
macro_rules! tl {
    ($s:expr) => {
        $crate::i18n::t($s)
    };
}

/// A translated template with `{name}` values filled in: `tf!("Saved {path}", path = p.display())`.
macro_rules! tf {
    ($s:expr $(, $k:ident = $v:expr)* $(,)?) => {
        $crate::i18n::tfmt($s, &[$((stringify!($k), &$v.to_string())),*])
    };
}

mod a11y;
mod action;
mod app;
mod dialogs;
pub mod i18n;
mod look;
mod marks;
mod os_windows;
mod panes;
mod reading;
mod rich_edit;

mod services;
mod spellcheck;
mod state;

pub use action::{Action, ContactsScope};

// Each part by its own name, wherever its file sits (`crate::list`, `quatrelle_ui_egui::theme`).
use dialogs::pim_dialogs;
pub use look::thumbs::VideoFrame;
pub use look::{bidi, craft_fonts, first_readable, icons, motion, theme};
use look::{thumbs, widgets};
pub use panes::backstage;
use panes::{calendar, conversations, list, nav, notes, organize, people, reminders, tasks};
pub use widgets::RibbonGroups;

use std::collections::HashMap;
use std::path::PathBuf;

use egui::{Align, Color32, Key, Layout, Margin, RichText, Sense, Ui, vec2};
use quatrelle_engine::model::{MessageKey, SyncStatus};
use quatrelle_engine::{CalMode, Module, ReadingPane, SearchScope, Session};
use serde_json::{Value, json};

use app::key_tips;
pub use app::{
    AGENTS_OFF, AgentAnswer, AgentLogLine, AgentOutcome, FramePart, MIN_WINDOW_SIZE, PrintForm, WindowPlace, after_open, alt_codes,
    browser_claims_key, picked_input, plain_paste_input,
};
pub(crate) use app::{SearchDrop, cleaned_on_written_host, junk_menu, meeting_browser, meeting_profile, quick_steps_menu, scope_label};
pub use dialogs::{Dialog, PropertiesForm};
use icons::Icon;
pub use os_windows::APP_ID;
pub use os_windows::trace_window;
use os_windows::{first_frame, os_window, window_title};
pub use services::{
    Abilities, Audio, Backend, BrowserProfile, COPIES_NOT_SAID, ChatButtons, ChatNoteAction, ChatSpot, FileAsk, Lane, MailNote, NO_DEFAULT_PRINTER,
    NoticesHidden, NullBackend, NullServices, Playing, PrintJob, PrintOutcome, Printer, Printers, Recording, ReminderAction, RingAction,
    SENDING_BROKE, SPEEDS, Services, Sides, TrayAction, TrayIcon, Trouble, UpdateOutcome, UpdateState, Work,
};
pub use state::UiState;
use theme::Tokens;

/// How the app reads HTML from the clipboard, set once at start (the clipboard is the
/// platform's; a build without one has none).
static CLIPBOARD_HTML: std::sync::OnceLock<fn() -> Option<String>> = std::sync::OnceLock::new();

/// Tell the editor how to read HTML from the clipboard, so text pasted from Outlook, Word or a
/// web page keeps its look.
pub fn set_clipboard_html(read: fn() -> Option<String>) {
    let _ = CLIPBOARD_HTML.set(read);
}

/// HTML on the clipboard (`None` when there is none).
pub(crate) fn clipboard_html() -> Option<String> {
    CLIPBOARD_HTML.get().and_then(|read| read())
}

/// How the app puts HTML on the clipboard (with the text for apps that take text alone), set
/// once at start: Copy and Cut in the editor then keep the look, for Outlook or Word to paste.
static CLIPBOARD_HTML_WRITER: std::sync::OnceLock<fn(&str, &str)> = std::sync::OnceLock::new();

/// Tell the editor how to put HTML and text on the clipboard together.
pub fn set_clipboard_html_writer(write: fn(&str, &str)) {
    let _ = CLIPBOARD_HTML_WRITER.set(write);
}

/// Put `html` on the clipboard, with `text` for apps that take text alone; `false` when the app
/// can't (the caller then copies the text the usual way).
pub(crate) fn write_clipboard_html(html: &str, text: &str) -> bool {
    match CLIPBOARD_HTML_WRITER.get() {
        Some(write) => {
            write(html, text);
            true
        }
        None => false,
    }
}

/// Whether the message being written shows in the reading pane: when it isn't popped out, or
/// where windows of its own can't open (the browser).
pub(crate) fn compose_inline(c: &quatrelle_engine::Compose, ctx: &egui::Context) -> bool {
    !c.window || ctx.embed_viewports()
}

/// Put message `id`'s editor at hand (`st.editor`), keeping the one there for later.
pub(crate) fn use_editor(st: &mut UiState, id: u64) {
    if st.editor.as_ref().is_some_and(|e| e.id == id) {
        return;
    }
    if let Some(e) = st.editor.take() {
        st.editors.insert(e.id, e);
    }
    st.editor = st.editors.remove(&id);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RibbonTab {
    Home,
    SendReceive,
    /// The folder shown, as Outlook's Folder tab: in Mail, a folder's own actions (those of its
    /// right-click menu in the folder pane); in the Calendar, People and Tasks, their folders'.
    Folder,
    View,
    /// While searching, as Outlook's Search tab: the scope, terms to narrow it, Close Search.
    Search,
}

pub struct MailApp {
    pub session: Session,
    pub backend: Box<dyn Backend>,
    pub services: Box<dyn Services>,
    pub ui: UiState,
    /// The contacts' pictures being read and decoded off the window's thread, one for each form
    /// that asked (the main window's dialog, a contact's window): each answer is applied in
    /// [`MailApp::pump`] while the form it is for is still open. Not in `UiState`, which is saved.
    picture_asks: Vec<app::PictureAsk>,
    /// The contact forms' header pictures being made on the pictures lane, from their bytes.
    header_photos: Vec<pim_dialogs::HeaderPhotoAsk>,
}

impl MailApp {
    pub fn new(mut session: Session, backend: Box<dyn Backend>, mut services: Box<dyn Services>) -> MailApp {
        // Mail kept as Outlook's Cached Exchange Mode keeps it, from the start (the saved
        // choice, if any, follows with the rest of the preferences).
        session.apply_sync_prefs();
        // The spelling dictionaries, read once in the background (nothing in the browser), with
        // the words added to them so far.
        spellcheck::start();
        spellcheck::set_personal(session.prefs.spelling.clone());
        let seen = session.notices.len();
        let has_files = !services.downloads();
        let updates_itself = services.updates_itself();
        let (data_folder, pending_move) = (services.data_folder(), services.pending_data_move());
        let mut session = session;
        // The window reads the address book a slice a frame: the session never reads it whole.
        session.interactive = true;
        // A PDF draws what its font lacks with the fonts the window does (upstream issue #291).
        session.print_fallbacks = theme::print_fallbacks(None);
        session.print_typefaces = theme::print_monospace();
        session.print_pictures = Some(panes::print::attached::body_picture);
        // A search's slices keep to a share of each frame, by the window's clock (the engine
        // reads none: std's panics in the browser, web-time's runs there too).
        let started = web_time::Instant::now();
        session.set_search_clock(Some(quatrelle_engine::SearchClock { budget: SEARCH_FRAME_SHARE, now: Box::new(move || started.elapsed()) }));
        session.set_zone(services.zone().as_deref());
        // The user's own keyboard shortcuts, beside the account list. A cache kept in memory, the
        // browser's, has no folder ("memory").
        let folder = session.store.as_ref().map(|s| s.root().to_path_buf()).filter(|r| r.is_absolute());
        let (keymap, said) = folder.map(|f| app::keymap::read(&f, &session.registry())).unwrap_or_default();
        if let Some(said) = said {
            session.notice(said, true);
        }
        match services.take_data_moved() {
            Some(Ok(to)) => session.notice(tf!("Your mail is now kept in {folder}", folder = to.display().to_string()), false),
            Some(Err(e)) => session.notice(tf!("Your mail couldn't be moved, so it stays where it was: {error}", error = e), true),
            None => {}
        }
        let craft_apps: Vec<(&'static str, PathBuf)> = ["pdfcraft", "wordcraft", "gridcraft", "deckcraft", "photocraft", "filmcraft", "soundcraft"]
            .into_iter()
            .filter_map(|c| services.craft_app(c).map(|p| (c, p)))
            .collect();
        let mut app = MailApp {
            session,
            backend,
            services,
            ui: UiState {
                tokens: Tokens::light(),
                closing_anyway: false,
                voices_told: false,
                held_went: false,
                sends_told: false,
                held_all: false,
                returned_at_close: None,
                graphics_lost: false,
                caught: Default::default(),
                #[cfg(test)]
                test_panic: None,
                close_now: false,
                close_after_compact: false,
                quitting: false,
                put_away: false,
                mail_noted: Vec::new(),
                mail_noted_of: Default::default(),
                mail_checked: 0.0,
                unread_told: None,
                loose_raise: None,
                attached_pictures: Default::default(),
                attached_sources: Default::default(),
                close_checked: None,
                update: UpdateState::None,
                update_failed: None,
                update_outcome: None,
                update_later: None,
                update_told: None,
                update_answered: false,
                update_put_off: false,
                deleted_answered: false,
                restart_wanted: false,
                close_asked: false,
                reminders: reminders::State::default(),
                progress: None,
                has_files,
                updates_itself,
                browsers: None,
                meeting_profiles: None,
                data_folder,
                pending_move,
                dark: None,
                system_accent: true,
                high_contrast: false,
                contrast_asked: false,
                ribbon_collapsed: false,
                tab: RibbonTab::Home,
                search_text: String::new(),
                focus_search: false,
                search_focused: false,
                search_cursor_end: false,
                search_due: None,
                search_drop: SearchDrop::None,
                compose_alert: None,
                merge: Default::default(),
                compose_area: None,
                send_asked: None,
                send_confirmed: None,
                attachment_view: None,
                shown_as: Default::default(),
                attachment_click: None,
                attachment_selected: None,
                attachments_active: false,
                attachment_hovered: false,
                ribbon_rect: None,
                top_bar_rect: None,
                ribbon_panel_rect: None,
                ribbon_tabs_rect: None,
                ribbon_icons_from: usize::MAX,
                ribbon_groups: HashMap::new(),
                dialog: None,
                pictures: reading::Pictures::default(),
                video_thumbs: HashMap::new(),
                thumbs_asked: Default::default(),
                cell_heights: reading::CellHeights::default(),
                toasts: Vec::new(),
                seen_notices: seen,
                scroll_to_focus: false,
                backstage_typing: false,
                list_page: 10,
                keymap,
                second_key: None,
                raise_source: None,
                source_headers: Default::default(),
                fonts_ready: false,
                logic_ran: false,
                textures_told: 0,
                compose_shown: Default::default(),
                editors: HashMap::new(),
                dialog_for: None,
                dialog_list: None,
                pane_sizes: Default::default(),
                window_dialog: None,
                held_in_window: None,
                files: Default::default(),
                event_windows: Vec::new(),
                event_window_ids: 0,
                item_windows: Vec::new(),
                item_window_ids: 0,
                dialogs_waiting: Default::default(),
                own_windows: false,
                editor: None,
                quote_editors: Default::default(),
                quote_focus: None,
                across: Default::default(),
                compose_find: Default::default(),
                people: Default::default(),
                craft_apps: Vec::new(),
                language: i18n::AUTO.into(),
                words_lang: None,
                fonts: (None, None),
                rtl_font: None,
                emoji_asked: false,
                cjk_loaded: None,
                quoted_in: None,
                han_missing: false,
                title_base: "Quatrelle".into(),
                places: Default::default(),
                page_message: None,
                window_of: HashMap::new(),
                title_shown: String::new(),
                tray_shown: TrayIcon::default(),
                focus_main: false,
                teams_scroll: std::cell::Cell::new(false),
                write_in: None,
                desktop_look: Default::default(),
                kept_sections: (None, None),
                video_files: HashMap::new(),
                video_frames: HashMap::new(),
                videos: reading::Videos::default(),
                bodies: reading::Bodies::default(),
                long_text: HashMap::new(),
                text_selection: Default::default(),
                find: reading::Finds::default(),
                backstage: None,
                print_page: None,
                mini_month: None,
                todo_bar_drag: None,
                cal_scrolled: [None; 2],
                people_query: String::new(),
                contact_search: String::new(),
                people_book: None,
                people_picked: Default::default(),
                list_rows: None,
                row_styles: Default::default(),
                want_previews: Vec::new(),
                want_excerpts: Vec::new(),
                column_dragged: None,
                notes_query: String::new(),
                cal_search: calendar::CalSearch::default(),
                months_drag: 0.0,
                cal_drag: None,
                cal_slot_drag: None,
                cal_strip_drag: None,
                cal_day_drag: None,
                cal_slot_view: None,
                cal_pick: None,
                note_selected: None,
                tasks: Default::default(),
                todo_memo: Default::default(),
                note_windows: Vec::new(),
                person: None,
                invite: Vec::new(),
                drag_out: None,
                can_drag_out: false,
                load_typefaces: Vec::new(),
                conversations: Default::default(),
                peek: Default::default(),
                teams_queue: Default::default(),
                talk_active_at: 0.0,
                quiet: 0,
                talk_status_all: false,
                talk_status_account: None,
                talk_search: Default::default(),
                agents: Default::default(),
            },
            picture_asks: Vec::new(),
            header_photos: Vec::new(),
        };
        app.ui.craft_apps = craft_apps;
        app.ui.can_drag_out = app.services.can_drag_out();
        app
    }

    /// A file the user started dragging out of the window, for the app to hand to the system's
    /// drag and drop (egui can't).
    pub fn take_drag_out(&mut self) -> Option<PathBuf> {
        self.ui.drag_out.take()
    }

    /// Register the UI fonts, preferring an installed system font (call before the first frame).
    pub fn install_fonts(&mut self, ctx: &egui::Context, regular: Option<Vec<u8>>, bold: Option<Vec<u8>>) {
        self.ui.fonts = (regular.clone().map(std::sync::Arc::new), bold.clone().map(std::sync::Arc::new));
        bidi::set_coverage(regular.as_deref());
        if !bidi::covers_rtl() {
            self.ui.rtl_font = self.services.rtl_font();
        }
        // PDFs are written in the same fonts (printing, saving as one), shared with the window's.
        // One that can't be put in a PDF (its outlines vary, or go by numbers of their own): another
        // of the system's.
        let embeds = |f: &std::sync::Arc<Vec<u8>>| quatrelle_engine::print::embeds(f);
        let own = self.ui.fonts.0.clone().filter(embeds).map(|r| (r, self.ui.fonts.1.clone().filter(embeds)));
        let other = || self.services.print_fonts().map(|(r, b)| (std::sync::Arc::new(r), b.map(std::sync::Arc::new)));
        if let Some(fonts) = own.or_else(other) {
            self.session.print_fonts = Some(fonts);
        }
        self.session.print_fallbacks = theme::print_fallbacks(self.ui.rtl_font.as_deref());
        // Those messages named already stay for their paper.
        let named = std::mem::take(&mut self.session.print_typefaces).into_iter().filter(|t| t.name != quatrelle_engine::print::MONOSPACE);
        self.session.print_typefaces = theme::print_monospace().into_iter().chain(named).collect();
        theme::install_fonts_with(ctx, regular, bold, Vec::new(), self.ui.rtl_font.clone());
        // Emoji as pictures, from the system's colour emoji font (kept by egui across font changes).
        if !std::mem::replace(&mut self.ui.emoji_asked, true) {
            look::emoji::install(ctx, &mut *self.services);
        }
        self.ui.fonts_ready = true;
        // Every path into the window comes here first, with its context: from now on a screen
        // reader's update is read over (`a11y`; added once, however often called).
        ctx.add_plugin(a11y::ReadOver::default());
        ctx.add_plugin(key_tips::KeyTips::default());
    }

    /// Draw in the chosen language. Chinese, Japanese and Korean fonts are always there as
    /// fallbacks (the language menu names them in their own script, and mail may be in them),
    /// the chosen language's own first: they draw shared characters differently.
    fn apply_language(&mut self, ctx: &egui::Context) {
        let lang = i18n::Lang::from_pref(&self.ui.language);
        i18n::set_current(lang);
        // Meeting mail in the window's language, and the default categories, untouched, named
        // in it (issue #235).
        if self.ui.words_lang != Some(lang.code()) {
            self.ui.words_lang = Some(lang.code());
            self.session.mail_words = i18n::mail_words();
            self.session.name_default_categories();
        }
        // The calendar's weeks from the language's first day, unless one is chosen; the date boxes
        // and the repeat dialog know it through the window.
        self.session.set_language_first_day(lang.first_day());
        crate::pim_dialogs::pickers::set_first_day(ctx, u32::from(self.session.first_day()));
        self.sync_quote_words();
        let first = if lang.cjk() { lang.code() } else { "zh-hans" };
        // Shown text with Chinese characters no font has (the browser has only the fonts it
        // brought; Simplified Chinese's is too large to bring, so it's fetched when wanted).
        if std::mem::take(&mut self.ui.han_missing) {
            self.services.want_font("zh-hans");
            self.ui.cjk_loaded = None;
        }
        if lang.code() == "zh-hans" {
            self.services.want_font("zh-hans");
        }
        if self.ui.cjk_loaded != Some(first) {
            self.ui.cjk_loaded = Some(first);
            // Korean has its own font; Simplified Chinese's covers Japanese kana too.
            let second = if first == "ko" { "zh-hans" } else { "ko" };
            let mut cjk: Vec<(Vec<u8>, u32)> = Vec::new();
            for code in [first, second] {
                if let Some(f) = self.services.cjk_font(code)
                    && !cjk.iter().any(|(b, i)| *i == f.1 && b.len() == f.0.len())
                {
                    cjk.push(f);
                }
            }
            if !cjk.is_empty() {
                let (r, b) = (self.ui.fonts.0.as_ref().map(|f| f.to_vec()), self.ui.fonts.1.as_ref().map(|f| f.to_vec()));
                theme::install_fonts_with(ctx, r, b, cjk, self.ui.rtl_font.clone());
                ctx.request_repaint();
            } else if self.services.font_pending() {
                // Asked again once it has come.
                self.ui.cjk_loaded = None;
            } else if lang.cjk() && !(craft_fonts::has_script("Jpan") || craft_fonts::has_script("Hans")) {
                // (Otherwise the built-in fallbacks, installed with the other fonts, draw them.)
                log::warn!("no Chinese/Japanese/Korean font found: those characters can't be drawn");
            }
        }
    }

    /// Replies quote their original's header in the interface's language, and the block of
    /// Nextcloud links is written in it (commands given at start-up run before the first frame
    /// sets it).
    fn sync_quote_words(&mut self) {
        let lang = i18n::Lang::from_pref(&self.ui.language);
        if self.ui.quoted_in.replace(lang.code()) != Some(lang.code()) {
            self.session.quote_words = i18n::quote_words(lang);
            self.session.cloud.words = i18n::link_words(lang);
            self.session.conflict_words = i18n::conflict_words(lang);
            self.session.set_merge_names(i18n::merge_names(lang));
            // The assistant's summaries in it too, whatever the mail's language.
            self.session.assistant_language = format!("{} ({})", lang.name(), lang.code());
        }
    }

    /// Run a command, reporting failures in a toast. Send first waits for the names its fields
    /// are still resolving ([`dialogs::people_field::PeopleFields::gate_send`]; `logic` runs it
    /// once they're settled, or says why it can't go).
    pub fn run(&mut self, id: &str, params: Value) {
        if id == "compose.send" {
            let now = self.ui.close_checked.unwrap_or(0.0);
            if self.ui.people.gate_send(&mut self.session, &params, now) {
                return;
            }
        }
        // Everyone put in Bcc sets To and Cc anew, which would forget what a field left out.
        if id == "compose.hideRecipients" && self.session.compose.as_ref().is_some_and(|c| self.ui.people.has_losses(c.id)) {
            self.ui.compose_alert = Some(dialogs::people_field::left_out_stop());
            return;
        }
        self.run_now(id, params);
    }

    /// Run a command now, whatever its fields are still resolving.
    pub(crate) fn run_now(&mut self, id: &str, mut params: Value) {
        use quatrelle_engine::CmdError;
        self.sync_quote_words();
        // Sent from the window: for as long as chosen, its Send can be undone.
        if id == "compose.send"
            && self.session.prefs.undo_send > 0
            && let Some(p) = params.as_object_mut()
        {
            p.entry("undoable").or_insert_with(|| json!(true));
        }
        let result = self.session.run(id, &params);
        let kept = dialogs::RuleAsk::may_ask(id).then(|| params.clone());
        let moved = params.get("ref").or(params.get("uid")).and_then(Value::as_str).filter(|_| id == "contact.move").map(str::to_string);
        // The params may carry what was typed (a password): wiped once the command has read them.
        wipe_strings(&mut params);
        match result {
            // Held to be looked at first: said in the message's window when it has one.
            Ok(v) if id == "compose.send" && v.get("check").is_some() => {
                let found: Vec<quatrelle_engine::SendCheck> = serde_json::from_value(v["check"].clone()).unwrap_or_default();
                self.ui.dialog_for = self.session.compose.as_ref().map(|c| c.id);
                // A file said attached alone: its own question, not the security check's.
                let alone = found.iter().all(|f| *f == quatrelle_engine::SendCheck::MissingAttachment);
                self.ui.dialog = Some(if alone && !found.is_empty() { Dialog::NoAttachment } else { Dialog::SendCheck(found) });
            }
            // A mail merge: what would go is said whole, and nothing goes until it's agreed to.
            Ok(v) if id == "compose.send" && v.get("merge").is_some() => {
                let summary: quatrelle_engine::MergeSummary = serde_json::from_value(v["merge"].clone()).unwrap_or_default();
                self.ui.dialog_for = self.session.compose.as_ref().map(|c| c.id);
                self.ui.dialog = Some(Dialog::Merge(Box::new(summary)));
            }
            // Someone else's message, or one that loses its encryption: said before it opens.
            Ok(v) if let Some(ask) = dialogs::AgainForm::from_answer(id, &v) => {
                // One opened apart has no dialog of its own: the main window's, brought forward.
                self.ui.focus_main |= ask.message().is_some_and(|k| self.session.loose(&k).is_some());
                self.ui.dialog = Some(Dialog::Again(ask));
            }
            // A rule would send by itself, or rules run now would: whom to is shown first.
            Ok(v) if let Some(p) = kept => {
                self.ask_about_rules(id, &p, &v);
            }
            Ok(v) if let Some(was) = moved => self.contact_went(&was, &v),
            // Written again where it was: in the reading pane, it's brought in sight.
            Ok(_) if id == "compose.undoSend" => {
                if self.session.compose.as_ref().is_some_and(|c| !c.window) {
                    self.ui.backstage = None;
                    self.ui.focus_main = true;
                }
            }
            Ok(_) => {}
            // Not from an account that can send: said over the message, as why it didn't go.
            Err(CmdError::Disabled(_))
                if id == "compose.send"
                    && let Some(b) = self.session.compose_send_block() =>
            {
                self.ui.compose_alert = Some(reading::send_block_text(b));
            }
            // The online archive's refusal is said: the user asked for a change that isn't made.
            Err(CmdError::Disabled(m)) if m == quatrelle_engine::ARCHIVE_READ_ONLY => self.session.notice(m, true),
            // Nor is mail that can't go to another account at all left without a word.
            Err(CmdError::Disabled(m)) if quatrelle_engine::model::job::transfer::is_transfer_refusal(&m) => {
                let count = self.session.selected_iter().count().to_string();
                self.session.notice_with("{count} messages stay where they were: {error}", &[("count", &count), ("error", &m)], true);
            }
            // Not possible now (a button that does nothing to do): logged, never shown.
            Err(CmdError::Disabled(m)) => log::info!("{id}: {m}"),
            // What went wrong with the message being written is said over it, in its own
            // window if it has one, as Outlook does (not in the main window's corner).
            Err(CmdError::Params(m) | CmdError::Failed(m)) if id.starts_with("compose.") && self.session.compose.is_some() => {
                self.ui.compose_alert = Some(m);
            }
            Err(CmdError::Params(m) | CmdError::Failed(m)) => self.session.notice(m, true),
            Err(e) => self.session.notice(e.to_string(), true),
        }
    }

    /// A `mailto:` link or a mail file the system handed Quatrelle (as its mail app, or through
    /// Open with): a new message to write, the message shown, or what a calendar or contacts
    /// file holds, with the question whether to add it. Nothing is sent, nothing is attached
    /// and nothing is added.
    pub fn open_handed(&mut self, what: &str) {
        use quatrelle_engine::CmdError;
        let mailto = quatrelle_engine::model::mailto::is_mailto(what);
        let r = if mailto { self.session.run("mail.mailto", &json!({"url": what})) } else { self.session.run("file.open", &json!({"path": what})) };
        let name = what.rsplit(['/', '\\']).next().unwrap_or(what).to_string();
        match r {
            Ok(_) if mailto => self.ui.backstage = None,
            Ok(v) => {
                self.ui.backstage = None;
                match v.get("kind").and_then(Value::as_str) {
                    Some("calendar" | "contacts") => self.ui.dialog = Some(Dialog::AddFromFile(Box::new(dialogs::FileHolds::from_answer(&v)))),
                    // An Outlook message file: shown once it's read (`pump`).
                    Some("reading") => {}
                    // A message: read apart, in a window of its own, as Outlook opens one.
                    Some("message") if v.get("key").is_some() => self.raise_loose(&v),
                    _ => self.ui.dialog = Some(Dialog::preview(&v, &self.session.clock)),
                }
            }
            Err(CmdError::Disabled(_)) if mailto => {
                self.session.notice(tl!("Add an account first: a new message needs an account to send from.").to_string(), true)
            }
            Err(CmdError::Disabled(_)) => {
                self.session.notice(tl!("Add an account first: events and people are kept with an account.").to_string(), true)
            }
            Err(e) => {
                let why = crate::i18n::error(e.to_string().trim_start_matches("bad parameters: "));
                self.session.notice(tf!("Couldn't open {file}: {error}", file = name, error = why), true);
            }
        }
    }

    /// Take in what the workers sent; `true` when a server-side search was answered (the list
    /// changed, so the frame is drawn again at once rather than at the next idle tick), or Teams'.
    fn pump(&mut self) -> bool {
        let (now, offset) = self.services.clock();
        let before = self.session.clock.offset;
        self.session.set_clock(now, offset);
        // The offset changed (summer time, or the system's zone did): which zone it is, again.
        if offset != before {
            self.session.set_zone(self.services.zone().as_deref());
        }
        let mut answered = false;
        let mut events = self.backend.poll();
        self.ui.teams_queue.take(&mut events);
        // A folder changed several times since the last look (a sync saves a folder more than
        // once, Download all after each message) is read again once, for its last change: each
        // was a reload of the whole folder on the window's thread.
        let mut last: HashMap<(&str, &str), usize> = HashMap::new();
        for (i, e) in events.iter().enumerate() {
            if let quatrelle_engine::model::Event::FolderChanged { account, folder } = e {
                last.insert((account.as_str(), folder.as_str()), i);
            }
        }
        let skip: std::collections::HashSet<usize> = events
            .iter()
            .enumerate()
            .filter_map(|(i, e)| match e {
                quatrelle_engine::model::Event::FolderChanged { account, folder } => {
                    (last.get(&(account.as_str(), folder.as_str())) != Some(&i)).then_some(i)
                }
                _ => None,
            })
            .collect();
        drop(last);
        for (i, e) in events.into_iter().enumerate() {
            if skip.contains(&i) {
                continue;
            }
            answered |= matches!(e, quatrelle_engine::model::Event::Found { .. });
            let merging = app::Merging::of(&e);
            // Each under its own guard: one that panics loses itself, not the events after it in
            // the batch (a `Sent`, an answer a window waits for). The panic is the frame's, told
            // to the guard at its end.
            let applied = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                #[cfg(test)]
                if i == 0 {
                    self.panic_at(app::PanicAt::Event);
                }
                self.session.apply(e);
            }));
            if let Err(payload) = applied {
                self.ui.caught.keep(payload);
            }
            if let Some(m) = merging {
                m.done();
            }
        }
        answered |= self.ui.teams_queue.apply(&mut self.session, conversations::TEAMS_EVENTS_A_FRAME);
        self.files_filed();
        self.msgs_saved();
        // Sign-in pages go to the browser.
        for url in std::mem::take(&mut self.session.open_urls) {
            if let Err(e) = self.services.open_url(&url) {
                self.session.notice(tf!("The sign-in page couldn't be opened: {error}", error = e), true);
            }
        }
        // Files chosen in the browser's picker.
        for (purpose, name, data) in self.services.take_picked() {
            if let Some(account) = purpose.strip_prefix("certificate:") {
                self.ui.dialog = Some(Dialog::Certificate {
                    account: account.to_string(),
                    path: name,
                    data: Some(data),
                    password: quatrelle_engine::model::Secret::field(),
                });
            } else if purpose == "picture" {
                let size = rich_edit::own_size(&data);
                self.insert_picture(json!({"name": name, "data": data}), size);
            } else if purpose == "contact-picture" {
                self.contact_picture_picked(&name, &data);
            } else if purpose == "contacts-too-big" {
                self.session.notice(tl!("This file is too big to import"), true);
            } else if purpose == "contacts" {
                self.open_picked_contacts(name, data);
            } else {
                self.run("compose.attach", json!({"name": name, "data": data}));
            }
        }
        // A contact's picture read and decoded off the window's thread comes back here.
        self.take_picture_in();
        // Snoozed mail that is due comes back.
        self.session.tick();
        answered
    }

    fn flush_jobs(&mut self) {
        self.send_mark_work();
        self.send_index_work();
        self.send_files_work();
        self.send_fraud_work();
        self.send_link_work();
        self.send_elsewhere_work();
        self.send_draft_work();
        self.send_merge_work();
        for j in self.session.take_jobs() {
            self.backend.submit(j);
        }
    }

    /// Preferences and theme for the app to save.
    pub fn saved_state(&self) -> Value {
        json!({ "prefs": self.session.settings_to_save().to_saved(), "dark": self.ui.dark, "systemAccent": self.ui.system_accent, "highContrast": self.ui.high_contrast, "ribbonCollapsed": self.ui.ribbon_collapsed, "language": self.ui.language, "windows": self.ui.places, "peopleView": self.session.prefs.people_view, "peopleList": self.session.prefs.people_list, "listColumns": self.session.prefs.earlier_widths(), "envelope": self.session.envelope_keys(), "unsavedPdfs": self.unsaved_pdfs() })
    }

    /// What [`MailApp::saved_state`] kept, taken back; `Value::Null` when nothing was yet.
    pub fn restore_state(&mut self, v: &Value) {
        // Each setting read alone: one that another version typed otherwise starts over, the
        // others are kept (and saved again as they are). Only names are logged: a value, or
        // serde's words about it, could be an address.
        if let Some((mut p, unread)) = v.get("prefs").and_then(quatrelle_engine::Prefs::from_saved) {
            if !unread.is_empty() {
                log::warn!(
                    "{} saved settings or list items couldn't be read (a setting starts from its default, a list item is kept as it was and saved again): {}",
                    unread.len(),
                    unread.join(", ")
                );
            }
            // People's look was kept with the window's settings before the preferences had it:
            // carried over once (the window's are still written, for an older Quatrelle).
            let saved = v.get("prefs");
            if saved.and_then(|s| s.get("peopleView")).is_none()
                && let Some(pv) = saved_key(v, "peopleView")
            {
                p.people_view = pv;
            }
            if saved.and_then(|s| s.get("peopleList")).is_none()
                && let Some(pl) = saved_key(v, "peopleList")
            {
                p.people_list = pl;
            }
            // The table's widths the same.
            if saved.and_then(|s| s.get("columnWidths")).is_none()
                && let Some(widths) = v.get("listColumns")
            {
                p.carry_over_widths(widths);
            }
            let offline = p.work_offline;
            self.session.prefs = p;
            self.session.cal_mode = self.session.prefs.calendar_look.mode();
            // What the views keep and the preferences don't (the list's filter), and what an
            // older version changed, the view shown's.
            self.session.restore_views();
            self.session.prefs.carry_over_webex_rooms();
            self.session.follow_public_favorites();
            self.session.junk_level_chosen();
            spellcheck::set_personal(self.session.prefs.spelling.clone());
            self.session.note_new_calendars();
            self.session.refresh_list();
            self.session.open_at_start();
            // How much mail to keep, before any account connects.
            self.session.apply_sync_prefs();
            // Teams goes on with the sign-in kept (the session opened before the settings came).
            self.session.teams_start();
            self.session.talk_start();
            // Still working offline from last time: before any account connects.
            if offline {
                self.session.set_work_offline(true);
            }
            // Webex's messaging the same, after: started offline, it asks for nothing.
            self.session.webex_start();
        } else {
            // No settings kept yet (the first start): the calendars tick as they will at the next.
            self.session.note_new_calendars();
        }
        // New mail still unread as Quatrelle closed: the envelope shows again.
        if let Some(keys) = saved_key(v, "envelope") {
            self.session.restore_envelope(keys);
        }
        // Messages sent that hadn't gone yet as Quatrelle was ended.
        self.session.tell_held_at_start();
        // PDFs asked for that weren't written as Quatrelle closed.
        self.tell_unsaved_pdfs(saved_key(v, "unsavedPdfs").unwrap_or_default());
        self.ui.dark = v.get("dark").and_then(Value::as_bool);
        self.ui.system_accent = v.get("systemAccent").and_then(Value::as_bool).unwrap_or(true);
        self.ui.high_contrast = v.get("highContrast").and_then(Value::as_bool).unwrap_or(false);
        self.ui.ribbon_collapsed = v.get("ribbonCollapsed").and_then(Value::as_bool).unwrap_or(false);
        if let Some(w) = saved_key(v, "windows") {
            self.ui.places = w;
        }
        if let Some(l) = v.get("language").and_then(Value::as_str).filter(|l| *l == i18n::AUTO || i18n::Lang::from_code(l).is_some()) {
            self.ui.language = l.to_string();
        }
    }
}

/// One of the app's saved settings, read alone: the key and the kind of error are logged when it
/// can't be read (never `e`: serde's words quote the value).
fn saved_key<T: serde::de::DeserializeOwned>(state: &Value, key: &str) -> Option<T> {
    match serde_json::from_value(state.get(key)?.clone()) {
        Ok(x) => Some(x),
        Err(e) => {
            log::warn!("a saved setting ({key}) couldn't be read ({:?}) and starts from its default", e.classify());
            None
        }
    }
}

/// The list's title in the interface language.
pub(crate) fn view_title(s: &Session) -> String {
    if let Some(name) = s.open_search_folder_name() {
        return name.to_string();
    }
    match &s.search {
        Some((q, _)) => tf!("Results for “{query}”", query = q),
        None => i18n::tc("folder", &s.view_title()).to_string(),
    }
}

/// Messages the search index adds per call at most: the window indexes a slice each frame and
/// draws between them, so a big mailbox's first search never freezes it. What binds is the time
/// ([`SEARCH_FRAME_SHARE`]); this only caps a frame of quick ones.
const SEARCH_INDEX_BUDGET: usize = 4096;

/// The share of a frame a search's work takes (the rest draws it), by the window's clock: a
/// message is begun only while one as long as the frame's longest so far still fits. Counted in
/// messages (500 a frame), a frame that met long downloaded bodies took half a second.
const SEARCH_FRAME_SHARE: web_time::Duration = web_time::Duration::from_millis(6);

/// Messages the address book (recipient suggestions, Select Names, the Focused Inbox) takes in
/// per frame while it is built, the window drawing between slices: counting a summary is a
/// fraction of a microsecond, reading a folder from disk the slice's real cost, so a slice is
/// a folder or so (a 550,000-message mailbox is built in a hundred frames, a second or two).
const CONTACTS_BUDGET: usize = 5_000;

/// Wipes every string of `value`, as it is dropped: a command's params may carry a typed password.
pub(crate) fn wipe_strings(value: &mut Value) {
    match value {
        Value::String(s) => {
            #[cfg(test)]
            tests::wiped::note(s);
            drop(quatrelle_engine::model::job::Zeroizing::new(std::mem::take(s)));
        }
        Value::Array(items) => items.iter_mut().for_each(wipe_strings),
        Value::Object(fields) => fields.values_mut().for_each(wipe_strings),
        _ => {}
    }
}

#[cfg(test)]
mod tests;
