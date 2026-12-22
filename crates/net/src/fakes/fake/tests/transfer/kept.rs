// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a copy keeps of a message, looked at before its original goes: its files on a server that
//! makes the message again, and who it was for.

use super::deposit::{Rig, kept};
use super::*;
use quatrelle_model::job::transfer::TRANSFER_MAYBE_TWICE;

/// A message with a picture, a text file in Latin-1 with bare line feeds, and a message attached.
fn with_files(id: &str) -> Vec<u8> {
    let mut raw = format!(
        "From: zoe@studio.example\r\nTo: me@studio.example\r\nSubject: Files\r\nMessage-ID: <{id}@studio.example>\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain\r\n\r\nThree files.\r\n\
         --b1\r\nContent-Type: image/png; name=\"plan.png\"\r\nContent-Disposition: attachment; filename=\"plan.png\"\r\n\
         Content-Transfer-Encoding: base64\r\n\r\niVBORw0KGgoAAAANSUhEUgAAAAEAAAAB\r\n\
         --b1\r\nContent-Type: text/csv; charset=iso-8859-1; name=\"list.csv\"\r\nContent-Disposition: attachment; filename=\"list.csv\"\r\n\
         Content-Transfer-Encoding: 8bit\r\n\r\ncaf"
    )
    .into_bytes();
    raw.push(0xe9);
    raw.extend_from_slice(
        b";1\r\nth;2\r\n--b1\r\nContent-Type: message/rfc822; name=\"note.eml\"\r\nContent-Disposition: attachment; filename=\"note.eml\"\r\n\r\n\
          From: ana@studio.example\r\nSubject: Note\r\n\r\nHi.\r\n--b1--\r\n",
    );
    raw
}

/// Found in review: on a server that makes the message again (Exchange, Microsoft 365), only the
/// Message-ID was looked at; a copy short of a file had its original deleted.
#[test]
fn a_copy_short_of_a_file_leaves_the_original() {
    for kind in [Kind::Ews, Kind::Graph] {
        let mut rig = Rig::new("short", Peer::new(kind, "a2"), &[with_files("f1")]);
        match &rig.to.server {
            Server::Ews(s) => s.data.lock().unwrap().between.files_dropped = true,
            Server::Graph(s) => s.data.lock().unwrap().files_dropped = true,
            _ => panic!("EWS or Graph"),
        }
        rig.file_all();
        assert_eq!(rig.states(), [kept(TRANSFER_MAYBE_TWICE)], "{kind:?}");
        assert_eq!(rig.there().len(), 1, "{kind:?}: filed once, not again");
        rig.end();
    }
}

#[test]
fn a_copy_with_all_its_files_is_filed() {
    for kind in ALL {
        let mut rig = Rig::new("files", Peer::new(kind, "a2"), &[with_files("f2")]);
        rig.file_all();
        assert!(rig.all_filed(), "{kind:?}: {:?}", rig.states());
        assert_eq!(quatrelle_mime::parse(&rig.there()[0].raw).unwrap().attachments.len(), 3, "{kind:?}");
        rig.end();
    }
}

/// Found in review: the hidden recipients and where answers go were lost on Microsoft 365, which
/// takes both.
#[test]
fn graph_keeps_hidden_recipients_and_where_answers_go() {
    let raw = b"From: me@studio.example\r\nTo: zoe@studio.example\r\nCc: ana@studio.example\r\nBcc: Sam <sam@studio.example>, lee@studio.example\r\n\
        Reply-To: desk@studio.example\r\nSubject: Plan\r\nMessage-ID: <bcc@studio.example>\r\n\r\nHello.\r\n";
    let mut rig = Rig::new("bcc", Peer::new(Kind::Graph, "a2"), &[raw.to_vec()]);
    rig.file_all();
    assert!(rig.all_filed(), "{:?}", rig.states());
    let p = quatrelle_mime::parse(&rig.there()[0].raw).unwrap();
    let those = |l: &[quatrelle_model::EmailAddress]| l.iter().map(|a| a.email.clone()).collect::<Vec<_>>();
    assert_eq!(those(&p.cc), ["ana@studio.example"]);
    assert_eq!(those(&p.bcc), ["sam@studio.example", "lee@studio.example"]);
    assert_eq!(those(&p.reply_to), ["desk@studio.example"]);
    rig.end();
}

fn on_imap(name: &str, raws: &[Vec<u8>], set: impl FnOnce(&mut State)) -> Rig {
    let rig = Rig::new(name, Peer::new(Kind::Imap, "a2"), raws);
    if let Server::Imap(st, _) = &rig.to.server {
        set(&mut st.lock().unwrap());
    }
    rig
}

/// Found in review: a server that counts its messages without the carriage returns had none of
/// its copies recognised: every original stayed, and each new try filed one more copy.
#[test]
fn a_size_counted_with_other_line_ends_is_read_back() {
    let bare = b"From: zoe@studio.example\r\nSubject: No id\r\n\r\nOne.\r\nTwo.\r\n".to_vec();
    let raws = [mail("Plans", "s1"), bare];
    for (name, uidplus, cut) in [("sizes", true, false), ("sizes-unsaid", false, false), ("sizes-cut", true, true)] {
        let mut rig = on_imap(name, &raws, |st| {
            st.sizes_kept = true;
            if !uidplus {
                st.caps = "IMAP4rev1 MOVE CONDSTORE ENABLE";
            }
        });
        if cut {
            rig.to.cut_after_deposit();
        }
        rig.file_all();
        assert!(rig.all_filed(), "{name}: {:?}", rig.states());
        assert_eq!(rig.there().len(), 2, "{name}: each filed once");
        rig.end();
    }
}

/// Another size, and it isn't its line ends: the message there isn't this one.
#[test]
fn a_copy_the_server_changed_leaves_the_original() {
    for sizes_kept in [false, true] {
        let mut rig = on_imap("changed", &[mail("Plans", "s2")], |st| {
            st.sizes_kept = sizes_kept;
            st.stamp_appends = Some("X-Added: by the server".into());
        });
        rig.file_all();
        assert_eq!(rig.states(), [kept(TRANSFER_MAYBE_TWICE)]);
        assert_eq!(rig.there().len(), 1);
        rig.end();
    }
}
