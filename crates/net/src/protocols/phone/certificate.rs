// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The certificate Quatrelle shows a telephone exchange, and its key: made here, kept in two files
//! of a folder. The first is loaded on the exchange, which knows the telephone by it; the second
//! never leaves the computer, readable by its owner alone.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use quatrelle_shield::Zeroizing;
use rustls::pki_types::PrivateKeyDer;
use rustls::pki_types::pem::PemObject;

use super::assumed;
use super::tls::Own;

/// The files' names.
pub const CERTIFICATE: &str = "quatrelle-phone.pem";
pub const KEY: &str = "quatrelle-phone.key";
/// The largest of them read.
const FILE_MAX: u64 = 64 * 1024;

/// A certificate made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub certificate: PathBuf,
    pub key: PathBuf,
    /// SHA-256, `AB:CD:…`.
    pub fingerprint: String,
    /// The last moment it is valid, in Unix seconds.
    pub until: i64,
}

/// Make a key and its certificate for `name`, into the folder `out` (made, closed to others, when
/// it isn't there). A file already there is never written over: another telephone may be using it.
pub fn make(name: &str, out: &Path, now: i64) -> Result<Made, String> {
    if !quatrelle_smime::made::is_name(name) {
        return Err("--name must be a name like quatrelle-phone.studio.example: letters, digits, hyphens and dots, 64 characters at most".into());
    }
    let (certificate, key) = (out.join(CERTIFICATE), out.join(KEY));
    for there in [&certificate, &key] {
        if fs::symlink_metadata(there).is_ok() {
            return Err(format!("{} is already there; give another folder, or delete it yourself if nothing uses it", there.display()));
        }
    }
    let mut made = quatrelle_smime::made::self_signed(name, assumed::CERTIFICATE_DAYS, now, &mut rand_core::UnwrapErr(getrandom::SysRng))
        .map_err(|_| "the certificate couldn't be made")?;
    let secret = Zeroizing::new(std::mem::take(&mut made.key));
    let info = quatrelle_smime::cert::info(made.certificate()).map_err(|_| "the certificate couldn't be made")?;
    let public = quatrelle_smime::made::pem(made.certificate()).map_err(|_| "the certificate couldn't be made")?;
    let private = Zeroizing::new(quatrelle_smime::made::key_pem(&secret));
    folder(out).map_err(|e| format!("{}: {}", out.display(), e.kind()))?;
    new_file(&key, private.as_bytes())?;
    if let Err(e) = new_file(&certificate, public.as_bytes()) {
        // This key's own file, made a moment ago: without its certificate it is of no use.
        let _ = fs::remove_file(&key);
        return Err(e);
    }
    Ok(Made { certificate, key, fingerprint: info.fingerprint, until: info.not_after })
}

/// A folder made for its owner alone; one already there is left as it is, as it may hold the
/// person's other files (the key's own file is closed to others wherever it is).
fn folder(at: &Path) -> std::io::Result<()> {
    if at.is_dir() {
        return Ok(());
    }
    let mut how = fs::DirBuilder::new();
    how.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut how, 0o700);
    how.create(at)
}

/// A file its owner alone reads, where there was none.
fn new_file(at: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut how = fs::OpenOptions::new();
    how.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut how, 0o600);
    let wrote = how.open(at).and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()).inspect_err(|_| drop(fs::remove_file(at))));
    wrote.map_err(|e| format!("{}: {}", at.display(), e.kind()))
}

/// What the check needs of a certificate read back.
#[derive(Clone, Debug)]
pub struct Kept {
    pub own: Own,
    pub name: String,
    pub fingerprint: String,
    pub not_before: i64,
    pub not_after: i64,
}

/// The certificate and key of the folder `dir`, as [`make`] leaves them.
pub fn read(dir: &Path) -> Result<Kept, String> {
    let (at, key_at) = (dir.join(CERTIFICATE), dir.join(KEY));
    let unread = |at: &Path| format!("{}: not a file quatrelle-cli phone certificate made", at.display());
    let certificate = rustls::pki_types::CertificateDer::from_pem_slice(&file(&at)?).map_err(|_| unread(&at))?;
    let key = match PrivateKeyDer::from_pem_slice(&file(&key_at)?) {
        Ok(PrivateKeyDer::Pkcs8(k)) => k,
        _ => return Err(unread(&key_at)),
    };
    let info = quatrelle_smime::cert::info(&certificate).map_err(|_| unread(&at))?;
    let own = Own::new(certificate.to_vec(), key.secret_pkcs8_der()).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(Kept { own, name: info.name, fingerprint: info.fingerprint, not_before: info.not_before, not_after: info.not_after })
}

fn file(at: &Path) -> Result<Zeroizing<Vec<u8>>, String> {
    // Room for all of it at once: a buffer that grows leaves copies behind.
    let mut bytes = Zeroizing::new(Vec::with_capacity(FILE_MAX as usize + 1));
    let read = fs::File::open(at).and_then(|f| f.take(FILE_MAX + 1).read_to_end(&mut bytes));
    match read {
        Ok(n) if n as u64 <= FILE_MAX => Ok(bytes),
        Ok(_) => Err(format!("{}: too large", at.display())),
        Err(e) => Err(format!("{}: {}", at.display(), e.kind())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("quatrelle-phone-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_certificate_is_kept_for_its_owner_and_never_written_over() {
        let dir = scratch("made").join("new");
        let made = make("quatrelle-phone.studio.example", &dir, 1_798_100_000).unwrap();
        let kept = read(&dir).unwrap();
        assert_eq!((kept.name.as_str(), &kept.fingerprint, kept.not_after), ("quatrelle-phone.studio.example", &made.fingerprint, made.until));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&dir), mode(&made.key), mode(&made.certificate)), (0o700, 0o600, 0o600));
        }
        let before = fs::read(&made.key).unwrap();
        assert!(make("other.example", &dir, 1_798_100_000).unwrap_err().contains("already there"));
        fs::remove_file(&made.certificate).unwrap();
        assert!(make("other.example", &dir, 1_798_100_000).unwrap_err().contains(KEY));
        assert_eq!(fs::read(&made.key).unwrap(), before);
        assert!(!dir.join(CERTIFICATE).exists(), "nothing is left half made");
        fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn files_that_arent_ours_are_refused_without_a_word_of_them() {
        let dir = scratch("other");
        fs::create_dir_all(&dir).unwrap();
        assert!(read(&dir).is_err());
        fs::write(dir.join(CERTIFICATE), "zq zq").unwrap();
        fs::write(dir.join(KEY), "zq zq").unwrap();
        assert!(!read(&dir).unwrap_err().contains("zq"));
        fs::write(dir.join(CERTIFICATE), vec![b'x'; 70_000]).unwrap();
        assert!(read(&dir).unwrap_err().contains("too large"));
        assert!(make("not a name", &dir, 0).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_key_of_another_certificate_is_refused() {
        let (a, b) = (scratch("a"), scratch("b"));
        make("a.example", &a, 1_798_100_000).unwrap();
        make("b.example", &b, 1_798_100_000).unwrap();
        fs::copy(a.join(KEY), b.join(KEY)).unwrap();
        assert!(read(&b).unwrap_err().contains("can't be used together"));
        fs::remove_dir_all(a).unwrap();
        fs::remove_dir_all(b).unwrap();
    }
}
