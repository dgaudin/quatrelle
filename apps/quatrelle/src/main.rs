// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Quatrelle desktop app.
//!
//! Usage: `quatrelle [--version] [--sample] [--data <folder>] [--light | --dark] [--cmd <id>[=<json>]]… [mailto:… | file]…`
//!
//! `--sample` opens a separate, local-only sample mailbox (no server needed). `--data` (or the
//! `QUATRELLE_DATA` environment variable) chooses where mail is cached. `--cmd` runs engine
//! commands at start-up (`--cmd 'list.open={"key":"sample:1:1:INBOX"}'`); `ui.file` (or
//! `ui.settings`), `ui.openExport`, `ui.options` and `ui.about` open the File page at that page (`ui.file` and
//! `ui.options` optionally `={"section":"mail"}`, one of the page's sections);
//! `ui.addAccount` (optionally `={"email":…,"advanced":true,"graph":true}` or `"pop":true`), `ui.newEvent`
//! (optionally `={"at":"YYYY-MM-DDTHH:MM","summary":…,"guests":…,"rooms":…,"scheduling":true,"finder":true}`)
//! and `ui.newContact` open those dialogs, `ui.rules` the Rules dialog, `ui.signatures` (optionally
//! `={"account":…}`) the signatures; `ui.folderSize`
//! (optionally `={"account":…}`) opens Folder Size over the File page; `ui.calendarSearch`
//! (optionally `={"query":…,"when":"all"|"upcoming"|"past"}`) shows the Calendar searched;
//! `ui.find` (optionally `={"query":…}`) opens the find bar under the message read;
//! `ui.messageProperties` the properties of the message being written.
#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

/// See `Cargo.toml`: memory freed is given back to the system rather than kept by malloc.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

/// Interface text the app draws itself (the file dialogs' titles and filters) in the window's
/// language, from the UI crate's catalogs, whose test reads this app's sources as well as its own.
macro_rules! tl {
    ($s:expr) => {
        quatrelle_ui_egui::i18n::t($s)
    };
}

/// A translated template with its `{name}` values filled in (the UI crate's `tf!`).
macro_rules! tf {
    ($s:expr $(, $k:ident = $v:expr)* $(,)?) => {
        quatrelle_ui_egui::i18n::tfmt($s, &[$((stringify!($k), &$v.to_string())),*])
    };
}

use std::path::PathBuf;
use std::sync::Arc;

use quatrelle_engine::Session;
use quatrelle_engine::model::dates::Clock;
use quatrelle_engine::model::{Event, Job};
use quatrelle_engine::store::{Store, location};
use quatrelle_net::worker::{Credentials, Pool};
use quatrelle_ui_egui::{Backend, FramePart, MailApp, Services};

#[cfg(target_os = "macos")]
mod apple_events;
mod args;
mod desktop;
mod display;
mod graphics;
mod logfile;
mod media;
mod portable;
mod screenshot;
mod secrets;
mod self_update;
mod single_instance;
#[cfg(windows)]
mod toast;
#[cfg(test)]
mod windows_manifest;
#[cfg(all(unix, not(target_os = "macos")))]
mod xdnd;

use desktop::{Desktop, drag_out, system_fonts};
use desktop::{appearance, keychain, opening};

struct PoolBackend(Pool);

impl Backend for PoolBackend {
    fn submit(&mut self, job: Job) {
        self.0.submit(job);
    }
    fn poll(&mut self) -> Vec<Event> {
        self.0.poll()
    }
}

/// Quatrelle's own handling of each window's input, before egui reads it, for every window: the
/// main one and each message's, meeting's and reminders' (eframe's `viewport_hooks` runs for all
/// of them, where `App::raw_input_hook` misses the windows drawn with `show_viewport_immediate`).
/// An item picked in a text box's right-click menu, as its key
/// ([`quatrelle_ui_egui::picked_input`]); on Windows, Alt+numpad character codes too
/// ([`quatrelle_ui_egui::alt_codes`]: their digits kept out of the text, the character Windows'
/// own); other keys taken from the window's input belong here too.
struct WindowInput;

impl eframe::ViewportHooks for WindowInput {
    /// No one-pixel offset of the window's contents: see `desktop/window_frame.rs`.
    #[cfg(windows)]
    fn window_created(&self, _viewport: egui::ViewportId, window: &winit::window::Window) {
        use winit::platform::windows::WindowExtWindows as _;
        window.set_undecorated_shadow(false);
    }

    fn raw_input(&self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        quatrelle_ui_egui::picked_input(ctx, raw_input);
        quatrelle_ui_egui::plain_paste_input(ctx, raw_input);
        #[cfg(windows)]
        quatrelle_ui_egui::alt_codes(ctx, raw_input);
    }
}

/// The window icon: the committed app icon (`cargo xtask icons`), or egui's default if it can't be decoded.
fn app_icon() -> egui::IconData {
    const PNG: &[u8] = include_bytes!("../../../assets/app-icon/hicolor/64x64/apps/ai.storyteller.quatrelle.png");
    match image::load_from_memory_with_format(PNG, image::ImageFormat::Png) {
        Ok(img) => {
            let img = img.into_rgba8();
            egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
        }
        Err(_) => egui::IconData::default(),
    }
}

struct App {
    app: MailApp,
    /// Writes the settings (`ui.json`) on a thread of its own.
    settings: Option<desktop::state_writer::StateWriter>,
    /// The window's GPU device, until its errors are only logged (`graphics::log_errors`).
    gpu: Option<eframe::wgpu::Device>,
    /// The window's GPU device, watched for its loss (`graphics::LostWatch`).
    lost: Option<graphics::LostWatch>,
    frames: u32,
    /// Answering later launches on the same data folder (`single_instance.rs`).
    instance: Option<single_instance::Server>,
    /// AI agents' control channel, while the user lets them in (upstream #255).
    agents: desktop::agents::Channel,
    /// Documents macOS sent over since the last frame (`apple_events.rs`).
    #[cfg(target_os = "macos")]
    finder: fmv_macos_events::Inbox,
    native_wayland: bool,
    /// Installs a downloaded update as Quatrelle closes.
    updater: Option<self_update::Updater>,
    /// When the settings were last looked at ([`App::keep_state`]).
    looked: std::time::Instant,
    /// `QUATRELLE_SCREENSHOT`: the window saved as a picture, then closed.
    screenshot: Option<screenshot::Shot>,
    /// Frames that don't wait for the screen kept to 60 a second (`graphics::Pacing`).
    pacing: graphics::Pacing,
}

/// How often changed settings are written while Quatrelle runs.
const KEEP_STATE_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// Closing: how long the deletes of Webex and Teams meetings are waited for, and how often
/// they're looked at.
const MEETINGS_CLOSING_LIMIT: std::time::Duration = std::time::Duration::from_secs(3);
const MEETINGS_CLOSING_STEP: std::time::Duration = std::time::Duration::from_millis(50);
/// How long closing waits for what was read of the files attached to be written, for the search:
/// past it, the next run finds it again, a little later.
const FILES_CLOSING_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);
/// How long closing waits for a document being sent to the printer.
const PRINT_CLOSING_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

impl App {
    /// Write the settings when they've changed: a reminder dismissed or a sender blocked isn't
    /// lost if Quatrelle is ended without closing (a crash, a power cut, a forced quit).
    fn keep_state(&mut self, ctx: Option<&egui::Context>, force: bool) {
        let since = self.looked.elapsed();
        if !force && since < KEEP_STATE_EVERY {
            // Something may have changed in this frame: look again when it's time, even if
            // nothing else draws a frame by then.
            if let Some(ctx) = ctx {
                ctx.request_repaint_after(KEEP_STATE_EVERY.saturating_sub(since));
            }
            return;
        }
        self.looked = std::time::Instant::now();
        // Written (when they changed) on the settings' thread: flushed to the disk, the write
        // held the window's frame, for 197 ms once while a data file was being flushed.
        if let Some(w) = &mut self.settings {
            w.keep(self.app.saved_state());
        }
    }
}

// Each part of a frame runs under the guard: a panic in it is said and Quatrelle goes on, rather
// than ending with the messages being written (`MailApp::frame_part_ended`).
impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.app.frame_part_starts(FramePart::Logic);
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.logic_unguarded(ctx, frame)));
        if self.app.frame_part_ended(ctx, FramePart::Logic, ran) {
            self.end_after_panics();
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.frame_part_starts(FramePart::Ui);
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.ui_unguarded(ui, frame)));
        if self.app.frame_part_ended(ui.ctx(), FramePart::Ui, ran) {
            self.end_after_panics();
        }
    }
    fn on_exit(&mut self) {
        self.exiting();
    }
}

impl App {
    /// Frames panicked three in a row and what's being written is kept in Drafts: closing as
    /// usual, then ending here, as the window can't be drawn (or closed) any more.
    fn end_after_panics(&mut self) -> ! {
        log::error!("the window panicked in frame after frame: ending");
        self.exiting();
        desktop::start::protect::exit_now(1)
    }

    // Every frame, the window minimized or hidden too (when eframe runs no `ui`): started again,
    // this window comes forward instead of a second one, and opens what that launch handed over.
    fn logic_unguarded(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.pacing.frame(ctx);
        // The GPU device is gone (a driver reset after a sleep): what's being written is kept as
        // drafts and Quatrelle closes, as nothing can be drawn any more.
        if self.lost.as_ref().is_some_and(graphics::LostWatch::lost) {
            self.app.graphics_lost(ctx);
        }
        if let Some(handed) = self.instance.as_ref().and_then(single_instance::Server::take) {
            single_instance::show(ctx, self.native_wayland);
            for h in &handed {
                self.app.open_handed(h);
            }
        }
        #[cfg(target_os = "macos")]
        apple_events::deliver(&self.finder, &mut self.app, ctx);
        // Mail, notifications, reminders and an update ready keep going while the window is
        // minimized or hidden, and a close from the taskbar or the Dock then is asked about here,
        // as `ui` doesn't run.
        self.app.logic(ctx);
        // What File › Options › General says of updating: off, nothing is looked for by itself.
        if let Some(u) = &self.updater {
            u.follow_choice(self.app.session.prefs.update_automatically);
        }
        // AI agents' requests (upstream #255): answered, minimized or hidden too.
        self.agents.follow(&mut self.app, ctx);
        // On a Mac a close nothing held open quits through AppKit (`apple_events::quit`); last, so
        // it sees whether a question held the window.
        #[cfg(target_os = "macos")]
        MailApp::quit_instead_of_close(ctx, apple_events::quit);
    }
    fn ui_unguarded(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // Nothing is drawn with a lost device (egui-wgpu would panic making its buffers).
        if self.app.ui.graphics_lost {
            return;
        }
        self.frames = self.frames.saturating_add(1);
        if self.frames >= graphics::STARTUP_FRAMES
            && let Some(device) = self.gpu.take()
        {
            graphics::log_errors(&device);
        }
        self.app.ui(ui);
        self.keep_state(Some(ui.ctx()), false);
        if let Some(path) = self.app.take_drag_out() {
            drag_out(frame, path);
        }
        // Its picture saved, the window closes for good, not into the notification area.
        if self.screenshot.is_some() {
            self.app.ui.quitting = true;
        }
        if let Some(shot) = &mut self.screenshot
            && shot.step(ui.ctx(), self.frames)
        {
            // The window wouldn't close by itself: end here, the state kept as closing keeps it.
            log::warn!("the window didn't close once its picture was saved: ending");
            self.exiting();
            desktop::start::protect::exit_now(0);
        }
    }
    fn exiting(&mut self) {
        // The microphone first, were it open still: what it heard goes with the other recordings,
        // cleared below.
        if let Some(sound) = self.app.services.audio() {
            sound.discard();
        }
        // A Webex, Teams or Talk meeting an open appointment window leaves unsaved goes first; with
        // none, this adds no wait. Past the limit it stays there, as after a crash: harmless. Teams
        // and Talk first, as Webex takes the windows; `|` asks all three each turn.
        let closing = std::time::Instant::now();
        while (self.app.teams_meetings_closing() | self.app.talk_closing() | self.app.webex_closing()) && closing.elapsed() < MEETINGS_CLOSING_LIMIT {
            std::thread::sleep(MEETINGS_CLOSING_STEP);
        }
        // A document on its way to the printer gets there, what sends it still reading its file (which
        // goes below, but for one written a moment ago).
        let closing = std::time::Instant::now();
        while self.app.printing_closing() {
            if closing.elapsed() >= PRINT_CLOSING_LIMIT {
                log::warn!("closing with a document still on its way to the printer");
                break;
            }
            std::thread::sleep(MEETINGS_CLOSING_STEP);
        }
        // What was being read of the files attached for the search stops where it is.
        let closing = std::time::Instant::now();
        while self.app.session.files_closing() && closing.elapsed() < FILES_CLOSING_LIMIT {
            std::thread::sleep(MEETINGS_CLOSING_STEP);
        }
        if let Some(server) = &self.instance {
            server.close();
        }
        // Agents' connection file and token go: nothing listens any more.
        self.agents.stop();
        // What the notes' windows hold; the address book's latest changes (it's written a minute
        // at most after each), and the local accounts' marks still waiting on their thread.
        self.app.save_open_notes();
        self.app.session.save_contacts();
        self.app.session.finish_local_marks();
        // A test build downloaded and checked: installed now that Quatrelle closes (unless it was
        // kept for later); a download still going stops, to carry on next time.
        if let Some(u) = &self.updater {
            u.closing();
        }
        self.keep_state(None, true);
        if let Some(w) = &mut self.settings {
            w.close();
        }
        // Files this Quatrelle handed to other apps (attachments opened, pictures made of them,
        // messages printed at once) go with it (issue #336); one an app still holds open stays,
        // for later. So does the voice recorded and not sent, which nothing would show any more: the
        // user was asked. Never another Quatrelle's still running, nor anything in the data folders.
        let s = &self.app.session;
        let cleared = quatrelle_engine::store::clear_scratch(portable::handed_kept_on_close(s), &portable::data_folders(s.store.as_ref()));
        log::info!("closing: {cleared} files handed to other apps cleared");
        // The lines logged are written on the log's thread: written before Quatrelle ends.
        log::logger().flush();
        // On a Mac, or once the graphics device was lost, end here, before eframe tears the
        // window down (`graphics::ends_before_teardown`). Every way of quitting comes here, and
        // nothing after it is needed: the window's state is saved, the log written and the data
        // files keep what they committed.
        if graphics::ends_before_teardown(cfg!(target_os = "macos"), self.lost.as_ref().is_some_and(graphics::LostWatch::lost)) {
            desktop::start::protect::exit_now(0);
        }
    }
}

fn main() -> eframe::Result {
    desktop::memory::fewer_malloc_arenas();
    // `args()` panics on an argument that isn't Unicode (a file name in another encoding).
    let given: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    // `mailto:` links and mail files: Quatrelle as the system's mail app, or Open with (`args.rs`).
    let handed = args::handed(&given);
    // Options are read only before what was handed over: a link's text never brings one.
    let args: Vec<String> = args::options(&given).to_vec();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        say_out(&format!("{}\n{}", args::version_line(), args::updates_line()));
        return Ok(());
    }
    // Asking how to start it prints that, and no window opens.
    if args.iter().any(|a| matches!(a.as_str(), "--help" | "-h" | "/?")) {
        say_out(args::USAGE);
        return Ok(());
    }
    // Before the first thread and the keychain: the process is closed to the account's other programs.
    let protection = desktop::start::protect::close_the_process();
    let cmd_args = args.clone();
    let sample = args.iter().any(|a| a == "--sample");
    // Text pasted from Outlook, Word or a web page keeps its look.
    quatrelle_ui_egui::set_clipboard_html(desktop::clipboard_html);
    // And text copied from a message keeps its look for Outlook or Word to paste.
    quatrelle_ui_egui::set_clipboard_html_writer(|html, text| {
        if let Ok(mut c) = arboard::Clipboard::new() {
            let _ = c.set_html(html.to_string(), Some(text.to_string()));
        }
    });
    // Each account is a data file in Documents\Quatrelle Files (as Outlook keeps .pst files in
    // Outlook Files); the account list and the app's state stay in the app folder. The data files'
    // folder can be moved (File › Options) when it's the usual one: a move asked for is carried
    // out now, before anything opens them.
    let chosen = sample || args.iter().any(|a| a == "--data") || quatrelle_engine::store::env_data_dir().is_some();
    // Portable (issue #4): `portable.txt` beside the app keeps everything in QuatrelleData there.
    let portable = if chosen { portable::Portable::default() } else { portable::current().clone() };
    // A notification clicked comes back to this Quatrelle (issue #273).
    #[cfg(windows)]
    toast::claim(portable.dir.is_some());
    let base = (!chosen && portable.dir.is_none()).then(location::base_root).flatten();
    let data = args
        .iter()
        .position(|a| a == "--data")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
        .or_else(|| portable.dir.clone())
        .or_else(quatrelle_engine::store::default_root);
    let root = data.map(|d| if sample { d.join("sample") } else { d });
    // One Quatrelle per data folder: started again, it brings the running one forward and leaves,
    // before it moves, logs or opens anything there (`single_instance.rs`).
    let instance = match root.as_deref().map(|r| single_instance::claim(r, &handed)) {
        Some(single_instance::Claim::Shown) => {
            say(if !handed.is_empty() {
                "Quatrelle is already running: what it was started with opens there"
            } else if args.iter().any(|a| a == "--cmd") {
                "Quatrelle is already running: its window is brought forward (--cmd is run only by the first)"
            } else {
                "Quatrelle is already running: its window is brought forward"
            });
            return Ok(());
        }
        Some(single_instance::Claim::Primary(server)) => Some(server),
        _ => None,
    };
    // Pictures pasted in a Teams conversation's box more than a week ago: a younger one may still
    // be named by a message waiting in the outbox (one too big to go inside its message goes up as
    // a file, read from there when its turn comes, a restart between).
    if let Some(dir) = quatrelle_engine::store::scratch_dir("teams") {
        quatrelle_engine::store::remove_older(&dir, quatrelle_engine::store::PASTED_KEPT, std::time::SystemTime::now());
    }
    let moved = match base.as_deref().map(location::apply_pending_move) {
        Some(Ok(Some(to))) => Some(Ok(to)),
        Some(Err(e)) => Some(Err(e)),
        _ => None,
    };
    // The sample mailbox stays a folder of files; anything else keeps its data files beside it
    // (`--data`) or in Documents.
    let files =
        (!sample).then(|| root.as_ref().map(|r| base.as_deref().map_or_else(|| r.join(location::FILES_FOLDER), location::files_dir))).flatten();
    // Diagnostics go to `quatrelle.log` in the data folder.
    let echo = cfg!(debug_assertions) || args.iter().any(|a| a == "--log");
    if let Some(path) = logfile::start(root.as_deref(), echo) {
        log::info!("{} started; log at {}", args::version_line(), path.display());
    }
    protection.log();
    logfile::log_panics();
    // What Quatrelles that have ended handed to other apps (a crash, a file held at their last
    // close) goes once it's a day old (issue #336), and the voice they had recorded at once, on a
    // thread of its own; this one's lock is taken there. Not by a launch that handed over to the
    // running window (it left above).
    let data_folders: Vec<PathBuf> = [root.clone(), files.clone()].into_iter().flatten().collect();
    if let Err(e) = std::thread::Builder::new()
        .name("left-over".into())
        .spawn(move || quatrelle_engine::store::clear_scratch(quatrelle_engine::store::LEFT_OVER, &data_folders))
    {
        log::warn!("what other apps were handed before stays: {e}");
    }
    desktop::memory::give_back_freed_memory();
    if let Some(dir) = &portable.dir {
        log::info!("portable: everything is kept in {}", dir.display());
    }
    if let Some(why) = &portable.unwritable {
        log::warn!("{why}");
        say(why);
    }

    let (now, offset) = Desktop::default().clock();
    // One closed a moment ago may still have the data files open.
    quatrelle_engine::store::another_may_be_closing(ENDING_WAITS.saturating_mul(2));
    let opening::Opened { store, moved } = match opening::open_store(root.as_deref(), files.as_deref(), moved) {
        Ok(o) => o,
        Err(stop) => opening::stop(&stop),
    };
    if sample
        && let Some(s) = &store
        && let Err(e) = quatrelle_engine::sample::seed_if_empty_at(s, now, i64::from(offset))
    {
        say(&format!("the sample mailbox couldn't be created: {e}"));
    }
    let mut session = Session::open(store.clone(), Clock::new(now, offset));
    // Mail that was on its way from one account to another goes on: here, never in the CLI.
    session.follow_transfers();
    if sample {
        quatrelle_engine::sample::give_photos(&mut session);
        quatrelle_engine::sample::give_chats(&mut session);
    }
    let desktop_data = store.as_ref().and_then(Store::data_files_dir);
    session.oauth_available = quatrelle_net::oauth::available();
    // S/MIME signers are trusted through the roots this computer trusts.
    session.set_trust_roots(quatrelle_net::trust_roots());
    session.set_card_modules(quatrelle_net::card_modules());
    session.portable = portable.dir.is_some();
    // Passwords and sign-ins: the usual folder's under the names they have always had, any
    // other's under names of its own (`desktop/keychain.rs`).
    let store = store.zip(root.as_deref()).map(|(s, r)| (s, keychain::credentials(r, session.portable, base.is_some())));
    // A release build's commit, so File › About can tell its test build from a later one.
    session.updates_stable_only = self_update::channel() != Some("test");
    session.build_sha = option_env!("QUATRELLE_BUILD_SHA").filter(|s| !s.trim().is_empty()).map(str::to_string);
    let state_path = root.as_ref().map(|r| r.join("ui.json"));
    // Test builds update themselves (`self_update.rs`); not the sample mailbox's run, unless it's
    // trying the updater out.
    let updater =
        root.clone().filter(|_| !sample || self_update::trying_out()).and_then(|r| self_update::Updater::start(r, session.build_sha.clone()));

    let saved_ui = saved_ui(state_path.as_deref());
    // The main window opens where it was, at the size it was, maximized if it was.
    let main_place: Option<quatrelle_ui_egui::WindowPlace> =
        saved_ui.as_ref().and_then(|v| v.get("windows")?.get("main").cloned()).and_then(|m| serde_json::from_value(m).ok());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(if sample { "Quatrelle – Sample mailbox" } else { "Quatrelle" })
            // Matches the desktop entry (StartupWMClass) and icon name in packaging/linux.
            .with_app_id(quatrelle_ui_egui::APP_ID)
            .with_inner_size([1320.0, 820.0])
            .with_min_inner_size(quatrelle_ui_egui::MIN_WINDOW_SIZE)
            .with_icon(Arc::new(app_icon())),
        ..Default::default()
    };
    let mut options = match main_place {
        // Opened before the text size is set: at the interface's own.
        Some(p) => eframe::NativeOptions { viewport: p.apply(options.viewport, 1.0), ..options },
        None => options,
    };
    // Quatrelle's top bar is the window's title bar, unless File › Options asked for the system's
    // (`desktop/window_frame.rs`): the window opens without the system's then.
    options.viewport = options.viewport.with_decorations(!desktop::window_frame::own_title_bar(saved_ui.as_ref()));
    graphics::configure(&mut options);
    // Every window's input goes through Quatrelle's own first: an item picked in a text box's
    // right-click menu, as its key. On Windows, Alt+numpad codes type their characters in every
    // window too (Alt+0201 is É; issue #23 upstream).
    options.viewport_hooks = Some(Arc::new(WindowInput));
    // Linux and the BSDs: through XWayland on a Wayland desktop, so attachments drag in and out.
    #[cfg(all(unix, not(target_os = "macos")))]
    if display::choose_from_env() == display::Choice::X11 {
        options.event_loop_builder = Some(Box::new(|b| {
            use winit::platform::x11::EventLoopBuilderExtX11;
            b.with_x11();
        }));
        // Its windows named as the desktop entry says, so the dock shows Quatrelle's icon.
        desktop::wm_class::name_windows(quatrelle_ui_egui::APP_ID);
    }
    // A window that can't open says why, rather than the app leaving without a word (or
    // staying in the background); a panic on the way is caught for that too.
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run(options, sample, store, session, desktop_data, base, moved, (state_path, saved_ui), (cmd_args, handed), instance, updater)
    }));
    let failed = match ran {
        Ok(Ok(())) => {
            // What was logged as the window closed, after `on_exit`.
            log::logger().flush();
            return Ok(());
        }
        // A compositor not ready yet, or no adapter that can show the window: on Linux and the
        // BSDs a new start can get past it (back here only when it couldn't be made).
        #[cfg(all(unix, not(target_os = "macos")))]
        Ok(Err(e)) => desktop::start::again::or_why(&e),
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        Ok(Err(e)) => e.to_string(),
        Err(p) => logfile::panic_said(p.as_ref()),
    };
    log::error!("the window couldn't open: {failed}");
    log::logger().flush();
    say(&format!("the window couldn't open: {failed}"));
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Quatrelle")
        .set_description(cant_open(&failed))
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
    desktop::start::protect::exit_now(1)
}

/// The settings saved last time (`ui.json`), read once as Quatrelle starts: where the window was,
/// its frame, then everything else. A file missing, damaged or unreadable is no settings, never a
/// start that fails.
fn saved_ui(path: Option<&std::path::Path>) -> Option<serde_json::Value> {
    path.and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok())
}

/// Tell standard error (and the log). `eprintln!` panics when standard error is a broken pipe,
/// which a launch from another program can leave it as (PdfCraft and GridCraft found).
fn say(what: &str) {
    log::warn!("{what}");
    let _ = std::io::Write::write_fmt(&mut std::io::stderr(), format_args!("quatrelle: {what}\n"));
}

/// Tell standard output, as `println!` would without its panic on a closed pipe.
fn say_out(what: &str) {
    let _ = std::io::Write::write_fmt(&mut std::io::stdout(), format_args!("{what}\n"));
}

/// What the message box says when the window can't open.
fn cant_open(why: &str) -> String {
    let (help, log) = if cfg!(windows) {
        (
            "Updating it may help, or starting Quatrelle with the environment variable WGPU_FORCE_FALLBACK_ADAPTER=1, which draws it with \
             Windows' software renderer.",
            "%APPDATA%\\Quatrelle\\quatrelle.log",
        )
    } else {
        ("Updating it may help.", "quatrelle.log, in Quatrelle's data folder")
    };
    format!("Quatrelle's window couldn't open:\n{why}\n\nThis is usually the graphics driver. {help}\n\nThe details are in {log}.")
}

/// How long the accounts' threads are given to end once the window is gone; and, twice that, how long a
/// Quatrelle started just then waits for their data files.
const ENDING_WAITS: std::time::Duration = std::time::Duration::from_secs(2);

/// Open the window and run the app until it closes.
#[allow(clippy::too_many_arguments)]
fn run(
    options: eframe::NativeOptions,
    sample: bool,
    store: Option<(Store, Arc<dyn Credentials>)>,
    session: Session,
    desktop_data: Option<PathBuf>,
    base: Option<PathBuf>,
    moved: Option<Result<PathBuf, String>>,
    (state_path, saved_ui): (Option<PathBuf>, Option<serde_json::Value>),
    (cmd_args, handed): (Vec<String>, Vec<String>),
    instance: Option<single_instance::Server>,
    updater: Option<self_update::Updater>,
) -> eframe::Result {
    // The guard stays here, outside the closure, so the handlers live as long as the loop.
    #[cfg(target_os = "macos")]
    let (_finder_guard, finder) = apple_events::listen();
    let pacing = graphics::Pacing::new(options.wgpu_options.surface.present_mode);
    // This thread is the window's: Compact Now never keeps it waiting to read the data file it
    // has to itself (the read fails at once, "being compacted"); writes still wait.
    quatrelle_engine::store::no_waiting();
    // The window draws its own title bar: the system's was left off it (`main`).
    let own_title_bar = options.viewport.decorations == Some(false);
    let ending = std::rc::Rc::new(std::cell::OnceCell::new());
    let ends = std::rc::Rc::clone(&ending);
    let r = eframe::run_native(
        "Quatrelle",
        options,
        Box::new(move |cc| {
            let args = cmd_args;
            #[cfg(windows)]
            let app_portable = session.portable;
            let backend: Box<dyn Backend> = match store {
                Some((store, creds)) => {
                    let mut pool = Pool::new(store, creds);
                    let _ = ends.set(pool.ending());
                    // Folders read on two connections of their own: the main one stays free
                    // for what someone is waiting on (see `SyncOptions::parallel`).
                    pool.opts.parallel = 2;
                    let ctx = cc.egui_ctx.clone();
                    pool.set_waker(Arc::new(move || ctx.request_repaint()));
                    Box::new(PoolBackend(pool))
                }
                None => Box::new(quatrelle_ui_egui::NullBackend),
            };
            let ctx = cc.egui_ctx.clone();
            #[cfg(all(unix, not(target_os = "macos")))]
            let x11 = display::choose_from_env() == display::Choice::X11;
            let style = appearance::Watch::start(
                move || ctx.request_repaint(),
                #[cfg(all(unix, not(target_os = "macos")))]
                x11,
            );
            // The updater wakes the window as the update downloads and is ready.
            if let Some(u) = &updater {
                let ctx = cc.egui_ctx.clone();
                u.set_waker(Arc::new(move || ctx.request_repaint()));
            }
            // A Wayland window can't bring itself forward (it asks for attention instead), nor
            // hide for the icon in the notification area to bring it back.
            let native_wayland = cfg!(all(unix, not(target_os = "macos")))
                && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
                && display::choose_from_env() != display::Choice::X11;
            let mut app = MailApp::new(
                session,
                backend,
                Box::new(Desktop {
                    data: desktop_data.clone(),
                    base,
                    moved,
                    style,
                    #[cfg(windows)]
                    portable: app_portable,
                    // A notification clicked wakes the window, at the message it named.
                    clicks: desktop::notified::Clicks::waking(&cc.egui_ctx),
                    updater: updater.clone(),
                    // File dialogs above the window, and modal to it where the system allows.
                    files: desktop::file_dialogs::FileDialogs::over(cc),
                    // A reminder answered from its notification wakes the window to act on it.
                    #[cfg(all(unix, not(target_os = "macos")))]
                    waker: Some(Arc::new({
                        let ctx = cc.egui_ctx.clone();
                        move || ctx.request_repaint()
                    })),
                    // A click on new mail's notification opens its message, where the window can
                    // come forward by itself.
                    #[cfg(all(unix, not(target_os = "macos")))]
                    mail_notes: desktop::tray::mail_notes::MailNotes::new(!native_wayland),
                    // The icon clicked wakes the window to come back (on the Inbox for new mail).
                    tray: desktop::tray::Tray::new(
                        Arc::new({
                            let ctx = cc.egui_ctx.clone();
                            move || ctx.request_repaint()
                        }),
                        !native_wayland,
                    ),
                    // The microphone and speakers wake the window as they open, or fail.
                    sound: media::sound::Sound::of_this_computer(&cc.egui_ctx),
                    own_title_bar,
                    // Read off the window's thread, for the first PDF not to wait on CUPS.
                    paper: desktop::PaperAsked::start(),
                    // Borderless, its title bar Quatrelle's own: kept so from the first frame
                    // (Windows; upstream issue #22).
                    frame_guard: desktop::window_frame::service(cc, own_title_bar),
                    ..Default::default()
                }),
            );
            if sample {
                app.ui.title_base = "Quatrelle – Sample mailbox".into();
            }
            let (regular, bold) = system_fonts();
            app.install_fonts(&cc.egui_ctx, regular, bold);
            // White letters on the title bar as full as dark ones (upstream issue #512).
            quatrelle_ui_egui::theme::draw_light_text_fuller(&cc.egui_ctx);
            // At the first start too, with nothing kept: the calendars tick as at the next ones.
            app.restore_state(saved_ui.as_ref().unwrap_or(&serde_json::Value::Null));
            if args.iter().any(|a| a == "--light") {
                app.ui.dark = Some(false);
            } else if args.iter().any(|a| a == "--dark") {
                app.ui.dark = Some(true);
            }
            if args.iter().any(|a| a == "--high-contrast") {
                app.ui.high_contrast = true;
            }
            // Mail merges are made on a thread of their own from the start, those given as commands too.
            app.defer_merges();
            desktop::start::run_start_commands(&mut app, &args);
            for h in &handed {
                app.open_handed(h);
            }
            // From here the open message's body is read and parsed on a thread of its own (the
            // commands above answered at once, as they do in the CLI).
            app.defer_bodies();
            // And a local account's marks are written on a thread of their own (with the copy
            // of a message saved on its own), the folders' kept search indexes taken back on
            // another, and the mail the cache gets read for the fraud watch on a third.
            app.defer_local_marks();
            app.defer_draft_building();
            app.defer_index_reading();
            app.defer_fraud_reading();
            let gpu = cc.wgpu_render_state.as_ref().map(|rs| rs.device.clone());
            if let Some(server) = &instance {
                server.connect(&cc.egui_ctx);
            }
            Ok(Box::new(App {
                app,
                settings: state_path.map(desktop::state_writer::StateWriter::new),
                lost: gpu.as_ref().map(graphics::LostWatch::new),
                gpu,
                frames: 0,
                instance,
                agents: desktop::agents::Channel::new(desktop_data.clone()),
                #[cfg(target_os = "macos")]
                finder: {
                    apple_events::repaint_on_arrival(&finder, &cc.egui_ctx);
                    // ⌘Q asks before what's being written is lost; without the menu it still
                    // runs, quitting as winit's does.
                    if let Err(e) = apple_events::install_menu(&cc.egui_ctx) {
                        log::warn!("the app menu wasn't put in place, so Quit won't ask first: {e}");
                    }
                    finder
                },
                native_wayland,
                updater,
                looked: std::time::Instant::now(),
                screenshot: screenshot::Shot::wanted(),
                pacing,
            }))
        }),
    );
    // The window is gone. The accounts' threads finish what they were writing (the numbers of the messages of a
    // folder just listed, without which a change made to them offline can't be told to the server), while what
    // they sign in with is still theirs to read.
    if ending.get().is_some_and(|e| !e.wait(ENDING_WAITS)) {
        log::info!("an account was still at work on its server as Quatrelle ended");
    }
    quatrelle_shield::wipe_keys_at_exit();
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::media::video;
    use quatrelle_ui_egui::VideoFrame;

    /// eframe is used without its default features, and copy and paste are one of them since
    /// 0.37: the app had no clipboard (nothing pasted anywhere) until it was named.
    #[test]
    fn the_window_has_a_clipboard() {
        let manifest = include_str!("../Cargo.toml");
        let eframe = manifest.lines().find(|l| l.trim_start().starts_with("eframe")).unwrap_or("");
        assert!(eframe.contains("\"clipboard\""), "eframe without its clipboard feature: {eframe}");
    }

    /// A shortcut that names an MSI `<Icon>` shows a blank icon once an update deletes the
    /// installer's cached copy, and a taskbar pin (a copy of the shortcut) is never repaired:
    /// shortcuts take the icon embedded in quatrelle.exe, and package.ps1 refuses an exe without
    /// one. Only Apps and features (`ARPPRODUCTICON`) uses the MSI `<Icon>`.
    #[test]
    fn windows_shortcuts_use_the_icon_embedded_in_the_exe() {
        let wxs = include_str!("../../../packaging/windows/quatrelle.wxs");
        let shortcuts: Vec<&str> = wxs.split("<Shortcut ").skip(1).filter_map(|s| s.split('>').next()).collect();
        assert!(!shortcuts.is_empty(), "quatrelle.wxs has no shortcut");
        for shortcut in shortcuts {
            assert!(!shortcut.contains("Icon="), "a shortcut names an MSI <Icon>: {shortcut}");
            assert!(shortcut.contains("Advertise=\"no\""), "an advertised shortcut shows the MSI's icon: {shortcut}");
        }
        assert!(wxs.contains("<Property Id=\"ARPPRODUCTICON\""), "Apps and features keeps its icon");
        let script = include_str!("../../../packaging/windows/package.ps1");
        assert!(script.contains("ExtractIconEx") && script.contains("has no embedded icon"), "package.ps1 doesn't refuse an exe without an icon");
    }

    /// The MSI writes the machine's registry and Program Files: it refuses a per-user install
    /// before writing anything, and leaves the installed product's repair and removal alone.
    #[test]
    fn the_windows_installer_refuses_a_per_user_install() {
        let wxs = include_str!("../../../packaging/windows/quatrelle.wxs");
        assert!(wxs.contains("Scope=\"perMachine\""));
        assert!(wxs.contains("<Launch Condition=\"Installed OR ALLUSERS = 1\""), "a per-user install isn't refused");
    }

    /// `.msg` files aren't in the Linux desktops' own list of file types: every package that takes
    /// them (its desktop entry) says what they are too, or no program is offered to open one.
    #[test]
    fn linux_packages_say_what_a_msg_file_is() {
        const MSG: &str = "application/vnd.ms-outlook";
        let entry = include_str!("../../../packaging/linux/ai.storyteller.quatrelle.desktop");
        assert!(entry.lines().any(|l| l.starts_with("MimeType=") && l.split([';', '=']).any(|t| t == MSG)));
        let types = include_str!("../../../packaging/linux/ai.storyteller.quatrelle.mime.xml");
        assert!(types.contains(&format!("<mime-type type=\"{MSG}\">")) && types.contains("<glob pattern=\"*.msg\"/>"));
        for (name, script) in [
            ("package.sh", include_str!("../../../packaging/linux/package.sh")),
            ("the Flatpak", include_str!("../../../packaging/linux/flatpak/ai.storyteller.quatrelle.yml")),
            ("the Flatpak bundle", include_str!("../../../packaging/linux/flatpak/ai.storyteller.quatrelle.bundle.yml")),
            ("FreeBSD's", include_str!("../../../packaging/freebsd/package.sh")),
        ] {
            assert!(script.contains("share/mime/packages/"), "{name} doesn't install it");
        }
    }

    /// A window that can't open says why, in plain sentences (no gaps left from the source).
    #[test]
    fn a_window_that_cant_open_says_why() {
        let m = cant_open("no graphics adapter");
        assert!(m.starts_with("Quatrelle's window couldn't open:\nno graphics adapter\n"), "{m}");
        assert!(m.contains("quatrelle.log") && !m.contains("  "), "{m}");
    }

    #[test]
    fn video_thumbnails_are_made_off_the_ui_thread() {
        let Some(ffmpeg) = video::find_tool("ffmpeg", &[]) else { return };
        let dir = std::env::temp_dir().join(format!("quatrelle-desktop-video-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let clip = dir.join("clip.mp4");
        let made = std::process::Command::new(&ffmpeg)
            .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=2:size=320x240:rate=10", "-pix_fmt", "yuv420p"])
            .arg(&clip)
            .status();
        if !made.is_ok_and(|s| s.success()) {
            return;
        }
        // The system's thumbnailer, as when ffmpeg isn't installed.
        let mut d = Desktop { frame_source: Some(video::system()), ..Default::default() };
        let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            match d.video_frame(&clip) {
                VideoFrame::Pending if std::time::Instant::now() < end => std::thread::sleep(std::time::Duration::from_millis(50)),
                f => {
                    assert!(matches!(f, VideoFrame::Ready(_)) || video::system().is_none(), "{f:?}");
                    break;
                }
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
