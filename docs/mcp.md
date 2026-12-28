# Quatrelle's MCP server

`quatrelle-cli mcp` lets an AI assistant on this computer (Claude Desktop, Claude Code, any
[Model Context Protocol](https://modelcontextprotocol.io) client) read your mail, calendar, tasks
and people, and, with Quatrelle open, run its commands once you allow each in Quatrelle's window.
It speaks newline-delimited JSON-RPC 2.0 on stdin and stdout (protocol `2025-06-18`; `2025-03-26`
and `2024-11-05` clients are answered in theirs); its own messages go to stderr.

## Turning it on

Nothing reaches Quatrelle until you let agents in: **File › Options › AI agents › Let AI agents use
Quatrelle**. While it's on, Quatrelle listens on a loopback port of its own (never the network),
behind a token made afresh each time in a file only you can read, and says where in its data
folder (`agent-connection.json`: the port, its process id and the token file; no secret). Turned
off, or as Quatrelle closes, it stops listening and those files go. The switch is a setting in
Quatrelle's data folder like every other: a data folder taken from elsewhere arrives with whatever
its own switch says — after opening a folder you didn't create, check **File › Options › AI agents**.

Agents then read. To let them ask to run commands too, turn on **Let AI agents ask to run
commands** beside it. With several accounts, **Accounts AI agents read** has a switch for each:
an account turned off there is left out of everything agents read (its mail, folders, events,
tasks, the people only it knows, its part of everything with someone), `inspect` leaves out what
the window shows of it, and no `screenshot` is taken while one is kept (the window could show
it). No command of theirs runs that names it, or while the window shows its mail (its folder, All
Inboxes, a message of it listed or open, a search that looks in it — whatever it found, so a
refusal tells nothing of what it holds —, the calendar, contacts or tasks), and while one is
kept they aren't given what a command returns (a command can read too), only that it ran.

## Connecting an assistant

Claude Code:

```sh
claude mcp add quatrelle -- quatrelle-cli mcp
```

Claude Desktop and other clients (`mcpServers` in their settings):

```json
{
  "mcpServers": {
    "quatrelle": { "command": "quatrelle-cli", "args": ["mcp"] }
  }
}
```

The client's settings hold no port and no token: before each tool call, `quatrelle-cli mcp`
looks for the Quatrelle that has the same data folder open and lets agents in. For another data
folder (`--data` when Quatrelle was started with one): `"args": ["--data", "D:\\Mail", "mcp"]`.
A portable copy's `quatrelle-cli` (beside `portable.txt`) takes the `QuatrelleData` folder beside
it, as the Quatrelle beside it does: give its full path as the command.

## Where a call goes

| Quatrelle | What the tools do |
|---|---|
| Open, agents let in | Everything below, on the mail as the window has it. Reading (`agents.read`) is answered by a worker thread of its own, so the window keeps drawing while message bodies are read and parsed; each read only reads the data folder (nothing in it is written, no account started, no folder counted again: the window alone changes it). A picture of the window is made into a PNG off the window's thread too. A command waits for your answer in the window. |
| Open, agents not let in | Nothing: the data folder is Quatrelle's, and the tools say to let agents in. |
| Closed, agents let in | The reading tools read the data folder here, with your settings (the accounts kept from agents), each call on its own and only read (nothing written): the folder is let go of between calls, so Quatrelle opens as usual and takes the next one. Nothing runs: Quatrelle isn't started for an agent. |
| Closed, agents not let in | Nothing. |

## Tools

| Tool | Arguments | Does |
|---|---|---|
| `list_accounts` | | The accounts and their folders: paths (kept as the server writes them, `Bo&AO4-te` for `Boîte`), full names as they read (`fullName`, which the tools, and the `folder` and `parent` of commands, also take for a path), names, roles, how many messages and unread ones. |
| `list_messages` | `account?`, `folder?`, `limit?`, `offset?` | A folder's messages, newest first (the account's Inbox by default): key, date, sender, recipients, subject, the start of the text, unread, flagged, files. |
| `search_mail` | `query`, `account?`, `folder?`, `limit?` | As the search box finds them (`from:`, `subject:`, `attachment:` for the name of a file attached, `has:attachment`, `is:unread`, `received:`, `before:`/`after:`, `category:`, `-word`, `"a phrase"`, words in the text of the messages downloaded). What the files attached say isn't searched. |
| `read_message` | `key` | One message: sender, recipients, date, subject, its text (HTML as text), its files. |
| `list_events` | `from?`, `to?` (`YYYY-MM-DD`) | The calendars' events, each occurrence on its own: times, place, the organizer, the guests and their answers, your answer. Today and the six days after by default; a year at most. |
| `list_tasks` | `query?`, `done?` | The tasks: title, due day, list, notes. |
| `find_people` | `query` | People from the address books, and from the mail and meetings with them. |
| `everything_with` | `email`, `query?` | Everything with one person: the conversations, the files and links in them, the meetings, the others on that mail. |
| `list_commands` | `search?` | Quatrelle's commands: id, label, where they are, their params, whether they can run now (and why not), whether agents run them without asking, and whether they take `keys`. |
| `execute_command` | `command`, `params?` | Runs one of them in the window, once you allow it (with agents let ask to run commands). A command that acts on the selected messages (`mail.delete`, `mail.move`, `mail.markRead`…) takes `"keys"`, the messages' keys in the list shown: it acts on those alone, and what you have selected and are reading stays (the next message shows if the one you're reading is among those that go). One that asks a server (`account.vacation`) answers with what the server says, a minute at most. |
| `inspect` | | What the window shows: the module, folder, search, selection, the message open or being written, a dialog, the commands waiting for you. |
| `screenshot` | | A picture of the window (PNG). |

The reading tools change nothing: a message read isn't marked read, the window's folder, search
and reading pane stay as they are, and nothing is asked of a server (an organisation's directory
included: `find_people` gives what it answered before). `list_commands`,
`execute_command`, `inspect` and `screenshot` need Quatrelle open with agents let in.

## Conversations: what an agent sees and marks

- **Opening one marks it read.** `teams.open`, `talk.open` and `webex.open` show a conversation in the
  window, and one on screen is read, as when you open it yourself. They ask as any command does, but can
  be put in **Always allow**, unlike `setRead`: an agent allowed to open conversations marks them read
  without that question. For Teams and Talk, that is told to the server.
- **No command gives an agent the text of a message** of Teams, Talk or Webex. A `screenshot` is a picture
  of the window: it shows the conversation open in it, its messages included.

## You decide

Each command an agent wants to run is shown in a small window of its own in Quatrelle, above the
rest (a dialog you're filling in stays): what it is and its params, then **Allow**, **Always
allow** (that command, from then on), or **Deny**. A param the command doesn't take is refused
before you're asked, by its name: what you read is what it does. The call waits for your answer, ten minutes at
most (then nothing runs), and the agent's other calls wait with it; Deny is the agent's answer. A
command that may no longer run by the time you answer (agents not let ask any more, an account
kept meanwhile) isn't run, nor one the agent took back. One whose target changed before you
answered (the draft sent elsewhere, other messages selected or another one open) asks again, as
things are now, and says it changed. For Talk, Webex and Teams, the question names the account, the conversation
and each person with their id or address, and what it can't name can't be allowed. In Teams, everyone from
outside your organisation is on a line of their own, by their name and the address Teams gives, with what doesn't
add up between the two; the words go whole and the files by their full paths; a meeting says who comes in
without waiting, and what isn't chosen is said to be your organisation's to decide. Nothing can be allowed
towards someone outside who wrote to you first until you accept them (an agent may ask for that, by name and
address), nor in a conversation whose people Teams doesn't say, nor a file for someone outside while File ›
Options › Teams keeps files in. In a Webex conversation
whose members Quatrelle hasn't read yet, nobody can say who is there or whether someone is from outside
your organisation: the question says so, and can't be allowed until you have opened that conversation
once. Opening it is what reads them, so an agent may ask for that. **Always allow every command** lets agents run almost every
command without asking — but these are *always* asked about, and can never be put in "always
allow" on their own either: sending mail or invitations to other people (a message, automatic
replies, a meeting's invitations, changes or cancellation, an answer to one, a Teams or Webex
message or call, a vote); adding or changing an account, its servers, password, addresses or signatures, or a named
signature (a password could go to another server, mail be copied out, every message carry another
text),
checking an account's settings with its servers, or the apps Teams and Webex sign in to, or a Nextcloud server (its sign-in with a typed password is never open to agents); where
mail goes or what runs later (the assistant's server, which reads what it summarises or checks,
the program Teams meetings open in, and a sender's mail always sorted into Focused or Other); the web (a calendar subscribed to, web pictures shown or
a sender trusted, which tell the sender, a picture loaded from a web address, a certificate's
revocation checked, a Teams, Webex or Nextcloud sign-in, meeting, Webex room or other change online,
and signing out of Webex, which deletes the copy of its messages and those not sent yet);
letting someone in (someone outside who wrote to you first in Teams accepted, who comes in to Teams
meetings without waiting, files allowed out of the organisation);
lowering a protection or trusting a sender (mail taken out of Junk, Junk Email's level changed, a sender or domain never
blocked, the safe senders, a sender saved in Contacts with their address, a contact group made, changed or copied (it says who a
message to it goes to), a message said not to be
a scam or the scam check's settings, deleting without confirming, links left as they came, the
external tag off or its domains changed, less of a sender's address shown, photos' places shown,
associated rules turned off, a retention tag); certificates, keys and how mail is encrypted
(exporting — a private key backup included —, choosing, forgetting, the defaults; *importing* a
key or certificate, from a file or a message, using one found on a card, and confirming someone's
key are never open to agents: which keys are trusted is yours alone; nor are your mailbox's
delegates, who read your mail and write in your name, nor an answer given in the name of someone whose
delegate you are, nor a mail merge, from its list to its stop: a message to a whole list is yours to
decide); reading a file from disk or writing one (`.ics`/`.vcf`/`.csv`/`.eml`/`.msg`/`.pst` imports,
exports, saving messages, attachments, event or contact files, PDFs, `saveAs`); sharing (a
folder's permissions, a calendar, an address book); setting a rule that forwards or redirects, or
*running* one (a rule or a Quick Step runs its actions, which can forward, move or delete);
opening an attachment or a link, which launches a program; changing the security watch's own
settings (its baseline, trusted domains, on/off); and deleting for good or taking mail off its
server (Deleted Items or Junk emptied, a folder, mail in Deleted Items — another mailbox's too,
search or not —, mail in the Outbox, which is then never sent, mail archived on this computer, a
whole calendar, address book or task list, a contact, task, note or template, a message being
written thrown away or closed unsaved, a Teams message thrown away). An event with no guests mails
nobody, so it runs; one with guests asks, whatever changes it (moved, or its move undone). What
Quatrelle asks before a message goes (an address that looks like another's, a file said but not
attached), or before someone else's message is started again as yours, is never an agent's to answer.
The asking window says in words what the command is about — first whom it writes to, a message as an
invitation, an answer or a change of a meeting; a message's subject, its files (the first ten by
name, how many more and their size), the files of your cloud its links open, how many pictures,
its sensitivity, its expiry, the receipts it asks for, and where its copy goes or that none is kept;
where a file goes, whom a folder is shared with, which rule runs, the
server, address or program it sets (an account's servers and sign-in name, the assistant's server,
a calendar's or a picture's web address, the browser a meeting opens in) — with its details open
when the words don't say all its params, and never shows a password, passphrase, PIN or token in
its details. **File › Options › AI agents** lists the commands agents run without asking, each
with **Forget**; agents can't change these settings themselves. **File › Info › What AI agents
did** lists what they read and ran lately (reads answered off the window's thread or refused,
pictures of the window and `inspect` too) and what came of it.

## The control channel

What `quatrelle-cli mcp` sends the window, for another client: the Craft apps' control protocol
(`craft-control`), JSON lines on the port in `agent-connection.json`: each request
`{"id": 1, "method": "…", "params": {…}}`, the first on a connection with `"token"` beside them,
the token from the file it names. Each gets one reply, `{"ok": true, "result": …}` or
`{"ok": false, "error": "…"}`:

| Method | Params | |
|---|---|---|
| `agents.read` | `{tool, args}` | A reading tool above. |
| `engine.commands` | `{search?}` | As `list_commands`. |
| `engine.execute` | `{command, params}` | As `execute_command`: answered once you decide. |
| `ui.inspect` | | As `inspect`. |
| `ui.screenshot` | | `{png, width, height}`, the picture base64. |

A request with a wrong or missing token is refused with an explicit `unauthorized` answer, then the
connection is closed and drained for half a second (so a reset doesn't reach the client first).
The port is loopback-only and the token 256 bits from the system's random source, compared in
constant time; the refusal is deliberately explicit rather than indistinguishable from a closed
port — anyone who can reach this port is already on this machine.
