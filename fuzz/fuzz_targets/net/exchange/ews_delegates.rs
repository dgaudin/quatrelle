// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A mailbox's delegates as Exchange answers them (`GetDelegate`), read as hostile XML: at most
//! so many, each name on one line, each address one and each SID shaped like one, a refusal an
//! `Err`. Each of them, given one more right, is written as an update carries them, and that XML,
//! answered as a server echoing it would, reads back as the same person with that right; a level
//! Quatrelle doesn't know is never sent.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::job::{
    Delegate, DelegateLevel, MAX_DELEGATES, PERMISSION_ADDRESS_BYTES, PERMISSION_NAME_CHARS, PERMISSION_SID_BYTES, delegate_changes, delegate_gaps,
};
use quatrelle_net::ews;
use quatrelle_net::ews_sharing::{delegate_xml, delegates_of};

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let Ok(read) = delegates_of(&ews::parse(&text)) else { return };
    assert!(read.people.len() <= MAX_DELEGATES && read.unread <= MAX_DELEGATES);
    assert!(read.unwritable().is_some() || (delegate_changes(&read, &read).is_empty() && delegate_gaps(&read, &read, &read).is_empty()));
    assert!(read.same_as(&read) && read.rebased(&read, &read).people.len() == read.people.len());
    for d in &read.people {
        assert!(d.address.len() <= PERMISSION_ADDRESS_BYTES && (d.address.is_empty() || d.address.contains('@')));
        assert!(d.sid.len() <= PERMISSION_SID_BYTES && d.sid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && (d.sid.is_empty() || d.sid.starts_with("S-")));
        assert!(d.name.chars().count() <= PERMISSION_NAME_CHARS && !d.name.chars().any(char::is_control));
        let more = Delegate { private: !d.private, ..d.clone() };
        let Ok(xml) = delegate_xml(&more, Some(d)) else {
            assert!(!d.nameable(), "{d:?}");
            continue;
        };
        assert!(!xml.contains(">Custom<") && !xml.contains("<t:DelegatePermissions>"), "only what changed: {xml}");
        let back = ews::parse(&format!(
            "<s:Envelope><s:Body><m:GetDelegateResponse><m:ResponseMessages><m:DelegateUserResponseMessageType ResponseClass=\"Success\">{}\
             </m:DelegateUserResponseMessageType></m:ResponseMessages></m:GetDelegateResponse></s:Body></s:Envelope>",
            xml.replace("t:DelegateUser>", "m:DelegateUser>")
        ));
        let back = delegates_of(&back).expect("what's written reads back");
        let [again] = back.people.as_slice() else { panic!("one person: {back:?}") };
        assert!(again.key() == d.key() && again.private == more.private, "{d:?} / {again:?}");
        // Added whole: every level there, unless one can't be given.
        let whole = delegate_xml(d, None);
        let custom = quatrelle_model::job::DelegateFolder::ALL.iter().any(|f| d.levels.get(*f) == DelegateLevel::Custom);
        assert_eq!(whole.is_err(), custom, "{d:?}");
    }
});
