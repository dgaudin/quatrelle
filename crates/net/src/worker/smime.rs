// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
//! The pool: S/MIME's work with an account's private key (issue #6), each job on a thread of
//! its own so it never waits behind a sync. The key and its chain live in the system's keychain
//! only (`Credentials::set_secret`, under `smime`); the engine sees the certificate, never the key.
//! A key on a smart card or in the macOS Keychain stays there: what's kept is where it is (and
//! the card's PIN), and signing and decrypting happen there ([`quatrelle_keys`]).

use quatrelle_keys::KeyRef;
use quatrelle_model::job::DRAFT_NOT_ENCRYPTED;
use quatrelle_model::{Private, Revocation};
use quatrelle_smime as smime;
use serde::{Deserialize, Serialize};
use smime::revocation::{self as rev, Status};
use zeroize::Zeroizing;

use super::*;

pub(super) mod kept;
pub(crate) use kept::{carry_all, forget_all};
use kept::{forget_wrong_pin, kept};

/// An account's own certificate and its private key.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Me {
    /// The certificate first, then the ones that issued it (DER).
    pub(crate) chain: Vec<Vec<u8>>,
    key: MyKey,
}

#[derive(Clone, PartialEq, Eq)]
enum MyKey {
    /// PKCS #8, from a `.p12` file.
    Software(Zeroizing<Vec<u8>>),
    /// On a smart card, or in the system's keychain.
    Held { at: KeyRef, pin: Option<Zeroizing<String>> },
}

impl std::fmt::Debug for Me {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Me").field("chain", &self.chain.len()).finish_non_exhaustive()
    }
}

impl From<smime::Identity> for Me {
    fn from(id: smime::Identity) -> Me {
        Me { chain: id.chain, key: MyKey::Software(Zeroizing::new(id.key)) }
    }
}

impl Me {
    pub(crate) fn certificate(&self) -> &[u8] {
        self.chain.first().map(Vec::as_slice).unwrap_or_default()
    }

    /// `f` done with the private key, wherever it is.
    fn with_key<T>(&self, f: impl FnOnce(&mut dyn smime::PrivateKey) -> std::result::Result<T, smime::Error>) -> std::result::Result<T, String> {
        match &self.key {
            MyKey::Software(key) => {
                f(&mut smime::key::Software { key, rng: &mut rand_core::UnwrapErr(getrandom::SysRng) }).map_err(|e| e.to_string())
            }
            MyKey::Held { at, pin } => with_held(at, pin.as_ref().map(|p| p.as_str()), quatrelle_keys::pkcs11::PinFrom::Kept, f),
        }
    }
}

fn with_held<T>(
    at: &KeyRef,
    pin: Option<&str>,
    from: quatrelle_keys::pkcs11::PinFrom,
    f: impl FnOnce(&mut dyn smime::PrivateKey) -> std::result::Result<T, smime::Error>,
) -> std::result::Result<T, String> {
    match at {
        KeyRef::Card { .. } => {
            let mut k = open_card(at, pin, from).map_err(|e| match e {
                // The kept PIN is wrong: said so, and the pool forgets it (`forget_wrong_pin`).
                quatrelle_keys::Error::Pin if pin.is_some() && from == quatrelle_keys::pkcs11::PinFrom::Kept => PIN_WRONG.to_string(),
                e => e.to_string(),
            })?;
            f(&mut k).map_err(|e| e.to_string())
        }
        #[cfg(target_os = "macos")]
        KeyRef::Keychain { .. } => {
            let mut k = quatrelle_keys::macos::open(at).map_err(|e| e.to_string())?;
            f(&mut k).map_err(|e| e.to_string())
        }
        #[cfg(not(target_os = "macos"))]
        KeyRef::Keychain { .. } => Err("the certificate is in another computer's keychain".into()),
    }
}

/// The module of the tests' stand-in card, which refuses every PIN as a real card does a wrong
/// one (no real card is ever tried in a test).
#[cfg(test)]
const REFUSES_PIN: &str = "test: a card that refuses every PIN";

/// A card's key, logged in to with `pin`.
fn open_card(
    at: &KeyRef,
    pin: Option<&str>,
    from: quatrelle_keys::pkcs11::PinFrom,
) -> std::result::Result<quatrelle_keys::pkcs11::CardKey, quatrelle_keys::Error> {
    #[cfg(test)]
    if matches!(at, KeyRef::Card { module, .. } if module == REFUSES_PIN) {
        return Err(if pin.is_some() { quatrelle_keys::Error::Pin } else { quatrelle_keys::Error::NeedPin });
    }
    quatrelle_keys::pkcs11::open(at, pin, from)
}

/// What a kept card PIN that the card refused says. It's forgotten at once, so it's never tried
/// again: a card locks after a few wrong ones.
const PIN_WRONG: &str = "the card refused its PIN, so Quatrelle forgot it: the card would lock if it were tried again (give it again in File › Info › Security › Use a smart card…)";

/// The certificates whose keys are held elsewhere: on the cards `module` sees, or in the
/// system's keychain.
fn find_held(module: Option<&str>, pin: Option<&str>) -> std::result::Result<Vec<quatrelle_model::HeldKey>, String> {
    let found = match module {
        Some(m) => quatrelle_keys::pkcs11::certificates(m, pin).map_err(|e| e.to_string())?,
        #[cfg(target_os = "macos")]
        None => quatrelle_keys::macos::certificates().map_err(|e| e.to_string())?,
        #[cfg(not(target_os = "macos"))]
        None => return Err("this system's keychain can't sign for Quatrelle: use a smart card's module, or import a .p12 file".into()),
    };
    Ok(found
        .into_iter()
        .filter_map(|f| Some(quatrelle_model::HeldKey { label: f.label, cert: f.cert, at: serde_json::to_string(&f.key).ok()? }))
        .collect())
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| i64::try_from(d.as_secs()).unwrap_or(0)).unwrap_or(0)
}

/// `raw` signed and/or encrypted with `id`, as it will be sent.
pub(crate) fn protect(
    raw: &[u8],
    id: &Me,
    sign: bool,
    encrypt_to: &[Vec<u8>],
    gcm: bool,
    hide_subject: bool,
) -> std::result::Result<Vec<u8>, String> {
    use rand_core::Rng as _;
    let boundary = format!("=_mcs{:016x}", rand_core::UnwrapErr(getrandom::SysRng).next_u64());
    let mut sign_with = |entity: &[u8]| id.with_key(|k| smime::sign_with(entity, &id.chain, k, now()));
    let cipher = if gcm { smime::Cipher::Aes256Gcm } else { smime::Cipher::Aes256Cbc };
    let mut encrypt_with =
        |entity: &[u8]| smime::encrypt(entity, encrypt_to, cipher, &mut rand_core::UnwrapErr(getrandom::SysRng)).map_err(|e| e.to_string());
    let signer: Option<quatrelle_mime::smime::Crypto<'_>> = if sign { Some(&mut sign_with) } else { None };
    let encrypter: Option<quatrelle_mime::smime::Crypto<'_>> = if encrypt_to.is_empty() { None } else { Some(&mut encrypt_with) };
    quatrelle_mime::smime::protect(raw, signer, encrypter, gcm, hide_subject, &boundary)
}

/// Why a draft isn't encrypted when no certificate of the account's can be encrypted to (said
/// after [`DRAFT_NOT_ENCRYPTED`]).
pub(crate) const ONLY_SIGNS: &str = "your certificate only signs: import the one that decrypts in File › Info › Security";

/// What a job is answered when its work panicked (a parser on a hostile certificate, message or
/// `.p12`, the system's keychain).
const STOPPED: &str = "S/MIME stopped unexpectedly";

/// The answer a job gets when its work panicked: an error, so nothing waits for one that never
/// comes. A job that answers nothing answers nothing then either.
fn stopped(job: &Job) -> Option<Event> {
    let e = || STOPPED.to_string();
    Some(match job {
        Job::ImportIdentity { account, .. } | Job::UseOlderIdentity { account, .. } | Job::UseHeldKey { account, .. } => {
            identity(account.id.clone(), Err(e()))
        }
        Job::Protect { account, id, .. } => Event::Protected { account: account.id.clone(), id: *id, raw: None, error: Some(e()) },
        Job::Decrypt { key, ask, .. } => Event::Decrypted { key: key.clone(), ask: *ask, content: None, authenticated: false, error: Some(e()) },
        Job::FindHeldKeys { .. } => Event::HeldKeys { keys: Vec::new(), error: Some(e()) },
        Job::CheckRevocation { chain } => {
            Event::Revocation { cert: chain.first().cloned().unwrap_or_default(), status: Revocation::Unknown { why: e() } }
        }
        _ => return None,
    })
}

/// What the account has now, or why a certificate couldn't be kept.
fn identity(account: String, done: std::result::Result<kept::Has, String>) -> Event {
    match done {
        Ok(k) => Event::Identity { account, chain: k.chain, older: k.older, for_reading: k.for_reading, error: None },
        Err(e) => Event::Identity { account, chain: Vec::new(), older: Vec::new(), for_reading: false, error: Some(e) },
    }
}

impl Pool {
    /// A draft encrypted to the account's own certificate, at once (it may be the last thing
    /// before Quatrelle closes): the one the Sent copy is encrypted to, which decrypts (the one in
    /// use, or one kept beside it when that one only signs). Without one it isn't saved: it
    /// comes back to be opened again ([`Event::DraftReturned`], upstream GHSA-8cfv-w723-3rmf),
    /// never saved as it is, the server keeping in the clear what is to go encrypted.
    pub(super) fn seal(&self, account: &AccountConfig, raw: Vec<u8>) -> Option<Vec<u8>> {
        let sealed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kept(self.creds.as_ref(), account).and_then(|me| {
                let current = me.chain.first().ok_or_else(|| "the certificate is missing".to_string())?;
                let older = kept::older_certs(self.creds.as_ref(), account);
                let own = smime::cert::own_encryption(current, &older, now()).ok_or_else(|| ONLY_SIGNS.to_string())?;
                protect(&raw, &me, false, &[own.to_vec()], true, false)
            })
        }))
        .unwrap_or_else(|_| Err(STOPPED.to_string()));
        forget_wrong_pin(self.creds.as_ref(), account, None, &sealed);
        match sealed {
            Ok(s) => Some(s),
            Err(e) => {
                let error = format!("{DRAFT_NOT_ENCRYPTED}: {e}");
                self.sink.emit(Event::DraftReturned { account: account.id.clone(), raw, error, encrypt: true });
                None
            }
        }
    }

    pub(super) fn smime(&mut self, job: Job) {
        let creds = self.creds.clone();
        let sink = self.sink.clone();
        // A panic is still an answer, an error, and so is a thread that couldn't start: nothing
        // waits for one that never comes.
        let if_it_panics = stopped(&job);
        let if_not_started = if_it_panics.clone();
        let spawned = self.own_thread("mail-smime", move || {
            let worked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| smime_work(creds.as_ref(), &sink, job)));
            if worked.is_err() {
                log::error!("{STOPPED}");
                if let Some(e) = if_it_panics {
                    sink.emit(e);
                }
            }
        });
        if let Err(e) = spawned {
            log::warn!("S/MIME: {e}");
            if let Some(e) = if_not_started {
                self.sink.emit(e);
            }
        }
    }
}

/// A job's work, on a thread of its own.
fn smime_work(creds: &dyn Credentials, sink: &Sink, job: Job) {
    match job {
        Job::ImportIdentity { account, data, password } => {
            let done =
                smime::read_p12(&data, &password.0).map_err(|e| e.to_string()).and_then(|id| kept::take(creds, &account, &Me::from(id), now()));
            sink.emit(identity(account.id, done));
        }
        Job::ForgetIdentity { account } => kept::forget_current(creds, &account),
        Job::ForgetOlderIdentity { account, fingerprint } => kept::forget_older(creds, &account, &fingerprint),
        Job::UseOlderIdentity { account, fingerprint } => sink.emit(identity(account.id.clone(), kept::use_older(creds, &account, &fingerprint))),
        Job::Protect { account, id, raw, sign, encrypt_to, gcm, hide_subject } => {
            let done = kept(creds, &account).and_then(|me| protect(&raw.0, &me, sign, &encrypt_to, gcm, hide_subject));
            forget_wrong_pin(creds, &account, None, &done);
            let (raw, error) = match done {
                Ok(r) => (Some(Private(r)), None),
                Err(e) => (None, Some(e)),
            };
            sink.emit(Event::Protected { account: account.id, id, raw, error });
        }
        Job::Decrypt { account, key, cms, ask } => {
            let done = kept::decrypt(creds, &account, &cms);
            let event = match done {
                Ok((content, authenticated)) => Event::Decrypted { key, ask, content: Some(Private(content)), authenticated, error: None },
                Err(e) => Event::Decrypted { key, ask, content: None, authenticated: false, error: Some(e) },
            };
            sink.emit(event);
        }
        Job::FindHeldKeys { module, pin } => {
            let (keys, error) = match find_held(module.as_deref(), pin.as_ref().map(|p| p.0.as_str())) {
                Ok(k) => (k, None),
                Err(e) => (Vec::new(), Some(e)),
            };
            sink.emit(Event::HeldKeys { keys, error });
        }
        Job::UseHeldKey { account, at, cert, pin } => {
            let done = serde_json::from_str::<KeyRef>(&at).map_err(|_| "the key can't be found again".to_string()).and_then(|at| {
                let me = Me { chain: vec![cert], key: MyKey::Held { at, pin: pin.map(|p| p.0) } };
                // It's used once here, so a wrong PIN or a card taken out says so now (the PIN
                // was just typed: the user's to try).
                let MyKey::Held { at, pin } = &me.key else { return Err("the key can't be found again".to_string()) };
                with_held(at, pin.as_ref().map(|p| p.as_str()), quatrelle_keys::pkcs11::PinFrom::Typed, |k| {
                    smime::sign_with(b"Quatrelle", &me.chain, k, now())
                })?;
                kept::take(creds, &account, &me, now())
            });
            sink.emit(identity(account.id, done));
        }
        Job::CheckRevocation { chain } => {
            let status = revocation(&chain, now(), &|r| crate::http::send_public(r).ok().filter(|a| a.ok()).map(|a| a.body));
            sink.emit(Event::Revocation { cert: chain.first().cloned().unwrap_or_default(), status });
        }
        _ => {}
    }
}

/// The largest list of withdrawn certificates fetched (a big authority's runs to megabytes).
const CRL_MAX: usize = 16 << 20;
const OCSP_MAX: usize = 64 << 10;
/// Certificates of a chain asked about (the signer's and its issuers', not the root's).
const ASKED_MAX: usize = 4;

/// Whether a chain's certificates were withdrawn: each one's authority asked by OCSP, else by its
/// CRL. The signer's answer is the chain's, unless one of its issuers was withdrawn. `fetch` makes
/// the request (on the internet only) and gives back a successful answer's body.
fn revocation(chain: &[Vec<u8>], now: i64, fetch: &dyn Fn(&crate::http::Request) -> Option<Vec<u8>>) -> Revocation {
    let mut signer = None;
    for pair in chain.windows(2).take(ASKED_MAX) {
        let [cert, issuer] = pair else { continue };
        match status_of(cert, issuer, now, fetch) {
            Status::Revoked { at } => return Revocation::Revoked { at },
            s if signer.is_none() => signer = Some(s),
            _ => {}
        }
    }
    match signer {
        Some(Status::Good { until }) => Revocation::Good { until },
        Some(Status::Unknown(why)) => Revocation::Unknown { why },
        _ => Revocation::Unknown { why: "the certificate's authority isn't known".into() },
    }
}

fn status_of(cert: &[u8], issuer: &[u8], now: i64, fetch: &dyn Fn(&crate::http::Request) -> Option<Vec<u8>>) -> Status {
    let (crls, responders) = rev::points(cert);
    let mut last = Status::Unknown("its certificate doesn't say where to ask".into());
    if let Ok(req) = rev::ocsp_request(cert, issuer) {
        for url in responders.iter().take(2) {
            let r = crate::http::Request::post(url, "application/ocsp-request", req.clone(), OCSP_MAX).header("Accept", "application/ocsp-response");
            last = match fetch(&r) {
                Some(answer) => rev::ocsp_status(&answer, cert, issuer, now),
                None => Status::Unknown("its authority's responder didn't answer".into()),
            };
            if !matches!(last, Status::Unknown(_)) {
                return last;
            }
        }
    }
    for url in crls.iter().take(2) {
        last = match fetch(&crate::http::Request::get(url, CRL_MAX)) {
            Some(list) => rev::crl_status(&list, cert, issuer, now),
            None => Status::Unknown("its authority's list of withdrawn certificates couldn't be had".into()),
        };
        if !matches!(last, Status::Unknown(_)) {
            return last;
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use super::super::pgp::tests::{Panicking, answer};
    use super::*;

    /// A panic while S/MIME works is an answer, an error, to what was asked: nothing waits for
    /// one that never comes, and the jobs after it are served. A draft to seal, on the pool's own
    /// thread, comes back unsaved, and said.
    #[test]
    fn a_panic_on_the_smime_thread_is_answered_and_the_next_job_served() {
        let store = crate::fake::tests_store("smime-panic");
        let mut p = Pool::new(store, Arc::new(Panicking::default()));
        let broken = AccountConfig { id: "broken".into(), email: "broken@example.org".into(), ..Default::default() };
        let key = quatrelle_model::MessageKey { account: "broken".into(), folder: "INBOX".into(), validity: 1, uid: 9 };
        p.submit(Job::Decrypt { account: broken.clone(), key: key.clone(), cms: b"x".to_vec(), ask: 7 });
        let Event::Decrypted { key: said, ask, content, error, .. } = answer(&p, |e| matches!(e, Event::Decrypted { .. })) else {
            panic!("another answer")
        };
        assert_eq!((said, ask), (key, 7));
        assert!(content.is_none() && error.is_some_and(|e| e.contains("unexpectedly")));
        let raw = Private(b"Subject: Plan\r\n\r\nThe plan\r\n".to_vec());
        let protect =
            Job::Protect { account: broken.clone(), id: 3, raw: raw.clone(), sign: true, encrypt_to: Vec::new(), gcm: true, hide_subject: false };
        p.submit(protect);
        let Event::Protected { id, raw: sent, error, .. } = answer(&p, |e| matches!(e, Event::Protected { .. })) else { panic!("another answer") };
        assert!(id == 3 && sent.is_none() && error.is_some_and(|e| e.contains("unexpectedly")));
        p.submit(Job::UseOlderIdentity { account: broken.clone(), fingerprint: "AB".repeat(32) });
        let Event::Identity { account, error, .. } = answer(&p, |e| matches!(e, Event::Identity { .. })) else { panic!("another answer") };
        assert!(account == "broken" && error.is_some());
        // The next job, for an account whose keychain works, is done: it has no certificate.
        let ana = AccountConfig { id: "ana".into(), email: "ana@example.org".into(), ..Default::default() };
        let other = quatrelle_model::MessageKey { account: "ana".into(), folder: "INBOX".into(), validity: 1, uid: 4 };
        p.submit(Job::Decrypt { account: ana, key: other.clone(), cms: b"x".to_vec(), ask: 8 });
        let Event::Decrypted { key: said, error, .. } = answer(&p, |e| matches!(e, Event::Decrypted { ask: 8, .. })) else {
            panic!("another answer")
        };
        assert!(said == other && error.is_some_and(|e| !e.contains("unexpectedly")));
        // A draft to seal: never saved as it is (upstream GHSA-8cfv-w723-3rmf); it comes back
        // whole, as a draft the server couldn't keep, said why.
        p.submit(Job::SealDraft { account: broken, raw: raw.clone(), folder: "Drafts".into(), replaces: None, keep: false });
        let back = answer(&p, |e| matches!(e, Event::DraftReturned { .. } | Event::DraftNotice { .. }));
        let Event::DraftReturned { raw: back, error, .. } = back else { panic!("saved as it is: {back:?}") };
        assert!(back == raw.0 && error.contains("isn't saved") && error.contains("unexpectedly"), "{error}");
        assert!(!p.poll().iter().any(|e| matches!(e, Event::DraftNotice { .. })), "nor kept to be filed later");
    }

    fn pem(name: &str) -> Vec<u8> {
        der::pem::decode_vec(&testdata(name)).unwrap().1
    }

    /// Found in review: the draft of a message to encrypt was encrypted to the certificate in
    /// use whatever it was, and wasn't saved when that one only signs (post-quantum keys come
    /// one per use: ML-DSA's signs, ML-KEM's decrypts). It's encrypted to the one that can be,
    /// as the Sent copy is, and reads back with it.
    #[test]
    fn a_draft_is_encrypted_to_the_certificate_that_can_be() {
        let creds = Arc::new(crate::worker::MemoryCredentials::default());
        let pat = AccountConfig { id: "pat".into(), email: "pat@example.org".into(), ..Default::default() };
        let p12 = |name: &str| Me::from(smime::read_p12(&testdata(name), "secret").unwrap());
        kept::take(creds.as_ref(), &pat, &p12("pq-pat-kem.p12"), now()).unwrap();
        let has = kept::take(creds.as_ref(), &pat, &p12("pq-pat.p12"), now()).unwrap();
        assert!(smime::cert::signs(&has.chain[0]) && !smime::cert::encrypts_to(&has.chain[0]), "ML-DSA's in use, to sign");
        let p = Pool::new(crate::fake::tests_store("smime-seal-pq"), creds.clone());
        let raw = b"From: Pat <pat@example.org>\r\nTo: zoe@example.org\r\nSubject: Plan\r\n\r\nThe plan\r\n".to_vec();
        let sealed = p.seal(&pat, raw).unwrap_or_else(|| panic!("not saved: {:?}", p.poll()));
        let quatrelle_mime::smime::Protection::Encrypted(cms) = quatrelle_mime::smime::protection(&sealed) else {
            panic!("saved as it is: {:?}", p.poll())
        };
        let (entity, _) = kept::decrypt(creds.as_ref(), &pat, &cms).unwrap();
        assert!(String::from_utf8_lossy(&entity).contains("The plan"));
        assert!(!p.poll().iter().any(|e| matches!(e, Event::Notice { .. })), "nothing to say");
    }

    /// The authority's answers as OpenSSL made them, served by a stand-in for the web.
    #[test]
    fn revocation_asks_the_responder_then_the_list() {
        const NOW: i64 = 1_792_900_000;
        let (ca, kim, lee) = (pem("ca.pem"), pem("rev-kim.pem"), pem("rev-lee.pem"));
        let answers = |ocsp: bool, crl: bool| {
            move |r: &crate::http::Request| -> Option<Vec<u8>> {
                if r.url.starts_with("http://ocsp.") && ocsp {
                    let lee_req = rev::ocsp_request(&pem("rev-lee.pem"), &pem("ca.pem")).unwrap();
                    return Some(testdata(if *r.body == lee_req { "rev-lee-ocsp.der" } else { "rev-kim-ocsp.der" }));
                }
                (r.url.starts_with("http://crl.") && crl).then(|| testdata("rev-ca-crl.der"))
            }
        };
        for (ocsp, crl) in [(true, false), (false, true), (true, true)] {
            let f = answers(ocsp, crl);
            assert_eq!(revocation(&[lee.clone(), ca.clone()], NOW, &f), Revocation::Revoked { at: 1_792_850_401 }, "{ocsp} {crl}");
            assert!(matches!(revocation(&[kim.clone(), ca.clone()], NOW, &f), Revocation::Good { .. }), "{ocsp} {crl}");
        }
        // Nothing answers: unknown, never withdrawn; a chain of one asks no one.
        let none = answers(false, false);
        assert!(matches!(revocation(&[lee.clone(), ca.clone()], NOW, &none), Revocation::Unknown { .. }));
        assert!(matches!(revocation(std::slice::from_ref(&lee), NOW, &none), Revocation::Unknown { .. }));
        // Kim's answer for anyone who asks: Lee's request gets "good" for Kim, which doesn't count.
        let replay = |r: &crate::http::Request| r.url.starts_with("http://ocsp.").then(|| testdata("rev-kim-ocsp.der"));
        assert!(matches!(revocation(&[lee, ca], NOW, &replay), Revocation::Unknown { .. }));
    }

    fn testdata(name: &str) -> Vec<u8> {
        std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../smime/testdata").join(name)).unwrap()
    }

    /// A message signed and encrypted here reads back whole: decrypted with the recipient's key,
    /// its signature holding over exactly what was written.
    #[test]
    fn protected_mail_reads_back() {
        let riley = smime::read_p12(&testdata("riley-aes.p12"), "secret").unwrap();
        let raw = b"From: Riley <riley@studio.example>\r\nTo: riley@studio.example\r\nSubject: Plan\r\nDate: Sat, 24 Oct 2026 09:00:00 +0000\r\n\
MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nThe plan =E2=9C=93\r\n";
        for gcm in [false, true] {
            let sent = protect(raw, &Me::from(riley.clone()), true, &[riley.chain[0].clone()], gcm, true).unwrap();
            let text = String::from_utf8_lossy(&sent);
            assert!(
                text.contains("Subject: [...]") && !text.contains("Subject: Plan") && !text.contains("The plan"),
                "neither the subject nor the text shows"
            );
            let quatrelle_mime::smime::Protection::Encrypted(cms) = quatrelle_mime::smime::protection(&sent) else { panic!("{text}") };
            let (entity, authenticated) = smime::decrypt(&cms, &riley, &mut rand_core::UnwrapErr(getrandom::SysRng)).unwrap();
            assert_eq!(authenticated, gcm);
            let inner = quatrelle_mime::smime::with_entity(&sent, &entity);
            let quatrelle_mime::smime::Protection::Signed { content, signature } = quatrelle_mime::smime::protection(&inner) else { panic!() };
            let (signed, _) = smime::verify(&signature, Some(&content)).unwrap();
            // The subject is inside the signed part, protected (RFC 9788's cryptographic payload).
            assert!(quatrelle_mime::smime::with_entity_protected(&inner, &content).1);
            assert_eq!(signed.signer, riley.chain[0]);
            let read = quatrelle_mime::parse(&quatrelle_mime::smime::with_entity(&inner, &content)).unwrap();
            assert!(read.text.contains("The plan \u{2713}"), "{}", read.text);
            assert_eq!(read.subject, "Plan", "the real subject, from inside");
        }
        // Signed only: readable by anyone, the signature over its text.
        let signed = protect(raw, &Me::from(riley.clone()), true, &[], false, true).unwrap();
        assert!(matches!(quatrelle_mime::smime::protection(&signed), quatrelle_mime::smime::Protection::Signed { .. }));
    }

    /// Found against docker-mailserver: its Postfix strips `X-Mailer` and `User-Agent` for
    /// privacy, from every MIME part's header too. A clear-signed message still verifies after
    /// that, since what sent it isn't copied into the signed part (the outer one keeps it).
    #[test]
    fn a_relay_that_strips_what_sent_it_leaves_the_signature_whole() {
        let riley = smime::read_p12(&testdata("riley-aes.p12"), "secret").unwrap();
        let raw = b"From: Riley <riley@studio.example>\r\nTo: zoe@posteo.example\r\nSubject: Signed\r\nDate: Sun, 25 Oct 2026 09:00:00 +0000\r\n\
X-Mailer: Quatrelle 0.26.0\r\nUser-Agent: Quatrelle\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nSigned through a relay.\r\n";
        let sent = protect(raw, &Me::from(riley.clone()), true, &[], false, true).unwrap();
        let text = String::from_utf8_lossy(&sent).to_string();
        assert_eq!(text.matches("X-Mailer").count(), 1, "outside only: {text}");
        // Postfix's header_checks with mime_header_checks = header_checks: gone wherever it is.
        let relayed: String =
            text.split("\r\n").filter(|l| !l.starts_with("X-Mailer:") && !l.starts_with("User-Agent:")).collect::<Vec<_>>().join("\r\n");
        let quatrelle_mime::smime::Protection::Signed { content, signature } = quatrelle_mime::smime::protection(relayed.as_bytes()) else {
            panic!("{relayed}")
        };
        let (signed, _) = smime::verify(&signature, Some(&content)).expect("the signature holds after the relay");
        assert_eq!(signed.signer, riley.chain[0]);
        // And encrypted too: nothing of what sent it inside, nor in the HP-Outer list.
        let sealed = protect(raw, &Me::from(riley.clone()), true, std::slice::from_ref(&riley.chain[0]), true, true).unwrap();
        let quatrelle_mime::smime::Protection::Encrypted(cms) = quatrelle_mime::smime::protection(&sealed) else { panic!() };
        let (entity, _) = smime::decrypt(&cms, &riley, &mut rand_core::UnwrapErr(getrandom::SysRng)).unwrap();
        assert!(!String::from_utf8_lossy(&entity).contains("X-Mailer"));
    }
}
