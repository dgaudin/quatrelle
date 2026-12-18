// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A page of secret memory for the key (Linux 5.14 or later, `memfd_secret`). The kernel takes the
//! page out of its own view of memory: it's in no copy of the process's memory (`/proc/<pid>/mem`,
//! `process_vm_readv`, a core dump), not even root's, and never written to swap. It counts for one
//! page in `RLIMIT_MEMLOCK`. While it exists the kernel refuses to hibernate (the owner's choice,
//! 2026-12-15); ordinary sleep isn't touched.
//!
//! Before Linux 6.5 the kernel offers it only if started with `secretmem.enable=1`. Where there's
//! none (an older kernel, another architecture, another system), [`secret_page`] says why, and the
//! key stays on the heap.

#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
pub(crate) use linux::{SecretPage, secret_page};
#[cfg(not(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
pub(crate) use none::{SecretPage, secret_page};

#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
mod linux {
    use std::fs::File;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::ptr::{self, NonNull};

    use zeroize::Zeroize;

    use crate::keys::KEY;

    /// The page's length: one page, though the key takes 32 bytes of it.
    const LEN: usize = 4096;

    /// A page of secret memory, mapped into the process, that holds the key in its first bytes.
    /// Unmapped when dropped, the key wiped first. Reached only through `&self` and `&mut self`.
    pub(crate) struct SecretPage {
        key: NonNull<[u8; KEY]>,
    }

    // SAFETY: the page belongs to the process, not to a thread, and is reached only through this
    // `SecretPage`, which owns it (no `Clone`, no copy of the pointer): moving it to another
    // thread is as sound as moving a `Box`.
    unsafe impl Send for SecretPage {}

    /// A page of secret memory, all zeros, or why the kernel gives none.
    pub(crate) fn secret_page() -> Result<SecretPage, String> {
        // SAFETY: `memfd_secret` takes one integer of flags and reads no memory of the process;
        // it returns a new descriptor, or -1 with `errno` set. `O_CLOEXEC`: a program started
        // meanwhile by another thread doesn't inherit it.
        let fd = unsafe { libc::syscall(libc::SYS_memfd_secret, libc::O_CLOEXEC) };
        if fd < 0 {
            return Err(format!("memfd_secret: {}", io::Error::last_os_error()));
        }
        let fd = RawFd::try_from(fd).map_err(|_| "memfd_secret gave a descriptor out of range".to_string())?;
        // SAFETY: `fd` was just made by the kernel, is open, and nothing else owns it: the
        // `OwnedFd` closes it once, when dropped.
        let file = File::from(unsafe { OwnedFd::from_raw_fd(fd) });
        // Mapped beyond its length, the page would fault.
        file.set_len(LEN as u64).map_err(|e| format!("memfd_secret's length: {e}"))?;
        // SAFETY: a new shared mapping of `LEN` bytes of the file, at an address the kernel
        // chooses: no memory the process already uses is touched. The result is checked against
        // `MAP_FAILED` before use.
        let at = unsafe { libc::mmap(ptr::null_mut(), LEN, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, file.as_raw_fd(), 0) };
        // Read before closing the descriptor, which could change it.
        let failed = (at == libc::MAP_FAILED).then(io::Error::last_os_error);
        // The mapping keeps the page; the descriptor isn't needed any more.
        drop(file);
        if let Some(e) = failed {
            // `EAGAIN`: `RLIMIT_MEMLOCK` is reached.
            return Err(format!("memfd_secret's mapping: {e}"));
        }
        // Never null without `MAP_FIXED`; if it were, the page is left mapped, unused.
        let key = NonNull::new(at.cast::<[u8; KEY]>()).ok_or_else(|| "memfd_secret's mapping is at address 0".to_string())?;
        Ok(SecretPage { key })
    }

    impl SecretPage {
        pub(crate) fn key(&self) -> &[u8; KEY] {
            // SAFETY: `key` points to the start of a mapping of `LEN` (≥ `KEY`) bytes, readable,
            // writable, page-aligned and zero-filled by the kernel, that lives until `drop`; any
            // bytes are a valid `[u8; KEY]`. The page is reached only through this `SecretPage`,
            // so while `self` is borrowed shared, no `&mut` to it exists.
            unsafe { self.key.as_ref() }
        }

        pub(crate) fn key_mut(&mut self) -> &mut [u8; KEY] {
            // SAFETY: as in `key`; and while `self` is borrowed exclusively, no other reference
            // to the page exists.
            unsafe { self.key.as_mut() }
        }

        /// Where the page is, for the test that looks it up in `/proc/self/maps`.
        #[cfg(test)]
        pub(crate) fn address(&self) -> usize {
            self.key.as_ptr().addr()
        }
    }

    impl Drop for SecretPage {
        fn drop(&mut self) {
            self.key_mut().zeroize();
            // SAFETY: `key` is the start of the `LEN`-byte mapping made by `secret_page`, unmapped
            // here only, once; no reference to it outlives `self`.
            let unmapped = unsafe { libc::munmap(self.key.as_ptr().cast(), LEN) };
            if unmapped != 0 {
                log::debug!("shield: the page of secret memory couldn't be unmapped: {}", io::Error::last_os_error());
            }
        }
    }
}

#[cfg(not(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
mod none {
    use crate::keys::KEY;

    /// There's no secret memory on this system: never made.
    pub(crate) enum SecretPage {}

    pub(crate) fn secret_page() -> Result<SecretPage, String> {
        Err("there's no secret memory on this system".to_string())
    }

    impl SecretPage {
        pub(crate) fn key(&self) -> &[u8; KEY] {
            match *self {}
        }

        pub(crate) fn key_mut(&mut self) -> &mut [u8; KEY] {
            match *self {}
        }

        #[cfg(all(test, target_os = "linux"))]
        pub(crate) fn address(&self) -> usize {
            match *self {}
        }
    }
}
