// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Printers, as the print page (`panes/print.rs`) needs them from where the window runs: which
//! there are, what each can do, and a document sent to one.

use quatrelle_engine::print;
pub use quatrelle_engine::print::cups::{Abilities, Sides};

/// A printer this computer can print on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Printer {
    /// What the system knows it by.
    pub id: String,
    /// The one used when none is chosen.
    pub default: bool,
}

/// The printers, as far as they're known ([`Services::printers`](super::Services::printers)).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Printers {
    /// No way to them from here (the browser, a system without CUPS).
    #[default]
    NoWay,
    /// Being asked for.
    Asking,
    /// These, none sometimes.
    Found(Vec<Printer>),
    /// They couldn't be asked for.
    Unknown,
}

/// A document to print ([`Services::print_on`](super::Services::print_on)).
#[derive(Clone, Debug, PartialEq)]
pub struct PrintJob {
    pub title: String,
    /// The pages to print, all of them, in their order.
    pub pdf: Vec<u8>,
    /// The printer's [`Printer::id`]; none: the default one.
    pub printer: Option<String>,
    pub copies: u16,
    /// The paper the pages are laid out on, as it stands upright, and whether they're on their side.
    pub paper: print::Paper,
    pub landscape: bool,
    /// Which sides of the paper; none: as the printer is set.
    pub sides: Option<Sides>,
}

/// Why the app itself didn't print, in the catalogs ([`PrintOutcome::Failed`]).
pub const NO_DEFAULT_PRINTER: &str = "this computer has no default printer";
pub const COPIES_NOT_SAID: &str = "the printer doesn't say whether it makes copies: print one at a time";
pub const SENDING_BROKE: &str = "what sends it to the printer broke down";

/// How a printing asked for went ([`Services::take_printed`](super::Services::take_printed)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrintOutcome {
    /// Handed to the printer.
    Sent,
    /// Cancelled (in the system's print window, in the printer's queue): nothing more is said.
    Cancelled,
    /// It couldn't be: why, in the system's words.
    Failed(String),
    /// Given up, or lost sight of, once it had begun to go: it may have been printed. Why, for the
    /// log.
    Perhaps(String),
}
