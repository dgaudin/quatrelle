// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The store: what the files attached to a folder's messages say, as read for search. All of it
//! is in one place of the folder's (`<folder-hash>/files/`: a text a message, and the words of
//! all), so that it's measured and let go of at once; a message's goes with its source.

use crate::*;

/// Most bytes read back of one message's texts (they're written within a million characters), and
/// of a folder's words.
const MAX_TEXT: u64 = 16 << 20;
const MAX_WORDS: u64 = 256 << 20;

/// What a message's files say, and the rule it was read by, as the one who read it numbers them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeptFiles {
    pub rule: u8,
    pub files: Vec<quatrelle_model::search::FileText>,
}

/// How far a folder's files were read, kept beside their words: a folder that didn't change since
/// isn't gone through again at the next start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilesPass {
    /// The rule they were read by ([`KeptFiles::rule`]).
    pub rule: u8,
    /// The folder's list then ([`Store::folder_version`]).
    pub version: u64,
    /// When its words were last written, and the messages come or gone since that aren't in them.
    pub written: i64,
    pub unwritten: usize,
    /// When its newest message is from.
    pub newest: i64,
    /// Some of its messages have files and no source here.
    pub waiting: bool,
    /// Messages whose files have more words than are kept.
    pub cut: usize,
}

impl Store {
    fn files_dir(&self, account: &str, folder: &str) -> PathBuf {
        self.folder_dir(account, folder).join("files")
    }

    pub(super) fn files_text_path(&self, key: &MessageKey) -> PathBuf {
        self.files_dir(&key.account, &key.folder).join(format!("{}-{}.json", key.validity, key.uid))
    }

    /// Keep what a message's files say (none of them saying anything is kept too: it isn't read
    /// again).
    pub fn save_files_text(&self, key: &MessageKey, kept: &KeptFiles) -> Result<()> {
        self.write_json(&self.files_text_path(key), kept)
    }

    /// What a message's files say, when they were read (a damaged file is read again as missing).
    pub fn load_files_text(&self, key: &MessageKey) -> Option<KeptFiles> {
        let bytes = self.files.read_within(&self.files_text_path(key), MAX_TEXT).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// The messages of a folder whose files were read, by validity and number.
    pub fn files_read(&self, account: &str, folder: &str) -> HashSet<(u32, u32)> {
        let names = self.files.list(&self.files_dir(account, folder)).into_iter();
        names
            .filter_map(|(n, _)| {
                let (validity, uid) = n.strip_suffix(".json")?.split_once('-')?;
                Some((validity.parse().ok()?, uid.parse().ok()?))
            })
            .collect()
    }

    /// Where it's noted how far a folder's files were gone through.
    pub(super) fn files_pass_path(&self, account: &str, folder: &str) -> PathBuf {
        self.files_dir(account, folder).join("pass.json")
    }

    /// A message's source went, or isn't the same any more: what its files said goes.
    pub fn remove_files_text(&self, key: &MessageKey) {
        let _ = self.files.remove_file(&self.files_text_path(key));
        self.forget_files_pass(&key.account, &key.folder);
    }

    pub fn save_files_pass(&self, account: &str, folder: &str, pass: &FilesPass) -> Result<()> {
        self.write_json(&self.files_pass_path(account, folder), pass)
    }

    pub fn load_files_pass(&self, account: &str, folder: &str) -> Option<FilesPass> {
        let bytes = self.files.read_within(&self.files_pass_path(account, folder), 4096).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// The folder is to be gone through again: a source came or went.
    pub fn forget_files_pass(&self, account: &str, folder: &str) {
        let _ = self.files.remove_file(&self.files_pass_path(account, folder));
    }

    /// Keep the words of a folder's files (bytes of `quatrelle_model::search::FolderIndex`).
    pub fn save_files_index(&self, account: &str, folder: &str, bytes: &[u8]) -> Result<()> {
        self.files.write(&self.files_dir(account, folder).join("words.idx"), bytes)
    }

    pub fn load_files_index(&self, account: &str, folder: &str) -> Option<Vec<u8>> {
        self.files.read_within(&self.files_dir(account, folder).join("words.idx"), MAX_WORDS).ok()
    }

    /// Bytes a folder's texts and their words take here.
    pub fn files_index_size(&self, account: &str, folder: &str) -> u64 {
        self.files.size(&self.files_dir(account, folder))
    }

    /// Let go of all that was read of a folder's files.
    pub fn forget_files(&self, account: &str, folder: &str) -> Result<()> {
        let dir = self.files_dir(account, folder);
        match self.files.remove_dir_all(&dir) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(io_err(&dir)(e)),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quatrelle_model::search::FileText;

    fn key(uid: u32) -> MessageKey {
        MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 3, uid }
    }

    fn said(text: &str) -> KeptFiles {
        KeptFiles { rule: 1, files: vec![FileText { name: "plan.pdf".into(), text: text.into() }] }
    }

    /// In memory, in files, and in a data file: what a message's files say goes with its source,
    /// and when that's written again; a folder's go together; what they take is told apart from
    /// the mail.
    #[test]
    fn what_the_files_say_goes_with_the_message() {
        let dir = std::env::temp_dir().join(format!("quatrelle-inside-{}", std::process::id()));
        let stores = [Store::memory(), Store::open(dir.join("a")).unwrap(), Store::open_packed(dir.join("b"), dir.join("files")).unwrap()];
        for (n, s) in stores.iter().enumerate() {
            s.save_folders("a1", &[quatrelle_model::Folder { path: "INBOX".into(), ..Default::default() }]).unwrap();
            for uid in 1..=4 {
                s.write_body(&key(uid), b"source").unwrap();
            }
            let mail = s.folder_sizes("a1").unwrap();
            for uid in 1..=3 {
                s.save_files_text(&key(uid), &said("ground floor")).unwrap();
            }
            s.save_files_text(&key(4), &KeptFiles::default()).unwrap();
            s.save_files_index("a1", "INBOX", b"words").unwrap();
            let pass = FilesPass { rule: 1, version: 7, ..Default::default() };
            s.save_files_pass("a1", "INBOX", &pass).unwrap();
            assert_eq!(s.load_files_pass("a1", "INBOX"), Some(pass), "store {n}");
            assert_eq!(s.load_files_text(&key(1)), Some(said("ground floor")), "store {n}");
            assert_eq!(s.load_files_text(&key(4)), Some(KeptFiles::default()), "read, and nothing in it");
            assert_eq!(s.files_read("a1", "INBOX"), (1..=4).map(|u| (3, u)).collect(), "store {n}");
            assert!(s.files_index_size("a1", "INBOX") > 0, "store {n}");
            assert_eq!(s.folder_sizes("a1").unwrap(), mail, "store {n}: the mail's own size");
            assert_eq!(s.cached_bodies("a1", "INBOX", 3).len(), 4);
            s.remove_body(&key(1));
            assert_eq!(s.load_files_pass("a1", "INBOX"), None, "store {n}: to be gone through again");
            s.write_body(&key(2), b"another").unwrap();
            s.keep_bodies(&[(key(3), b"another".to_vec())]).unwrap();
            assert_eq!(s.files_read("a1", "INBOX"), HashSet::from([(3, 4)]), "store {n}");
            s.forget_files("a1", "INBOX").unwrap();
            assert_eq!((s.files_read("a1", "INBOX").len(), s.files_index_size("a1", "INBOX")), (0, 0), "store {n}");
            assert_eq!((s.load_files_index("a1", "INBOX"), s.read_body(&key(4))), (None, Some(b"source".to_vec())), "store {n}");
            s.forget_files("a1", "INBOX").unwrap();
        }
        drop(stores);
        let _ = std::fs::remove_dir_all(dir);
    }
}
