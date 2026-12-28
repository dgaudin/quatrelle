// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The XDG file chooser portal (`org.freedesktop.portal.FileChooser`) on Linux and the BSDs,
//! asked over the session bus connection every portal shares (`appearance/portal.rs`).
//!
//! What the portal answers is read as anything from outside is: only `file://` addresses on
//! this machine, decoded strictly, absolute, without a NUL, at most [`MOST_PATHS`] of them;
//! anything else is left out. What is sent never has a NUL in a string: the bus would drop
//! the connection every portal shares.

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::task::Poll;

use zbus::{OwnedVariant, Variant};

use super::{Answer, FileKind, FileRequest, Parent};
use crate::desktop::appearance::portal::{DESKTOP, PATH, request};

const FILE_CHOOSER: &str = "org.freedesktop.portal.FileChooser";

/// At most this many paths are taken from one answer.
const MOST_PATHS: usize = 4096;
/// The longest path taken, in bytes (Linux's `PATH_MAX`): a longer one can't be opened.
const LONGEST_PATH: usize = 4096;

/// Each dialog's request named apart.
static NEXT: AtomicU32 = AtomicU32::new(0);

/// A method's options (`a{sv}`).
pub(super) type Options<'a> = HashMap<&'static str, Variant<'a>>;
/// `OpenFile`'s and `SaveFile`'s arguments: the parent window, the title, the options.
pub(super) type Body<'a> = (&'a str, &'a str, Options<'a>);

/// Ask the portal for `req`, the dialog belonging to `parent`, on a thread of its own (zbus 6
/// has no blocking calls: the thread runs the asking in `zbus::block_on`); `fallback`, rfd's
/// dialog, without a session bus or if the portal fails. The bus is asked for there: a portal
/// that didn't answer as Quatrelle started is read over again first, never on the window's thread.
pub(super) fn start(parent: Parent, req: FileRequest, fallback: Answer) -> Answer {
    on_its_thread(parent, fallback, move |name| {
        let bus = crate::desktop::appearance::portal::bus().ok_or("no session bus")?;
        zbus::block_on(ask(&bus, name, &req))
    })
}

/// `asking` (the portal, given the parent's name) on a thread of its own; `fallback` if it
/// fails. The answer is looked for each frame while the dialog is open; a thread gone without
/// one answered nothing. What keeps the parent named (its Wayland export) stays on the window's
/// side, where its connection lives, and goes once the answer is in: never while the dialog is
/// open, which would detach it from Quatrelle's window.
fn on_its_thread(parent: Parent, fallback: Answer, asking: impl FnOnce(&str) -> Result<Vec<PathBuf>, String> + Send + 'static) -> Answer {
    let Parent { name, mut kept } = parent;
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new().name("file-dialog".into()).spawn(move || {
        let paths = match asking(&name) {
            Ok(paths) => paths,
            Err(e) => {
                log::warn!("file chooser portal: {e}; rfd's dialog instead");
                zbus::block_on(fallback)
            }
        };
        let _ = tx.send(paths);
    });
    if let Err(e) = spawned {
        log::warn!("file dialog: no thread to ask the portal on: {e}");
        return Box::pin(async { Vec::new() });
    }
    Box::pin(std::future::poll_fn(move |_| {
        let paths = match rx.try_recv() {
            Ok(paths) => paths,
            Err(mpsc::TryRecvError::Empty) => return Poll::Pending,
            Err(mpsc::TryRecvError::Disconnected) => Vec::new(),
        };
        // The dialog is closed: the window's export, if any, is revoked.
        drop(kept.take());
        Poll::Ready(paths)
    }))
}

/// Ask the portal for `req`, the dialog belonging to the window named `parent`: the paths
/// picked (none on Cancel); an error when the portal couldn't be asked or answered amiss.
/// The call has the shared connection's limit (2 s): the portal answers it at once, and the
/// user's answer, a `Response` signal, is waited for as long as the dialog is open.
pub(super) async fn ask(bus: &zbus::Connection, parent: &str, req: &FileRequest) -> Result<Vec<PathBuf>, String> {
    let token = format!("quatrelle_file_{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let method = method_of(req.kind);
    let title = without_nul(&req.title);
    let body: Body<'_> = (parent, &title, options(req, &token));
    let (code, results) = request(bus, method, &token, bus.call_method(Some(DESKTOP), PATH, Some(FILE_CHOOSER), method, &body)).await?;
    if code > 1 {
        log::warn!("file chooser portal: {method} answered {code}");
    }
    let mut paths = paths_of(code, &results);
    // One path for a dialog that picks one, whatever the portal sent.
    if req.kind != FileKind::OpenMany {
        paths.truncate(1);
    }
    if req.kind == FileKind::Save {
        paths = paths.into_iter().map(|p| typed(p, req, type_chosen(&results))).collect();
    }
    Ok(paths)
}

/// The type of file chosen in the dialog, by the name it was offered under (`current_filter`,
/// one of the filters sent).
fn type_chosen(results: &HashMap<String, OwnedVariant>) -> Option<&str> {
    let Some(Variant::Structure(filter)) = results.get("current_filter").map(|v| &**v) else { return None };
    match filter.fields().first() {
        Some(Variant::Str(name)) => Some(name.as_str()),
        _ => None,
    }
}

/// `path` as the type `chosen` names it, where `req` offers several to save as: GTK's dialog
/// leaves the name as it is when the type changes, and the file would be of the type suggested.
/// Another of the types offered that the user wrote themselves stays. The dialog asked about the
/// name it had, not this one: where a file has it, it gets a number.
fn typed(path: PathBuf, req: &FileRequest, chosen: Option<&str>) -> PathBuf {
    let offered: Vec<&str> = req.filters.iter().flat_map(|(_, e)| e).map(String::as_str).filter(|e| *e != "*").collect();
    let extensions = chosen.and_then(|c| req.filters.iter().find(|(name, _)| name == c)).map(|(_, e)| e.as_slice());
    let Some(wanted) = extensions.and_then(|e| e.first()).filter(|e| offered.len() > 1 && *e != "*") else { return path };
    let of = |p: &Path| p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let (has, suggested) = (of(&path), req.file_name.as_deref().map(|n| of(Path::new(n))).unwrap_or_default());
    if has == *wanted || (has != suggested && offered.contains(&has.as_str())) {
        return path;
    }
    // `Plans 12.5`: no type at its end, a name.
    let stem = if offered.contains(&has.as_str()) { path.file_stem() } else { path.file_name() };
    let stem = stem.unwrap_or_default().to_os_string();
    let named = |number: String| {
        let mut name = stem.clone();
        name.push(format!("{number}.{wanted}"));
        path.with_file_name(name)
    };
    std::iter::once(named(String::new())).chain((2..1000).map(|n| named(format!(" ({n})")))).find(|p| !p.exists()).unwrap_or(path.clone())
}

/// The method that shows the dialog for `kind`.
pub(super) fn method_of(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Save => "SaveFile",
        FileKind::Open | FileKind::OpenMany | FileKind::Folder => "OpenFile",
    }
}

/// The options of the method for `req`, its request named `token`: a dialog modal to its
/// window, one file or many or a folder, the name to save as, the filters (globs on the
/// extensions, `*` for any file) and the folder it opens at (NUL-ended bytes).
pub(super) fn options<'a>(req: &FileRequest, token: &'a str) -> Options<'a> {
    let mut o = Options::from([("handle_token", Variant::from(token)), ("modal", Variant::from(true))]);
    match req.kind {
        FileKind::Open => {
            o.insert("multiple", Variant::from(false));
        }
        FileKind::OpenMany => {
            o.insert("multiple", Variant::from(true));
        }
        FileKind::Folder => {
            o.insert("multiple", Variant::from(false));
            o.insert("directory", Variant::from(true));
        }
        FileKind::Save => {
            if let Some(name) = &req.file_name {
                o.insert("current_name", Variant::from(without_nul(name)));
            }
        }
    }
    if !req.filters.is_empty() {
        o.insert("filters", Variant::from(globs(&req.filters)));
    }
    if let Some(folder) = req.folder.as_deref().and_then(nul_ended) {
        o.insert("current_folder", Variant::from(folder));
    }
    o
}

/// The filters as the portal takes them (`a(sa(us))`): each a name, and its globs (kind 0).
fn globs(filters: &[(String, Vec<String>)]) -> Vec<(String, Vec<(u32, String)>)> {
    let glob = |e: &String| if e == "*" || e.is_empty() { "*".to_string() } else { format!("*.{}", without_nul(e)) };
    filters.iter().map(|(name, extensions)| (without_nul(name), extensions.iter().map(|e| (0, glob(e))).collect())).collect()
}

/// `path` as the portal takes a folder: its bytes, NUL-ended; `None` when it has a NUL of its
/// own.
fn nul_ended(path: &Path) -> Option<Vec<u8>> {
    let bytes = path.as_os_str().as_bytes();
    (!bytes.contains(&0)).then(|| [bytes, &[0]].concat())
}

/// A string as the bus takes it: without a NUL.
fn without_nul(text: &str) -> String {
    text.replace('\0', "")
}

/// The paths in a `Response`: its `uris`, when its code is 0 (1 is Cancel, 2 a failure); the
/// addresses that aren't paths on this machine are left out, and those past [`MOST_PATHS`].
pub(super) fn paths_of(code: u32, results: &HashMap<String, OwnedVariant>) -> Vec<PathBuf> {
    if code != 0 {
        return Vec::new();
    }
    let Some(Variant::Array(uris)) = results.get("uris").map(|v| &**v) else { return Vec::new() };
    let path = |v: &Variant<'_>| match v {
        Variant::Str(s) => path_of_uri(s.as_str()),
        _ => None,
    };
    uris.inner().iter().filter_map(path).take(MOST_PATHS).collect()
}

/// The path a `file://` address names: one on this machine (no host, or `localhost`), every
/// `%XX` a valid escape, absolute, without a NUL, no query or fragment (a path's own `?` and
/// `#` are escaped), at most [`LONGEST_PATH`] bytes. `None` for anything else.
pub(super) fn path_of_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.get(..7).filter(|s| s.eq_ignore_ascii_case("file://")).and_then(|_| uri.get(7..))?;
    let (host, path) = rest.split_at_checked(rest.find('/')?)?;
    if !(host.is_empty() || host.eq_ignore_ascii_case("localhost")) || path.contains(['?', '#']) {
        return None;
    }
    let bytes = percent_decoded(path)?;
    (!bytes.contains(&0) && bytes.len() <= LONGEST_PATH).then(|| PathBuf::from(OsString::from_vec(bytes)))
}

/// `text` with its `%XX` escapes decoded; `None` when one isn't two hexadecimal digits.
fn percent_decoded(text: &str) -> Option<Vec<u8>> {
    let hex = |c: Option<u8>| c.and_then(|c| char::from(c).to_digit(16));
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let (high, low) = (hex(bytes.next())?, hex(bytes.next())?);
            out.push(u8::try_from(high * 16 + low).ok()?);
        } else {
            out.push(b);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(v: Variant<'_>) -> OwnedVariant {
        v.try_to_owned().unwrap()
    }

    fn uris(list: Vec<String>) -> HashMap<String, OwnedVariant> {
        HashMap::from([("uris".to_string(), owned(Variant::from(list)))])
    }

    /// What the portal answers is filtered: only `file://` addresses on this machine, decoded
    /// strictly; nothing on Cancel or a failure, nor from `uris` of another type; at most 4096.
    #[test]
    fn portal_answers_are_filtered() {
        assert_eq!(path_of_uri("file:///home/a/b%20c.pdf"), Some(PathBuf::from("/home/a/b c.pdf")));
        assert_eq!(path_of_uri("file://localhost/home/a/%C3%A9t%C3%A9.txt"), Some(PathBuf::from("/home/a/été.txt")));
        assert_eq!(path_of_uri("FILE:///home/a"), Some(PathBuf::from("/home/a")));
        for wrong in [
            "http://x/y",
            "file://autre/x",
            "file:relatif",
            "file:///a%G1",
            "file:///a%00b",
            "file:///a%4",
            "file:///a%",
            "file://",
            "file://localhost",
            "file:///a?b",
            "file:///a#b",
            "",
        ] {
            assert_eq!(path_of_uri(wrong), None, "{wrong}");
        }
        let one = uris(vec!["file:///home/a/x.pdf".into()]);
        assert_eq!(paths_of(0, &one), vec![PathBuf::from("/home/a/x.pdf")]);
        assert!(paths_of(1, &one).is_empty(), "Cancel");
        assert!(paths_of(2, &one).is_empty(), "a failure");
        let mixed = uris(vec!["http://x/y".into(), "file:///b".into(), "file:///c%00".into()]);
        assert_eq!(paths_of(0, &mixed), vec![PathBuf::from("/b")], "what isn't a path is left out");
        let text = HashMap::from([("uris".to_string(), owned(Variant::from("file:///home/a/x.pdf")))]);
        assert!(paths_of(0, &text).is_empty(), "a string, not a list");
        let numbers = HashMap::from([("uris".to_string(), owned(Variant::from(vec![1_u32, 2])))]);
        assert!(paths_of(0, &numbers).is_empty(), "a list of numbers");
        assert!(paths_of(0, &HashMap::new()).is_empty(), "no uris");
        let many = uris((0..5000).map(|i| format!("file:///tmp/{i}")).collect());
        let paths = paths_of(0, &many);
        assert_eq!(paths.len(), 4096);
        assert_eq!(paths.last(), Some(&PathBuf::from("/tmp/4095")));
    }

    /// Saving a message, the type chosen decides: the name suggested stays an `.eml` when the type
    /// changes, and a name without one gets it; a type the user wrote stays. A file that has the
    /// name it comes to is never written over: the dialog didn't ask about it.
    #[test]
    fn the_type_chosen_names_the_file() {
        let req = FileRequest::new("Save as", FileKind::Save).named("Plans.eml");
        let req = req.filter("Email message", &["eml"]).filter("Outlook message", &["msg"]).filter("All files", &["*"]);
        let dir = std::env::temp_dir().join(format!("quatrelle-typed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let named = |name: &str, chosen: Option<&str>| typed(dir.join(name), &req, chosen).file_name().unwrap().to_string_lossy().into_owned();
        let (email, outlook, all) = (Some("Email message"), Some("Outlook message"), Some("All files"));
        assert_eq!(named("Plans.eml", outlook), "Plans.msg");
        assert_eq!(named("Plans", outlook), "Plans.msg");
        assert_eq!(named("Plans", email), "Plans.eml");
        assert_eq!(named("Plans 12.5", outlook), "Plans 12.5.msg");
        assert_eq!((named("Plans.msg", email), named("Plans.MSG", outlook)), ("Plans.msg".into(), "Plans.MSG".into()), "written by the user");
        assert_eq!(
            (named("Plans.eml", all), named("Plans.eml", None), named("Plans", None)),
            ("Plans.eml".into(), "Plans.eml".into(), "Plans".into())
        );
        std::fs::write(dir.join("Plans.msg"), b"another").unwrap();
        assert_eq!(named("Plans.eml", outlook), "Plans (2).msg");
        assert_eq!(named("Plans.msg", outlook), "Plans.msg", "asked about by the dialog");
        // One type only (any other save): the name is the user's.
        let pdf = FileRequest::new("Save as", FileKind::Save).named("a.pdf").filter("PDF document", &["pdf"]).filter("All files", &["*"]);
        assert_eq!(typed("/x/a".into(), &pdf, Some("PDF document")), PathBuf::from("/x/a"));
        std::fs::remove_dir_all(&dir).unwrap();

        let filter = |v: Variant<'_>| HashMap::from([("current_filter".to_string(), owned(v))]);
        let chosen = filter(Variant::from(("Outlook message", vec![(0_u32, "*.msg")])));
        assert_eq!(type_chosen(&chosen), outlook);
        assert_eq!((type_chosen(&filter(Variant::from("Outlook message"))), type_chosen(&HashMap::new())), (None, None));
    }

    /// Under native Wayland, the portal (a fake one here) is sent `wayland:` and the export's
    /// handle, and the export is kept, on the window's side, until the answer is in; then it goes.
    #[test]
    fn exported_handle_is_kept_while_asking() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;
        use std::task::{Context, Waker};
        use std::time::{Duration, Instant};
        /// Stands for the window's export: says when it's dropped.
        struct Export(Arc<AtomicBool>);
        impl Drop for Export {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let revoked = Arc::new(AtomicBool::new(false));
        let parent = Parent { name: "wayland:4c0ffee0-1f2e".into(), kept: Some(Box::new(Export(revoked.clone()))) };
        let (sent_tx, sent) = mpsc::channel();
        let (user, user_rx) = mpsc::channel::<Vec<PathBuf>>();
        // The fake portal: tells which parent it was given, then waits for the user's answer.
        let portal = move |name: &str| {
            sent_tx.send(name.to_string()).map_err(|e| e.to_string())?;
            user_rx.recv().map_err(|e| e.to_string())
        };
        let mut answer = on_its_thread(parent, Box::pin(async { Vec::new() }), portal);
        let mut cx = Context::from_waker(Waker::noop());
        let name = sent.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(name.starts_with("wayland:"), "{name}");
        assert_eq!(name, "wayland:4c0ffee0-1f2e");
        // The dialog is open: the export is kept.
        for _ in 0..3 {
            assert!(answer.as_mut().poll(&mut cx).is_pending());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!revoked.load(Ordering::SeqCst), "revoked while the dialog is open");
        user.send(vec![PathBuf::from("/home/a/x.pdf")]).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        let paths = loop {
            if let Poll::Ready(paths) = answer.as_mut().poll(&mut cx) {
                break paths;
            }
            assert!(Instant::now() < until, "no answer");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(paths, vec![PathBuf::from("/home/a/x.pdf")]);
        assert!(revoked.load(Ordering::SeqCst), "kept after the answer");
        // Under X11 nothing is kept, and the name goes as it is.
        let (sent_tx, sent) = mpsc::channel();
        let x11 = Parent { name: "x11:4a00003".into(), kept: None };
        let mut answer = on_its_thread(x11, Box::pin(async { Vec::new() }), move |name: &str| {
            sent_tx.send(name.to_string()).map_err(|e| e.to_string())?;
            Ok(Vec::new())
        });
        assert_eq!(sent.recv_timeout(Duration::from_secs(5)).unwrap(), "x11:4a00003");
        let until = Instant::now() + Duration::from_secs(5);
        while answer.as_mut().poll(&mut cx).is_pending() {
            assert!(Instant::now() < until, "no answer");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Each kind of dialog has its options: a folder is a directory, many files are multiple,
    /// a save its name; the filters are globs (`*` for any file) and the folder NUL-ended bytes.
    #[test]
    fn options_for_each_kind() {
        use zbus::Type;
        let req = |kind| FileRequest::new("Title", kind);
        let folder = options(&req(FileKind::Folder), "quatrelle_file_3");
        assert_eq!(folder.get("directory"), Some(&Variant::from(true)));
        assert_eq!(folder.get("handle_token"), Some(&Variant::from("quatrelle_file_3")));
        assert_eq!(folder.get("modal"), Some(&Variant::from(true)));
        assert_eq!(options(&req(FileKind::OpenMany), "t").get("multiple"), Some(&Variant::from(true)));
        let open = options(&req(FileKind::Open), "t");
        assert_eq!(open.get("multiple"), Some(&Variant::from(false)));
        assert_eq!(open.get("directory"), None);
        assert_eq!(open.get("filters"), None, "none asked");
        assert_eq!(open.get("current_folder"), None);
        let save = FileRequest::new("Save as", FileKind::Save).named("Report.pdf").filter("PDF document", &["pdf"]).filter("All files", &["*"]);
        let o = options(&save, "t");
        assert_eq!(o.get("current_name"), Some(&Variant::from("Report.pdf")));
        let globs = vec![("PDF document".to_string(), vec![(0_u32, "*.pdf".to_string())]), ("All files".to_string(), vec![(0_u32, "*".to_string())])];
        assert_eq!(o.get("filters"), Some(&Variant::from(globs)));
        assert_eq!(o.get("filters").map(|f| f.value_signature().to_string()).as_deref(), Some("a(sa(us))"));
        let pictures = req(FileKind::OpenMany).filter("Pictures", &["png", "jpg"]);
        let globs = vec![("Pictures".to_string(), vec![(0_u32, "*.png".to_string()), (0_u32, "*.jpg".to_string())])];
        assert_eq!(options(&pictures, "t").get("filters"), Some(&Variant::from(globs)));
        let at = req(FileKind::Open).at(Some(PathBuf::from("/home/a")));
        assert_eq!(options(&at, "t").get("current_folder"), Some(&Variant::from(b"/home/a\0".to_vec())));
        // A NUL is never sent: the bus would drop the connection every portal shares.
        let nul = FileRequest::new("Save as", FileKind::Save).named("a\0b.pdf").at(Some(PathBuf::from("/home/a\0b")));
        let o = options(&nul, "t");
        assert_eq!(o.get("current_name"), Some(&Variant::from("ab.pdf")));
        assert_eq!(o.get("current_folder"), None);
        assert_eq!(
            (method_of(FileKind::Save), method_of(FileKind::Open), method_of(FileKind::OpenMany), method_of(FileKind::Folder)),
            ("SaveFile", "OpenFile", "OpenFile", "OpenFile")
        );
        // The arguments' D-Bus signature, as the portal's methods take them.
        assert_eq!(<Body<'_> as Type>::SIGNATURE.to_string(), "(ssa{sv})");
    }
}
