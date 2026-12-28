# Delegates of an Exchange mailbox

File › Info › Account › **Delegates** › *Manage delegates…*, for an account on an organisation's own
Exchange server or on grommunio (EWS). A delegate acts for the mailbox's owner: they have a level in
its folders, may receive copies of the owner's meeting requests, and can send mail in the owner's
name. Outlook has it in File › Info › Account Settings › Delegate Access.

The owner's side comes first on this page, then the delegate's:
[answering a meeting request for someone](#answering-for-someone).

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

## Answering for someone
A delegate who receives copies of the owner's meeting requests finds them in their own Inbox. Opened,
such a request says for whom it was received, by name and **whole address**, above everything that
can be done with it. *Accept*, *Tentative* and *Decline*, each with a message, without one, or without
telling the organizer, answer in that person's name, and the meeting is in **their** calendar.

The card also says how the meeting is there now (accepted, answered maybe, declined, called off), and
how many of *their* meetings it overlaps, when the server says. Nothing of the delegate's own
calendar is shown for it. A request that isn't from the meeting's organizer says who sent it, before
the answers.

### Whom it was received for
The server is asked, as meetings' messages arrive (one request for those that come together) and as
one is opened: `ReceivedRepresenting` when it isn't `ReceivedBy`, as Microsoft tells a delegate's
copy. The message's own header fields are never looked at. The answer is kept with the account's
cache, as it doesn't change. A message in someone's own mailbox, opened beside as a shared one, is
its owner's.

What the user wrote themself isn't asked about: a message of theirs in Sent Items, Drafts or the
Outbox was received by nobody. Nor was the meeting of a shared mailbox's owner "received for" them:
it's their own, with nothing to answer.

Until the server has said so, nothing is answered from the message. When it can't be asked (no
network), only a meeting the server put in the user's own calendar is answered, as their own, which
the card says.

### Where the answer goes
On **the meeting in the other person's calendar**, never on the copy received:
1. the message is read again on the server: it's still for the person shown;
2. their Calendar folder is opened by their address, with the rights they gave
   (`DistinguishedFolderId` with `Mailbox`), and isn't the account's own;
3. the meeting is found in it by its identifier (`PidLidCleanGlobalObjectId`), and is the one the
   message shows: same organizer, same times, no newer version. For one occurrence of a series, that
   occurrence;
4. their answer there is still the one the user was shown;
5. `AcceptItem`, `TentativelyAcceptItem` or `DeclineItem` goes on that item, once;
6. their calendar is read again, and says whether the answer is there.

Any step that fails says why, and nothing is sent: not in their name, and never in the delegate's own
instead. An answer whose reply is lost on the way, or that the server fails on without refusing it, is
looked for in their calendar and never sent again; when it isn't there, the notice says that it isn't
known. One the server **refuses**, though their calendar has it, is never said to be given: the notice
says that their calendar changed, that the organizer may not have been told, and why; and the request
stays. A result that comes late is said all the same.

So the same request received by the owner, by two delegates and in a shared mailbox gets one answer:
the others are told what the calendar has already.

Once answered, the request goes to Deleted Items with the meeting's earlier requests for the same
person (File › Options, as for the user's own). The user's own invitation to the same meeting stays,
and answering that one leaves the other person's. An earlier request nobody was told of (it came
before Quatrelle asked) is asked about then, and goes once the server has said that it's the user's. A
request in their mailbox stays there.

### What isn't done
- **An update** is a request: answered the same way, on the meeting their server has updated.
- **A cancellation**, or a guest's answer, received for someone: said so, and nothing is done. Their
  server changes their calendar, or they do.
- Proposing a new time and forwarding the meeting aren't offered in someone's name.
- A request naming several occurrences of a series without the series is left to Outlook.
- A meeting that isn't in their calendar can't be answered: their server is set not to put requests
  there by itself, or it was declined already.
- AI agents can't answer in someone's name ([mcp.md](mcp.md)).
- **Microsoft 365:** Microsoft Graph says that a request came to a delegate (`isDelegated`), not for
  whom, and documents its `accept` with the permission on the signed-in user's own calendars alone
  (`Calendars.ReadWrite`). The card says so, and nothing is answered from it. A request in a shared
  mailbox, of which Graph says nothing, is answered as the user's own.

### Two servers, no special case
| | Exchange (Microsoft's pages) | grommunio (gromox, from its code) |
|---|---|---|
| Answer on the delegate's copy | refused (`ErrorCalendarIsDelegatedForAccept`…) | taken; as the delegate's own when it doesn't know whose the copy is |
| Answer on the meeting in their calendar | theirs, sent by the delegate on their behalf, or as theirs with the right to send as them | the same |
| No right to write in their name | `ErrorSendAsDenied` | `ErrorSendAsDenied`, before anything changes |
| The meeting put in their calendar as its request arrives | yes, unless it was turned off | yes, unless it was turned off |

### What is hostile, and what is protected
| | |
|---|---|
| Whom a message was received for | The server's word alone. On gromox, a message's `winmail.dat` can fill it (read in its code), so it only chooses whose calendar is looked in: the meeting must be there already, put there when its request reached *them* |
| The name of a real meeting, on a message that shows something else | Refused: another organizer, time or version |
| A real meeting's request with another title or other words, from someone who was invited to it | Not told by the meeting itself: the card says that it isn't from the organizer. One that also passes for the organizer's address is only caught by the check of the sender |
| Someone the user is no delegate of | Their calendar doesn't open: nothing is answered |
| Names from the server | One line, no control or direction characters, never without the address; an address that isn't one is nobody's |
| An answer in someone's name | Its command (`invite.respondFor`) names them by the address shown, and is refused for anyone else |

### Supposed, to be confirmed
Tried on a fake server only:
- that Exchange takes a delegate's `AcceptItem` on the item in the owner's calendar. Microsoft's pages
  say that a delegate with rights on the calendar responds to meeting requests by the item's id, and
  give what the organizer reads; they show no such request, and their error codes speak of "a
  calendar item or meeting request in a delegated scenario". Refused, it's said, and nothing is sent;
- that `ConflictingMeetingCount` of an item in someone's calendar counts that calendar's meetings;
- that Graph's `isDelegated` is true on a delegate's copy only;
- all of gromox's ways, read in its code.

## Where it comes from
Microsoft Learn: `GetDelegate`, `AddDelegate`, `UpdateDelegate`, `RemoveDelegate`,
`DelegatePermissions`, `DeliverMeetingRequests`, `ResponseCode`; for the delegate's side,
`ReceivedRepresenting`, `AcceptItem`, *Access a calendar as a delegate by using EWS in Exchange*,
*Delegate Access in Exchange 2010*, [MS-OXODLGT] 4.2, [MS-OXOCAL] 2.2.1.28, and Graph's `eventMessage`
and `event: accept`. The code:
`model/src/job/permissions/delegates.rs`, `net/src/exchange/ews_sharing/delegates.rs`,
`engine/src/session/mailboxes/shared_mailboxes/delegates.rs`,
`engine/src/session/security/rulewatch/delegates.rs`, `ui-egui/src/dialogs/mailbox/delegates.rs`; the
fake server's two ways, `net/src/fakes/fake_ews/route/permissions/delegates.rs`. Answering for
someone: `model/src/job/permissions/answering.rs`, `net/src/exchange/ews_sharing/answering.rs`,
`engine/src/session/invite/exchange/for_someone.rs`, `ui-egui/src/reading/invite/for_someone.rs`,
and the fake server's `route/permissions/answering.rs`.
