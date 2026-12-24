// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A secret typed at the terminal without being shown: the terminal is told not to show what's
//! typed, and told to again whatever happens, Ctrl+C included ([`show_again`]). Where it can't be
//! told, the secret isn't asked for.

use std::io::BufRead;

use quatrelle_engine::model::Secret;

/// The terminal shows nothing of what's typed while this lives.
struct Unshown;

impl Unshown {
    fn new() -> Result<Unshown, String> {
        if shown(false) { Ok(Unshown) } else { Err("this terminal can't be told not to show what is typed; the secret wasn't asked for".into()) }
    }
}

impl Drop for Unshown {
    fn drop(&mut self) {
        show_again();
    }
}

/// The terminal shows what's typed again: for whoever leaves in the middle.
pub(crate) fn show_again() {
    shown(true);
}

/// A secret typed on a line of its own, unseen. It is read into a buffer made with room for it and
/// cut to size in place, never copied to another string (`stdin`'s own buffer is the library's: it
/// is not wiped).
pub(crate) fn hidden() -> Result<Secret, String> {
    let unshown = Unshown::new()?;
    let secret = line(&mut std::io::stdin().lock());
    drop(unshown);
    secret
}

fn line(from: &mut dyn BufRead) -> Result<Secret, String> {
    let mut typed = Secret::field();
    from.read_line(&mut typed.0).map_err(|_| "the secret couldn't be read".to_string())?;
    let kept = typed.0.trim_end().len();
    typed.0.truncate(kept);
    if typed.0.trim().is_empty() { Err("no secret given; nothing was done".into()) } else { Ok(typed) }
}

/// Tell the terminal on the standard input whether to show what's typed; whether it heard.
#[cfg(not(windows))]
fn shown(yes: bool) -> bool {
    // The system's own, by its full path; it sets the terminal it has as its input.
    ["/bin/stty", "/usr/bin/stty"].iter().filter(|p| std::path::Path::new(p).exists()).take(1).any(|stty| {
        std::process::Command::new(stty)
            .arg(if yes { "echo" } else { "-echo" })
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

/// Tell the terminal on the standard input whether to show what's typed; whether it heard.
#[cfg(windows)]
fn shown(yes: bool) -> bool {
    use winsafe::{HSTD, co};
    // The handle stays the process's: it isn't closed here.
    let Ok(input) = HSTD::GetStdHandle(co::STD_HANDLE::INPUT).map(|mut h| h.leak()) else { return false };
    let Ok(mode) = input.GetConsoleMode() else { return false };
    let echo = co::CONSOLE::ENABLE_ECHO_INPUT;
    input.SetConsoleMode(if yes { mode | echo } else { mode & !echo }).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_a_line_without_its_end() {
        for (typed, kept) in [("s3cret\n", "s3cret"), ("s3cret\r\nmore\n", "s3cret"), ("s3cret", "s3cret"), ("s3cret \n", "s3cret")] {
            assert_eq!(line(&mut typed.as_bytes()).unwrap().0.as_str(), kept, "{typed:?}");
        }
        for none in ["", "\n", " \r\n"] {
            assert!(line(&mut none.as_bytes()).unwrap_err().contains("nothing was done"), "{none:?}");
        }
        assert!(line(&mut &b"\xff\xfe\n"[..]).is_err());
    }

    /// Without a terminal to tell, nothing is asked: the tests' own input is none, or is left as it
    /// was.
    #[test]
    fn what_isnt_a_terminal_cant_be_told() {
        use std::io::IsTerminal;
        if !std::io::stdin().is_terminal() {
            assert!(hidden().unwrap_err().contains("wasn't asked for"));
        }
    }
}
