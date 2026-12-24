// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The words of who comes in to a Teams meeting without waiting and who presents, the same in the appointment's
//! menu, in the options and in the question about an agent's command.

use quatrelle_engine::model::pim::teams::{Lobby, Presenters};

fn lobby_text(l: Option<Lobby>) -> &'static str {
    match l {
        None => tl!("What my organization decides"),
        Some(Lobby::Organization) => tl!("People outside wait in the lobby"),
        Some(Lobby::Trusted) => tl!("People of trusted organizations come in directly"),
        Some(Lobby::Everyone) => tl!("Anyone with the link comes in directly"),
        Some(Lobby::OnlyMe) => tl!("Everyone waits for me"),
    }
}

fn presenters_text(p: Option<Presenters>) -> &'static str {
    match p {
        None => tl!("What my organization decides"),
        Some(Presenters::Everyone) => tl!("Everyone"),
        Some(Presenters::Organization) => tl!("My organization"),
        Some(Presenters::OnlyMe) => tl!("Only me"),
    }
}

/// Each choice, in the order shown, with its words; the organisation's own first, which only a meeting to
/// make can be left to: Teams has no word to give one there back to it.
pub(crate) fn lobbies() -> [(Option<Lobby>, &'static str); 5] {
    [None, Some(Lobby::Organization), Some(Lobby::Trusted), Some(Lobby::Everyone), Some(Lobby::OnlyMe)].map(|l| (l, lobby_text(l)))
}

pub(crate) fn presenters() -> [(Option<Presenters>, &'static str); 4] {
    [None, Some(Presenters::Everyone), Some(Presenters::Organization), Some(Presenters::OnlyMe)].map(|p| (p, presenters_text(p)))
}
