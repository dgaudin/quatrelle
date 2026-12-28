# Searching mail

The search box looks in the folder on view, the folders inside it, the mailbox or every mailbox
(the menu at its left), and works offline. How the index is built and what the servers are asked is
in [architecture.md](architecture.md), "Search"; this page is what can be typed, and the files
attached.

## What can be typed

| Typed | Finds |
|---|---|
| `budget` | the word anywhere: subject, people, text, files' names, and what the files attached say, once that's turned on. The beginning of a word is enough (`proj` finds "project"), and accents don't count |
| `"the final budget"` | the words as written, one after the other |
| `from:ana`, `to:jun` | the sender; the people it went to (`cc:` too). `from:ana,jun`: either |
| `subject:budget`, `body:budget` | the word in the subject; in the text, the files aside |
| `attachment:invoice` | a file's **name** |
| `infile:deposit` | what is written **in** a file attached, and nowhere else. While the files aren't searched, the list says so and offers to turn it on |
| `has:attachment`, `is:unread`, `is:flagged`, `is:important`, `is:categorized`, `is:pinned`, `is:complete`, `is:awaiting` | what the message is |
| `category:work`, `larger:2MB`, `smaller:100KB` | its category, its size |
| `received:2024-03`, `sent:"last week"`, `after:2024-03-01`, `before:2024` | its dates |
| `-draft`, `-infile:draft` | what doesn't have it |
| `ana OR jun`, `(from:ana is:unread) OR subject:x` | either; brackets group |

The Search tab puts the commonest of these in the box: From, Sent To, Subject, In attachments, Has
Attachments…

## Inside the files attached

**Off at first.** File › Options › Search turns it on, as does the button above the results of a search
with `infile:`; both say what it does and what it takes. The command is `search.files` (`{"on": true}`).
Turned off again, what was read is removed from this computer.

A message found by what one of its files says shows that file and the words around the one looked
for, where its preview is: *In Lease.pdf: …the tenant pays the deposit…*. When the message has the
words itself, its preview stays.

**What is read:** PDF; Word, Excel and PowerPoint (`.docx`, `.xlsx`, `.pptx` and their templates),
with notes and comments; OpenDocument (`.odt`, `.ods`, `.odp`); RTF; text and web files; the
messages attached, and their own files. A file goes by what's in it, not by its name.

**What isn't:** a protected file, silently; the Office formats from before 2007 (`.doc`, `.xls`,
`.ppt`) and Outlook's `.msg`; what's in an archive (`.zip`); a page that is only a picture (a scan
with no text behind it); a PDF whose packings can't be counted before it's opened (below). Nothing in
Junk Email, nor in its subfolders. Of a very long file, the first 400,000 characters; of a message's
files together, the first million; a message over 96 MB isn't read.

**What is read and still not found:**
- a number on its own: no list of words has them (a workbook would fill it). One is found in a phrase
  with a word beside it, `"invoice 4815"`;
- past 3,000 different words in a message's files, the rest of them;
- the folders with the oldest mail, once the words of all of them take 256 MB of memory.

File › Options › Search counts the messages and the folders this leaves out.

**When:** once nobody has touched Quatrelle's window for a minute, one message at a time with a rest
after each: the Inbox first, then the folders with the newest mail, and in each the newest first. It
stops as soon as someone is back, and goes on from there the next time, after Quatrelle was closed
too. **What was read is found as soon as it stops**, whether its folder was read to the end or not,
and by steps as it goes on. **Only the messages kept on this computer are read:** nothing is ever
downloaded for it (File › Options › Data says how much mail is kept).

**How far it is:** File › Options › Search says whether the reading waits for the window to be left
alone, is going on or is finished, how many messages were read of those with files on this computer,
and the room it takes. While some of the folders a search looks in aren't all read, it says of how many
messages: in the bar above the results of a search with `infile:`, on a line under those of another.
Nothing is said of a search the files have no part in (`from:`, `is:unread`…).

### Where it's kept

Beside the folder's mail, in the account's data file: a text a message
(`<folder>/files/<validity>-<number>.json`) the words of all of them (`words.idx`), and how far
the reading went (`pass.json`): a folder where nothing came isn't gone through again at the next start.
The words are one file, written again whole. As a folder is read, they're written, and given to the
search on screen, each time the messages read since are a quarter of those in it (fifty at least): what
is written on the way comes to five times the last file at most, however big the folder. When the
reading is stopped before the folder's end (someone is back, Quatrelle closes), a sixteenth is enough
(fifty at least). A folder read to its end has them written once fifty more messages came or went, or an
hour after the last time. What isn't in them yet is taken from its texts by the next start, the last
2,000 messages at most. It is as
readable as the mail it comes from, and no more: a message that came enciphered (S/MIME, PGP) isn't
read, even when Quatrelle can open it. A message deleted takes its text with it at once, and its
words the next time the folder is gone through; it isn't found meanwhile. A folder deleted takes
all of it, and an account removed what a data file doesn't keep.

### What it costs

Measured on 10,000 made-up files (5,000 PDFs of three pages, 2,500 Word documents, 1,250 workbooks,
1,250 texts; 45 MB of messages, 67 MB of text in them), in a release build
(`bench::inside`, `crates/engine/src/bench/inside.rs`; the last two lines, `what_the_words_cost`,
`crates/engine/src/session/searching/inside/tests.rs`):

| | |
|---|---|
| Reading them all, with the rests | 70 s, the reader itself at work for about 13 s (2.4 ms a PDF, under 0.5 ms the others) |
| Kept on the disk | 40 MB (4 KB a file); the data file grew by 53 MB |
| Another start, all of it read already | 0.02 s of looking, off the window's thread |
| The first search of a run | 0.2 s until it's complete, no call of the window's over 5 ms |
| The next ones | 2 ms; a phrase 0.2 s, in calls of 6 ms |
| Memory once a search was made | about 70 MB more (7 KB a file); 256 MB at most, however much there is |
| A folder's words written on the way | 21 times for 10,000 messages with files (9 MB, a tenth of a second each at the end), 31 for 100,000 (90 MB, 0.8 s): four times the file and once more at its end. At every fifty messages it would be 100 and 1,000 times |
| The first search after a reading was stopped | 0.9 s more, off the window's thread, for 2,000 messages not in the words yet |

### What is hostile in it

Nobody opened these files, and anyone can send one. So:

- What a zip's parts unpack to is counted as they're unpacked, and stops at 64 MB for a file.
- What a PDF's streams unpack to is counted before hayro has the file, which unpacks a stream whole
  however big it is (`mime::pdf`, the one door for the search, the thumbnail, the preview and the
  printing). Each stream is unpacked into nothing, **every packing's whole output going into the next**:
  256 MB at most for one packing, 512 MB for a file, less for what hayro keeps several of. What can't be
  counted is refused (packings named by reference, a packing hayro doesn't know), and so is a
  picture of over 128 million points (a sheet of 80 × 60 cm scanned at 400 dots an inch). In doubt, the
  file isn't read. A picture written in the middle of a page is looked for in the bytes of all that may
  be a page's content; what only looks like one there (a photo's bytes, "BI/" in the text) is told by
  reading the content as hayro will. A protected PDF isn't read for the
  search; when it asks for no password, it's drawn from a copy in clear, made in memory with nothing
  unpacked, and it is that copy that is counted and that hayro has.
- A document's own entities are left as they're written.
- A message has 20 seconds; each file is read behind a guard, so one that breaks its reader costs
  its own text alone.
- What takes the whole app down (a stack, the memory) does it twice at most: a note is left on the disk
  before the messages are read, those it names are read one by one at the next start, and the one that
  did it alone isn't read again.
- A reader caught where it can't be told to stop is left behind after 90 seconds, a computer asleep not
  counted: its message is given up, that thread writes nothing any more, and no file is read until the
  next start. File › Options › Search says so.
- Nothing in a file is followed: no link, no picture, no script.
- An AI agent doesn't search the files: `search_mail` finds by the mail alone.

### On each kind of account

The same everywhere, since only what's on this computer is read; an account kept online only keeps
what was read in memory, as its mail. The servers aren't asked `infile:`: IMAP, JMAP and Microsoft
Graph have no word for it, and Exchange's `attachment:` doesn't tell a name from a text. A plain
word is asked of them as before, and Exchange's search may find it in a file that isn't here.
In the browser, files aren't read; `quatrelle-cli search` finds what the window has read.
