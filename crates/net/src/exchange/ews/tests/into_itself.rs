// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the EWS transport: a folder is never put into itself, whatever the server would do.

use super::*;
use crate::fakes::fake_ews::{self, Data};

fn served(takes: bool, set: impl FnOnce(&mut Data)) -> fake_ews::Server {
    let mut d = Data::default();
    d.takes_into_itself = takes;
    set(&mut d);
    fake_ews::serve(d)
}

fn signed_in(server: &fake_ews::Server) -> Client {
    let user = format!("{}\\{}", fake_ews::DOMAIN, fake_ews::USER);
    Client::connect(&server.url, &user, fake_ews::PASSWORD, "riley@contoso.example").unwrap()
}

/// How many times the fake was asked this operation.
fn asked(server: &fake_ews::Server, op: &str) -> usize {
    server.data.lock().unwrap().calls.iter().filter(|c| c.as_str() == op).count()
}

/// A folder is never copied or moved into itself or a folder inside it, even when this computer's
/// list is old (the destination was moved under it in another client meanwhile): the
/// destination's parents are read on the server first, and nothing is asked of it. Exchange would
/// refuse; a server that leaves the check to its clients would take it. A copy elsewhere still
/// goes.
#[test]
fn a_folder_never_goes_into_itself_even_from_an_old_list() {
    for takes in [false, true] {
        let server = served(takes, |d| {
            d.folder("Inbox", None, Some("inbox"), "IPF.Note");
            d.folder("Projets", None, None, "IPF.Note");
            d.folder("Lune", None, None, "IPF.Note");
        });
        let c = signed_in(&server);
        let mut st = State::on_its_own();
        list_folders(&c, &mut st, "a1").unwrap();
        // Another client moves Lune into Projets; this computer still has both at the top.
        {
            let mut d = server.data.lock().unwrap();
            let projets = d.by_name("Projets").map(|f| f.id.clone()).unwrap_or_default();
            d.folders.iter_mut().filter(|f| f.name == "Lune").for_each(|f| f.parent = projets.clone());
        }
        let copied = copy_folder(&c, &st, "Projets", "Lune/Projets");
        assert!(copied.err().is_some_and(|e| e.to_string().contains("itself")), "takes {takes}");
        let moved = apply_remote(&c, &st, &Op::RenameFolder { from: "Projets".into(), to: "Lune/Projets".into() });
        assert!(moved.err().is_some_and(|e| e.to_string().contains("itself")), "takes {takes}");
        assert_eq!(asked(&server, "CopyFolder") + asked(&server, "MoveFolder"), 0, "never asked of the server");
        assert!(!server.data.lock().unwrap().took_into_itself);
        // Elsewhere: copied.
        copy_folder(&c, &st, "Lune", "INBOX/Lune").unwrap();
        assert_eq!(asked(&server, "CopyFolder"), 1);
    }
}
