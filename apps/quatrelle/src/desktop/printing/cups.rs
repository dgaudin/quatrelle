// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Printers on Linux, the BSDs and macOS: CUPS' own programs, `lpstat` for which there are,
//! `lpoptions` for what one can do, `lp` to print. Each is at one of the places systems install
//! it, else in a folder of `PATH` named in full (a relative one, the current folder, is skipped),
//! and run with each argument on its own (never a shell), the file after `--`; so long at most,
//! and so much of what it says read. What they say is read by `quatrelle_print::cups`.
//!
//! Where they aren't (a Flatpak), there's no way to a printer here but the system's print window.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use quatrelle_engine::print::cups;
use quatrelle_ui_egui::{Abilities, PrintJob, PrintOutcome, Printer};

use super::file::{JobFile, shown_title};

/// How long `lp` has to take a file: it hands it to the printing system and returns.
const LP_WAIT: Duration = Duration::from_secs(60);
/// How long `lpstat` and `lpoptions` have to answer: a print server may be out of reach, and
/// the printers of the network are looked for.
const ASK_WAIT: Duration = Duration::from_secs(12);
/// Most of an answer read, in bytes.
const MAX_ANSWER: u64 = 256 * 1024;

/// CUPS' programs, where they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Cups {
    pub(super) lp: PathBuf,
    pub(super) lpstat: PathBuf,
    pub(super) lpoptions: PathBuf,
}

impl Cups {
    /// Those of this computer; none without `lp`.
    pub(super) fn find() -> Option<Cups> {
        let lp = installed("lp")?;
        // Beside it, unless they're somewhere else.
        let beside = |name: &str| installed(name).unwrap_or_else(|| lp.with_file_name(name));
        Some(Cups { lpstat: beside("lpstat"), lpoptions: beside("lpoptions"), lp })
    }

    /// The printers there are, the default one told.
    pub(super) fn printers(&self) -> Vec<Printer> {
        // In English, whatever the user's language: it's read here.
        let ask = |args: &[&str]| output(Command::new(&self.lpstat).args(args).env("LC_ALL", "C"), ASK_WAIT).unwrap_or_default();
        let default = cups::default_printer(&ask(&["-d"]));
        let mut names = cups::printers(&ask(&["-e"]));
        // An instance of a printer (its own set of options) is only told as the default one.
        names.extend(default.clone().filter(|d| !names.contains(d)));
        names.into_iter().map(|id| Printer { default: default.as_deref() == Some(id.as_str()), id }).collect()
    }

    /// What `printer` can do, as far as it says.
    pub(super) fn abilities(&self, printer: &str) -> Abilities {
        if !cups::is_printer(printer) {
            return Abilities::default();
        }
        let said = output(Command::new(&self.lpoptions).args(["-p", printer, "-l"]).env("LC_ALL", "C"), ASK_WAIT);
        cups::abilities(&said.unwrap_or_default())
    }

    /// `job` handed to its printer: sent, or why not, in CUPS' own words; given up once `stop`ped.
    pub(super) fn print(&self, job: &PrintJob, stop: &AtomicBool) -> PrintOutcome {
        if job.printer.as_deref().is_some_and(|p| !cups::is_printer(p)) {
            return PrintOutcome::Failed("no such printer".into());
        }
        let file = match JobFile::new(&job.title, &job.pdf) {
            Ok(f) => f,
            Err(e) => return PrintOutcome::Failed(e),
        };
        // A page on its side is wider than tall in the PDF: CUPS turns it to go on the paper.
        let args = cups::lp_arguments(&shown_title(&job.title), job.printer.as_deref(), job.copies, Some(job.paper), job.sides);
        let spawned =
            Command::new(&self.lp).args(args).arg("--").arg(file.path()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn();
        let mut child = match spawned {
            Ok(c) => c,
            Err(e) => return PrintOutcome::Failed(format!("lp couldn't start: {e}")),
        };
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if stop.load(Ordering::Relaxed) => {
                    end(&mut child);
                    return PrintOutcome::Cancelled;
                }
                Ok(None) if start.elapsed() < LP_WAIT => std::thread::sleep(Duration::from_millis(20)),
                Ok(None) => {
                    end(&mut child);
                    return PrintOutcome::Failed("the printing system didn't answer".into());
                }
                Err(e) => return PrintOutcome::Failed(e.to_string()),
            }
        };
        if status.success() {
            return PrintOutcome::Sent;
        }
        // What it said, a line or two of it.
        let mut said = Vec::new();
        if let Some(err) = child.stderr.take() {
            let _ = err.take(2048).read_to_end(&mut said);
        }
        let said = String::from_utf8_lossy(&said).into_owned();
        let said: Vec<&str> = said.lines().map(str::trim).filter(|l| !l.is_empty()).take(2).collect();
        PrintOutcome::Failed(if said.is_empty() { status.to_string() } else { said.join(" ") })
    }
}

fn end(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// A CUPS program (`lp`, `lpoptions`): at a place systems install it, else in a folder of
/// `PATH` named in full.
pub(super) fn installed(name: &str) -> Option<PathBuf> {
    let fixed = ["/usr/bin", "/bin", "/usr/local/bin"].map(|d| Path::new(d).join(name));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let listed: Vec<PathBuf> = std::env::split_paths(&path).filter(|d| d.is_absolute()).map(|d| d.join(name)).collect();
    fixed.into_iter().chain(listed).find(|p| runnable(p))
}

/// A file that can be run (not a folder).
fn runnable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// What a program prints, when it ends well within `wait`; [`MAX_ANSWER`] of it at most. Read as
/// it comes, on a thread of its own: one that says more than a pipe holds would never end.
pub(super) fn output(command: &mut Command, wait: Duration) -> Option<String> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let said = child.stdout.take()?;
    let reader = std::thread::Builder::new().name("print-ask".into()).spawn(move || {
        let mut out = Vec::new();
        let _ = said.take(MAX_ANSWER).read_to_end(&mut out);
        out
    });
    let Ok(reader) = reader else {
        end(&mut child);
        return None;
    };
    let start = Instant::now();
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if start.elapsed() < wait => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                end(&mut child);
                break false;
            }
        }
    };
    // Not waited for when it was given up: something it started may hold the pipe open.
    if !ended {
        return None;
    }
    Some(String::from_utf8_lossy(&reader.join().ok()?).into_owned())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use quatrelle_engine::Paper;
    use quatrelle_ui_egui::Sides;

    /// Stand-ins for CUPS' programs in a folder of their own (never this computer's: a test
    /// prints on no paper), each a shell script.
    pub(crate) struct Stand {
        pub(crate) dir: PathBuf,
        pub(crate) cups: Cups,
    }

    impl Stand {
        pub(crate) fn new(name: &str, lp: &str, lpstat: &str, lpoptions: &str) -> Stand {
            use std::os::unix::fs::PermissionsExt as _;
            let dir = std::env::temp_dir().join(format!("quatrelle-cups-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for (program, script) in [("lp", lp), ("lpstat", lpstat), ("lpoptions", lpoptions)] {
                let path = dir.join(program);
                std::fs::write(&path, format!("#!/bin/sh\nhere='{}'\n{script}\n", dir.display())).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            let cups = Cups { lp: dir.join("lp"), lpstat: dir.join("lpstat"), lpoptions: dir.join("lpoptions") };
            Stand { dir, cups }
        }

        /// What a script wrote in `file`.
        fn said(&self, file: &str) -> String {
            std::fs::read_to_string(self.dir.join(file)).unwrap_or_default()
        }
    }

    impl Drop for Stand {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn job(title: &str, printer: Option<&str>) -> PrintJob {
        PrintJob {
            title: title.into(),
            pdf: b"%PDF-1.7 test".to_vec(),
            printer: printer.map(str::to_string),
            copies: 1,
            paper: Paper::A4,
            landscape: false,
            sides: None,
        }
    }

    /// What was given to it, the file's mode and its folder's, and its bytes.
    const NOTE: &str = r#"for a in "$@"; do printf '%s\n' "$a" >> "$here/said"; last="$a"; done
for p in "$last" "$(dirname "$last")"; do ls -ld "$p" | cut -c1-10 >> "$here/said"; done
cat "$last" >> "$here/said""#;

    /// The program gets the title, the printer and the options, then the file after `--`, each on
    /// its own (never a shell); the file and its folder are the user's alone, and go once printed.
    #[test]
    fn lp_gets_the_file_after_its_marker_and_the_file_goes() {
        let stand = Stand::new("args", NOTE, "", "");
        let asked = PrintJob { copies: 2, sides: Some(Sides::ShortEdge), paper: Paper::LETTER, ..job("-o evil; rm -rf ~", Some("Studio")) };
        assert_eq!(stand.cups.print(&asked, &AtomicBool::new(false)), PrintOutcome::Sent);
        let said = stand.said("said");
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(&lines[..4], ["-t", "-o evil; rm -rf ~", "-d", "Studio"], "the title is one argument, as it is");
        assert_eq!(&lines[4..12], ["-n", "2", "-o", "collate=true", "-o", "media=na_letter_8.5x11in", "-o", "sides=two-sided-short-edge"]);
        assert_eq!(lines[12], "--");
        let file = Path::new(lines[13]);
        assert!(file.is_absolute() && file.extension().is_some_and(|e| e == "pdf"), "{}", lines[13]);
        assert_eq!((lines[14], lines[15]), ("-rw-------", "drwx------"), "the user's alone");
        assert_eq!(lines[16], "%PDF-1.7 test");
        assert!(!file.exists() && !file.parent().unwrap().exists(), "removed once printed");
    }

    /// Quick print: no printer named, CUPS' default one; its sides as it's set.
    #[test]
    fn the_default_printer_is_cups_own() {
        let stand = Stand::new("quick", NOTE, "", "");
        assert_eq!(stand.cups.print(&job("Agenda", None), &AtomicBool::new(false)), PrintOutcome::Sent);
        assert!(stand.said("said").starts_with("-t\nAgenda\n-o\nmedia=iso_a4_210x297mm\n--\n"), "{}", stand.said("said"));
    }

    /// `lp`'s refusal says what it said; one that isn't there is an error, one that hangs is
    /// stopped when asked; a printer whose name is an option isn't given to it.
    #[test]
    fn lp_answers() {
        let no = AtomicBool::new(false);
        let stand = Stand::new("refuses", "echo 'lp: Error - No default destination.' >&2\nexit 1", "", "");
        assert_eq!(stand.cups.print(&job("x", None), &no), PrintOutcome::Failed("lp: Error - No default destination.".into()));
        let gone = Cups { lp: stand.dir.join("none"), ..stand.cups.clone() };
        assert!(matches!(gone.print(&job("x", None), &no), PrintOutcome::Failed(_)), "no program: an error, not a panic");
        let slow = Stand::new("slow", "echo started > \"$here/said\"\nexec sleep 30", "", "");
        let began = Instant::now();
        assert_eq!(slow.cups.print(&job("x", None), &AtomicBool::new(true)), PrintOutcome::Cancelled);
        assert!(began.elapsed() < Duration::from_secs(10));
        let noted = Stand::new("hostile", NOTE, "", "");
        assert!(matches!(noted.cups.print(&job("x", Some("-oraw")), &no), PrintOutcome::Failed(_)));
        assert_eq!(noted.said("said"), "", "never run");
    }

    /// The printers there are, the default one told, those whose names aren't printers' left out;
    /// what one can do; and nothing from programs that fail, say nothing, or never end.
    #[test]
    fn the_printers_and_what_they_can_do() {
        let lpstat = "case \"$1\" in -d) echo \"system default destination: Studio\";; -e) printf 'Photo\\nStudio\\n-oraw\\nx y\\n';; esac\n[ \"$LC_ALL\" = C ] || exit 1";
        let lpoptions = "[ \"$1 $2 $3\" = '-p Studio -l' ] && echo 'PageSize/Media Size: *A4 Letter' && echo 'Duplex/2-Sided: *None DuplexNoTumble'";
        let stand = Stand::new("list", "", lpstat, lpoptions);
        let printers = stand.cups.printers();
        let names: Vec<(&str, bool)> = printers.iter().map(|p| (p.id.as_str(), p.default)).collect();
        assert_eq!(names, [("Photo", false), ("Studio", true), ("x", false)], "lpstat gives one name to a line");
        let a = stand.cups.abilities("Studio");
        assert_eq!((a.papers, a.paper, a.two_sided), (vec!["a4", "letter"], Some("a4"), Some(true)));
        assert_eq!(stand.cups.abilities("Photo"), Abilities::default());
        assert_eq!(stand.cups.abilities("-p"), Abilities::default());
        assert!(Stand::new("silent", "", "exit 1", "").cups.printers().is_empty());
    }

    /// An answer far longer than a pipe holds is read up to its bound, and doesn't hang the program
    /// that gives it; one that never ends is given up.
    #[test]
    fn a_long_answer_is_bounded() {
        let long = output(Command::new("/bin/sh").args(["-c", "head -c 2000000 /dev/zero | tr '\\0' x"]), Duration::from_secs(10));
        assert!(long.is_none_or(|t| t.len() as u64 <= MAX_ANSWER));
        let began = Instant::now();
        assert_eq!(output(Command::new("/bin/sh").args(["-c", "sleep 20"]), Duration::from_millis(200)), None);
        assert!(began.elapsed() < Duration::from_secs(5));
    }
}
