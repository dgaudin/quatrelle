// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Contacts brought in from a file and written to one, on a native disk and in the browser.

use crate::*;

impl ContactsScope {
    fn account(&self) -> Option<&str> {
        self.book.as_ref().map(|(account, _)| account.as_str())
    }

    fn book(&self) -> Option<&str> {
        self.book.as_ref().map(|(_, book)| book.as_str())
    }

    fn params(&self, path: &std::path::Path) -> Value {
        let mut params = serde_json::Map::new();
        params.insert("path".into(), json!(path.to_string_lossy()));
        params.insert("query".into(), json!(self.query.clone()));
        if let Some((account, book)) = &self.book {
            params.insert("account".into(), json!(account));
            params.insert("book".into(), json!(book));
        }
        Value::Object(params)
    }
}

/// A refusal in the interface's language, without the engine's word for it.
fn why(error: &quatrelle_engine::CmdError) -> String {
    crate::i18n::error(error.to_string().trim_start_matches("bad parameters: "))
}

impl MailApp {
    /// Ask for a contacts file natively, or with the browser's byte-backed picker.
    pub(crate) fn import_contacts(&mut self) {
        if self.services.pick_later("contacts") {
            return;
        }
        if let Some(path) = self.file_answer_one(FileAsk::Contacts, Action::ImportContacts) {
            self.open_handed(&path.to_string_lossy());
        }
    }

    /// Preview a browser-picked contacts file through the same command and confirmation as a
    /// native one.
    pub(crate) fn open_picked_contacts(&mut self, name: String, data: Vec<u8>) {
        if matches!(self.ui.dialog.as_ref(), Some(Dialog::AddFromFile(_))) {
            self.session.notice(tl!("Finish or close the dialog open in the main window first."), true);
            return;
        }
        if data.len() > quatrelle_engine::model::vcard::csv::MAX_INPUT_BYTES {
            self.session.notice(tl!("This file is too big to import"), true);
            return;
        }
        let params = json!({"name": name.clone(), "data": data.as_slice()});
        match self.session.run("file.open", &params) {
            Ok(v) => {
                self.ui.backstage = None;
                if v.get("kind").and_then(Value::as_str) == Some("contacts") {
                    self.ui.dialog = Some(Dialog::AddFromFile(Box::new(dialogs::FileHolds::from_picked_answer(&v, name, data))));
                } else {
                    self.ui.dialog = Some(Dialog::preview(&v, &self.session.clock));
                }
            }
            Err(e) => self.session.notice(tf!("Couldn't open {file}: {error}", file = name, error = why(&e)), true),
        }
    }

    /// Add a calendar or contacts file which the user agreed to, and show it.
    pub(crate) fn add_file(&mut self, path: &str) {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
        let result = self.session.run("file.add", &json!({"path": path}));
        self.finish_add_file(&name, result);
    }

    /// Add the bytes kept by the browser confirmation dialog.
    pub(crate) fn add_picked_contacts(&mut self, name: &str, data: Vec<u8>) {
        let result = self.session.run("file.add", &json!({"name": name, "data": data.as_slice()}));
        self.finish_add_file(name, result);
    }

    fn finish_add_file(&mut self, name: &str, result: quatrelle_engine::CmdResult) {
        // How many the answer says were added or left out (none when it doesn't say).
        let tally = |answer: &Value, field: &str| answer.get(field).and_then(Value::as_u64).unwrap_or(0);
        match result {
            Ok(v) => {
                let left_out = tally(&v, "skipped");
                let left_out =
                    if left_out > 0 { format!(" {}", tf!("Left out because they couldn't be read: {n}", n = left_out)) } else { String::new() };
                let calendar = v.get("kind").and_then(Value::as_str) == Some("calendar");
                let added = if calendar {
                    self.run("view.calendar", json!({}));
                    tf!("Added to your calendar from {file}: {n}", file = name, n = tally(&v, "added"))
                } else {
                    self.run("view.people", json!({}));
                    tf!("Added to your contacts from {file}: {n}", file = name, n = tally(&v, "added"))
                };
                self.session.notice(format!("{added}{left_out}"), false);
            }
            Err(e) => self.session.notice(tf!("Couldn't open {file}: {error}", file = name, error = why(&e)), true),
        }
    }

    /// Export the captured people view as CSV. The browser serializes without a path and
    /// downloads; the native command writes only after the system's Save dialog answers.
    pub(crate) fn export_contacts_csv(&mut self, scope: ContactsScope) {
        if self.services.downloads() {
            match self.session.contacts_csv(&scope.query, scope.account(), scope.book()) {
                Ok(csv) => {
                    // The browser shows its own download; this service has no failure answer to report.
                    self.services.download("contacts.csv", &csv.bytes);
                    self.say_csv_left_out(csv.incomplete as u64, csv.groups as u64);
                }
                Err(e) => self.contacts_not_exported(e),
            }
            return;
        }
        if let Some(v) = self.contacts_saved("contacts.exportCsv", "contacts.csv", &scope, Action::ExportContactsCsv(scope.clone())) {
            let count = |field: &str| v.get(field).and_then(Value::as_u64).unwrap_or(0);
            self.say_csv_left_out(count("incomplete"), count("groups"));
        }
    }

    /// [`MailApp::export_contacts_csv`] as one file of contact cards, which holds everything.
    pub(crate) fn export_contacts_vcf(&mut self, scope: ContactsScope) {
        if self.services.downloads() {
            let mut bytes = Vec::new();
            match self.session.write_contacts_vcf(&scope.query, scope.account(), scope.book(), &mut bytes) {
                Ok(said) => {
                    self.services.download("contacts.vcf", &bytes);
                    self.say_vcf_left_out(said.coming as u64, said.groups_left_out as u64, said.pictures_left_out as u64);
                }
                Err(e) => self.contacts_not_exported(e),
            }
            return;
        }
        if let Some(v) = self.contacts_saved("contacts.exportVcf", "contacts.vcf", &scope, Action::ExportContactsVcf(scope.clone())) {
            let count = |field: &str| v.get(field).and_then(Value::as_u64).unwrap_or(0);
            self.say_vcf_left_out(count("coming"), count("groupsLeftOut"), count("picturesLeftOut"));
        }
    }

    /// Ask where to save an export (`again` once that's answered), then write it: the command's
    /// answer once it's saved, and said to be.
    fn contacts_saved(&mut self, command: &'static str, name: &str, scope: &ContactsScope, again: Action) -> Option<Value> {
        let path = self.file_answer_one(FileAsk::Save(name.into()), again)?;
        match self.session.run(command, &scope.params(&path)) {
            Ok(v) => {
                self.session.notice(tf!("Saved {path}", path = path.display()), false);
                Some(v)
            }
            Err(e) => {
                self.contacts_not_exported(e);
                None
            }
        }
    }

    fn say_csv_left_out(&mut self, incomplete: u64, groups: u64) {
        let incomplete = (incomplete > 0).then(|| {
            tf!(
                "Contacts with more than a CSV file can hold (a picture, a sixth e-mail address…): {n}. “Export contacts (.vcf)” makes a file that keeps everything.",
                n = incomplete
            )
        });
        self.say_left_out([incomplete, (groups > 0).then(|| tf!("Contact groups left out: {n}.", n = groups))]);
    }

    fn say_vcf_left_out(&mut self, coming: u64, groups: u64, pictures: u64) {
        self.say_left_out([
            (coming > 0)
                .then(|| tf!("Pictures and contact groups still coming from the server: {n}. Export again in a moment to have them.", n = coming)),
            (groups > 0).then(|| tf!("Contact groups left out, with a member who has no address or can't be read here: {n}.", n = groups)),
            (pictures > 0).then(|| tf!("Pictures left out, too big to be kept on this computer: {n}.", n = pictures)),
        ]);
    }

    /// Say what an export couldn't take: a notice of its own, which stays as an error's does.
    fn say_left_out(&mut self, said: impl IntoIterator<Item = Option<String>>) {
        let said: Vec<String> = said.into_iter().flatten().collect();
        if !said.is_empty() {
            self.session.notice(said.join(" "), true);
        }
    }

    fn contacts_not_exported(&mut self, error: quatrelle_engine::CmdError) {
        self.session.notice(tf!("Couldn't export contacts: {error}", error = why(&error)), true);
    }
}
