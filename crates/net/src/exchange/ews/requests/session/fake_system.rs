// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests only: the system's Kerberos replaced, host by host, by one that a test sets
//! ([`set`]). None set for a host: [`Refusal::Unsupported`], so that a test never reaches the
//! real session of the computer it runs on. [`Domain`] is a session signed in to the fake KDC,
//! its tokens the real ones of [`KerberosContext`]: the fake Exchange checks them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use quatrelle_shield::Zeroizing;
use quatrelle_shield::logon::Refusal;

use crate::exchange::kerberos::{KdcClient, KerberosContext};
use crate::fakes::fake_ews::{FakeKdc, PASSWORD_STR};

type Token = Zeroizing<Vec<u8>>;

/// A system's side of one sign-in.
pub(crate) trait Answers: Send {
    fn answer(&mut self, token: &[u8]) -> Result<Option<Token>, Refusal>;
}

/// A system's Kerberos, for the hosts it's set for.
pub(crate) trait System: Send + Sync {
    fn begin(&self, host: &str, binding: Option<&[u8]>) -> Result<(Box<dyn Answers>, Token), Refusal>;
}

static SYSTEMS: LazyLock<Mutex<HashMap<String, Arc<dyn System>>>> = LazyLock::new(Default::default);

/// `host`'s sign-ins go to `system` from now on. A test uses a host name of its own.
pub(crate) fn set(host: &str, system: Arc<dyn System>) {
    SYSTEMS.lock().unwrap_or_else(PoisonError::into_inner).insert(host.to_string(), system);
}

/// What stands for [`quatrelle_shield::logon::Logon`].
pub(crate) struct Logon(Box<dyn Answers>);

impl Logon {
    pub(crate) fn begin(host: &str, binding: Option<&[u8]>) -> Result<(Logon, Token), Refusal> {
        let system = SYSTEMS.lock().unwrap_or_else(PoisonError::into_inner).get(host).cloned();
        let (answers, token) = system.ok_or(Refusal::Unsupported)?.begin(host, binding)?;
        Ok((Logon(answers), token))
    }

    pub(crate) fn answer(&mut self, token: &[u8]) -> Result<Option<Token>, Refusal> {
        self.0.answer(token)
    }
}

/// A session signed in to the fake KDC's domain (`ana@EXAMPLE.ORG`), or not any more.
pub(crate) struct Domain {
    kdc: Vec<(String, u16)>,
    /// Whether the session has a ticket.
    pub(crate) ticket: AtomicBool,
    /// The sign-ins begun, and the server's answers given.
    pub(crate) begun: AtomicUsize,
    pub(crate) answered: AtomicUsize,
    /// The hosts a token was asked for, and the bindings.
    pub(crate) hosts: Mutex<Vec<String>>,
    pub(crate) bindings: Mutex<Vec<Option<Vec<u8>>>>,
    /// The next this-many answers of the server ask for a further token (as the clock's
    /// correction does): a new one is made for each.
    pub(crate) more: Arc<AtomicUsize>,
}

impl Domain {
    pub(crate) fn of(kdc: &FakeKdc) -> Arc<Domain> {
        Arc::new(Domain {
            kdc: vec![("127.0.0.1".to_string(), kdc.port())],
            ticket: AtomicBool::new(true),
            begun: AtomicUsize::new(0),
            answered: AtomicUsize::new(0),
            hosts: Mutex::default(),
            bindings: Mutex::default(),
            more: Arc::default(),
        })
    }

    pub(crate) fn begun(&self) -> usize {
        self.begun.load(Ordering::SeqCst)
    }
}

/// A token for `host` from the fake KDC, and what checks the answer to it.
fn token(kdcs: &[(String, u16)], host: &str, binding: Option<&[u8]>) -> Result<(KerberosContext, KdcClient, Token), Refusal> {
    let kdc = KdcClient::new(kdcs.to_vec()).with_timeouts(Duration::from_secs(2), Duration::from_secs(3));
    let mut ctx = KerberosContext::new("ana@EXAMPLE.ORG", PASSWORD_STR, host, &kdc).map_err(|_| Refusal::Other(1))?;
    let token = ctx.first_token(&kdc, binding).map_err(|_| Refusal::Unreachable)?;
    Ok((ctx, kdc, Zeroizing::new(token.to_vec())))
}

struct UnderWay {
    ctx: KerberosContext,
    kdc: KdcClient,
    kdcs: Vec<(String, u16)>,
    host: String,
    binding: Option<Vec<u8>>,
    more: Arc<AtomicUsize>,
}

impl Answers for UnderWay {
    fn answer(&mut self, answer: &[u8]) -> Result<Option<Token>, Refusal> {
        if self.more.load(Ordering::SeqCst) > 0 {
            self.more.fetch_sub(1, Ordering::SeqCst);
            let (ctx, kdc, next) = token(&self.kdcs, &self.host, self.binding.as_deref())?;
            (self.ctx, self.kdc) = (ctx, kdc);
            return Ok(Some(next));
        }
        self.ctx.finish(answer, &self.kdc).map(|()| None).map_err(|_| Refusal::Refused)
    }
}

struct Counted {
    under_way: UnderWay,
    domain: Arc<Domain>,
}

impl Answers for Counted {
    fn answer(&mut self, answer: &[u8]) -> Result<Option<Token>, Refusal> {
        self.domain.answered.fetch_add(1, Ordering::SeqCst);
        self.under_way.answer(answer)
    }
}

impl System for Arc<Domain> {
    fn begin(&self, host: &str, binding: Option<&[u8]>) -> Result<(Box<dyn Answers>, Token), Refusal> {
        self.begun.fetch_add(1, Ordering::SeqCst);
        self.hosts.lock().unwrap().push(host.to_string());
        self.bindings.lock().unwrap().push(binding.map(<[u8]>::to_vec));
        if !self.ticket.load(Ordering::SeqCst) {
            return Err(Refusal::NoTicket);
        }
        let (ctx, kdc, first) = token(&self.kdc, host, binding)?;
        let under_way =
            UnderWay { ctx, kdc, kdcs: self.kdc.clone(), host: host.to_string(), binding: binding.map(<[u8]>::to_vec), more: Arc::clone(&self.more) };
        Ok((Box::new(Counted { under_way, domain: Arc::clone(self) }), first))
    }
}

/// A system that always refuses, for this reason.
pub(crate) struct Refuses(pub(crate) Refusal);

impl System for Refuses {
    fn begin(&self, _: &str, _: Option<&[u8]>) -> Result<(Box<dyn Answers>, Token), Refusal> {
        Err(self.0)
    }
}
