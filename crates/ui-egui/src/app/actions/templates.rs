// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! My templates' one being edited, kept from its dialog: the dialog goes on only once the engine
//! has kept it (review 1.8, Z5-2: it closed, or loaded the next one, before the command ran, and a
//! refusal lost what was written).

use super::*;

impl MailApp {
    /// Keep the template `params` say; then close the dialog, or edit the one `then` names.
    /// Refused (as many templates as are kept, their file unread, the disk), the dialog says why.
    pub(crate) fn save_template(&mut self, params: &Value, then: Option<Option<String>>) {
        match self.session.run("templates.save", params) {
            Ok(_) => match (then, self.ui.dialog.as_mut()) {
                (Some(next), Some(Dialog::Templates(f))) => f.saved(&self.session, next.as_deref()),
                (Some(_), _) => {}
                (None, _) => self.ui.dialog = None,
            },
            Err(e) => self.refused(&e.to_string()),
        }
    }
}
