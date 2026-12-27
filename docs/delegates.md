# Delegates of an Exchange mailbox

File › Info › Account › **Delegates** › *Manage delegates…*, for an account on an organisation's own
Exchange server or on grommunio (EWS). A delegate acts for the mailbox's owner: they have a level in
its folders, may receive copies of the owner's meeting requests, and can send mail in the owner's
name. Outlook has it in File › Info › Account Settings › Delegate Access.

Microsoft 365 through Microsoft Graph has no operation for it: the row says so, and where it is in
Outlook.

## What can be set
For each person:
- a level in the calendar, the tasks, the Inbox, the contacts, the notes and the journal: *None*,
  *Reviewer* (reads), *Author* (reads, adds, changes their own), *Editor* (everything). *Custom* is a
  set of rights given on the folder itself: it's shown, stays as it is while nobody chooses another
  level, and is never written;
- copies of the meeting requests, for an editor of the calendar only, as in Outlook;
- the private items.

For the whole mailbox, once somebody receives copies: whether the requests go to the delegates while
the owner only sees them (chosen when the first delegate starts receiving copies), to the delegates
only, or to both.

Someone added is proposed what Outlook proposes: editor of the calendar and the tasks, nothing else,
copies, nothing private.

## What a change goes through
1. The server lists its delegates. Nothing of it is kept once the window closes.
2. The changes are made in the window. Someone is added by a whole address, typed or picked from the
   address book.
3. A summary says who changes, by name and **whole address**, what they'll be able to do in words,
   and, in the warning's colour, that they can write in the owner's name and read their mail. Nothing
   has been written yet.
4. The server is read again. If anything moved since the first reading, nothing is written: the same
   changes are made again on the new list, and the summary is back. Someone added elsewhere meanwhile
   isn't taken off by it.
5. **Only what changed is sent**, one person a request, rights taken before any is given. A refusal is
   then one person's, and the others are done.
6. The server is read once more. What it refused is said person by person, and what it didn't keep
   (a level, the copies, where the requests go) one by one.

**Someone taken off loses their rights first** (every level at *None*), then their place in the list.
Microsoft's pages don't say that `RemoveDelegate` takes the rights in the folders with it, and
gromox's code doesn't: they would have gone on reading the mailbox. The folders' own permissions are
read after, and any right left is said, with the folder. Rights given in other folders
stay, and the summary says so.

## Two servers, no special case
| | Exchange (Microsoft's pages) | grommunio (gromox, from its code) |
|---|---|---|
| Copies of the meeting requests, where they go | kept | taken without a word, not kept |
| An address | any case | its own case |
| Someone who isn't a delegate | `ErrorNotDelegate` | `ErrorDelegateNotFound` |
| Someone unknown | `ErrorDelegateNoUser`, for them | a fault, for the whole request |
| Rights in the folders, once taken off | *supposed* taken | left |

Quatrelle never asks which server it is: it reads again and compares. Addresses go back as the server
wrote them, and each person has a request of their own.

## What is hostile, and what is protected
| | |
|---|---|
| A delegate is a door into the mailbox | None added without the summary and a second click. AI agents have none of these commands, not even to ask for (`docs/mcp.md`) |
| The mailbox watch | Goes on telling of any delegate the user didn't make here. One made here is written in its journal and isn't told; the same one with more on the Inbox than was given here, or back once taken off, is |
| Names come from the server | One line, no control or direction characters, never without the address. An address that isn't one is left out: such a person can be neither changed nor taken off here |
| The answer's size | 50 delegates; past that, or with someone listed twice, the list is shown and can't be changed |
| A level Quatrelle doesn't know | Shown as *Custom*: never as less than it is, never written |

## Commands
`delegates.open`, `delegates.save` (without `confirm`, the summary alone; the list given is the whole
one: someone left out is taken off), `delegates.reread`, `delegates.close`.

## Supposed, to be confirmed
No page says it, and it was tried on a fake server only:
- what an `UpdateDelegate` leaves out (a level, a box) stays as it is. Microsoft's example sends one
  level or one box;
- `UpdateDelegate` with `DeliverMeetingRequests` and no delegate is taken. The page says that setting
  can be changed alone, without showing it;
- `ErrorDelegateMissingConfiguration` means a mailbox that never had a delegate: shown as none, with
  a line saying that someone an administrator let write in the owner's name wouldn't be listed;
- the tasks at *Editor*, the copies ticked and the private items not, for someone new: Microsoft's
  pages give the calendar's default only;
- `AddDelegate` lets the person send on the owner's behalf by itself, as Outlook's page says of
  Outlook.

A security group as a delegate isn't handled by EWS (Microsoft's page): the server answers with an
error, which is said.

Not there: a delegate answering a meeting request for the owner ([gaps.md](gaps.md), n° 9).

## Where it comes from
Microsoft Learn: `GetDelegate`, `AddDelegate`, `UpdateDelegate`, `RemoveDelegate`,
`DelegatePermissions`, `DeliverMeetingRequests`, `ResponseCode`. The code:
`model/src/job/permissions/delegates.rs`, `net/src/exchange/ews_sharing/delegates.rs`,
`engine/src/session/mailboxes/shared_mailboxes/delegates.rs`,
`engine/src/session/security/rulewatch/delegates.rs`, `ui-egui/src/dialogs/mailbox/delegates.rs`; the
fake server's two ways, `net/src/fakes/fake_ews/route/permissions/delegates.rs`.
