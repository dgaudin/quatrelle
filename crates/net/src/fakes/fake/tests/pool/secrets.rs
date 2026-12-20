// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The worker pool over the fake IMAP server, and what it keeps of the account's secret while it
//! works.

use std::os::unix::fs::FileExt;

use super::*;

/// What is at `addr` in this process's memory, read as a dump tool would.
fn memory_at(addr: usize, len: usize) -> Vec<u8> {
    let mem = std::fs::File::open("/proc/self/mem").expect("/proc/self/mem");
    let mut block = vec![0u8; len];
    let n = mem.read_at(&mut block, addr as u64).expect("the block is readable");
    block.truncate(n);
    block
}

/// A full sync on connections of their own seals the password once for them and lets go of the
/// clear copy before they read: while they read, the block that held it holds no more of it.
#[test]
fn a_parallel_sync_keeps_no_clear_password_while_the_readers_read() {
    const ID: &str = "z21";
    // Long enough for the allocator's bookkeeping (the first 16 bytes of a freed block) not to
    // hide it.
    const MARKER: &str = "Zk3pQ9vXw2LmN7rTb5YcD8fHj4GsA6eU1oIiKz0VqBnMxRtWyCdPlOhEaS";
    let st = State::new();
    {
        let mut s = st.lock().unwrap();
        for (name, subject) in [("Sent", "sent today"), ("Archive", "old"), ("Projects/Caf&AOk-", "plan")] {
            s.add(name, subject, &[]);
        }
        s.add("INBOX", "hello", &[]);
        s.password = Some(MARKER.into());
        // The readers take long enough for the block to be looked at while they read.
        s.trickle = Duration::from_millis(4);
    }
    // A reader is stopped in its folder while the block is looked at: this sync can't end, so no
    // later one seals the password again meanwhile (a slow machine let one begin).
    let (hold, holding) = crate::fake::Hold::on("SELECT \"Archive\"");
    st.lock().unwrap().hold_on = Some(hold);
    let imap_port = serve_tcp(&st);
    let store = store("parallel-secret");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    pool.opts.parallel = 2;
    let account = AccountConfig {
        id: ID.into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port: imap_port, security: Security::None },
        smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(MARKER)) });
    // The readers are connected (the main connection and two of them), one of them reading.
    holding.came();
    eventually("the readers to connect", || st.lock().unwrap().peak >= 3);
    let blocks: Vec<(usize, usize)> =
        crate::worker::CLEAR_BLOCKS.lock().unwrap().iter().filter(|(id, ..)| id == ID).map(|(_, addr, len)| (*addr, *len)).collect();
    assert_eq!(blocks.len(), 1, "the sync made one clear copy: {blocks:?}");
    for (addr, len) in blocks {
        let block = memory_at(addr, len);
        let text = String::from_utf8_lossy(&block);
        assert!(!text.contains(&MARKER[16..48]), "the password is still in clear in the block the sync took it in");
    }
    holding.go();
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let _ = std::fs::remove_dir_all(store.root());
}
