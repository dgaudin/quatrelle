// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The pool's OpenPGP: the account's keys in the keychain (the in-memory one here), never in
//! Quatrelle's files; mail decrypted in memory; a keychain that can't keep anything makes nothing.

use super::*;

#[cfg(target_os = "linux")]
mod secrets;

/// When GnuPG's test keys are valid.
const NOW: i64 = 1_800_000_000;

fn testdata(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../pgp/testdata").join(name)).unwrap()
}

fn account(id: &str) -> AccountConfig {
    AccountConfig { id: id.into(), email: format!("{id}@posteo.example"), ..Default::default() }
}

fn ana() -> pgp::Unlocked {
    pgp::read_secret_key(&testdata("ana-secret.asc"), "secret").unwrap()
}

/// The pool's events until one `done` says it's the answer (ten seconds at most).
pub(crate) fn answer(p: &Pool, done: impl Fn(&Event) -> bool) -> Event {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        if let Some(e) = p.wait(Duration::from_millis(100))
            && done(&e)
        {
            return e;
        }
    }
    panic!("no answer from the pool")
}

/// Every file under `dir`, read.
fn files_under(dir: &std::path::Path) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(files_under(&p));
        } else if let Ok(b) = std::fs::read(&p) {
            out.push(b);
        }
    }
    out
}

/// Whether some 16 bytes of `secret` that its public part doesn't have are in `hay`.
fn holds_secret(hay: &[u8], secret: &[u8], public: &[u8]) -> bool {
    secret.windows(16).filter(|w| !public.windows(16).any(|p| p == *w)).any(|w| hay.windows(16).any(|h| h == w))
}

/// A keychain that can't be reached: nothing it keeps, nothing it gives.
struct NoKeychain;

impl Credentials for NoKeychain {
    fn get(&self, _: &AccountConfig) -> Option<quatrelle_model::job::Zeroizing<String>> {
        None
    }
    fn set(&self, _: &AccountConfig, _: &str) -> std::result::Result<(), String> {
        Err("locked".into())
    }
    fn delete(&self, _: &AccountConfig) {}
    fn get_smtp(&self, _: &AccountConfig) -> Option<quatrelle_model::job::Zeroizing<String>> {
        None
    }
    fn set_smtp(&self, _: &AccountConfig, _: &str) -> std::result::Result<(), String> {
        Err("locked".into())
    }
    fn delete_smtp(&self, _: &AccountConfig) {}
    fn set_secret(&self, _: &AccountConfig, _: &str, _: &str) -> std::result::Result<(), String> {
        Err("the collection is locked".into())
    }
}

/// A keychain that keeps everything but the entry named `refused`.
#[derive(Default)]
struct Refusing {
    held: MemoryCredentials,
    refused: String,
}

impl Credentials for Refusing {
    fn get(&self, a: &AccountConfig) -> Option<quatrelle_model::job::Zeroizing<String>> {
        self.held.get(a)
    }
    fn set(&self, a: &AccountConfig, p: &str) -> std::result::Result<(), String> {
        self.held.set(a, p)
    }
    fn delete(&self, a: &AccountConfig) {
        self.held.delete(a)
    }
    fn get_smtp(&self, a: &AccountConfig) -> Option<quatrelle_model::job::Zeroizing<String>> {
        self.held.get_smtp(a)
    }
    fn set_smtp(&self, a: &AccountConfig, p: &str) -> std::result::Result<(), String> {
        self.held.set_smtp(a, p)
    }
    fn delete_smtp(&self, a: &AccountConfig) {
        self.held.delete_smtp(a)
    }
    fn get_secret(&self, a: &AccountConfig, what: &str) -> Option<quatrelle_model::job::Zeroizing<String>> {
        self.held.get_secret(a, what)
    }
    fn set_secret(&self, a: &AccountConfig, what: &str, secret: &str) -> std::result::Result<(), String> {
        if what == self.refused { Err("refused".into()) } else { self.held.set_secret(a, what, secret) }
    }
    fn delete_secret(&self, a: &AccountConfig, what: &str) {
        self.held.delete_secret(a, what)
    }
}

/// A key made for the account: its secret part in one keychain entry of its own (listed in the
/// account's `pgp` entry), its public part to the engine, nothing of the secret in Quatrelle's
/// files.
#[test]
fn a_key_made_goes_to_the_keychain_and_its_public_part_to_the_engine() {
    let store = crate::fake::tests_store("pgp-make");
    let creds = Arc::new(MemoryCredentials::default());
    let mut p = Pool::new(store.clone(), creds.clone());
    let a = account("riley");
    let work = PgpWork::Make { name: "Riley Moreno".into(), email: "riley@studio.example".into(), now: NOW };
    p.submit(Job::Pgp { account: a.clone(), work });
    let Event::PgpKeys { account: id, keys, changed, error } = answer(&p, |e| matches!(e, Event::PgpKeys { .. })) else { panic!("another answer") };
    assert_eq!((id.as_str(), error), ("riley", None));
    assert_eq!(keys.len(), 1);
    let info = pgp::info(&keys[0]).unwrap();
    assert_eq!(info.emails, ["riley@studio.example"]);
    assert_eq!(info.expires, Some(NOW + 94_608_000));
    assert_eq!(changed, Some(PgpChange::Made { fingerprint: info.fingerprint.clone() }));
    // One entry for the key, named by its fingerprint, and the list of the account's keys.
    assert_eq!(list(creds.as_ref(), &a), std::slice::from_ref(&info.fingerprint));
    let name = format!("pgp.{}", info.fingerprint.to_lowercase());
    let kept = super::unhex_secret(&creds.get_secret(&a, &name).unwrap()).unwrap();
    let key = pgp::read_secret_key(&kept, "").unwrap();
    assert_eq!(key.public, keys[0], "the engine's public part is the keychain's key's");
    // The engine is given the public part only; the store's files hold nothing of the secret.
    assert!(!holds_secret(&keys[0], &kept, &key.public));
    std::fs::write(store.root().join("probe.json"), b"{}").unwrap();
    let files = files_under(store.root());
    assert!(!files.is_empty(), "the probe at least");
    for f in &files {
        assert!(!holds_secret(f, &kept, &key.public), "a secret byte in Quatrelle's files");
        assert!(!String::from_utf8_lossy(f).contains(&super::hex_secret(&kept)[..64]));
    }
    // The secret part is no secret byte smaller for the probe: the check would find it.
    assert!(holds_secret(&kept, &kept, &key.public));
}

/// Review focus 3: the keychain can't be reached (GNOME's keyring locked): making a key says so
/// in Quatrelle's words, and nothing is kept, not half a key.
#[test]
fn a_missing_keychain_makes_nothing() {
    let store = crate::fake::tests_store("pgp-no-keychain");
    let mut p = Pool::new(store, Arc::new(NoKeychain));
    let a = account("riley");
    p.submit(Job::Pgp { account: a.clone(), work: PgpWork::Make { name: "Riley".into(), email: "riley@studio.example".into(), now: NOW } });
    let Event::PgpKeys { keys, changed, error, .. } = answer(&p, |e| matches!(e, Event::PgpKeys { .. })) else { panic!("another answer") };
    let e = error.expect("an error");
    assert!(e.starts_with(NO_KEYCHAIN), "{e}");
    assert!(e.contains("the collection is locked"), "and what the system said: {e}");
    assert!(keys.is_empty() && changed.is_none(), "no public key kept");
    // Importing says the same, never that the key or passphrase is wrong.
    let file = Private(testdata("ana-secret.asc"));
    p.submit(Job::Pgp { account: a.clone(), work: PgpWork::Import { file, passphrase: Secret::from("secret") } });
    let Event::PgpKeys { error, keys, .. } = answer(&p, |e| matches!(e, Event::PgpKeys { .. })) else { panic!("another answer") };
    assert!(error.unwrap().starts_with(NO_KEYCHAIN) && keys.is_empty());
    // Decrypting with the keychain locked: the keychain, not a wrong key.
    let sealed = pgp::encrypt(b"x", &[&ana().public], None, NOW, &mut rand_core::UnwrapErr(getrandom::SysRng)).unwrap();
    let e = decrypt(&NoKeychain, &a, sealed.as_bytes(), false, "", &[]).unwrap_err();
    assert!(e.starts_with(NO_KEYCHAIN), "{e}");
    // The key's entry kept but its listing refused: the entry goes too.
    let creds = Refusing { refused: LIST.into(), ..Default::default() };
    let ana = ana();
    assert!(take(&creds, &a, &ana).unwrap_err().starts_with(NO_KEYCHAIN));
    assert!(creds.get_secret(&a, &entry(&ana.info.fingerprint)).is_none(), "nothing half-made");
    assert!(list(&creds, &a).is_empty());
}

/// Upstream's, through the keychain: a key imported (its passphrase never kept), mail encrypted
/// and signed to it decrypted with what the keychain has, its signature checked; the plain text
/// never reaches a file. A second key takes over, the first still decrypts; all forgotten,
/// nothing is left.
#[test]
fn encrypted_mail_is_decrypted_in_memory_only() {
    let store = crate::fake::tests_store("pgp-decrypt");
    let creds = Arc::new(MemoryCredentials::default());
    let mut p = Pool::new(store.clone(), creds.clone());
    let a = account("ana");
    p.submit(Job::Pgp {
        account: a.clone(),
        work: PgpWork::Import { file: Private(testdata("ana-secret.asc")), passphrase: Secret::from("secret") },
    });
    let Event::PgpKeys { keys, changed, error, .. } = answer(&p, |e| matches!(e, Event::PgpKeys { .. })) else { panic!("another answer") };
    let ana = ana();
    assert_eq!(error, None);
    assert_eq!(changed, Some(PgpChange::Imported { fingerprint: ana.info.fingerprint.clone() }));
    assert_eq!(keys, std::slice::from_ref(&ana.public));
    let kept = creds.get_secret(&a, &entry(&ana.info.fingerprint)).unwrap();
    assert!(!kept.contains("secret") && super::unhex_secret(&kept).is_some());
    let entity = b"Content-Type: text/plain; charset=utf-8\r\n\r\nThe plan for Tuesday\r\n";
    let sealed = pgp::encrypt(entity, &[&ana.public], Some(&ana.secret), NOW, &mut rand_core::UnwrapErr(getrandom::SysRng)).unwrap();
    let work = PgpWork::Decrypt {
        key: MessageKey::default(),
        data: sealed.clone().into_bytes(),
        inline: false,
        charset: String::new(),
        verify_with: vec![ana.public.clone()],
        ask: 11,
    };
    p.submit(Job::Pgp { account: a.clone(), work });
    let Event::PgpDecrypted { content, signature, error, ask, .. } = answer(&p, |e| matches!(e, Event::PgpDecrypted { .. })) else {
        panic!("another answer")
    };
    assert_eq!((error, ask), (None, 11), "given back with its asking's number");
    assert_eq!(content.unwrap().0, entity);
    assert!(matches!(signature, Some(PgpSignature::Good { key: 0, .. })), "{signature:?}");
    for f in files_under(store.root()) {
        assert!(!String::from_utf8_lossy(&f).contains("The plan for Tuesday"), "decrypted text in a file");
    }
    // A second key takes over; the first still decrypts. Forgotten, nothing is left.
    let mut second = ana.clone();
    second.info.fingerprint = "00".repeat(20);
    take(creds.as_ref(), &a, &second).unwrap();
    assert_eq!(list(creds.as_ref(), &a).len(), 2);
    assert!(decrypt(creds.as_ref(), &a, sealed.as_bytes(), false, "", &[]).is_ok(), "the older key is tried too");
    use_key(creds.as_ref(), &a, &ana.info.fingerprint).unwrap();
    assert_eq!(list(creds.as_ref(), &a)[0], ana.info.fingerprint);
    forget_all(creds.as_ref(), &a);
    assert!(list(creds.as_ref(), &a).is_empty() && creds.get_secret(&a, &entry(&ana.info.fingerprint)).is_none());
    assert!(creds.get_secret(&a, &entry(&second.info.fingerprint)).is_none() && creds.get_secret(&a, LIST).is_none());
    assert!(decrypt(creds.as_ref(), &a, sealed.as_bytes(), false, "", &[]).is_err());
}

/// Mail GnuPG encrypted to Bo alone: Ana's keychain says to which key it went.
#[test]
fn mail_for_someone_else_says_so() {
    let creds = MemoryCredentials::default();
    let a = account("ana");
    take(&creds, &a, &ana()).unwrap();
    let e = decrypt(&creds, &a, &testdata("to-bo.asc"), false, "", &[]).unwrap_err();
    assert!(e.contains("encrypted to a key Quatrelle doesn't have ("), "{e}");
    // GnuPG's own signed and encrypted mail to Ana, read as inline PGP: a text, Bo's signature good.
    let bo = pgp::public_keys(&testdata("bo.asc")).unwrap();
    let (entity, signature, keys) = decrypt(&creds, &a, &testdata("to-ana-signed.asc"), true, "iso-8859-1", &bo).unwrap();
    assert!(entity.starts_with(b"Content-Type: text/plain; charset=utf-8\r\n"));
    assert!(matches!(signature, Some(PgpSignature::Good { key: 0, .. })));
    assert!(keys.is_empty());
}

/// Keys attached inside an encrypted message come back with what it held (found on the pool's
/// thread, not the window's), a few at most; what isn't a key is left out.
#[test]
fn keys_attached_inside_come_back_with_the_message() {
    let creds = MemoryCredentials::default();
    let a = account("ana");
    let ana = ana();
    take(&creds, &a, &ana).unwrap();
    let bo = pgp::public_keys(&testdata("bo.asc")).unwrap().remove(0);
    let armored = pgp::armored_public(&bo).unwrap().replace('\n', "\r\n");
    let mut entity = String::from("Content-Type: multipart/mixed; boundary=\"in\"\r\n\r\n--in\r\nContent-Type: text/plain\r\n\r\nKeys.\r\n");
    for _ in 0..6 {
        entity.push_str(&format!("--in\r\nContent-Type: application/pgp-keys; name=\"bo.asc\"\r\n\r\n{armored}\r\n"));
    }
    entity.push_str("--in\r\nContent-Type: application/pgp-keys; name=\"junk.asc\"\r\n\r\nnot a key\r\n--in--\r\n");
    let sealed = pgp::encrypt(entity.as_bytes(), &[&ana.public], None, NOW, &mut rand_core::UnwrapErr(getrandom::SysRng)).unwrap();
    let (opened, _, keys) = decrypt(&creds, &a, sealed.as_bytes(), false, "", &[]).unwrap();
    assert_eq!(opened, entity.as_bytes());
    assert_eq!(keys.len(), 4, "a few at most");
    assert!(keys.iter().all(|k| *k == bo));
}

#[test]
fn at_most_so_many_keys() {
    let creds = MemoryCredentials::default();
    let a = account("ana");
    let ana = ana();
    for n in 0..KEYS_MAX {
        let mut k = ana.clone();
        k.info.fingerprint = format!("{n:040X}");
        take(&creds, &a, &k).unwrap();
    }
    let mut one_more = ana.clone();
    one_more.info.fingerprint = "F".repeat(40);
    assert!(take(&creds, &a, &one_more).unwrap_err().contains("at most"));
    // The same one again isn't one more.
    let mut again = ana;
    again.info.fingerprint = format!("{:040X}", 3);
    take(&creds, &a, &again).unwrap();
}

/// A key made here, extended (same fingerprint, three years from the day), then backed up to a
/// file that opens with its passphrase only.
#[test]
fn a_key_is_extended_and_backed_up() {
    let store = crate::fake::tests_store("pgp-extend");
    let creds = Arc::new(MemoryCredentials::default());
    let mut p = Pool::new(store.clone(), creds.clone());
    let a = account("riley");
    p.submit(Job::Pgp { account: a.clone(), work: PgpWork::Make { name: "Riley".into(), email: "riley@studio.example".into(), now: NOW } });
    let Event::PgpKeys { keys, .. } = answer(&p, |e| matches!(e, Event::PgpKeys { .. })) else { panic!("another answer") };
    let fp = pgp::info(&keys[0]).unwrap().fingerprint;
    let later = NOW + 1000 * 86_400;
    p.submit(Job::Pgp { account: a.clone(), work: PgpWork::Extend { fingerprint: fp.to_lowercase(), now: later } });
    let Event::PgpKeys { keys, changed, error, .. } = answer(&p, |e| matches!(e, Event::PgpKeys { .. })) else { panic!("another answer") };
    assert_eq!((error, changed), (None, Some(PgpChange::Extended { fingerprint: fp.clone() })));
    let info = pgp::info(&keys[0]).unwrap();
    assert_eq!((info.fingerprint.as_str(), info.expires), (fp.as_str(), Some(later + 94_608_000)));
    assert_eq!(list(creds.as_ref(), &a).len(), 1, "the same key, not another");
    // Backed up: the file opens with the passphrase, and is the extended key.
    let path = store.root().join("riley.asc");
    let backup = |pass: &str| PgpWork::Backup { fingerprint: fp.clone(), passphrase: Secret::from(pass), path: path.display().to_string() };
    p.submit(Job::Pgp { account: a.clone(), work: backup("correct horse") });
    let done = answer(&p, |e| matches!(e, Event::PgpBackedUp { .. }));
    assert_eq!(done, Event::PgpBackedUp { account: "riley".into(), fingerprint: fp.clone(), error: None });
    let file = std::fs::read(&path).unwrap();
    assert!(file.starts_with(b"-----BEGIN PGP PRIVATE KEY BLOCK-----"));
    let back = pgp::read_secret_key(&file, "correct horse").unwrap();
    assert_eq!((back.info.fingerprint.as_str(), back.info.expires), (fp.as_str(), Some(later + 94_608_000)));
    assert!(pgp::read_secret_key(&file, "wrong").is_err());
    // No passphrase, no key, nowhere to write: said, nothing written.
    std::fs::remove_file(&path).unwrap();
    p.submit(Job::Pgp { account: a.clone(), work: backup("") });
    let Event::PgpBackedUp { error, .. } = answer(&p, |e| matches!(e, Event::PgpBackedUp { .. })) else { panic!("another answer") };
    assert!(error.is_some() && !path.exists());
    p.submit(Job::Pgp {
        account: a.clone(),
        work: PgpWork::Backup { fingerprint: "AB".repeat(20), passphrase: Secret::from("pw"), path: path.display().to_string() },
    });
    let Event::PgpBackedUp { error, .. } = answer(&p, |e| matches!(e, Event::PgpBackedUp { .. })) else { panic!("another answer") };
    assert!(error.is_some() && !path.exists());
    // A folder where the file would go.
    let nowhere = store.root().display().to_string();
    p.submit(Job::Pgp { account: a, work: PgpWork::Backup { fingerprint: fp, passphrase: Secret::from("pw"), path: nowhere } });
    let Event::PgpBackedUp { error, .. } = answer(&p, |e| matches!(e, Event::PgpBackedUp { .. })) else { panic!("another answer") };
    assert!(error.is_some());
}

/// An account removed: its keys' secret parts go from the keychain with it.
#[test]
fn removing_an_account_takes_its_keys_from_the_keychain() {
    let store = crate::fake::tests_store("pgp-remove");
    let creds = Arc::new(MemoryCredentials::default());
    let mut p = Pool::new(store, creds.clone());
    let a = account("ana");
    take(creds.as_ref(), &a, &ana()).unwrap();
    p.configs.insert(a.id.clone(), a.clone());
    p.submit(Job::Remove { account: a.id.clone() });
    assert!(list(creds.as_ref(), &a).is_empty());
    assert!(creds.get_secret(&a, &entry(&ana().info.fingerprint)).is_none(), "no orphan secret");
}

/// What `sent` (PGP/MIME, signed then encrypted) holds, decrypted with `secret`: the signed part,
/// and what its signature says checked with `signer`.
pub(crate) fn open_sent(sent: &[u8], secret: &[u8], signer: &[u8]) -> (Vec<u8>, pgp::Check) {
    let quatrelle_mime::pgp::Protection::Encrypted(data) = quatrelle_mime::pgp::protection(sent) else { panic!("not encrypted") };
    let inside = pgp::decrypt(&data, &[secret], &[]).unwrap().data;
    let quatrelle_mime::pgp::Protection::Signed { content, signature } = quatrelle_mime::pgp::protection(&inside) else {
        panic!("not signed inside")
    };
    let check = pgp::verify(&content, &signature, &[signer]).unwrap();
    (content, check)
}

/// Sending (adapted from upstream f32b54b): the message signed with the key in the keychain,
/// then encrypted to each key given; each recipient's secret opens it, a good signature inside,
/// and the subject outside is `[...]`. A draft to seal is encrypted to the key in use and saved;
/// without a key, it isn't encrypted (and the pool doesn't save it: it comes back).
#[test]
fn mail_is_signed_then_encrypted_with_the_key_in_the_keychain() {
    let store = crate::fake::tests_store("pgp-protect");
    let creds = Arc::new(MemoryCredentials::default());
    let mut p = Pool::new(store.clone(), creds.clone());
    let a = account("ana");
    // Made now: the pool signs at the system's time.
    let ana = pgp::generate("Ana", "ana@posteo.example", now() - 60, &mut rand_core::UnwrapErr(getrandom::SysRng)).unwrap();
    take(creds.as_ref(), &a, &ana).unwrap();
    let bo = pgp::generate("Bo", "bo@studio.example", now() - 60, &mut rand_core::UnwrapErr(getrandom::SysRng)).unwrap();
    let raw = b"From: ana@posteo.example\r\nTo: bo@studio.example\r\nSubject: Plan\r\nMessage-ID: <p@x>\r\nMIME-Version: 1.0\r\n\
Content-Type: text/plain; charset=utf-8\r\n\r\nThe plan for Tuesday\r\n";
    let encrypt_to = vec![bo.public.clone(), ana.public.clone()];
    p.submit(Job::Pgp {
        account: a.clone(),
        work: PgpWork::Protect { id: 4, raw: Private(raw.to_vec()), sign: true, encrypt_to, hide_subject: true },
    });
    let Event::Protected { id, raw: done, error, .. } = answer(&p, |e| matches!(e, Event::Protected { .. })) else { panic!("another answer") };
    let sent = done.unwrap_or_else(|| panic!("not protected: {error:?}")).into_bytes();
    assert_eq!(id, 4);
    let text = String::from_utf8_lossy(&sent);
    assert!(text.contains("multipart/encrypted") && text.contains("Subject: [...]") && !text.contains("The plan for Tuesday"), "{text}");
    for secret in [&bo.secret, &ana.secret] {
        let (content, check) = open_sent(&sent, secret, &ana.public);
        assert!(String::from_utf8_lossy(&content).contains("The plan for Tuesday"));
        assert!(matches!(check, pgp::Check::Good { key: 0, .. }), "{check:?}");
    }
    // Signed only: not encrypted, the text as it was.
    p.submit(Job::Pgp {
        account: a.clone(),
        work: PgpWork::Protect { id: 5, raw: Private(raw.to_vec()), sign: true, encrypt_to: Vec::new(), hide_subject: true },
    });
    let Event::Protected { raw: Some(signed), .. } = answer(&p, |e| matches!(e, Event::Protected { id: 5, .. })) else { panic!("not signed") };
    let signed = signed.into_bytes();
    assert!(matches!(quatrelle_mime::pgp::protection(&signed), quatrelle_mime::pgp::Protection::Signed { .. }));
    assert!(String::from_utf8_lossy(&signed).contains("Subject: Plan"));
    // Without a key, nothing goes: said in the keychain's words.
    let none = account("none");
    p.submit(Job::Pgp {
        account: none.clone(),
        work: PgpWork::Protect { id: 6, raw: Private(raw.to_vec()), sign: true, encrypt_to: Vec::new(), hide_subject: true },
    });
    let Event::Protected { raw: none_sent, error, .. } = answer(&p, |e| matches!(e, Event::Protected { id: 6, .. })) else { panic!("no answer") };
    assert!(none_sent.is_none() && error.unwrap().starts_with(NO_KEYCHAIN));
    // A draft: encrypted to the key in use only, before it's saved.
    let sealed = seal(creds.as_ref(), &a, raw).unwrap();
    assert!(String::from_utf8_lossy(&sealed).contains("multipart/encrypted"));
    let quatrelle_mime::pgp::Protection::Encrypted(data) = quatrelle_mime::pgp::protection(&sealed) else { panic!("not sealed") };
    assert!(pgp::decrypt(&data, &[&bo.secret], &[]).is_err(), "for no one else");
    assert!(String::from_utf8_lossy(&pgp::decrypt(&data, &[&ana.secret], &[]).unwrap().data).contains("The plan for Tuesday"));
    assert!(seal(creds.as_ref(), &none, raw).is_err());
}

/// A keychain that panics when an entry of the account `broken` is asked for, and keeps the
/// others: something on the OpenPGP thread that panics (as rPGP may on a hostile key).
#[derive(Default)]
pub(crate) struct Panicking {
    held: MemoryCredentials,
}

impl Credentials for Panicking {
    fn get(&self, a: &AccountConfig) -> Option<quatrelle_model::job::Zeroizing<String>> {
        self.held.get(a)
    }
    fn set(&self, a: &AccountConfig, p: &str) -> std::result::Result<(), String> {
        self.held.set(a, p)
    }
    fn delete(&self, a: &AccountConfig) {
        self.held.delete(a)
    }
    fn get_smtp(&self, a: &AccountConfig) -> Option<quatrelle_model::job::Zeroizing<String>> {
        self.held.get_smtp(a)
    }
    fn set_smtp(&self, a: &AccountConfig, p: &str) -> std::result::Result<(), String> {
        self.held.set_smtp(a, p)
    }
    fn delete_smtp(&self, a: &AccountConfig) {
        self.held.delete_smtp(a)
    }
    fn get_secret(&self, a: &AccountConfig, what: &str) -> Option<quatrelle_model::job::Zeroizing<String>> {
        assert!(a.id != "broken", "the keychain broke");
        self.held.get_secret(a, what)
    }
    fn set_secret(&self, a: &AccountConfig, what: &str, secret: &str) -> std::result::Result<(), String> {
        self.held.set_secret(a, what, secret)
    }
    fn delete_secret(&self, a: &AccountConfig, what: &str) {
        self.held.delete_secret(a, what)
    }
}

/// A panic while OpenPGP works is an answer, an error, to what was asked: nothing waits for one
/// that never comes, and the jobs after it are served. A draft to seal, on the pool's own
/// thread, comes back unsaved, and said.
#[test]
fn a_panic_on_the_openpgp_thread_is_answered_and_the_next_job_served() {
    let store = crate::fake::tests_store("pgp-panic");
    let mut p = Pool::new(store, Arc::new(Panicking::default()));
    let broken = AccountConfig { id: "broken".into(), email: "broken@example.org".into(), ..Default::default() };
    let key = quatrelle_model::MessageKey { account: "broken".into(), folder: "INBOX".into(), validity: 1, uid: 9 };
    let work = PgpWork::Decrypt { key: key.clone(), data: b"x".to_vec(), inline: false, charset: String::new(), verify_with: Vec::new(), ask: 7 };
    p.submit(Job::Pgp { account: broken.clone(), work });
    let Event::PgpDecrypted { key: said, ask, content, error, .. } = answer(&p, |e| matches!(e, Event::PgpDecrypted { .. })) else {
        panic!("another answer")
    };
    assert_eq!((said, ask), (key, 7));
    assert!(content.is_none() && error.is_some_and(|e| e.contains("unexpectedly")));
    let raw = Private(b"Subject: Plan\r\n\r\nThe plan\r\n".to_vec());
    let work = PgpWork::Protect { id: 3, raw: raw.clone(), sign: true, encrypt_to: Vec::new(), hide_subject: false };
    p.submit(Job::Pgp { account: broken.clone(), work });
    let Event::Protected { id, raw: sent, error, .. } = answer(&p, |e| matches!(e, Event::Protected { .. })) else { panic!("another answer") };
    assert!(id == 3 && sent.is_none() && error.is_some());
    let work = PgpWork::Backup { fingerprint: "AB".repeat(20), passphrase: Secret::from("pw"), path: "key.asc".into() };
    p.submit(Job::Pgp { account: broken.clone(), work });
    let Event::PgpBackedUp { fingerprint, error, .. } = answer(&p, |e| matches!(e, Event::PgpBackedUp { .. })) else { panic!("another answer") };
    assert!(fingerprint == "AB".repeat(20) && error.is_some());
    p.submit(Job::Pgp { account: broken.clone(), work: PgpWork::Use { fingerprint: "AB".repeat(20) } });
    let Event::PgpKeys { keys, error, .. } = answer(&p, |e| matches!(e, Event::PgpKeys { .. })) else { panic!("another answer") };
    assert!(keys.is_empty() && error.is_some());
    // The next job, for an account whose keychain works, is done.
    let ana = AccountConfig { id: "ana".into(), email: "ana@example.org".into(), ..Default::default() };
    p.submit(Job::Pgp { account: ana, work: PgpWork::Make { name: "Ana".into(), email: "ana@example.org".into(), now: NOW } });
    let Event::PgpKeys { keys, error, .. } = answer(&p, |e| matches!(e, Event::PgpKeys { account, .. } if account == "ana")) else {
        panic!("another answer")
    };
    assert!(keys.len() == 1 && error.is_none(), "{error:?}");
    // A draft to seal: never saved as it is (upstream GHSA-8cfv-w723-3rmf); it comes back whole,
    // as a draft the server couldn't keep, said why.
    p.submit(Job::Pgp { account: broken, work: PgpWork::SealDraft { raw: raw.clone(), folder: "Drafts".into(), replaces: None, keep: false } });
    let back = answer(&p, |e| matches!(e, Event::DraftReturned { .. } | Event::DraftNotice { .. }));
    let Event::DraftReturned { raw: back, error, .. } = back else { panic!("saved as it is: {back:?}") };
    assert!(back == raw.0 && error.contains("isn't saved"), "{error}");
    assert!(!p.poll().iter().any(|e| matches!(e, Event::DraftNotice { .. })), "nor kept to be filed later");
}

/// Found in review: the draft of a message to encrypt was encrypted to the key in use whatever it
/// was, and not encrypted when that one can't be encrypted to (run out, here). It's encrypted to
/// another of the account's keys that can be, and reads back with it.
#[test]
fn a_draft_is_encrypted_to_a_key_that_can_be() {
    let creds = Arc::new(MemoryCredentials::default());
    let a = account("riley");
    let rng = &mut rand_core::UnwrapErr(getrandom::SysRng);
    let good = pgp::generate("Riley Moreno", "riley@posteo.example", now() - 86_400, rng).unwrap();
    let ran_out = pgp::generate("Riley Moreno", "riley@posteo.example", now() - 4 * 365 * 86_400, rng).unwrap();
    take(creds.as_ref(), &a, &good).unwrap();
    take(creds.as_ref(), &a, &ran_out).unwrap();
    assert_eq!(list(creds.as_ref(), &a).first(), Some(&ran_out.info.fingerprint), "the one run out in use");
    assert!(ran_out.info.encryptable(now()).is_err() && good.info.encryptable(now()).is_ok());
    let raw = b"From: Riley <riley@posteo.example>\r\nTo: zoe@posteo.example\r\nSubject: Plan\r\n\r\nThe plan\r\n";
    let sealed = seal(creds.as_ref(), &a, raw).expect("encrypted to the other key");
    let quatrelle_mime::pgp::Protection::Encrypted(data) = quatrelle_mime::pgp::protection(&sealed) else { panic!("not encrypted") };
    let read = pgp::decrypt(&data, &[good.secret.as_slice()], &[]).expect("read with the key that can be");
    assert!(String::from_utf8_lossy(&read.data).contains("The plan"));
}

/// Found in the review: an S/MIME or OpenPGP job whose thread couldn't start (the system out of
/// threads or memory) was dropped, said only in the log: a message being sent stayed sending,
/// one being opened stayed opening. Answered at once, an error.
#[test]
fn a_job_whose_thread_cant_start_is_answered() {
    let store = crate::fake::tests_store("pgp-no-thread");
    let mut p = Pool::new(store, Arc::new(MemoryCredentials::default()));
    p.no_threads = true;
    let ana = AccountConfig { id: "ana".into(), email: "ana@example.org".into(), ..Default::default() };
    let key = quatrelle_model::MessageKey { account: "ana".into(), folder: "INBOX".into(), validity: 1, uid: 9 };
    let work = PgpWork::Decrypt { key: key.clone(), data: b"x".to_vec(), inline: false, charset: String::new(), verify_with: Vec::new(), ask: 7 };
    p.submit(Job::Pgp { account: ana.clone(), work });
    let Event::PgpDecrypted { key: said, ask, content, error, .. } = answer(&p, |e| matches!(e, Event::PgpDecrypted { .. })) else {
        panic!("another answer")
    };
    assert_eq!((said, ask), (key.clone(), 7));
    assert!(content.is_none() && error.is_some_and(|e| e.contains("OpenPGP")));
    p.submit(Job::Decrypt { account: ana, key: key.clone(), cms: b"x".to_vec(), ask: 8 });
    let Event::Decrypted { key: said, ask, content, error, .. } = answer(&p, |e| matches!(e, Event::Decrypted { .. })) else {
        panic!("another answer")
    };
    assert_eq!((said, ask), (key, 8));
    assert!(content.is_none() && error.is_some_and(|e| e.contains("S/MIME")));
}
