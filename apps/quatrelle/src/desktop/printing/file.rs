// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The PDF on its way to a printer: a file of its own (read and written by the user alone, 0600
//! on Unix) in a folder made for it (0700) inside this Quatrelle's own folder of files handed to
//! other apps (`store::scratch_dir("print")`), under a name Quatrelle gives (the title made safe):
//! nothing a sender or a server chose decides where it goes. Both are removed once the printing
//! system has it, whatever became of it.

use std::path::{Path, PathBuf};

/// The PDF of one printing, on the disk as long as this lives.
pub(super) struct JobFile {
    dir: PathBuf,
    path: PathBuf,
}

impl JobFile {
    /// `pdf`, called `title`, written to a file of its own.
    pub(super) fn new(title: &str, pdf: &[u8]) -> Result<JobFile, String> {
        let failed = |e: std::io::Error| format!("the PDF couldn't be made ready to print: {e}");
        let dir = job_folder().map_err(failed)?;
        let job = JobFile { path: dir.join(format!("{}.pdf", safe_name(title))), dir };
        write_private(&job.path, pdf).map_err(failed)?;
        Ok(job)
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for JobFile {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.dir) {
            log::warn!("printing: {} couldn't be removed: {e}", self.dir.display());
        }
    }
}

/// The title as a printer shows it: no control characters, 80 characters at most.
pub(super) fn shown_title(title: &str) -> String {
    let t: String = title.chars().filter(|c| !c.is_control()).take(80).collect();
    if t.trim().is_empty() { "Quatrelle".to_string() } else { t }
}

/// The title as a file's name: made safe (no folder, no reserved name), 60 characters at most.
fn safe_name(title: &str) -> String {
    let name: String = quatrelle_engine::mime::sanitize_filename(&shown_title(title)).chars().take(60).collect();
    let name = name.trim_matches([' ', '.']);
    if name.is_empty() { "Quatrelle".to_string() } else { name.to_string() }
}

/// Where print jobs' folders go: this Quatrelle's own folder of messages printed, the user's
/// alone, which it clears as it closes and no other Quatrelle running touches.
fn jobs_root() -> std::io::Result<PathBuf> {
    quatrelle_engine::store::scratch_dir("print").ok_or_else(|| std::io::Error::other("no folder of the user's own to put it in"))
}

/// A new folder for one print job, made by this call (an existing one is never used), the
/// user's alone.
fn job_folder() -> std::io::Result<PathBuf> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let root = jobs_root()?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    let mut last = std::io::Error::other("no folder");
    for _ in 0..8 {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = root.join(format!("quatrelle-print-{}-{n}-{stamp:08x}", std::process::id()));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        match builder.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

/// `bytes` to a new file at `path` (never one already there), the user's alone.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut f = options.open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A print job's folder is made anew in this Quatrelle's own folder of messages printed,
    /// which closing clears as it clears attachments opened (issue #336); every one stayed in the
    /// temporary folder, an hour at least on Windows. It goes with its file once printed.
    #[test]
    fn a_print_job_goes_where_closing_clears() {
        let job = JobFile::new("Summit", b"%PDF-1.7 test").unwrap();
        assert_eq!(job.dir.parent(), quatrelle_engine::store::scratch_dir("print").as_deref());
        assert!(quatrelle_engine::store::HANDED.contains(&"print"));
        let next = JobFile::new("Summit", b"%PDF").unwrap();
        assert_ne!(next.dir, job.dir, "each job a folder of its own");
        assert_eq!(std::fs::read(job.path()).unwrap(), b"%PDF-1.7 test");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(job.path()), mode(&job.dir)), (0o600, 0o700), "the user's alone");
        }
        let (dir, path) = (job.dir.clone(), job.path.clone());
        drop(job);
        assert!(!path.exists() && !dir.exists(), "removed once printed");
    }

    #[test]
    fn a_title_makes_a_safe_name() {
        assert_eq!(safe_name("Team stand-up"), "Team stand-up");
        for hostile in ["../../etc/passwd", "..", "CON", "a/b\\c", "\u{202e}fdp.exe", "x\ny", ""] {
            let name = safe_name(hostile);
            assert!(!name.is_empty() && !name.contains(['/', '\\', '\n']) && name != "." && name != "..", "{hostile:?} → {name:?}");
        }
        assert!(safe_name(&"é".repeat(500)).chars().count() <= 60);
        assert_eq!(shown_title("a\u{7}b\nc"), "abc");
        assert_eq!(shown_title(" "), "Quatrelle");
    }
}
