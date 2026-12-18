// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the Windows probes do that a program of the account would (tests only): open a process
//! or a thread by its number, stop a process and wait for its end; and what a closed helper checks
//! of itself, which no program outside can see.

use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{ERROR_NOT_ALL_ASSIGNED, HANDLE, LUID, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_DEBUG_NAME, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES,
    TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows_sys::Win32::System::SystemServices::{
    PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY, PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY_0,
};
use windows_sys::Win32::System::Threading::{
    GetProcessMitigationPolicy, OpenProcess, OpenProcessToken, ProcessExtensionPointDisablePolicy, TerminateProcess, WaitForSingleObject,
};

use super::{DISABLE_EXTENSION_POINTS, failed, this_process};
pub(crate) use super::{Handle, SWEEP_EVERY, open_thread, threads_of};
use crate::kernel::last_error;

/// Opens process `pid` for `rights`, as any program of the account could: refused
/// (`ERROR_ACCESS_DENIED`) when its access list doesn't grant them.
pub(crate) fn open_process(rights: u32, pid: u32) -> Result<Handle, u32> {
    // SAFETY: `OpenProcess` takes rights, a flag (not inherited) and a number, and no pointer; the
    // handle it gives back is checked, then owned by the `Handle`.
    Handle::checked(unsafe { OpenProcess(rights, 0, pid) })
}

impl Handle {
    /// Stops the process this handle opened with `PROCESS_TERMINATE`; it ends with `code`.
    pub(crate) fn terminate(&self, code: u32) -> Result<(), u32> {
        // SAFETY: `self.0` is an open handle, owned by `self`; the call takes no pointer.
        let done = unsafe { TerminateProcess(self.0, code) };
        if done == 0 { Err(last_error()) } else { Ok(()) }
    }

    /// Waits up to `timeout` (less than 49 days) for the object to be signalled, a process by its
    /// end: whether it was.
    pub(crate) fn wait(&self, timeout: Duration) -> Result<bool, u32> {
        // `u32::MAX` would be `INFINITE`.
        let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1).min(u32::MAX - 1);
        // SAFETY: `self.0` is an open handle, owned by `self`; the call takes no pointer.
        match unsafe { WaitForSingleObject(self.0, ms) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(last_error()),
        }
    }
}

/// Whether this process refuses the old extension points: its policy, as Windows keeps it.
pub(crate) fn extension_points_refused() -> Result<bool, String> {
    let mut policy =
        PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY { Anonymous: PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY_0 { Flags: 0 } };
    // SAFETY: the process's pseudo handle; `policy` is the structure the call writes for
    // `ProcessExtensionPointDisablePolicy`, on this stack and of the size given, and doesn't keep.
    let got =
        unsafe { GetProcessMitigationPolicy(this_process(), ProcessExtensionPointDisablePolicy, (&raw mut policy).cast(), size_of_val(&policy)) };
    if got == 0 {
        return Err(failed("GetProcessMitigationPolicy", last_error()));
    }
    // SAFETY: both of the union's fields are 32 bits (the flags, and the same bits as a bit
    // field), and any value is a valid `u32`.
    let flags = unsafe { policy.Anonymous.Flags };
    Ok(flags & DISABLE_EXTENSION_POINTS != 0)
}

/// Turns the debug privilege on or off in this process's token: whether it was on, or `None` when
/// the token doesn't hold it. A program of the account has it off (an administrator's too, until
/// they turn it on), and while it's on, no access list holds. An ssh session's token has it on.
pub(crate) fn set_debug_privilege(on: bool) -> Result<Option<bool>, String> {
    let mut raw: HANDLE = null_mut();
    // SAFETY: the process's pseudo handle, the rights to query and change its token's privileges,
    // and `raw`, a handle on this stack that the call writes once.
    let opened = unsafe { OpenProcessToken(this_process(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &raw mut raw) };
    if opened == 0 {
        return Err(failed("OpenProcessToken", last_error()));
    }
    let token = Handle::checked(raw).map_err(|e| failed("OpenProcessToken", e))?;
    let mut luid = LUID::default();
    // SAFETY: no system name (null: this one); `SE_DEBUG_NAME` is a constant wide string ending
    // with a nul; `luid` is on this stack, written once, not kept.
    let found = unsafe { LookupPrivilegeValueW(null(), SE_DEBUG_NAME, &raw mut luid) };
    if found == 0 {
        return Err(failed("LookupPrivilegeValueW", last_error()));
    }
    let attributes = if on { SE_PRIVILEGE_ENABLED } else { 0 };
    let wanted = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: attributes }] };
    let mut before = TOKEN_PRIVILEGES { PrivilegeCount: 0, Privileges: [LUID_AND_ATTRIBUTES::default()] };
    let mut written = 0u32;
    // SAFETY: `token` is open with `TOKEN_ADJUST_PRIVILEGES`; `wanted` and `before` are
    // `TOKEN_PRIVILEGES` with room for one privilege, on this stack: the call reads `wanted`, writes
    // into `before` at most `BEFORE_BYTES` (the privileges it changed, as they were), and `written`,
    // and keeps none.
    let adjusted = unsafe { AdjustTokenPrivileges(token.0, 0, &raw const wanted, BEFORE_BYTES, &raw mut before, &raw mut written) };
    // Read at once, also on success: it says whether the token has the privilege at all.
    let error = last_error();
    if adjusted == 0 {
        return Err(failed("AdjustTokenPrivileges", error));
    }
    if error == ERROR_NOT_ALL_ASSIGNED {
        return Ok(None);
    }
    // Only a privilege the call changed is in `before`: none, it was as wanted already.
    let [was] = before.Privileges;
    Ok(Some(if before.PrivilegeCount == 1 { was.Attributes & SE_PRIVILEGE_ENABLED != 0 } else { on }))
}

/// The size of a `TOKEN_PRIVILEGES` with one privilege.
const BEFORE_BYTES: u32 = size_of::<TOKEN_PRIVILEGES>() as u32;
