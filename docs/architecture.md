# Architecture

```
            ┌──────────────── apps/quatrelle (eframe) ────────────────┐
            │  keychain · file dialogs · system font · clock           │
            │                                                          │
   input ──▶│  ui-egui (L6) ──commands──▶ engine::Session (L4)         │
            │      ▲  reads state              │  queues Jobs           │
            │      └──────────────── Events ◀──┼── net::Pool (L3) ◀── IMAP·SMTP·JMAP·Graph·EWS·DAV
            │                                  ▼        │               │
            │                          store (L1) ◀─────┘ writes cache  │
            └──────────────────────────────────────────────────────────┘

            ┌──────────── apps/quatrelle-web (eframe web runner) ─────────┐
            │  the same ui-egui and engine; store in memory ⇄ IndexedDB    │
            │  WebBackend: jobs run per account ── jmap (L2) over fetch ──▶ JMAP
            └──────────────────────────────────────────────────────────────┘
```

## Layers

| Layer | Crate | Depends on | Notes |
|---|---|---|---|
| L0 | `quatrelle-model` | — | Pure data + algorithms; `Job`/`Event` are defined here so `net` and `engine` agree without depending on each other |
| L1 | `quatrelle-mime` | model | `mail-parser`, `mail-builder`, `html2text` (formatted text), `html5ever` (the tokenizer, for table layouts) |
| L1 | `quatrelle-store` | model | Plain files + JSON; atomic writes; no database engine |
| L1 | `quatrelle-print` | — | What prints, laid out as PDF pages with the window's font embedded (`skrifa`, `miniz_oxide`, `unicode-bidi`): messages, lists, the calendar, pictures; and what CUPS' programs say, read |
| L1 | `quatrelle-smime` | — | S/MIME (RFC 8551) on RustCrypto; wasm-safe |
| L1 | `quatrelle-pgp` | — | OpenPGP on rPGP: keys read and checked by their self-signatures, made (v4, Ed25519 and Curve25519, three years), extended and backed up as GnuPG reads them; signing, verifying, encrypting (AES-256, SEIPDv1), decrypting with what it decompresses to bounded; Autocrypt headers; PGP blocks in a text. Never reads the clock (it's given the time); rPGP runs behind a guard that turns a panic into an error; wasm-safe |
| L1 | `quatrelle-shield` | — | Native only, and the one crate allowed `unsafe` (the owner's decision, 2026-12-15): a safe public interface, `// SAFETY:` before every block, its own strict lints, kept so by `cargo xtask unsafe`. `harden()`, called at the start of `main`, closes the process to the other programs of the account (Linux: not dumpable; FreeBSD: tracing disabled; macOS: no core dump, no debugger; Windows: an access list on the process and on each of its threads, which leaves the user seeing, waiting for and stopping it, a sweep that closes the threads born since every 10 s, the old extension points refused), each measure tried, none fatal, and a debug build skips them; `Sealed`, a secret kept encrypted in memory (under Windows by the kernel; elsewhere AES-256-GCM through `aes-gcm` with its `zeroize`, a fresh nonce for each seal, a key of 32 random bytes made at first use, in secret memory under Linux when the kernel offers it, otherwise on the heap) and in clear only while `open` lends it a copy, wiped afterwards; `wipe_keys_at_exit`, the key wiped as `main` ends. Only `net` and the native apps may depend on it |
| L1 | `quatrelle-sound` | — | Native only. Sounds read and written, without any device: a received one told by its first bytes, never by its name, and decoded a fifth of a second at a time within caps (25 MiB, two hours, 8 channels, 8 to 96 kHz; tables of 200,000 entries): WAV read here, MP3 by `nanomp3`, AAC-LC in MP4 (what phones record) by `rusty_aac`, pinned and without its SIMD, behind the `aac` feature (on by default), its container read here; a decoder that panics contained. Voice messages written as WAV, 16 kHz mono; resampling, channels, levels |
| L2 | `quatrelle-jmap` | model, mime, store | The JMAP transport, written once as async code over a two-method `Http` trait: the desktop runs it over `net`'s client (answers are ready at once, so a no-op `block_on` drives it), the browser over `fetch`. Portable, wasm-safe |
| L3 | `quatrelle-net` | model, mime, store, jmap | Native only. IMAP (`imap-proto`), POP3, SMTP (`lettre`), JMAP push, Microsoft Graph, Exchange Web Services with NTLM, CalDAV/CardDAV (`quick-xml`), ManageSieve, a small HTTP/1.1 client, DNS for autoconfiguration, OAuth, the Teams worker (chats through Graph, one thread, `net/src/teams/`), the Nextcloud client (`protocols/nextcloud.rs`; its worker thread, `worker/meetings/nextcloud.rs`, signs in and runs Talk's jobs), Outlook data files (`outlook-pst-rw` to read and write, a fixed copy pinned in `[patch.crates-io]`); TLS through `rustls` |
| L4 | `quatrelle-engine` | model, mime, store | Sans-I/O, wasm-safe |
| L6 | `quatrelle-ui-egui` | engine | egui only; platform services behind traits; interface languages (`i18n/*.tsv`) |

`cargo xtask layers` enforces this, including that `egui` stays in L6 and network crates stay in `net`.
`cargo xtask wasm` checks that every crate but the native-only ones (`net`, `keys`, `shield`, `sound`), and the web app, build for `wasm32`.

Threads stay out of the portable crates. Slow work in the window (decoding a message's pictures,
reading and parsing the open message) goes through `Services::background` to a lane: the desktop app runs one thread per lane
(`apps/quatrelle/src/desktop/lanes.rs`), each piece of work under `catch_unwind`, and gives a
lane caught on cancelled work for 30 seconds a new thread. Where the work is given back (the
browser, the tests) the UI does it a step a frame.

Two lanes: `Lane::Pictures` takes a message's files out of it in one read and decodes its
pictures, PDF pages and video frames (`ui-egui/src/reading/pictures/cache.rs` and its
`work.rs`, `reading/videos.rs`), each handed back as pixels for the window to make textures
of, so many bytes a frame; `Lane::Reading` reads the open message from the cache (or takes it as
it arrived) and parses it (`ui-egui/src/reading/bodies.rs`, through a one-work slot: the latest
only), its source then given to the pictures so they don't read it again. Work
for a message no longer shown is cancelled, and what is kept is bounded (textures, decoded
pictures waiting, files taken out).

The main window's title bar is Quatrelle's top bar when `Services::own_title_bar` says so
(`ui-egui/src/app/chrome/caption.rs`: the window's buttons, its drag and its resize edges): the
desktop app opens the window without the system's on Windows, Linux and the BSDs unless
`prefs.systemTitleBar` in `ui.json` asks for it (`apps/quatrelle/src/desktop/window_frame.rs`);
a Mac and the browser keep the default, no.

## Source layout

Modules use the 2018+ layout (`foo.rs` beside `foo/`, no `mod.rs`), split by topic, with every
file at most 1000 lines and every folder at most 16 Rust files (`cargo xtask sizes`, rules in
`CLAUDE.md` › File size). The big types are one `impl` continued across files:

| Where | What |
|---|---|
| `engine/src/session.rs` + `session/` | `Session`'s state; its `impl` continued per area (`opening`, `changing`, `writing`, `outbox`, `searching`, `accounts`, `events`, `prefs`…; `organize/` for junk, Quick Steps, Search Folders; `mailboxes/` for folder edits, server-side mailbox settings and shared mailboxes; `pim/` for people, notes, tasks and reminders; `writing/` for the message being written) |
| `engine/src/cmd.rs` + `cmd/` | the registry; each area (`home`, `navigation`, `compose`, `view`, `pim`, `accounts`) returns its commands |
| `ui-egui/src/app.rs` + `app/` | `MailApp`, the window: `frame`, `ribbon`, `bars`, `search_box`, `keys`, `actions`, `windows` |
| `ui-egui/src/panes/`, `dialogs/`, `reading/`, `rich_edit/`, `look/` | the panes, the dialogs by group, the reading pane and compose window, the editor, and theme/icons/motion/widgets |
| `net/src/protocols/`, `exchange/`, `data_files/`, `fakes/`, `worker/` | IMAP/SMTP/POP/JMAP/DAV/Sieve; Graph/EWS/NTLM; `.pst`; the in-memory test servers; the worker pool |

## Teams

Conversations reads Teams chats through Microsoft Graph and replies in them. `net/src/teams/`
holds a single worker thread, the only code that talks to Teams: it signs in (the refresh token
only in the keychain), runs the polling cadences under a limiter that backs off on a 429, makes
the first copy and the history, and fetches pictures and presence for what is on screen. Its
results reach the engine as `Event`s, applied a few a frame, and the engine keeps only bounded
windows of the chats (`engine/src/session/pim/teams/`). The copy is its own data file,
`Teams.quatrelle`, written through the same store under a pseudo-account and bound to the identity
it was made for (another identity's file is set aside, unread). Switching Teams off or signing out
stops the worker's requests. The user's side is in `docs/teams.md`.

The search of the copy is the worker's too (`net/src/teams/search.rs`). Each chat's words are kept
with its pages, in tranches of at most 1,000 messages by creation time (`index/<hash>/<n>.json`,
at most 256 KiB once written unless it holds a single message): a write puts in only the tranches
it changes, in the pages' transaction, and removes those it emptied after it. A chat has at most
1,024 tranches and 16 MB, its oldest leaving first; the whole index at most a quarter of the file
(never less than 16 MB, never more than 512 MB) and 256 MB in memory, the oldest tranches of all
chats leaving first, after which a search says it covers recent conversations only. The index is
read back a chat a loop turn, as hostile input: a tranche that can't be the chat's is passed over
and emptied at the chat's next write. The older form, one segment a chat (`index/<hash>.json`), is
read as it is and converted at the chat's first write; that file is then a stub, which an older
build reads as a chat with no words.

The outbox is the worker's (`net/src/teams/outbox.rs`): a message the user sends (`teams.send`)
becomes a record in the copy (`outbox/<n>.json`) before anything goes, so it outlives a
restart. Each chat's records go in order, one request a step under the same limiter
(at most one send a second per chat); an answer lost on the way leaves the record "unknown", and
the chat is read to find the message (a page a step, four at most) before it is posted again
(three posts at most); more pages left, or five reads failing running, and it is never posted
again. A record refused, or never confirmed, stays "not sent" until the user retries or deletes it. The worker
reports each chat's records (`Outbox`) and their count (`Unsent`); the engine shows them in the
chat and keeps what it sent that the worker hasn't answered for yet. Chats are marked read by the
same worker: one mark waits for a chat, however often it's asked meanwhile.

Edits, deletions and reactions (`teams.edit`, `teams.delete`, `teams.react`) are records of the
same outbox (`net/src/teams/outbox/changes.rs`): in their chat's order with the sends, on the same
route, counted in the same caps, what waits of one message merged first (a reaction taken back
cancels the one waiting, a later edit replaces one waiting, a deletion drops both). A change is
the same however often it's made, so it is made again rather than checked: answered 5xx, it goes
again, three times at most. With no answer at all (the network away, the connection cut) it is held
back a while (`outbox/held.rs`: 20 s, doubled at each try, 5 minutes at most) and the worker goes
on with the rest: that is a try only once Graph answered another request since (the network works,
that request alone is cut), else it waits for the network as a send does. Only Graph's 204 is done:
a refusal writes nothing, a deletion's 404 among them (Graph answers so for a chat it no longer
serves the user, while the others still read the message). On Graph's 204 the worker writes the
change into its copy at once (an edit's words, a deletion leaving only the message's id, times and
sender, a reaction's user), and the next read brings Graph's own version. A reaction not made
leaves the outbox and is said once; a message a read shows deleted takes the changes still waiting
for it. The engine shows each at once over its window (`session/pim/teams/changes.rs`), and only
the user's own messages are edited or deleted.

Files and pictures go in the same outbox (`net/src/teams/outbox/parts.rs`; Graph's side in `net/src/teams/graph/files.rs`): the engine
checks the parts a message takes (`teams.send`: at most 10, each path absolute and bounded) and the
worker reads them when the message's turn comes, a changed file isn't sent. A record is made of
parts, each waiting, uploading, shared or done: a picture of 4 MB or less goes inside the message,
a bigger one and every file up to OneDrive in pieces, shared read-only with the
chat's other members before the message is posted, so nothing goes half shared. Two lanes carry
no Graph token: the upload (to the address OneDrive gave, which is its own authorisation) and the
download of a file someone shared (`net/src/teams/files/`; `teams.openFile`, by the file's id through Graph, then the
address Graph gave); both go only to Microsoft's file hosts, on public addresses, on a connection
of their own, with caps on size, time and tries (an upload stopped on its lane is begun again three
times at most; a `Retry-After` of OneDrive's is waited on the lane), and both stop in Work offline.
The engine hands the window a saved file once
(`session/pim/teams/files.rs`), and a name that could run code, or of a type it doesn't know, is
shown in its folder, never opened; one the window finds removed since is downloaded again at the
next Open (`teams.fileGone`). A new conversation (`session/pim/teams/people.rs`) is made from people the directory gave
(`teams.people`, asked of the worker's `net/src/teams/people.rs` and answered as `Event`s, kept bounded), with its first message queued before the
chat is shown; a one-to-one chat already there is opened instead. A call
(`teams.call`) is a page, not a request: the engine builds Teams' call link from the open chat's
members' addresses (`quatrelle_model::ical::teams_call_link`, which refuses an address that could
add a person or an option and more than 20 people) and the window checks it again
(`is_teams_call_link`) before it opens it in the meetings browser's window.

People of other organisations (`model/src/pim/teams/outside.rs`) are known by an id and their organisation's when a
conversation has them, or by a whole address typed; what is supposed of Graph with them, and isn't written by
Microsoft, is in `outside/assumed.rs` alone. The worker says of each row who is in it (`ChatRow::people`, nobody when
Graph's list isn't whole) and whether someone outside began it and isn't accepted (`sync/strangers.rs`): the engine
then lets nothing go to them nor open (`session/pim/chats/teams/outside.rs`), and the worker refuses it too. An address
typed is never looked for among the members, whose addresses are their own word: Graph says whose it is. A creation whose
answer was lost is remembered for the run, so that a group isn't made twice (`people/lost.rs`). A file is shared with
each person outside in a request of their own, once the organisation's people have them all (`outbox/parts/share.rs`). What an AI agent's command would do is said from the same rows
(`session/pim/chats/teams/asked.rs`).

New messages are announced from the worker's word for each (`News`: who sent it as the chat's
members name them, External or App, whether it names the user, the chat's name); the engine
decides what is announced (`session/pim/teams/announce.rs`: the open chat on screen is marked read
instead, the settings and hidden chats, one announcement a chat every 5 s, at most 4 every 5 s
then a summary), and the window shows them as desktop notifications, their text plain (markup
escaped where the desktop reads it).

What each source shows, and Do not disturb, are `prefs.notifying` (`session/prefs/notifying.rs`,
`session/prefs/quiet.rs`), changed by the `notify.…` commands. The engine alone decides, with the
clock it's given (`Session::silence`): the announcements, the reminders and the ring ask it before
they reach the window, which only draws the page and the struck bell under the modules. A
notification about a conversation carries its place (`ChatSpot`: service, conversation, message);
what is done on it comes back through `Services::take_chat_answers`. The app asks the desktop
whether it hides notifications as the page opens, on a thread of its own, for at most two seconds
(`apps/quatrelle/src/desktop/tray/hiding.rs`), reads only, and says nothing when it can't tell.

New mail's notification (`MailNote`) carries which message it is (`Told`: its key, Message-ID and date) and its buttons' words, made by the window
(`ui-egui/src/app/actions/new_mail.rs`); a button pressed comes back with it through
`Services::take_mail_answers` and runs `mail.fromNotification` (`session/opening/told.rs`), which finds the
message in its own folder and looks at nothing the window shows. In the app, `desktop/tray/mail_notes.rs` shows
them on Linux and the BSDs, over one connection of its own with one thread that waits for all the answers,
its tests against a notification server of theirs on a socket pair; `desktop/tray/toasts.rs` on Windows, over
WinRT, kept by a tag each while they're in the notification center; `desktop/tray/locked.rs` says whether the
computer is locked. macOS' and the chats' on Linux are `notified.rs`'s, by notify-rust.

## Talk

Nextcloud Talk's conversations follow Teams' shape. `net/src/protocols/nextcloud/chat/` holds one
worker thread for each signed-in account, the only code that talks to Talk's chat (OCS) and to the
user's files (WebDAV). It starts from its copy on disk, lists the rooms, waits (long polling) on
the open room, sends the outbox in order, moves the read marker only when told, and runs file
transfers on threads of their own. Its results reach the engine as `talk::Event`s (the data types
are in `model/src/pim/talk/`, portable to wasm), applied by `engine/src/session/pim/chats/talk/`;
the engine keeps bounded windows and announces new messages by its own rules. The worker reads the
user's own id on the server (`cloud/user`) and tells it to the engine, which uses it to tell the
user's messages from others'. The cadences and the copy are in `docs/sync.md`; the user's side is in
`docs/talk.md`.

The screen of a conversation is shared with Teams and Webex: `ChatView` (`ui-egui/src/panes/conversations/
view.rs`) is a service's chats as the screen reads them (the rows, the open chat and its window,
what is going out, what the service allows), built by `ChatView::of_teams`,
`ChatView::of_talk` or `ChatView::of_webex`. What is asked alike of each (a conversation's row, the one
open, whether one's own message can be edited or deleted) is asked of the session by `ChatService`
(`engine/src/session/pim/chats/common.rs`);
what a service offers or not is a flag of the view's `Abilities`. Where they differ in words or in rules, a
`match` names them all, so that another doesn't compile until it has its answer; `service == Service::Talk`
is left to what only Talk has (its threads, its polls, its own windows).
What the screen keeps from a frame to the next of the conversation it draws (its scroll, what is being
done with its messages) is a `Reading` (`reading.rs`), whose `place` names every egui id and the draft:
the messages and the box can be drawn twice in a frame, with a `Reading` each.
Talk's own parts, the list with its invitations, the bar of the open room, the window of its people
and that of a poll, are in `ui-egui/src/panes/talk/`, with the column of what was shared (`shared.rs`)
and the windows of the scheduled messages (`later.rs`), the settings (`rules.rs`) and the open
conversations (`entering.rs`).

Each of these has a file of its own in every layer: its types and bounds in the model
(`parcel.rs`, `later.rs`, `shared.rs`, `rules.rs`, `entering.rs`, `avatar.rs`), its calls in the
worker (`chat/files/`, `chat/outbox/later.rs`, `chat/rooms/settings/rules.rs`,
`chat/rooms/making/entering.rs`), its state in the engine. `Place` (`place.rs`) is where and how
anything sent goes: the message it answers, its thread, silent or not. `rules_of` alone says which
settings a conversation has and which can be changed, for the window, the command, the worker and an
agent's question. What was shared and may not have gone is remembered by its content
(`chat/files/tries.rs`), for files and voice messages alike, by the pool: it outlives the worker.

**Threads.** A reply leaves its conversation only for a thread the server has said to be one
(`ChatMessage::in_thread`), and the engine, not the worker, sorts the news. The worker reads the lists
(`chat/requests/threads.rs`, `chat/reading/threads.rs`), keeps what it knows of each thread, with how
far it was seen here (`chat/store/threads.rs`), and renames and sets levels (`chat/outbox/threads.rs`).
A thread's replies come by the conversation's own wait and are kept in its copy; a page read for the
open thread is shown and never kept, which would leave a hole in the copy. The engine holds the open
thread as a second window beside the conversation's (`OpenThread`, in
`engine/src/session/pim/chats/talk/gestures/threads.rs`; what is new and what is announced in
`threads/news.rs`): a message is looked for in both by `TalkChats::held`. A thread that becomes known,
or no longer is, changes what the conversation shows: the engine asks its worker to say the open one
again (`Job::Retell`), and what comes takes the place of its window (`Event::Retold`), so that a message
is always in one of the two.

What a Teams channel will use again is written for both services: `ThreadMark` and `ThreadSummary`
(`model/src/pim/teams/threads.rs`), where a title may be missing and new replies may be counted, and
the screen (`ui-egui/src/panes/conversations/threads/`: the line under a first message, the band, the
list, the open thread), which draws a `ChatView`'s `threads` and `thread` and asks for the service's own
commands (`Service::act`: `openThread`, `closeThread`, `olderInThread`). Talk's alone are the bounds and
sentences (`model/src/pim/talk/threads.rs`), the worker, the engine's state and commands, the title of a
thread being started, and `panes/talk/threads/` (the column, those followed, renaming).

Sound (voice messages) is the window's, not the engine's. The computer's microphone and speakers are
a platform service, `Services::audio()` (`ui-egui/src/services/audio.rs`): the desktop app gives it
(`apps/quatrelle/src/media/sound.rs`, through PulseAudio's protocol on Linux and the BSDs and WASAPI
on Windows; none on macOS nor in the browser), and `quatrelle-sound` reads and writes what goes
through it. The engine only sends a WAV file (`talk.sendVoice`) and fetches a shared sound's bytes
(`talk.listen`), so no command can open the microphone. The window's own recordings go by
`Session::talk_send_recording` alone: a command that names one is refused.

## Telephone

There is no telephone yet, only a check of whether a Cisco CUCM would take one (`docs/phone.md`):
`net/src/protocols/phone/`. `register.rs` is the registration itself, without network or clock (bytes and
time in, bytes and findings out), so that calls can be built on it; `sip.rs` and `digest.rs` are pure too,
`tls.rs` recognises the server and shows our certificate, `check.rs` puts them together and says what it
finds. What is supposed of a real CUCM is in `assumed.rs`, and nowhere else.

## Webex

A third chat, Webex's spaces and one-to-one conversations (`docs/webex.md`, sections 8 to 10). It
follows Talk's shape, with one worker, as there is one sign-in. `webex::WRITTEN` and `webex::ATTACH`
(`model/src/job/webex/chat.rs`) take it, or its files, out of a version in one line; the web app has none
of it.

- **What is supposed of Webex** and that no real account has confirmed is in
  `model/src/job/webex/chat/assumed.rs`, and nowhere else: page sizes, the longest message, the
  permissions, what an answer answers. `quatrelle-cli webex check` (`docs/webex.md`, section 7) says
  most of it.
- **The sign-in is shared** by the meetings and the chat (`net/src/webex/access.rs`). Webex may replace
  the refresh token at each renewal: with a sign-in each, two threads would sign each other out. One
  token serves both, renewed once whichever finds it refused; the lock is held for a renewal and for
  nothing else that waits, and never on the window's thread. The keychain is read again every 30 seconds
  at most while the token is good. Signing in asks for the chat's permissions only while its switch is on, and
  replaces the sign-in there was only once it is done. The chat works for one person: nothing of theirs
  goes with the token of someone who signed in since. Whose sign-in it is is asked at each start, and again
  when the keychain has another than was put there here; the answer counts for the sign-in it was got with
  alone, each having its number. Once Webex refuses it, nothing is asked until the person signs in.
- **The worker** (`net/src/webex/chat/worker.rs`) makes one request at a turn, the most pressing thing
  first, and hears its jobs in between. All go through `Worker::ask`, which counts them (`pace.rs`: 60 in
  any minute, nothing before the end of a `Retry-After`, slower for an hour after) and draws from a
  failure what it says of the connection. The two threads that carry a file share the sign-in and its
  pause.
- **A message's text** (`mime/src/rich/webex.rs`) is read from its HTML, else its Markdown, else its plain
  text, by the reader of Teams' HTML in another dialect: a mention is known by the id of someone the
  message says it mentions, not by its element's name, and no picture is offered. What is typed goes as
  plain text, or as Markdown in which everything is escaped but the looks and the mentions that were picked.
- **The copy** (`store.rs`) is a data file per person, `webex-<hash of their id>`; signing out, or in as
  someone else, deletes theirs. Every event says which start of the worker it is of, and the engine
  (`engine/src/session/pim/chats/webex/`) obeys the last one alone.
- **What is written** (`webex/writing.rs`) is handed to the worker under a local id and shown at once;
  what the worker's outbox lists then takes its place, and what it refuses at its door, or couldn't keep,
  is kept in the engine, to be handed over again. What no row of the list leads to (a first message, whose
  space isn't made; one written in a space that is gone) is `WebexChats::adrift`, drawn over the list. How
  many messages wait is kept in the settings while the chat is stopped, so that signing out can say it. A message takes one file: several make as many messages. A new
  conversation (`starting.rs`) is made online with its first message; one there already is written to. A
  file (`files.rs`) is taken only where it was asked to be saved, and what an agent's command would do is
  said by `asked.rs`, in the terms of Talk's (`AgentTalk`).
- **Reading** (`sync.rs` and its pieces, `read.rs`, `people.rs`) is written: the list, the open space,
  what moved, names, what is gone. `docs/sync.md` says how often and by what rules. What its writer put
  in a mention is dropped as it is read: whom it names is said by the members, wherever it is shown.
- **Files** (`files.rs` and its pieces, `api/contents.rs`) are written. The token goes to the API's
  `contents/<id>` and nowhere else: any other address is never asked, and a redirect that leaves it is
  followed without the token, for good. A file fetched is the copy's message's, 100 MB at most counted as
  it comes, readable by the user alone, under a name made safe; whatever goes wrong leaves nothing. A file
  sent is read as it goes (`http/multipart.rs`), only as it was when it was added: changed since, even on
  its way, its last bytes are held back and Webex has no message of it. An answer lost once all of it went
  is never taken for a refusal.
- **Sending** (`outbox.rs` and its pieces) is written: messages, edits, deletions, new conversations. What
  writes goes through `Worker::tell`, for which an answer lost is that request's trouble and not the
  connection's. `docs/sync.md` says how a message is neither doubled nor lost in silence.

## Transports

An account syncs over one of four transports behind the same `Job`s and `Event`s, chosen by its
configuration: IMAP + SMTP (`imap`, `smtp`), JMAP (`jmap`, a session address), Microsoft Graph
(`graph`, Exchange Online) or Exchange Web Services (`ews`, on-premises Exchange). JMAP, Graph and
EWS number their string message ids the same way
(`jmap::State`), so the engine and cache only ever see IMAP-style keys. Calendars and address
books sync over CalDAV / CardDAV for password accounts, and automatic replies over ManageSieve on
IMAP hosts. An account with none of these (the sample mailbox, an opened Outlook data file) lives
on this computer only: the pool applies its changes to the cache directly. A POP account
(`pop`) is the same after its mail is downloaded: only the Inbox talks to the server.

Each account is one data file, `<address>.quatrelle`, in Documents\Quatrelle Files, as Outlook
keeps an account in `<address> - <name>.pst` in Documents\Outlook Files
(`crates/store/src/packed.rs`): a crash-safe single-file database (redb) holding the account's
cache, keyed by the paths the store always used. The account list and the app's own state stay
in the per-user app folder (`%APPDATA%\Quatrelle`). `.pst` is only read (an Outlook data file
opened gets a `.quatrelle` file of its own; Outlook's file isn't touched) and written (export).
Account folders from before are brought into data files when the store opens, and removed once
read back. The data files' folder can be moved (`crates/store/src/location.rs`): `location.json`
in the app folder points at it, and a move asked for (`move-pending.json`) is carried out at the
next start, before anything opens the files, every file checked before the old ones go. The
sample mailbox and the browser keep plain files and memory.

### TLS

Every connection (IMAP, POP, SMTP, ManageSieve, and HTTPS for EWS, Graph, JMAP and DAV) takes
one rustls provider (`net/src/stream/kx.rs`): *ring*'s cipher suites and signature checks, and
the key exchanges X25519MLKEM768, X25519, P-256 and P-384, in that order. X25519MLKEM768
(draft-ietf-tls-ecdhe-mlkem, TLS 1.3 only) joins ML-KEM-768 (FIPS 203, RustCrypto's `ml-kem`,
pure Rust) to X25519: a connection recorded today can't be read later by a quantum computer, and
is never weaker than X25519 alone. The first ClientHello carries the hybrid's share and X25519's
alone, so a server without the hybrid takes X25519 with no extra round trip; one that takes only
P-256 or P-384 asks for its share (HelloRetryRequest).

The hybrid is offered, never required: many servers don't know it yet, and refusing them would
cut off accounts for a threat that is not here yet. The certificates and their checks
(`stream/trust.rs`) don't change: a server still proves who it is with a classical signature,
which only matters during the connection itself. The log says, once per server, what each
negotiated (`mail.example.com: TLS 1.3, X25519MLKEM768`); SMTP goes through lettre, which takes
the process's default provider, this one, but doesn't say what it negotiated.

A server that refuses the hello outright (a handshake alert, or the connection dropped) may take
only older encryption, which rustls doesn't have. For an account's own server, over SSL/TLS from
the start (IMAP and POP through `stream::tls_account_server`, the account check's SMTP), the
connection then asks it once more (`stream/legacy.rs`): a second connection to the same address
carries a hand-built TLS 1.2 ClientHello that offers the older kinds too, and reads the answer up
to the end of the server's hello, passing certificates over unread, for the version, the cipher
and a DHE key's length; then it closes. Nothing but that hello is ever written to it, no handshake
is completed and no credential goes near it; reading is capped (64 KiB, 8 seconds, on the
connection's own thread) and the reader runs behind `catch_unwind`, with a fuzz target
(`tls_hello`). An answer is remembered for ten minutes, so an account's retries don't ask again.
The error names what the server chose and that Quatrelle doesn't accept it; nothing is made an
exception. HTTPS connections, those after STARTTLS and sending never ask: their refusal keeps its
own words.

## The browser (`apps/quatrelle-web`)

The same `MailApp` runs in eframe's web runner. The store is `Store::memory()`, loaded from
IndexedDB at start; it notes the files that change (`Store::take_changes`) and each frame's
changes are written back, so mail stays between visits (settings stay in local storage; never
passwords). The `WebBackend` runs each account's jobs in order on the browser's event loop with
`quatrelle-jmap` over `fetch`, holds the push stream open (read through `fetch`, parsed by
`quatrelle_jmap::sse`), polls as the fallback, and answers what a browser can't do (IMAP,
OAuth sign-in, data files) with an explanation; OpenPGP work with the account's own keys
(`backend/pgp.rs`, `PgpWork::unavailable`) is answered at once with why (a draft to seal is
saved as it is, said), so nothing waits and nothing to be encrypted goes unencrypted; reading
signed OpenPGP mail and people's keys are the engine's and work there too. `Services` tells the UI files are downloads and
that the file picker answers on a later frame. `Session::jmap_only` keeps the account form to
JMAP.

## The session (`crates/engine`)

`Session` holds the accounts (config, folders, connection status), the view (a folder, or a role
across all accounts such as *All Inboxes*), the filter and search, the message list, selection and
focus, the open message (`Reading`, parsed on demand from the cached source), the message being
written (`Compose`), preferences and status-bar notices.

- How the list looks ([message-list.md](message-list.md)): its columns and sort are `Session::list_look`
  (`session/prefs/columns/look.rs`: every folder's, or the one shown's own), its rules
  `prefs.formatting` (`session/prefs/formatting.rs`). `Session::row_style` tries them on a message; the
  window keeps what it says per row (`ui-egui/src/panes/list/looks.rs`) until `Session::revision`, the rules,
  the categories or the minute change.
- The open message's body can be got ready away from the window's thread
  (`session/opening/prepare.rs`): once the app turns it on (`defer_bodies`, after the start-up
  `--cmd`s, where there is a reading lane), showing a message queues a `BodyWork` (read from the
  cache, or as it arrived, then parsed) that the window runs on the reading lane, latest only,
  and hands back to `finish_body`; a result for a message the pane moved on from, or overtaken
  by a body that arrived meanwhile, is let go. Signed or encrypted mail is still unwrapped on the
  session's thread (it needs its keys), and a message's text ahead of it (Exchange) is shown as
  it comes. `Session::run` finishes the waiting body before any command but those that move about
  the list or only change it or the view, so a command acts on the message as shown; the CLI and
  the tests never defer.

- The list is indexed as it's built (`refresh_list` → `ListNav` in `session/mailboxes/nav.rs`):
  `index_of`, `summary`, `selected_iter` and `first_selected` are lookups, not passes over the
  list, and a message's conversation is worked out with the list. What's drawn each frame uses
  them; `selected()` makes a list of its own and is for commands. The list's rows (headings,
  conversations, pinned mail) are built with it too (`session/mailboxes/rows.rs`), and again by
  `tick()` when the day turns: `rows()` lends them, Up, Down and Shift+click look their row up
  (a step copies one key, a Shift range as many as it selects), and the interface lays the rows
  out again only when `nav_structure()` changes. A flag or category changed on mail in the list
  is taken into the list as it stands (`patch_list` in `session/mailboxes/patch.rs`) rather
  than by building it again, where that gives the same list: a read mark counts its row's
  unread again, mail the filter now leaves out goes, a list arranged by flag is arranged again
  and a pin lays the rows out again; a search, the Outbox, deleted and junk marks, and mail the
  filter lets in are built again. The proptest `patched_list_equals_refresh` holds it to
  `refresh_list`.

- `run(id, params)` dispatches a command from the registry (`cmd.rs`), checking `enabled` first and
  catching panics.
- `take_jobs()` hands queued work to the network layer; `apply(event)` folds results back in.
- Changes are optimistic: `apply_op` updates the in-memory list immediately, then the worker applies
  it to the cache and server and reports `FolderChanged`, which reloads from the cache (the single
  source of truth). A flag or category change's own echo doesn't (`session/mailboxes/echo.rs`): the
  changes sent are counted per folder, and a `FolderChanged` while one waits keeps the folder in
  memory (patching in the change if the folder was read again before it reached the cache); one
  more than were sent, a notice from the account, or a minute's wait reads the folder again. A
  message downloaded comes back as its summary filled from its source (`Event::Filled`, made by
  `quatrelle_jmap::keep_source` for every protocol), which the folder in memory and the list's
  entry take (`patch.rs`), built again only where what changed decides what the list shows.
- OpenPGP sits beside S/MIME (`session/security/pgp.rs` and its `people.rs`, `reading.rs`,
  `writing.rs`; commands in `cmd/pgp.rs` and `cmd/security.rs`; the pool's half in
  `net/src/worker/pgp.rs`). An account's secret keys live only in the system keychain, the
  engine holds their public parts (`pgp.json`) and its correspondents' keys (`pgp-people.json`,
  learnt from the From address's Autocrypt header and attached keys, or imported; at most
  10,000, the least used from mail let go first). A key from mail checks signatures as
  `Seal::Unverified`; `Seal::Trusted` is for the account's own keys and those the user
  imported or confirmed by fingerprint (`pgp.confirmPublic`). Whichever the scheme, a seal is
  for the sender shown: `Session::take_off` shows a sender named inside a signed part only
  when the signature is trusted for that address. **Nothing is active until the account has a
  key** (`Session::pgp_active`): no Autocrypt header, no signing, no encryption, no scheme
  choice. Reading is always on: `Session::unwrap` takes PGP/MIME and PGP blocks apart as it
  takes S/MIME, signatures checked here, decryption asked of the pool and kept in memory only.
  Sending: `protect_job` hands a message to `pgp_protect_job` when `Session::scheme_for` says
  OpenPGP (with a certificate and a key: the one chosen, else Automatic, the scheme of the
  message answered, else the one every recipient can receive); it's encrypted to every
  recipient and to the sender, or refused naming whoever has no key that can be encrypted to
  now (`NO_KEY_TO_ENCRYPT`). `Session::encryption_reach` (`compose.encryption`) says who can't
  receive it encrypted, worked out again only when the recipients, the scheme or the keys
  known change; with File › Options › Safety's option it turns encryption on and off to match.
- Mail moved or copied to another account is a transfer (`session/mailboxes/archive/transfer.rs`,
  `transfer/resume.rs` for what a stop left, `undo.rs` for Ctrl+Z, `brought.rs` against rules that
  go round, `sent.rs` for what a Gmail account keeps, `followed.rs` for follow-ups): the session follows each lot's carnet through
  `Event::Transfer` and queues the next step, a `Job::Transfer`, to the source account or to the
  target's; `net/src/worker/changes/transfer.rs` reads, files and checks (`docs/sync.md`).
  Archiving from an IMAP account and putting back keep the archive's own path.
- Local-only accounts (the sample mailbox) apply changes to the cache directly, including moves
  (new UIDs in the destination) and, for the sample mailbox alone, sending (filed in Sent).
- The sample's Talk, Teams and Webex chats (`engine/src/sample/chats.rs`) stand where their workers do:
  the session hands them the sample account's chat jobs as they are taken, and applies the events they
  answer with. A job for another account goes on to the network layer; nothing of them is saved. Webex's
  sign-in and meetings are answered there too, as they are its messages' sign-in. A real sign-in to Teams
  or Webex found in the settings takes the place of the sample's.
- Mail is sent only from an account that can send it (`session/writing/sending.rs`):
  `Session::send_block` says why not (no account, a data file, a mailbox kept only here, no
  outgoing server), `compose.send` is off with that reason, and `Session::deliver`, which every
  way of sending reaches, refuses it, as Send now in the Outbox and meeting answers do. New
  messages, replies and forwards in a data file are written from the first account that can
  send, and an account added takes the messages being written from one that can't.
- Signatures are one named list for every account (`session/writing/signatures.rs`,
  `mime::rich::signatures`), in `signatures.json` at the top of the data folder: an account's
  settings name the one its new messages get and the one its replies get by their ids, and keep a
  copy of the first where they always had it, so an earlier version still finds it and a damaged
  list is made again from the accounts. As a session opens, an account that names none has its own
  put in the list (`Session::adopt_signatures`). In a message (`signatures/placing.rs`), the one
  there is found by its words, changed by hand or not, among what the person wrote alone
  (`mime::rich::signatures::place`); what stood there is handed to the editor's Undo
  (`SignatureState`).

### Scheduling a meeting (`session/scheduling.rs`, `cmd/scheduling.rs`)

The event form has Outlook's two helpers, adapted. The **Room Finder** (`calendar.rooms`) lists
the rooms to book: an Exchange or Microsoft 365 account asks its server once
(`Job::GetRooms` → `Event::Rooms`: the room lists and their rooms), and the rooms the calendar
already knows come after them — the mailboxes of the calendars Outlook keeps in its Rooms group
("Salles" in a French Outlook, `model::scheduling::is_rooms_group`) and every room booked in a
meeting kept here — so a server with no room lists set up (most on-premises ones) still offers
something; any other account offers the calendar's at once. A room picked is a resource
attendee (`Attendee::cutype` `ROOM`, written as iCalendar's `CUTYPE`, EWS `Resources`, Graph
`type: resource`), which Exchange books itself, and the place follows the rooms until it's typed
by hand. The **Scheduling Assistant** (`calendar.availability`) draws a day's hours, a row each
for the organizer, the guests and the rooms, and their busy time (`model::scheduling::BusySlot`,
by kind: busy, tentative, out of office, working elsewhere, no information) with the meeting
over them; a click or a drag moves the meeting, and the start and end fields follow. Exchange
accounts ask their server once per window (`Job::GetAvailability` → `Event::Availability`, on
the account's second connection, so a long sync never holds it); everyone else is answered from
the calendars kept here (the account's own for its owner, the one opened by their address for a
colleague or a room). What's asked is kept in `Session::rooms` and `Session::free_busy`
(`Fetched`: loading, ready or failed, with why), and the form draws from that frame after
frame, asking only for what it hasn't.

## Languages

Interface text is English in the code and looked up in a catalog per language
(`crates/ui-egui/src/i18n/*.tsv`: context, English, translation) through `tl!` and `tf!`; anything
untranslated shows in English. Commands, the CLI and mail stay English. The language follows the
system unless one is chosen in Settings; Chinese and Japanese load an installed CJK font.
Release builds also compile in fonts from [storytold/craft-fonts](https://github.com/storytold/craft-fonts)
(Arabic, Hebrew, Japanese, Chinese, Korean, Thai and more; in the browser the Japanese and Korean
interface fonts and the small Arabic, Hebrew and Thai ones) as the last fallbacks, with
their licences on the About page. It is an optional build input, never a Cargo dependency:
`CRAFT_FONTS_DIR=<checkout>` makes `crates/ui-egui/build.rs` embed what its manifest lists;
unset, the table is empty and nothing changes.

People's pictures are drawn by `ui-egui/src/look/portraits.rs`, wherever they show: decoded on
`Lane::Pictures`, shrunk by a filter that weighs every pixel to the very pixels they cover on this
screen (`egui-wgpu` keeps no mipmaps, so a texture shrunk by the graphics card shows grain), kept by
content within a budget, their round edge drawn by egui. Every other picture is made by the
same code at about the pixels it covers (`portraits::sized`): an attachment's thumbnail and preview,
a picture in a message (sent with it, on the web, or behind a box), a conversation's; none is
decoded in the window. One more than a window's height from what's in sight keeps its room only
(`portraits::Place`), so a message of 200 pictures holds those around the ones being read.

A contact's own picture and the one the directory keeps for their address are kept apart
(`engine/src/session/pim/people/photos.rs`): the first is read by the contact item's id, again once
the item changed, and the second shows when there is none.

Emoji are pictures, not line drawings: egui draws text from outlines in the text's colour, so
its own emoji fonts give black outlines. `ui-egui/src/look/emoji.rs` reads the system's colour
emoji font once through `Services::emoji_font` (Noto Color Emoji on Linux, found by fontconfig's
`emoji` or its packaged paths; Segoe UI Emoji on Windows; Apple Color Emoji on macOS;
`QUATRELLE_EMOJI_FONT=<file>` to try another; `apps/quatrelle/src/appearance.rs`) and installs
an egui glyph rasterizer asked about every grapheme cluster before any font. It answers only for
clusters with Unicode's emoji presentation (UTS #51: 😀, 🇫🇷, 👨‍👩‍👧, 1️⃣, ☺️ with its selector; not ☺
or ✔, which are text), shapes the cluster with the font (`harfrust`, egui's own shaper: a flag,
a skin tone, a family or a keycap is a ligature in the font's tables) and draws its glyphs from
the font's bitmaps (`CBDT`, `sbix`: PNGs scaled down with a proper filter, premultiplied) or
its layered outlines (`COLR`, with `vello_cpu`, egui's own rasterizer). egui keeps each result
in its glyph atlas, once per emoji and size, so every text egui draws — the message list, the
reading pane, the editor, calendar chips — shows the picture at no cost per frame. A cluster
the font can't draw (an emoji newer than it), an over-long cluster (a run of joiners) or a
cluster past 256 pixels is left to the fonts, as before; so is everything when there's no colour
font (the browser, a bare system).

egui shapes each run of text in its script's direction but lays runs out left to right, with no
bidirectional algorithm. `ui-egui/src/look/bidi.rs` orders right-to-left text itself: each line goes
through the Unicode Bidirectional Algorithm (`unicode-bidi`), is cut where egui will cut it into
runs (the main font's coverage, read with `skrifa`), and runs egui will turn around are handed
over turned around; Arabic that egui won't shape gets its joined forms. Wrapped text (mail bodies,
subjects) is broken into lines by Quatrelle first (`bidi::job`). Translations of Arabic and
Hebrew go through it in `tl!`/`tf!`; text for the system (window titles, notifications) is taken
as written (`i18n::as_written`).

## Search

`model::search` parses the query language into clauses. The session builds an inverted index
(`BTreeMap<word, docs>`, so a word prefix is one range scan) over summaries, cached bodies and
attachment names for the chosen scope; candidates are verified against the full query, so the index
may over-approximate but never misses. Candidates come clause by clause: every word of a clause,
either side of an `OR` or a list (`plan OR budget`, `from:ana,jun budget`), and no narrowing by a
side without words (a flag, a word that must be missing). A word every candidate has is settled by
the index, without the message's body; a side of an `OR` is read in the text, as the index doesn't
say which side it found. The index is rebuilt lazily after changes.

The index is built a slice at a time (`Session::index_step`, `search.run` with an `index` budget):
the window gives a search 6 ms of each frame by its own clock (`Session::set_search_clock`, from
`web-time`: the engine reads none) and draws between slices, so a big mailbox's first search never
freezes it; a message is begun only while one as long as the frame's longest so far still fits.
A message's words come from `mime::index_doc`, a walk over its MIME structure that decodes its
text parts and never its files. A query the summaries answer alone (flags, sizes, categories,
sender, recipients, subject) goes to a second index of the summaries only, which reads no
message. The folders on view are read first. The address book built from the mail (`model::contacts`, for the
recipient boxes' suggestions, Select Names and the Focused Inbox) goes the same way
(`Session::contacts_step`): the window asks for what is known so far (`suggest_contacts_now`,
`address_book_now`) and takes a slice per frame while there's mail left to read; commands and
the CLI, with no frames to draw, read what's left in one go (`suggest_contacts`, `address_book`).
Like Outlook's AutoComplete list the book is kept on disk (`contacts.json`) with how far each
folder was read: a start reads no folder, a folder a sync changed has only its new mail read,
and every folder is read whole once. The people saved in Contacts are a layer over it, laid
again when they change. An address taken out of the suggestions (the × beside one,
`contacts.forget`) stays out until it's written to.

The index only knows what is here, and what is here is bounded (a thousand headers, forty bodies
per folder on some accounts). So the session also asks the server's own index, once per query
(`Job::Search` → `Event::Found`): Exchange's `FindItem` with a `QueryString` made from the query's
clauses (`ews::search`), over every folder the account knows, and the hits — whole summaries, with
the item ids numbered as a sync numbers them, so a message found this way can be read and kept —
are shown after the local ones, once each. What a server wasn't surely asked is checked here
first, in what came with the find (subject, addresses, preview): its dates, and on Exchange, never
asked a list or a group, those too; a find only its body (not here) would answer is left out.
A new search, or the same made again, asks again; an answer to the one before is dropped.

A file's name (`attachment:`) is always checked: Exchange's own `attachment:` looks inside the files
too. The worker asks the server for the names of the finds' files, never the files (EWS's
`item:Attachments`, Graph's `$expand=attachments`; `exchange/file_names.rs`), drops what none
answers (`Query::names_may_hold`), reads the next page of finds while too few stay (five pages, a
thousand messages, eight seconds at most), and tells the names (`Event::FileNames`) before the
finds. A message whose source is here is the index's to find or not. An IMAP or JMAP server has no
word for a name: what it finds for the rest of such a search isn't listed (for `-attachment:` it
is, as mail not downloaded is by the index: its files aren't known).

**What the files attached say** ([search.md](search.md)) is a second index a folder, apart from the
first, whose format an older version still reads. `mime::files_text` gives a message's files' text
(`attachments/inside.rs`; hayro for PDF, behind `mime::pdf`, which counts what a file unpacks to and is
the one door for the thumbnail, the preview and the printing of a PDF attached too), `InsideWork` (`engine/src/session/searching/inside/work.rs`) reads the
messages kept here on a lane of its own while the window is quiet (the Inbox, then the folders with the
newest mail: `work/count.rs`), and the store keeps a text a
message and the folder's words (`store/src/bodies/inside.rs`), written and given to the search as the
folder is read, by shares of it (`work/words.rs`). The same lane counts what there is to read, for the
options and the searches it leaves incomplete (`inside/progress.rs`). A search looks its words up in both:
`Index::candidates_in` takes the second as `Beside`, each folder's words staying as they were kept
with where its messages are in the search's index (`searching/inside.rs`), so nothing is merged and
turning it off drops them. `infile:` (`Field::Files`) is looked for in the second alone. A phrase, a
word left out or a side of an `OR` reads the texts of the candidates, as it does their bodies.

An IMAP server is asked the same way (`sync::search_folders`): the query's clauses become `SEARCH`
keys (`sync::imap_criteria`, RFC 3501 §6.4.4 — `TEXT` for words anywhere, `FROM`/`SUBJECT`/
`BODY`, `OR TO … CC …` for `to:`, `UNSEEN`/`FLAGGED`/`KEYWORD`, `NOT`), a word that isn't plain
ASCII going as a literal under `CHARSET UTF-8`. A string IMAP can't ask for (an attachment, an
importance, a category) stays with the index. Each folder is `EXAMINE`d and searched, the newest
two hundred hits kept; the headers of those this computer doesn't have are fetched into the
folder's cache, so a hit can be read, kept, marked or moved like any other. A search of all
folders asks the biggest first (Gmail's All Mail holds everything) and stops at eighty folders or
five seconds, so the search box answers while the user waits; the folder on view alone costs one
round trip.

A folder keeps a window of its own (`windows.json` with the account) when Show more asked for
more than Options keeps: the worker syncs it that wide from then on, and a wider window takes the
newest of what isn't kept yet rather than only what is older than the oldest kept, since a hit of
the server's search can be older than the messages skipped.

## Threading

`model::thread` implements JWZ threading (as used by IMAP `THREAD=REFERENCES`): containers per
Message-ID, parent links from `References`/`In-Reply-To` without creating loops, empty containers
promoted away, then replies that lost their references grouped by base subject. Every message
appears in exactly one conversation.

**Messages from other folders** (`engine/src/session/mailboxes/nav/elsewhere.rs`, `looking.rs`):
the conversation open also shows its messages in the same mailbox's other folders, from the cache
only, never from Deleted Items or Junk. Each is shown with its folder's name and stays out of the
open folder's list, total and unread. They are found by Message-ID: `Store::thread_ids` keeps, in
memory, each folder's identifiers sorted by hash, page by page, and reads again only the pages
that changed (`Store::list_stamp`). A conversation then costs a lookup per folder and the few
pages holding its messages, both capped. The window does it on its `Finding` lane; without lanes
(the browser) a page is read per frame; the command line doesn't look.

The index is made again at each start, at the first conversation opened, and nothing of it is
kept on the disk: Sent Items is read first and its messages shown before another folder is, then
the rest goes in runs of 16 pages, between which another conversation opened is answered from
what's read already. A message takes 80 bytes at most, whatever it names. Measured on 550,000
messages in 110 folders (`engine/src/bench/conversations.rs`, with the command to run it again):
Sent Items after 0.3 s (0.5 s from a cold disk), every folder after about 4 s, 13.5 MB, the
window's thread never held for more than 0.2 ms.

## HTML mail (`crates/mime`, `ui-egui/src/reading/body.rs`)

There is no browser engine: an HTML body is read into Quatrelle's own model and drawn with
egui. `layout::inline_css` first writes the message's `<style>` rules into each element's
`style` (inline wins, `!important` over both). `layout::html_layout` then reads the HTML with
html5ever's tokenizer and keeps what gives a message its shape as `Block`s: `Table`s of rows of
`Cell`s (tables, and boxes laid out side by side with CSS: flexbox, grids, floats, Word's
`align="left"` signatures), each with its width, colour, background picture, overlays
(`position: absolute`), and since the receipt-and-newsletter round: borders on every edge
(`Edges`: the `border` shorthand, its sides and parts, `border="1"`, in px/pt/cm…, capped at 8
px), `border-radius`, per-cell `padding` (CSS or `cellpadding`), and `VAlign` (`valign` /
`vertical-align`; a table cell's default is the middle, a CSS column's the top). Text inside is
`html_to_rich`'s `RichText` (html2text with the message's CSS for colours and hidden parts);
what html2text doesn't carry — font sizes, typefaces, CSS bold/italic, underline (`<u>`,
`<ins>`, `text-decoration`) — `fonts.rs` marks in the HTML first and resolves into the
`Span`s afterwards. The reader (`Body::blocks` / `row` / `lines` / `span`) draws the blocks:
cells side by side sharing the width (stacked when too narrow; a table without a width that is
one box of text, a button, is as wide as its text and centred when its cell centres), each cell
a frame with its padding, fill, rounded corners and borders (drawn on whole pixels: top and left just outside,
right and bottom just inside, so neighbours' lines overlap as a collapsed table's), and its
content moved down to the row's middle or bottom from the height measured the frame before
(`CellHeights`, by message and cell number: a lookup per cell, no second layout pass). The
editor's pasted signatures read the same spans (`rich::span_style`), so what the reader keeps,
the composer keeps too.

## Testing

- `model`, `mime`, `store`: unit tests, including hostile inputs.
- `net`: a scripted stream for framing edge cases, an in-memory IMAP server (`fake.rs`) for the sync
  algorithm and server-side changes, a local SMTP stub, an end-to-end test of the threaded worker
  pool over real TCP sockets, and in-memory JMAP (`fake_jmap.rs`), Microsoft Graph
  (`fake_graph.rs`), Exchange Web Services with NTLM (`fake_ews.rs`; NTLM also against the
  MS-NLMP test vectors), CalDAV/CardDAV (`fake_dav.rs`) and ManageSieve servers driving accounts
  through the same pool. Outlook data files are exported with `outlook-pst-rw` and read back
  by the importer; contact and appointment mapping and recurrence patterns are tested on their own. HTTP, DNS, autoconfig and OAuth run against local stubs. `serve_for_the_browser` (ignored)
  keeps a JMAP server with CORS running for trying the web app by hand.
- `jmap`: the session, URLs and paths against canned answers.
- `engine`: commands against the sample mailbox and scripted network events; every command with junk params.
- `ui-egui`: headless egui frames in every layout and dialog, shortcuts as input events, and a 2,000-message folder;
  every catalog covers every interface string, and a tour in a pseudo-language finds text that skips the catalogs.
