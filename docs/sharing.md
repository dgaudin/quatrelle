# Sharing a calendar or an address book

Calendar › Home › **Share calendar**, People › Home › **Share contacts**, and the permissions of a
calendar, an address book or a task list (`Calendar permissions`, `Address book permissions`,
`Task list permissions`). The window is the same on every server; what it offers is what the
server knows. What's shared is read each time the window opens and forgotten when it closes.

| Server | With whom | Levels | What can be shared |
|---|---|---|---|
| Exchange (EWS) | an address of the organisation | Outlook's ten, or right by right | mail folders, calendars, contacts, tasks |
| Microsoft 365 (Graph) | an address | availability only; with titles and places; everything; editing. A delegate made in Outlook is shown and kept | the account's own calendars |
| Nextcloud, ownCloud (`oc:share`) | people and groups the server finds by a part of their name | reading, editing | calendars, task lists, address books |
| CalendarServer's way (`CS:share`: sabre/dav, Apple's server…) | an address; the person accepts first | reading, editing | calendars, task lists, address books |
| Mail alone, JMAP, POP, this computer | — | — | nothing: the button is greyed and says why |

Microsoft 365 needs nothing more than what accounts already gave: `Calendars.ReadWrite` is what
Microsoft asks for `calendarPermissions`.

## What a share goes through
1. The server lists whom it's shared with now.
2. Someone is chosen: their address typed, or picked among those the server found, each shown with
   their name, what the server calls them in brackets, and their address: `Ana Diaz [ana] <ana@studio.example>`.
   The name is what they chose, and on a Nextcloud the address too: only the bracketed one can't be
   someone else's. A name typed but not picked is nobody. Whoever any search of the window found can
   be added until it closes (the last 2,000 of them).
3. A summary says who gets which level, or loses it. Nothing has been written yet.
4. The server is read again: if anything changed since the first reading, nothing is written. A public
   link made meanwhile stops it too, and is what the window says.
5. **Only what changes is sent**, for the people it's about. Those left alone aren't named, so an
   answer that came in part takes nobody's access away.
6. The server is read once more, and what it didn't do is said (Nextcloud leaves someone it doesn't
   know out without a word). An answer that got lost isn't asked again: that reading settles it.
7. A notice to the person opens as a draft. Nothing is sent.

On Microsoft 365 each person is a request of their own: a refusal midway stops there, and the
window shows how far it went.

A server that lists more than 256 people, or someone it can't name plainly, is shown, and
that share isn't changed here.

A server known not to share isn't offered: Google's, and one that has said so since the program
started (its calendars and its address books each say for themselves).

## A list that is a calendar too
Nextcloud's *Personal* holds appointments and tasks in one collection, and a collection is shared
whole. The window, its summary, and the answer a command gives without `confirm` (`alsoShared`) say
so and name the other side: sharing the list gives the calendar's appointments, sharing the calendar
gives the list's tasks. A list that's read only or someone else's isn't offered.

## Public links
Quatrelle never makes one. When the server says one exists (`CS:publish-url`), the window says so
above the rest: anyone who has it reads the whole calendar. It's removed on the server's page.

## A calendar shared with me
Nextcloud and Microsoft 365 show it at once: it comes with the next sync. A server that waits for an
answer (CalendarServer's way) holds an invitation: Calendar › Home › Open calendar › **Calendars
shared with me…** lists them, with who shares, their whole address, and whether the calendar could be
changed too. Accept, and the calendars are read again; Decline, and the server is told. The server
is asked only when the window is opened, 20 invitations at most; the shared calendar's address is
given back to the server and never opened from here. An invitation listed anywhere else than right in
the server's collection of notifications is counted as unreadable: only a notification is ever
deleted.

A calendar accepted is named with the address it's from, `Work (ana@studio.example)`, numbered when
one of one's own has that name already. That name goes with the answer (`CS:summary`); a server that
doesn't take it lists the calendar under the name its sender gave. Its reminders ring like those of
one's own calendars, and the window says so before the answer.

## Commands
`calendar.share`, `contacts.share`, `folder.permissions`, `folder.findPeople`,
`folder.setPermissions`, `calendar.invitations`, `calendar.answerInvitation`. An AI agent asks before
each of them. Without `confirm`, the first two and `folder.setPermissions` give the summary and write
nothing.

## Where it comes from
- Microsoft Graph: [calendarPermission](https://learn.microsoft.com/en-us/graph/api/resources/calendarpermission),
  [sharing or delegating a calendar](https://learn.microsoft.com/en-us/graph/outlook-share-or-delegate-calendar).
- Nextcloud: [its own properties](https://github.com/nextcloud/calendar/wiki/Nextcloud-specific-properties);
  people are looked for with RFC 3744's `principal-property-search`.
- CalendarServer: `caldav-sharing.txt` (calendarserver.org), §4, §5.2 to §5.4.

The code: `model/src/job/permissions/` (levels, what changes), `net/src/protocols/dav/sharing.rs` and
`sharing/invitations.rs`, `net/src/exchange/graph_pim/sharing.rs`,
`net/src/worker/changes/permissions/` (read, write once, read again),
`engine/src/session/mailboxes/shared_mailboxes/` and `ui-egui/src/dialogs/folders/permissions/`.
Tried on fake servers only; what a real one must confirm is in [gaps.md](gaps.md).
