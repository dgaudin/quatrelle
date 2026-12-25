// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What the window asks of the desktop (`Services`): the clock and the system's style and fonts,
//! files and web addresses opened with the system's apps, the clipboard, files dragged out of
//! the window, notifications, video frames, printing, and threads for slow work.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use quatrelle_engine::store::location;
use quatrelle_ui_egui::{BrowserProfile, FileAsk, ReminderAction, Services, VideoFrame};

use crate::media::{sound::Sound, video};
#[cfg(all(unix, not(target_os = "macos")))]
use crate::xdnd;
use crate::{display, self_update};

pub(crate) mod agents;
pub(crate) mod appearance;
pub(crate) mod browsers;
mod clipboard {
    pub(crate) mod files;
    pub(crate) mod offered;
}
pub(crate) mod file_dialogs;
pub(crate) mod keychain;
mod lanes;
pub(crate) mod memory;
pub(crate) use tray::notified;
pub(crate) mod opening;
mod printing;
pub(crate) use browsers::profiles;
pub(crate) use printing::paper::Asked as PaperAsked;
mod shares;
pub(crate) mod start;
pub(crate) mod state_writer;
pub(crate) mod tray;
pub(crate) mod window_frame;
pub(crate) mod windows_programs;
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) mod wm_class;

#[derive(Default)]
pub(crate) struct Desktop {
    /// Where video frames come from (looked up once).
    pub(crate) frame_source: Option<Option<video::Source>>,
    /// Video frames being made or made, by file.
    pub(crate) frames: std::collections::HashMap<PathBuf, Arc<std::sync::Mutex<Option<VideoFrame>>>>,
    /// The data files' folder in use, and the app folder whose data files can be moved (`None`
    /// when the place was chosen at start: `--data`, `--sample`, `QUATRELLE_DATA`).
    pub(crate) data: Option<PathBuf>,
    pub(crate) base: Option<PathBuf>,
    /// How a move carried out at this start went (told once).
    pub(crate) moved: Option<Result<PathBuf, String>>,
    /// The desktop's light or dark style and accent colour, kept up to date.
    pub(crate) style: appearance::Watch,
    /// Ctrl+V, which egui says nothing of when files alone were copied (`clipboard/files.rs`).
    #[cfg(windows)]
    pub(crate) paste_keys: clipboard::files::Watch,
    /// Portable mode (`portable.rs`): Quatrelle's name isn't written to Windows' registry.
    #[cfg(windows)]
    pub(crate) portable: bool,
    /// Test builds' updater (`self_update.rs`), when this one has it.
    pub(crate) updater: Option<self_update::Updater>,
    /// What was pressed on reminder notifications (the reminder's key, and what), left by the
    /// threads that wait on them for the window to take; and the window's waker, so it draws
    /// (and answers) as soon as one comes.
    pub(crate) reminder_answers: Arc<std::sync::Mutex<Vec<(String, ReminderAction)>>>,
    /// A notification clicked, for the window's next frame (issue #273).
    pub(crate) clicks: notified::Clicks,
    /// The Talk calls ringing on the desktop (`tray/ringing.rs`).
    pub(crate) rings: tray::ringing::Rings,
    /// Whether the desktop hides the notifications (`tray/hiding.rs`).
    pub(crate) hiding: tray::hiding::Hiding,
    #[cfg(all(unix, not(target_os = "macos")))]
    pub(crate) waker: Option<Arc<dyn Fn() + Send + Sync>>,
    /// The reminder notifications up, by reminder: taken back when the reminder is answered
    /// elsewhere or its time passes, and as Quatrelle closes (nothing would answer them then).
    #[cfg(all(unix, not(target_os = "macos")))]
    pub(crate) reminder_notes: ReminderNotes,
    /// The new-mail notifications up: taken back once the mail they announced is read, so a
    /// dock's count of them (Ubuntu's) goes down with it.
    #[cfg(all(unix, not(target_os = "macos")))]
    pub(crate) mail_notes: Arc<std::sync::Mutex<Vec<notify_rust::NotificationHandle>>>,
    /// The folder of the last file picked or saved: the next file dialog opens there (attaching
    /// several files from one folder, saving attachments beside each other), as figcraft's do.
    pub(crate) last_dir: Option<PathBuf>,
    /// The file dialog open, if one is, and the window they belong to.
    pub(crate) files: file_dialogs::FileDialogs,
    /// The computer's microphone and speakers (`media/sound.rs`), where there is a way to them;
    /// closed with the window.
    pub(crate) sound: Option<Sound>,
    /// Quatrelle's icon in the notification area, the envelope on it while new mail is unread.
    pub(crate) tray: tray::Tray,
    /// The threads slow work runs on (decoding pictures).
    pub(crate) lanes: lanes::Lanes,
    /// The printers, and what's being printed (`desktop/printing.rs`).
    pub(crate) printing: printing::Printing,
    /// The system's paper, read as Quatrelle starts (`desktop/printing/paper.rs`).
    pub(crate) paper: PaperAsked,
    /// The window opened without the system's title bar, Quatrelle's top bar being it
    /// (`desktop/window_frame.rs`).
    pub(crate) own_title_bar: bool,
    /// What keeps it borderless, on Windows (`window_frame::service`).
    pub(crate) frame_guard: Option<window_frame::FrameGuard>,
}

impl Desktop {
    /// A file dialog titled `title`, open at the folder last used when it's still there.
    fn dialog(&self, title: &str, kind: file_dialogs::FileKind) -> file_dialogs::FileRequest {
        file_dialogs::FileRequest::new(title, kind).at(self.last_dir.clone().filter(|d| d.is_dir()))
    }

    /// Where to save a file, the name `suggested` filled in.
    fn save_dialog(&self, suggested: &str) -> file_dialogs::FileRequest {
        let mut d = self.dialog(tl!("Save as"), file_dialogs::FileKind::Save).named(suggested);
        // Save as type: the suggested name's kind first, so the system keeps its extension.
        if let Some((_, ext)) = suggested.rsplit_once('.').filter(|(_, e)| !e.is_empty() && e.len() <= 8) {
            let kind = match ext.to_ascii_lowercase().as_str() {
                "pst" => tl!("Outlook data file").to_string(),
                "quatrelle" => tl!("Quatrelle data file").to_string(),
                "eml" => tl!("Email message").to_string(),
                "pdf" => tl!("PDF document").to_string(),
                "ics" => tl!("Calendar").to_string(),
                "vcf" => tl!("Contact card").to_string(),
                "txt" => tl!("Text").to_string(),
                "json" => tl!("Quatrelle rules").to_string(),
                "asc" => tl!("OpenPGP key").to_string(),
                "html" | "htm" => tl!("Web page").to_string(),
                e => tf!("{ext} file", ext = e.to_ascii_uppercase()),
            };
            d = d.filter(kind, &[ext]).filter(tl!("All files"), &["*"]);
        }
        d
    }

    /// Notes where a dialog's answer was (a file's folder, or the folder picked); passes it on.
    fn used<T: AsRef<Path>>(&mut self, picked: Option<T>, is_folder: bool) -> Option<T> {
        if let Some(p) = &picked {
            let p = p.as_ref();
            self.last_dir = if is_folder { Some(p.to_path_buf()) } else { p.parent().map(Path::to_path_buf) }.or(self.last_dir.take());
        }
        picked
    }
}

/// The reminder notifications up, by reminder.
#[cfg(all(unix, not(target_os = "macos")))]
#[derive(Default)]
pub(crate) struct ReminderNotes(Arc<std::sync::Mutex<std::collections::HashMap<String, Arc<notify_rust::NotificationHandle>>>>);

#[cfg(all(unix, not(target_os = "macos")))]
impl Drop for ReminderNotes {
    /// The reminder notifications go with the window: left up, their buttons would answer
    /// nothing (and the next start tells of what's still due again). A second at most.
    fn drop(&mut self) {
        let up: Vec<_> = std::mem::take(&mut *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)).into_values().collect();
        if up.is_empty() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new().name("reminder-close".into()).spawn(move || {
            for note in up {
                zbus::block_on(note.close_async());
            }
            let _ = tx.send(());
        });
        if spawned.is_ok() {
            let _ = rx.recv_timeout(std::time::Duration::from_secs(1));
        }
    }
}

/// The time now (Unix seconds) and the system zone's offset then (seconds east of UTC): the
/// zone `TZ` names, else the system's (its zoneinfo, or Windows' own zone), UTC when none is
/// found.
fn now_and_offset() -> (i64, i32) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let offset = jiff::Timestamp::from_second(now).map_or(0, |at| jiff::tz::TimeZone::system().to_offset(at).seconds());
    (now, offset)
}

impl Services for Desktop {
    fn system_style(&self) -> quatrelle_ui_egui::theme::SystemStyle {
        self.style.get()
    }
    fn text_scale(&self) -> f32 {
        self.style.text_scale()
    }
    fn clock(&self) -> (i64, i32) {
        now_and_offset()
    }
    fn own_title_bar(&self) -> bool {
        self.own_title_bar
    }
    fn keep_frame(&mut self) {
        window_frame::keep(self.frame_guard.as_ref());
    }
    fn before_zoom(&mut self) {
        window_frame::before_zoom(self.frame_guard.as_ref());
    }
    fn pointer_on_screen(&mut self) -> Option<[i32; 2]> {
        window_frame::cursor_on_screen()
    }
    fn zone(&self) -> Option<String> {
        iana_time_zone::get_timezone().ok()
    }
    /// The system's dialog, open without holding the window (`desktop/file_dialogs.rs`); one at
    /// a time.
    fn ask_file(&mut self, ask: FileAsk) -> bool {
        use file_dialogs::FileKind::{Folder, Open, OpenMany};
        if self.files.is_open() {
            return false;
        }
        // The dialog is made here, on the window's thread: macOS begins its panel at once. Its
        // title and filters are in the interface's language (`tl!`, the window's thread's).
        let (req, remember) = match ask {
            FileAsk::Attach => (self.dialog(tl!("Attach files"), OpenMany), Some(false)),
            FileAsk::Pictures => {
                (self.dialog(tl!("Insert pictures"), OpenMany).filter(tl!("Pictures"), &["png", "jpg", "jpeg", "gif", "webp", "bmp"]), Some(false))
            }
            FileAsk::Save(suggested) => (self.save_dialog(&suggested), Some(false)),
            FileAsk::Folder => (self.dialog(tl!("Save attachments to"), Folder), Some(true)),
            FileAsk::Certificate => (
                self.dialog(tl!("Import certificate"), Open)
                    .filter(tl!("Certificate with its key"), &["p12", "pfx"])
                    .filter(tl!("All files"), &["*"]),
                Some(false),
            ),
            FileAsk::PgpKey => (
                self.dialog(tl!("Import OpenPGP key"), Open)
                    .filter(tl!("OpenPGP key"), &["asc", "gpg", "key", "pgp"])
                    .filter(tl!("All files"), &["*"]),
                Some(false),
            ),
            FileAsk::Rules => {
                (self.dialog(tl!("Import rules"), Open).filter(tl!("Quatrelle rules"), &["json"]).filter(tl!("All files"), &["*"]), Some(false))
            }
            FileAsk::Contacts => {
                let d = self.dialog(tl!("Import contacts"), Open).filter(tl!("Contacts (.csv, .vcf)"), &["csv", "vcf"]);
                (d.filter(tl!("All files"), &["*"]), Some(false))
            }
            FileAsk::DataFile => {
                // Where the data files are (a removed account's stays there), as Outlook opens its own.
                let d = file_dialogs::FileRequest::new(tl!("Open data file"), Open).at(self.data.clone().filter(|d| d.is_dir()));
                let d = d.filter(tl!("Data files"), &["pst", "quatrelle"]).filter(tl!("Outlook data files"), &["pst"]);
                (d.filter(tl!("Quatrelle data files"), &["quatrelle"]), None)
            }
            // Opened, not saved: Save as would ask to replace the file, though the export only
            // adds to it.
            FileAsk::AddToDataFile => {
                (self.dialog(tl!("Add to an Outlook data file"), Open).filter(tl!("Outlook data files"), &["pst"]), Some(false))
            }
        };
        let answer = self.files.answer(req);
        self.files.start(answer, remember);
        true
    }
    fn take_file_answer(&mut self) -> Option<Vec<PathBuf>> {
        let (answer, remember) = self.files.poll()?;
        if let Some(is_folder) = remember {
            self.used(answer.first(), is_folder);
        }
        Some(answer)
    }
    fn open_path(&mut self, path: &Path) -> Result<(), String> {
        shell_open(path.as_os_str())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    fn print_fonts(&mut self) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
        let (regular, bold) = appearance::print_font_files()?;
        let read = |p: PathBuf| quatrelle_ui_egui::first_readable([(p, 0)]).map(|(font, _)| font);
        Some((read(regular)?, bold.and_then(read)))
    }
    /// CUPS' printers, or Windows' (`desktop/printing.rs`).
    fn printers(&mut self, again: bool) -> quatrelle_ui_egui::Printers {
        self.printing.printers(again)
    }
    fn printer_abilities(&mut self, id: &str) -> Option<quatrelle_ui_egui::Abilities> {
        self.printing.abilities(id)
    }
    fn print_on(&mut self, job: quatrelle_ui_egui::PrintJob) -> bool {
        self.printing.send(job)
    }
    fn stop_printing(&mut self) {
        self.printing.stop();
    }
    /// The print portal's window on Linux and the BSDs.
    fn has_print_window(&mut self) -> bool {
        self.printing.has_window()
    }
    fn print(&mut self, title: &str, pdf: Vec<u8>) -> bool {
        self.printing.start(title, pdf)
    }
    /// The system's paper, else its region's (`desktop/printing/paper.rs`), once it's read.
    fn paper(&mut self) -> Option<quatrelle_engine::Paper> {
        self.paper.get()
    }
    fn take_printed(&mut self) -> Option<quatrelle_ui_egui::PrintOutcome> {
        self.printing.take()
    }
    fn update_state(&mut self) -> quatrelle_ui_egui::UpdateState {
        self.updater.as_ref().map(self_update::Updater::state).unwrap_or_default()
    }
    fn restart_to_update(&mut self) -> bool {
        self.updater.as_ref().is_some_and(self_update::Updater::restart_after_close)
    }
    fn keep_update_for_later(&mut self) {
        if let Some(u) = &self.updater {
            u.keep_for_later();
        }
    }
    fn updates_itself(&self) -> bool {
        self.updater.is_some()
    }
    fn update_now(&mut self) -> bool {
        self.updater.as_ref().inspect(|u| u.update_now()).is_some()
    }
    fn take_update_outcome(&mut self) -> Option<quatrelle_ui_egui::UpdateOutcome> {
        self.updater.as_ref().and_then(self_update::Updater::take_outcome)
    }
    fn update_failed(&mut self) -> Option<String> {
        self.updater.as_ref().and_then(self_update::Updater::take_failed)
    }
    fn data_folder(&self) -> Option<(PathBuf, bool)> {
        self.data.clone().map(|d| (d, self.base.is_some()))
    }
    fn take_data_moved(&mut self) -> Option<Result<PathBuf, String>> {
        self.moved.take()
    }
    fn pending_data_move(&self) -> Option<PathBuf> {
        self.base.as_deref().and_then(location::pending_move)
    }
    fn move_data_folder(&mut self, to: Option<&Path>) -> Result<Option<PathBuf>, String> {
        let base = self.base.as_deref().ok_or("the data folder was chosen when Quatrelle started")?;
        match to {
            Some(to) => location::schedule_move(base, to).map(Some),
            None => {
                location::cancel_move(base);
                Ok(None)
            }
        }
    }
    fn craft_app(&mut self, command: &str) -> Option<PathBuf> {
        let exe = if cfg!(windows) { format!("{command}.exe") } else { command.to_string() };
        // On the PATH (the CLI installers and Linux packages put it there)…
        if let Some(paths) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&paths) {
                let p = dir.join(&exe);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        // …or where each platform's installer puts apps.
        let title = match command {
            "pdfcraft" => "PdfCraft",
            "wordcraft" => "WordCraft",
            "gridcraft" => "GridCraft",
            "deckcraft" => "DeckCraft",
            "photocraft" => "PhotoCraft",
            "filmcraft" => "FilmCraft",
            "soundcraft" => "SoundCraft",
            _ => return None,
        };
        let mut places: Vec<PathBuf> = Vec::new();
        if cfg!(windows) {
            for var in ["ProgramFiles", "LOCALAPPDATA"] {
                if let Some(base) = std::env::var_os(var) {
                    let base = PathBuf::from(base);
                    places.push(base.join(title).join(&exe));
                    places.push(base.join("Programs").join(title).join(&exe));
                }
            }
        } else if cfg!(target_os = "macos") {
            places.push(PathBuf::from(format!("/Applications/{title}.app")));
            // Installed for one user (an account that can't write /Applications).
            if let Some(home) = std::env::var_os("HOME") {
                places.push(PathBuf::from(home).join("Applications").join(format!("{title}.app")));
            }
        } else {
            places.push(PathBuf::from(format!("/opt/{command}/bin/{command}")));
        }
        places.into_iter().find(|p| p.exists())
    }
    fn open_with(&mut self, app: &Path, file: &Path) -> Result<(), String> {
        let mut cmd = if cfg!(target_os = "macos") && app.extension().is_some_and(|e| e == "app") {
            let mut c = std::process::Command::new("open");
            c.arg("-a").arg(app).arg(file);
            c
        } else {
            let mut c = std::process::Command::new(app);
            c.arg(file);
            c
        };
        cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
    }
    fn cjk_font(&mut self, lang: &str) -> Option<(Vec<u8>, u32)> {
        // The language's own font first (Chinese, Japanese and Korean draw shared characters
        // differently), then any that has the characters at all.
        let (windows, macos, noto_index): (&[&str], &[&str], u32) = match lang {
            "ja" => (&["YuGothM.ttc", "msgothic.ttc"], &["ヒラギノ角ゴシック W3.ttc", "Hiragino Sans GB.ttc"], 0),
            "ko" => (&["malgun.ttf", "gulim.ttc"], &["AppleSDGothicNeo.ttc"], 1),
            "zh-hant" => (&["msjh.ttc", "mingliu.ttc"], &["PingFang.ttc"], 3),
            _ => (&["msyh.ttc", "simsun.ttc"], &["PingFang.ttc", "Hiragino Sans GB.ttc"], 2),
        };
        let mut candidates: Vec<(String, u32)> = Vec::new();
        if cfg!(target_os = "windows") {
            let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
            for f in windows.iter().chain(["msyh.ttc", "YuGothM.ttc", "malgun.ttf"].iter()) {
                candidates.push((format!("{dir}\\Fonts\\{f}"), 0));
            }
        } else if cfg!(target_os = "macos") {
            for f in macos.iter().chain(["PingFang.ttc", "AppleSDGothicNeo.ttc"].iter()) {
                candidates.push((format!("/System/Library/Fonts/{f}"), 0));
            }
        } else {
            // Noto Sans CJK collections hold Japanese, Korean, Simplified and Traditional faces.
            for p in [
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
            ] {
                candidates.push((p.to_string(), noto_index));
            }
            candidates.push(("/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf".into(), 0));
        }
        quatrelle_ui_egui::first_readable(candidates.into_iter().map(|(p, i)| (PathBuf::from(p), i)))
    }
    fn typeface(&mut self, family: &str) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
        let (regular, bold) = appearance::typeface_files(family)?;
        let regular = std::fs::read(regular).ok()?;
        Some((regular, bold.and_then(|b| std::fs::read(b).ok())))
    }
    fn rtl_font(&mut self) -> Option<Vec<u8>> {
        // Fonts with both Arabic and Hebrew first.
        let candidates: &[&str] = if cfg!(target_os = "windows") {
            &["C:\\Windows\\Fonts\\tahoma.ttf", "C:\\Windows\\Fonts\\arial.ttf"]
        } else if cfg!(target_os = "macos") {
            &["/System/Library/Fonts/Supplemental/Arial.ttf", "/Library/Fonts/Arial.ttf", "/System/Library/Fonts/Supplemental/Tahoma.ttf"]
        } else {
            &[
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/TTF/DejaVuSans.ttf",
                // Fedora's and Red Hat's.
                "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf",
                "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf",
            ]
        };
        quatrelle_ui_egui::first_readable(candidates.iter().map(|p| (PathBuf::from(*p), 0))).map(|(bytes, _)| bytes)
    }
    fn emoji_font(&mut self) -> Option<(Vec<u8>, u32)> {
        let (path, index) = appearance::emoji_font_file()?;
        let bytes = std::fs::read(&path).ok()?;
        log::info!("colour emoji from {}", path.display());
        Some((bytes, index))
    }
    fn can_drag_out(&self) -> bool {
        // Elsewhere, under X11 only: a Wayland window isn't an X window. A window on XWayland is
        // one, though `WAYLAND_DISPLAY` is set there too (testing it turned drag-out off on every
        // Wayland desktop): the window's own choice says.
        cfg!(any(target_os = "windows", target_os = "macos")) || display::choose_from_env() == display::Choice::X11
    }
    fn video_frame(&mut self, path: &Path) -> VideoFrame {
        if let Some(slot) = self.frames.get(path) {
            return slot.lock().map(|g| g.clone().unwrap_or(VideoFrame::Pending)).unwrap_or(VideoFrame::Unavailable);
        }
        let source = self.frame_source.get_or_insert_with(video::source).clone();
        let Some(source) = source else { return VideoFrame::Unavailable };
        let slot = Arc::new(std::sync::Mutex::new(None));
        self.frames.insert(path.to_path_buf(), slot.clone());
        let video = path.to_path_buf();
        let spawned = std::thread::Builder::new().name("video-thumbnail".into()).spawn(move || {
            let png = video::frame(&source, &video);
            if let Ok(mut g) = slot.lock() {
                *g = Some(png.map_or(VideoFrame::Unavailable, VideoFrame::Ready));
            }
        });
        if spawned.is_err() {
            return VideoFrame::Unavailable;
        }
        VideoFrame::Pending
    }
    fn audio(&mut self) -> Option<&mut dyn quatrelle_ui_egui::Audio> {
        self.sound.as_mut().map(|s| s as &mut dyn quatrelle_ui_egui::Audio)
    }
    fn background(&mut self, lane: quatrelle_ui_egui::Lane, work: quatrelle_ui_egui::Work) -> Result<(), quatrelle_ui_egui::Work> {
        self.lanes.submit(lane, work)
    }
    fn has_background(&self) -> bool {
        self.lanes.available()
    }
    fn clipboard_picture(&mut self) -> Option<Vec<u8>> {
        if !may_hold(clipboard::offered::Kind::Picture) {
            return None;
        }
        let img = read_clipboard(|c| c.get_image().ok())?;
        let (w, h) = (u32::try_from(img.width).ok()?, u32::try_from(img.height).ok()?);
        let rgba = image::RgbaImage::from_raw(w, h, img.bytes.into_owned())?;
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(rgba).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
        Some(png)
    }
    fn clipboard_files(&mut self) -> Vec<PathBuf> {
        clipboard::files::copied()
    }
    #[cfg(windows)]
    fn pasted_unseen(&mut self) -> bool {
        self.paste_keys.pressed()
    }
    fn open_url(&mut self, url: &str) -> Result<(), String> {
        // A network share (`file://server/share/…`, as the reader keeps one): Windows opens it by
        // its own name (`\\server\share\…`, Explorer for a folder); Linux, the BSDs and
        // macOS by `smb://`, which their file managers (GVfs, KIO, Finder) know. A file there
        // that would run code is never opened, on any system: it is shown in its folder.
        if let Some(rest) = url.strip_prefix("file://") {
            let Some((_, unc)) = quatrelle_engine::mime::share_parts(url) else { return Err("not a network share".into()) };
            let runs = quatrelle_engine::mime::share_runs_code(url);
            #[cfg(windows)]
            {
                let _ = rest;
                if runs {
                    return shares::show_in_explorer(&unc);
                }
                return shell_open(std::ffi::OsStr::new(&unc));
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                let _ = (unc, runs);
                return shares::show_share(format!("smb://{rest}"));
            }
            #[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
            {
                let _ = unc;
                let shown = if runs { shares::folder_of(rest) } else { rest };
                return shell_open(std::ffi::OsStr::new(&format!("smb://{shown}")));
            }
        }
        // Addresses go to Windows' URL handler: ShellExec_RunDLL (right for files) started and
        // quietly showed nothing, so sign-in pages never reached the browser.
        #[cfg(windows)]
        if for_the_url_handler(url) {
            return std::process::Command::new(crate::desktop::windows_programs::path("rundll32.exe"))
                .arg("url.dll,FileProtocolHandler")
                .arg(url)
                .spawn()
                .map(drop)
                .map_err(|e| e.to_string());
        }
        shell_open(std::ffi::OsStr::new(url))
    }
    fn browsers(&mut self) -> Vec<(String, String)> {
        browsers::found().into_iter().map(|b| (b.name.to_string(), b.program.display().to_string())).collect()
    }
    fn browser_profiles(&mut self, program: &str) -> Vec<BrowserProfile> {
        // Which browser the program is says where its data is; a program not found has none.
        let Some(browser) = browsers::found().into_iter().find(|b| b.program.display().to_string() == program) else { return Vec::new() };
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
        let env = |v: &str| std::env::var_os(v).filter(|p| !p.is_empty()).map(PathBuf::from);
        profiles::user_data_dir(browser.name, &browser.program, profiles::Platform::HERE, home.as_deref(), env)
            .map(|dir| profiles::read_profiles(&dir))
            .unwrap_or_default()
    }
    fn open_app_window(&mut self, program: &str, profile: Option<&str>, url: &str) -> Result<(), String> {
        browsers::launch(Path::new(program), profile, url)
    }
    fn notify_mail(&mut self, title: &str, body: &str, opens: Option<quatrelle_engine::model::MessageKey>, sound: bool) {
        // With the system's new mail sound unless that's turned off (issue #308).
        let chime = notified::Chime::new_mail(sound);
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            // A click here only raises the window (the desktop's own doing): no message to open.
            let _ = &opens;
            let (title, body) = (title.to_string(), shown_as_text(body));
            let notes = self.mail_notes.clone();
            off_thread(std::thread::Builder::new().name("notify".into()), "notification", move || {
                let mut n = notify_rust::Notification::new();
                n.summary(&title).body(&body).appname("Quatrelle");
                chime.put_on(&mut n);
                match n.show() {
                    Ok(handle) => {
                        let mut up = notes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        up.push(handle);
                        let excess = up.len().saturating_sub(50);
                        up.drain(..excess);
                    }
                    Err(e) => log::warn!("notification: {e}"),
                }
            });
        }
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        notified::show(self, title, body, opens, chime);
    }
    fn withdraw_mail(&mut self) {
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let up: Vec<_> = std::mem::take(&mut *self.mail_notes.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
            if !up.is_empty() {
                off_thread(std::thread::Builder::new().name("notify-close".into()), "notification", move || {
                    for note in up {
                        note.close();
                    }
                });
            }
        }
    }
    fn notify(&mut self, title: &str, body: &str) {
        self.notify_about(title, body, None);
    }
    fn notify_about(&mut self, title: &str, body: &str, opens: Option<quatrelle_engine::model::MessageKey>) {
        notified::show(self, title, body, opens, notified::Chime::Silent);
    }
    tray::ringing::call_services!();
    fn notification_clicked(&mut self) -> Option<Option<quatrelle_engine::model::MessageKey>> {
        self.clicks.take()
    }
    /// A reminder on the desktop. On Linux (and the BSDs) it's one that stays until answered,
    /// sounding the alarm, with Snooze and Dismiss buttons and a click that brings the window
    /// forward: a thread waits on what's pressed and leaves it for the window. Elsewhere, a
    /// plain notification sounding the system's reminder sound (Windows' toasts have no buttons
    /// without unsafe code; macOS's none).
    fn notify_reminder(&mut self, key: &str, title: &str, body: &str, snooze: &str, dismiss: &str, sound: bool) {
        let chime = if sound { notified::Chime::Reminder } else { notified::Chime::Silent };
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let (key, title, body, snooze, dismiss) =
                (key.to_string(), title.to_string(), shown_as_text(body), snooze.to_string(), dismiss.to_string());
            let answers = self.reminder_answers.clone();
            let waker = self.waker.clone();
            let notes = self.reminder_notes.0.clone();
            let spawned = std::thread::Builder::new().name("reminder-notification".into()).spawn(move || {
                let mut n = notify_rust::Notification::new();
                n.summary(&title)
                    .body(&body)
                    .appname("Quatrelle")
                    .urgency(notify_rust::Urgency::Critical)
                    .timeout(notify_rust::Timeout::Never)
                    // The notification itself (its label is the title: a desktop that shows
                    // one says what opens).
                    .action("default", &title)
                    .action("snooze", &snooze)
                    .action("dismiss", &dismiss);
                chime.put_on(&mut n);
                let handle = match n.show() {
                    Ok(h) => Arc::new(h),
                    Err(e) => {
                        log::warn!("reminder notification: {e}");
                        return;
                    }
                };
                // Kept, so it can be taken back; told again (after a snooze), the one before goes.
                let before = notes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key.clone(), handle.clone());
                if let Some(before) = before {
                    zbus::block_on(before.close_async());
                }
                zbus::block_on(handle.wait_for_action_async(|response| {
                    let what = match response {
                        notify_rust::NotificationResponse::Action(a) if a == "snooze" => ReminderAction::Snooze,
                        notify_rust::NotificationResponse::Action(a) if a == "dismiss" => ReminderAction::Dismiss,
                        notify_rust::NotificationResponse::Default => ReminderAction::Open,
                        // Closed, or timed out by the desktop: the window still shows it.
                        _ => return,
                    };
                    answers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((key.clone(), what));
                    if let Some(wake) = &waker {
                        wake();
                    }
                }));
                // Answered or closed: no longer up (unless told again meanwhile).
                let mut notes = notes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if notes.get(&key).is_some_and(|n| Arc::ptr_eq(n, &handle)) {
                    notes.remove(&key);
                }
            });
            if let Err(e) = spawned {
                log::warn!("reminder notification: {e}");
            }
        }
        // Sounding the system's reminder sound.
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        {
            let _ = (key, snooze, dismiss);
            notified::show(self, title, body, None, chime);
        }
    }
    fn unread_count(&mut self, n: u32) {
        self.tray.count(n);
    }
    fn show_tray(&mut self, icon: &quatrelle_ui_egui::TrayIcon) {
        self.tray.show(icon);
    }
    fn take_tray_action(&mut self) -> Option<quatrelle_ui_egui::TrayAction> {
        self.tray.take_action()
    }
    fn tray_shown(&self) -> bool {
        self.tray.shown()
    }
    fn take_reminder_actions(&mut self) -> Vec<(String, ReminderAction)> {
        std::mem::take(&mut *self.reminder_answers.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
    /// The notification closed, off the window's thread (a call on the session bus); its
    /// waiting thread then ends.
    #[cfg(all(unix, not(target_os = "macos")))]
    fn withdraw_reminder(&mut self, key: &str) {
        let Some(note) = self.reminder_notes.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(key) else { return };
        let spawned = std::thread::Builder::new().name("reminder-close".into()).spawn(move || zbus::block_on(note.close_async()));
        if let Err(e) = spawned {
            log::warn!("reminder notification: {e}");
        }
    }
}

/// Run `f` on a thread of its own made by `builder`: false, and `what` logged, when the system
/// won't start one (short of resources), where `std::thread::spawn` panicked on the window's
/// thread.
fn off_thread(builder: std::thread::Builder, what: &str, f: impl FnOnce() + Send + 'static) -> bool {
    match builder.spawn(f) {
        Ok(_) => true,
        Err(e) => {
            log::warn!("{what}: no thread to run it on ({e})");
            false
        }
    }
}

/// Whether Windows opens `url` as an address, with the program its scheme is of: a page, a mail to
/// write, and a link to the Webex application, one of those made here ([`app_link_ok`]) and no other.
///
/// [`app_link_ok`]: quatrelle_engine::model::pim::webex::app_link_ok
#[cfg(any(windows, test))]
fn for_the_url_handler(url: &str) -> bool {
    ["https://", "http://", "mailto:"].iter().any(|scheme| url.starts_with(scheme)) || quatrelle_engine::model::pim::webex::app_link_ok(url)
}

/// A notification's text as the desktop is to show it: as it was written. On Linux and the BSDs
/// the desktop may read the body as markup (the summary never), so a stranger's `<b>` or `<img>`
/// in a message, a subject or a place is escaped there (mail, reminders and Teams alike), an
/// apostrophe as `&apos;`: GNOME reads only the named entities and would show `&#39;` as it is.
/// The other systems show the text as it is.
fn shown_as_text(body: &str) -> String {
    if cfg!(all(unix, not(target_os = "macos"))) { quatrelle_engine::mime::html_escape(body).replace("&#39;", "&apos;") } else { body.to_string() }
}

/// Open a file or a web address with the system's choice of app, as Explorer would.
///
/// On Windows this goes through `rundll32 shell32.dll,ShellExec_RunDLL`, a process of its own:
/// opening from Quatrelle (directly, or through the hidden PowerShell the `open` crate starts)
/// silently did nothing for apps such as Acrobat, and a file no app opens gets Windows' "How do
/// you want to open this file?", as Outlook does.
fn shell_open(target: &std::ffi::OsStr) -> Result<(), String> {
    #[cfg(windows)]
    {
        // A folder opens in Explorer: ShellExec_RunDLL quietly does nothing with one (Options ›
        // Data files › Open folder never opened).
        if std::path::Path::new(target).is_dir() {
            return std::process::Command::new(crate::desktop::windows_programs::path("explorer.exe"))
                .arg(target)
                .spawn()
                .map(drop)
                .map_err(|e| e.to_string());
        }
        std::process::Command::new(crate::desktop::windows_programs::path("rundll32.exe"))
            .arg("shell32.dll,ShellExec_RunDLL")
            .arg(target)
            .spawn()
            .map(drop)
            .map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        open::that_detached(target).map_err(|e| e.to_string())
    }
}

/// The system's UI font, if installed (never bundled).
pub(crate) fn system_fonts() -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let candidates: &[(&str, &str)] = if cfg!(target_os = "windows") {
        &[("C:\\Windows\\Fonts\\segoeui.ttf", "C:\\Windows\\Fonts\\segoeuib.ttf")]
    } else if cfg!(target_os = "macos") {
        &[("/System/Library/Fonts/Supplemental/Arial.ttf", "/System/Library/Fonts/Supplemental/Arial Bold.ttf")]
    } else {
        // The desktop's own interface font, when it has a bold of its own.
        #[cfg(all(unix, not(target_os = "macos")))]
        if let Some((r, b)) = appearance::desktop_font_files() {
            // A damaged file is passed over (egui stopped Quatrelle on it, at every start).
            let reg = quatrelle_ui_egui::first_readable([(r, 0)]);
            let bold = quatrelle_ui_egui::first_readable([(b, 0)]);
            if let (Some((reg, _)), Some((bold, _))) = (reg, bold) {
                return (Some(reg), Some(bold));
            }
        }
        &[
            ("/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf", "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf"),
            ("/usr/share/fonts/noto/NotoSans-Regular.ttf", "/usr/share/fonts/noto/NotoSans-Bold.ttf"),
            ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"),
        ]
    };
    for (r, b) in candidates {
        // A damaged file is passed over for the next (egui stopped Quatrelle on it, at every start).
        if let Some((reg, _)) = quatrelle_ui_egui::first_readable([(PathBuf::from(r), 0)]) {
            let bold = quatrelle_ui_egui::first_readable([(PathBuf::from(b), 0)]).map(|(b, _)| b);
            return (Some(reg), bold);
        }
    }
    (None, None)
}

/// Hand a file to the system's drag and drop (Windows and macOS; elsewhere egui has no way to).
#[cfg(any(target_os = "windows", target_os = "macos"))]
pub(crate) fn drag_out(frame: &eframe::Frame, path: PathBuf) {
    const PNG: &[u8] = include_bytes!("../../../assets/app-icon/hicolor/64x64/apps/ai.storyteller.quatrelle.png");
    let options = drag::Options { skip_animatation_on_cancel_or_failure: false, mode: drag::DragMode::Copy };
    // The drag crate is native code; a failure there must not take the app down.
    let started = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        drag::start_drag(frame, drag::DragItem::Files(vec![path]), drag::Image::Raw(PNG.to_vec()), |_, _| {}, options)
    }));
    match started {
        Ok(Ok(())) => {}
        Ok(Err(e)) => log::warn!("drag out: {e}"),
        Err(_) => log::warn!("drag out failed"),
    }
}

/// Hand a file to X11's drag and drop (XDND), on a thread of its own while the button is held.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn drag_out(frame: &eframe::Frame, path: PathBuf) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let own = match frame.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Xlib(h)) => u32::try_from(h.window).ok(),
        Ok(RawWindowHandle::Xcb(h)) => Some(h.window.get()),
        _ => None,
    };
    let Some(own) = own else {
        log::info!("drag out: not an X11 window");
        return;
    };
    let spawned = std::thread::Builder::new().name("drag-out".into()).spawn(move || match xdnd::drag(None, own, &path) {
        Ok(true) => log::info!("drag out: done"),
        Ok(false) => log::info!("drag out: no window took the file"),
        Err(e) => log::warn!("drag out: {e}"),
    });
    if let Err(e) = spawned {
        log::warn!("drag out: {e}");
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", unix)))]
pub(crate) fn drag_out(_frame: &eframe::Frame, _path: PathBuf) {}

/// How long a clipboard read may wait on the app that copied (Linux and the BSDs).
#[cfg(all(unix, not(target_os = "macos")))]
const CLIPBOARD_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Whether the clipboard may hold `kind`: on Linux and the BSDs, what its owner offers, asked
/// first (`clipboard::offered`: a request for what isn't there could spoil the picture's read);
/// elsewhere it's read to see.
#[cfg(all(unix, not(target_os = "macos")))]
fn may_hold(kind: clipboard::offered::Kind) -> bool {
    clipboard::offered::may_hold(kind)
}

/// Whether the clipboard may hold `kind` (elsewhere: it's read to see).
#[cfg(not(all(unix, not(target_os = "macos"))))]
fn may_hold(_: clipboard::offered::Kind) -> bool {
    true
}

/// Read the clipboard. On Linux and the BSDs the read runs on a thread of its own and gives up
/// after [`CLIPBOARD_WAIT`]: a Wayland or X11 read waits on the app that copied, with no time
/// limit of its own, so an app that hangs would hang Quatrelle's window too (FigCraft found).
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn read_clipboard<T: Send + 'static>(read: fn(&mut arboard::Clipboard) -> Option<T>) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || {
            let _ = tx.send(arboard::Clipboard::new().ok().and_then(|mut c| read(&mut c)));
        })
        .ok()?;
    rx.recv_timeout(CLIPBOARD_WAIT).ok().flatten()
}

/// Read the clipboard (Windows' and macOS's reads don't wait on the app that copied).
#[cfg(not(all(unix, not(target_os = "macos"))))]
pub(crate) fn read_clipboard<T>(read: fn(&mut arboard::Clipboard) -> Option<T>) -> Option<T> {
    read(&mut arboard::Clipboard::new().ok()?)
}

/// HTML on the clipboard: what was copied with its look (`None`: none, or nothing in it).
pub(crate) fn clipboard_html() -> Option<String> {
    #[cfg(windows)]
    let html = windows_html();
    #[cfg(not(windows))]
    let html = may_hold(clipboard::offered::Kind::Html).then(|| read_clipboard(|c| c.get().html().ok())).flatten();
    html.filter(|h| !h.trim().is_empty())
}

/// Windows' "HTML Format" as the program that copied wrote it, read
/// ([`quatrelle_engine::mime::windows_clipboard_html`]) for what was copied: arboard reads its
/// fragment alone, and cells copied in Excel lost the table they're in (issue #268).
#[cfg(windows)]
fn windows_html() -> Option<String> {
    let format = clipboard_win::register_format("HTML Format")?;
    let raw: Vec<u8> = clipboard_win::get_clipboard(clipboard_win::formats::RawData(format.get())).ok()?;
    quatrelle_engine::mime::windows_clipboard_html(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread the system won't start (here a stack no system gives) is said, not a panic on
    /// the window's thread, as `std::thread::spawn` made it for each new-mail notification.
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn a_thread_that_cant_start_isnt_a_panic() {
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(off_thread(std::thread::Builder::new(), "test", move || tx.send(()).unwrap_or_default()));
        assert!(rx.recv_timeout(std::time::Duration::from_secs(10)).is_ok(), "ran");
        assert!(!off_thread(std::thread::Builder::new().stack_size(1 << 50), "test", || {}));
    }

    /// The next dialog opens where the last answer was: a file's folder, or the folder picked;
    /// a cancelled dialog leaves it, and a folder that's gone isn't offered.
    #[test]
    fn dialogs_open_where_the_last_one_was() {
        let root = std::env::temp_dir().join(format!("quatrelle-dialogs-{}", std::process::id()));
        let (docs, out) = (root.join("Docs"), root.join("Out"));
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let mut d = Desktop::default();
        assert_eq!(d.used(Some(docs.join("plan.pdf")), false), Some(docs.join("plan.pdf")));
        assert_eq!(d.last_dir.as_deref(), Some(docs.as_path()));
        d.used(None::<PathBuf>, false);
        assert_eq!(d.last_dir.as_deref(), Some(docs.as_path()), "cancelled: kept");
        d.used(Some(out.clone()), true);
        assert_eq!(d.last_dir.as_deref(), Some(out.as_path()));
        assert_eq!(d.dialog("Attach files", file_dialogs::FileKind::OpenMany).folder, Some(out));
        std::fs::remove_dir_all(&root).unwrap();
        assert!(d.last_dir.as_ref().is_some_and(|p| !p.is_dir()), "gone: the dialog opens where the system says");
        assert_eq!(d.dialog("Attach files", file_dialogs::FileKind::OpenMany).folder, None);
    }

    /// A file dialog is titled, and its kinds named, in the interface's language: Save as in
    /// French when the interface is in French, a kind of its own and one made of the extension
    /// included; in English again once the interface is.
    /// A link to the Webex application is opened as a page is; one that isn't Quatrelle's own, nor a
    /// file, never is.
    #[test]
    fn a_link_to_the_webex_application_is_opened_as_an_address() {
        use quatrelle_engine::model::pim::webex::{AppLink, app_link};
        for to in [AppLink::Im, AppLink::Call] {
            assert!(super::for_the_url_handler(&app_link(to, "ana@studio.example").unwrap()));
        }
        assert!(["https://studio.example/a", "http://studio.example", "mailto:ana@studio.example"].iter().all(|u| super::for_the_url_handler(u)));
        for not in ["webexteams://im?email=a@b.example&sip=c", "webexteams:", "webexteams://im?space=Uk9PTQ", "file:///etc/passwd", "C:\\x.exe", ""] {
            assert!(!super::for_the_url_handler(not), "{not}");
        }
    }

    #[test]
    fn a_file_dialogs_title_is_in_the_interfaces_language() {
        use quatrelle_ui_egui::i18n::{Lang, set_current};
        let d = Desktop::default();
        set_current(Lang::from_code("fr").unwrap());
        let (pdf, other) = (format!("{:?}", d.save_dialog("Rapport.pdf")), format!("{:?}", d.save_dialog("notes.xyz")));
        set_current(Lang::EN);
        let english = format!("{:?}", d.save_dialog("Report.pdf"));
        for said in ["\"Enregistrer sous\"", "\"Document PDF\"", "\"Tous les fichiers\""] {
            assert!(pdf.contains(said), "{said}: {pdf}");
        }
        assert!(other.contains("\"Fichier XYZ\""), "{other}");
        assert!(english.contains("\"Save as\"") && english.contains("\"PDF document\"") && english.contains("\"All files\""), "{english}");
    }

    /// A stranger's tags in a notification's text: on Linux and the BSDs, where the desktop may
    /// read the body as markup, they're shown as written, and an apostrophe is the entity GNOME
    /// reads (it shows `&#39;` as it is); elsewhere the text goes as it is.
    #[test]
    fn a_notifications_markup_is_escaped_for_the_desktop() {
        let text = "<b>x</b> & <img src=\"https://e.example/a.png\"> 'q'";
        let shown = shown_as_text(text);
        if cfg!(all(unix, not(target_os = "macos"))) {
            assert_eq!(shown, "&lt;b&gt;x&lt;/b&gt; &amp; &lt;img src=&quot;https://e.example/a.png&quot;&gt; &apos;q&apos;");
            assert_eq!(shown_as_text("l'été"), "l&apos;été");
            assert_eq!(shown_as_text("&#39; typed"), "&amp;#39; typed", "what was typed stays as it was");
        } else {
            assert_eq!(shown, text);
        }
        assert!(!shown_as_text("Redémarrez Quatrelle pour l'installer").contains("&#39;"));
    }
}
