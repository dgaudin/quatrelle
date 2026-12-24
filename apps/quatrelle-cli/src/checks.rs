// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the checks of a service share (`teams check`, `webex check`, `phone check`): what they find goes to the
//! standard output, to be sent as it is, and what is for the person alone to the error output; the
//! browser; a `yes` waited for; and Ctrl+C.

use std::io::BufRead;
use std::sync::mpsc;
use std::time::Duration;

/// How long Ctrl+C may take to be listened for.
const LISTEN: Duration = Duration::from_secs(5);
/// What a program stopped by Ctrl+C exits with.
pub(crate) const INTERRUPTED: i32 = 130;

/// What an option will do said, and `yes` waited for, typed whole: anything else, or no terminal to
/// type it at, is a no.
pub(crate) fn confirmed(option: &str, plan: &[&str], terminal: bool, typed: &mut dyn BufRead, say: &mut dyn FnMut(&str)) -> Result<(), String> {
    for line in plan {
        say(line);
    }
    if !terminal {
        return Err(format!("{option} needs a terminal to type yes at; nothing was done"));
    }
    say("Type yes to go on:");
    let mut line = String::new();
    let read = typed.read_line(&mut line);
    if read.is_ok() && line.trim_end_matches(['\r', '\n']) == "yes" { Ok(()) } else { Err("not confirmed; nothing was done".into()) }
}

/// From now on the first Ctrl+C does `first`, and the second leaves at once. An error when it can't
/// be listened for: what must be undone mustn't begin.
pub(crate) fn on_ctrl_c(first: impl FnOnce() + Send + 'static) -> Result<(), String> {
    let failed = || "Ctrl+C can't be listened for; nothing was done".to_string();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| failed())?;
    let (ready, listening) = mpsc::channel();
    std::thread::spawn(move || {
        runtime.block_on(async move {
            let mut once = std::pin::pin!(tokio::signal::ctrl_c());
            // Its first poll is what installs the listener.
            let pressed = std::future::poll_fn(|cx| {
                let now = once.as_mut().poll(cx);
                let _ = ready.send(!matches!(now, std::task::Poll::Ready(Err(_))));
                now
            });
            if pressed.await.is_err() {
                return;
            }
            first();
            if tokio::signal::ctrl_c().await.is_ok() {
                std::process::exit(INTERRUPTED);
            }
        });
    });
    if listening.recv_timeout(LISTEN) == Ok(true) { Ok(()) } else { Err(failed()) }
}

/// Open an address in the system's browser, without a shell.
pub(crate) fn launch(url: &str) -> Result<(), String> {
    // Windows: the URL handler itself (`explorer` can split an address at its commas, and a
    // call link has them); the address goes as one argument, with no shell between. rundll32 is
    // Windows' own, by its full path: a `rundll32.exe` beside a portable copy would run.
    #[cfg(windows)]
    let (opener, first): (std::path::PathBuf, &[&str]) = (crate::windows_program::path("rundll32.exe"), &["url.dll,FileProtocolHandler"]);
    #[cfg(not(windows))]
    let (opener, first): (&str, &[&str]) = if cfg!(target_os = "macos") { ("open", &[]) } else { ("xdg-open", &[]) };
    let mut child = std::process::Command::new(opener)
        .args(first)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| "the browser couldn't be started".to_string())?;
    // Reaped in the background: the hour may run long after.
    std::thread::spawn(move || child.wait());
    Ok(())
}

pub(crate) fn outln(line: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stdout(), "{}", crate::printable(line));
}

pub(crate) fn errln(line: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "{}", crate::printable(line));
}
