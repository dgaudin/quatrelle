// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Closing the process under Windows: an access list on the process and on each of its threads,
//! a sweep for the threads born since, and the old extension points refused.
//!
//! * `close process`: the process's access list is replaced, protected (nothing inherited):
//!   - SYSTEM keeps every right;
//!   - the user keeps `PROCESS_QUERY_LIMITED_INFORMATION`, `SYNCHRONIZE` and `PROCESS_TERMINATE`:
//!     what the Task Manager shows, what an update waits for (`Wait-Process`), what a forced close
//!     needs;
//!   - OWNER RIGHTS (S-1-3-4) limits the owner to `READ_CONTROL`, so that a program of the account
//!     can't give itself `WRITE_DAC` back, then the rest.
//!
//!   `PROCESS_VM_READ`, `PROCESS_VM_WRITE`, `PROCESS_VM_OPERATION`, `PROCESS_CREATE_THREAD` and
//!   `PROCESS_DUP_HANDLE` are given to nobody but SYSTEM. An administrator keeps the debug
//!   privilege, off by default in their token: until they turn it on, they're refused as the
//!   others are.
//! * `close threads`: each thread has an access list of its own, made from the token when it was
//!   born, through which a program of the account could take it over (`THREAD_SET_CONTEXT`, then
//!   `SetThreadContext` or an APC). Every thread of the process gets the same kind of list: SYSTEM
//!   keeps every right, the user `THREAD_QUERY_LIMITED_INFORMATION` and `SYNCHRONIZE`, the owner
//!   `READ_CONTROL`.
//! * `thread sweep`: a thread of its own, `shield-threads`, does it again every 10 seconds for the
//!   threads born since (the libraries': wgpu, winit, the HTTP client). A thread that still opens
//!   to `WRITE_DAC` is a new one; one that refuses it is closed already, as is one whose list
//!   refuses the change (with the debug privilege on, every thread opens). The list of one that
//!   refuses is read back (the owner keeps `READ_CONTROL`): one that isn't Quatrelle's, another
//!   program's put first, is said once in the log, and left as it is.
//! * `extension points`: `ProcessExtensionPointDisablePolicy`. AppInit DLLs, Winsock LSPs, global
//!   window hooks (`SetWindowsHookEx`) and legacy IMEs aren't loaded into the process any more.
//!   Today's IMEs (TSF) and UI Automation don't go that way.
//!
//! The token's default access list is left as it is: changing it would also close the named
//! objects the process opens again by name, to the process itself. The process's own pseudo
//! handles aren't checked against the lists: it still does all it did to itself.

use std::collections::HashSet;
use std::ptr::{null, null_mut};
use std::sync::mpsc;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, ERROR_SUCCESS, HANDLE, INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT, SetSecurityInfo};
use windows_sys::Win32::Security::{
    ACL, ACL_REVISION, AddAccessAllowedAce, CopySid, CreateWellKnownSid, DACL_SECURITY_INFORMATION, GetTokenInformation, InitializeAcl,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER, TokenUser, WELL_KNOWN_SID_TYPE,
    WinCreatorOwnerRightsSid, WinLocalSystemSid,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next};
use windows_sys::Win32::System::SystemServices::{
    PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY, PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY_0,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcessToken, OpenThread, PROCESS_ALL_ACCESS, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_READ_CONTROL,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, ProcessExtensionPointDisablePolicy, SetProcessMitigationPolicy, THREAD_ALL_ACCESS,
    THREAD_QUERY_LIMITED_INFORMATION, THREAD_READ_CONTROL, THREAD_SYNCHRONIZE, THREAD_WRITE_DAC,
};

use super::Measure;
use crate::kernel::last_error;

#[cfg(test)]
pub(crate) mod probe;
#[cfg(test)]
mod tests;

/// What the user keeps of the process: seen (the Task Manager), waited for, stopped.
const USER_PROCESS: u32 = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE;
/// What the user keeps of each thread: seen, waited for.
const USER_THREAD: u32 = THREAD_QUERY_LIMITED_INFORMATION | THREAD_SYNCHRONIZE;
/// How often the sweep closes the threads born since its last pass.
pub(crate) const SWEEP_EVERY: Duration = Duration::from_secs(10);
/// How long `harden` waits for the sweep's first pass, which closes the sweep's own thread.
const FIRST_PASS: Duration = Duration::from_secs(5);
/// `DisableExtensionPoints`, the first bit of the policy's flags.
const DISABLE_EXTENSION_POINTS: u32 = 1;

/// The process's access list: SYSTEM keeps all, the user what sees, waits for and stops it, and
/// the owner only reads the list.
pub(super) fn close_process() -> Measure {
    let outcome = Acl::for_the_process().and_then(|acl| acl.put_on(this_process()).map_err(|e| failed("SetSecurityInfo", e)));
    Measure { name: "close process", outcome }
}

/// The access list of every thread the process has now.
pub(super) fn close_threads() -> Measure {
    let outcome = Acl::for_a_thread().and_then(|acl| sweep(&acl, &mut Vec::new())).map(|_closed| ());
    Measure { name: "close threads", outcome }
}

/// The thread `shield-threads`, which closes the threads born since, every [`SWEEP_EVERY`]. Taken
/// once its first pass is done: that pass closes the sweep's own thread.
pub(super) fn start_thread_sweep() -> Measure {
    Measure { name: "thread sweep", outcome: Acl::for_a_thread().and_then(start_sweep) }
}

/// The old extension points refused: AppInit DLLs, Winsock LSPs, global window hooks, legacy IMEs.
pub(super) fn refuse_extension_points() -> Measure {
    let policy = PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY {
        Anonymous: PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY_0 { Flags: DISABLE_EXTENSION_POINTS },
    };
    // SAFETY: `policy` is the structure `ProcessExtensionPointDisablePolicy` takes, on this stack
    // and of the size given; the call reads it and doesn't keep it.
    let done = unsafe { SetProcessMitigationPolicy(ProcessExtensionPointDisablePolicy, (&raw const policy).cast(), size_of_val(&policy)) };
    let outcome = if done == 0 { Err(failed("SetProcessMitigationPolicy", last_error())) } else { Ok(()) };
    Measure { name: "extension points", outcome }
}

/// A call that failed, for the log: its name and Windows' error number (English whatever the
/// system's language, unlike Windows' own message).
fn failed(call: &str, error: u32) -> String {
    format!("{call}: Windows error {error}")
}

/// This process's pseudo handle: never closed, and not checked against the process's access list.
fn this_process() -> HANDLE {
    // SAFETY: `GetCurrentProcess` takes nothing, can't fail, and gives back a constant.
    unsafe { GetCurrentProcess() }
}

/// A handle a call opened, closed when dropped.
pub(crate) struct Handle(HANDLE);

impl Handle {
    /// What a call that opens a handle gave back: the handle, or the calling thread's last error,
    /// read at once. Null and `INVALID_HANDLE_VALUE` are both failures (which one depends on the
    /// call), so a pseudo handle is never wrapped.
    fn checked(raw: HANDLE) -> Result<Handle, u32> {
        if raw.is_null() || raw == INVALID_HANDLE_VALUE { Err(last_error()) } else { Ok(Handle(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a handle a call opened (neither null nor `INVALID_HANDLE_VALUE`),
        // owned by this `Handle` alone and closed here only, once.
        unsafe { CloseHandle(self.0) };
    }
}

/// Opens thread `id` for `rights`, as any program could. Refused (`ERROR_ACCESS_DENIED`) when its
/// access list doesn't grant them; `ERROR_INVALID_PARAMETER` when there's no such thread (any more).
pub(crate) fn open_thread(rights: u32, id: u32) -> Result<Handle, u32> {
    // SAFETY: `OpenThread` takes rights, a flag (not inherited) and a number, and no pointer; the
    // handle it gives back is checked, then owned by the `Handle`.
    Handle::checked(unsafe { OpenThread(rights, 0, id) })
}

/// The threads process `pid` has now: a snapshot of the system's threads, filtered on it.
pub(crate) fn threads_of(pid: u32) -> Result<Vec<u32>, String> {
    // SAFETY: `TH32CS_SNAPTHREAD` takes no process number (0) and no pointer; the handle it gives
    // back is checked, then owned by `snapshot`.
    let snapshot = Handle::checked(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }).map_err(|e| failed("CreateToolhelp32Snapshot", e))?;
    let mut entry = THREADENTRY32 { dwSize: ENTRY_BYTES, ..THREADENTRY32::default() };
    let mut threads = Vec::new();
    // SAFETY: `snapshot` is open; `entry` is a `THREADENTRY32` on this stack whose `dwSize` says
    // its size, which the call fills and doesn't keep.
    let mut more = unsafe { Thread32First(snapshot.0, &raw mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == pid {
            threads.push(entry.th32ThreadID);
        }
        // SAFETY: as for `Thread32First`: `snapshot` is open, `entry` is on this stack with its
        // `dwSize`, filled and not kept.
        more = unsafe { Thread32Next(snapshot.0, &raw mut entry) } != 0;
    }
    // Read at once: the list ends with `ERROR_NO_MORE_FILES`, any other error cut it short.
    match last_error() {
        ERROR_NO_MORE_FILES => Ok(threads),
        e => Err(failed("Thread32Next", e)),
    }
}

/// The size of a `THREADENTRY32`, which it carries in `dwSize`.
const ENTRY_BYTES: u32 = size_of::<THREADENTRY32>() as u32;

/// One pass over the process's threads: one that still opens to `WRITE_DAC` is new, and gets
/// `acl`; one that refuses it is closed already, one gone since the snapshot is left. How many it
/// closed; those that refuse it with another list than `acl` go to `foreign`.
///
/// A process with the debug privilege on opens every thread, a closed one too: there the list
/// itself says no, its OWNER RIGHTS entry refusing any change to it, even through a handle that
/// holds `WRITE_DAC`. Seen on Windows 11: a new thread takes the list again and again until it
/// carries that entry, then refuses it.
fn sweep(acl: &Acl, foreign: &mut Vec<u32>) -> Result<usize, String> {
    let threads = threads_of(std::process::id())?;
    if threads.is_empty() {
        return Err("no thread of this process in the snapshot".to_string());
    }
    sweep_these(acl, &threads, foreign)
}

/// [`sweep`] over `threads`.
fn sweep_these(acl: &Acl, threads: &[u32], foreign: &mut Vec<u32>) -> Result<usize, String> {
    let (mut closed, mut first_failure, mut failures) = (0usize, None, 0usize);
    for &id in threads {
        let outcome = match open_thread(THREAD_WRITE_DAC, id).map(|thread| acl.put_on(thread.0)) {
            Ok(Ok(())) => {
                closed += 1;
                Ok(())
            }
            // Closed already: by Quatrelle, unless another program's list came first.
            Ok(Err(ERROR_ACCESS_DENIED)) | Err(ERROR_ACCESS_DENIED) => {
                if acl.is_on(id) == Some(false) {
                    foreign.push(id);
                }
                Ok(())
            }
            Err(ERROR_INVALID_PARAMETER) => Ok(()),
            Ok(Err(e)) => Err(failed("SetSecurityInfo", e)),
            Err(e) => Err(failed("OpenThread", e)),
        };
        if let Err(why) = outcome {
            failures += 1;
            first_failure.get_or_insert(format!("thread {id}: {why}"));
        }
    }
    match first_failure {
        None => Ok(closed),
        Some(why) if failures == 1 => Err(why),
        Some(why) => Err(format!("{why} (and {} more)", failures - 1)),
    }
}

/// Starts the sweep's thread with the threads' list, and waits for its first pass.
fn start_sweep(acl: Acl) -> Result<(), String> {
    let (tell, first) = mpsc::channel();
    std::thread::Builder::new()
        .name("shield-threads".to_string())
        .spawn(move || {
            // The threads with another list, said once each. The first pass's aren't: it comes
            // before the log is open, and the next pass finds them again.
            let mut told = HashSet::new();
            let mut last = sweep(&acl, &mut Vec::new()).map(|_closed| ());
            let _ = tell.send(last.clone());
            loop {
                std::thread::sleep(SWEEP_EVERY);
                let mut foreign = Vec::new();
                let now = sweep(&acl, &mut foreign).map(|_closed| ());
                let foreign: HashSet<u32> = foreign.into_iter().collect();
                for id in foreign.difference(&told) {
                    log::warn!("shield: thread sweep: thread {id} refuses Quatrelle's access list, and carries another");
                }
                // Those of this pass only: a thread gone, its number may come back.
                told = foreign;
                // Once for each change, not every 10 seconds.
                if now != last {
                    match &now {
                        Ok(()) => log::info!("shield: thread sweep: ok again"),
                        Err(why) => log::warn!("shield: thread sweep: failed ({why})"),
                    }
                    last = now;
                }
            }
        })
        .map_err(|e| format!("the sweep's thread didn't start ({e})"))?;
    first.recv_timeout(FIRST_PASS).map_err(|_| format!("the sweep's first pass didn't end within {FIRST_PASS:?}"))?
}

/// A SID in a buffer of its own, with room for the longest one, aligned as a SID is.
#[repr(C, align(4))]
struct Sid([u8; SID_BYTES as usize]);

/// The longest SID there is, in bytes.
const SID_BYTES: u32 = SECURITY_MAX_SID_SIZE;

impl Sid {
    /// One of the SIDs Windows knows by name, which need no domain: SYSTEM, OWNER RIGHTS.
    fn well_known(kind: WELL_KNOWN_SID_TYPE) -> Result<Sid, String> {
        let mut sid = Sid([0; SID_BYTES as usize]);
        let mut size = SID_BYTES;
        // SAFETY: `sid` has `size` bytes (on this stack, as `size` is), the most a SID takes: the
        // call writes at most that many, then `size`, and keeps neither. No domain SID (null).
        let made = unsafe { CreateWellKnownSid(kind, null_mut(), sid.0.as_mut_ptr().cast(), &raw mut size) };
        if made == 0 { Err(failed("CreateWellKnownSid", last_error())) } else { Ok(sid) }
    }

    /// The user the process runs as, from its token.
    fn user() -> Result<Sid, String> {
        let mut raw: HANDLE = null_mut();
        // SAFETY: the process's pseudo handle, the right to query its token, and `raw`, a handle
        // on this stack that the call writes once.
        let opened = unsafe { OpenProcessToken(this_process(), TOKEN_QUERY, &raw mut raw) };
        if opened == 0 {
            return Err(failed("OpenProcessToken", last_error()));
        }
        let token = Handle::checked(raw).map_err(|e| failed("OpenProcessToken", e))?;
        // A `TOKEN_USER` and the SID it points to, written after it: 16 bytes and 68 at most.
        // Words of 8 bytes, for the pointer it starts with.
        let mut info = [0u64; 16];
        let mut needed = 0u32;
        // SAFETY: `token` is open with `TOKEN_QUERY`; `info` is a buffer of `size_of_val(&info)`
        // bytes on this stack, aligned for a `TOKEN_USER`: the call writes at most that many, and
        // `needed`, and keeps neither.
        let got = unsafe { GetTokenInformation(token.0, TokenUser, info.as_mut_ptr().cast(), INFO_BYTES, &raw mut needed) };
        if got == 0 {
            return Err(failed("GetTokenInformation", last_error()));
        }
        // SAFETY: the call succeeded, so `info` starts with the `TOKEN_USER` it wrote, aligned (a
        // buffer of `u64`): this reads the pointer to the SID out of it.
        let user = unsafe { (*info.as_ptr().cast::<TOKEN_USER>()).User.Sid };
        let mut sid = Sid([0; SID_BYTES as usize]);
        // SAFETY: `user` points to the SID the call wrote into `info`, alive and unchanged here;
        // `sid` has `SID_BYTES` bytes, the most a SID takes, and the call writes at most that many
        // (it checks the length first). It keeps neither.
        let copied = unsafe { CopySid(SID_BYTES, sid.0.as_mut_ptr().cast(), user) };
        if copied == 0 { Err(failed("CopySid", last_error())) } else { Ok(sid) }
    }

    /// For the calls, which take a mutable pointer but only read the SID through it.
    fn psid(&self) -> PSID {
        self.0.as_ptr().cast_mut().cast()
    }
}

/// The bytes `GetTokenInformation` may write.
const INFO_BYTES: u32 = 16 * 8;

/// An access list, with room for three entries of the longest SID: the header (8 bytes), then
/// 8 + 68 bytes for each entry, 236 in all. Words of 4 bytes, as Windows aligns it.
struct Acl([u32; ACL_WORDS]);

const ACL_WORDS: usize = 64;
const ACL_BYTES: u32 = ACL_WORDS as u32 * 4;

impl Acl {
    /// A list that gives each SID its rights, and nothing to anyone else.
    fn new(entries: &[(&Sid, u32)]) -> Result<Acl, String> {
        let mut acl = Acl([0; ACL_WORDS]);
        // SAFETY: `acl` is a buffer of `ACL_BYTES` bytes, aligned on 4: the call writes the list's
        // header into it, with that size, and keeps nothing.
        let made = unsafe { InitializeAcl(acl.0.as_mut_ptr().cast(), ACL_BYTES, ACL_REVISION) };
        if made == 0 {
            return Err(failed("InitializeAcl", last_error()));
        }
        for &(sid, rights) in entries {
            // SAFETY: `acl` holds the list `InitializeAcl` made, its size in its header, which the
            // call checks before it writes the entry; `sid` is a whole SID, read and copied into
            // the list. It keeps neither.
            let added = unsafe { AddAccessAllowedAce(acl.0.as_mut_ptr().cast(), ACL_REVISION, rights, sid.psid()) };
            if added == 0 {
                return Err(failed("AddAccessAllowedAce", last_error()));
            }
        }
        Ok(acl)
    }

    fn for_the_process() -> Result<Acl, String> {
        let (system, user, owner) = (Sid::well_known(WinLocalSystemSid)?, Sid::user()?, Sid::well_known(WinCreatorOwnerRightsSid)?);
        Acl::new(&[(&system, PROCESS_ALL_ACCESS), (&user, USER_PROCESS), (&owner, PROCESS_READ_CONTROL)])
    }

    fn for_a_thread() -> Result<Acl, String> {
        let (system, user, owner) = (Sid::well_known(WinLocalSystemSid)?, Sid::user()?, Sid::well_known(WinCreatorOwnerRightsSid)?);
        Acl::new(&[(&system, THREAD_ALL_ACCESS), (&user, USER_THREAD), (&owner, THREAD_READ_CONTROL)])
    }

    /// Puts this list on `object` (a process or a thread, open with `WRITE_DAC`), protected: none
    /// of its parent's is inherited. The Windows error if refused.
    fn put_on(&self, object: HANDLE) -> Result<(), u32> {
        // SAFETY: `object` is a handle of a process or a thread (the kernel checks it); `self` is a
        // whole list, which the call reads and copies into the object's security and doesn't
        // keep. No owner, group or audit list is given (null): only the access list changes.
        let done = unsafe {
            SetSecurityInfo(
                object,
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                self.0.as_ptr().cast(),
                null(),
            )
        };
        if done == ERROR_SUCCESS { Ok(()) } else { Err(done) }
    }

    /// The list's bytes, its header first, as they are in memory.
    fn bytes(&self) -> Vec<u8> {
        self.0.iter().flat_map(|word| word.to_ne_bytes()).collect()
    }

    /// Whether thread `id` carries this list, read back through `READ_CONTROL`, which its owner
    /// keeps under it: `Some(false)` when another list refuses that too, or isn't this one; `None`
    /// when the thread is gone, or its list couldn't be read otherwise.
    fn is_on(&self, id: u32) -> Option<bool> {
        let thread = match open_thread(THREAD_READ_CONTROL, id) {
            Ok(thread) => thread,
            Err(ERROR_ACCESS_DENIED) => return Some(false),
            Err(_) => return None,
        };
        let (theirs, ours) = (read_list(thread.0).ok()?, self.bytes());
        Some(entries(&theirs) == entries(&ours))
    }
}

/// The access list of `object` (open with `READ_CONTROL`): its bytes, header first; none for a
/// null list (which grants everyone everything). The Windows error if refused.
fn read_list(object: HANDLE) -> Result<Vec<u8>, u32> {
    let (mut dacl, mut descriptor): (*mut ACL, PSECURITY_DESCRIPTOR) = (null_mut(), null_mut());
    // SAFETY: `object` is a handle of a process or a thread (the kernel checks it); the call writes
    // `dacl` and `descriptor`, two pointers on this stack: the descriptor it allocates (freed by
    // `Allocated` below) and the list inside it. No owner, group or audit list is asked (null).
    let done = unsafe {
        GetSecurityInfo(object, SE_KERNEL_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &raw mut dacl, null_mut(), &raw mut descriptor)
    };
    if done != ERROR_SUCCESS {
        return Err(done);
    }
    let _freed = Allocated(descriptor);
    if dacl.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: `dacl` points to the list's header inside the descriptor, alive until `_freed` goes.
    let size = unsafe { (*dacl).AclSize };
    // SAFETY: the list is `size` bytes from `dacl` on (its header says so), inside the descriptor,
    // alive until `_freed` goes; they're copied out at once.
    Ok(unsafe { std::slice::from_raw_parts(dacl.cast::<u8>(), usize::from(size)) }.to_vec())
}

/// What Windows allocated for a call's answer (`LocalAlloc`), freed when dropped.
struct Allocated(PSECURITY_DESCRIPTOR);

impl Drop for Allocated {
    fn drop(&mut self) {
        // SAFETY: `self.0` is what `GetSecurityInfo` allocated for its answer, owned by this
        // `Allocated` alone and freed here only, once.
        unsafe { LocalFree(self.0) };
    }
}

/// One entry of an access list: its type, flags, rights and SID.
#[derive(Debug, PartialEq, Eq)]
struct Entry<'a> {
    kind: u8,
    flags: u8,
    rights: u32,
    sid: &'a [u8],
}

/// The entries of an access list (its bytes, header first), in order. Read as anything from
/// outside is: it stops at the first that doesn't fit in the bytes.
fn entries(list: &[u8]) -> Vec<Entry<'_>> {
    let u16_at = |at: usize| list.get(at..at.checked_add(2)?).and_then(|b| <[u8; 2]>::try_from(b).ok()).map(u16::from_le_bytes);
    let u32_at = |at: usize| list.get(at..at.checked_add(4)?).and_then(|b| <[u8; 4]>::try_from(b).ok()).map(u32::from_le_bytes);
    let mut found = Vec::new();
    // The header: revision, padding, size (2 bytes), how many entries (2), padding (2).
    let mut at = 8usize;
    for _ in 0..u16_at(4).unwrap_or(0) {
        // Each entry: type, flags, its size (2 bytes), its rights (4), then its SID.
        let (Some(&kind), Some(&flags), Some(size), Some(rights)) = (list.get(at), list.get(at + 1), u16_at(at + 2), u32_at(at + 4)) else { break };
        let Some(sid) = usize::from(size).checked_sub(8).and_then(|n| list.get(at + 8..at + 8 + n)) else { break };
        // The SID's own length: 8 bytes, then 4 for each of its parts (their count its second byte).
        let sid = sid.get(1).map(|&parts| 8 + 4 * usize::from(parts)).and_then(|len| sid.get(..len)).unwrap_or(sid);
        found.push(Entry { kind, flags, rights, sid });
        at += usize::from(size);
    }
    found
}
