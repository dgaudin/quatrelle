// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The sweep reads back the list of a thread that refuses it: Quatrelle's own is known again,
//! another program's is set apart for the log.

use std::sync::OnceLock;

use windows_sys::Win32::System::Threading::{GetCurrentThreadId, THREAD_QUERY_INFORMATION};

use super::*;

/// A thread of this process that waits until told to end: its number, and what ends it.
struct Waiting {
    id: u32,
    end: Option<mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Waiting {
    fn start() -> Waiting {
        let (tell, id) = mpsc::channel();
        let (end, wait) = mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            // SAFETY: `GetCurrentThreadId` takes nothing and can't fail.
            let _ = tell.send(unsafe { GetCurrentThreadId() });
            let _ = wait.recv();
        });
        Waiting { id: id.recv().expect("the thread's number"), end: Some(end), thread: Some(thread) }
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        drop(self.end.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// These tests as a program of the account: the debug privilege off in their token (an ssh
/// session's has it on, which opens every thread).
fn as_a_program_of_the_account() {
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| {
        probe::set_debug_privilege(false).expect("the debug privilege turned off");
    });
}

/// A list like Quatrelle's, but for the rights it gives the user, and `owner_rights` to the owner.
fn another_list(owner_rights: u32) -> Acl {
    let (system, user, owner) = (
        Sid::well_known(WinLocalSystemSid).expect("SYSTEM"),
        Sid::user().expect("the user"),
        Sid::well_known(WinCreatorOwnerRightsSid).expect("OWNER RIGHTS"),
    );
    Acl::new(&[(&system, THREAD_ALL_ACCESS), (&user, USER_THREAD | THREAD_QUERY_INFORMATION), (&owner, owner_rights)]).expect("the list")
}

/// Puts `acl` on thread `id`, as another program of the account could before Quatrelle's sweep.
fn put(acl: &Acl, id: u32) {
    let thread = open_thread(THREAD_WRITE_DAC, id).expect("a new thread opens to WRITE_DAC");
    acl.put_on(thread.0).expect("the list put on the thread");
}

#[test]
fn the_entries_of_quatrelles_list_are_read() {
    let ours = Acl::for_a_thread().expect("Quatrelle's list");
    let bytes = ours.bytes();
    let found = entries(&bytes);
    let rights: Vec<u32> = found.iter().map(|e| e.rights).collect();
    assert_eq!(rights, [THREAD_ALL_ACCESS, USER_THREAD, THREAD_READ_CONTROL]);
    assert!(found.iter().all(|e| e.kind == 0 && e.flags == 0), "access-allowed entries, not inherited: {found:?}");
    let user = Sid::user().expect("the user");
    let user_len = 8 + 4 * usize::from(user.0[1]);
    assert_eq!(found[1].sid, &user.0[..user_len]);
}

#[test]
fn a_damaged_list_gives_what_fits() {
    let bytes = Acl::for_a_thread().expect("Quatrelle's list").bytes();
    // Cut inside the third entry: two whole ones. Header, SYSTEM's entry (8 + a SID of 12 bytes),
    // the user's, then 4 bytes of the owner's.
    let user = Sid::user().expect("the user");
    let cut = 8 + 20 + 8 + (8 + 4 * usize::from(user.0[1])) + 4;
    assert_eq!(entries(&bytes[..cut]).len(), 2);
    assert!(entries(&[]).is_empty());
    assert!(entries(&bytes[..6]).is_empty());
    // A header that says 65535 entries, each of 8 bytes with no SID, in a list of 16 bytes.
    let mut lies = vec![2, 0, 16, 0, 0xff, 0xff, 0, 0, 0, 0, 8, 0, 1, 0, 0, 0];
    assert_eq!(entries(&lies).len(), 1);
    // An entry that says it's shorter than its own header: the reading stops there.
    lies[10] = 4;
    assert!(entries(&lies).is_empty());
}

#[test]
fn a_thread_closed_by_quatrelle_is_known_again() {
    as_a_program_of_the_account();
    let ours = Acl::for_a_thread().expect("Quatrelle's list");
    let thread = Waiting::start();
    let mut foreign = Vec::new();
    assert_eq!(sweep_these(&ours, &[thread.id], &mut foreign), Ok(1));
    assert_eq!(ours.is_on(thread.id), Some(true));
    assert_eq!(sweep_these(&ours, &[thread.id], &mut foreign), Ok(0), "closed already");
    assert!(foreign.is_empty(), "Quatrelle's own list taken for another: {foreign:?}");
}

#[test]
fn a_thread_with_another_programs_list_is_set_apart() {
    as_a_program_of_the_account();
    let ours = Acl::for_a_thread().expect("Quatrelle's list");
    // Another list, which still lets its owner read it.
    let readable = Waiting::start();
    put(&another_list(THREAD_READ_CONTROL), readable.id);
    // Another list, which doesn't.
    let unreadable = Waiting::start();
    put(&another_list(THREAD_SYNCHRONIZE), unreadable.id);
    let mut foreign = Vec::new();
    assert_eq!(sweep_these(&ours, &[readable.id, unreadable.id], &mut foreign), Ok(0), "both refuse Quatrelle's list");
    assert_eq!(foreign, [readable.id, unreadable.id]);
}
