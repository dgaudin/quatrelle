// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Contacts CSV import and export actions, on a native disk and in the browser.

use crate::*;

impl ContactsCsvScope {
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
    /// Ask for a CSV natively, or for the browser's byte-backed picker.
    pub(crate) fn import_contacts_csv(&mut self) {
        if self.services.pick_later("contacts-csv") {
            return;
        }
        if let Some(path) = self.file_answer_one(FileAsk::ContactsCsv, Action::ImportContactsCsv) {
            self.open_handed(&path.to_string_lossy());
        }
    }

    /// Preview a browser-picked CSV through the same command and confirmation as a native file.
    pub(crate) fn open_picked_contacts_csv(&mut self, name: String, data: Vec<u8>) {
        if matches!(self.ui.dialog.as_ref(), Some(Dialog::AddFromFile(_))) {
            self.session.notice(tl!("Finish or close the dialog open in the main window first."), true);
            return;
        }
        if data.len() > quatrelle_engine::model::vcard::csv::MAX_INPUT_BYTES {
            self.session.notice(tl!("This CSV file is too big to import"), true);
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
    pub(crate) fn add_picked_contacts_csv(&mut self, name: &str, data: Vec<u8>) {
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

    /// Export the captured people view. The browser serializes without a path and downloads;
    /// the native command writes only after the system's Save dialog answers.
    pub(crate) fn export_contacts_csv(&mut self, scope: ContactsCsvScope) {
        if self.services.downloads() {
            match self.session.contacts_csv(&scope.query, scope.account(), scope.book()) {
                Ok(csv) => {
                    // The browser shows its own download; this service has no failure answer to report.
                    self.services.download("contacts.csv", &csv.bytes);
                    self.say_left_out(csv.incomplete as u64, csv.groups as u64);
                }
                Err(e) => self.contacts_csv_error(e),
            }
            return;
        }
        let again = Action::ExportContactsCsv(scope.clone());
        if let Some(path) = self.file_answer_one(FileAsk::Save("contacts.csv".into()), again) {
            match self.session.run("contacts.exportCsv", &scope.params(&path)) {
                Ok(v) => {
                    let count = |field: &str| v.get(field).and_then(Value::as_u64).unwrap_or(0);
                    self.session.notice(tf!("Saved {path}", path = path.display()), false);
                    self.say_left_out(count("incomplete"), count("groups"));
                }
                Err(e) => self.contacts_csv_error(e),
            }
        }
    }

    /// Say what an export couldn't take: a notice of its own, which stays as an error's does.
    fn say_left_out(&mut self, incomplete: u64, groups: u64) {
        let mut said = Vec::new();
        if incomplete > 0 {
            said.push(tf!(
                "Contacts with more than a CSV file can hold (a picture, a sixth e-mail address…): {n}. “Forward contact” makes a card (.vcf) that keeps everything.",
                n = incomplete
            ));
        }
        if groups > 0 {
            said.push(tf!("Contact groups left out: {n}.", n = groups));
        }
        if !said.is_empty() {
            self.session.notice(said.join(" "), true);
        }
    }

    fn contacts_csv_error(&mut self, error: quatrelle_engine::CmdError) {
        self.session.notice(tf!("Couldn't export contacts: {error}", error = why(&error)), true);
    }
}
