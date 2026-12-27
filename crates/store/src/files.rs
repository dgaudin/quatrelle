// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Where the store's files live: on disk, in data files, or in memory; and which of them each
//! path goes to (an online-only account's are held in memory).

use super::*;

/// Where the files live.
#[derive(Clone, Debug)]
pub(super) enum Files {
    Disk,
    /// Each account in one data file (`packed.rs`), the rest on disk.
    #[cfg(not(target_arch = "wasm32"))]
    Packed(Arc<packed::Packs>),
    /// The files, and the paths changed since they were last taken (when that's tracked).
    Memory(Arc<Mutex<BTreeMap<PathBuf, Vec<u8>>>>, Arc<Mutex<Option<std::collections::BTreeSet<PathBuf>>>>),
    /// Memory whose reads or writes of some files fail, as a disk or a data file can
    /// ([`Store::failing`]): what a store error loses is tested with it.
    Failing(Arc<Faults>),
}

/// The files of [`Files::Failing`], and the file-name endings whose reads and writes fail now, and
/// whose removals answer `Ok` but leave them.
#[derive(Debug)]
pub(super) struct Faults {
    pub(super) files: Files,
    pub(super) reads: Mutex<Option<String>>,
    pub(super) writes: Mutex<Option<String>>,
    pub(super) quiet: Mutex<Option<String>>,
    /// The writes and removals still made before the power goes ([`Store::cut_after`]).
    pub(super) left: Mutex<Option<usize>>,
    /// How many times each file name was written, and the bytes ([`Store::written`]).
    pub(super) written: Mutex<BTreeMap<String, (usize, u64)>>,
}

impl Faults {
    /// One write or removal about to be made: refused once the power is gone.
    fn step(&self) -> io::Result<()> {
        match self.left.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_mut() {
            Some(0) => Err(io::Error::other("the power went")),
            Some(left) => {
                *left -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Whether a removal of `p` answers `Ok` and removes nothing, as a data file does when it
    /// can't look whether the file is there ([`Store::fail_quietly`]).
    fn silent(&self, p: &Path) -> bool {
        let rule = self.quiet.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        rule.as_deref().is_some_and(|ends| Faults::named(ends, p))
    }

    /// Whether `p` ends with one of `ends`, separated by `|` (`7.json|7.eml`).
    fn named(ends: &str, p: &Path) -> bool {
        let path = p.to_string_lossy().replace('\\', "/");
        ends.split('|').any(|end| path.ends_with(end))
    }

    /// An error when `rule` names how `p` ends: never "not found", which the store reads as an
    /// empty file. A rule starting with `!` is a damaged file (invalid data), not a failing disk.
    /// Several endings are separated by `|`.
    fn check(rule: &Mutex<Option<String>>, p: &Path) -> io::Result<()> {
        let rule = rule.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(rule) = rule.as_deref() else { return Ok(()) };
        let (damaged, end) = match rule.strip_prefix('!') {
            Some(end) => (true, end),
            None => (false, rule),
        };
        if !Faults::named(end, p) {
            return Ok(());
        }
        Err(if damaged { io::Error::new(io::ErrorKind::InvalidData, "damaged on purpose") } else { io::Error::other("failed on purpose") })
    }
}

fn not_found() -> io::Error {
    io::Error::from(io::ErrorKind::NotFound)
}

/// What a file read within a cap says when it's longer ([`Files::read_within`]).
pub(crate) fn too_large() -> io::Error {
    io::Error::new(io::ErrorKind::FileTooLarge, "a file past its cap")
}

/// A file on disk, at most `max` bytes: never more read than `max` and a byte.
/// `fs::read`, looked for again with no rename under way here when it says "not found": on
/// Windows a file being replaced is nowhere for a moment, and that read was taken for an empty
/// file (the changes waiting, the accounts, read as none). A file really missing stays not found.
pub(crate) fn read_settled(p: &Path) -> io::Result<Vec<u8>> {
    match fs::read(p) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => crate::atomic::with_none_renaming(|| fs::read(p)),
        read => read,
    }
}

/// `read_settled`, at most `max` bytes.
pub(crate) fn read_disk_within_settled(p: &Path, max: u64) -> io::Result<Vec<u8>> {
    match read_disk_within(p, max) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => crate::atomic::with_none_renaming(|| read_disk_within(p, max)),
        read => read,
    }
}

pub(crate) fn read_disk_within(p: &Path, max: u64) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::new();
    fs::File::open(p)?.take(max.saturating_add(1)).read_to_end(&mut out)?;
    if out.len() as u64 > max { Err(too_large()) } else { Ok(out) }
}

/// The paths at or under `dir` in memory, from where they start in the map (paths sort by
/// component, so everything under a folder is together): an online-only account's listing doesn't
/// pass over every other file.
fn under<'a>(m: &'a BTreeMap<PathBuf, Vec<u8>>, dir: &'a Path) -> impl Iterator<Item = &'a PathBuf> + 'a {
    use std::ops::Bound;
    m.range::<Path, _>((Bound::Included(dir), Bound::Unbounded)).map(|(k, _)| k).take_while(move |k| k.starts_with(dir))
}

impl Files {
    pub(super) fn with<T>(m: &Arc<Mutex<BTreeMap<PathBuf, Vec<u8>>>>, f: impl FnOnce(&mut BTreeMap<PathBuf, Vec<u8>>) -> T) -> T {
        let mut g = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&mut g)
    }

    /// Note changed paths, when changes are tracked.
    fn mark<'a>(&self, paths: impl IntoIterator<Item = &'a Path>) {
        if let Files::Memory(_, changed) = self {
            let mut g = changed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(set) = g.as_mut() {
                set.extend(paths.into_iter().map(Path::to_path_buf));
            }
        }
    }

    pub(super) fn read(&self, p: &Path) -> io::Result<Vec<u8>> {
        match self {
            Files::Disk => read_settled(p),
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => x.read(p),
            Files::Memory(m, _) => Files::with(m, |m| m.get(p).cloned().ok_or_else(not_found)),
            Files::Failing(f) => {
                Faults::check(&f.reads, p)?;
                f.files.read(p)
            }
        }
    }

    /// [`Files::read`], at most `max` bytes: a longer file is refused as it is read
    /// ([`too_large`]), never held past `max` and a byte.
    pub(super) fn read_within(&self, p: &Path, max: u64) -> io::Result<Vec<u8>> {
        match self {
            Files::Disk => read_disk_within_settled(p, max),
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => x.read_within(p, max),
            Files::Memory(m, _) => Files::with(m, |m| match m.get(p) {
                Some(b) if b.len() as u64 > max => Err(too_large()),
                Some(b) => Ok(b.clone()),
                None => Err(not_found()),
            }),
            Files::Failing(f) => {
                Faults::check(&f.reads, p)?;
                f.files.read_within(p, max)
            }
        }
    }

    pub(super) fn write(&self, p: &Path, bytes: &[u8]) -> Result<()> {
        match self {
            Files::Disk => write_atomic(p, bytes),
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => x.write(p, bytes),
            Files::Memory(m, _) => {
                Files::with(m, |m| m.insert(p.to_path_buf(), bytes.to_vec()));
                self.mark([p]);
                Ok(())
            }
            Files::Failing(f) => {
                Faults::check(&f.writes, p).map_err(io_err(p))?;
                f.step().map_err(io_err(p))?;
                f.files.write(p, bytes)?;
                let mut written = f.written.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let of = written.entry(p.file_name().unwrap_or_default().to_string_lossy().into_owned()).or_default();
                *of = (of.0.saturating_add(1), of.1.saturating_add(bytes.len() as u64));
                Ok(())
            }
        }
    }

    /// Many files at once (importing a data file: desktop only).
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn write_many(&self, items: &[(PathBuf, Vec<u8>)]) -> Result<()> {
        match self {
            Files::Packed(x) => x.write_many(items),
            _ => {
                for (p, bytes) in items {
                    self.write(p, bytes)?;
                }
                Ok(())
            }
        }
    }

    pub(super) fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        match self {
            Files::Disk => atomic::rename(from, to),
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => x.rename(from, to),
            Files::Memory(m, _) => {
                let moved = Files::with(m, |m| {
                    let moving: Vec<PathBuf> = m.keys().filter(|k| k.starts_with(from)).cloned().collect();
                    let mut moved = Vec::new();
                    for k in moving {
                        if let (Some(v), Ok(rest)) = (m.remove(&k), k.strip_prefix(from)) {
                            let new = if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) };
                            m.insert(new.clone(), v);
                            moved.extend([k, new]);
                        }
                    }
                    moved
                });
                if moved.is_empty() {
                    return Err(not_found());
                }
                self.mark(moved.iter().map(PathBuf::as_path));
                Ok(())
            }
            Files::Failing(f) => {
                Faults::check(&f.writes, from)?;
                Faults::check(&f.writes, to)?;
                f.step()?;
                f.files.rename(from, to)
            }
        }
    }

    pub(super) fn remove_file(&self, p: &Path) -> io::Result<()> {
        match self {
            Files::Disk => fs::remove_file(p),
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => x.remove_file(p),
            Files::Memory(m, _) => {
                Files::with(m, |m| m.remove(p).map(|_| ()).ok_or_else(not_found))?;
                self.mark([p]);
                Ok(())
            }
            Files::Failing(f) => {
                Faults::check(&f.writes, p)?;
                if f.silent(p) {
                    return Ok(());
                }
                f.step()?;
                f.files.remove_file(p)
            }
        }
    }

    /// Many files at once, those not there passed over; every one is tried, the first refusal said.
    pub(super) fn remove_many(&self, paths: &[PathBuf]) -> io::Result<()> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => x.remove_many(paths),
            _ => {
                let mut said = Ok(());
                for p in paths {
                    if let Err(e) = self.remove_file(p)
                        && e.kind() != io::ErrorKind::NotFound
                        && said.is_ok()
                    {
                        said = Err(e);
                    }
                }
                said
            }
        }
    }

    pub(super) fn remove_dir_all(&self, p: &Path) -> io::Result<()> {
        match self {
            Files::Disk => fs::remove_dir_all(p),
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => x.remove_dir_all(p),
            Files::Memory(m, _) => {
                let gone: Vec<PathBuf> = Files::with(m, |m| {
                    let gone: Vec<PathBuf> = m.keys().filter(|k| k.starts_with(p)).cloned().collect();
                    for k in &gone {
                        m.remove(k);
                    }
                    gone
                });
                if gone.is_empty() {
                    return Err(not_found());
                }
                self.mark(gone.iter().map(PathBuf::as_path));
                Ok(())
            }
            Files::Failing(f) => {
                Faults::check(&f.writes, p)?;
                if f.silent(p) {
                    return Ok(());
                }
                f.step()?;
                f.files.remove_dir_all(p)
            }
        }
    }

    pub(super) fn is_file(&self, p: &Path) -> bool {
        match self {
            Files::Disk => p.is_file(),
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => x.is_file(p),
            Files::Memory(m, _) => Files::with(m, |m| m.contains_key(p)),
            Files::Failing(f) => f.files.is_file(p),
        }
    }

    pub(super) fn exists(&self, p: &Path) -> bool {
        match self {
            Files::Disk => p.exists(),
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => x.exists(p),
            Files::Memory(m, _) => Files::with(m, |m| under(m, p).next().is_some()),
            Files::Failing(f) => f.files.exists(p),
        }
    }

    /// The files directly in a folder, by name.
    pub(super) fn list(&self, dir: &Path) -> Vec<(String, PathBuf)> {
        self.try_list(dir).unwrap_or_default()
    }

    /// [`Files::list`], saying when the folder couldn't be listed (a folder that isn't there is
    /// empty).
    pub(super) fn try_list(&self, dir: &Path) -> io::Result<Vec<(String, PathBuf)>> {
        self.try_list_at_most(dir, usize::MAX)
    }

    /// [`Files::try_list`], `max` names at most: the listing stops there.
    pub(super) fn try_list_at_most(&self, dir: &Path, max: usize) -> io::Result<Vec<(String, PathBuf)>> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => x.try_list(dir, max),
            Files::Disk => {
                let rd = match fs::read_dir(dir) {
                    Ok(rd) => rd,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
                    Err(e) => return Err(e),
                };
                Ok(rd
                    .filter_map(|e| e.ok())
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                    .filter_map(|e| Some((e.file_name().to_str()?.to_string(), e.path())))
                    .take(max)
                    .collect())
            }
            Files::Memory(m, _) => Ok(Files::with(m, |m| {
                under(m, dir)
                    .filter(|k| k.parent() == Some(dir))
                    .filter_map(|k| Some((k.file_name()?.to_str()?.to_string(), k.clone())))
                    .take(max)
                    .collect()
            })),
            Files::Failing(f) => {
                Faults::check(&f.reads, dir)?;
                f.files.try_list_at_most(dir, max)
            }
        }
    }

    /// Every file under a folder, down to eight levels. A folder or file that can't be read, or a
    /// folder below that, is an error (one that isn't there is nothing), never a shorter list.
    pub(super) fn walk(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        fn disk(p: &Path, depth: usize, out: &mut Vec<PathBuf>) -> io::Result<()> {
            let rd = match fs::read_dir(p) {
                Ok(rd) => rd,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(e),
            };
            for e in rd {
                let e = e?;
                match e.file_type()? {
                    // Deeper than the walk goes: said, not skipped (it would be removed unread).
                    t if t.is_dir() && depth >= 8 => return Err(io::Error::other("folders nested too deep")),
                    t if t.is_dir() => disk(&e.path(), depth + 1, out)?,
                    t if t.is_file() => out.push(e.path()),
                    _ => {}
                }
            }
            Ok(())
        }
        match self {
            Files::Disk => {
                let mut out = Vec::new();
                disk(dir, 0, &mut out)?;
                Ok(out)
            }
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => x.walk(dir),
            Files::Memory(m, _) => Ok(Files::with(m, |m| under(m, dir).cloned().collect())),
            Files::Failing(f) => {
                Faults::check(&f.reads, dir)?;
                f.files.walk(dir)
            }
        }
    }

    /// Bytes under a folder.
    pub(super) fn size(&self, dir: &Path) -> u64 {
        fn walk(p: &Path, depth: usize) -> u64 {
            let Ok(rd) = fs::read_dir(p) else { return 0 };
            rd.filter_map(|e| e.ok())
                .map(|e| match e.file_type() {
                    Ok(t) if t.is_dir() && depth < 8 => walk(&e.path(), depth + 1),
                    Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
                    _ => 0,
                })
                .fold(0u64, u64::saturating_add)
        }
        match self {
            Files::Disk => walk(dir, 0),
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => x.size(dir).unwrap_or_else(|| walk(dir, 0)),
            Files::Memory(m, _) => {
                Files::with(m, |m| m.iter().filter(|(k, _)| k.starts_with(dir)).map(|(_, v)| v.len() as u64).fold(0u64, u64::saturating_add))
            }
            Files::Failing(f) => f.files.size(dir),
        }
    }
}

/// Where each path goes: an account kept online only ([`Store::set_online_only`]) in memory, and
/// so the folders never kept here (an Exchange online archive's, [`Store::save_folders`]);
/// everything else in the store's own files.
#[derive(Clone, Debug)]
pub(super) struct Routed {
    pub(super) root: PathBuf,
    pub(super) main: Files,
    /// The online-only accounts' files: never written anywhere.
    pub(super) held: Files,
    /// Those accounts (their folder names, `safe_segment`).
    pub(super) online: Arc<Mutex<std::collections::BTreeSet<String>>>,
    /// The folders never written anywhere, by account (its folder name) and folder (its
    /// directory's name): an online archive's.
    pub(super) held_folders: Arc<Mutex<std::collections::BTreeMap<String, std::collections::BTreeSet<String>>>>,
    /// Nothing is written, renamed or removed through these ([`Store::reading`]).
    pub(super) reading: bool,
}

impl Routed {
    pub(super) fn new(root: &Path, main: Files) -> Routed {
        Routed {
            root: root.to_path_buf(),
            main,
            held: Files::Memory(Arc::default(), Arc::default()),
            online: Arc::default(),
            held_folders: Arc::default(),
            reading: false,
        }
    }

    /// Refused when these files are only read ([`Store::reading`]).
    pub(super) fn may_change(&self) -> io::Result<()> {
        if self.reading { Err(io::Error::new(io::ErrorKind::PermissionDenied, "this copy of the cache only reads")) } else { Ok(()) }
    }

    pub(super) fn held_folders(&self) -> std::sync::MutexGuard<'_, std::collections::BTreeMap<String, std::collections::BTreeSet<String>>> {
        self.held_folders.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether a path is inside a folder never written anywhere.
    pub(super) fn in_held_folder(&self, p: &Path) -> bool {
        let Ok(rel) = p.strip_prefix(&self.root) else { return false };
        let mut parts = rel.iter().map(|s| s.to_str());
        let (Some(Some(account)), Some(Some(folder))) = (parts.next(), parts.next()) else { return false };
        self.held_folders().get(account).is_some_and(|dirs| dirs.contains(folder))
    }

    pub(super) fn online(&self) -> std::sync::MutexGuard<'_, std::collections::BTreeSet<String>> {
        self.online.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The files a path is in: an online-only account's are held in memory, and a folder's
    /// never written anywhere.
    fn at(&self, p: &Path) -> &Files {
        let account = p.strip_prefix(&self.root).ok().and_then(|r| r.iter().next()).and_then(|a| a.to_str());
        match account {
            Some(a) if self.online().contains(a) => &self.held,
            Some(_) if self.in_held_folder(p) => &self.held,
            _ => &self.main,
        }
    }

    /// The folder `dir` made when its files are a disk's, and open to its owner only.
    pub(super) fn private_dir(&self, dir: &Path) -> Result<()> {
        self.may_change().map_err(io_err(dir))?;
        if matches!(self.at(dir), Files::Disk) { atomic::private_dir(dir) } else { Ok(()) }
    }

    pub(super) fn read(&self, p: &Path) -> io::Result<Vec<u8>> {
        self.at(p).read(p)
    }

    pub(super) fn read_within(&self, p: &Path, max: u64) -> io::Result<Vec<u8>> {
        self.at(p).read_within(p, max)
    }

    pub(super) fn write(&self, p: &Path, bytes: &[u8]) -> Result<()> {
        self.may_change().map_err(io_err(p))?;
        self.at(p).write(p, bytes)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn write_many(&self, items: &[(PathBuf, Vec<u8>)]) -> Result<()> {
        self.may_change().map_err(io_err(&self.root))?;
        let (held, main): (Vec<_>, Vec<_>) = items.iter().cloned().partition(|(p, _)| std::ptr::eq(self.at(p), &self.held));
        if !held.is_empty() {
            self.held.write_many(&held)?;
        }
        if main.is_empty() { Ok(()) } else { self.main.write_many(&main) }
    }

    pub(super) fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.may_change()?;
        self.at(from).rename(from, to)
    }

    pub(super) fn remove_file(&self, p: &Path) -> io::Result<()> {
        self.may_change()?;
        self.at(p).remove_file(p)
    }

    /// [`Files::remove_many`], each file where it's kept.
    pub(super) fn remove_many(&self, paths: &[PathBuf]) -> io::Result<()> {
        self.may_change()?;
        let (held, main): (Vec<_>, Vec<_>) = paths.iter().cloned().partition(|p| std::ptr::eq(self.at(p), &self.held));
        let held = if held.is_empty() { Ok(()) } else { self.held.remove_many(&held) };
        let main = if main.is_empty() { Ok(()) } else { self.main.remove_many(&main) };
        held.and(main)
    }

    pub(super) fn remove_dir_all(&self, p: &Path) -> io::Result<()> {
        self.may_change()?;
        self.at(p).remove_dir_all(p)
    }

    pub(super) fn is_file(&self, p: &Path) -> bool {
        self.at(p).is_file(p)
    }

    pub(super) fn exists(&self, p: &Path) -> bool {
        self.at(p).exists(p)
    }

    pub(super) fn list(&self, dir: &Path) -> Vec<(String, PathBuf)> {
        self.at(dir).list(dir)
    }

    pub(super) fn try_list(&self, dir: &Path) -> io::Result<Vec<(String, PathBuf)>> {
        self.at(dir).try_list(dir)
    }

    pub(super) fn try_list_at_most(&self, dir: &Path, max: usize) -> io::Result<Vec<(String, PathBuf)>> {
        self.at(dir).try_list_at_most(dir, max)
    }

    pub(super) fn size(&self, dir: &Path) -> u64 {
        self.at(dir).size(dir)
    }
}
