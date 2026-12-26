# Searching mail

The search box looks in the folder on view, the folders inside it, the mailbox or every mailbox
(the menu at its left), and works offline. How the index is built and what the servers are asked is
in [architecture.md](architecture.md), "Search"; this page is what can be typed, and the files
attached.

## What can be typed

| Typed | Finds |
|---|---|
| `budget` | the word anywhere: subject, people, text, files' names, and what the files attached say. The beginning of a word is enough (`proj` finds "project"), and accents don't count |
| `"the final budget"` | the words as written, one after the other |
| `from:ana`, `to:jun` | the sender; the people it went to (`cc:` too). `from:ana,jun`: either |
| `subject:budget`, `body:budget` | the word in the subject; in the text, the files aside |
| `attachment:invoice` | a file's **name** |
| `infile:deposit` | what is written **in** a file attached, and nowhere else |
| `has:attachment`, `is:unread`, `is:flagged`, `is:important`, `is:categorized`, `is:pinned`, `is:complete`, `is:awaiting` | what the message is |
| `category:work`, `larger:2MB`, `smaller:100KB` | its category, its size |
| `received:2024-03`, `sent:"last week"`, `after:2024-03-01`, `before:2024` | its dates |
| `-draft`, `-infile:draft` | what doesn't have it |
| `ana OR jun`, `(from:ana is:unread) OR subject:x` | either; brackets group |

The Search tab puts the commonest of these in the box: From, Sent To, Subject, In attachments, Has
Attachments…

## Inside the files attached

A message found by what one of its files says shows that file and the words around the one looked
for, where its preview is: *In Lease.pdf: …the tenant pays the deposit…*. When the message has the
words itself, its preview stays.

**What is read:** PDF; Word, Excel and PowerPoint (`.docx`, `.xlsx`, `.pptx` and their templates),
with notes and comments; OpenDocument (`.odt`, `.ods`, `.odp`); RTF; text and web files; the
messages attached, and their own files. A file goes by what's in it, not by its name.

**What isn't:** a protected file, silently; the Office formats from before 2007 (`.doc`, `.xls`,
`.ppt`) and Outlook's `.msg`; what's in an archive (`.zip`); a page that is only a picture (a scan
with no text behind it); a PDF packed in one of two old ways (LZW, run lengths). Of a very long
file, the first 400,000 characters; of a message's files together, the first million; a message over
96 MB isn't read. Of what was read, the first 20,000 different words of a message are found, and 2 million
of a folder's.

**When:** once nobody has touched Quatrelle's window for a minute, one message at a time with a rest
after each, the newest first. It stops as soon as someone is back, and goes on from there the next
time, after Quatrelle was closed too. **Only the messages kept on this computer are read:** nothing
is ever downloaded for it (File › Options › Data says how much mail is kept).

**File › Options › Search** turns it off and says the room it takes. Off, what was read is removed
from this computer. The command is `search.files` (`{"on": false}`).

### Where it's kept

Beside the folder's mail, in the account's data file: a text a message
(`<folder>/files/<validity>-<number>.json`) and the words of all of them (`words.idx`). It is as
readable as the mail it comes from, and no more: a message that came enciphered (S/MIME, PGP) isn't
read, even when Quatrelle can open it. A message deleted takes its text with it at once, and its
words the next time the folder is gone through; it isn't found meanwhile. A folder deleted takes
all of it, and an account removed what a data file doesn't keep.

### What it costs

Measured on 10,000 made-up files (5,000 PDFs of three pages, 2,500 Word documents, 1,250 workbooks,
1,250 texts; 45 MB of messages, 67 MB of text in them), in a release build
(`bench::inside`, `crates/engine/src/bench/inside.rs`):

| | |
|---|---|
| Reading them all, with the rests | 103 s, the reader itself at work for about 22 s (4 ms a PDF, under 1 ms the others) |
| Kept on the disk | 48 MB (5 KB a file); the data file grew by 61 MB |
| Another start, all of it read already | 1 s of looking, off the window's thread |
| The first search of a run | 0.8 s until it's complete, no call of the window's over 6 ms |
| The next ones | under 5 ms; a phrase 0.3 s, in calls of 6 ms |
| Memory once a search was made | about 160 MB more (16 KB a file: every number of a workbook is a word) |

### What is hostile in it

Nobody opened these files, and anyone can send one. So:

- What a PDF's streams and a zip's parts unpack to is counted before or as they're unpacked, and
  stops at a cap (64 MB for an Office file, 96 MB for a PDF's stream and 1 GB for all of them, read
  into nothing).
- A document's own entities are left as they're written.
- A message has 20 seconds; each file is read behind a guard, so one that breaks its reader costs
  its own text alone.
- What takes the whole app down (a stack, the memory) is met once more: a note is left on the disk
  before the messages are read, those it names are read one by one at the next start, and one that
  did it twice isn't read again.
- A reader caught where it can't be told to stop is left behind after 90 seconds: its message is
  given up, and the reading goes on in another thread.
- Nothing in a file is followed: no link, no picture, no script.

### On each kind of account

The same everywhere, since only what's on this computer is read; an account kept online only keeps
what was read in memory, as its mail. The servers aren't asked `infile:`: IMAP, JMAP and Microsoft
Graph have no word for it, and Exchange's `attachment:` doesn't tell a name from a text. A plain
word is asked of them as before, and Exchange's search may find it in a file that isn't here.
In the browser, files aren't read; `quatrelle-cli search` finds what the window has read.
