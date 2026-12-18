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

use super::{Answer, FileKind, FileRequest};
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

/// Ask the portal for `req` on a thread of its own (zbus 6 has no blocking calls: the thread
/// runs the asking in `zbus::block_on`); `fallback`, rfd's dialog, if the portal fails. The
/// answer is looked for each frame while the dialog is open; a thread gone without one
/// answered nothing.
pub(super) fn start(bus: &'static zbus::Connection, parent: String, req: FileRequest, fallback: Answer) -> Answer {
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new().name("file-dialog".into()).spawn(move || {
        let paths = match zbus::block_on(ask(bus, &parent, &req)) {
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
    Box::pin(std::future::poll_fn(move |_| match rx.try_recv() {
        Ok(paths) => Poll::Ready(paths),
        Err(mpsc::TryRecvError::Empty) => Poll::Pending,
        Err(mpsc::TryRecvError::Disconnected) => Poll::Ready(Vec::new()),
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
    Ok(paths)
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
