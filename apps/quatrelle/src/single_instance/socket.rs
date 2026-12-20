// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The files and names beside the socket: where it is, its key file, the election lock.

use super::*;

/// Stores `key` in the file `key_file`, made afresh.
pub(super) fn write_key(key_file: &Path, key: &str) -> std::io::Result<()> {
    // A key from a run that crashed would make the exclusive create below fail.
    let _ = std::fs::remove_file(key_file);
    let mut file = owner_only_file(key_file)?;
    std::io::Write::write_all(&mut file, key.as_bytes())
}

/// Where a launch keeps its key until it listens: a name of its own beside the socket (each
/// launch, threads in tests too, has its own).
pub(super) fn pending_key(socket: &Path) -> PathBuf {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    socket.with_extension(format!("key-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)))
}

/// Creates `path`, failing if something is already there; on Unix with mode 0600, so other
/// users can't read it (on Windows the per-user scratch folder already keeps them out).
pub(super) fn owner_only_file(path: &Path) -> std::io::Result<std::fs::File> {
    let mut how = std::fs::OpenOptions::new();
    how.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        how.mode(0o600);
    }
    how.open(path)
}

/// The running Quatrelle's key, from beside its socket.
pub(super) fn read_key(socket: &Path) -> std::io::Result<Zeroizing<String>> {
    use std::io::Read;
    // Room for all of it, so it never grows; wiped when dropped.
    let mut key = Zeroizing::new(String::with_capacity(usize::try_from(MAX_KEY).unwrap_or(256)));
    std::fs::File::open(socket.with_extension("key"))?.take(MAX_KEY).read_to_string(&mut key)?;
    let end = key.trim_end().len();
    key.truncate(end);
    let start = key.len() - key.trim_start().len();
    key.drain(..start);
    Ok(key)
}

/// The socket for `data` in this user's private scratch folder.
pub(super) fn socket_path(data: &Path) -> Option<PathBuf> {
    let dir = quatrelle_engine::store::scratch_dir("instance")?;
    Some(dir.join(socket_name(data, &screen())))
}

/// The Windows session (`SESSIONNAME`: `Console`, `RDP-Tcp#3`), or the display on Linux and the
/// BSDs (`WAYLAND_DISPLAY`, else `DISPLAY`): a launch reaches only a window on its own screen.
pub(super) fn screen() -> String {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    if cfg!(windows) {
        var("SESSIONNAME").unwrap_or_default()
    } else if cfg!(target_os = "macos") {
        String::new()
    } else {
        var("WAYLAND_DISPLAY").or_else(|| var("DISPLAY")).unwrap_or_default()
    }
}

/// The socket's file name: the data folder's hash (its path, case folded on Windows and macOS,
/// whose file systems mostly are) and the screen, letters, digits, `-` and `_` only.
pub(super) fn socket_name(data: &Path, screen: &str) -> String {
    let data = std::path::absolute(data).unwrap_or_else(|_| data.to_path_buf());
    let mut key = data.to_string_lossy().trim_end_matches(['/', '\\']).to_string();
    if cfg!(any(windows, target_os = "macos")) {
        key = key.to_lowercase();
    }
    let screen: String = screen.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect();
    let screen: String = screen.get(screen.len().saturating_sub(24)..).unwrap_or_default().to_string();
    let hash = quatrelle_engine::store::fnv64(&key);
    if screen.is_empty() { format!("{hash:016x}.sock") } else { format!("{hash:016x}-{screen}.sock") }
}

/// Held while a launch finds out whether it's the first, so launches started together take
/// turns: the first listens before the next looks. Released by the system however the process
/// ends. Best effort: without it the launch goes on.
pub(super) fn election(socket: &Path) -> Option<std::fs::File> {
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(socket.with_extension("lock")).ok()?;
    let deadline = std::time::Instant::now() + TIMEOUT;
    loop {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Err(e) => {
                log::info!("single instance: no election lock ({e})");
                return None;
            }
        }
    }
}
