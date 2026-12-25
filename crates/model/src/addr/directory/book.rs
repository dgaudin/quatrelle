// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A copy of the organisation's address book kept on this computer: hundreds of thousands of
//! people in one text ([`BookFile`]: a line each, its fields parted by a tab), and the same
//! opened ([`Book`]), where a name typed is found in one pass over one folded text.
//!
//! What's hostile: the file, which could have been changed: bounded when it's read
//! ([`MAX_FILE`]), every line cleaned as a server's answer is, one that says no one left out.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{Colleague, MAX_PEOPLE};
use crate::addr::AddresseeKind;
use crate::search::fold_word;

/// The account's file holding it, and the longest one read.
pub const BOOK_DOC: &str = "directory.json";
pub const MAX_FILE: u64 = 128 << 20;
/// The most text a copy holds.
pub const MAX_TEXT: usize = 96 << 20;

/// The copy as its file has it.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BookFile {
    /// The server's own number for this copy: one with the same isn't taken again.
    pub seq: u32,
    /// When it was taken (Unix seconds).
    pub taken: i64,
    /// A line for each: name, address, kind, job title, department, office, phone, mobile, company.
    pub text: String,
}

/// Its text and people aren't shown.
impl fmt::Debug for BookFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BookFile({}, {} bytes)", self.seq, self.text.len())
    }
}

impl BookFile {
    pub fn new(seq: u32, taken: i64) -> BookFile {
        BookFile { seq, taken, text: String::new() }
    }

    /// One more person; `false` when the copy holds all it can.
    pub fn push(&mut self, c: &Colleague) -> bool {
        let kind = if c.kind == AddresseeKind::Unknown { "" } else { c.kind.code() };
        let fields = [&c.name, &c.address, kind, &c.title, &c.department, &c.office, &c.phone, &c.mobile, &c.company];
        let more = fields.iter().fold(fields.len(), |n, f| n.saturating_add(f.len()));
        if self.text.len().saturating_add(more) > MAX_TEXT {
            return false;
        }
        for (i, f) in fields.iter().enumerate() {
            if i > 0 {
                self.text.push('\t');
            }
            // Cleaned already, a field holds neither; whatever would is a space.
            self.text.extend(f.chars().map(|c| if matches!(c, '\t' | '\n') { ' ' } else { c }));
        }
        self.text.push('\n');
        true
    }
}

/// A line of the copy, as a person; `None` when it says no one.
fn read_line(line: &str) -> Option<Colleague> {
    let mut f = line.split('\t');
    let mut next = || f.next().unwrap_or("").to_string();
    let c = Colleague {
        name: next(),
        address: next(),
        kind: AddresseeKind::from_code(&next()).unwrap_or_default(),
        title: next(),
        department: next(),
        office: next(),
        phone: next(),
        mobile: next(),
        company: next(),
    }
    .cleaned();
    (!c.name.is_empty() || !c.address.is_empty()).then_some(c)
}

/// The copy opened: its people sorted by name, found by the start of any word of their name or
/// by their address. Cheap to clone.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(from = "BookFile", into = "BookFile")]
pub struct Book(Arc<Opened>);

#[derive(Default)]
struct Opened {
    file: BookFile,
    /// Where each person's line starts and ends in the file's text, sorted by name.
    lines: Vec<(u32, u32)>,
    /// Their names and addresses folded, a line each in the same order, and where each starts.
    folded: String,
    starts: Vec<u32>,
}

impl PartialEq for Book {
    fn eq(&self, other: &Book) -> bool {
        self.0.file == other.0.file
    }
}

impl Eq for Book {}

impl fmt::Debug for Book {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Book({}, {} people)", self.0.file.seq, self.len())
    }
}

impl From<Book> for BookFile {
    fn from(b: Book) -> BookFile {
        b.0.file.clone()
    }
}

impl From<BookFile> for Book {
    fn from(file: BookFile) -> Book {
        // Offsets are kept on 32 bits: a text past the cap is none.
        if file.text.len() > MAX_TEXT {
            return Book::default();
        }
        let most = usize::try_from(MAX_PEOPLE).unwrap_or(usize::MAX);
        let mut rows: Vec<(String, u32, u32)> = Vec::new();
        let mut at = 0usize;
        for line in file.text.split('\n') {
            let end = at.saturating_add(line.len());
            if rows.len() < most
                && let Some(c) = read_line(line)
                && let (Ok(from), Ok(to)) = (u32::try_from(at), u32::try_from(end))
            {
                rows.push((format!("{}\t{}", fold_word(c.display()), c.address.to_lowercase()), from, to));
            }
            at = end.saturating_add(1);
        }
        rows.sort();
        let mut o = Opened { lines: Vec::with_capacity(rows.len()), starts: Vec::with_capacity(rows.len()), ..Default::default() };
        for (folded, from, to) in rows {
            let Ok(start) = u32::try_from(o.folded.len()) else { break };
            o.starts.push(start);
            o.lines.push((from, to));
            o.folded.push_str(&folded);
            o.folded.push('\n');
        }
        o.file = file;
        Book(Arc::new(o))
    }
}

impl Book {
    pub fn len(&self) -> usize {
        self.0.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.lines.is_empty()
    }

    pub fn seq(&self) -> u32 {
        self.0.file.seq
    }

    /// When it was taken from the server (Unix seconds).
    pub fn taken(&self) -> i64 {
        self.0.file.taken
    }

    /// The `i`th person, by name.
    pub fn get(&self, i: usize) -> Option<Colleague> {
        let (from, to) = *self.0.lines.get(i)?;
        read_line(self.0.file.text.get(usize::try_from(from).ok()?..usize::try_from(to).ok()?)?)
    }

    /// The people `query` finds, by name: a word of their name, or their address, starting so;
    /// `max` at most, and whether there are more.
    pub fn find(&self, query: &str, max: usize) -> (Vec<Colleague>, bool) {
        let q = fold_word(query.split_whitespace().collect::<Vec<_>>().join(" ").as_str()).into_owned();
        let mut out = Vec::new();
        let mut from = 0usize;
        while !q.is_empty() {
            let Some(rest) = self.0.folded.get(from..) else { break };
            let Some(hit) = rest.find(&q) else { break };
            let at = from.saturating_add(hit);
            let row = self.row_at(at);
            // Inside a word (`ann` in `joann`): further on, in the same line maybe.
            let starts = self.0.folded.get(..at).and_then(|s| s.chars().next_back()).is_none_or(|c| !c.is_alphanumeric());
            if !starts {
                from = at.saturating_add(q.chars().next().map_or(1, char::len_utf8));
                continue;
            }
            if out.len() >= max {
                return (out, true);
            }
            out.extend(self.get(row));
            // The next line: a person is found once.
            match self.0.starts.get(row.saturating_add(1)) {
                Some(next) => from = usize::try_from(*next).unwrap_or(usize::MAX),
                None => break,
            }
        }
        (out, false)
    }

    /// The person with this address.
    pub fn by_address(&self, address: &str) -> Option<Colleague> {
        let address = address.trim().to_lowercase();
        if address.is_empty() || address.contains(['\t', '\n']) {
            return None;
        }
        let at = self.0.folded.find(&format!("\t{address}\n"))?;
        self.get(self.row_at(at))
    }

    /// The line the folded text's byte `at` is in.
    fn row_at(&self, at: usize) -> usize {
        let at = u32::try_from(at).unwrap_or(u32::MAX);
        self.0.starts.partition_point(|s| *s <= at).saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(name: &str, address: &str) -> Colleague {
        Colleague { name: name.into(), address: address.into(), kind: AddresseeKind::Person, title: "Engineer".into(), ..Default::default() }
    }

    fn book(people: &[Colleague]) -> Book {
        let mut f = BookFile::new(7, 1_000);
        assert!(people.iter().all(|c| f.push(c)));
        f.into()
    }

    #[test]
    fn a_copy_finds_people_by_the_start_of_a_word_or_their_address() {
        let b = book(&[person("Zoé Park", "zoe@x.example"), person("Joann Lee", "jo@x.example"), person("Ann-Marie Hélène", "am@x.example")]);
        let names = |q: &str| b.find(q, 10).0.into_iter().map(|c| c.name).collect::<Vec<_>>();
        assert_eq!(b.len(), 3);
        assert_eq!(b.get(0).unwrap().name, "Ann-Marie Hélène", "sorted by name");
        assert_eq!(names("ann"), ["Ann-Marie Hélène"], "not inside Joann");
        assert_eq!(names("helene"), ["Ann-Marie Hélène"]);
        assert_eq!(names("ZOE"), ["Zoé Park"]);
        assert_eq!(names("jo@x"), ["Joann Lee"]);
        assert_eq!(names("zoe  park"), ["Zoé Park"]);
        assert!(names("").is_empty() && names("nobody").is_empty() && names("\t").is_empty());
        assert_eq!(b.find("x.example", 2), (vec![b.get(0).unwrap(), b.get(1).unwrap()], true));
        assert_eq!(b.by_address("JO@x.example").unwrap().title, "Engineer");
        assert_eq!(b.by_address("o@x.example"), None, "the whole address only");
    }

    #[test]
    fn a_changed_file_gives_no_one_it_should_not() {
        let text = "\n\t\t\nAnn\u{202E}\tann@x.example\tnonsense\nBo\tbo x\nZed\n".to_string();
        let b = Book::from(BookFile { seq: 1, taken: 0, text });
        assert_eq!(b.len(), 3);
        assert_eq!((b.get(0).unwrap().name, b.get(0).unwrap().kind), ("Ann".into(), AddresseeKind::Unknown));
        assert_eq!(b.get(1).unwrap().address, "");
        assert_eq!(b.get(3), None);
    }

    #[test]
    fn a_big_copy_is_searched_in_one_quick_pass() {
        let mut f = BookFile::new(1, 0);
        for i in 0..200_000u32 {
            assert!(f.push(&person(&format!("Person {i:06} Name{}", i % 977), &format!("p{i}@x.example"))));
        }
        let json = serde_json::to_string(&f).unwrap();
        assert!(u64::try_from(json.len()).unwrap() < MAX_FILE);
        let b = Book::from(f);
        assert_eq!(b.len(), 200_000);
        let t = std::time::Instant::now();
        assert_eq!(b.find("p199999@", 50).0.len(), 1);
        assert_eq!(b.find("name976", 50).0.len(), 50);
        assert!(t.elapsed().as_secs() < 2, "{:?}", t.elapsed());
    }
}
