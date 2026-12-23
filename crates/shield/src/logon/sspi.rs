// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session's ticket through Windows' SSPI: the session's own credentials, never a password.
//! `Negotiate` first, as a browser does; when it picks NTLM (it says so to no one), its token is
//! wiped, and `Kerberos` alone is asked: it gives a token, or the reason there is none.

use std::ffi::c_void;
use std::ptr::null;

use windows_sys::Win32::Foundation::{
    SEC_E_CONTEXT_EXPIRED, SEC_E_DOWNGRADE_DETECTED, SEC_E_KDC_UNABLE_TO_REFER, SEC_E_LOGON_DENIED, SEC_E_NO_AUTHENTICATING_AUTHORITY,
    SEC_E_NO_CREDENTIALS, SEC_E_NO_KERB_KEY, SEC_E_OK, SEC_E_SECPKG_NOT_FOUND, SEC_E_TARGET_UNKNOWN, SEC_E_TIME_SKEW, SEC_E_TOO_MANY_PRINCIPALS,
    SEC_E_WRONG_PRINCIPAL, SEC_I_CONTINUE_NEEDED,
};
use windows_sys::Win32::Security::Authentication::Identity::{
    AcquireCredentialsHandleW, DeleteSecurityContext, FreeCredentialsHandle, ISC_REQ_MUTUAL_AUTH, ISC_RET_MUTUAL_AUTH, InitializeSecurityContextW,
    SECBUFFER_CHANNEL_BINDINGS, SECBUFFER_TOKEN, SECBUFFER_VERSION, SECPKG_CRED_OUTBOUND, SECURITY_NATIVE_DREP, SecBuffer, SecBufferDesc,
};
use windows_sys::Win32::Security::Credentials::SecHandle;
use zeroize::Zeroizing;

use super::{LONGEST, Refusal, Step, kerberos_only};

/// A sign-in's context and credentials in Windows.
pub(super) struct Context {
    credentials: SecHandle,
    /// `None` until the first step makes it.
    context: Option<SecHandle>,
    /// `HTTP/<host>`, ended by a zero.
    target: Vec<u16>,
    /// `SEC_CHANNEL_BINDINGS` and what follows it.
    binding: Option<Vec<u8>>,
}

impl Drop for Context {
    fn drop(&mut self) {
        if let Some(context) = self.context.take() {
            // SAFETY: a context Windows made, closed once.
            unsafe { DeleteSecurityContext(&context) };
        }
        // SAFETY: credentials Windows gave ([`Context::new`]), released once, after the context.
        unsafe { FreeCredentialsHandle(&self.credentials) };
    }
}

/// No context: what Windows calls an invalid handle, and never gives.
const NONE: SecHandle = SecHandle { dwLower: usize::MAX, dwUpper: usize::MAX };

/// Whether Windows wrote a context there.
fn is_one(handle: &SecHandle) -> bool {
    !matches!((handle.dwLower, handle.dwUpper), (usize::MAX, usize::MAX) | (0, 0))
}

/// `text` as Windows takes it, ended by a zero.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// `SEC_CHANNEL_BINDINGS` with no addresses, then the application's data: its eight fields are 32
/// bytes, and the data begins right after.
fn channel_bindings(data: &[u8]) -> Vec<u8> {
    const HEAD: u32 = 32;
    let length = u32::try_from(data.len()).unwrap_or(0);
    let mut out = Vec::with_capacity(data.len().saturating_add(32));
    for field in [0, 0, HEAD, 0, 0, HEAD, length, HEAD] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(data);
    out
}

pub(super) fn begin(host: &str, binding: Option<&[u8]>) -> Result<(Context, Zeroizing<Vec<u8>>), Refusal> {
    let negotiated = Context::new("Negotiate", host, binding).and_then(|mut c| c.exchange(None).map(|step| (c, step)));
    let said = match negotiated {
        Ok((context, step)) if kerberos_only(&step.token) => return Ok((context, step.token)),
        // NTLM, picked without a word: dropped here, wiped and never sent.
        Ok(_) => 0,
        // No controller answers: asked again, it would only be waited for twice.
        Err(code) if refusal(code) == Refusal::Unreachable => {
            log::info!("logon: no domain controller answers (SSPI {code:#x})");
            return Err(Refusal::Unreachable);
        }
        Err(code) => code,
    };
    let kerberos = Context::new("Kerberos", host, binding).and_then(|mut c| c.exchange(None).map(|step| (c, step)));
    match kerberos {
        Ok((context, step)) if kerberos_only(&step.token) => Ok((context, step.token)),
        Ok(_) => Err(Refusal::Refused),
        Err(code) => {
            log::info!("logon: no Kerberos token from the session (SSPI {code:#x}; negotiating: {said:#x})");
            Err(refusal(code))
        }
    }
}

impl Context {
    /// The session's credentials for `package`.
    fn new(package: &str, host: &str, binding: Option<&[u8]>) -> Result<Context, i32> {
        let package = wide(package);
        let mut credentials = SecHandle::default();
        let mut expiry = 0i64;
        // SAFETY: the package's name is a live string ended by a zero, only read. The nulls ask for
        // the session's own credentials. The two outputs are live values of the types it writes.
        let code = unsafe {
            AcquireCredentialsHandleW(null(), package.as_ptr(), SECPKG_CRED_OUTBOUND, null(), null(), None, null(), &mut credentials, &mut expiry)
        };
        if code != SEC_E_OK {
            return Err(code);
        }
        Ok(Context { credentials, context: None, target: wide(&format!("HTTP/{host}")), binding: binding.map(channel_bindings) })
    }

    /// One step: the server's token in (none at first), ours out.
    fn exchange(&mut self, input: Option<&[u8]>) -> Result<Step, i32> {
        let reading = |kind: u32, bytes: &[u8]| SecBuffer {
            cbBuffer: u32::try_from(bytes.len()).unwrap_or(0),
            BufferType: kind,
            // Only read by the call, though the field is the same for what's written.
            pvBuffer: bytes.as_ptr().cast_mut().cast::<c_void>(),
        };
        let mut given = Vec::with_capacity(2);
        if let Some(token) = input {
            given.push(reading(SECBUFFER_TOKEN, token));
        }
        if let Some(binding) = &self.binding {
            given.push(reading(SECBUFFER_CHANNEL_BINDINGS, binding));
        }
        let given_desc =
            SecBufferDesc { ulVersion: SECBUFFER_VERSION, cBuffers: u32::try_from(given.len()).unwrap_or(0), pBuffers: given.as_mut_ptr() };
        let mut room = Zeroizing::new(vec![0u8; LONGEST]);
        let mut taken =
            SecBuffer { cbBuffer: u32::try_from(LONGEST).unwrap_or(0), BufferType: SECBUFFER_TOKEN, pvBuffer: room.as_mut_ptr().cast::<c_void>() };
        let mut taken_desc = SecBufferDesc { ulVersion: SECBUFFER_VERSION, cBuffers: 1, pBuffers: &mut taken };
        let mut next = self.context.unwrap_or(NONE);
        let (mut flags, mut expiry) = (0u32, 0i64);
        // SAFETY: every pointer is to a live value of the type the function takes, or null where it
        // may be: no context at the first step, no input when there's none. The input buffers and
        // the target are only read; the output buffer is `room`, of the length given. None is kept.
        let code = unsafe {
            InitializeSecurityContextW(
                &self.credentials,
                self.context.as_ref().map_or(null(), std::ptr::from_ref),
                self.target.as_ptr(),
                ISC_REQ_MUTUAL_AUTH,
                0,
                SECURITY_NATIVE_DREP,
                if given.is_empty() { null() } else { &given_desc },
                0,
                &mut next,
                &mut taken_desc,
                &mut flags,
                &mut expiry,
            )
        };
        // Whatever came of it: one made or changed by a step that failed is closed on drop, once.
        self.context = is_one(&next).then_some(next);
        if code != SEC_E_OK && code != SEC_I_CONTINUE_NEEDED {
            return Err(code);
        }
        let over = code == SEC_E_OK;
        if over && flags & ISC_RET_MUTUAL_AUTH == 0 {
            // Over without the server having proved anything.
            return Err(SEC_E_WRONG_PRINCIPAL);
        }
        let written = usize::try_from(taken.cbBuffer).unwrap_or(0).min(LONGEST);
        let token = Zeroizing::new(room.get(..written).unwrap_or_default().to_vec());
        Ok(Step { token, done: over })
    }

    pub(super) fn step(&mut self, token: &[u8]) -> Result<Step, Refusal> {
        self.exchange(Some(token)).map_err(|code| {
            log::info!("logon: the server's answer doesn't verify (SSPI {code:#x})");
            // Whatever Windows found wrong, it is the server's answer: only a clock is told apart.
            if refusal(code) == Refusal::Skew { Refusal::Skew } else { Refusal::Refused }
        })
    }
}

/// What a failure means, from Windows' own code.
fn refusal(code: i32) -> Refusal {
    match code {
        // A session outside a domain has none; one signed in while no controller answered (with the
        // password Windows remembers) has no ticket yet.
        SEC_E_NO_CREDENTIALS | SEC_E_CONTEXT_EXPIRED | SEC_E_NO_KERB_KEY => Refusal::NoTicket,
        SEC_E_TARGET_UNKNOWN | SEC_E_TOO_MANY_PRINCIPALS | SEC_E_WRONG_PRINCIPAL | SEC_E_KDC_UNABLE_TO_REFER => Refusal::NoServiceName,
        SEC_E_LOGON_DENIED => Refusal::Denied,
        SEC_E_NO_AUTHENTICATING_AUTHORITY | SEC_E_DOWNGRADE_DETECTED => Refusal::Unreachable,
        SEC_E_TIME_SKEW => Refusal::Skew,
        SEC_E_SECPKG_NOT_FOUND => Refusal::Unsupported,
        _ => Refusal::Other(u32::from_ne_bytes(code.to_ne_bytes())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bindings_are_laid_out_as_windows_reads_them() {
        let b = channel_bindings(b"tls-server-end-point:abc");
        assert_eq!(b.len(), 32 + 24);
        assert_eq!(b.get(24..28), Some(&24u32.to_le_bytes()[..]), "the data's length");
        assert_eq!(b.get(28..32), Some(&32u32.to_le_bytes()[..]), "where it begins");
        assert_eq!(b.get(32..), Some(&b"tls-server-end-point:abc"[..]));
    }

    /// A test machine is in no domain that knows this host: Windows gives no Kerberos token, NTLM
    /// isn't given in its place, and the reason is said.
    #[test]
    fn a_session_with_no_ticket_for_the_host_gives_nothing() {
        let refused = begin("nowhere.example.invalid", Some(b"tls-server-end-point:abc")).map(|(_, token)| token.len());
        assert!(matches!(refused, Err(Refusal::NoTicket | Refusal::NoServiceName | Refusal::Unreachable | Refusal::Other(_))), "{refused:?}");
    }
}
