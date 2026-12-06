// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Quick print (upstream issue #329): a PDF to the default printer at once, nothing asked
//! (`Services::print_now`), where the system has a way that needs no code outside Rust's safety:
//!
//! - **Linux, the BSDs and macOS:** CUPS' `lp`, at one of the places systems install it, else
//!   in a folder of `PATH` named in full (a relative one, the current folder, is skipped): run
//!   as `lp -t <title> -- <file>`, each argument on its own (no shell), the file after `--`.
//!   It hands the file to the printing system and returns, so the file is removed then. Where
//!   there's none (a Flatpak), there's no way here: the window asks as Print does.
//! - **Windows:** the print command the app PDFs open in gives Windows (its
//!   `shell\print\command`), as Explorer's Print runs it, the file in place of its `%1`. Run
//!   only from a fixed drive (never from a network share, nor a path Windows would search),
//!   and only an `.exe`. Edge, Windows' own PDF viewer, registers none: then there's no way
//!   here. The app reads the file after it's started, so the file stays, and goes as Quatrelle
//!   closes once it's two minutes old, as an attachment opened does (`store::clear_scratch`).
//!
//! The PDF is written to a file of its own (read and written by the user alone, 0600 on Unix)
//! in a folder Quatrelle makes for it (0700) inside this Quatrelle's own folder of files handed
//! to other apps (`store::scratch_dir("print")`), under a name Quatrelle gives (the title made
//! safe): nothing a sender or a server chose decides where it goes.

use std::path::{Path, PathBuf};

use quatrelle_ui_egui::PrintOutcome;

/// How long `lp` has to take a file: it hands it to the printing system and returns.
#[cfg(unix)]
const LP_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// A program that prints a file at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Printer {
    /// CUPS' `lp`, at this path.
    #[cfg(unix)]
    Lp(PathBuf),
    /// A PDF app's print command: the program, and its arguments with `%1` for the file.
    #[cfg(windows)]
    Verb(PathBuf, String),
}

impl Printer {
    /// The way to print at once here, if there's one.
    pub(crate) fn find() -> Option<Printer> {
        #[cfg(unix)]
        {
            installed("lp").map(Printer::Lp)
        }
        #[cfg(windows)]
        {
            verb::find().map(|(program, args)| Printer::Verb(program, args))
        }
        #[cfg(not(any(unix, windows)))]
        {
            None
        }
    }

    /// `pdf`, called `title`, printed: written to a file of its own, handed to the program, and
    /// the file removed once the program has it.
    pub(crate) fn print(&self, title: &str, pdf: &[u8]) -> PrintOutcome {
        let dir = match job_folder() {
            Ok(dir) => dir,
            Err(e) => return PrintOutcome::Failed(format!("the PDF couldn't be made ready to print: {e}")),
        };
        let file = dir.join(format!("{}.pdf", safe_name(title)));
        if let Err(e) = write_private(&file, pdf) {
            remove_job(&dir);
            return PrintOutcome::Failed(format!("the PDF couldn't be made ready to print: {e}"));
        }
        match self {
            #[cfg(unix)]
            Printer::Lp(program) => {
                let outcome = run_lp(program, &shown_title(title), &file);
                remove_job(&dir);
                outcome
            }
            #[cfg(windows)]
            Printer::Verb(program, args) => verb::run(program, args, &file),
        }
    }
}

/// The title as a printer shows it: no control characters, 80 characters at most.
fn shown_title(title: &str) -> String {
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

/// A job's folder removed with its file.
fn remove_job(dir: &Path) {
    if let Err(e) = std::fs::remove_dir_all(dir) {
        log::warn!("printing: {} couldn't be removed: {e}", dir.display());
    }
}

/// A CUPS program (`lp`, `lpoptions`): at a place systems install it, else in a folder of
/// `PATH` named in full.
#[cfg(unix)]
pub(super) fn installed(name: &str) -> Option<PathBuf> {
    let fixed = ["/usr/bin", "/bin", "/usr/local/bin"].map(|d| Path::new(d).join(name));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let listed: Vec<PathBuf> = std::env::split_paths(&path).filter(|d| d.is_absolute()).map(|d| d.join(name)).collect();
    fixed.into_iter().chain(listed).find(|p| runnable(p))
}

/// A file that can be run (not a folder).
#[cfg(unix)]
fn runnable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// `file` to the default printer with `lp` (`program`): sent, or why not, in its own words.
#[cfg(unix)]
pub(super) fn run_lp(program: &Path, title: &str, file: &Path) -> PrintOutcome {
    use std::io::Read as _;
    use std::process::{Command, Stdio};
    let spawned =
        Command::new(program).arg("-t").arg(title).arg("--").arg(file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => return PrintOutcome::Failed(format!("lp couldn't start: {e}")),
    };
    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < LP_WAIT => std::thread::sleep(std::time::Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return PrintOutcome::Failed("the printing system didn't answer".into());
            }
            Err(e) => return PrintOutcome::Failed(e.to_string()),
        }
    };
    if status.success() {
        return PrintOutcome::Sent;
    }
    // What it said, a line or two of it.
    let mut said = String::new();
    if let Some(err) = child.stderr.take() {
        let _ = err.take(2048).read_to_string(&mut said);
    }
    let said: Vec<&str> = said.lines().map(str::trim).filter(|l| !l.is_empty()).take(2).collect();
    PrintOutcome::Failed(if said.is_empty() { status.to_string() } else { said.join(" ") })
}

/// The print command of the app PDFs open in.
#[cfg(windows)]
mod verb {
    use std::path::{Path, PathBuf};

    use quatrelle_ui_egui::PrintOutcome;

    /// A text value of the registry, its `%VARIABLES%` filled in.
    fn text(key: &windows_registry::Key, path: &str, name: &str) -> Option<String> {
        let value = key.open(path).and_then(|k| k.get_string(name)).ok()?;
        Some(winsafe::ExpandEnvironmentStrings(&value).unwrap_or(value))
    }

    /// The print command of the app PDFs open in (the one the user chose, else the one
    /// registered for them), as its program and its arguments; none when it has none, or its
    /// program isn't an `.exe` on a fixed drive. Another app's is never run in its place, as
    /// Explorer offers no Print then.
    pub(super) fn find() -> Option<(PathBuf, String)> {
        let chosen = text(windows_registry::CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoice", "ProgId");
        let app = chosen.or_else(|| text(windows_registry::CLASSES_ROOT, ".pdf", ""))?;
        if app.trim().is_empty() || app.contains(['\\', '/']) {
            return None;
        }
        let command = text(windows_registry::CLASSES_ROOT, &format!(r"{app}\shell\print\command"), "")?;
        let (program, args) = super::split(&command)?;
        let program = PathBuf::from(program);
        on_fixed_drive(&program).then_some((program, args))
    }

    /// An `.exe` there, by its full path on a drive of this computer's own (`C:\…`): not a
    /// network share (`\\server\…`, a mapped drive), nor a name Windows would look for.
    fn on_fixed_drive(program: &Path) -> bool {
        let text = program.to_string_lossy();
        let mut chars = text.chars();
        let drive = match (chars.next(), chars.next(), chars.next()) {
            (Some(d), Some(':'), Some('\\')) if d.is_ascii_alphabetic() => d,
            _ => return false,
        };
        let exe = program.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
        exe && winsafe::GetDriveType(Some(&format!(r"{drive}:\"))) == winsafe::co::DRIVE::FIXED && program.is_file()
    }

    /// `file` printed with the program and its arguments, `%1` the file: started, not waited
    /// for (the app may stay open).
    pub(super) fn run(program: &Path, args: &str, file: &Path) -> PrintOutcome {
        use std::os::windows::process::CommandExt as _;
        let args = super::fill(args, &file.to_string_lossy());
        match std::process::Command::new(program).raw_arg(args).spawn() {
            Ok(_) => PrintOutcome::Sent,
            Err(e) => PrintOutcome::Failed(format!("{}: {e}", program.display())),
        }
    }
}

/// A command line from the registry (`"C:\…\App.exe" /p /h "%1"`) as its program and the rest.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) fn split(command: &str) -> Option<(String, String)> {
    let command = command.trim();
    let (program, rest) = match command.strip_prefix('"') {
        Some(quoted) => {
            let end = quoted.find('"')?;
            (quoted.get(..end)?, quoted.get(end + 1..)?)
        }
        None => command.split_once(char::is_whitespace).unwrap_or((command, "")),
    };
    if program.trim().is_empty() {
        return None;
    }
    Some((program.trim().to_string(), rest.trim().to_string()))
}

/// A command's arguments with `file` in place of `%1` or `%L` (quoted, unless the line quotes
/// it already), after them when the line names neither; `%*` (other files) is none here. In
/// one pass: a `%1` in the file's own name stays as it is.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) fn fill(args: &str, file: &str) -> String {
    let (mut out, mut named) = (String::new(), false);
    let mut chars = args.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('%', Some('1' | 'L' | 'l')) => {
                chars.next();
                if out.ends_with('"') {
                    out.push_str(file);
                } else {
                    out.push('"');
                    out.push_str(file);
                    out.push('"');
                }
                named = true;
            }
            ('%', Some('*')) => {
                chars.next();
            }
            _ => out.push(c),
        }
    }
    if !named {
        out = format!("{out} \"{file}\"");
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_print_command_reads_as_its_program_and_arguments() {
        let file = r"C:\Temp\print\Summit.pdf";
        let (program, args) = split(r#""C:\Program Files\PDF Reader\Reader.exe" /p /h "%1""#).unwrap();
        assert_eq!(program, r"C:\Program Files\PDF Reader\Reader.exe");
        assert_eq!(fill(&args, file), format!(r#"/p /h "{file}""#));
        let (program, args) = split(r#"C:\Tools\reader.exe -print-to-default %1 %*"#).unwrap();
        assert_eq!(program, r"C:\Tools\reader.exe");
        assert_eq!(fill(&args, file), format!(r#"-print-to-default "{file}""#), "an unquoted %1 is quoted");
        let (_, args) = split(r"C:\Tools\viewer.exe").unwrap();
        assert_eq!(fill(&args, file), format!(r#""{file}""#), "after the line when it names no file");
        // A name with what the line's own words look like is the name.
        let odd = r"C:\Temp\print\50%1 off %L.pdf";
        assert_eq!(fill(r#"/p "%1""#, odd), format!(r#"/p "{odd}""#));
        assert_eq!(split(r#""C:\unterminated"#), None);
        assert_eq!(split("  "), None);
    }

    /// A print job's folder is made anew in this Quatrelle's own folder of messages printed,
    /// which closing clears as it clears attachments opened (issue #336); every one stayed in the
    /// temporary folder, an hour at least on Windows.
    #[test]
    fn a_print_job_goes_where_closing_clears() {
        let dir = job_folder().unwrap();
        assert_eq!(dir.parent(), quatrelle_engine::store::scratch_dir("print").as_deref());
        assert!(quatrelle_engine::store::HANDED.contains(&"print"));
        let next = job_folder().unwrap();
        assert_ne!(next, dir, "each job a folder of its own");
        remove_job(&dir);
        remove_job(&next);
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

    /// The file goes in a folder of its own, the user's alone, and both go once printed; the
    /// program gets the title, then the file after `--`, each on its own (never a shell).
    /// (`stat -c` is GNU's.)
    #[cfg(target_os = "linux")]
    #[test]
    fn lp_gets_the_file_after_its_marker_and_the_file_goes() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("quatrelle-lp-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A stand-in for lp: what it was given, the file's mode and its folder's, and its bytes.
        let said = dir.join("said");
        let fake = dir.join("lp");
        let script = format!(
            "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\" >> '{s}'; done\nlast=\"\"; for a in \"$@\"; do last=\"$a\"; done\nstat -c %a \"$last\" >> '{s}'\nstat -c %a \"$(dirname \"$last\")\" >> '{s}'\ncat \"$last\" >> '{s}'\n",
            s = said.display()
        );
        std::fs::write(&fake, script).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let printer = Printer::Lp(fake.clone());
        assert_eq!(printer.print("-o evil; rm -rf ~", b"%PDF-1.7 test"), PrintOutcome::Sent);
        let said = std::fs::read_to_string(&said).unwrap();
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines[0], "-t");
        assert_eq!(lines[1], "-o evil; rm -rf ~", "the title is one argument, as it is");
        assert_eq!(lines[2], "--");
        let file = Path::new(lines[3]);
        assert!(file.is_absolute() && file.extension().is_some_and(|e| e == "pdf"), "{}", lines[3]);
        assert!(!file.file_name().unwrap().to_string_lossy().contains('/'));
        assert_eq!((lines[4], lines[5]), ("600", "700"), "the user's alone");
        assert_eq!(lines[6], "%PDF-1.7 test");
        assert!(!file.exists() && !file.parent().unwrap().exists(), "removed once printed");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `lp`'s refusal says what it said; one that doesn't answer is stopped.
    #[cfg(unix)]
    #[test]
    fn lp_answers() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("quatrelle-lp-refuses-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("lp");
        std::fs::write(&fake, "#!/bin/sh\necho 'lp: Error - No default destination.' >&2\nexit 1\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(Printer::Lp(fake).print("x", b"%PDF"), PrintOutcome::Failed("lp: Error - No default destination.".into()));
        assert!(matches!(Printer::Lp(dir.join("none")).print("x", b"%PDF"), PrintOutcome::Failed(_)), "no program: an error, not a panic");
        let _ = std::fs::remove_dir_all(dir);
    }
}
