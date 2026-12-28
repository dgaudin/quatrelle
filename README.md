<h1 align="center">Quatrelle</h1>

<p align="center">
  <b>Local-first email: an open-source, clean-room alternative to Microsoft Outlook, rebuilt in pure Rust.</b>
</p>

<p align="center">
  The mail workflow you already know (folders, a message list grouped by date, a reading pane,
  Reply / Reply all / Forward, flags, Archive, Delete, Send / Receive) over IMAP and SMTP, JMAP, or
  Exchange (your organisation's own server, or Exchange Online), with a calendar, people and tasks
  beside it. Mail is kept on your computer, so it opens instantly, searches fast and stays readable
  offline. Your password stays in the system keychain and only ever goes to your own mail server.<br>
  <i>By Didier Gaudin. Quatrelle started as a fork of <a href="https://github.com/ZIDAN44/mailcraft">ZIDAN44/mailcraft</a>.</i>
</p>

<p align="center">
  <a href="https://dgaudin.github.io/quatrelle/demo/?sample"><b>▶ Try it in your browser</b></a>:
  the sample mailbox, nothing to install, nothing sent anywhere.<br>
  Website: <a href="https://dgaudin.github.io/quatrelle/">dgaudin.github.io/quatrelle</a>
  (<a href="https://dgaudin.github.io/quatrelle/fr/">en français</a>)
</p>

<p align="center">
  <a href="https://github.com/dgaudin/quatrelle/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/dgaudin/quatrelle/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Written in Rust" src="https://img.shields.io/badge/written%20in-Rust-0e7c86?style=flat-square&logo=rust&logoColor=white">
  <img alt="Runs on Windows, Linux and FreeBSD" src="https://img.shields.io/badge/runs%20on-Windows%20%C2%B7%20Linux%20%C2%B7%20FreeBSD-1f9aa6?style=flat-square">
  <img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-0e7c86?style=flat-square">
  <img alt="Agent-drivable: commands and CLI" src="https://img.shields.io/badge/agents-commands%20%C2%B7%20CLI-1f9aa6?style=flat-square">
</p>

<p align="center">
  <img src="docs/images/reading.png" alt="Quatrelle with the sample mailbox: the folder pane on the left with Favorites and the account's folders and unread counts, the ribbon's Home tab with New mail, Delete, Ignore, Clean up, Archive, Move to, Rules, Reply, Meeting, Quick steps, Flag, Categorize, Pin, Snooze and the address book, the Inbox with its All, Unread, Flagged, Mentioned and Has files tabs, grouped by day, and the reading pane showing a flagged message with its follow-up, the Reply, Reply all and Forward buttons beside the sender, and a picture attachment" width="100%">
</p>

<table>
<tr>
<td width="50%"><img src="docs/images/search-dark.png" alt="Dark mode with a search for storyboard across all folders, both messages of the conversation found and the reply open" width="100%"><p align="center"><sub><b>Search</b> across every folder, offline, with <code>from:</code>, <code>subject:</code>, <code>has:attachment</code>, <code>is:unread</code>; conversations; dark mode.</sub></p></td>
<td width="50%"><img src="docs/images/compose.png" alt="Writing a reply in the reading pane: the Message, Insert, Options, Format Text and Review tabs, the font and paragraph buttons, Pop out and Discard, the From, To and Subject fields filled in, the signature and the original message below" width="100%"><p align="center"><sub><b>Write</b> in place: replies quote the original under your signature, with attachments, Cc/Bcc and drafts.</sub></p></td>
</tr>
<tr>
<td width="50%"><img src="docs/images/calendar.png" alt="The calendar's work week: the date navigator on the left, the ribbon with Today, Next 7 days, Day, Work week, Week, Month and Schedule view, and the week's appointments in their calendars' colours, several side by side on Thursday" width="100%"><p align="center"><sub><b>Calendar</b>: day, week and month views, invitations, meetings with the Scheduling Assistant, Outlook's calendar groups; Exchange, CalDAV or this computer.</sub></p></td>
<td width="50%"><img src="docs/images/table.png" alt="The classic layout: the message list as a table with From, Subject, Received, Size and Categories columns, the reading pane at the bottom, and the To-Do bar's month and coming appointments on the right" width="100%"><p align="center"><sub><b>Classic layout</b>: the list as a table, the reading pane at the bottom or off, the To-Do bar beside it.</sub></p></td>
</tr>
<tr>
<td width="50%"><img src="docs/images/talk.png" alt="A Nextcloud Talk conversation: the list of conversations with who is there and what is unread on the left, a shared picture of a fox on a roof at dusk with its reactions, an answer quoting it, read by everyone, and beside them a thread with a poll, its votes and a voice message" width="100%"><p align="center"><sub><b>Nextcloud Talk</b>: threads, polls, voice messages, files and who has read what, beside your mail.</sub></p></td>
<td width="50%"><img src="docs/images/teams.png" alt="A Microsoft Teams chat: the list of chats with photos and presence on the left, a pinned message at the top, someone named in a message, a picture of a film's square poster with its reactions, and the box to write in" width="100%"><p align="center"><sub><b>Microsoft Teams</b>: your chats, with replies, reactions, pictures and files, once an administrator allows it.</sub></p></td>
</tr>
<tr>
<td colspan="2" align="center"><img src="docs/images/webex.png" alt="A Webex space: the ribbon with New conversation, Mark as unread and Quatrelle's notifications, the list of spaces with who last wrote on the left, one of them marked External, and in the space a shared file with Open and Save as, someone named in a message, and an answer quoting it" width="50%"><p align="center"><sub><b>Webex</b>: your spaces and one-to-one conversations, with answers, mentions and files, kept for reading offline.</sub></p></td>
</tr>
<tr>
<td width="50%"><img src="docs/images/people.png" alt="People as business cards: the ribbon with New contact, Meeting, the People, Cards and List views, Forward contact, Share contacts and Categorize, and five contacts' cards with their job, company and address" width="100%"><p align="center"><sub><b>People</b>: address books on Exchange, CardDAV or this computer, as cards, a list, or people with their card; contact groups made of them.</sub></p></td>
<td width="50%"><img src="docs/images/tasks.png" alt="The To-Do List: tasks and flagged messages together, grouped as Overdue, Today, This week, Next week and No date, with the ribbon's New task, Mark complete, Remove from list, Follow up and Simple list" width="100%"><p align="center"><sub><b>Tasks</b>: the To-Do List, flagged mail beside your tasks, by due day.</sub></p></td>
</tr>
<tr>
<td width="50%"><img src="docs/images/schedule.png" alt="The calendar's Schedule view: a row for each calendar across the day, each appointment in its calendar's colour, and the free/busy legend below" width="100%"><p align="center"><sub><b>Schedule view</b>: everyone's day side by side, with their free/busy times.</sub></p></td>
<td width="50%"><img src="docs/images/security.png" alt="File, Info: the account's settings, its S/MIME certificate, and the Mailbox watch with its two switches, one for the server's rules and other signals, one for bank account numbers and vanished messages" width="100%"><p align="center"><sub><b>Mailbox watch</b>: forwarding rules, new delegates, changed bank details: the signs of a hijacked mailbox, said once.</sub></p></td>
</tr>
</table>

## A demonstration that became an application

Quatrelle began with a question: can an AI build a complete application, one that people can use every
day, and not only a demo? Didier Gaudin directs, decides and tries it out; the AI, Anthropic's Claude,
writes the code, and the commits say so.

The demonstration has become an application that is really usable: a stable release every few days since
October, daily mail on real Exchange and IMAP servers, and some 9,700 automated tests behind each
release. What it doesn't do yet is listed, ranked, in [docs/gaps.md](docs/gaps.md). The best way to judge
is to [try it in your browser](https://dgaudin.github.io/quatrelle/demo/?sample).

## Why Quatrelle

- **Familiar.** Three panes, the ribbon's everyday buttons and the shortcuts people already use:
  Ctrl+N new, Ctrl+R reply, Ctrl+Shift+R reply all, Ctrl+F forward, Ctrl+Q / Ctrl+U read / unread,
  Insert flag, Delete, Shift+Delete delete for good, Backspace archive, Ctrl+Shift+V move, F9 send /
  receive, Ctrl+Enter send, Ctrl+E search, ↑ ↓ to walk the list. Drag messages onto a folder to move
  them.
- **Local-first.** Every folder is cached on disk with the IMAP sync state (UIDVALIDITY, UIDNEXT,
  HIGHESTMODSEQ), so a refresh costs a handful of round trips and changes made offline are
  replayed when you reconnect. See [docs/sync.md](docs/sync.md).
- **Private.** No cloud relay: the app talks to your mail servers directly over TLS. Passwords (or
  OAuth sign-ins) live in the OS keychain (Windows Credential Manager, macOS Keychain, Secret
  Service). HTML mail is shown as formatted text and pictures from the web load only when you ask,
  so trackers stay quiet.
- **Media-aware.** Picture attachments preview inline, text-like files and attached emails open in
  a preview, and files a Craft app edits get *Open in PdfCraft / WordCraft / GridCraft…*; any
  attachment opens in its default app or saves anywhere.
- **Fast.** The message list only lays out the rows on screen; search uses an inverted index over
  headers, cached bodies and attachment names.
- **Built for agents.** Every action is a command with an id. The same commands drive the ribbon,
  shortcuts, the CLI (`quatrelle-cli run mail.reply`) and startup scripting (`--cmd`).
- **Never crash.** No `unwrap`/`expect`/`panic` outside tests, hostile-input caps in the IMAP
  parser, a test that runs every command with junk parameters, and `Session::run` catches any panic.
- **Open.** MIT OR Apache-2.0, clean-room: built from the RFCs and public behaviour, every asset
  original but the interface icons, Microsoft's MIT-licensed Fluent UI System Icons
  ([ATTRIBUTION.md](ATTRIBUTION.md)).

## The name

A *quatrelle* is a Renault 4L — the yellow van the postman drove from one mailbox to the next,
never in a hurry and never leaving a letter behind. Ours is a little rusty in places, and that is
the point: Rust is the language underneath, and the rust is what keeps it from falling apart.

## What works today

| Area | Highlights |
|---|---|
| **Accounts** | Any IMAP + SMTP or POP + SMTP provider (POP mail is kept in folders on this computer, starting from an existing `.pst` if wanted), JMAP (RFC 8620/8621), Exchange Online through Microsoft Graph, or an organisation's own Exchange server through EWS (Kerberos, NTLM or Basic sign-in, or this computer's own session without a password on Windows and Linux ([docs/kerberos.md](docs/kerberos.md)), or the organisation's own sign-in page, found from the address ([docs/oauth.md](docs/oauth.md)); found with Autodiscover, calendars and contacts included); several accounts with an *All Inboxes* favorite; server settings found from the address (the domain's autoconfig, the Mozilla ISPDB, MX and SRV records); sign-in through the browser (OAuth 2.0) for Microsoft 365 with your organisation's own app registration, and for Gmail and Outlook.com in builds that carry one ([docs/oauth.md](docs/oauth.md)), an app password otherwise ([docs/gmail.md](docs/gmail.md) for Gmail); SSL/TLS or STARTTLS; passwords in the system keychain; Outlook data files (`.pst`) open as mailboxes of their own, with their contacts and calendar, and any account exports to one |
| **Sync** | Folder list with special-use roles (RFC 6154); per-folder incremental sync (new mail, flag changes via CONDSTORE, deletions via QRESYNC); UIDVALIDITY resets; IDLE on the Inbox for instant new mail; newest messages prefetched for offline reading; changes made offline replayed; back-off reconnects; desktop notifications for new mail |
| **Reading** | Date-grouped list (Today, Yesterday, weekdays, Last week…), unread bars and bold, flags, attachment and replied markers, previews; reading pane right, bottom or off; double-click opens a message in its own window; conversations (JWZ threading); HTML shown formatted (headings, lists, links, quotes, colours, tables) with web pictures on request, remembered per sender; picture, PDF and video thumbnails; attachments dragged out to other apps; Print, Save as PDF, Save as `.eml` or `.msg`; arranged by date, sender, recipient, subject, size, flag or attachments, either way round; the table's columns chosen, sized and ordered for every folder or one alone, and rules that colour messages ([docs/message-list.md](docs/message-list.md)); filters for unread, flagged, files, categorized, important and to or Cc me; a minimizable folder pane |
| **Organising** | Delete (to Deleted Items; permanent there, with confirmation), Shift+Delete (for good, asked first; recoverable on Exchange while it keeps deleted items), Archive, Report junk / Not junk, Move to (dialog or drag), Read / Unread, Flag, Pin, Snooze, colour categories, Mark all as read; Focused / Other; rules with exceptions, on mail received or sent, that file, forward, redirect or answer ([docs/rules.md](docs/rules.md)); filters: Unread, Flagged, Has files; multi-select with Ctrl and Shift; folders created, renamed, moved and deleted; favourites; Undo (Ctrl+Z); Ignore a conversation (its later replies go to Deleted Items) |
| **Writing** | New, Reply, Reply all, Forward (with attachments); a sent message sent again, or any message made the start of a new one; a mail merge, a message of their own to each of a list ([docs/mail-merge.md](docs/mail-merge.md)); formatting (bold, italic, lists, headings, quotes, links) sent with a plain-text alternative; pictures inserted or pasted inline; To / Cc / Bcc suggested from mail you've seen; attachments up to 25 MB; named signatures, one for new messages and another for replies, chosen for each account; a font, size and colour for new messages and for replies; the original below a reply, further in, marked down its side, attached or left out; drafts saved to the server; an Outbox for mail written offline; Delay Delivery; voting buttons, and their answers counted on the message sent; High / Low importance and read receipts; sensitivity, expiry, delivery receipts and the folder of the copy sent ([docs/sending.md](docs/sending.md)); drafts that can't reach the server are kept and saved when it's back; S/MIME signing and encryption, with a certificate file or a smart card; OpenPGP signing and encryption with a key Quatrelle makes or imports, the window saying whether every recipient can receive the message encrypted |
| **Printing** | The pages shown as they'll print, then sent to the printer: a message as it reads (or its text alone), several, the list, the calendar (a day, a week, a month, three columns), contacts and tasks; copies, pages, both sides, paper, margins, header and footer; the attachments too ([docs/printing.md](docs/printing.md)) |
| **Exchange** | An organisation's own Exchange server through EWS, kept on this computer as Outlook's Cached Exchange Mode keeps it; shared mailboxes and calendars; public folders; the mailbox's delegates, added, changed and taken off, and meeting requests answered for someone whose delegate you are ([docs/delegates.md](docs/delegates.md)); the server's rules, Outlook's included; automatic replies inside and outside the organisation; the Scheduling Assistant and the Room Finder; folder sizes on the server |
| **Assistant** | Optional, through any OpenAI-compatible server (OpenAI, Mistral, Ollama, LM Studio…): summarize a message or a conversation, propose a reply, suggest a folder and a category, rephrase what you write; its key stays in the keychain, and nothing is sent until you ask |
| **Calendar and people** | Day, week and month views, with a second time zone beside your hours; events with recurrences and time zones; meeting invitations by mail (accept, tentative, decline, inviting guests); an address book, with your organisation's on Exchange (everyone listed, colleagues' cards, a copy to use offline); contacts brought in from Outlook, Google Contacts and Thunderbird, and written as CSV or as one `.vcf` ([docs/contacts-files.md](docs/contacts-files.md)); tasks that repeat, with steps; synced with CalDAV / CardDAV, task lists included; a calendar shared with people on Exchange, Microsoft 365, Nextcloud and CalDAV servers ([docs/sharing.md](docs/sharing.md)) |
| **Mailbox** | The File page: account settings, automatic replies (Sieve, JMAP or Exchange), the space used, emptying Deleted Items and Junk Email, rules, Options; Work offline; each account in one `.quatrelle` data file in Documents\Quatrelle Files, movable as Outlook's are |
| **Chats** | Nextcloud Talk: conversations, threads, voice messages, polls, several files at once, messages sent later or silently, who has read ([docs/talk.md](docs/talk.md)); Microsoft Teams chats, once an administrator has registered the app: writing, replies, reactions, files, meetings, people of other organisations too ([docs/teams.md](docs/teams.md)); Webex spaces and one-to-one conversations, with an integration of your own: writing, answers, mentions, files ([docs/webex.md](docs/webex.md)); one page of notification settings for all of it, new mail's answered from the desktop too ([docs/notifications.md](docs/notifications.md)) |
| **Search** | Offline, all folders or this folder; bare words match word prefixes; `"phrases"`, `from:`, `to:`, `subject:`, `body:`, `attachment:` (a file's name), `infile:` (what the PDF, Office and text files attached say, found by a plain word too, once turned on), `has:attachment`, `is:unread`, `is:flagged`, `-negation` ([docs/search.md](docs/search.md)) |
| **Keyboard** | Outlook's shortcuts; the ribbon by its letters (Alt or F10), F6 from pane to pane; keys of your own, one key or two one after the other, from a `keymap.json` ([docs/keyboard.md](docs/keyboard.md)) |
| **Accessibility** | Made for screen readers: every control named, each message read as the arrows reach it, notices read as they show; a ring round the control the keyboard is on; the system's high contrast followed, with a Windows contrast theme's own colours ([docs/accessibility.md](docs/accessibility.md)) |
| **Languages** | English, Español, Français, Deutsch, Português (Brasil), Italiano, Русский, 日本語, 한국어, 简体中文, 繁體中文, العربية, עברית: following the system or chosen in Options; right-to-left mail reads right to left |
| **Platforms** | Windows, Linux and FreeBSD (egui on the GPU), and the browser (WebAssembly; JMAP accounts). It builds and is tested on macOS too, but there is no package for it yet |

The full list of what's missing, ranked, is in [docs/gaps.md](docs/gaps.md).

## Quick start

Installers come from the [Releases](https://github.com/dgaudin/quatrelle/releases) page: `.msi`
and a portable zip for Windows (x64, ARM64); AppImage, `.deb`, `.rpm`, Flatpak, an Arch package and
`.tar.gz` for Linux (x86_64, aarch64; riscv64 as `.deb`, `.rpm` and `.tar.gz`); a package and a tarball
for FreeBSD (x86_64, aarch64). There is nothing for macOS yet. The Windows installers are signed with
Quatrelle's own certificate, not one a certification authority gave: Windows SmartScreen asks you to
confirm (*More info › Run anyway*). The checksums of every release are signed (minisign). To run from
source:

```bash
cargo run --release -p quatrelle -- --sample
```

`--sample` opens a local-only sample mailbox, so you can try everything without a server. Run
without it to add your own account (the gear button, or the welcome screen).

To keep no mail on the computer, tick **Online only** when adding an account (or later in File ›
Options › Mail): its mail stays on the server and in memory while Quatrelle runs. The Windows
portable zip runs from any folder, a USB stick included: its `portable.txt` keeps everything
Quatrelle writes in `QuatrelleData` beside it, and passwords only until it closes (put a
`portable.txt` beside the app on macOS and Linux for the same).

From the command line (passwords come from `QUATRELLE_PASSWORD` or a prompt, never stored):

```bash
cargo run -p quatrelle-cli -- add --email you@example.com
cargo run -p quatrelle-cli -- add --email you@example.com --imap mail.example.com:993 --smtp mail.example.com:465
cargo run -p quatrelle-cli -- add --email you@fastmail.com --jmap https://api.fastmail.com/jmap/session
cargo run -p quatrelle-cli -- test
cargo run -p quatrelle-cli -- sync
cargo run -p quatrelle-cli -- list --limit 10
cargo run -p quatrelle-cli -- search "from:zoe has:attachment"
cargo run -p quatrelle-cli -- send --to friend@example.com --subject "Hello" --body "Sent from Quatrelle"
cargo run -p quatrelle-cli -- commands
```

The browser version (JMAP accounts; see [packaging/web/README.md](packaging/web/README.md)):

```bash
cd apps/quatrelle-web && trunk serve
```

Then open http://127.0.0.1:8774/?sample for the sample mailbox. The latest stable release's
browser version is also at https://dgaudin.github.io/quatrelle/demo/?sample, under the website
whose pages are in `site/` (`.github/workflows/pages.yml` puts both there when a release is
published or `site/` changes on `main`).

The desktop app and the CLI share the cache (`%APPDATA%\Quatrelle`, `~/Library/Application Support/Quatrelle`
or `~/.local/share/quatrelle`; override with `--data DIR` or `QUATRELLE_DATA`).

An attachment opened in another app, what's being printed, and the pictures and video
frames made of attachments are handed over as files in a temporary folder of your own
(`quatrelle-open`, `quatrelle-print`, `quatrelle-thumbs` and `quatrelle-frames` in your temporary
folder on Windows and macOS; `quatrelle` in `$XDG_RUNTIME_DIR` or `~/.cache` on Linux), each
running Quatrelle in a folder of its own there. Quatrelle clears its own when it closes, but for
those handed over in the last two minutes, which their app may not have opened yet, and on
Windows a file an app still has open; what's left goes at a later close, or at a start once it's
a day old. Another Quatrelle still running keeps its files, and nothing in your data folders or
saved elsewhere is touched. A portable copy, or one keeping an account online only, leaves
nothing of its own there.

## Architecture

| Layer | Crate | Job |
|---|---|---|
| L0 | `model` | accounts, folders, message keys, flags, jobs and events, JWZ threading, search queries and index, dates, IMAP UTF-7 |
| L1 | `mime` | parse messages for the list and reading pane, HTML → text, attachments, build outgoing mail, reply / forward drafts |
| L1 | `store` | the local-first cache: folder state, message sources, pending offline changes, the Outbox; atomic writes |
| L1 | `print` | messages as PDF pages, with the interface font embedded |
| L2 | `jmap` | the JMAP transport, async over any HTTP client: the desktop's and the browser's `fetch` |
| L3 | `net` | native only: IMAP client on `imap-proto`, the sync algorithm, SMTP via `lettre`, JMAP push, Microsoft Graph, Exchange Web Services (NTLM), CalDAV/CardDAV, ManageSieve, POP3, HTTP, DNS, autoconfig, OAuth, Outlook data files, per-account worker threads |
| L4 | `engine` | the sans-I/O session: views, selection, compose, search, the command registry; queues jobs, applies events |
| L6 | `ui-egui` | the egui front end (thin: reads the session, runs commands) |
| apps | `quatrelle`, `quatrelle-cli`, `quatrelle-web` | the desktop app, the command line and the browser version |

The engine never touches the network: it emits `Job`s and applies `Event`s, which the app connects
to the `net` worker pool. Tests drive it with scripted events, and in-memory IMAP and JMAP servers
(and Graph, CalDAV/CardDAV and ManageSieve) servers test the real clients and sync code. Details in [docs/architecture.md](docs/architecture.md).

Quality gate before every commit: `cargo xtask ci` (fmt, clippy `-D warnings`, tests, layering,
assets, wasm).

## Packaging and releases

The scripts in [`packaging/`](packaging) build every installer (`packaging/linux/package.sh`,
`packaging/macos/package.sh`, `packaging/windows/package.ps1`, `packaging/freebsd/package.sh`),
and the GitHub workflows run them through the shared Craft pipelines in
[`storytold/craft-common-actions`](https://github.com/storytold/craft-common-actions):

| Workflow | When | What |
|---|---|---|
| `ci.yml` | every push and pull request | `cargo xtask ci` on Windows, macOS and Linux |
| `freebsd.yml` | pushes to `main`, dependency changes | build and test in a FreeBSD VM |
| `windows-arm64.yml` | pushes to `main`, weekly | cross-build the ARM64 MSI, install and run it on Windows 11 ARM |
| `packaging-lint.yml` | packaging or workflow changes | actionlint, shellcheck, PowerShell, WiX, desktop entry, AppStream, Flatpak |
| `release.yml` | a push to the `release` branch, or by hand | sign, notarize and package every platform, then draft a GitHub Release |
| `release-from-run.yml` | by hand | the draft from a release run's packages, when a platform failed for a reason outside the code |
| `pages.yml` | a stable release published, or by hand | the release's browser version on GitHub Pages: the demo |

The version lives only in `[workspace.package]` of `Cargo.toml` (`cargo xtask version`,
`cargo xtask version set 0.2.0`). App icons are drawn by `cargo xtask icons`; put a square picture
of your own in `assets/icon.png` and run it again to use that instead.

## Help, problems and ideas

Something doesn't work, or something is missing? File › About › *Report a problem…*, or
[open an issue](https://github.com/dgaudin/quatrelle/issues/new/choose), in English or French. For a security
problem, [write privately](https://github.com/dgaudin/quatrelle/security/advisories/new):
[SECURITY.md](SECURITY.md).

## License and credits

MIT OR Apache-2.0. Quatrelle started as a fork of [ZIDAN44/mailcraft](https://github.com/ZIDAN44/mailcraft)
(© the ArtCraft Team and the MailCraft contributors); what it changed from it is in
[FORK.md](FORK.md). The rest is © Didier Gaudin.

Built on [`mail-parser`](https://github.com/stalwartlabs/mail-parser) and
[`mail-builder`](https://github.com/stalwartlabs/mail-builder) (Stalwart Labs, Apache-2.0 / MIT),
[`imap-proto`](https://github.com/djc/tokio-imap) (MIT / Apache-2.0), [`lettre`](https://github.com/lettre/lettre) (MIT),
[`rustls`](https://github.com/rustls/rustls) and [`ring`](https://github.com/briansmith/ring), [`html2text`](https://github.com/jugglerchris/rust-html2text) (MIT),
[`ttf-parser`](https://github.com/harfbuzz/ttf-parser) and [`miniz_oxide`](https://github.com/Frommi/miniz_oxide) (MIT / Apache-2.0),
[`quick-xml`](https://github.com/tafia/quick-xml) (MIT), [`hayro`](https://github.com/LaurenzV/hayro) (MIT / Apache-2.0),
[`outlook-pst-rw`](https://github.com/dongs0104/outlook-pst-rs) (MIT, Microsoft's [`outlook-pst`](https://github.com/microsoft/outlook-pst-rs) reader with a writer added, built from a fixed copy), [`drag`](https://github.com/crabnebula-dev/drag-rs) (MIT / Apache-2.0), [`x11rb`](https://github.com/psychon/x11rb) (MIT / Apache-2.0) and
[`egui`](https://github.com/emilk/egui). Microsoft Outlook is a trademark of Microsoft; Quatrelle is
not affiliated with it and uses none of its code or assets; its interface icons are Microsoft's
Fluent UI System Icons, published under the MIT licence.
