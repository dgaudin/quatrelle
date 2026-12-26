// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: S/MIME (issue #6). An account's certificate, imported from a `.p12` file (its
//! private key kept by the network layer in the system's keychain, only the certificate here);
//! signed mail checked as it's shown, encrypted mail decrypted for showing and kept in memory
//! only; mail signed and encrypted on its way out; and the certificates of the people who sign
//! their mail remembered, to encrypt to them.
//!
//! As EFAIL taught: only a message protected as a whole counts as signed or encrypted, a
//! decrypted message never loads anything from the web, and encryption that isn't authenticated
//! (CBC, unsigned) says so.

use quatrelle_model::Private;
use quatrelle_model::job::Weakness;
use quatrelle_smime as smime;

use super::*;

mod cards;
mod ibanwatch;
mod opened;
mod pgp;
mod protect;
mod revocation;
mod rulewatch;
mod scam;
pub use cards::CardSearch;
pub(crate) use ibanwatch::FraudState;
pub use ibanwatch::FraudWork;
pub(crate) use opened::{Opened, Readable, is_encrypted, is_sealed};
pub(crate) use pgp::PgpState;
pub use pgp::{AccountPgp, Learn, Learnt, NO_KEY_TO_ENCRYPT, OwnKey, PEOPLE_DOC, PEOPLE_MAX, PGP_DOC, PeopleKeys, PersonKey, PgpCard, Reach, Scheme};
pub(crate) use pgp::{OfferedKey, offered};
pub use revocation::RevocationCheck;
pub(crate) use revocation::Revocations;
pub(crate) use rulewatch::WatchState;
pub(crate) use scam::ScamState;
pub use scam::{DEFAULT_CAP, ScamMiss, ScamTest, ScamToday};

/// An account's S/MIME settings (the account document `smime.json`).
pub const SMIME_DOC: &str = "smime.json";

/// An account's S/MIME: its certificate, what new messages do, whom it can encrypt to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SmimeSettings {
    /// The account's certificate and the ones that issued it (DER); its key is in the keychain.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub chain: Vec<Vec<u8>>,
    /// Older certificates (DER), kept to read mail encrypted to them after a renewal; their keys
    /// are in the keychain too. Newest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub older: Vec<Vec<u8>>,
    /// Sign new messages.
    pub sign: bool,
    /// Encrypt new messages (when every recipient's certificate is known).
    pub encrypt: bool,
    /// Encrypted mail shows its subject on the way (header protection's `[...]` left out).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub keep_subject: bool,
    /// Certificates of people who sent signed mail, by lower-case address.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub known: BTreeMap<String, KnownCert>,
    /// Addresses looked up in the Exchange address book since Quatrelle started (`true`: no
    /// answer yet), so each is asked once.
    #[serde(skip)]
    pub looked_up: BTreeMap<String, bool>,
}

/// Said while the address book is asked for recipients' certificates.
const LOOKING_UP: &str = "Looking for these recipients' certificates in the Exchange address book: send it again in a moment.";

/// Someone's certificate, from a signed message of theirs (one whose signature was trusted for
/// them) or from the Exchange address book.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct KnownCert {
    pub cert: Vec<u8>,
    /// The certificates that issued it, as the message brought them: its chain is checked
    /// again, with them, each time mail is encrypted to it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub chain: Vec<Vec<u8>>,
    /// It came from the account's own address book, which is taken at its word.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub directory: bool,
    /// They said they read AES-GCM.
    pub gcm: bool,
    /// When it was last seen (Unix seconds).
    pub seen: i64,
}

/// How a message shown was protected.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Security {
    pub lock: Option<Lock>,
    pub signed: Option<SignedBy>,
    /// Its subject and addresses came from inside, where they were protected (RFC 9788).
    pub headers: bool,
    /// The sender shown is the one named inside (header protection), not the one it came
    /// from: its signature is trusted for that sender.
    pub sender_inside: bool,
    /// The sender it names inside, where it was protected, when that isn't the one its mail
    /// server took it from and no signature trusted for them confirms it: the outer one is shown,
    /// and this is said beside it (RFC 9788 §4.4.2 and §4.4.3).
    pub claimed_from: Option<String>,
    /// OpenPGP: the key it brought for its sender replaced the one learnt before (said once).
    pub key_changed: bool,
    /// It was protected with OpenPGP, not S/MIME.
    pub pgp: bool,
    /// The subject protected inside, when one changed here is shown in its place (issue #392):
    /// shown again once it's put back.
    pub protected_subject: Option<String>,
}

impl Security {
    /// Encrypted without anything to tell whether it was changed on the way: CBC, not signed.
    pub fn unauthenticated(&self) -> bool {
        matches!(self.lock, Some(Lock::Open { authenticated: false }))
            && !matches!(self.signed.as_ref().map(|s| &s.seal), Some(Seal::Trusted | Seal::Untrusted(_) | Seal::Unverified))
    }
}

/// An encrypted message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lock {
    /// Being decrypted.
    Opening,
    /// Decrypted; `authenticated`: with AES-GCM.
    Open {
        authenticated: bool,
    },
    Failed(String),
    /// OpenPGP: encrypted to none of the account's keys (the key IDs it went to, those it names).
    NoKey(Vec<String>),
}

/// Why a signature isn't accepted when the signer's RSA key is too short to prove anything (under
/// 1024 bits), S/MIME's or OpenPGP's.
pub const SHORT_KEY_SIGNATURE: &str = "it was made with an RSA key too short to prove who signed it";

/// A signed message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedBy {
    pub seal: Seal,
    /// The signer's certificate, when the signature could be read.
    pub cert: Option<smime::CertInfo>,
    /// Or, signed with OpenPGP, the key that made it.
    pub key: Option<quatrelle_pgp::KeyInfo>,
    /// How that key came: from the signer's mail, or imported by the user (`None`: the
    /// account's own).
    pub learnt: Option<Learnt>,
    pub at: Option<i64>,
    /// Why it no longer proves much, though it holds (empty: it does): SHA-1, or an RSA key
    /// under 2048 bits.
    pub weak: Vec<Weakness>,
    /// Whether its authority withdrew its certificate, when asked (File › Options › Safety).
    pub revocation: Option<RevocationCheck>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seal {
    /// It holds, by a certificate trusted for the sender.
    Trusted,
    /// It holds, but the certificate can't be trusted for this message, for these reasons.
    Untrusted(Vec<smime::Problem>),
    /// OpenPGP: it holds, by a key for the sender that came with their mail and that the user
    /// never confirmed. The same key signed as before; whose it is, only its mail says.
    Unverified,
    /// It doesn't hold (the message changed after it was signed), or can't be read: why.
    Broken(String),
    /// OpenPGP: made with a key Quatrelle doesn't have (its key ID), so it can't be checked.
    UnknownKey(String),
}

/// A message waiting for [`Event::Protected`] before it goes.
#[derive(Clone, Debug)]
pub(super) struct Protecting {
    compose: Compose,
    from: String,
    recipients: Vec<String>,
}

/// `cur` with `entity` in place of its content, and whether `entity` carried its message's
/// header fields; `theirs`: the sender named inside is taken, its signature being trusted for them.
fn put_back(cur: &[u8], entity: &[u8], theirs: bool) -> (Vec<u8>, bool) {
    if theirs { mime::smime::with_entity_and_sender(cur, entity) } else { mime::smime::with_entity_protected(cur, entity) }
}

/// The sender's address, from a message's headers.
fn sender(raw: &[u8]) -> String {
    mime::parse(raw).map(|p| p.from.email.trim().to_lowercase()).unwrap_or_default()
}

/// The sender `entity` names inside (header protection) when it isn't the one `cur`, the message
/// it was put back into, came from: shown from outside, it's said beside it.
fn claimed(cur: &[u8], entity: &[u8]) -> Option<String> {
    mime::smime::sender_inside(entity).filter(|a| *a != sender(cur))
}

impl Session {
    pub(crate) fn load_smime(&mut self) {
        let Some(store) = self.store.clone() else { return };
        for a in &self.accounts {
            let s: SmimeSettings = store.load_account_doc(&a.config.id, SMIME_DOC).unwrap_or_default();
            self.smime.insert(a.config.id.clone(), s);
        }
        self.load_pgp();
    }

    fn save_smime(&mut self, account: &str) {
        let (Some(store), Some(s)) = (&self.store, self.smime.get(account)) else { return };
        if let Err(e) = store.save_account_doc(account, SMIME_DOC, s) {
            self.notice_with("the S/MIME settings could not be saved: {error}", &[("error", &e.to_string())], true);
        }
    }

    /// Account `from`'s certificates and S/MIME settings given to `to`, the account it became
    /// moving to Microsoft Graph (adapted from upstream 2895c556), and saved there: the network
    /// layer keeps their keys for it.
    pub(in crate::session) fn give_smime(&mut self, from: &str, to: &str) {
        if let Some(s) = self.smime.get(from).cloned() {
            self.smime.insert(to.to_string(), s);
            self.save_smime(to);
        }
    }

    /// An account's S/MIME settings.
    pub fn smime_settings(&self, account: &str) -> SmimeSettings {
        self.smime.get(account).cloned().unwrap_or_default()
    }

    /// The account's certificate, when it has one.
    pub fn identity(&self, account: &str) -> Option<smime::CertInfo> {
        self.smime.get(account).and_then(|s| s.chain.first()).and_then(|c| smime::cert::info(c).ok())
    }

    /// The account's older certificates, kept to read mail encrypted to them, newest first.
    pub fn older_identities(&self, account: &str) -> Vec<smime::CertInfo> {
        self.smime.get(account).map(|s| s.older.iter().filter_map(|c| smime::cert::info(c).ok()).collect()).unwrap_or_default()
    }

    /// Forget an older certificate (`fingerprint`, its [`smime::CertInfo::fingerprint`]) and its
    /// key: mail encrypted to it can't be read any more.
    pub fn forget_older_identity(&mut self, account: &str, fingerprint: &str) -> CmdResult {
        let config = self.account(account).map(|a| a.config.clone()).ok_or_else(|| CmdError::Params(format!("no account `{account}`")))?;
        let s = self.smime.entry(account.to_string()).or_default();
        let before = s.older.len();
        s.older.retain(|c| smime::cert::info(c).map(|i| !i.fingerprint.eq_ignore_ascii_case(fingerprint.trim())).unwrap_or(true));
        if s.older.len() == before {
            return Err(CmdError::Params(format!("no older certificate `{fingerprint}`")));
        }
        self.jobs.push(Job::ForgetOlderIdentity { account: config, fingerprint: fingerprint.trim().to_uppercase() });
        self.save_smime(account);
        Ok(serde_json::json!({ "forgotten": fingerprint }))
    }

    /// Sign and encrypt with an older certificate again; the one in use is kept for reading.
    pub fn use_older_identity(&mut self, account: &str, fingerprint: &str) -> CmdResult {
        let config = self.account(account).map(|a| a.config.clone()).ok_or_else(|| CmdError::Params(format!("no account `{account}`")))?;
        if !self.older_identities(account).iter().any(|i| i.fingerprint.eq_ignore_ascii_case(fingerprint.trim())) {
            return Err(CmdError::Params(format!("no older certificate `{fingerprint}`")));
        }
        self.jobs.push(Job::UseOlderIdentity { account: config, fingerprint: fingerprint.trim().to_uppercase() });
        Ok(serde_json::json!({ "using": fingerprint }))
    }

    /// The roots this computer trusts for email (the system's, from the app).
    pub fn set_trust_roots(&mut self, roots: Vec<Vec<u8>>) {
        self.trust_roots = roots;
    }

    /// The roots a signer's chain may reach to be trusted: this computer's, and the root of each
    /// certificate the user imported (a `.p12` from an authority this computer doesn't know, a
    /// company's own one, brings it: importing it is trusting it, as other mail programs ask).
    fn anchors(&self) -> Vec<Vec<u8>> {
        let mut roots = self.trust_roots.clone();
        for s in self.smime.values() {
            for c in s.chain.iter().skip(1).filter(|c| smime::cert::self_signed(c)) {
                if !roots.contains(c) {
                    roots.push(c.clone());
                }
            }
        }
        roots
    }

    /// Keep the certificate and key in the `.p12` file at `path` for `account`.
    pub fn import_identity(&mut self, account: &str, path: &str, password: Secret) -> CmdResult {
        let data = crate::cmd::read_capped(path, 1 << 20)?;
        self.import_identity_data(account, data, password)
    }

    /// [`Session::import_identity`] from the file's bytes (the browser's picker gives no path).
    /// Empty: the one the browser kept, unlocked with `password`.
    pub fn import_identity_data(&mut self, account: &str, data: Vec<u8>, password: Secret) -> CmdResult {
        let config = self.account(account).map(|a| a.config.clone()).ok_or_else(|| CmdError::Params(format!("no account `{account}`")))?;
        if data.len() > 1 << 20 {
            return Err(CmdError::Params("that file is too big for a certificate".into()));
        }
        self.keys_coming.insert(account.to_string());
        self.jobs.push(Job::ImportIdentity { account: config, data, password });
        Ok(serde_json::json!({ "importing": account }))
    }

    /// Forget the account's certificate (and the keychain's key); older ones kept for reading stay.
    pub fn forget_identity(&mut self, account: &str) -> CmdResult {
        let config = self.account(account).map(|a| a.config.clone()).ok_or_else(|| CmdError::Params(format!("no account `{account}`")))?;
        self.jobs.push(Job::ForgetIdentity { account: config });
        let s = self.smime.entry(account.to_string()).or_default();
        s.chain.clear();
        s.sign = false;
        s.encrypt = false;
        self.save_smime(account);
        Ok(serde_json::json!({ "forgotten": account }))
    }

    /// Whether new messages from `account` are signed or encrypted.
    pub fn set_smime_defaults(&mut self, account: &str, sign: Option<bool>, encrypt: Option<bool>, keep_subject: Option<bool>) -> CmdResult {
        if self.account(account).is_none() {
            return Err(CmdError::Params(format!("no account `{account}`")));
        }
        let has = self.identity(account).is_some();
        let s = self.smime.entry(account.to_string()).or_default();
        if (sign == Some(true) || encrypt == Some(true)) && !has {
            return Err(CmdError::Disabled("import a certificate for the account first".into()));
        }
        if let Some(v) = sign {
            s.sign = v;
        }
        if let Some(v) = encrypt {
            s.encrypt = v;
        }
        if let Some(v) = keep_subject {
            s.keep_subject = v;
        }
        let out = serde_json::json!({ "sign": s.sign, "encrypt": s.encrypt, "keepSubject": s.keep_subject });
        self.save_smime(account);
        Ok(out)
    }

    /// A new message takes its account's settings.
    pub(super) fn smime_defaults(&self, c: &mut Compose) {
        let s = self.smime_settings(&c.account);
        if !s.chain.is_empty() {
            c.sign |= s.sign;
            c.encrypt |= s.encrypt;
        }
        self.encryption_follows(c);
    }

    /// What `raw` shows once its protection is taken off, and what that protection was: a
    /// signature checked, the content inside an encryption (when it's been decrypted; if not, it's
    /// asked for and the message stays as it is until it comes). `key` is the message.
    pub(super) fn unwrap<'a>(&mut self, key: &MessageKey, raw: &'a [u8]) -> (std::borrow::Cow<'a, [u8]>, Option<Security>) {
        if !mime::smime::is_protected(raw) {
            return (std::borrow::Cow::Borrowed(raw), None);
        }
        let mut cur = raw.to_vec();
        let mut sec = Security::default();
        let mut any = false;
        for _ in 0..4 {
            match mime::smime::protection(&cur) {
                // Not S/MIME: OpenPGP, perhaps.
                mime::smime::Protection::None => match self.unwrap_pgp(key, &cur, &mut sec) {
                    pgp::Step::Not => break,
                    pgp::Step::Next(next) => {
                        any = true;
                        cur = next;
                    }
                    pgp::Step::Stop => {
                        any = true;
                        break;
                    }
                },
                mime::smime::Protection::Signed { content, signature } => {
                    any = true;
                    let check = &mut |s: &mut Session, from: &str| s.check_signature(&key.account, &signature, Some(&content), from);
                    cur = self.take_off(&cur, &content, &mut sec, check);
                }
                mime::smime::Protection::Opaque(cms) => {
                    any = true;
                    let check = &mut |s: &mut Session, from: &str| s.check_signature(&key.account, &cms, None, from);
                    match smime::carried(&cms) {
                        Ok(content) => cur = self.take_off(&cur, &content, &mut sec, check),
                        Err(_) => {
                            if sec.signed.is_none() {
                                sec.signed = Some(check(self, &sender(&cur)));
                            }
                            break;
                        }
                    }
                }
                mime::smime::Protection::Encrypted(cms) => {
                    any = true;
                    // One encryption is decrypted; another inside it stays as it is.
                    if sec.lock.is_some() {
                        break;
                    }
                    if let Some((entity, authenticated)) = self.opened.get(key) {
                        sec.lock = Some(Lock::Open { authenticated: *authenticated });
                        let (next, headers) = mime::smime::with_entity_protected(&cur, entity);
                        sec.headers |= headers;
                        sec.claimed_from = claimed(&cur, entity).or(sec.claimed_from.take());
                        cur = next;
                        continue;
                    }
                    sec.lock = Some(match self.decrypt_errors.get(key) {
                        Some(e) => Lock::Failed(e.clone()),
                        None => self.ask_decrypt(key, cms),
                    });
                    break;
                }
            }
        }
        // Header fields inside were protected by an encryption that opened or a signature that
        // holds: inside anything else they're only what someone wrote there.
        let holds = matches!(sec.signed.as_ref().map(|s| &s.seal), Some(Seal::Trusted | Seal::Untrusted(_) | Seal::Unverified));
        sec.headers &= holds || matches!(sec.lock, Some(Lock::Open { .. }));
        // A key it brought replaced the sender's: said on it, once; and on what that key signs,
        // until the user confirms it.
        sec.key_changed = self.key_change_shown(key);
        sec.key_changed |= sec.pgp && self.signed_with_a_changed_key(&key.account, &sender(&cur), sec.signed.as_ref());
        (std::borrow::Cow::Owned(cur), (any || sec.key_changed).then_some(sec))
    }

    /// One layer of a message taken off: `cur` with `entity`, what its signature or encryption
    /// held, in place of its content. `check` checks this layer's signature for a sender's
    /// address; it's what `sec` says of the message when nothing outside it was signed.
    ///
    /// The signature vouches for the sender shown. An entity can name another sender than the one
    /// its message came from (header protection): that one is shown only when the signature is
    /// trusted for them. Otherwise the sender stays the one it came from, and the signature is
    /// checked for that one: signing an entity that says "From: the director" proves nothing.
    fn take_off(&mut self, cur: &[u8], entity: &[u8], sec: &mut Security, check: &mut dyn FnMut(&mut Session, &str) -> SignedBy) -> Vec<u8> {
        let outside = sender(cur);
        let inside = mime::smime::sender_inside(entity).filter(|a| *a != outside);
        let mut theirs = false;
        if sec.signed.is_none() {
            let for_inside = inside.as_deref().map(|a| check(self, a)).filter(|by| by.seal == Seal::Trusted);
            theirs = for_inside.is_some();
            sec.signed = Some(match for_inside {
                Some(by) => by,
                None => check(self, &outside),
            });
        }
        let (next, headers) = put_back(cur, entity, theirs);
        sec.headers |= headers;
        sec.sender_inside |= theirs;
        // The one named inside, shown from outside: said beside it; confirmed, nothing to say.
        sec.claimed_from = if theirs { None } else { inside.or(sec.claimed_from.take()) };
        next
    }

    /// Whether message `key`, as it's shown, shows the sender named inside it
    /// ([`Security::sender_inside`]).
    fn shows_sender_inside(&self, key: &MessageKey) -> bool {
        self.reading.iter().chain(&self.windows).filter(|r| r.key == *key).any(|r| r.security.as_ref().is_some_and(|s| s.sender_inside))
    }

    fn ask_decrypt(&mut self, key: &MessageKey, cms: Vec<u8>) -> Lock {
        let Some(config) = self.account(&key.account).map(|a| a.config.clone()) else { return Lock::Failed("its account is gone".into()) };
        if self.identity(&key.account).is_none() && self.smime.get(&key.account).is_none_or(|s| s.older.is_empty()) {
            return Lock::Failed("this account has no certificate to decrypt it with (File › Info › Security)".into());
        }
        if let Some(ask) = self.ask_opening(key) {
            self.jobs.push(Job::Decrypt { account: config, key: key.clone(), cms, ask });
        }
        Lock::Opening
    }

    /// A signature checked: whether it holds, and whether its certificate is to be trusted for
    /// mail from `from`. A certificate trusted for its sender is remembered, to encrypt to them:
    /// never one that isn't (anyone can sign with a certificate they made in someone's name).
    fn check_signature(&mut self, account: &str, cms: &[u8], content: Option<&[u8]>, from: &str) -> SignedBy {
        match smime::verify(cms, content) {
            Ok((signed, _)) => {
                let roots = self.anchors();
                let (mut problems, path) = smime::cert::check_with_path(&signed.signer, &signed.certs, &roots, self.clock.now, from)
                    .unwrap_or_else(|_| (vec![smime::Problem::UnknownIssuer], Vec::new()));
                let revocation = self.revocation_of(&path, &mut problems);
                if problems.is_empty() && !from.is_empty() {
                    self.remember_cert(account, from, &signed, path.get(1..).unwrap_or_default());
                }
                SignedBy {
                    seal: if problems.is_empty() { Seal::Trusted } else { Seal::Untrusted(problems) },
                    cert: smime::cert::info(&signed.signer).ok(),
                    key: None,
                    learnt: None,
                    at: signed.signed_at,
                    weak: signed
                        .weak
                        .iter()
                        .map(|w| match w {
                            smime::Weakness::Sha1 => Weakness::Sha1,
                            smime::Weakness::ShortKey(bits) => Weakness::ShortKey(*bits),
                        })
                        .collect(),
                    revocation,
                }
            }
            Err(e) => SignedBy {
                seal: Seal::Broken(match e {
                    smime::Error::BadSignature => "the message was changed after it was signed, or the signature isn't the sender's".into(),
                    smime::Error::ShortSignature => SHORT_KEY_SIGNATURE.into(),
                    other => other.to_string(),
                }),
                cert: None,
                key: None,
                learnt: None,
                at: None,
                weak: Vec::new(),
                revocation: None,
            },
        }
    }

    /// The certificate `signed` came with is the one to encrypt to `from` with, unless the one
    /// kept for them is newer and still good to encrypt to: an old message read again (signed
    /// with the certificate they had before) put that one back, and the next message to them
    /// was encrypted to it. A certificate only for signing (ML-DSA's) isn't one to encrypt to:
    /// the one kept, if any, stays.
    fn remember_cert(&mut self, account: &str, from: &str, signed: &smime::Signed, issuers: &[Vec<u8>]) {
        if !smime::cert::encrypts_to(&signed.signer) {
            return;
        }
        let now = self.clock.now;
        let since = |cert: &[u8]| smime::cert::info(cert).map_or(i64::MIN, |i| i.not_before);
        let kept = self.smime.get(account).and_then(|s| s.known.get(from)).filter(|k| k.cert != signed.signer);
        if kept.is_some_and(|k| since(&signed.signer) < since(&k.cert) && self.still_good(k, from)) {
            return;
        }
        let s = self.smime.entry(account.to_string()).or_default();
        let known = KnownCert { cert: signed.signer.clone(), chain: issuers.to_vec(), directory: false, gcm: signed.reads_gcm(), seen: now };
        let changed = s.known.get(from).is_none_or(|k| k.cert != known.cert || k.gcm != known.gcm || k.chain != known.chain || k.directory);
        // At most a few thousand people; the oldest seen goes first.
        if s.known.len() >= 5000
            && !s.known.contains_key(from)
            && let Some(oldest) = s.known.iter().min_by_key(|(_, k)| k.seen).map(|(e, _)| e.clone())
        {
            s.known.remove(&oldest);
        }
        s.known.insert(from.to_string(), known);
        if changed {
            self.save_smime(account);
        }
    }

    /// The certificate to encrypt to `email` with, and whether they read AES-GCM.
    fn cert_for(&self, account: &str, email: &str) -> Option<(Vec<u8>, bool)> {
        let email = email.trim().to_lowercase();
        let s = self.smime.get(account)?;
        // The account's own address: its own certificate.
        if self.account(account).is_some_and(|a| a.config.email.trim().eq_ignore_ascii_case(&email)) {
            return self.own_encryption_cert(account).map(|c| (c, true));
        }
        let k = s.known.get(&email)?;
        self.still_good(k, &email).then(|| (k.cert.clone(), k.gcm))
    }

    /// The account's own certificate mail is encrypted to (its Sent copy, mail to oneself): the
    /// one in use when it can be, else the newest kept beside it that can, in date. Post-quantum
    /// keys come one per use: ML-DSA's signs, ML-KEM's decrypts.
    pub(super) fn own_encryption_cert(&self, account: &str) -> Option<Vec<u8>> {
        let s = self.smime.get(account)?;
        smime::cert::own_encryption(s.chain.first()?, &s.older, self.clock.now).map(<[u8]>::to_vec)
    }

    /// Whether `k`, kept for `email`, can still be encrypted to: not withdrawn, and the address
    /// book's in date; one a message brought is checked again, as it was when it came: still
    /// trusted for that address today (a file written before only trusted ones were kept may
    /// hold others).
    fn still_good(&self, k: &KnownCert, email: &str) -> bool {
        if self.revocation.withdrawn(&k.cert) {
            return false;
        }
        if k.directory {
            smime::cert::info(&k.cert).is_ok_and(|i| i.not_before <= self.clock.now && self.clock.now <= i.not_after)
        } else {
            smime::cert::check(&k.cert, &k.chain, &self.anchors(), self.clock.now, email).is_ok_and(|problems| problems.is_empty())
        }
    }

    /// The address book's answer: for each address, its certificate for now (made out to that
    /// address, valid today, one that can be encrypted to, the last to run out) is kept as one
    /// from a signed message would be.
    fn directory_certificates(&mut self, account: &str, found: Vec<(String, Vec<Vec<u8>>)>, error: Option<String>) {
        let now = self.clock.now;
        let s = self.smime.entry(account.to_string()).or_default();
        if let Some(e) = error {
            // Asked again at the next try.
            s.looked_up.retain(|_, waiting| !*waiting);
            log::warn!("{account}: the address book's certificates: {e}");
            self.notice("The Exchange address book couldn't be searched for certificates.", true);
            return;
        }
        let (mut kept, mut none) = (0, 0);
        for (email, certs) in found {
            let email = email.trim().to_lowercase();
            let best = certs
                .into_iter()
                .filter_map(|c| smime::cert::info(&c).ok().map(|i| (c, i)))
                .filter(|(c, i)| i.emails.contains(&email) && i.not_before <= now && now <= i.not_after && smime::cert::encrypts_to(c))
                .max_by_key(|(_, i)| i.not_after);
            s.looked_up.insert(email.clone(), false);
            match best {
                Some((cert, _)) => {
                    s.known.insert(email, KnownCert { cert, chain: Vec::new(), directory: true, gcm: false, seen: now });
                    kept += 1;
                }
                None => none += 1,
            }
        }
        if kept > 0 {
            self.save_smime(account);
            self.notice("Certificates found in the Exchange address book: the message can be sent encrypted.", false);
        }
        if none > 0 {
            self.notice("Some recipients have no certificate in the Exchange address book: mail to them can't be encrypted.", true);
        }
    }

    pub(super) fn apply_smime(&mut self, e: Event) {
        match e {
            Event::DirectoryCertificates { account, found, error } => self.directory_certificates(&account, found, error),
            Event::Identity { account, chain, older, for_reading, error } => match error {
                Some(e) => self.notice_with("The certificate couldn't be kept: {error}", &[("error", &e)], true),
                None => {
                    let s = self.smime.entry(account.clone()).or_default();
                    // The one just kept for reading is put first among the older ones.
                    let reading = older.first().filter(|_| for_reading).cloned();
                    let signed_before = s.chain.first().map(|c| smime::cert::signs(c));
                    s.older = older;
                    if !chain.is_empty() {
                        s.chain = chain;
                    }
                    let signs = s.chain.first().is_some_and(|c| smime::cert::signs(c));
                    // A first certificate that signs (or one after one that only decrypted) is
                    // imported to be used: new messages are signed from now on. A renewal or a
                    // swap keeps what the user chose.
                    if signed_before != Some(true) && signs && reading.is_none() {
                        s.sign = true;
                    }
                    let signing = s.sign;
                    self.save_smime(&account);
                    // Mail that couldn't be read for want of a key is tried again (the one shown at once).
                    let failed: Vec<MessageKey> = self.decrypt_errors.drain().map(|(k, _)| k).collect();
                    for k in failed {
                        self.show_again(&k);
                    }
                    let who = |i: smime::CertInfo| i.emails.first().cloned().unwrap_or(i.name);
                    let decrypts_only = reading.as_ref().is_some_and(|c| !smime::cert::signs(c));
                    match reading.and_then(|c| smime::cert::info(&c).ok()) {
                        // A key per use: the one that decrypts beside the one that signs.
                        Some(beside) if decrypts_only => {
                            let until = quatrelle_model::dates::full_time(beside.not_after, &self.clock);
                            self.notice_with(
                                "The certificate for {who} (valid until {until}) only decrypts: it's kept beside the one that signs, to read mail encrypted to it",
                                &[("who", &who(beside)), ("until", &until)],
                                false,
                            );
                        }
                        Some(old) => {
                            let until = quatrelle_model::dates::full_time(old.not_after, &self.clock);
                            self.notice_with(
                                "The certificate for {who} (valid until {until}) is older than the one in use, so it's kept to read mail encrypted to it",
                                &[("who", &who(old)), ("until", &until)],
                                false,
                            );
                        }
                        None => {
                            let who = self.identity(&account).map(who).unwrap_or_default();
                            if !signs {
                                self.notice_with("Your certificate for {who} is ready: it decrypts mail sent to it", &[("who", &who)], false);
                            } else if signing {
                                self.notice_with("Your certificate for {who} is ready: new messages are signed", &[("who", &who)], false);
                            } else {
                                self.notice_with("Your certificate for {who} is ready: it signs and encrypts from now on", &[("who", &who)], false);
                            }
                        }
                    }
                }
            },
            Event::Protected { account: _, id, raw, error } => {
                let Some(p) = self.protecting.remove(&id) else { return };
                match (raw, error) {
                    (Some(raw), None) => {
                        if let Err(e) = self.deliver(&p.compose, raw.into_bytes(), p.from, p.recipients) {
                            self.send_problem(id, e.to_string());
                        }
                    }
                    (_, e) => self.send_problem(id, format!("it couldn't be signed or encrypted: {}", e.unwrap_or_default())),
                }
            }
            Event::Decrypted { key, ask, content, authenticated, error } => {
                // One no longer asked for (the Outbox's rows moved meanwhile) is another's now.
                if !self.decrypt_awaited(&key, ask) {
                    return;
                }
                match (content, error) {
                    (Some(entity), None) => self.keep_opened(&key, entity.into_bytes(), authenticated),
                    (_, e) => {
                        self.decrypt_errors.insert(key.clone(), e.unwrap_or_else(|| "it can't be decrypted".into()));
                    }
                }
                // Shown again, now with what was inside.
                self.show_again(&key);
            }
            Event::Revocation { cert, status } => self.heard_revocation(cert, status),
            Event::HeldKeys { keys, error } => self.heard_held_keys(keys, error),
            e @ (Event::PgpKeys { .. } | Event::PgpDecrypted { .. } | Event::PgpBackedUp { .. }) => self.apply_pgp(e),
            _ => {}
        }
    }

    /// A message shown (in the reading pane or a window of its own) shown again, its protection
    /// taken off and checked anew.
    pub(crate) fn show_again(&mut self, key: &MessageKey) {
        let shown = self.reading.as_ref().is_some_and(|r| r.key == *key) || self.windows.iter().any(|w| w.key == *key);
        if shown && let Some(raw) = self.cached_source(key) {
            for w in self.windows.iter_mut().filter(|w| w.key == *key) {
                w.parsed = None;
            }
            self.show_body(key, &raw);
        }
    }

    /// The message being written (or set aside) `id` couldn't go: said over it.
    fn send_problem(&mut self, id: u64, error: String) {
        // Closed while it was being signed or encrypted: open again, to be sent again or kept.
        self.back_from_sent_away(id);
        let mut found = false;
        for c in self.compose.iter_mut().chain(self.composes.iter_mut()).filter(|c| c.id == id) {
            c.sending = false;
            c.error = Some(error.clone());
            found = true;
        }
        if !found {
            self.notice_with("A message couldn't be sent: {error}", &[("error", &error)], true);
        }
    }

    /// Whether the message shown is one that was encrypted (nothing from the web loads in it).
    pub(super) fn reading_encrypted(&self) -> bool {
        self.reading.as_ref().and_then(|r| r.security.as_ref()).is_some_and(|s| s.lock.is_some())
    }

    /// Whether the open message `key` (read, or in a window of its own) was encrypted: nothing
    /// of it, or of what came attached to it, loads from the web.
    pub fn opened_encrypted(&self, key: &MessageKey) -> bool {
        self.reading.iter().chain(&self.windows).find(|r| &r.key == key).and_then(|r| r.security.as_ref()).is_some_and(|s| s.lock.is_some())
    }
}
