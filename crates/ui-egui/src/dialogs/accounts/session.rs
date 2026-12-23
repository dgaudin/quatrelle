// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The words for an Exchange account that signs in with this computer's session (its Kerberos
//! ticket, no password): what the choice needs, and what each trouble of it asks to be done. The
//! network side names one as `session: <problem>`; [`session_note`] reads that back, for every
//! place an account's error is shown.

use super::*;
use quatrelle_engine::model::addr::kerberos::KerberosProblem;

/// Under the choice, once it's made.
pub(super) fn needs(ui: &mut Ui, t: &Tokens) {
    ui.add(
        egui::Label::new(
            RichText::new(tl!(
                "Signs in as whoever opened this computer's session. The computer must be joined to your organisation's domain or, on Linux, have a ticket obtained with kinit. Quatrelle then asks for no password and keeps none."
            ))
            .color(t.faint)
            .small(),
        )
        .wrap(),
    );
}

/// The problem named in an error (`session: <variant>`), `None` for any other error.
fn named(error: &str) -> Option<KerberosProblem> {
    let variant = error.trim().strip_prefix("session: ")?;
    serde_json::from_value(serde_json::Value::String(first_small(variant))).ok()
}

/// `NoTicket` as the model writes it (`noTicket`).
fn first_small(variant: &str) -> String {
    let mut c = variant.chars();
    c.next().map(|f| f.to_ascii_lowercase()).into_iter().chain(c).collect()
}

/// What an account's error says when its session couldn't sign in, with what to do about it.
pub(crate) fn session_note(error: &str) -> Option<&'static str> {
    Some(match named(error)? {
        KerberosProblem::NoTicket if cfg!(windows) => {
            tl!(
                "This computer's session has no Kerberos ticket. Sign in to Windows with your domain account, or join your organisation's network: Quatrelle then connects by itself."
            )
        }
        KerberosProblem::NoTicket => {
            tl!("This computer's session has no Kerberos ticket. Get one with the kinit command: Quatrelle then connects by itself.")
        }
        KerberosProblem::NoKdc => {
            tl!("Your organisation's domain didn't answer. Check that this computer is on its network: Quatrelle tries again by itself.")
        }
        KerberosProblem::Skew => {
            tl!("This computer's clock and the domain's are too far apart. Set this computer's clock: Quatrelle tries again by itself.")
        }
        KerberosProblem::Unsupported => {
            tl!(
                "This computer can't sign in with its session. On Linux, install its Kerberos library (krb5-libs, or libgssapi-krb5-2). Send / Receive then tries again."
            )
        }
        KerberosProblem::AccountLocked => {
            tl!(
                "Your organisation's domain refuses this computer's session. Its password was changed elsewhere, or the account is locked: open the session again with today's password (on Linux, with kinit), or ask the administrator. Send / Receive then tries again."
            )
        }
        KerberosProblem::NoServiceName => {
            tl!(
                "Your organisation's domain doesn't know this Exchange server. Check its address, or ask its administrator. Send / Receive then tries again."
            )
        }
        KerberosProblem::TicketRefused => {
            tl!(
                "The Exchange server refused this computer's session. Ask its administrator, or choose another logon security. Send / Receive then tries again."
            )
        }
        _ => tl!("Signing in with this computer's session didn't work. Send / Receive tries again."),
    })
}

/// The same in a few words, for the status bar.
pub(crate) fn session_status(error: &str) -> Option<&'static str> {
    Some(match named(error)? {
        KerberosProblem::NoTicket if cfg!(windows) => tl!("No Kerberos ticket: sign in to your domain"),
        KerberosProblem::NoTicket => tl!("No Kerberos ticket: run kinit"),
        KerberosProblem::NoKdc => tl!("Your organisation's domain doesn't answer"),
        KerberosProblem::Skew => tl!("This computer's clock is wrong"),
        _ => tl!("This computer's session didn't sign in"),
    })
}
