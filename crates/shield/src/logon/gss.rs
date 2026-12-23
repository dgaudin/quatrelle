// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session's ticket through MIT Kerberos's GSS-API (RFC 2744), loaded by its system name when
//! it's first wanted. The negotiation (SPNEGO) is limited to Kerberos (`gss_set_neg_mechs`): an
//! NTLM mechanism installed beside it isn't offered.
//!
//! The service is named as Kerberos writes it, `HTTP/<host>@`, not as a service at a host
//! (`HTTP@<host>`): for that, the library asks the DNS what the host is an alias of and takes a ticket
//! for the answer (its default, which Debian and Ubuntu keep). Nothing after the `@`: the realm is for the
//! domain's controllers to say, as for a computer of an Active Directory.

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW, Symbol};
use zeroize::{Zeroize, Zeroizing};

use super::{LONGEST, Refusal, Step, kerberos_only};

/// MIT Kerberos's library. FreeBSD's own is Heimdal's, under another name: only the port has this one.
const LIBRARY: &str = "libgssapi_krb5.so.2";

/// `gss_OID_desc`.
#[repr(C)]
struct Oid {
    length: u32,
    elements: *mut c_void,
}

/// `gss_OID_set_desc`.
#[repr(C)]
struct OidSet {
    count: usize,
    elements: *mut Oid,
}

/// `gss_buffer_desc`.
#[repr(C)]
struct Buffer {
    length: usize,
    value: *mut c_void,
}

/// `struct gss_channel_bindings_struct`.
#[repr(C)]
struct Bindings {
    initiator_type: u32,
    initiator: Buffer,
    acceptor_type: u32,
    acceptor: Buffer,
    application: Buffer,
}

/// `gss_name_t`, `gss_cred_id_t` and `gss_ctx_id_t`: the library's own pointers.
type Handle = *mut c_void;

type ImportName = unsafe extern "C" fn(*mut u32, *const Buffer, *const Oid, *mut Handle) -> u32;
type AcquireCred = unsafe extern "C" fn(*mut u32, Handle, u32, *const OidSet, i32, *mut Handle, *mut *mut OidSet, *mut u32) -> u32;
type SetNegMechs = unsafe extern "C" fn(*mut u32, Handle, *const OidSet) -> u32;
type InitSecContext = unsafe extern "C" fn(
    *mut u32,
    Handle,
    *mut Handle,
    Handle,
    *const Oid,
    u32,
    u32,
    *const Bindings,
    *const Buffer,
    *mut *const Oid,
    *mut Buffer,
    *mut u32,
    *mut u32,
) -> u32;
type Release = unsafe extern "C" fn(*mut u32, *mut Handle) -> u32;
type DeleteContext = unsafe extern "C" fn(*mut u32, *mut Handle, *mut Buffer) -> u32;
type ReleaseBuffer = unsafe extern "C" fn(*mut u32, *mut Buffer) -> u32;

/// The library's functions. It stays loaded until the process ends.
struct Gss {
    import_name: ImportName,
    acquire_cred: AcquireCred,
    set_neg_mechs: SetNegMechs,
    init_sec_context: InitSecContext,
    release_name: Release,
    release_cred: Release,
    delete_sec_context: DeleteContext,
    release_buffer: ReleaseBuffer,
}

/// `1.2.840.113554.1.2.2.1`, a name as Kerberos writes it (`GSS_KRB5_NT_PRINCIPAL_NAME`).
static PRINCIPAL: [u8; 10] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 0x01, 0x02, 0x02, 0x01];
/// `1.2.840.113554.1.2.2`, Kerberos.
static KRB5: [u8; 9] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 0x01, 0x02, 0x02];
/// `1.3.6.1.5.5.2`, SPNEGO.
static SPNEGO: [u8; 6] = [0x2b, 0x06, 0x01, 0x05, 0x05, 0x02];

/// `GSS_C_INITIATE`.
const INITIATE: i32 = 1;
/// `GSS_C_MUTUAL_FLAG`: the server proves who it is. The only thing asked for: no delegation.
const MUTUAL: u32 = 2;
/// `GSS_S_CONTINUE_NEEDED`.
const CONTINUE: u32 = 1;
/// The errors' part of a major status; what's below only informs.
const ERRORS: u32 = 0xffff_0000;
/// `GSS_S_NO_CRED` and `GSS_S_CREDENTIALS_EXPIRED`.
const NO_CRED: u32 = 7 << 16;
const EXPIRED: u32 = 11 << 16;

/// The library, or `None` when the system doesn't have it (looked for once).
fn library() -> Option<&'static Gss> {
    static GSS: OnceLock<Option<Gss>> = OnceLock::new();
    GSS.get_or_init(|| {
        let loaded = load();
        if loaded.is_none() {
            log::info!("logon: {LIBRARY} isn't on this computer, or lacks what's needed");
        }
        loaded
    })
    .as_ref()
}

fn load() -> Option<Gss> {
    // SAFETY: loading runs the library's initialisers. It is the system's own Kerberos, asked for
    // by its name alone: the loader looks where it does for all this program's libraries (the folder
    // the package installs its own in, then the system's), never in the current folder.
    let lib = unsafe { Library::open(Some(LIBRARY), RTLD_NOW | RTLD_LOCAL) }.ok()?;
    // Never unloaded: the functions below are used until the process ends.
    let lib: &'static Library = Box::leak(Box::new(lib));
    macro_rules! function {
        ($name:literal, $kind:ty) => {{
            // SAFETY: the type is the function's own in RFC 2744 and MIT's `gssapi.h`, whose
            // interface the library's soname (`.so.2`) fixes.
            let found: Symbol<Option<$kind>> = unsafe { lib.get($name) }.ok()?;
            (*found)?
        }};
    }
    Some(Gss {
        import_name: function!(b"gss_import_name\0", ImportName),
        acquire_cred: function!(b"gss_acquire_cred\0", AcquireCred),
        set_neg_mechs: function!(b"gss_set_neg_mechs\0", SetNegMechs),
        init_sec_context: function!(b"gss_init_sec_context\0", InitSecContext),
        release_name: function!(b"gss_release_name\0", Release),
        release_cred: function!(b"gss_release_cred\0", Release),
        delete_sec_context: function!(b"gss_delete_sec_context\0", DeleteContext),
        release_buffer: function!(b"gss_release_buffer\0", ReleaseBuffer),
    })
}

/// An identifier the library only reads.
fn oid(bytes: &'static [u8]) -> Oid {
    Oid { length: u32::try_from(bytes.len()).unwrap_or(0), elements: bytes.as_ptr().cast_mut().cast() }
}

/// Bytes the library only reads, for as long as they're borrowed: the caller keeps them until the
/// call it makes with this is over.
fn reading(bytes: &[u8]) -> Buffer {
    Buffer { length: bytes.len(), value: bytes.as_ptr().cast_mut().cast() }
}

const fn empty() -> Buffer {
    Buffer { length: 0, value: null_mut() }
}

/// What a call answered: its major status, then the mechanism's own code.
#[derive(Clone, Copy)]
struct Failed(u32, u32);

/// A sign-in's context, name and credentials in the library.
pub(super) struct Context {
    gss: &'static Gss,
    context: Handle,
    name: Handle,
    /// Null for the session's own, whatever the mechanism.
    cred: Handle,
    mechanism: &'static [u8],
    binding: Option<Vec<u8>>,
}

// SAFETY: the library is thread-safe, and its objects belong to no thread: what it asks is that two
// threads never use one context at once, which `&mut` ensures. `Context` isn't `Sync`.
unsafe impl Send for Context {}

impl Drop for Context {
    fn drop(&mut self) {
        let mut minor = 0;
        if !self.context.is_null() {
            // SAFETY: a context the library made, closed once; no last token is asked for.
            unsafe { (self.gss.delete_sec_context)(&mut minor, &mut self.context, null_mut()) };
        }
        if !self.cred.is_null() {
            // SAFETY: credentials the library made, released once, after the context.
            unsafe { (self.gss.release_cred)(&mut minor, &mut self.cred) };
        }
        if !self.name.is_null() {
            // SAFETY: a name the library made, released once.
            unsafe { (self.gss.release_name)(&mut minor, &mut self.name) };
        }
    }
}

pub(super) fn begin(host: &str, binding: Option<&[u8]>) -> Result<(Context, Zeroizing<Vec<u8>>), Refusal> {
    let gss = library().ok_or(Refusal::Unsupported)?;
    let mut spnego = Context::new(gss, host, &SPNEGO, binding)?;
    let said = match spnego.limited_to_kerberos().and_then(|()| spnego.exchange(None)) {
        Ok(step) if kerberos_only(&step.token) => return Ok((spnego, step.token)),
        Ok(_) => Failed(0, 0),
        Err(failed) => failed,
    };
    drop(spnego);
    // No controller answers: asked again, it would only be waited for twice.
    if refusal(said.0, said.1) == Refusal::Unreachable {
        log::info!("logon: no domain controller answers (GSS-API {:#x}, {})", said.0, said.1);
        return Err(Refusal::Unreachable);
    }
    // The negotiation hides the reason behind codes of its own: Kerberos alone says it. When it
    // gives a token after all, that one serves: `Negotiate` takes it as it is.
    let mut kerberos = Context::new(gss, host, &KRB5, binding)?;
    match kerberos.exchange(None) {
        Ok(step) if kerberos_only(&step.token) => Ok((kerberos, step.token)),
        Ok(_) => Err(Refusal::Refused),
        Err(Failed(major, minor)) => {
            log::info!("logon: no Kerberos token from the session (GSS-API {major:#x}, {minor}; negotiating: {:#x}, {})", said.0, said.1);
            Err(refusal(major, minor))
        }
    }
}

impl Context {
    fn new(gss: &'static Gss, host: &str, mechanism: &'static [u8], binding: Option<&[u8]>) -> Result<Context, Refusal> {
        let mut made = Context { gss, context: null_mut(), name: null_mut(), cred: null_mut(), mechanism, binding: binding.map(<[u8]>::to_vec) };
        let service = format!("HTTP/{host}@");
        let (text, kind) = (reading(service.as_bytes()), oid(&PRINCIPAL));
        let mut minor = 0;
        // SAFETY: every pointer is to a live value of the type the function takes; it copies the
        // text and the kind, and writes a name of its own in `made.name`, released on drop.
        let major = unsafe { (gss.import_name)(&mut minor, &text, &kind, &mut made.name) };
        if major & ERRORS != 0 { Err(refusal(major, minor)) } else { Ok(made) }
    }

    /// The session's credentials, for a negotiation that offers Kerberos and nothing else.
    fn limited_to_kerberos(&mut self) -> Result<(), Failed> {
        let mut negotiation = oid(&SPNEGO);
        let negotiation = OidSet { count: 1, elements: &mut negotiation };
        let mut minor = 0;
        // SAFETY: every pointer is to a live value of the type the function takes, or null where
        // it may be; the set is only read. The credentials are released on drop.
        let major = unsafe { (self.gss.acquire_cred)(&mut minor, null_mut(), 0, &negotiation, INITIATE, &mut self.cred, null_mut(), null_mut()) };
        if major & ERRORS != 0 {
            return Err(Failed(major, minor));
        }
        let mut kerberos = oid(&KRB5);
        let kerberos = OidSet { count: 1, elements: &mut kerberos };
        // SAFETY: the credentials were just made by the library, and the set is copied.
        let major = unsafe { (self.gss.set_neg_mechs)(&mut minor, self.cred, &kerberos) };
        if major & ERRORS != 0 { Err(Failed(major, minor)) } else { Ok(()) }
    }

    /// One step: the server's token in (none at first), ours out.
    fn exchange(&mut self, input: Option<&[u8]>) -> Result<Step, Failed> {
        let bindings = self.binding.as_deref().map(|b| Bindings {
            initiator_type: 0,
            initiator: empty(),
            acceptor_type: 0,
            acceptor: empty(),
            application: reading(b),
        });
        let input = input.map(reading);
        let mechanism = oid(self.mechanism);
        let (mut minor, mut flags, mut output) = (0, 0, empty());
        // SAFETY: every pointer is to a live value of the type the function takes, or null where it
        // may be, and none is kept: the bindings, the token and the mechanism are read during the
        // call. The context is null at first, then the library's own, which only it writes. The
        // output is the library's allocation, released below.
        let major = unsafe {
            (self.gss.init_sec_context)(
                &mut minor,
                self.cred,
                &mut self.context,
                self.name,
                &mechanism,
                MUTUAL,
                0,
                bindings.as_ref().map_or(null(), std::ptr::from_ref),
                input.as_ref().map_or(null(), std::ptr::from_ref),
                null_mut(),
                &mut output,
                &mut flags,
                null_mut(),
            )
        };
        let token = self.taken(&mut output);
        if major & ERRORS != 0 {
            return Err(Failed(major, minor));
        }
        let over = major & CONTINUE == 0;
        if over && flags & MUTUAL == 0 {
            // Over without the server having proved anything.
            return Err(Failed(0, 0));
        }
        Ok(Step { token: token.ok_or(Failed(0, 0))?, done: over })
    }

    /// The library's output, copied, wiped and released. `None` when it's longer than a token can be.
    fn taken(&self, output: &mut Buffer) -> Option<Zeroizing<Vec<u8>>> {
        if output.value.is_null() {
            return Some(Zeroizing::default());
        }
        // SAFETY: the library gave this pointer with the length of what it wrote there, which is
        // its allocation: nothing else reads or writes it until it's released below.
        let bytes = unsafe { std::slice::from_raw_parts_mut(output.value.cast::<u8>(), output.length) };
        let copy = (bytes.len() <= LONGEST).then(|| Zeroizing::new(bytes.to_vec()));
        bytes.zeroize();
        let mut minor = 0;
        // SAFETY: the buffer the library allocated, released once: it empties it.
        unsafe { (self.gss.release_buffer)(&mut minor, output) };
        copy
    }

    pub(super) fn step(&mut self, token: &[u8]) -> Result<Step, Refusal> {
        self.exchange(Some(token)).map_err(|Failed(major, minor)| {
            log::info!("logon: the server's answer doesn't verify (GSS-API {major:#x}, {minor})");
            // Whatever the mechanism found wrong, it is the server's answer: only a clock is told apart.
            if refusal(major, minor) == Refusal::Skew { Refusal::Skew } else { Refusal::Refused }
        })
    }
}

/// Kerberos's error codes in MIT's library: the protocol's (RFC 4120 §7.5.9) from here, its own above.
const BASE: i32 = -1_765_328_384;
/// `KRB5_KCM_NO_SERVER`: the tickets' keeper (SSSD's or Heimdal's) isn't running.
const NO_KCM: i32 = -1_750_600_181;

/// What a failure means, from its major status and Kerberos's own code.
fn refusal(major: u32, minor: u32) -> Refusal {
    if matches!(major & ERRORS, NO_CRED | EXPIRED) {
        return Refusal::NoTicket;
    }
    let code = i32::from_ne_bytes(minor.to_ne_bytes());
    if code == NO_KCM {
        return Refusal::NoTicket;
    }
    match code.wrapping_sub(BASE) {
        // The ticket ran out or was taken back; none in the cache; no cache the user can read; a
        // computer that belongs to no realm.
        20 | 32 | 141..=143 | 193..=196 | 199 | 224 => Refusal::NoTicket,
        // Unknown to the domain, there twice, or of no domain this computer knows.
        7 | 8 | 217 => Refusal::NoServiceName,
        // Locked or disabled, its password out of date.
        18 | 23 => Refusal::Denied,
        37 | 148 => Refusal::Skew,
        // No controller answered, none is known for the realm, or its name doesn't resolve.
        29 | 154 | 156 | 220 => Refusal::Unreachable,
        _ => Refusal::Other(minor),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(krb5: i32) -> u32 {
        u32::from_ne_bytes(krb5.to_ne_bytes())
    }

    /// The codes as MIT Kerberos documents them.
    #[test]
    fn the_librarys_codes_say_what_to_do() {
        const FAILURE: u32 = 13 << 16;
        assert_eq!(refusal(NO_CRED, 0), Refusal::NoTicket);
        assert_eq!(refusal(EXPIRED, 0), Refusal::NoTicket);
        for (minor, meaning) in [
            (-1_765_328_352, Refusal::NoTicket),      // KRB5KRB_AP_ERR_TKT_EXPIRED
            (-1_765_328_243, Refusal::NoTicket),      // KRB5_CC_NOTFOUND
            (-1_765_328_189, Refusal::NoTicket),      // KRB5_FCC_NOFILE
            (-1_765_328_377, Refusal::NoServiceName), // KRB5KDC_ERR_S_PRINCIPAL_UNKNOWN
            (-1_765_328_366, Refusal::Denied),        // KRB5KDC_ERR_CLIENT_REVOKED
            (-1_765_328_347, Refusal::Skew),          // KRB5KRB_AP_ERR_SKEW
            (-1_765_328_228, Refusal::Unreachable),   // KRB5_KDC_UNREACH
            (-1_765_328_230, Refusal::Unreachable),   // KRB5_REALM_UNKNOWN
            (-1_765_328_164, Refusal::Unreachable),   // KRB5_REALM_CANT_RESOLVE
            (-1_750_600_181, Refusal::NoTicket),      // KRB5_KCM_NO_SERVER
            (-1_765_328_160, Refusal::NoTicket),      // KRB5_CONFIG_NODEFREALM
        ] {
            assert_eq!(refusal(FAILURE, code(minor)), meaning, "{minor}");
        }
        assert_eq!(refusal(FAILURE, 7), Refusal::Other(7), "a code that isn't Kerberos's");
    }
}
