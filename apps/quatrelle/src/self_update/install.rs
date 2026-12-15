// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
//! Putting a downloaded version in place: a small detached helper waits for Quatrelle to end,
//! installs it the way this copy was installed, and (when restarting) opens it.

use std::path::{Path, PathBuf};

use super::Kind;

/// Start the helper that puts `file` in place for `kind` once process `pid` has ended; what it
/// does is written to `log`.
pub(super) fn helper(kind: &Kind, file: &Path, sha256: &str, pid: u32, restart: bool, log: &Path, why: &Path) -> Result<(), String> {
    match kind {
        Kind::Msi(exe) => {
            let copy = msi_copy(file, sha256)?;
            let started = msi_step(&copy, file, sha256, why).and_then(|step| windows_helper(pid, &step, exe, restart, log, why));
            if started.is_err() {
                let _ = std::fs::remove_file(&copy);
            }
            started
        }
        Kind::Portable(exe) => {
            let dir = exe.parent().ok_or("the app isn't in a folder")?;
            windows_helper(pid, &portable_step(file, dir, sha256, why), exe, restart, log, why)
        }
        Kind::MacApp(bundle) => {
            unix_helper(pid, &mac_step(file, bundle, sha256, why), restart.then(|| format!("open {}", sh_quote(bundle))).as_deref(), log, why)
        }
        Kind::AppImage(path) => {
            // A running AppImage keeps its mounted (now unlinked) file: replace it at once.
            replace_appimage(file, path, sha256)?;
            let _ = std::fs::remove_file(file);
            if restart { unix_helper(pid, "", Some(&sh_quote(path)), log, why) } else { Ok(()) }
        }
    }
}

/// Why an install is refused when its file isn't the one that was checked.
pub(super) const CHANGED: &str = "the downloaded update changed since it was checked";

/// Whether `h` is 64 hexadecimal digits: all a script or a comparison takes as a SHA-256.
pub(super) fn is_sha256(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The PowerShell step installing an MSI (Windows asks for an administrator: it's per machine):
/// `copy`, made by [`msi_copy`], once it is checked again; `original`, the download it was
/// copied from, goes once it's installed.
pub(super) fn msi_step(copy: &Path, original: &Path, sha256: &str, why: &Path) -> Result<String, String> {
    // By its full path where Windows says its folders are, as the other programs are.
    let msiexec = crate::desktop::windows_programs::path("msiexec.exe");
    let args = format!("'/i',{},'/passive','/norestart'", ps_quote(&format!("\"{}\"", copy.display())));
    held_step(copy, original, sha256, why, &msiexec, &args)
}

/// [`msi_step`] with the program that reads `copy` and its arguments (a PowerShell list).
///
/// The installer reads the file by its path, with an administrator's rights, after a wait for
/// that administrator's approval: the script opens it first, for reading and letting others
/// only read it, checks it on that handle and holds it so until the program has ended. Nothing
/// running as the user can write, rename or delete it meanwhile (it waited in a folder they can
/// write): what is installed is what was checked. The copy goes in the end, whatever happened.
pub(super) fn held_step(copy: &Path, original: &Path, sha256: &str, why: &Path, program: &Path, args: &str) -> Result<String, String> {
    // The reason goes to `why`, short and without a path: 1602 is what the installer says when the
    // user cancels, which is what an administrator's approval refused comes to.
    let say = |text: &str| format!("Set-Content -LiteralPath {} -Value {} -Encoding ASCII", ps_quote(&why.display().to_string()), ps_quote(text));
    if !is_sha256(sha256) {
        return Err("the installer's checksum isn't a SHA-256".into());
    }
    // A file that no longer matches goes, with the download it came from.
    Ok(format!(
        "$s = $null; $h = ''; try {{ $s = [System.IO.File]::Open({f}, 'Open', 'Read', 'Read'); \
         $a = [System.Security.Cryptography.SHA256]::Create(); $h = [System.BitConverter]::ToString($a.ComputeHash($s)).Replace('-', ''); $a.Dispose() }} catch {{ }}; \
         if ($h -ne {sum}) {{ {changed}; Remove-Item -LiteralPath {o} -ErrorAction SilentlyContinue }} else {{ \
         try {{ $p = Start-Process -FilePath {exe} -ArgumentList {args} -Wait -PassThru; \
         if ($p.ExitCode -eq 0) {{ Remove-Item -LiteralPath {o} -ErrorAction SilentlyContinue }} \
         elseif ($p.ExitCode -eq 1602) {{ {c} }} \
         else {{ Set-Content -LiteralPath {w} -Value ('the installer stopped with code ' + $p.ExitCode) -Encoding ASCII }} }} \
         catch {{ {fail} }} }}; \
         if ($s) {{ $s.Dispose() }}; Remove-Item -LiteralPath {f} -ErrorAction SilentlyContinue",
        f = ps_quote(&copy.display().to_string()),
        o = ps_quote(&original.display().to_string()),
        sum = ps_quote(sha256),
        changed = say(CHANGED),
        exe = ps_quote(&program.display().to_string()),
        c = say("the installation was cancelled (Windows asks for an administrator's approval)"),
        w = ps_quote(&why.display().to_string()),
        fail = say("the installer couldn't be started"),
    ))
}

/// How the copies [`msi_copy`] makes are named.
const COPY_START: &str = "quatrelle-update";

/// The downloaded MSI copied where the installer reads it: `%LOCALAPPDATA%\Quatrelle\updates`.
/// Downloads wait in the roaming application data, which a domain may keep on a server
/// (`\\server\profiles$\…`), and nothing is run from a network share: the copy is refused
/// unless it really is (links followed) on a fixed disk of this computer. It is a file made new
/// there, checked again once written.
pub(super) fn msi_copy(file: &Path, sha256: &str) -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|p| p.is_absolute()).ok_or("no local folder for the installer")?;
    let dir = base.join("Quatrelle").join("updates");
    std::fs::create_dir_all(&dir).map_err(|e| format!("couldn't make {} ({e})", dir.display()))?;
    // A copy an earlier try left (Quatrelle still running when it was to go in) goes first.
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(COPY_START) && name.ends_with(".msi") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let (copy, mut out) = new_file_in(&dir, COPY_START, ".msi").map_err(|e| format!("couldn't write in {} ({e})", dir.display()))?;
    let written = std::fs::File::open(file).and_then(|mut from| std::io::copy(&mut from, &mut out)).and_then(|_| out.sync_all());
    drop(out);
    let refused = match written {
        Err(e) => Some(format!("couldn't copy the installer to {} ({e})", dir.display())),
        Ok(()) if !std::fs::canonicalize(&copy).is_ok_and(|real| on_local_disk(&real)) => {
            Some(format!("{} isn't on a disk of this computer's own: the installer isn't run from there", dir.display()))
        }
        Ok(()) if !quatrelle_net::updates::sha256_file(&copy).is_ok_and(|h| h.eq_ignore_ascii_case(sha256)) => Some(CHANGED.into()),
        Ok(()) => None,
    };
    match refused {
        Some(why) => {
            let _ = std::fs::remove_file(&copy);
            Err(why)
        }
        None => Ok(copy),
    }
}

/// The drive a path is on (`C:\…`, or `\\?\C:\…` as `canonicalize` gives it), upper case; none
/// for a share (`\\server\…`, `\\?\UNC\…`) or anything else.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) fn drive_letter(path: &Path) -> Option<char> {
    let text = path.to_string_lossy();
    let rest = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let mut chars = rest.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some(d), Some(':'), Some('\\')) if d.is_ascii_alphabetic() => Some(d.to_ascii_uppercase()),
        _ => None,
    }
}

/// Whether `path` is on a fixed disk of this computer: not a share, a mapped network drive or a
/// removable disk. (An MSI is installed on Windows only.)
fn on_local_disk(path: &Path) -> bool {
    #[cfg(windows)]
    {
        drive_letter(path).is_some_and(|d| winsafe::GetDriveType(Some(&format!(r"{d}:\"))) == winsafe::co::DRIVE::FIXED)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

/// The PowerShell step unzipping the portable zip over `dir` (its one top folder's contents).
/// The zip goes only once it's copied in, as the MSI goes only once installed: one that can't
/// be unpacked or copied stays, to be tried again rather than downloaded again. A file in use is
/// tried again for half a minute: Windows may hold the exe a moment after Quatrelle has ended
/// (Defender looking at it), and copied once, the update failed and the old version reopened. A
/// copy refused for good (no permission) isn't an `IOException`, and fails at once (adapted from
/// upstream ed33036e4).
/// It is unpacked by .NET's own zip classes: `Expand-Archive -Force` fails in Windows PowerShell 5.1
/// with the newer Archive module (it asks .NET for an overload only .NET Core has).
///
/// The zip is checked as the MSI is ([`held_step`]): opened for reading and letting others only
/// read it, summed on that handle and unpacked from it, so what is unpacked is what was checked
/// (the folder it waited in may be a share others can write). One that no longer matches goes,
/// said. Its files are copied by their literal names: `-Path` reads `[` and `]` as wildcards, and
/// a folder named `Quatrelle [portable]` matched nothing, the update taken for done.
pub(super) fn portable_step(zip: &Path, dir: &Path, sha256: &str, why: &Path) -> String {
    let tmp = dir.join(".quatrelle-update");
    let w = ps_quote(&why.display().to_string());
    format!(
        "$t = {t}; $ok = $false; $s = $null; $h = ''; Remove-Item -LiteralPath $t -Recurse -Force -ErrorAction SilentlyContinue; \
         try {{ $s = [System.IO.File]::Open({z}, 'Open', 'Read', 'Read'); \
         $a = [System.Security.Cryptography.SHA256]::Create(); $h = [System.BitConverter]::ToString($a.ComputeHash($s)).Replace('-', ''); $a.Dispose() }} catch {{ }}; \
         if ($h -ne {sum}) {{ if ($s) {{ $s.Dispose() }}; Set-Content -LiteralPath {w} -Value {changed} -Encoding ASCII; Remove-Item -LiteralPath {z} -ErrorAction SilentlyContinue }} else {{ \
         try {{ Add-Type -AssemblyName System.IO.Compression; Add-Type -AssemblyName System.IO.Compression.FileSystem; $s.Position = 0; \
         $za = [System.IO.Compression.ZipArchive]::new($s, [System.IO.Compression.ZipArchiveMode]::Read, $true); \
         try {{ [System.IO.Compression.ZipFileExtensions]::ExtractToDirectory($za, $t) }} finally {{ $za.Dispose() }}; \
         $top = Get-ChildItem -LiteralPath $t -Directory | Select-Object -First 1; \
         if ($top) {{ $all = @(Get-ChildItem -LiteralPath $top.FullName -Force); if ($all.Count -eq 0) {{ throw 'the update holds no file' }}; \
         $n = 0; while (-not $ok) {{ try {{ Get-ChildItem -LiteralPath $top.FullName -Force | ForEach-Object {{ Copy-Item -LiteralPath $_.FullName -Destination {d} -Recurse -Force -ErrorAction Stop }}; $ok = $true }} \
         catch [System.IO.IOException] {{ $n++; if ($n -ge 60) {{ throw }}; Start-Sleep -Milliseconds 500 }} }} }} }} \
         catch {{ Write-Output $_ }}; \
         $s.Dispose(); Remove-Item -LiteralPath $t -Recurse -Force -ErrorAction SilentlyContinue; \
         if ($ok) {{ Remove-Item -LiteralPath {z} -ErrorAction SilentlyContinue }} \
         else {{ Set-Content -LiteralPath {w} -Value 'the new files could not be copied over the old ones (in use, or refused)' -Encoding ASCII }} }}",
        t = ps_quote(&tmp.display().to_string()),
        z = ps_quote(&zip.display().to_string()),
        d = ps_quote(&dir.display().to_string()),
        sum = ps_quote(sha256),
        changed = ps_quote(CHANGED),
    )
}

/// The shell step copying `Quatrelle.app` out of the DMG in place of `bundle`, once the DMG is
/// summed again and is still the `sha256` checked (one that changed goes, said). Only a whole copy
/// takes its place (a failed or partial one, or one left by an earlier try, never does), and if
/// the new one can't be moved in, the old one goes back. A disk image the system is still busy
/// with (checking it, indexing it) is attached again for about a minute before the update gives
/// up (craft-libs' updater found that one refusal threw the download away). The disk image goes
/// only once the new app is in place: one that never attached stays, to be tried again.
pub(super) fn mac_step(dmg: &Path, bundle: &Path, sha256: &str, why: &Path) -> String {
    let (b, d, w) = (sh_quote(bundle), sh_quote(dmg), sh_quote(why));
    // Summed again just before it is attached: one that changed since it was checked goes.
    let (sum, changed) = (sh_quote(sha256.to_ascii_lowercase()), sh_quote(CHANGED));
    format!(
        "if [ \"$(shasum -a 256 < {d} 2>/dev/null | cut -c1-64)\" != {sum} ]; then echo {changed} > {w}; rm -f {d}; else \
         rm -rf {b}.new; put=0; att() {{ for w in 1 2 4 8 16 32 0; do hdiutil attach -nobrowse -readonly -mountpoint \"$1\" {d} >/dev/null && return 0; \
         [ $w -eq 0 ] && return 1; sleep $w; done; }}; m=$(mktemp -d) && att \"$m\" && \
         {{ ditto \"$m/Quatrelle.app\" {b}.new; ok=$?; hdiutil detach \"$m\" >/dev/null 2>&1; \
         [ $ok -eq 0 ] && rm -rf {b}.old && mv {b} {b}.old && {{ mv {b}.new {b} && put=1 || mv {b}.old {b}; }}; }}; \
         rm -rf {b}.new {b}.old; \
         if [ $put -eq 1 ]; then rm -f {d}; else echo 'the new app could not be put in place' > {w}; fi; fi"
    )
}

/// A PowerShell single-quoted string. PowerShell ends one at a typographic quote too (‘ ’ ‚ ‛),
/// so those are doubled as `'` is (a folder named `Zoë’s` is common).
pub(super) fn ps_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            out.push(c);
        }
        out.push(c);
    }
    out.push('\'');
    out
}

/// A POSIX shell single-quoted word.
pub(super) fn sh_quote(p: impl AsRef<std::ffi::OsStr>) -> String {
    format!("'{}'", p.as_ref().to_string_lossy().replace('\'', "'\\''"))
}

/// How long the helper waits for Quatrelle to end before it gives the update up, in seconds.
const WAIT_SECS: u32 = 120;

/// A hidden PowerShell that waits for `pid`, runs `step`, and (when restarting) starts `exe`,
/// writing a transcript to `log`.
fn windows_helper(pid: u32, step: &str, exe: &Path, restart: bool, log: &Path, why: &Path) -> Result<(), String> {
    let script = windows_script(pid, step, exe, restart, log, why, WAIT_SECS);
    // By its full path: by name, it was looked for in Quatrelle's own folder first.
    let mut cmd = std::process::Command::new(crate::desktop::windows_programs::path(r"WindowsPowerShell\v1.0\powershell.exe"));
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-Command", &script]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: a console of its own, never shown. (Without any console, as with
        // DETACHED_PROCESS, PowerShell can end before running anything.)
        cmd.creation_flags(0x0800_0000);
    }
    spawn(cmd)
}

/// The helper's PowerShell script: wait up to `wait` seconds for `pid`, then run `step` and (when
/// restarting) start `exe`, with a transcript in `log`. Nothing is installed while `pid` still
/// runs: files copied over a running Quatrelle would leave some new and some old (as
/// craft-libs' updater, which stages everything before it replaces anything).
///
/// `Wait-Process` can fail at once rather than wait (seen upstream on a tester's Windows: the
/// update put off each time Quatrelle closed, why hidden): what it says goes in the transcript,
/// and Quatrelle is looked for every quarter second until the time is up, which needs no handle
/// to its process.
pub(super) fn windows_script(pid: u32, step: &str, exe: &Path, restart: bool, log: &Path, why: &Path, wait: u32) -> String {
    let start = if restart { format!("; Start-Process -FilePath {}", ps_quote(&exe.display().to_string())) } else { String::new() };
    format!(
        "Start-Transcript -LiteralPath {} -Force | Out-Null; $end = (Get-Date).AddSeconds({wait}); \
         try {{ Wait-Process -Id {pid} -Timeout {wait} -ErrorAction Stop }} catch {{ Write-Output ('Wait-Process: ' + $_) }}; \
         while ((Get-Process -Id {pid} -ErrorAction SilentlyContinue) -and (Get-Date) -lt $end) {{ Start-Sleep -Milliseconds 250 }}; \
         if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ Write-Output 'Quatrelle is still running: the update waits for next time'; \
         Set-Content -LiteralPath {w} -Value 'Quatrelle was still running when the update was to go in' -Encoding ASCII }} \
         else {{ {step}{start} }}; Stop-Transcript | Out-Null",
        ps_quote(&log.display().to_string()),
        w = ps_quote(&why.display().to_string()),
    )
}

/// `sh` waiting for `pid` to end, then running `step` and `then` (each may be empty), its output
/// going to `log`.
fn unix_helper(pid: u32, step: &str, then: Option<&str>, log: &Path, why: &Path) -> Result<(), String> {
    let script = unix_script(pid, step, then, log, why, WAIT_SECS);
    let mut cmd = std::process::Command::new("/bin/sh");
    cmd.args(["-c", &script]);
    spawn(cmd)
}

/// The helper's shell script: wait up to `wait` seconds for `pid`, then run `step` and `then`;
/// neither while `pid` still runs (as [`windows_script`]).
pub(super) fn unix_script(pid: u32, step: &str, then: Option<&str>, log: &Path, why: &Path, wait: u32) -> String {
    let ticks = u64::from(wait) * 10;
    let mut script = format!(
        "exec >{} 2>&1; i=0; while kill -0 {pid} 2>/dev/null && [ $i -lt {ticks} ]; do sleep 0.1; i=$((i+1)); done; \
         if kill -0 {pid} 2>/dev/null; then echo 'Quatrelle is still running: the update waits for next time'; \
         echo 'Quatrelle was still running when the update was to go in' > {}; exit 0; fi; ",
        sh_quote(log),
        sh_quote(why)
    );
    if !step.is_empty() {
        script.push_str(step);
        script.push_str("; ");
    }
    if let Some(t) = then {
        script.push_str("exec ");
        script.push_str(t);
    }
    script
}

fn spawn(mut cmd: std::process::Command) -> Result<(), String> {
    // The new version reports itself as it is: the trying-out settings were for this run.
    cmd.env_remove("QUATRELLE_UPDATE_PRETEND_VERSION").env_remove("QUATRELLE_UPDATE_FIRST_CHECK");
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    cmd.spawn().map(|_| ()).map_err(|e| format!("couldn't start the installer ({e})"))
}

/// Put the new AppImage in place of `path`: copied into a file made new beside it, summed as it
/// is copied (only one whose sum is `sha256` goes on), made runnable, renamed over it. The copy is a file no one had made yet, under a name of this run's (never
/// through a file or link already at a name that could be guessed, which would have written the
/// update wherever that link led), written and made runnable through its own handle. (Not
/// craft-atomic's write, which opens the file it replaces first: a running AppImage can't be.)
pub(super) fn replace_appimage(new: &Path, path: &Path, sha256: &str) -> Result<(), String> {
    let dir = path.parent().ok_or("the AppImage isn't in a folder")?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (staged, mut file) = new_file_beside(dir, &name).map_err(|e| format!("couldn't write beside {} ({e})", path.display()))?;
    // Summed as it is copied: what takes the old one's place is what was checked, whatever
    // happened to the download since.
    let written = std::fs::File::open(new)
        .and_then(|mut from| quatrelle_net::updates::sha256_copy(&mut from, &mut file))
        .and_then(|sum| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(std::fs::Permissions::from_mode(0o755))?;
            }
            file.sync_all().map(|()| sum)
        })
        .map_err(|e| format!("couldn't write beside {} ({e})", path.display()))
        .and_then(|sum| if is_sha256(sha256) && sum.eq_ignore_ascii_case(sha256) { Ok(()) } else { Err(CHANGED.to_string()) });
    drop(file);
    let put = written.and_then(|()| std::fs::rename(&staged, path).map_err(|e| format!("couldn't replace {} ({e})", path.display())));
    if put.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    put
}

/// A file made new in `dir` for `name`'s replacement, and its path: hidden, named for this
/// process and a count, and made only where nothing is (a name taken is passed over).
fn new_file_beside(dir: &Path, name: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    let stem: String = name.chars().take(64).collect();
    new_file_in(dir, &format!(".{stem}"), ".new")
}

/// A file made new in `dir`, `{start}.{process}-{count}{end}`, and its path: made only where
/// nothing is (a name taken is passed over, never opened).
fn new_file_in(dir: &Path, start: &str, end: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    for _ in 0..16 {
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let staged = dir.join(format!("{start}.{}-{n}{end}", std::process::id()));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&staged) {
            Ok(file) => return Ok((staged, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "no free name for the new copy"))
}
