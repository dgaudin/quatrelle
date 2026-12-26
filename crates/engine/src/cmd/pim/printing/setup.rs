// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The command that sets up a print style's pages (File › Print › Page setup). An agent's is asked
//! about: it can put a text of its own over and under every page.

use super::*;
use crate::{PRINT_STYLES, PageSetup};

pub(super) fn page_setup() -> CommandSpec {
    CommandSpec::new("print.pageSetup", "Page setup", "File › Print", |s, v| {
        let style = p::req_str(v, "style")?;
        if !PRINT_STYLES.contains(&style) {
            return Err(CmdError::Params(format!("`style` is one of {}", PRINT_STYLES.join(", "))));
        }
        let mut setup = if p::bool(v, "reset").unwrap_or(false) { PageSetup::first(style) } else { s.prefs.print_setups.of(style) };
        setup.change(v).map_err(|wrong| CmdError::Params(format!("`{wrong}` isn't what a page setup has there")))?;
        s.prefs.print_setups.set(style, setup.clone());
        Ok(setup.to_value())
    })
    .params(
        r#"{"style": "memo" (a message or another item) | "table" (a list) | "day" | "week" | "month" | "trifold" | "list" (the calendar's), "paper"?: "a4" | "letter" | "legal" | "a3" | "a5" | "b5" | "executive" | "tabloid" | null (the printer's), "landscape"?: bool, "margins"?: number (millimetres, up to 100) | {"top"?, "right"?, "bottom"?, "left"?}, "header"?: [left, middle, right], "footer"?: the same, each "none" | "page" | "pageOf" (with how many there are) | "date" | "name" (who prints) | "title" | {"text": string (80 characters at most)}, "text"?: bool (a message's text alone, without its layout, pictures and colours), "links"?: bool (the address of each of its links beside its words), "reset"?: true (the style's own, then what else is given)} → the setup (what isn't named stays; kept)"#,
    )
    // Words of an agent's choosing over every page printed from then on: the user says.
    .asks()
}
