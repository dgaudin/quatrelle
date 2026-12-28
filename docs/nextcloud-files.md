# Nextcloud files: attach a link or a copy

A message being written can carry files of the user's own Nextcloud: as a **public link** (the file
stays on Nextcloud, the message carries its address) or as a **copy** (an ordinary attachment). A
file of the computer too big for a message can be put on Nextcloud and sent as a link.

Quatrelle speaks to the Nextcloud server set on the mail account and signed in to, as for Talk
meetings: see [Nextcloud Talk, section 1](talk.md#1-setting-the-server-and-signing-in). It uses
Nextcloud's WebDAV interface to list and move files and its public sharing API (OCS) for the links.
Nothing here is in the browser build, which only speaks JMAP.

## 1. Attaching from Nextcloud

While no account is signed in to a Nextcloud, **Message › Attach File** behaves as it always has.
Once one is, it opens a menu: **Browse This PC…** and **Browse Nextcloud…**.

**Browse Nextcloud…** opens a window on the files of the message's account's Nextcloud, the search
at its top having the keyboard. Quatrelle remembers which of three ways in was chosen last:

- **Recent**: the 50 files last changed, the newest first, wherever they are. It is what the window
  opens on the first time.
- **Favorites**: the files and folders marked with a star on Nextcloud.
- **All files**: the folders, from the one last seen for that account (once more: from the root).

With several accounts signed in, the one whose files are shown is chosen under them (the message's
first).

**Search.** The first letter already filters what is shown. From two letters on, once the typing
has stopped for 0.4 seconds (or at once with Enter), Nextcloud is asked for every file and folder of
that name, in all the folders: they come under **Elsewhere on Nextcloud**, each with its folder,
which its button (or a right-click) shows. Several words are looked for each on its own, in any
order. Neither case nor, in what is shown already, accents count; for the other folders, accents are
as the server compares them. Only names are looked in, never what the files contain. 200 results
at most are shown, and a line says when there are more. A server that has no search says so, with
**Try again**: the folders still filter. Escape empties the search, then closes the window.

**The list.** A click opens a folder; a click picks a file, or lets it go, and a double-click
attaches (Ctrl and Shift work as elsewhere). The path over the list goes back to any of its folders;
too long, it is cut in its middle, what is left out in a menu. The arrow at its left (Alt+Left)
goes back to the screen before, where it was. **Name**, **Modified** and **Size** sort, folders
always first. The keyboard does it all: the arrows from the search into the list, Enter to open a
folder or attach (the files picked; the one it is on when none is), Space to pick, Backspace to take
off the last letter typed, then to go up, Ctrl+F to come back to the search. A key kept down picks
and attaches nothing more.

**The files picked** stay under the list whatever it shows, each with its ×: files of several
folders go together, 50 at most at once (past the 20 links a message holds, the window says that
they go as copies only). They are of one account: choosing another asks before
letting them go. The window's corner makes it bigger or smaller.

Then:

- **Attach** asks once for the files picked: **Share a link — the file stays on your Nextcloud**
  (the default) or **Attach a copy**. A choice that can't be made is greyed and says why: a file
  the server doesn't let the user share, or copies that would take the message over 25 MB. When
  the server allows no public links, the files come as copies without a question. **Cancel** there, or
  Escape, comes back to the files, those picked still there.
- What can't be listed is said in words (sign in again, the folder is gone, the server is busy),
  with **Try again**.

## 2. Links and their pieces

Each link has its piece under the message's attachments: the file's name, then *making the link…*,
*link · read only* or *link · can edit*, a lock for a password, its last day, or why it failed.
**Send** waits while a link is being made.

The piece's menu has **Link Rights…**, **Attach a Copy Instead**, **Try Again** (for a link that
failed) and **Remove**; its × removes it too. A link removed, or turned into a copy, is taken off
Nextcloud.

Each link is labelled on Nextcloud with the message's subject when it was made (the file's name
when the subject is empty), so it can be found there later.

## 3. A link's rights

**Link Rights** sets, for a link:

- **Access**: *Read only*, or *Can edit*: those who have the link may change the file, in the
  server's own editor. Offered only when the user may change the file.
- **Download**: allowed or not. Not allowed is Nextcloud's real ban on downloads, not a hidden
  button.
- **Ends on**: the link's last day; required, and no later than a day, when the server says so.
- **Password** (see section 4).
- **Note**: words shown to those who open the link (1,000 characters at most).

**OK** changes the link on the server. Quatrelle then reads back the rights the server actually
put on the link, and the piece shows those. If the server kept a link more open than what was
asked (it ignored a setting), Quatrelle takes the link off and says so.

When the server requires a password on links, or asks for one by default, the rights open
**before** the links are made, with a password already filled in.

## 4. The password, sent separately

Quatrelle offers a password drawn at random (20 characters: capitals, small letters, figures and
symbols, without the ones easily mistaken for others), which can be changed, with **Copy**. Files
attached together share one password. A server that refuses the password says why, and another
can be chosen.

The password is never written into the message: the message says only that the link is protected
by a password. Once the message is sent, a bar over the main window says *The link to … is
protected by a password. Send it separately.*, with **Copy** (the password goes to the clipboard;
the bar never shows it) and a × that forgets the reminder. Links sharing a password share a line;
the first three reminders have a line each and the others are counted. The reminders are kept in
memory only and are gone when Quatrelle closes.

A link reopened from a draft says it is protected, but Nextcloud never gives its password back: a
new one can be set from **Link Rights…**.

## 5. Big files

When a file of the computer (from Attach File, or dropped on the message) would take the message
over 25 MB, alone or with what it already carries, and the account's Nextcloud allows links,
Quatrelle asks whether to put it on Nextcloud and attach a link: **Upload and Share a Link**.
Nothing is uploaded without that click. Without such a Nextcloud, the file is refused as before.

The file goes into a folder *Sent attachments* (named in the interface's language the first time,
then kept for the account), never over a file already there: a name taken gets a number. The piece
says *uploading the file…*, then *making the link…*.

## 6. In the message sent, and in drafts

At **Send**, Quatrelle writes a block of the links into the message, in its text and its HTML:
for each file, its name (the only thing clickable, to the link), its size, and whether it can be
edited, when the link ends, and that it is protected by a password. The block goes after what the
user wrote, before the signature and the message replied to. It is written before the message is
signed or encrypted and before it goes to the Outbox. Nextcloud isn't asked anything at that
moment.

A draft keeps its links: each in a header of Quatrelle's own, written only in the draft's copy,
never in the message sent. It holds no password and no link address: the address is rebuilt from
the account's server. When the draft is reopened, each link is checked on Nextcloud straight away
and shows the rights the server has; a link gone fails; a link that can't be checked (Nextcloud
unreachable) is marked *link not checked*, kept as it was, and **Send** then asks before sending.
A link failed is also asked about at **Send** (*Send without it?*), and isn't in the block if the
message goes without it.

A message closed without saving takes off the links that no saved copy carries; one discarded
takes off all of its links. A link that can't be taken off at that moment (no network, a busy
server) is tried again later, for up to 30 days. A draft deleted later from its folder leaves its
links on Nextcloud, where their label finds them.

## 7. Limits

- **The Outbox keeps the block as written.** A message taken back from the Outbox to be changed
  comes back with its block of links in its text and without link pieces; its links stay on
  Nextcloud as they are. A link added then makes a second block.
- **Files only:** a folder can't be shared or attached.
- **100 MB** at most for a file put on Nextcloud (no upload in pieces); 25 MB for a copy, and for
  the message as a whole.
- Of several big files attached at once, only the first is offered as a link; the others are
  refused as before.
- At most 20 links in a message (past them, the files picked can only go as copies), 5,000 entries
  shown in a folder (a line says when there are more).
- **The search is the server's.** Whether it reads accents away is up to it. It is asked with
  WebDAV `SEARCH`, the favorites with `REPORT`: a proxy in front of Nextcloud that lets neither
  through has the window say that there is no search.

## 8. What is hostile, and what is protected

| Hostile | Protection |
|---|---|
| A folder's listing (names, addresses, sizes, dates, permissions) | Read within bounds (size, depth, 5,000 entries); every address brought back under the user's root and checked, else ignored; names drawn on one line without control or bidi characters, never clickable. |
| What is typed in the search | One line, 2 to 100 characters, 8 words; escaped for XML and for `like` (`%`, `_`), and what the server answers to such a sign checked again; one search at a time, the last one typed replacing the one that waits; never in a log. |
| What a search, the recent files or the favorites answer | Read within the same bounds as a folder's listing; every address brought back under the user's root and checked, else left out; 200, 50 and 5,000 entries at most; an answer to what isn't typed any more never shown. |
| The server's answer to a new link | Bounded; its token checked (letters, figures, `-`, `_`, 64 at most); the link's address built by Quatrelle from the account's server, never taken from the answer. |
| A server that ignores a link's setting | The rights read back after every change; a link more open than asked is taken off, and that is said. |
| A draft's link headers (drafts come from the mail server) | Written only in a draft's copy, never read on a message received; at most 20, every field bounded, token and path checked, the server one the user set up; the address rebuilt; each link checked on Nextcloud (a public link, the same token, the same path, a file) when the draft is reopened and before any change or removal; a header set aside is said, never silently. |
| The links waiting to be taken off | No secret in them; at most 500; checked on Nextcloud before each removal. |
| A link's password | Kept in memory only: never in a draft, a file, a log or the message; the bar copies it, never shows it. |
| A copy fetched | 25 MB at most, counted while it is read; kept in memory and attached, no temporary file. |
| A big file put up | Only on the user's click; never over a file already there; a safe, numbered name; 100 MB at most. |
| The account's sign-in | Sent only to the account's own server; no redirect followed with it. |
| An AI agent | Making or widening a public link, or putting a file on Nextcloud, asks the user first. |
| A file's name in the message sent | Escaped in the HTML; only the link Quatrelle built is clickable. |
