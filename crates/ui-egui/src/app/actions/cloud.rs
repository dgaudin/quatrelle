// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Attach File › Browse Nextcloud: the window over the user's own Nextcloud opens on the folder
//! last browsed for the account, and asks for it at once.

use super::*;

impl MailApp {
    /// Open the Nextcloud window for the message being written, and ask for its folder: the
    /// window waits on that ask, or says why it couldn't be made.
    pub(crate) fn cloud_browse(&mut self) {
        let Some(c) = &self.session.compose else { return };
        let mut d = Dialog::cloud_files(&self.session, c);
        if let Dialog::CloudFiles(f) = &mut d {
            match self.session.run("cloud.list", &json!({"account": f.account, "path": f.path})) {
                Ok(v) => f.ask = v.get("ask").and_then(Value::as_u64).unwrap_or_default(),
                Err(e) => f.error = Some(crate::i18n::error(e.to_string().trim_start_matches("bad parameters: "))),
            }
        }
        self.ui.dialog = Some(d);
    }
}

impl MailApp {
    /// Attach files of this computer to the message being written, as Attach File always has;
    /// but the first that would take the message past [`quatrelle_engine::ATTACH_MAX`] (alone or
    /// with what it carries) is offered as a link instead, when an account's Nextcloud allows
    /// links (the window asks: nothing is put up without its click). Without one, it is refused
    /// as before.
    pub(super) fn attach_or_offer(&mut self, paths: Vec<PathBuf>) {
        let max = u64::try_from(quatrelle_engine::ATTACH_MAX).unwrap_or(u64::MAX);
        let mut offered = false;
        for path in paths {
            let big = self.session.compose.as_ref().and_then(|c| {
                let size = std::fs::metadata(&path).ok().filter(std::fs::Metadata::is_file)?.len();
                (size > max || c.estimated_size().saturating_add(size) > max).then_some((c.id, size))
            });
            match big {
                Some((compose, size)) if !offered && self.links_offered() => {
                    self.ui.dialog = Some(Dialog::BigFile(crate::dialogs::BigFileForm { path, size }));
                    // Asked where the message is written (its own window when it has one).
                    self.ui.dialog_for = Some(compose);
                    offered = true;
                }
                _ => self.run("compose.attach", json!({"path": path.to_string_lossy()})),
            }
        }
    }

    /// Whether a big file of the message being written can go as a link: the Nextcloud
    /// `compose.uploadAndLink` puts it on (the message's account's, else the first signed in)
    /// allows public links.
    fn links_offered(&self) -> bool {
        let Some(c) = &self.session.compose else { return false };
        let account = self.session.cloud_accounts(&c.account).into_iter().next();
        account.is_some_and(|a| self.session.cloud_policy(&a).is_some_and(|p| p.allowed))
    }

    /// The rights of the message's link `link`, in their window (a link not made yet has none to
    /// change).
    pub(super) fn link_rights(&mut self, link: u64) {
        let Some(c) = &self.session.compose else { return };
        let Some(l) = c.links.iter().find(|l| l.local == link) else { return };
        let Some(form) = crate::dialogs::RightsForm::for_link(&self.session, l) else { return };
        self.ui.dialog = Some(Dialog::LinkRights(Box::new(form)));
        self.ui.dialog_for = Some(c.id);
    }
}
