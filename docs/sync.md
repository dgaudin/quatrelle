# How Quatrelle syncs

Quatrelle is local-first: the UI only ever reads the on-disk cache (`crates/store`), and per-account
worker threads (`crates/net/src/worker.rs`) keep that cache in step with the server. This page
describes the algorithm and the standards it follows.

## Per-folder state

For every folder the cache keeps (`FolderState`):

| Field | Meaning | Source |
|---|---|---|
| `validity` | UIDVALIDITY when the cache was filled | RFC 3501 §2.3.1.1 |
| `uid_next` | UIDNEXT at the last sync; UIDs at or above it are new | RFC 3501 §2.3.1.1 |
| `highest_modseq` | HIGHESTMODSEQ at the last sync (0 without CONDSTORE) | RFC 7162 §3.1 |
| `messages` | summaries (headers, flags, size, preview), newest first | |

Message sources live next to it as `<validity>/<uid>.eml`. A message is identified everywhere by
`(account, folder, UIDVALIDITY, UID)` (`MessageKey`), which RFC 3501 guarantees is never reused.

## A folder sync (`crates/net/src/sync.rs`)

1. **SELECT** the folder (with `(CONDSTORE)` when the server offers it). With QRESYNC enabled and a
   cached state, the SELECT carries `(QRESYNC (<uidvalidity> <modseq> <cached range>))` and the
   server answers steps 3 and 4 itself: `VANISHED (EARLIER)` lists the expunged UIDs and FETCH
   responses carry the changed flags (RFC 7162 §3.2.5), so only new mail is left to ask for.
2. **UIDVALIDITY check.** If it differs from the cache, every cached UID is meaningless: drop the
   folder's cache, including pending changes for it, and start over (RFC 4549 §4.1).
3. **Flag changes** for cached messages:
   - with CONDSTORE: `UID FETCH <cached range> (UID FLAGS) (CHANGEDSINCE <modseq>)` returns only what
     changed, and the fetch is skipped entirely when HIGHESTMODSEQ hasn't moved;
   - without: `UID FETCH <cached range> (UID FLAGS)` and compare.
4. **Deletions:** `UID SEARCH UID <cached range>` lists the survivors; everything else (and its cached
   source) is removed. With a time kept (`SyncOptions::since_days`, Outlook's Cached Exchange Mode
   "Mail to keep offline"), what the server received before it goes too, with its source
   (`Summary::received_at`, INTERNALDATE, not the message's own date), but for what a search of
   the server brought in.
5. **New mail:** `UID SEARCH UID <UIDNEXT>:*` (filtered, since `n:*` always returns the last message)
   then headers for those UIDs in chunks: `UID FETCH … (UID FLAGS RFC822.SIZE INTERNALDATE BODY.PEEK[HEADER])`.
   The first sync of a folder fetches only the newest `window` messages (1000 by default): of
   `UID SEARCH ALL`, or with a time kept of `UID SEARCH SINCE <day>` (what was received from the
   cutoff's day on; the few hours of that day before the cutoff aren't kept). A longer window, or
   a longer time, lists the folder again, once.
6. **Save** the new state atomically (temporary file + rename). Beside it, `kept.json` (IMAP's
   own, gone with the folder's cache) keeps the time the folder was listed with and the UIDs a
   search of the server brought in (newest 500), which stay however old while the server has them.
7. **Prefetch** the newest sources (40 by default, up to 2 MB each) with `BODY.PEEK[]` so they open
   instantly, can be searched, and fill in previews. Bigger or older messages download when opened.
   When every message kept is to be downloaded (`SyncOptions::full`), `sync::download_ahead`
   brings the rest, newest first, a budget at a time, any size.
8. **Counts:** `UID SEARCH UNSEEN` for the folder's unread count.

`PEEK` is used everywhere so syncing never marks mail as read.

## Download all (`account.downloadAll`)

Outlook's Download All: the engine lists the messages of an account (or one folder) that have no
source on this computer (`Store::has_body`), and asks the worker for them with `Job::FetchBody`,
32 at a time, sending one more as each answer comes back. That is the fetch already used to open a
message (`crates/net/src/worker.rs`), so every transport serves it: IMAP `BODY.PEEK[]`, JMAP and
Graph blobs, EWS `GetItem` with the MIME content, POP's copy. A source that arrives is indexed for
search as it is read (`Session::index_body`). `Session::download_progress` feeds the status bar,
messages already kept are never asked for again, and it stops by itself once the last one is here.

## A message's text first (Exchange, Graph and IMAP, `worker/rest.rs`)

A message can arrive in two ways. The usual one is `Job::FetchBody`: the whole source, then
`Event::Body`. The second is `Job::FetchTextFirst`, chosen by `Session::fetch_job` for an EWS or
Graph message that is not older mail read online, has files, and (EWS) is 1 MiB or more; and for
an IMAP message of 256 KiB or more not signed or encrypted (its header can't say whether it has
files: its structure will). The
worker asks the server for its body, headers and file list alone (EWS `GetItem` with named
fields, Graph `$expand=attachments`), builds a message from them with `mime::text_first` (its
files listed empty) and sends `Event::TextFirst`, so the pane shows the text at once. The whole
message is then downloaded by a thread of its own on a copy of the connection (`Rest`), one at a
time and the last asked first, and arrives as `Event::Body`, which replaces the text in place; only
that one is stored and indexed. The text phase reads the built message with
`mime::parse_text_first`, which keeps a name without an address.

Over IMAP (`protocols/imap/text_first.rs`) the server is asked for the message's `BODYSTRUCTURE`
first: a message of one part, signed or encrypted (`multipart/signed`, `multipart/encrypted`, a
PKCS #7 or PGP part), with no file, with more than 32 text parts or 8 MiB of text, or past 500
parts or 16 levels comes whole. Otherwise its header and its text parts alone are fetched
(`BODY.PEEK[HEADER]`, `BODY.PEEK[1.1]`…), each text part's header written from its structure
(servers differ on `BODY[1.1.MIME]`: GreenMail answers with the part above), the files listed
with their names (RFC 2231 and RFC 2047 decoded, `mime::part_name`) and sizes (a base64 part's
three quarters). The whole message comes on one more connection signed in as the main one is,
kept for the next message while there is one. The fuzz targets `imap` and `text_first` read
these answers.

Any failure of the text request sends the message the usual way; only a refused sign-in
(`NetError::Auth`) does not retry, to spare a locked account a second attempt. A server that
refuses the request (a field it doesn't know) turns the feature off for the session. If the
whole message is already stored, the thread answers with `Event::Body` straight away, so the
interface never waits for ever. A failed whole message gives `Event::BodyFailed` and the pane's
"Try again". "Download all", the CLI and the sync's own prefetch stay whole.
Left whole as well: the Outbox, older mail read online, signed or encrypted mail, invitations
and a message with a protected file. The fuzz target
`text_first` covers the builders.

## A message opened while the main connection works (`worker/opening.rs`, issue #24)

The main connection says when it is at work rather than waiting (`Worker::at_work`: a folder's
sync, the folder list, the calendars' and contacts' sync): it then takes a copy of itself, an EWS
client's `sibling()` with each folder's server id, or the IMAP account and what it signs in with.
A message opened meanwhile still goes to the main connection's queue, and to `Opened` too: if
the main connection hasn't started it 400 ms later (`GRACE`, enough for a short work to end), a
thread of its own brings it on the copy, the last opened first; whichever starts it first has it
(`Opened::claim`). On Exchange the copy finds the message's id by its Message-ID in its folder
(one `FindItem`): the numbering (some 550,000 ids on a big mailbox) stays with the main
connection and is never read again for this, and the second connection (sending, rooms, without
the numbering nor the public folders' routes) is not used. A big message's text comes first, as
above, then its whole on `Rest`; a small one comes whole; only the source is written, never the
folder's list. A copy refused its sign-in costs one refusal for the session: none is tried again
(`Rest::refuse`), and the main connection brings the messages after its work. Not found by its
Message-ID (none in the cache) or any other failure: the main connection brings it. Graph and
JMAP accounts wait for the main connection as before (their copy would need the numbering).

## The worker loop

- On start: connect (TLS, or STARTTLS with a fresh capability list), authenticate (`AUTHENTICATE PLAIN`
  with SASL-IR when offered, else `LOGIN`; non-ASCII credentials go as literals), `ENABLE QRESYNC`
  (or `ENABLE CONDSTORE` without it).
- Replay pending offline changes, then **sync all**: `LIST` (special-use roles from RFC 6154
  attributes, or the usual names), then every selectable folder, Inbox first. Between folders the
  worker serves body fetches and uploads queued edits, so the UI stays responsive during a long
  first sync. The status turns Online when mail is done; CalDAV/EWS calendars and contacts run
  afterwards, and a Microsoft 365 account's tasks sync with its Microsoft To Do lists too
  (Graph's `/todo` endpoints, with the delegated `Tasks.ReadWrite` permission).
- An IMAP account that hides folders (`model/src/addr/subscriptions.rs`: some unsubscribed from here, or only
  the subscribed ones wanted) also asks which are subscribed to, `LIST (SUBSCRIBED)` (RFC 5258) or `LSUB`, and
  takes those hidden for not on the server: their cache goes, and comes back with them. Inbox and the folders with
  a role are always shown, a hidden parent stays as a place, and a server that won't say, or says none of its folders is subscribed to, hides nothing
  more. One hidden and no longer listed is forgotten. The
  window's changes (`SUBSCRIBE`, `UNSUBSCRIBE`) go online only; the account keeps what the server took.
- Then **wait for mail**: `IDLE` on the Inbox (RFC 2177) in half-second slices, so new jobs interrupt
  it at once; re-issued every 10 minutes (servers drop IDLE after 30). Without IDLE, poll every 2
  minutes. A full sync runs every 15 minutes. When the server can say of other folders (NOTIFY),
  it ends the wait and names them; without NOTIFY (Zimbra), each look's time (every 2 minutes) the
  other folders are asked with `STATUS` (MESSAGES UIDNEXT UIDVALIDITY) and those that grew are read
  then, so mail a server's rules file into one of them is not held to the next full sync. A folder
  grew when its `STATUS` differs from what its last sync was told, on whichever connection it ran.
  A look stops when a job comes or after 15 seconds, and the next goes on from there.
- **Failures:** a broken connection is retried with exponential back-off (5 s → 5 min). A refused
  password stops retrying and asks the user (`NeedsPassword`). A refused command is reported and
  the cache is resynced.
- **A connection lost while waiting:** every connection has TCP keepalive (a probe after 60 s of
  silence, then every 15 s, given up after 4 unanswered), so a connection a gateway dropped in
  silence is found dead within two minutes rather than when IDLE ends (eleven minutes with the
  wait for `DONE`'s answer); the probes also keep it in a NAT's memory. A wait for mail that
  loses its connection after a minute or more connects again at once without an error status
  (`failed_waiting`); one lost sooner, or a new connection that fails, is an error as above.
- **A panic in an account's work** ends neither its thread nor the account: each turn of the
  loop, and each job of the second connection, runs behind `catch_unwind` (`worker/connect.rs`,
  `fenced`). The work in hand is given up, the connection dropped, the account's status says an
  internal error stopped it, and it connects again after a wait that grows from 30 s to 15 min
  while panics keep coming.

### Reading folders on connections of their own

A full sync reads folders on up to `SyncOptions::parallel` connections of their own (the app asks
for 2, so three with the main one), each taking folders from a shared list. The main connection
stays free, so an opened message, a send or an automatic-reply change is answered while folders are
still being read; it also takes a folder of its own when only one is left.

- **Numbers (JMAP, Graph, EWS):** each reader gets `State::reserve` — its own copy, taking its
  numbers from the account's one counter — and `State::absorb` takes back what it numbered once
  it's done, so two connections never number two messages the same. Stored keys (folder states)
  stay valid.
- **Each folder is read with its own options** (`Worker::options_for`): one asked to keep more
  (Show more) keeps them on a reader too, rather than being cut back to the account's window.
- **A server that takes one connection** (or says it's busy): the reader that can't connect says so
  (`SyncDone::Refused`), the account finishes the round on its main connection, and `parallel` is
  turned off for that account until it's started again.
- **POP** reads its Inbox on one connection and never starts a reader.

## Offline changes (RFC 4549 "pending actions")

Flag changes, moves and deletes are applied to the cache immediately (the UI updates before the
server answers) and appended to `<account>/ops.json` by the pool on the UI side, not by the account
thread, which may be busy for minutes; a store-wide mutex guards the file's read-modify-write.
The pool writes them on a thread of its own (`edit_writer` in `worker.rs`), in order. An account
removed meanwhile (its files go at once, on the UI's thread) has its queued changes dropped, not
written back (`Store::while_kept`).
When connected, the worker replays them oldest first, deleting each entry once the server accepts
or rejects it, also between folders of a full sync. An entry that can't be read (damaged) is never
passed over: it and every change made after it are moved as they are into `<account>/ops-aside/`
(a folder of its own each further time, nothing there removed), never read as changes again, and
the user is told how many (`Event::OpsSetAside`); the changes before it go as ever, and until the
worker reaches it the other readers of the queue take it as one that can't be read. Taking the
change before it out of the queue (accepted or refused) leaves it as it is, never stopping there:
it can't hold the queue back. After a
folder is re-read from the server, queued ops that touch it are applied to the new cache again:

- flags: `UID STORE <set> +FLAGS.SILENT (…)` / `-FLAGS.SILENT`; a reply to all is `\Answered`
  with the keyword `$RepliedAll` in one command, sent again with `\Answered` alone, without an
  error, when the server refuses it (`NO` or `BAD`: a server that takes no new keywords);
- move: `UID MOVE` (RFC 6851), else `UID COPY` + `\Deleted` + `UID EXPUNGE` (RFC 4315; plain
  `EXPUNGE` only as a last resort);
- delete permanently: `\Deleted` + `UID EXPUNGE`.

Keys whose UIDVALIDITY no longer matches are skipped rather than applied to whatever now has that
UID. If the server refuses a change, it is dropped, the folder's sync state is reset (forcing a full
flag comparison) and the user is told; not when it's Quatrelle's own tidying (a draft's copies done with,
`Op::is_tidying`), which goes to the log alone and isn't asked for again while Quatrelle runs. A refusal that is passing (response codes `UNAVAILABLE`,
`SERVERBUG`, `INUSE`, `LIMIT` of RFC 5530, or Gmail's `System Error`) isn't final: the change stays
in the journal and is tried again 30 s later, at the next full sync at the latest, three tries in
all (counted in memory, afresh after a restart); the third refusal drops it as above. A
connection lost as a change is sent never drops it, as in Outlook: the change stays first in the
journal and goes once the account connects again (after the wait that grows with each failure,
at once on Send/Receive). Only a subject change that loses the connection three times in a row
(its copy's source breaking the server) is given up and said, so the changes after it go. A
sign-in refused as a change is sent (the password changed meanwhile, a proxy splitting the
sign-in) leaves it waiting too, the account asking for the password.

On JMAP, Exchange and Microsoft 365, a change the server gives no clear answer about (an HTTP 500 on one
damaged message each time) waits, with every change made after it. Once the server has answered everything
else for a day, it's dropped as refused, and
those after it go (`worker/changes/replaying/held.rs`). The day is what it waited while Quatrelle was open and
the server answered, added up over several starts (`held-change.json`): not the time Quatrelle was closed, the
computer asleep or the connection lost, and the clock put forward counts for nothing.

Folder changes (create, rename, move, delete) are pending actions too: `CREATE` + `SUBSCRIBE`,
`RENAME` (subfolders follow; the cache directories move with them), `DELETE`. Deleting a folder
first moves it into Deleted Items, like mail.

## Mail from one account to another (`crates/net/src/worker/changes/transfer.rs`)

A message moved or copied to another account is read where it is, set aside on this computer,
filed in the target account, checked there, and only then, for a move, deleted where it was. A
rule's and a Quick Step's mail takes the same way as the user's, whatever the two accounts are.
Archiving onto this computer and putting back keep their own path (`changes/archive.rs`).

What was asked is written first, in carnets (`transfers/<lot>.json` of the source account, 500
messages each at most, `crates/store/src/transfers.rs`), and each message's state is written before
what it announces is done:

| State | Meaning | After a stop |
|---|---|---|
| waiting | to be read | read |
| staged | its source is in `transfers/src/`, named by its SHA-256 | filed, without reading it again |
| sending | about to be handed over: the copies the folder had, and its next UID | the folder is looked in first |
| filed | in the target and checked | its original is deleted if it moves |
| kept | it stays, with why | back in the list, and said |

- **What is read** is the message the list showed. On Exchange, Microsoft 365 and JMAP, a source kept
  here under a number from before numbers were given once is checked first: its number with the
  server, and its Message-ID with the list's. Another message's source is dropped and read again; a
  server that gives another message leaves the original alone. A cache made by this version asks the
  server nothing.
- **The check.** The copy is looked for in the target folder: by its Message-ID, or by its size and
  SHA-256 on an IMAP server when it has none. One that was there before isn't ours, whatever id the
  server gives; a lost answer is settled by what the folder gained since. Nothing gained: filed
  again, three times at most. One whose size
  the server says otherwise is read back and compared, line ends aside (some count theirs as bare line
  feeds). Several new ones, or one that isn't this message: the original stays, and the copies are
  left alone. Exchange and Microsoft 365 convert messages, so sizes aren't compared there:
  a message with files has its copy read back, and every file must be in it, as big (a text file's
  line ends aside, a message attached only counted); in Microsoft 365, what is signed or encrypted
  must be as it was to the byte.
- **Into Microsoft 365** (`net/src/exchange/graph/transfer.rs`). Graph makes a draft of a source, so
  the message is made from its fields: Bcc, Reply-To, its marks, its categories by name (its
  keywords that aren't categories stay on the copy in Quatrelle's list) and its
  conversation (`In-Reply-To`, `References`, `Thread-Index`, as the properties Exchange keeps them in;
  a server that refuses them gets the message without). Its other header lines aren't among them,
  which the *Move to folder* window and the drag say before anything goes.
  - One request takes 4 MB. A message that fits is made in its folder at once. A larger one is made in
    Deleted Items with its final marks (`beside.rs`), gets its files one by one, in their order, and is
    then moved to its folder: the folder never has it unfinished. Whatever stops it for good before the
    move deletes it. It carries a hidden property (the SHA-256 of its source and folder) by which each
    try first finds what another left, checked again in the answer, and nothing else is ever taken for
    it. The property is changed to `whole` before the move: a finished copy the user throws away later
    is theirs. When the server won't delete the unfinished one, that is said, and no other is made.
  - A file whose answer was lost, and that isn't seen in the message after a while, is never put in it
    again: it may still come in, and would stand for another one lost. The message is made again. The
    copy is read back with as many files as were sent, each the same bytes.
  - It goes a step at a time: a step ends after 15 s (the range in hand aside), or as the server asks to
    wait, and the account's thread does its other work in between. Microsoft takes 150 MB of changes
    in five minutes from a program in a mailbox: `Retry-After` is kept to, ten minutes at most, and the
    step waits its time without holding the thread or the connection. After 24 such waits with nothing
    taken in between, or four failures of the connection, the message stays and it's said. The message
    begun is known to its worker only: when Quatrelle closes, it's deleted if there is time, else the
    next try finds it by its property and starts again.
  - A file under 3 MB is one request; a larger one an upload session (`uploading.rs`), in ranges of
    3.75 MB. The session's address is its own key: https on Microsoft's mail hosts only, on the
    internet, without the token, no redirect followed, sealed between two ranges, in no log nor error.
    Cut, the upload goes on from the server's `nextExpectedRanges`, five times in a row at most with
    nothing taken in between, then once the account is connected again; when the server doesn't
    say or forgot the session, the files the message has are counted (the last answer may be what was
    lost) and the file starts again in a new session, three at most.
  - S/MIME mail is made as Exchange keeps it ([MS-OXOSMIME], `net/src/exchange/protected.rs`, shared
    with the `.pst` export): `IPM.Note.SMIME.MultipartSigned` or `IPM.Note.SMIME` with its one
    `smime.p7m`. One signed with OpenPGP goes the same way; a PGP block in a text is that text. Each is
    read back before the move, and refused when what was signed or encrypted isn't the same bytes.
    PGP/MIME encryption has no form there and is refused at once, as is what its header says is signed
    or encrypted and isn't read so (another protocol, a part typed otherwise).
  - Refused, and said: files of 3 MB or more in another person's or a shared mailbox (Graph makes no
    upload session there), a text over 4 MB, more than 250 files, a message over the mailbox's own
    limit (35 MB unless its administrator changed it), which only its refusal tells.
- **A copy is one message's.** While a message handed over is unanswered, no other lot files anything
  into its folder, after a restart too (two messages may share a Message-ID, and the other's copy
  would be taken for it). A copy given to a message is never given to another one, and a server that
  keeps one message of each Message-ID leaves the second original where it was.
- **The session drives** (`crates/engine/src/session/mailboxes/archive/transfer.rs`): each lot reads
  two steps ahead at most (20 messages or 16 MB each), each target account files one step at a time,
  and a step that can't be done waits for its account to be online again. Cancel all keeps what isn't
  handed over; a message on its way goes to its end.
- **No answer at all.** A message handed over is looked for five times at most, and for a day at most
  (its account may never be connected again; the day is counted across restarts): its original is
  then back in the list, said to be perhaps in the target too. Cancel all gives it back at once. The app takes the carnets up again when it
  opens; the CLI leaves them to it.
- **Ctrl+Z** (`transfer/undo.rs`). What isn't handed over yet stays; what is there is looked for
  (`Job::Find`: by the id its server gave it when it was filed, never by its Message-ID; its folder is
  read again first, and those its list leaves out are asked for, 500 at most) and, for a move, sent
  back by the same way to the folder it was in; for a copy, put in its account's Deleted Items. A copy
  that was moved, deleted or changed since is left alone, and said. An answer says something of the
  copies it was asked about only: one filed since has an answer of its own. An account on this computer
  without Deleted Items loses the copy for good: only once the server its original is on has said it
  still has it (`Job::Check`, that folder read again); not there, the copy stays, and is said; not
  known, Undo is offered again: at the top once, then, its account being connected, after the changes
  made before it. A folder its server no longer lists has nothing left to take back. Nothing of it is left to undo after a restart.
- **Rules.** A rule's move isn't on Undo and is said only when something stays; a message already on
  its way isn't sent again, nor one a Gmail account without a Trash folder here keeps, when it went
  to that folder before (`transfer/sent.rs`, `sent-on.json`, the last 20,000) and its copy is still
  there: the folder's list is read for those alone, never for new mail. What a move or a copy brings
  into another account's Inbox isn't new mail there (`transfer/brought.rs`, `brought.json`, 60 days):
  no rule takes it and it isn't announced, so two rules can't pass a message round, a restart or not.
  Once filed, the copy is expected by its number (a web API's id is given its number as it is filed,
  before any list has it): another message of the same Message-ID (the same mail written to both
  addresses) is new mail. One that comes in once a copy was handed over and before its answer may be
  that copy: it waits for the answer, a few seconds, then is announced and given to the rules, or left
  alone. A web API's copy is waited for until its number is seen in the folder: were it listed under
  another id, what waits is announced after ten minutes and no rule takes it, so none is passed round.
  Only a stop between a web API's answer and its being noted leaves a copy without its number: the one
  message waiting is then taken for it. Of several, or when the copy may not be there, all are announced
  and no rule takes any.
- **Follow-ups** (`transfer/followed.rs`). A flag's days, title and reminder go along in the carnet.
  Exchange is given them all (in another person's mailbox, never the reminder: it would ring for
  them). Microsoft 365 is given the days; the title and the reminder are then kept on this computer,
  under the Message-ID, and that is said. The other servers have no place for any: all of it is kept
  here. Without a Message-ID, what the server has no place for is lost, and that is said. A reminder
  dismissed in one account doesn't ring again in the other.
- **The largest message** (`transfer/limits.rs`, `limits.json` of the account). An IMAP server says it
  with `APPENDLIMIT` (RFC 7889): for all its folders at the connection, or folder by folder, asked
  with `STATUS` at the full sync (200 at a time) and again before mail is filed in one; a JMAP server
  with `maxSizeUpload`; Exchange and Microsoft 365 say theirs only by refusing. Mail over
  it is refused at the gesture, with the size allowed, and read from nowhere; when the list doesn't
  say a message's size, once it is read, before it is set aside. What another server said (the
  account's settings changed) counts for nothing.
- **Limits.** 50,000 messages at once, 64 MB each. Nothing is filed once the target account's server
  is another than the one asked for, and nothing is read nor deleted once the source's is (the carnet
  has both): the originals stay, those already filed too. A full mailbox stops everything going to that account, once.
- **What it doesn't keep.** The server's own id, Focused or Other, the retention tag; towards
  Microsoft 365, the message is made again from its fields, without its other header lines.
- **A Gmail source** without its Trash folder keeps the originals: an expunge there would only take
  a label off.

## Sending

Messages are built with `mail-builder` (Bcc never written into the message), submitted over SMTP
(implicit TLS on 465 preferred per RFC 8314, or STARTTLS on 587), then filed in Sent Items with
`APPEND (\Seen)` — except on Gmail, which files sent mail itself. Replies set `In-Reply-To` and
`References` (trimmed per RFC 5322 §3.6.4) and the original gets `\Answered` (or `$Forwarded`).

**Outbox.** A message that can't go out now (no network, refused connection, TLS failure, a
timeout, or an SMTP 4xx "try later") is written to `<account>/outbox/<id>.eml` with its envelope in
`<id>.json`, and the compose window closes as if sent. The worker tries again after connecting,
after every full sync and on *Send now*, oldest first, stopping at the first failure that may
clear up. A permanent refusal (5xx) keeps the message in the Outbox with the error until the user
edits or deletes it.

**Delay Delivery.** A message given a time (Options › Delay Delivery) is written to the Outbox
with it (`not_before`) and waits there, re-dated when it goes; Quatrelle has to be running then.
Microsoft 365 (Graph) keeps it on the server instead, as Outlook leaves it to Exchange
(`net/src/exchange/delayed.rs`, `net/src/worker/send/delayed.rs`): Send asks the worker to go
through the Outbox at once (`Job::FlushOutbox`), and a message whose time is ahead goes to the
server dated then, carrying `PidTagDeferredSendTime` (`0x3FEF`). A draft is made from the source
(`POST /me/messages`), given that time (`PATCH`), read back (the very time kept, still a draft),
and only then sent (`/send`), once; the draft is taken out on any failure before, and when the
server answers busy (HTTP 429, 503). A server that doesn't keep the time leaves the message to
wait for it in Quatrelle's Outbox (`kept here:`), as on any other account. The server keeps it in
the account's Outbox (listed with `FolderRole::Outbox`, own mailbox only) until then; deleting it
there cancels it (on Exchange it's called off first, below). Taken, it leaves Quatrelle's Outbox (`Event::ServerHolds`: the original's
Replied mark set, the server's Outbox read). Offline or busy it stays in Quatrelle's Outbox; at
the next connection it's handed over, or sent then if its time has passed. Refused, it's marked
`refused:` and never goes by itself. Before each hand-over, before one whose time passed is sent
from here, and after an answer lost or unreadable (`unconfirmed:`, never handed again), the
message is looked for by its Message-ID in the server's Outbox and Sent Items, and taken out of
Quatrelle's only when found there.

*The user's last word wins* (`net/src/worker/send/held.rs`, `store/src/bodies/handing.rs`). A
message may be deleted, opened to be changed, or sent now while it's being handed over. The window
and the worker look at it and write it one at a time (a lock on the account's Outbox). The worker
reads it again before the message is made on the server and just before it's submitted: another
word since, nothing is. Just after, it reads it once more as it takes it out: deleted or taken
back, it's taken back from the server; asked for now, it's taken back from there, then sent from
here, once. A word said after that, before the window knows the server has it, is heard too: the
message's files stay (`.handed`) until it does, and a deletion leaves a mark (`.recall`) the worker
goes by. What the server was given is written down before the submission (`held-there.json`: the
number, the Message-ID, the time), so a stop at any moment forgets neither. The server not
answering, it's asked again every minute and at the next connection. What it won't give back, or
sent already, is said; a message it may still have is never sent from here.

*Not sent at its time.* A message of `held-there.json` is looked for in the server's Outbox 90
seconds after its time, or at the next start when Quatrelle was closed then: still there, the
user is told, once.

**Delay Delivery on Exchange (EWS)** goes the same way, but EWS alone isn't enough: a server may
keep the time it's given and still send the message at once when EWS asks (`SendItem`), waiting
only for a MAPI submission, which is how Outlook does it. So EWS makes the message and MAPI over
HTTP submits it (`net/src/exchange/mapi/submit.rs`, the same for every server, never told by its
name):
1. Autodiscover, asked with `X-MapiHttpCapability: 1`, names the `mapiHttp` address. Only its
   `MailboxId` is kept: the requests, which carry the account's sign-in, go to `/mapi/emsmdb/` on
   the very host EWS is on, and a redirection isn't followed.
2. `Connect` as the user's X.500 name, then `RopLogon`, on a connection of its own.
3. EWS makes the message in the server's Outbox, unsent (`CreateItem`, `SaveOnly`), with its time
   (`PidTagDeferredSendTime`, and `PidTagDeferredDeliveryTime`, which a server may go by instead);
   it's read back (the very time, still a draft) with its EntryID.
4. `RopIdFromLongTermId`, `RopOpenMessage`; the message must be of that mailbox, in its Outbox.
5. In one request: `PidTagSentMailSvrEID` (its copy goes to Sent Items), saved,
   `RopSubmitMessage`. The server then keeps it until its time. `Disconnect`.

*Refused at any step before the submission* (no MAPI over HTTP, a sign-in it doesn't take, an
error, an answer that can't be read), the message made there is deleted and the message waits for
its time in Quatrelle's Outbox (`kept here:`), as before; Quatrelle has to be running then. The
refusal is remembered while the account runs with the same settings: the next message waits here at
once, nothing made on the server. A server busy or cut off (HTTP 503, the network) is tried again
at the next rounds, three times in all.

*After the submission went out whole*, only what `RopSubmitMessage` returned says it was taken or
refused. Anything else (no answer, one that can't be read) is settled on the server: a message in
its Outbox counts as held only when it's marked submitted (`PidTagMessageFlags`, `mfSubmitted`),
since it's there before that already. One that isn't was never submitted (Quatrelle stopped in
between): it's deleted there, and goes from here. The same is looked at before any message whose
time passed is sent from here. A server that hides the mark loses only the copy it holds, which
then goes from here: one goes either way.

*Cancelling* (`net/src/exchange/mapi/abort.rs`). Nothing says what Exchange does of a message
submitted then only deleted: it may send it. So whatever takes one out of the server's Outbox (a
message taken back, sent now; one deleted, moved, or the folder emptied from Quatrelle's copy of
it, `worker/changes/calling_off.rs`) first asks the server not to send it, `RopAbortSubmit`, then
deletes it by EWS, then looks for it there again. Refused or not asked (`ecNotInQueue` aside: it
wasn't waiting), it's taken out all the same, and the user is told it may still be sent; asked for
now, it isn't sent from here, or it would go twice.

MAPI not answering for now (the network, HTTP 502 to 504, a session the server let go of) while EWS
does isn't a refusal: the message stays in the server's Outbox, and the server is asked again a
minute later, or at the next connection. A message taken back, or that a change takes out of there,
is said not to be back yet, then to be once it is; the changes after that one wait with it, and a
message asked for now waits in Quatrelle's Outbox. At the third failure in a row, whichever message
it was for, or when the message goes in less than five minutes or at a time nothing tells, it's done
as when refused: left there, it would go for certain. A copy that was never submitted, which nothing
sends by itself, waits whatever its time.

What the server answers is hostile: 256 KB at most, 600 `PENDING` lines, 16 cookies in 8 KB, one
uncompressed block, every length checked; the whole is behind `catch_unwind`, a connection lasts
two minutes at most, and the log says the host, the step and numbers only (no X.500 name,
`MailboxId`, cookie nor token). Fuzzed by `mapi_http`; the fake is
`net/src/fakes/fake_ews/route/mapi.rs`. IMAP, JMAP and POP accounts are unchanged.

**Following up mail sent.** A message flagged while it's written (Message › Tags › Follow up) goes
with nothing of it in its source. Its Message-ID is kept in `reply-watches.json` (at most 1000,
read as hostile, 0600). Its copy is found among what a sync brings into the account's own Sent
folder (`FolderSynced`'s upserts; a Sent folder read anew is looked through only while a copy is
awaited), filed by Quatrelle or by the server, and flagged as it was written: on Exchange the
flag, its day and its reminder go on the sent item (`SetFlag`, `SetFollowUp`), elsewhere the
days are kept here. A reply is looked for only among what a sync brings into the other folders
(never Drafts, Junk Email or Deleted Items, never a reading of the folders through): by its
`In-Reply-To` and its last 100 `References`, from someone else, not automatic (RFC 3834
`Auto-Submitted`, `Precedence: bulk|junk|list`). It marks the copy complete, off Undo. What's never
answered is let go 60 days after it went or was due. EWS gives a message's `In-Reply-To` and
`References` from its MAPI properties (`PidTagInReplyToId`, `PidTagInternetReferences`).

## JMAP accounts (`crates/jmap`)

An account with a JMAP session address (`AccountConfig::jmap`, RFC 8620/8621) syncs over HTTPS
instead of IMAP and SMTP, behind the same jobs and events. Each request is one POST of a batch of
method calls, signed in with Basic authentication or an OAuth bearer token.

- **Keys.** JMAP message ids are strings that stay the same across mailboxes. The worker numbers
  them as it first sees them (`<account>/jmap.json`, numbers never reused) and uses the number as
  the UID, with a constant UIDVALIDITY of 1, so the cache, the engine and offline changes are the
  same as for IMAP. Numbers no cached message or pending change uses are pruned after a full sync.
- **A number is given once, even past a power cut** (`crates/jmap/src/state/counter.rs`). A
  folder's list is written as soon as it's read, the numbering (tens of megabytes on a big
  mailbox) later, and Quatrelle closing gives its accounts' threads two seconds for it once its window is
  gone (`pool::Ending`): cut in between, the lists had numbers the numbering didn't know, and gave again
  to other messages. A change made offline to a message whose number was lost is made on the one with its
  Message-ID in that folder, when that one also came at the same time and has the same size, or the same
  subject where the server's size can change or isn't said (`jmap/src/filing/found.rs`): a mailing list sends a
  message back under its Message-ID, and the message itself may have left the folder. Not found, or two that
  nothing tells apart, it isn't made for that message, which is said, and
  the folder is read again (`worker/changes/replaying/lost.rs`). Numbers are set aside 10,000 at a time in `<account>/numbers.json` (some 30
  bytes), written before the first of them is given, and a start goes on past the last block. A
  list with a number the numbering doesn't know (`State::lost_any`) is listed whole, not by its
  changes. The numbers from before that file (`before` in it) may stand for another message: what
  each was listed as is noted once in `numbers-old.bin`, and the server is asked what a message is
  before the first change to it, or download of it (`Worker::check_old_numbers`); another one is
  never touched, the change is refused, the messages with the nearest numbers are checked too, and
  the folder is listed again. A server that doesn't say (busy, an error of its own, an answer that
  leaves the message out) has nothing done: the change waits and is tried again. Only its clear
  word that the message no longer exists lets a change to it through.
- **A number confirmed is confirmed for good** (`state/right.rs`): a bit each in
  `numbers-right/<page>.bin`, a kilobyte for 8,192 numbers, so a confirmation costs one small write
  whatever the mailbox's size.
- **An earlier version run again** keeps no `counted` in `jmap.json`, or left lists with numbers
  past those set aside: every number up to then is from before again, and nothing confirmed stands.
- **Sources kept under old numbers** (`worker/sync/numbers.rs`). A folder isn't downloaded ahead
  before its old numbers are confirmed. The sources already here are read once in the background,
  50 ms at a time: one whose Message-ID isn't the listed message's is removed, and comes again. How
  far that got is in the folder's `sources-looked-at.json`.
- **The cost**, for 550,000 messages in 110 folders (`engine/src/bench/numbers.rs`, a busy machine):
  the first start takes 6 s on the account's thread (9 to 12 s from a cold disk) and writes 5.7 MB;
  the next ones 1.7 to 2.6 s, 0.3 to 0.5 s of it to look for lists past the numbers set aside. The
  window is held by none of it.
- **A numbering unread.** One that can't be read (the disk failing) or is damaged is never taken for
  an empty one, which would number every message again and download the account again: the file
  stays where it is, as it is, and the account is set aside for its mail (its cache shows, nothing
  is listed, read or written, its changes waiting are kept, and the account says why) until it can
  be read at a connection; a damaged one is cured by removing the account and adding it again.
  Sending by the second connection (EWS, SMTP), which has no numbering, goes on; a JMAP message
  waits in the Outbox. In the browser such an account isn't started.
- **Folders** are named by their path of mailbox names joined by `/` (the Inbox is `INBOX`); the
  mailbox id behind each path is kept with the numbers. Roles come from the mailbox `role`.
- **A folder sync** is two requests: `Email/query` (newest first, up to the window) with an
  `Email/get` of the keywords by back-reference and the mailbox's counts, then the `headers` of
  the messages not cached yet. Mail that leaves the window leaves the cache. The newest sources
  are downloaded as blobs.
- **Changes** are `Email/set` patches (`keywords/$seen`, `mailboxIds/<id>`; a reply to all sets
  `keywords/$answered` and `keywords/$repliedall` in the one patch), destroys for permanent
  deletion, and `Mailbox/set` for folders.
- **Sending** uploads the message, imports it into Sent (`$seen`) and submits it with
  `EmailSubmission/set` from the identity for the sender; a refused submission removes the copy.
  Offline sends use the same Outbox. Drafts are imported with `$draft`.
- **Push.** Between jobs the worker holds the session's event stream open (RFC 8620 §7.3,
  `text/event-stream`), reading it in half-second slices so jobs never wait, the way IMAP holds
  IDLE; a `state` event syncs the Inbox. Servers without an event stream are polled every two
  minutes.

The transport is written once (`quatrelle-jmap`, async over an `Http` trait) and shared: the
desktop worker runs it over its own HTTP client, the browser app over `fetch`.

**Trusted sites.** The session is the server's to describe, so its URLs don't get the credentials
on its word: `Client::connect` takes the account's trust (`Trust::of(&acc, &[])`, plus the
session address's server). The session GET follows redirects, with the credentials only to a host
of the account's own (`Trust::own_hosts`, "The account's own hosts" below), and where it ended
must be one: on another site that is `Untrusted { site }`, on a neighbour of its server `Refused`,
not a refused password. Its relative URLs resolve against that final URL. Each of `apiUrl`,
`downloadUrl`, `uploadUrl` and `eventSourceUrl` is judged the same before anything is sent there
(Fastmail's downloads are on `fastmailusercontent.com`, which is asked about). Every later request
carries the same hosts. In the browser, `fetch`
drops `Authorization` at any change of origin whatever the list, so a well-known redirect to the
provider's host fails there naming the site: the user types the provider's session URL instead
(`packaging/web/README.md`).

## Exchange Online through Microsoft Graph (`crates/net/src/exchange/graph.rs`)

An account with a Graph address (`AccountConfig::graph`) syncs with Exchange Online through the
Microsoft Graph REST API, signed in with an OAuth token that asks for Graph's mail permissions
(`Mail.ReadWrite`, `Mail.Send`, `MailboxSettings.ReadWrite`). It works where an organisation has
switched IMAP off.

- **Ids** are asked for in their immutable form (`Prefer: IdType="ImmutableId"`), so a message
  keeps its id when it moves; they are numbered like JMAP's, with the same folder paths.
- **Folders** come from `/me/mailFolders` and each one's `childFolders`, following
  `@odata.nextLink` pages on the same server only. The well-known folders (`inbox`, `sentitems`,
  `deleteditems`…) are looked up in one JSON batch for their roles; the Outbox and Exchange's own
  bookkeeping folders are left out. Another mailbox opened in the account that won't open is
  kept as it was, as on EWS (a zone that doesn't list).
- **Delta queries** (`graph/sync/delta.rs`, issue #460): each folder's first sync lists its newest
  window through a `/messages/delta` round as well, and the link that ends it — kept in
  `jmap.json` — says what changed since at the next sync, where every sync listed the whole window
  again. A link Graph no longer knows (410, or another 40X with a lost sync state) lists the
  folder again; a server that refuses delta queries has its folders listed whole, and so does a
  window past 5,000, what a delta query filtered by date says at most. **Every message kept** (the
  app's own setting, with or without a time to keep: `graph/sync/whole.rs`): when the time kept
  holds 5,000 messages at most, they're asked by date in the same way; otherwise the first round is
  the whole folder, unfiltered. Its newest 1,000 are listed first, its pages go into the list as
  they come (each part shown), mail older than the time kept is left out, and a round that stops on
  the way goes on from there at the next sync of the same run (its place is in memory only:
  `State::rounds`). A list brought in by part has no window (0), so no link is asked of it; what
  each link covers is kept beside it (`delta_of`), and one is never asked for another window. The
  Inbox is looked at between the folders of a full sync that takes long, as an Exchange account's.
- **A folder sync** pages through `/mailFolders/{id}/messages` with the summary fields
  (`LIST_FIELDS`; `internetMessageHeaders` excluded because it slows listings to the point of
  gateway timeouts). If at most 20 messages are new, each is then fetched with its internet
  headers via `$batch`, four entries per batch to stay within Exchange Online's per-mailbox
  concurrency, every entry carrying its own `Prefer: IdType="ImmutableId"` (a batch's outer
  headers don't apply to its entries). With more new messages the listing's fields are used as
  they are, and the References/List-Id headers are filled in when the source is downloaded.
  HTTP 429 answers, top-level or per entry, are retried after `Retry-After` (at most 4 attempts,
  20 s per wait). Sources come from `/messages/{id}/$value`; mail with attachments downloads when
  opened.
- **Changes** are `PATCH`es (`isRead`, `flag`), `move`, `DELETE` and folder calls, batched. A
  follow-up's day goes as its date at midnight UTC, the date Microsoft To Do and Outlook show. A
  `PATCH` answered 412 (the message is being changed there too) is sent again, three times at most.
- **Categories** (`graph/sorting.rs`; [message](https://learn.microsoft.com/graph/api/resources/message),
  [update](https://learn.microsoft.com/graph/api/message-update)) are the mailbox's, by name, as on
  EWS. Every request for a message's marks asks for `categories` too, the delta round included. What
  a delta link says is fixed when it is made, so a folder whose link is older than that is listed once
  more, without its sources (`State::delta_sorts`). A name is read as its keyword; one longer than 255
  characters, or with control or text-direction characters, is left out, and 50 are taken from a
  message at most. A change reads the message's list and writes it back with the name in or out, so
  what another device put on stays; answered 412, it reads it again (three times at most). An answer
  that doesn't say the categories writes nothing: the list written would take the others off.
- **Categories put on here before they were read** are neither lost nor sent by themselves.
  `Flags::server_categories` keeps what the mailbox last said of each message: one it said and no
  longer says goes; one it never said stays, and goes to the mailbox when the user next changes that
  message's categories, or moves it (`session/organize/microsoft365.rs`). One the mailbox refused
  (`OpFailed`) becomes again one it never said, so the next reading leaves it on
  (`Flags::category_refused`). Going back to a version before 1.15 and then here again, what the
  mailbox said is forgotten: a category taken off in Outlook meanwhile stays on the message here as
  one never said, and goes back to the mailbox with the next change of that message's categories.
- **The category list** ([`masterCategories`](https://learn.microsoft.com/graph/api/outlookuser-list-mastercategories))
  gives each category its colour (`preset0` to `preset24`) and adds those not made here (500 in all;
  one deleted here isn't brought back until it's made again), after each PIM pass;
  `MailboxSettings.ReadWrite`, asked for already, covers it. Where it is refused, the names on the
  Inbox's newest 200 messages are taken, with colours from here.
- **Focused and Other** ([Focused Inbox](https://learn.microsoft.com/graph/api/resources/manage-focused-inbox))
  come from `inferenceClassification`, kept as the keyword `$Other`, for the account's own Inbox. Graph
  doesn't say whether a mailbox has Focused Inbox turned off, so its word is taken once it has put any
  message in Other (`Prefs::server_sorted`); until then they are worked out here. *Move to Other*
  writes the message's class; *Always move to Other* (`mail.alwaysOther`, which asks when an agent runs
  it) writes the sender's
  [override](https://learn.microsoft.com/graph/api/inferenceclassification-post-overrides) too, which
  is for mail to come. In the journal both are a `SetKeyword` of `$Other`, the sender in `name`: a new
  kind of change would have an older version set the journal aside.
- **Sending** posts the MIME source to `sendMail`, which files the copy in Sent Items; recipients
  only on the envelope go in a `Bcc:` header, which Exchange strips. Drafts are made from MIME and
  moved where they belong.
- **Automatic replies** are the mailbox settings' `automaticRepliesSetting` (scheduled when the
  dates are set). Graph doesn't tell a mailbox's size to its owner, so there is no quota.
- **Rooms and free/busy** (`graph_pim/scheduling.rs`): the room lists and their rooms from the
  Places API (`/places/microsoft.graph.roomList`, then each list's `/rooms`), or, where the
  sign-in hasn't `Place.Read.All`, from `/me/findRoomLists` and `/me/findRooms(RoomList=…)` (and
  `/me/findRooms` alone when there are no lists); when people and rooms are busy from
  `POST /me/calendar/getSchedule`, twenty schedules a call, each one's items or its refusal. A
  room booked goes as an attendee of `type: resource`.

## On-premises Exchange through EWS (`crates/net/src/exchange/ews.rs`)

An account with an EWS address (`AccountConfig::ews`, `https://<server>/EWS/Exchange.asmx`) syncs
with an organisation's own Exchange server (2010 SP2 and later) through Exchange Web Services, for
servers that don't offer IMAP. Every call is SOAP over HTTPS.

- **Signing in** follows what the server's first `401` offers: NTLMv2 (`crates/net/src/exchange/ntlm.rs`,
  as `NTLM` or `Negotiate`) on a connection kept open, since NTLM signs in the connection rather
  than each request; or Basic. The user name is `DOMAIN\user` or an address; the password stays
  in the keychain. Plain `http://` is refused except for local test servers.
- **Folders** come from one deep `FindFolder` under the message folder root, in pages; the
  distinguished folders (`inbox`, `sentitems`, `deleteditems`…) are looked up in one `GetFolder`
  for their roles, and the Outbox, Exchange's bookkeeping folders and calendar, contact and task
  folders are left out.
- **A folder sync** first asks the folder's counts and when anything in it last changed
  (`PR_LOCAL_COMMIT_TIME_MAX`) in one `GetFolder`. Found as it was when last read (same stamp,
  counts, window and download-ahead, within six hours), the folder is left alone. Read before,
  only its changes since are asked (`SyncFolderItems` from the state kept in the numbering's
  `marks`, 512 a page): new items (their details then with `GetItem`, fifty at a time), read and
  flag marks, deletions. Otherwise — the first read, a state refused, a server without stamps —
  the folder's state is taken, then its newest items are listed with their read, flag
  (`PidTagFlagStatus`) and draft (`PidTagMessageFlags`) state and those not cached yet get their
  details. The first lines (`item:Preview`) come with those details from a server that says it's Exchange
  2013 or later, under that version's schema; one that refuses them is asked again without, once a
  session (`ews/sync/previews.rs`). Sources downloaded ahead go ten (8 MB) to a `GetItem` with the MIME content. Item ids
  are numbered like JMAP's; Exchange gives a moved item a new id, so it shows up as a new message
  in its new folder. The Inbox is looked at every thirty seconds (one `GetFolder` when nothing
  came), counted from its last read whatever is done meanwhile: a look that's due goes ahead of
  the next job; the full sync's read of the Inbox, its first folder, counts as one, and a pass
  that takes longer looks at it between its folders (on one connection or while readers take
  them), so new mail doesn't wait for the pass's end and then the calendars'. The numbering is
  written only when it changed.
  A folder too big for its state to be taken (more than 200 pages of changes) is listed without
  one, and the mark says so (`too_big`): it isn't asked again for a week (asked at every pass,
  two public folders of 100,000 reports each took a quarter of an hour).
  What a message is (a meeting message, a report, an automatic reply, a recall, S/MIME) comes
  with its details: its class (`item:ItemClass`) and icon (`PidTagIconIndex`), read by
  `MessageKind::from_exchange` and `Smime::from_class`. Marks and kinds of mail kept before this
  version read them are asked for once per folder, beside the folder's read (`ews/sync/catch_up.rs`;
  the numbering's `ticks`, `replies` and `kinds`): the follow-ups marked complete, the messages
  replied to or forwarded, and, third, those whose class starts `IPM.Schedule.Meeting`,
  `REPORT.`, `IPM.Note.SMIME`, `IPM.Note.Rules.OofTemplate`, `IPM.Outlook.Recall` or
  `IPM.Recall.Report`, or replied to all (`PidTagLastVerbExecuted` 103): an `IdOnly` `FindItem`
  of their ids, marks, class and icon, a thousand a page within the window and time kept,
  nothing downloaded; ordinary mail is left to its source. The first two come before the
  folder's read, the third after it, so its new mail never waits on that search. A kind the
  server calls ordinary never replaces one kept. A server that refuses that search has the pass
  noted done; one that fails it (a timeout, a connection cut) has the folder read all the same
  and is asked again only when Quatrelle next starts, once a folder a run; failed at three
  starts (counted in `kinds`), it's given up there, that folder's mail kept before left to its
  source.
- **Mail kept, as Outlook's Cached Exchange Mode** (the owner's rule): what came in the time
  chosen in Options (`Prefs::keep_days`, two years unless chosen; `SyncOptions::since_days`).
  The listing asks only for mail received since then (`FindItem` restricted on
  `item:DateTimeReceived`), and a folder followed by its changes lets go of what has grown
  older, with its source (`Summary::received_at`, the server's time, not the message's own
  date). A search of the server's finds stay while they're there. Every message kept is
  downloaded whole in the end (`SyncOptions::full`, no size limit): the newest few come with
  the folder's list, the rest twenty at a time while nothing else is asked (`ahead_step`,
  every kind of account), the Inbox looked at every half minute meanwhile (IDLE and push wait
  until it's done), only their sources written by Exchange (what of a folder is missing is
  worked out once, `ews::AheadTodo`, and trusted while `Store::folder_version` says its list
  is the same). Downloading ahead pauses while the disk the mail is kept on has less than the
  larger of 5 GB and a fiftieth of it free (`worker/ahead.rs`, told once, looked at again every
  ten minutes): two years of a support team's shared mailbox was 37 GB. What's older
  than the time kept is read on the server when asked for (Show more: `Job::Older`, a hundred
  at a time, `FindItem` restricted to before then), held in memory by the session
  (`Session::older`) and shown after the folder's own list; one opened is read for showing
  (`Job::ReadOnline`), not kept nor indexed.
- **Public folders and shared mailboxes** (`Worker::read_online`): a shared mailbox is kept as
  the account's own mail unless the account doesn't keep them (`AccountConfig::shared_online`,
  Outlook's "Download shared folders" off); a public folder (under `Public Folders`,
  `quatrelle_model::is_public_folder`) is kept only when it's a Favorite and the account keeps
  public Favorites (`AccountConfig::public_favorites_kept`, Outlook's "Download Public Folder
  Favorites", off unless chosen). The session writes the public folders followed, per account,
  as `public-followed.json` (only once Favorites were set, unless public Favorites aren't kept:
  then none); the worker reads it at each full pass and walks them last, after the mailbox's
  own folders and its shared mailboxes. A folder read online isn't walked: opening it asks for
  it (`Job::SyncFolder`), and it's listed only (`SyncOptions::list_only`: its newest 500, Show
  more for more, nothing downloaded ahead, no state asked for). What an earlier pass kept of
  one beyond that is let go at the next full pass, and its numbers with it.
- **Mail moved between mailboxes** (EWS, `exchange/ews/changes/between.rs`): the server's own
  move is tried first. One that refuses it (`ErrorCrossMailboxMoveCopy`) gets a checked copy: the
  message read whole, filed in the other mailbox's folder with its read state and date of arrival
  (never as a draft), its categories, its follow-up flag (its dates and title, never its reminder,
  which would ring for the other mailbox's owner) and its mark as replied to or forwarded, each
  only as Exchange writes it, found there again and checked, and only then the original put in its own
  mailbox's Deleted Items. A copy that fails or can't be checked is taken back and the original
  stays; an original that can't be removed leaves both, and that is said; a filing whose answer
  was lost is never sent again, while the connection lost or the sign-in refused before anything
  was filed leaves the move waiting, as any change. The copy, under its Message-ID, isn't announced as new mail where
  it arrives (`Session::moved_across`). **Microsoft 365 (Graph) refuses it** (`exchange/graph/between.rs`,
  `GRAPH_MOVE_BETWEEN_REFUSED`): Graph moves within one mailbox only, and no copy it files in
  another is the message (made from its MIME source it's a draft received when it's made; made
  from its fields it loses its other headers, parts and date of arrival), so the original is
  never removed on one. The engine refuses the move before anything changes (a command fails
  with the reason; a rule, the blocked senders or a snooze leave out what would cross and say it
  once), and the worker refuses a move queued before, nothing asked of the server (gap 24).
- **The online archive** (`Folder::archive`; Exchange's archive mailbox, Outlook's "Online
  Archive"): read on the server, never synced, nothing of it kept, as Outlook's Cached Exchange
  Mode never caches it. Autodiscover names it (`AlternativeMailbox` of type `Archive`,
  `autodiscover::archive_mailbox`); its mail folders are listed with the account's, after its
  shared mailboxes (`Client::archive_folders`: the tree under `archivemsgfolderroot`, with the
  calls a shared mailbox's tree is listed with, routed by `X-AnchorMailbox` to the archive's
  address when it has one), under a top folder named as the server names it ("Online Archive"
  when it gives no name; the address in brackets when a folder or a shared mailbox has the
  name). Each folder carries `archive`, `mailbox` (the archive's address, or `archive`) and no
  role in the account, so its Inbox or Sent Items are never the account's: no new-mail notice,
  no rule, nothing sent from it, a reply's copy in the account's own Sent Items
  (`Folder::shared_mailbox` is what tells a shared mailbox from it). An archive that refuses, or
  whose server is down, is logged, and its folders stay as they were till a listing lists it
  (a zone that doesn't list, below).
  `Worker::read_online` and `Session::read_on_server` are true for it, whatever the settings:
  the full pass never walks it (`sync_order` leaves it out whoever asks), nothing of it is
  downloaded ahead, it isn't subscribed to (`shared_to_listen`), and a search of the whole
  account doesn't ask about it. Opened (`Job::SyncFolder`), a folder lists its newest 500
  (`SyncOptions::list_only`), never more whatever it was asked to keep; what's older comes a
  hundred at a time (`Job::Older`, without a date: the folder's list from where the last page
  ended), held by the session. A search with one of its folders on view asks the server about
  that folder (`Job::Search` with the folder, whatever the scope but "all mailboxes").
  **Nothing on this computer:** the store holds an archive folder's directory in memory
  (`Store::hold_folders`, set from the folder list each time it is saved or loaded, as
  `Store::set_online_only` holds a whole account): its list, the sources of messages opened, its
  search index and documents are there while Quatrelle runs and never reach the data file,
  whatever path asked for them to be kept. The folder list itself (names and counts) and the
  numbering of the items seen (opaque ids) are kept with the account's.
- **A zone that doesn't list** (`worker/sync/zones.rs`; EWS and Graph): each shared mailbox, the
  public folders (or a branch of them) and the online archive are zones. A listing that can't
  list one says so beside the folders it lists (`exchange::missed::Missed`: its list refused or
  answered with no folder, Autodiscover or the directory not answering, a branch not read
  whole), and the folders the listing before had there are kept as they were
  (`zones::keep_missed`): in the folder pane and in `folders.json`, with their cache, their
  sources and their ids in the numbering, so that their messages keep their numbers; an archive
  folder's list stays held in memory. Nothing of them is read, written nor let go of meanwhile
  (`Worker::kept_unlisted`: the full pass, the readers of their own, downloading ahead,
  listening and `let_go_of_online` pass them over), and a folder of such a zone the listing
  before took for gone is looked at again once its zone lists. This lasts, with no limit, till
  a listing lists the zone: only a listing that succeeds and no longer names a folder
  (Autodiscover answering without the mailbox, a mailbox taken out of the settings, a parent
  read whole without it) lets it go with its cache. The log says how many folders were kept and
  how many zones didn't list, never which. While the folder list before couldn't be read or was
  damaged (`Worker::folders_unread`; a damaged one is left where it is), what such a zone had here
  isn't known: the ids the numbering had of folders that may be in a zone missed are kept, no
  message number is pruned, and the worker's list is told for the folder pane but not written
  over the one on disk, till a listing misses
  no zone with something here (one with nothing here, such as the public folders of a server
  that has none, doesn't hold it back). That listing's save replaces a damaged list after a copy
  of it is written whole beside it (`folders.json.bad`, then `.bad.2`…, the oldest going past
  nine). An account with no server (POP, on this computer) has nothing to make its damaged list
  again: it's said as Quatrelle opens, and nothing is written over it.
- **Told of changes as they happen** (`worker/listening.rs`, `ews/listening.rs`), as Outlook's
  Cached Exchange Mode is: the account's main connection subscribes to every folder of its
  mailbox (`Subscribe`, `SubscribeToAllFolders`) and to the folders of each shared mailbox kept
  here (by id, anchored to that mailbox), then holds `GetStreamingEvents` open on a connection of
  its own (signed in for it; ten minutes an answer, asked again when the server ends it or after
  eleven silent minutes, of the server the subscription lives on: `X-BackEndOverrideCookie`).
  The answer is SOAP envelopes one after the other, read a slice at a time
  (`http::BodyStream`) between jobs, between two downloads ahead and between two folders of the
  full sync (seconds over a hundred folders). What came with a notification is taken with it,
  without waiting for more: what comes while the folders are read is read next. A message's
  event syncs its folder and the one it left; a folder's own `ModifiedEvent` syncs it; a folder
  made, deleted or moved where the account has folders relists them first. So new mail, mail a
  server rule filed elsewhere, a read mark set on the phone and a shared mailbox's mail come at
  once, not at the next full sync. The list is told of as soon as it's saved
  (`ews::sync_folder_then`), before the newest messages are downloaded whole: new mail shows
  once its header is in, three requests after the notification (`GetFolder`, `SyncFolderItems`,
  `GetItem`), its preview a moment later. The log says how long each read took once told
  (`told of changes in INBOX, read in 412 ms`, its lines to the millisecond). A change in the account's own calendar or contacts (their ids asked once with
  `GetFolder`) runs their sync instead — a meeting accepted on the phone, or one a colleague moved,
  is in the calendar seconds later: two seconds after it's told (accepting a meeting is several
  changes), once a minute at most (the pass reads every calendar ticked again, seconds on a big
  mailbox). On subscribing, the Inboxes are synced once (what came before isn't told).
  While listening, the Inbox is still looked at every five minutes in case the server went
  quiet. A server that refuses `Subscribe` (older than Exchange 2010 SP1) is polled every half
  minute as before; a stream that fails (dropped, a subscription forgotten, ended at once) is
  tried again after 5 s, doubling up to 15 minutes, polled meanwhile.
- **Changes** are `UpdateItem`, `MoveItem`, `DeleteItem` and the folder calls, fifty items a call.
  The original of a reply or forward made here is marked as Outlook marks it, over Graph too
  (`PidTagLastVerbExecuted` 102 to the sender, 103 to all, 104 forwarded, its time, and
  `PidTagIconIndex`); read back, 103 is a reply to all (`\Answered` with `$RepliedAll`), which a
  reply to the sender or a forward made in Outlook afterwards replaces.
- **Categories** are kept by name, as Outlook keeps them: every answer that carries an item's marks
  asks for `item:Categories` too, read as the name's keyword (`keyword_for`; a category of this
  computer, `Work` as `$label2`, is matched by its name as well). The server's list replaces the
  item's categories; Quatrelle's own keywords (`$Pinned`, `$Junk`…) stay. A category put on or
  taken off here reads each item's list and writes it back with the name in or out
  (`SetItemField`, or `DeleteItemField` for none). After each PIM pass, the master category list
  (`GetUserConfiguration` `CategoryList` on the Calendar, MS-OXOCFG) gives each category Outlook's
  colour and adds those not made here. A folder read before categories were (its mark's
  `categories` false) asks once for its categorized messages alone (`Exists item:Categories`)
  rather than being listed again. Microsoft 365's are read and written over Graph (above).
- **Sending** is `CreateItem` with the MIME source and `SendAndSaveCopy` (the copy goes to Sent
  Items); envelope-only recipients go in a `Bcc:` header. Drafts are `CreateItem` with `SaveOnly`,
  marked unsent.
- **Automatic replies** are `Get`/`SetUserOofSettings`.
- **Outlook's copy of the rules:** while Outlook keeps its own copy of the Inbox rules in the
  mailbox, `UpdateInboxRules` answers `ErrorOutlookRuleBlobExists`. The Rules dialog then offers
  to replace it: once the user agrees (Outlook's client-only rules are lost), the account's rules
  go again with `RemoveOutlookRuleBlob`, on that change only.
- **A server rule changed here** is written over the element `GetInboxRules` listed for it, from
  the same list the change starts with (no request more): conditions or actions not changed go
  back as the server wrote them, its exceptions too; the people of `FromAddresses` and
  `SentToAddresses` still named keep their entries (a person inside the organization, named by a
  directory path, is read by their name), a new one goes by address, and a word among them makes
  the test words. The exceptions are read and written the same way. A rule with a part Quatrelle doesn't
  know, or with a person said by neither address nor name, is listed but neither run nor changed here:
  without it, it would file other mail.
- **Rules changed here and the server's answer:** see *Changes of the server's rules* below.
- **A server rule's folder** comes by the id the server knows; the folder list here turns it into
  a path. One the list doesn't have (the account just added, its folders not listed yet, or the
  folder made in another program since) has the folders listed again, then the rules' folders
  named again, without asking for the rules twice; once per folder in the worker's life (at most
  500), so a rule to a folder gone doesn't have the folders listed at each read.
- **Certificates from the address book:** a message to encrypt whose recipient has sent no
  signed mail asks `ResolveNames` (`ReturnFullContactData`, `ContactDataShape="AllProperties"`,
  the directory) once per address, as Outlook finds them in the GAL: `MSExchangeCertificate`
  (Active Directory's `userCertificate`, X.509) and `UserSMIMECertificate` (a PKCS #7 bundle).
  The one made out to that address, valid today and the last to run out, is kept like one from
  signed mail; the message is sent again once it's there.
- **Folder Size and the quota:** one `FindFolder` (deep, from `msgfolderroot`) asks each folder's
  `PidTagMessageSizeExtended` (0x0E08, its own items' bytes) with the hidden mark, so Exchange's
  own folders stay out as Outlook leaves them out; a `GetFolder` of `root` and `msgfolderroot`
  asks the mailbox's limits (`PidTagStorageQuotaLimit` 0x3FF5, `PidTagProhibitSendQuota` 0x666E,
  `PidTagProhibitReceiveQuota` 0x666A, in KB), which a server may keep on the mailbox alone. The
  sizes added up are the space used on File › Info, measured against the receiving limit (else
  sending's, else the warning). Exchange spells tags its own way (`0xe08`): they're compared as
  numbers.
- **Finding the server:** an account added without one asks Autodiscover (POX, MS-OXDSCLI) at the
  domain's `autodiscover.` host and the domain itself, signed in as the user, following
  redirects to another address (`RedirectAddr`); the EWS address found is kept with the account
  (`ews.json`). Each answer must stay on a site the account trusts (`Trust`): a `RedirectAddr` to
  another domain is not followed and an `EwsUrl` on another site is not used, both
  `NetError::Untrusted { site }`. Such an answer comes from an Exchange and stands, as for
  Outlook: the domain's other address isn't asked (its web server's 401 would read as a wrong
  password). After a redirect, each address asked must itself be on a trusted site. Microsoft
  365's tenant domains (`contoso.onmicrosoft.com`, `contoso.mail.onmicrosoft.com`) are a site
  each, though the Public Suffix List doesn't name them (`trust::site`). At
  connect the worker then waits for the user (`SyncStatus::NeedsTrust { site }`, no back-off, as
  for a password); mail sent meanwhile waits in the Outbox and goes once the account is started
  again with the site allowed. Exchange hybrid asks twice (the cloud's address, then its
  server). The address kept in `ews.json` is in service, so the worker uses it as it is, before
  any Autodiscover (`worker/connect.rs`, `ews_url`): an account found before never asks. The
  exceptions are a site the user removed (see below), and a neighbour of the account's servers
  ("The account's own hosts"), unless it is on the site of the address's domain and the mailbox's
  folders have been read there.
- **An Autodiscover address that never answers** is left after 5 seconds without a first word (the
  connection made, or the answer begun) when another address can still be asked; once it has
  begun to answer it has the usual delays, and so has the last address. The time of each try is
  in the log, by its rank and its outcome, with no host nor account.
- **Calendars and contacts** (`crates/net/src/exchange/ews_pim.rs`) are the mailbox's Calendar and
  Contacts folders, synced like CalDAV / CardDAV: changes here first (appointments updated field
  by field, contacts made again, never any meeting mail), then both folders read by what changed
  in them, as Cached Exchange Mode reads its folders (`ews_pim/changes.rs`): `SyncFolderItems`
  from the state the last sync ended at, kept as the folder's `ctag` and saved with what it read,
  the items made or changed asked for (a series with its occurrences changed on their own), those
  deleted gone, the rest named unchanged (`DavSync::kept`). Read whole once when no state is kept
  or the server refuses it (the state as of then taken first). A change the server tells of
  (`worker/listening.rs`) runs `sync_changes`: those two folders alone, a few requests on the
  connection new mail comes on, where the whole sync read a real calendar's few hundred appointments again.
  The full sync reads the rest the same way (R22, `ews_pim/changes/others.rs`, `lists.rs`): the
  colleagues' calendars ticked (in their mailbox), the public calendars and address books (routed
  to the public folder mailbox holding them once it's known), the notes and the tasks
  (`Pim::notes_state`, `Pim::tasks_state`); a calendar's unchanged appointments are given whole,
  since they may be set aside. A folder whose state is kept but none of what it stands for is
  here is read whole; one whose changes the server won't give at all (some servers' public
  folders), or too big to follow, is read whole as before and not asked about again that session.
  Recurrences go through Graph's pattern-and-range shape, so one RRULE mapping serves both.
  Away from the calendar, only the account's own calendar is read; other people's appointments
  are set aside five minutes after it's left (at once at the start), as Outlook reads a shared
  calendar from its offline file only to show it (`session/pim/parking.rs`): out of memory and
  of `pim.json`, into `pim-parked.json`, read back when the calendar is shown (a calendar read
  again meanwhile keeps what was read); every one brought back, `pim-parked.json` keeps them until
  `pim.json` is saved with them, and the worker reads both. One changed here and not yet sent stays. On a large
  mailbox, 25,390 of 25,761 appointments: the session holds 49 MB rather than 105 away from
  the calendar, and a save of the calendar and contacts writes 1.6 MB rather than 35.
- **Contact groups** are cards like a contact's (`model/src/vcard/groups.rs`), and what's known of
  their members depends on where they are:
  - *On Exchange* (`ews_pim/contacts/update/group.rs`) a group is a `DistributionList`, and its
    members are the server's (`ExpandDL`). The card holds only what changed here since the server
    last had it (`Pim::card_bases`). The next sync adds those members (`AppendToItemField`) and
    takes the others out one by one (`DeleteItemField`, by the member's key), against the change
    key just read, and reads the group back. `Members` is never written whole: what this client
    can't read (a public folder, a MAPI member) stays. A name or a note changed on both sides
    stays the server's, and it's said; a change the server refuses, or doesn't keep, goes to Sync
    Issues with a copy of the card, and the server's group is shown again. A new group made without
    some of its members keeps them in its card, to be added at the next sync like any other change;
    a server that never says a group's members is taken at its word.
  - *In a CardDAV address book* it's a card with `KIND:group` and a `MEMBER` each (RFC 6350) when
    the book says it takes vCard 4 (`supported-address-data`, RFC 6352 §6.2.2), else the form
    written by vCard 3's clients; both are read. It's written under its etag, as a contact.
  - *On this computer* it's the same card, and that's where a Microsoft 365 account's are
    (`local:groups`): Graph has no contact groups.

  Opened here, a group inside a group is opened once, wherever it stands, and at most 20,000
  members are looked at; names lose control and direction characters, and an address that isn't one
  is no member to write to. A message, a meeting or a forwarded meeting to a group goes to its
  people, put in the field in its place: at once while they are those the group's window, the "+"
  before it or a sending showed last (or fewer), else it stops once and says why, the group never
  shown or who came in it since, named by address. What was shown is kept with the account as
  fingerprints of the addresses (`groups-seen.json`, at most 200 groups and 20,000 people); lost
  or damaged, the people are shown again. A copy or a move to another account is refused when a
  member would be left out.
- **Notes** (`ews_pim/contacts.rs`, `note_of`, `note_xml`) are Outlook's sticky notes
  (`IPM.StickyNote` in the Notes folder), made again at each change as contacts are, from the
  note's `dirty` mark like the rest (no journal). Each goes with its colour and its window's size
  (PSETID_Note's PidLidNoteColor, PidLidNoteWidth and PidLidNoteHeight, ids 35584, 35586 and
  35587, Integer), read with them; a size read is held to 160 by 120 and 4000. A server that
  refuses a note made with its size gets it again without: the note is stored, its size goes back
  to the server's (none, `DavSync::notes_size_refused`) and a notice says so. Microsoft 365
  accounts over Graph don't sync notes: they stay on this computer, size and all.
- **Rooms and free/busy** (`ews_pim/scheduling.rs`), on the account's second connection so a
  long sync never holds them (MailTips too, `ews_pim/mailtips.rs`; a message waiting to go on that
  connection is sent before the questions waiting there): `GetRoomLists`, then `GetRooms` for each list (an empty answer
  where the organisation set no lists up: the engine then offers the rooms the calendar knows);
  `GetUserAvailability` for the organizer, the guests and the rooms over the day shown, with a
  `TimeZone` of no bias (standard and daylight alike) so every time is UTC, the window a day at
  least (Exchange answers for nothing less) and two months at most, a `DetailedMerged` view
  (the events where the person allows it, the merged digits otherwise), each mailbox's refusal
  (`ErrorNoFreeBusyAccess`) read on its own. A room booked goes in `t:Resources`, after the
  guests as the schema orders them, and reads back as a resource attendee; a room taken off a
  meeting is taken off the item (`DeleteItemField calendar:Resources`).

## The organisation's address book (`crates/net/src/exchange/mapi/nspi.rs`, `oab.rs`, `ews/directory/cards.rs`)

On-premises Exchange. The session (`engine/src/session/mailboxes/directory/browsing.rs`) knows what the window
holds and asks for it (`Job::Directory`); each question is one of these, whose answer is an `Event::Directory`:

- **The list** comes from the address book of MAPI over HTTP (NSPI, [MS-OXCMAPIHTTP] and [MS-OXNSPI]): EWS's
  `FindPeople` ["does not allow for browsing of the
  GAL"](https://learn.microsoft.com/en-us/exchange/client-developer/web-service-reference/findpeople-operation).
  Autodiscover says the mailbox's place there; the host is always the one EWS is on. 100 people a page, the page in
  sight only: what was scrolled past isn't asked, and a server that gives fewer is asked for the rest from where it
  stopped. A server without it (or that refuses it) isn't asked again, and the window says to type a name; after an
  answer that can't be read, it is, the next time the window opens or what's looked for changes.
- **A search** is `ResolveNames` over Active Directory with each person's contact in its `Default` shape, 100 at most,
  as Exchange gives them; from two letters (one alone after a moment), one at a time, the last name typed next, and
  behind anything else the account's second connection has to do. Where that finds no one, `FindPeople`, then the names
  beginning so in NSPI.
- **A card** is the same question for one address, with all that's kept of the person (`AllProperties`), asked
  when it's opened and refused for an address that isn't the organisation's (the account's own domain, or one the
  address book named). A server that answers with another address is said to. The manager and reports are names to
  click: nothing follows them by itself.
- **The copy** is Exchange's offline address book ([MS-OXWOAB], [MS-OXOAB] version 4): `oab.xml`, then the full
  details file, unpacked a block at a time (LZX) on a thread of its own and refused whole when a size, a checksum or
  a record is wrong. It's taken only when the person asks (**Keep a copy on this
  computer**), then compared once a day with the server's number while they keep it; it then serves the list and the
  search in the server's place. No differences are read: a new number is a whole file. When the server no longer
  offers one, the window says the copy is old, with its date.
- **Without a copy**, the people the window showed are kept (2,000, with the day, for half a year): shown when the
  server can't answer, and suggested as a name is typed.
- **Agents** are given none of it unasked: `directory.*` and `contacts.directory` ask the user, and what suggests
  people to an agent leaves the copy out.

Both files (`directory.json`, `directory-seen.json`) are in the account's folder, readable by the person only, read
again as a server's answer is, and removed with the account (from its data file too, when that's kept) or by
**Remove the copy**. They're no more encrypted than the mail beside them. At most 500,000 people and 96 MB of text. Microsoft 365's permissions don't cover the
directory: the window says so and nothing is asked. In the browser there's none.

## Calendars and address books (`crates/net/src/protocols/dav.rs`, `dav/`)

Password accounts sync calendars over CalDAV (RFC 4791) and address books over CardDAV
(RFC 6352). The homes are found as RFC 6764 describes: an SRV record, then the `/.well-known/`
addresses on the mail domain, its `caldav.`/`carddav.` hosts and the IMAP host, through the
user's principal; a server with none is asked again a day later. A sync first sends what changed
here (deletions with `If-Match`, edits guarded by the item's etag so a newer copy on the server is
never overwritten, new items with `If-None-Match: *`), then reads each collection whose `getctag`
moved: the etags by `PROPFIND`, and the new or changed items by `calendar-multiget` /
`addressbook-multiget`. The engine merges the result: what changed here meanwhile stays to be sent.
A collection that answers its own listing or reading with an error (gone, broken, no longer the
account's to read) stops no other: what's kept of it stays, the error is said with its name, and
it's asked again at the next sync. A refused sign-in or a network failure still ends the sync.

Every calendar sync (CalDAV, Exchange, Graph) starts from the calendars as the window last saved
them, and the window takes a sync's result in a moment after it's sent: the next sync can start
before. The worker therefore remembers the appointments, contacts, notes and tasks its syncs put
on the server, with their item there (`worker/dav.rs`, `Stored`, kept with the `Sink` every
result leaves by), until what was saved shows them; one still new there, or (Exchange contacts
and notes, made again at each change, and a task deleted in Outlook meanwhile) still on the item
the sync before replaced, is given the item made before anything is sent. Without it, an
appointment made then moved during the first sync was made a second time (02/11: Outlook showed
it on Monday and on Tuesday), and so was a contact, note or task changed during it.

A contact has more to remember (`model/src/pim/books/sent.rs`, `SentCards`): two address books can
each have one of the same uid, and on CardDAV its address is its book's. What it was sent from is
kept beside what it was stored as (`DavSync::cards_from` says it in each answer), so that one moved
isn't moved again by the next sync, one changed is sent under the version stored, and a deletion is
of that version; what a later sync deleted, or no longer finds, is forgotten. Two answers can so say
the same contact stored. The rule the engine keeps after each: an item a contact here has is never
one to delete. `tests/pim/contact_books/same_uid/every_order.rs` walks every order of three gestures
(changed, deleted, moved), two syncs and their answers, over a server kept in the test, CardDAV's
and Exchange's.

On CardDAV, a contact deleted here and changed there since it was read (412) is read again: the same card under
another version is deleted, asked once more; one someone changed stays there, comes back here, and
that is said (`Said::KeptThere`). `Tombstone::card` is what the server had, as a number (`card_print`).

A request goes only to the sites the account trusts (its servers' and address's registrable
domains, the domains the user allowed, and the homes found and saved before, unless the user
removed their site): a request whose address, redirect or href (principal, home, collection,
item) is on any other site is not sent at all, with or without the password, and is
`NetError::Untrusted`. The password is never sent first: a request goes without it, and it
answers a server that asks for it (a 401 offering Basic), which then has it for the rest of the
sync. It answers only on a site of the account's servers, an allowed domain or a saved home
(`Trust::of_servers`): the address's own domain, often a website kept by someone else than the
mail, is asked where the calendars are but is `Untrusted` once it asks for the password, so the
user is asked first. On a trusted site, only the account's own hosts are asked. Discovery skips such a start
when another one finds the home (an address's website commonly redirects everything to a web
host), and asks only when none does. A look for a missing home that ends so doesn't stop the
sync: what has a home syncs, the site comes back in `DavSync::untrusted` to ask about once
(`Event::TrustAsked`), and the look runs again a day later, as after finding nothing, or at once
when the site noted (`Pim::dav_untrusted`) has been allowed. An `Untrusted` anywhere else (an item's
or a collection's address) stops the sync like a refused sign-in (it is never one of the items'
errors), asks once, and the account's calendars and contacts wait for its next start.

**The account's own hosts** (`model/src/addr/trust/own.rs`, GHSA-fqq8). At a shared host anyone may
rent a neighbour of the mail server (`vps123456.hoster.example` beside `ssl0.hoster.example`): the
same site isn't reason enough to follow a server's word there. An address a server or the DNS
gives, in an answer or in a redirect (`.well-known`, DAV, JMAP, any request with a credential:
`net/src/http/redirect.rs`), gets the password or the token only on a host of the account's own:
under the address's domain, one of its servers, on the domain its server is under or the one above
the address's (`corp.example` for `ana@eu.corp.example`) under a name of the service looked for
(`Service`: `caldav.`, `exchange.`, `jmap.`…, and `mail.`, `imap.`, `smtp.` for all), or on a site
the user allowed. Any other is refused, nothing sent, saying which site to allow if it is the
provider's. A home an earlier version found on such a neighbour and has read since is refused too,
until one of the account's servers (not the website of the address's domain, nor its DNS) redirects
there or names it again.

**Removing a site** (`account.distrustDomain`, Server settings' Remove) forgets what was found
there, so nothing is sent there again and the question comes back: `ews.json` if it is on that
site (and only then: an on-premises Exchange's address is never touched otherwise), the homes on
it, and `Pim::dav_checked`, so the next sync looks again. The window can't reach what is already on
its way: a sync can still answer with a home there, and a connection save an address there, after
the removal. So the site also goes in `AccountConfig::withdrawn_domains`, saved first and kept
until it is allowed again, and `trust::withdrawn` makes any saved URL on it count for nothing,
whenever it was saved: `Trust::of` skips it, `ews_url` doesn't use it, `apply_dav` doesn't keep it.
A request already sent can't be taken back, and a worker told to stop finishes the DAV sync it is
in, under the trust it started with, but begins no other (`pim_pass`).

**Invitations** travel by mail (iTIP over iMIP, RFC 5546/6047): a `text/calendar` part with
`METHOD:REQUEST` shows as an invitation card (Accept, Tentative, Decline), which updates the
calendar and mails a `REPLY` to the organizer; replies and `CANCEL`s update the event; events with
guests send them requests when saved and cancellations when deleted.

They go into the calendar as they arrive (`engine/src/session/invite/arrival.rs`) once the message's
source is here. The sync reads new mail's headers first, and a header settles only a part of it
(`mime`'s `kind::from_header`): words alone are ordinary mail and don't wait; a calendar alone
(`Content-Type: text/calendar; method=REQUEST` or `CANCEL`) is a meeting's message, whose source is
asked for at once; one with parts stays `Unknown` and waits, in a bounded queue in memory, for the
source the sync downloads ahead or the user's opening it.

**Whose calendar.** A meeting in the user's calendar is also in its guests', and any of those may be
open here. A calendar is the user's own by one rule for the engine, the sync and the interface
(`CalendarInfo::is_own`, `Pim::owns`): kept with the account's own by its id, and not marked
`not_own`, as Microsoft 365 lists a colleague's shared one among the account's under an ordinary
id. Elsewhere, even where the user may write, a meeting awaits no answer of theirs and none is
given in the colleague's place; and a meeting they organize is a guest's copy
(`Session::guests_copy`): changed or deleted, it's that copy alone, no guest told, no new version
of the meeting, its guests not to change there, as Outlook acts on the item clicked. Its window
and its menu offer the user's own copy, where the meeting changes. (Only made here and not sent
yet, a meeting in a colleague's calendar still invites its guests.) What came of an answer settles
on the copy answered, never on a colleague's.

**Taken out without a word.** On a calendar server that schedules (RFC 6638), deleting someone
else's meeting has the server decline it to its organizer. A meeting called off that is removed, one
deleted without telling anyone, and any copy deleted from a colleague's calendar go with
`Schedule-Reply: F` (`Tombstone::quiet`, `HeldDeletion::quiet`); one occurrence taken out so has the
series written again with it, the user's own copy from then on (`Pim::guest_copies`).

**What a sync couldn't store** of an appointment comes back as `DavSync::warnings`: the wording
(`model`'s `pim/notices/warnings.rs`), the title, the guests and the server's words apart, so that
the interface says it in its language. `DavSync::errors` has the same in English, for the logs and
the command line.

## Task lists on a CalDAV server (`crates/net/src/protocols/dav/tasks.rs`, `dav/tasks/`)

- **Which collections:** those whose `supported-calendar-component-set` has `VTODO`. One that doesn't
  say is a task list once it holds a task. A list also holding events is a calendar: it's renamed or
  deleted as one. One the account can't write to (`current-user-privilege-set`) is read alone.
- **Reading** goes by `sync-token`, else by the items' `ETag`s, else whole. Nothing goes from here on an
  answer that isn't whole: a multistatus must be closed and list the collection itself; an item asked
  for and not given, given without its tag or that doesn't read keeps the copy here, and the list is
  read again next time. A list no longer among the server's is asked for by its address before it's
  taken as gone (403, 404 or 410).
- **Writing** reads the item as it is now, changes only the lines of the fields changed here (every
  line Quatrelle doesn't know stays, alarms of other programs too), and puts it back with `If-Match`.
  A field changed on both sides: the server's stays, and what was typed here goes to Sync Issues ›
  Conflicts. A new task is put with `If-None-Match: *`, under a name made from its `UID`: a creation
  whose answer was lost is found, not made twice. A task moved to another list is made there, then
  deleted from the first. A task deleted here and changed there meanwhile stays, and it's said.
- **Tasks made before** (or in an account without such lists) stay on this computer, in a list of their
  own, and go to the server only when they're moved to one of its lists.
- A `VTODO` in a message isn't taken in: only a calendar server's own lists are.

## Tasks that repeat (`crates/model/src/pim/tasks/repeat.rs`)

One task holds the series, on the occurrence to do. Marked complete, it leaves a copy of itself,
completed, and goes on to the next; it ends after so many times or by a date. It counts from the day
it was due, or from the day it was done. The next is the first the rule
gives after this one, even when it's past too, as in Outlook ([MS-OXOTASK] 3.1.4.6). Its reminder
moves along with it.

| Where the tasks are | How the repeat is kept | Who makes the next |
|---|---|---|
| This computer | an `RRULE` (RFC 5545), or every so many days, weeks, months or years after it was done | Quatrelle |
| CalDAV | `RRULE`; `X-QUATRELLE-TASK-REPEAT:AFTER-DONE` beside it when it counts from the day it was done | Quatrelle. The copy's `UID` comes from the series' and the day, so two devices make the same copy; the series is written with `If-Match`, and one gone on already isn't again |
| Exchange, grommunio | `t:Recurrence`, its `…Regeneration` patterns when it counts from the day it was done | The server, as the task's status is set to Completed ([UpdateItem (Task)](https://learn.microsoft.com/en-us/exchange/client-developer/web-service-reference/updateitem-operation-task)). Its answer names the copy done: the series keeps its own item, and both are read again. The task is read before (gone on already: nothing is sent) and after: still complete and repeating on the same day, Quatrelle moves a series without end on, then makes the copy; one with an end may be over, and is left as it is, said |
| Microsoft To Do | `recurrence` ([patternedRecurrence](https://learn.microsoft.com/en-us/graph/api/resources/patternedrecurrence)) | Supposed to be the server (its documentation doesn't say). Read before: gone on already, the status isn't sent |
| Outlook data files | `PidLidTaskRecurrence`, its `SlidingFlag` when it counts from the day it was done | — |

On Exchange a change sends the fields changed here alone, and a day changed on a repeating task makes
a task of its own there: both are read again, none made here. Skipping one time isn't offered there.

A repeat that can't be read is never written over; one a server has no pattern for is refused, never
turned into another.

## Talk conversations (`crates/net/src/protocols/nextcloud/chat/`)

One worker thread for each account signed in to a Nextcloud server whose Talk chats. It keeps a
copy of the rooms and of each room's pages in the shared store (one file for each server and
user), and starts from it: the rooms, and the last page of the ten most recently active, are told
before anything is asked.

- **The list of rooms** is read every 30 seconds for what changed since the last reading, and in
  full every 5 minutes (a room missing from a full list is gone). Between two readings, at most
  four rooms whose activity is past the copy are read for what is new.
- **The open room** is waited on by long polling, the server holding each wait for 30 seconds,
  on a thread of its own so that a job is never heard late: one wait at a time, two in flight at
  most. A room not open is not read in the background beyond the catching up above.
  On a server that says how far everyone has read, the wait names what was last heard of it
  (`lastCommonReadId`) and ends when that changes: the ticks follow without waiting for the list.
- **Threads** (Talk 22 and later): a conversation's are read as it opens, a minute apart at least, and
  when a message says one was started or renamed, every 3 seconds at most; those followed at the start,
  every 5 minutes, when their list is opened and when a thread's level is changed here. A full list of
  50, or one that is empty, takes none of those known away: one that is gone says so as it is opened.
  New replies come with the conversation's messages.
- **Pages** are 100 messages: the newest when a room is opened, the earlier ones when the user
  goes up.
- **Sending** is one message at a time, in order, from records kept on disk before anything goes;
  a send whose answer was lost is looked for by its reference before it is sent again.
- **The read marker** moves only on the engine's job.
- **Scheduled messages** are the server's, never in the copy: a room's list is read when asked for,
  after each change, and 3 minutes after one of them was to go.
- **The rooms' pictures** are kept beside the copy, each under the SHA-256 of its content
  (`avatars/`, `avatars.json`), and asked for only for the rows on screen.
- **Trouble**: a busy server (429, 503), a cut network or a sign-in that is gone doubles the wait
  from 30 to 300 seconds, longer if the server's `Retry-After` is, and nothing is asked before it
  ends. A clock that jumped (the computer slept) lists again at once, and a message is announced
  once whichever way it came. Working offline asks nothing.
- Time is a deadline the loop looks at, never a sleep, so the tests move a clock instead of
  waiting.

## Webex spaces (`crates/net/src/webex/chat/`)

One worker thread, as there is one sign-in, with a copy of the
spaces and of their messages for each person; the rows and the open space's last page are told from it
before anything is asked. Webex pushes nothing to a program without a public address, so all of it is
asked for, within 60 requests in any minute, and 21 of those nobody asked for.

- **The first reading**: whose sign-in it is, the whole list, then the last page and the members of the
  30 most recently active spaces, one request every two seconds: 62 at most, in two minutes. Nothing of
  it is unread, nor announced.
- **The list** (`sync/listing.rs`) is read every 15 seconds, the hundred most recently active, on to
  the next pages while they are newer than what the last reading had; and whole every 10 minutes. It
  says that a space moved, never that something is unread: its messages do.
- **Which space is read next** (`next_to_read` in `sync/catching_up.rs`, alone in trusting
  `lastActivity`): the last that moved. Then, as Webex doesn't say what moves it, one that didn't every
  30 seconds, the one left the longest, those active lately four times as often. A list found behind
  a message it had a minute to follow isn't trusted for a day: one every 5 seconds.
- **Listings behind one another** (`sync/lagging.rs`, `assumed::LAG_MS`, a minute): a space that moved and
  whose last page has nothing so recent isn't taken for read so far. It is read again 10 seconds later, then
  at the end of that minute, and what shows by then is unread and announced; after that, what moved it was no
  message. A space new to the list is read up to a minute before the list was last read, no further: the
  first words of a conversation are never read in silence.
- **The open space** is read every 5 seconds while the window has the focus, and only then.
- **Members** (`sync/members.rs`) are read when a space opens, once an hour at most; before the messages of one
  that moved; when someone writes who isn't one and may have joined since; and for the rows of the list on
  screen (`webex.visible`), once. A reading that fails is made again after 30 seconds, then twice as long each
  time, up to half an hour: it is that space's trouble alone. Until they are read, or when there are more than
  the 500 read, the row says that not everyone was checked (`ChatRow::unchecked`).
- **Pages** are 100 messages, as asked and as kept, 5,000 in all for a space. More than a page since the
  last reading leaves a hole that is known: it is filled, 2 pages at most (5 in the open space), or
  what is before it is let go, as Webex has it still. Nothing on screen skips over messages.
- **What is gone** (`sync/vanished.rs`) is told by an absence, only where it can be nothing else: a
  space, from a whole list read to its end, from two in a row when it came in pages or when half would
  go, and never one made or first heard of within the minute; a message, from between the first and the last
  of a page whose messages came each older than the one before, a minute after it was written. The
  newest one, which no page is on both sides of, is asked for by its id.
- **What can't be read** is its own trouble: a damaged row keeps the title it had, a space Webex
  refuses is tried again the next day, one that fails is left alone from 30 seconds to an hour.
- **Names** are the members' and the directory's, never a message's; an address until they are read.
- **How far it is read**, favourites, levels and mutes are this computer's alone.
- **What a file is called** isn't in its message: it is asked for (`HEAD`) once the message is on screen,
  the newest first, 20 a minute at most and beside the 21 above, as the person is looking at it; 40 wait
  at most. It is kept with the message and never asked for again. One the antivirus is still at is asked
  for three times; one Webex says nothing of, when its space is opened again.
- **A file comes and goes** on a thread of its own, one each way at a time (`files.rs`), so the readings
  above go on. One the antivirus is still at is asked for again as Webex says, for a minute at most; if
  Webex asks to wait meanwhile, it is told at once rather than held until the end.
- **What is written** (`outbox.rs`) is kept in the copy before anything is sent, with whose it is: a record
  of anyone else's, or that no one could have written, is never sent. Each space has its own order; what
  is "Not sent" holds nothing back and goes again only when its writer says so. A post may last a minute in
  all, however steadily it is answered. When the copy can't be opened, what is handed over is told as not
  kept, and each new start tries again.
- **A message is never doubled in silence, nor lost without a word** (`outbox/checking.rs`). Webex has no
  key against doubles, so it is written down as going before it goes. Only a 400, 401, 403, 404, 413, 415 or
  429 says that it wasn't taken. Its answer lost, or any other status, the last two pages of its space are read five seconds later for a message of the user's that wasn't known, made
  since by Webex's clock, with the same words, parent and number of files. Found: it went. Absent from a
  time read whole, and still absent once a listing can't be behind (`assumed::LAG_MS`, a minute): "not
  confirmed", and its writer decides; sent again by them, it is looked for once more first. Once a real
  Webex showed that such an absence proves that it isn't there (`assumed::ABSENCE_IS_PROOF`, `false` until
  then), it is sent again by itself, three times in all, but for a file, or for any doubt (Webex never
  saying its time is one). The same is done of what was going as Quatrelle ended.
- **What is read back waiting** (`outbox.rs`, `read_back`) may be older than what became of it: the copy
  may come from a backup or from another computer. Written a day ago or more, a message, an edit, a
  deletion or a first message is "not sent", with its date, and its writer decides; so is a file, whatever
  its age. A message written since is looked for as above, from when it was written, before it goes: it goes
  once it isn't found, as the copy too says it never went; in doubt, it is "not confirmed". A first message
  isn't sent by itself either; an edit or a deletion is asked for.
- **Edits and deletions** (`outbox/changes.rs`) do no harm twice: they are asked again, three times when
  Webex fails on them; the old words stay until Webex has the new ones.
- **A new conversation** (`outbox/direct.rs`) goes now or the window is told that it didn't. Its answer
  lost, it is looked for among the conversations of two active since, and never sent again unasked. Made, it
  is asked for at once, so that it is listed before its window hears of it.
- **A file** waiting as Quatrelle ended is sent once its writer says so again: a path read back from the
  disk says nothing of who wrote it there.

## Automatic replies on IMAP servers (`crates/net/src/protocols/sieve.rs`)

On IMAP hosts, automatic replies are a Sieve script (RFC 5228) with a `vacation` action
(RFC 5230), limited to dates with `currentdate` (RFC 5260), kept over ManageSieve (RFC 5804). A
script the user already runs stays in charge of their other rules: ours `include`s it (RFC 6609).
One answer of the server is capped as a whole (4 MB, 50,000 words, two minutes), the greeting
read before STARTTLS included.

## Changes of the server's rules (`crates/engine/src/session/organize/rules/unsent.rs`)

The same for Exchange (EWS), Microsoft 365 (Graph) and Sieve:
- **Each change carries a number** (`change` in the rule jobs) and `Event::ServerRules` says which
  one it answers; a listing nobody asked for carries none. An answer is the business of its own
  change alone: with a later one still on its way, its rules are shown at the later one's answer.
- **After a refusal Exchange's list is read again on the server** (`now`), and that is what is
  shown; a Sieve script is taken whole or not at all, so a refused one changes nothing there.
  A rule refused keeps no other from going, so the others are made; the rules as they were
  before the change would be wrong. When the server can't be read either, the rules the refusal
  names come back as they were, alone; the others stay as asked and are sent again.
- **What the work leaves is still to be sent:** the answer's `ids` has one entry per rule written, in
  order, empty for one that waits (its folder isn't on the server). It stays in `rules-unsent.json`,
  and the Rules dialog says so (`Session::rule_waits`). Ids are given by that order, never by name:
  two rules can have the same one.
- **A change that didn't reach the server** (no network, working offline, the worker stopped) is
  kept in the account's `rules-unsent.json` and sent at the next coming online, as Outlook's
  cached mode does: on Exchange the rules it touched alone, each at its place; with Sieve the
  whole script. A refusal by the server is not sent again.
- **A rule changed here and deleted elsewhere** meanwhile is made anew, as it now reads.
- **Nothing is written wider than it reads:** a rule with a test that says nothing, or a part the server
  can't do, is refused by the writers themselves (`exchange/inbox_rules.rs::said_whole`), and so is one
  whose server copy has a part Quatrelle doesn't know. It alone is refused, by its name; the others go.
- **Only what changed goes to Exchange and Graph** (`send_changed_rules`): a rule that is new, changed, or in
  another place among the account's. One only changed keeps the place the server has it at. The job says
  the order of all of the account's own rules (`RuleOrder`), so that a rule new or moved is put after its
  neighbour here, among those made elsewhere too (`exchange/inbox_rules.rs::put_in_place`).
- **An own Sieve script of 1.14 or before is written again** at the read that follows a connection, when it
  runs and is ours, statement for statement (the line that names the rules is compared by the rules it
  names: its fields were in another order then): `addflag` now comes before `fileinto` (RFC 5232 §5). The rule watch reads
  the same rules before and after.

## Outlook data files (`crates/net/src/data_files/pst.rs`)

*Open Outlook data file* creates an account with no server named after the file and reads the
`.pst` (MS-PST, Unicode or ANSI, with Microsoft's reader, from the fixed copy of `outlook-pst-rw` that also writes them) on a thread of its own:
the mail folders under the top of the mailbox become folders, and each mail item is written
again as a standard message from its properties (addresses, dates, text and HTML bodies,
attachments, pictures shown by `cid:`, embedded messages, read and follow-up flags), keeping its
original internet headers when it came in by mail. The file is hostile input: the reader runs
behind `catch_unwind`, unreadable items are skipped and counted, and sizes are capped.

Outlook keeps its data files open, with byte-range locks, while it runs (in the notification area
too): opening one then says so instead of trying the older ANSI format. An `.ost` (client magic
`SO`) is Outlook's offline copy of a server account and is refused with that explanation. The RSS
Feeds folder (`IPF.Note.OutlookHomepage`) isn't mail, and an empty Outbox (the store's 0x35E2) is
skipped.

The walk over the folder tree lives in `pst.rs`; an item is read from its properties in
`pst/item.rs`, through `pst/props.rs`'s `Val` (a closure gives each property's value, so tests can
build items without a file), written out again in `pst/rebuild.rs`, and saved by `pst/out.rs`.

**Followed, stopped, gone on with** (`pst/journal.rs`). Before the first message the
folders' own counts (`PidTagContentCount`) of the mail folders that are imported are added up: the
total `Event::Imported` carries with the folder being read (`None` when a count can't be read; no
item is read to count). `Job::StopImport` sets the account's flag in the pool, asked before each
item: the readers return, and the import ends as a whole one does (`Out::finish`), told `stopped`.

The import keeps a journal, the account document `import.json` (`model::ImportJournal`): the
file's path, size and modification time, the total, whether it finished, and for each folder of
the file already begun (by its node) the folder it became, its next number and the nodes of the
items dealt with, sorted. It is written when the folders are about to be read, after each page of
mail (`PAGE_MESSAGES`), at a folder's end when 512 items or 2 seconds have passed since, and at
the end, always in this order: the mail and the lists of the folders being read (`ListWriter::save`
keeps a list as it stands, part-way), the contacts and calendar, **then the journal**, then the
folder list. So a quit or a crash leaves at most items written but not noted, and never a folder
the journal has that can't be made again. It is hostile input like any cache file: read with caps
(2,000,000 ids, 10,000 folders; past them it is no longer written), a damaged one is set aside
(`import.json.bad`) and the import can then only be started over (`IMPORT_NO_JOURNAL`).

`Job::ResumeImport { account, path, allow_changed }` goes on from the journal, never by itself.
The file must have the journal's size and date, else it ends with `IMPORT_FILE_CHANGED` and
nothing imported, unless `allow_changed` (then what the journal doesn't have comes in). Items in
the journal are skipped without being read. A folder's list is opened again at its first new message
(`Store::list_writer_from`: all of it stays, full pages read but not written again, the marks made
since kept). What it has past the journal's next number was written and not noted, or came there some
other way (a POP account's own mail, downloaded since the import stopped; a message filed by hand):
an item that comes in again and is there already (the same Message-ID, date, size and subject) counts
as that one, and nothing is written over (`pst/out/lists.rs`). The import may go on beside the
account: each list is written at the account's turn (below), from what the disk has then, and the
numbers the import gives are set aside, for nobody else to give (`Store::set_numbers_aside`). Stopped
before the folder was read to its end, the journal keeps the number it had while some of those are still
to be met. The account's folder list is written at its turn too, the import's folders put in the one the
disk has then: the account's own stay, and one renamed or deleted meanwhile stays so.

The contacts, calendar items, notes and tasks never go in the account's own document from here:
`pim.json` is the session's to write, whole, from what it holds in memory, and the account may be in
use. The import keeps them in `import-pim.json`, written before the journal. Once the import ends,
however it does, and as Quatrelle opens after one cut short, the session joins them to the account's
(`Pim::take_in`), saves `pim.json`, then removes the import's document: cut in between, they join
again. What the account has under the same id, in the same calendar, address book or task list, stays
as it is. An account whose own couldn't be read isn't saved over, and its import's document waits;
a damaged one is set aside and said. Going on, an item that comes in again and is there already is
known by its id, which is made of its place in the data file; one an import by 1.14 or before had
written past its journal (in `pim.json`, under a number) by what it holds. A Quatrelle data file
copied into an account goes the same way.

## POP accounts (`crates/net/src/protocols/pop.rs`)

A POP account (RFC 1939; SSL/TLS, `STLS` or none; `USER`/`PASS` or `AUTH XOAUTH2`) has the
folders Outlook gives one, all on this computer: Inbox, Drafts, Sent Items, Deleted Items and
Junk Email. Syncing the Inbox opens a session, lists `UIDL`, downloads (`RETR`) each message
not seen before into the cache, saving the seen ids (`pop-seen.json`) after every message, and
quits; with `popDelete` each one is then marked `DELE`, else a copy stays on the server. Lines
and messages are capped and nothing with CR or LF is ever sent. Every other change (flags,
moves, deletes, drafts, the sent copy) is made in the cache only; the worker carries out moves
itself, since no server copy comes back. What still waits for a worker held by its server as the
account stops, or as Quatrelle closes, is made by the edit writer instead, and so is every change made
while working offline, or while the account's password is awaited (`worker/changes/pop_edits.rs`); a
worker that starts waits for those handed over before it. `quatrelle-cli run` makes them with the same
code (`pop_change_here`), as it ends with nothing left running to make them; one that can't be made is
said, and the message stays where it was.

An account's lists, when its mail is on this computer alone, are changed by one thread at a time, from the
reading of a list to its saving (`quatrelle_store::lists`): the worker filing what it downloads, the edit
writer, a transfer, an import, the window; and so is its folder list (`folders.json`), where each writes what
it knows in the one the disk has. The mark that a message mentions its reader is made at that turn
on the list the disk has (`Store::mark_mentioned`), never by saving the window's copy of it.

`account.add` with `pst` holds the account's first
connection until that data file has come into it (Outlook's "use an existing data file").

## In the browser (`apps/quatrelle-web`)

The web build keeps the cache in memory, mirrored to IndexedDB, and runs each account's jobs in
order over JMAP and `fetch`. New mail comes by push: the session's event stream is read through
`fetch` (an `EventSource` can't send the `Authorization` header), a `state` event syncs the Inbox,
and the Inbox syncs once whenever the stream opens. Without push the Inbox is polled every two
minutes; everything syncs every eight checks either way. Passwords stay in the tab; after a
reload the account asks for its password again.
