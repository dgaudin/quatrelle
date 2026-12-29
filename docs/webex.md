# Webex: your messages, and meetings for an appointment

Quatrelle does two things with Webex, through its public REST API (`https://webexapis.com/v1`), signed
in as the person using it, with one sign-in for both:

- **Messages**: a **Webex** module, beside Teams and NC Talk, reads and writes your spaces and your
  one-to-one conversations (section 8). It is off until you switch it on. Section 9 says what is kept on
  your computer and where it goes, section 10 what no real account has confirmed yet.
- **Meetings**: the **Webex Meeting** button makes a real scheduled meeting on your Webex site for an
  appointment (sections 2 to 6). The invitation carries the title, the times and the time zone of the
  appointment, and the link, meeting number, password and video address Webex answers with; Quatrelle
  never builds a link itself. Webex personal rooms stay, as explicit choices in the button's menu.

Nothing in Quatrelle ships with a Webex registration: Webex's token request needs a client secret
even with PKCE, and a secret must not be built into an application. Each person or organisation
registers an integration of their own (section 1), and types its client id and secret into Options.
Quatrelle is not made, approved or supported by Webex or Cisco.

## 1. Registering the integration (once)

On [developer.webex.com](https://developer.webex.com), signed in with the Webex account you will
use in Quatrelle.

1. **My Webex Apps › Create a New App › Create an Integration**.
   - *Name* and *Icon*: anything; people see them on the consent page.
   - *Redirect URI(s)*: `http://127.0.0.1:53683/`. Webex matches the address exactly, port
     included, so Quatrelle's sign-in listens on this port and no other (File › Options › Webex
     shows the address, with a Copy button).
   - *Scopes*, for the meetings: `meeting:schedules_read`, `meeting:schedules_write` and
     `spark:people_read` (the last one only names the signed-in account in Options).
   - *Scopes*, for the messages besides: `spark:rooms_read`, `spark:messages_read`,
     `spark:messages_write`, `spark:memberships_read` and `spark:kms` (Webex sometimes adds the last
     one by itself). **Never `spark:all`**, which is full access to the account: Quatrelle doesn't ask
     for it. It asks for the messages' scopes only while its messaging is switched on, so an integration
     without them goes on serving the meetings.
2. **Add Integration**. Copy the **Client ID** and the **Client Secret**. The secret is shown once.
3. In Quatrelle, **File › Options › Webex** (a section of its own, after Teams):
   - *Site*: the Webex site, for example `example.webex.com`. Never built in.
   - *Client ID* and *Client secret*. The secret goes to the system keychain when the box is left
     and is never shown again; it is not written to any file or log.
   - **Use Webex messaging**, if you want it (section 8): before signing in, so that one sign-in does
     for all.
   - **Sign in to Webex** (**Allow messaging** once the messaging is on) opens the browser. Approve the
     permissions; Options then shows the account, with Sign out. The refresh token is kept in the keychain too, and the access token
     in memory only.

Quatrelle uses the expiries Webex returns for the access token, but never trusts one beyond a
day: it is renewed at least daily. The refresh token (Webex lets it lapse after about 90 days
unused) is kept until Webex refuses it. A refresh may return a new refresh token, which replaces
the old one. If the sign-in can't be renewed, the window says "Sign in to Webex again", Options
shows the account as signed out, still naming who it was, and **Sign in to Webex** there signs in
again; the Webex Meeting button goes to Options too, and the window keeps its message.

In the browser build the section has the rooms alone: there is no loopback sign-in there, and no
messaging.

## 2. In the appointment window

The **Webex Meeting** button is a menu:

- **New Webex meeting** (a plain click does it): needs a title and a start, else it says so and
  sends nothing. Not signed in, or without a site, it opens Options at the Webex section.
  Otherwise the button shows it is working and Webex makes the meeting at once, as Outlook's
  scheduler does, so that the invitation can be read and edited before it is sent. On the
  answer:
  - the place is set to the meeting link, unless one was typed;
  - the notes gain, in the interface's language, the join link, the meeting number, the password
    and the video address, each as Webex gave it;
  - Join works, as for any meeting link.
- **A room** (the menu lists the rooms by name, then **Add a room…**, which asks for a name and a
  link): what the button used to do for the one personal room. It puts the room's link as the place
  (when the place is empty or holds another room's link), and at the end of the notes a block: the
  line "Join the Webex meeting:", the link and the room's free lines. It sends nothing to Webex.
  Choosing another room replaces that block, found again whatever language the interface was in
  when it was written; lines the user typed stay. Rooms are greyed while the appointment has a
  scheduled Webex meeting, and a scheduled meeting replaces a room's block in turn.
- **Join** and **Webex Meeting** sit side by side in a writable appointment's ribbon.

In the browser build a click adds the room when there is exactly one; there is no scheduled meeting
there (no loopback sign-in), so the menu offers only the rooms.

### The rooms

File › Options › Webex, under "Webex rooms": one row per room with its name (up to 80
characters), its Webex personal room link, its free lines (up to 20, 200 characters each: a PIN, a
dial-in number, whatever guests need) and a × to remove it; the add row sits below. At most 20
rooms; a link can be used by one room only. The single room of earlier versions is carried over as
the first room, with no name, shown as "My personal room". The command is
`calendar.webexRoom {"url", "was"?, "name"?, "details"?, "remove"?}`.

### CONFERENCE (RFC 7986)

A room, or a scheduled meeting, is also written as the event's conference:
`CONFERENCE;VALUE=URI;FEATURE=AUDIO,VIDEO;LABEL=Webex:<link>`. A label that holds `,`, `;` or `:`
is written in double quotes (`LABEL="Webex: Ana"`), as a parameter can't be escaped with a
backslash (RFC 5545 §3.2); its own double quotes and control characters are left out.

- **Read** from every iCalendar: the first web link whose `FEATURE` isn't only phone, chat or feed.
  Its other `CONFERENCE` lines are kept and written back as they came.
- **Written** by CalDAV, local calendars, invitations sent from an IMAP account and `.ics` export.
  Nothing goes to Exchange (EWS) or Microsoft Graph, which have no such field.
- **Join** takes the server's own link, then the conference, then a known meeting link found in the
  place or the notes. The calendar search finds a conference's label and link.
- **Taken out** when the user erases its link from both the place and the notes; a conference
  another application wrote stays.
- `event.create` and `event.update` take `"conference"?: {"url", "label"?} | null`.

No error ever falls back to a room silently. Errors show in the window and change
nothing in the appointment: 401 is retried once with a refreshed token, then "Sign in to Webex
again"; 403 is "Your Webex account can't schedule meetings on this site"; other 4xx and 5xx show
Webex's own message with the status.

## 3. What follows the appointment

The meeting's id is kept on the event, and Quatrelle alone follows it: a change made in another
calendar program or on a phone doesn't reach Webex.

- **Saving a changed appointment** (title, start, end, time zone, repeat) sends a `PATCH` with
  only what changed since the last send. If Webex answers with another link, the old one is
  replaced in the notes and the place, and the guests hear of it. The meeting number, password
  and video address never change this way: they are not sent.
- **Deleting or cancelling the appointment** sends a `DELETE`. A meeting already gone counts as
  deleted.
- **A repeat** is sent as the rule's `RRULE` in `recurrence`; when the repeat is removed,
  `"recurrence": null`. Webex is expected to refuse several days or dates in a monthly or yearly
  rule (this hasn't been tried against a real account); whatever it answers is shown, and nothing
  is converted.
- **One occurrence of a series** is not the series: deleting or moving one sends nothing to
  Webex, because the id is the whole series'.
- **Whose events are followed.** Only an event the user organizes, or a lone appointment with no
  organizer, no guests and no answer of the user's. An event someone else organizes never
  sends anything to Webex, whatever id it carries, so a stranger's invitation can't make the
  user's token delete a meeting. The id is the organizer's. Quatrelle writes it into no invitation it sends or answers (a
  mail invitation carries no `X-QUATRELLE-WEBEX-ID`, and one received is never read for it);
  whether Exchange copies its named property into the meeting request it sends is unverified
  (section 6). Even if it does, a guest is not the organizer, so nothing is followed.
- **Guests.** `sendEmail` is false on create, update and delete when the appointment has guests:
  the calendar server's invitation is the one they get, and Webex mails no second one.

## 4. Where the id lives

| Kept in | As |
|---|---|
| iCalendar (CalDAV, the local cache, `.ics`) | `X-QUATRELLE-WEBEX-ID` |
| Exchange, through EWS | an extended property named `WebexId` in a property set of Quatrelle's own, read with the appointment and written on create and update |
| Microsoft Graph | the same property as a `singleValueExtendedProperties` entry, asked for with each event |

A value that is not a plausible Webex id is dropped when read.

## 5. A meeting made and not kept

- **A window closed without saving** deletes the meeting it made. If the answer to the creation
  is still on its way, the meeting is deleted when it arrives.
- **Quatrelle quitting** with such a window open deletes its meeting too. Closing waits for the
  delete for at most 3 seconds.
- **A crash**, or a delete Webex refuses (signed out, network down), can leave a meeting on the
  site. It is harmless and visible there; delete it by hand.

## 6. What a real account must still confirm of the meetings

The tests run against a fake Webex. **Seen on a real one**, with an organisation's account, on 28 December
2026: the browser sign-in; a meeting made, its link and number in the appointment, on the site at the right
time; the appointment deleted. It showed what the fake didn't: a time is refused unless its offset is its time
zone's (`2026-12-29T00:00:00+01:00` with `Europe/Paris`, never the same instant in UTC); the fake refuses it too
now. Still to be confirmed:

1. **Update:** moving the appointment moves the meeting.
2. That the meeting is gone from the site once its appointment is deleted.
3. A meeting that repeats: `"recurrence"` as it's sent.
4. A time zone at UTC's own offset (London's in winter), whose times are sent with `Z`.
5. Removing a repeat sends `"recurrence": null` and Webex accepts it.
6. An appointment with guests sends no second invitation from Webex.
7. On a real on-premises Exchange, the extended property `WebexId` is stored with the
   appointment and read back after a sync.
8. Whether Exchange copies the `WebexId` named property into the meeting request it sends to
   guests. Quatrelle's own invitations never carry the id, but Exchange may add the property to
   the guest's copy. It is harmless (a guest is not the organizer, so the id is never acted on),
   and only the sentence that the id is not written into an invitation depends on it.

## 7. Checking what Webex allows

`quatrelle-cli webex check` tells what the messaging can do with your own account, without switching it
on: it signs in with your integration, reads, and prints counts, yes or no, HTTP statuses, durations and
the hosts of files and photos. Never a name, an address, a
title, a text, an id or a link: what it prints on the standard output can be sent as it is. What is
for you alone (the sign-in address, the questions) goes to the error output.

It reads only, unless you ask for `--say`. Sixty requests at most, one at a time; if Webex asks to
wait (HTTP 429), it stops and says so.

### Before

The integration of section 1 serves, with the messages' scopes (`spark:messages_write` for `--say` only).
The Redirect URI stays `http://127.0.0.1:53683/`. Whether
new scopes sign out the meetings already signed in isn't documented (the last question asks it); a
separate integration leaves them alone. Name it as you like, but Webex's terms of use refuse "Webex"
or "Cisco" in an application's name: "Quatrelle" is fine.

Leave a space unread that someone else wrote in, and copy its link (in the Webex application, the
space's settings; the web page may not offer it): one of the questions at the end is whether it stayed
unread. Without the link, leave `--space` out, or give the `id` that **List Rooms** shows for the space at
[developer.webex.com](https://developer.webex.com/messaging/docs/api/v1/rooms/list-rooms).

### Running it

```
quatrelle-cli webex check --client <Client ID> --space "webexteams://im?space=…"
```

The Client Secret is asked for and doesn't show as you type; it is never an argument nor a variable,
where other programs could read it. Then the browser opens Webex's page. The tokens stay in memory and
are forgotten at the end, not revoked at Webex; nothing is written to disk or to the keychain, and
Quatrelle's own sign-in for meetings isn't read.

Without `--space`, the most recently active groups are looked into, three at most, for one with a full
page of messages. `--space` also takes the id Webex's API gives a space. A busy space tells more: how
many messages a page can hold shows only where there are more than a thousand.

`--say` goes further, in the space given and in no other: once you typed `yes`, it posts a message,
changes it, answers it, then deletes both. The people there see them. Use a space of your own. Ctrl+C
stops it, the messages deleted first; what couldn't be deleted is said.

### What the lines mean

| Line | What it tells |
|---|---|
| `sign-in: no (the page came back with the error code …)` | Webex's own code, to the letter: `policy_denied` when the organisation blocks the integration. |
| `permissions granted` / `not granted` | What the sign-in got of what was asked. `not said by Webex`: the lines that follow tell. |
| `spaces, the 100 most recently active` | What a chat would ask every few seconds: how long it takes, and whether the order is right. |
| `spaces, all` | Asked by the thousand, five pages at most. |
| `spaces damaged` | Rows Webex itself couldn't read in full (its key server didn't answer). |
| `messages, N asked for: M given (more …)` | The most a page holds: M stays under N though there are more. |
| `messages, the newest first` | Whether a page comes in the order its messages were made. Quatrelle takes a message for deleted when it is missing from the middle of a page: only of a page in that order. |
| `messages looked at` | How many carry each field. |
| `tags of the html of those that mention someone` | The names of the tags and attributes, no value; `?` stands for a word that isn't HTML's or Webex's. |
| `replies` | Whether a reply can answer a reply, and what Webex says of a message that was answered and isn't among those read (HTTP 404: deleted). |
| `members` | What comes with each, and how many are of another organisation. |
| `files`, `a file's head` | The hosts of the files' addresses, and the answer to `HEAD` for one, which downloads nothing. |
| `photos` | The hosts of a few people's photos. None is asked. |
| `lastActivity` | Whether the space, and the hundred, moved while the check read. |
| `headers about a limit` | The rate limit's headers, if any was seen. |
| `message sent`, `changed`, `reply sent`, `deleted` | With `--say`: how soon reading shows each, and whether it moved the space's `lastActivity`. `message sent` and `reply sent` both `read back: after …`, time after time: a space's messages hold the answers too, and are listed at once (section 10, point 13). `not within 8 s`: they are behind, or it isn't in them. |
| `left in the space` | With `--say`: what couldn't be taken back. |

Then three questions only you can answer, in Webex and in Quatrelle: send the answers with the lines.

### When the organisation blocks integrations

An administrator decides which integrations its people may use, in Control Hub (admin.webex.com),
**Management › Apps › Integrations**. By default all are allowed. Allowing one for some people only
takes Pro Pack, an option of the subscription; without it the choice is for all integrations and
everyone. To ask for yours, give its name, its Client ID, its scopes, its Redirect URI, and who needs
it. It acts in the name of the person who signs in: it sees only the spaces they are in, holds no
administrator's right, and can be revoked in the same place.

### What this can't tell

- Whether a reaction, or someone joining, moves `lastActivity`: neither can be made through the API
  with these scopes.
- What becomes of a thread whose first message is deleted, but by the statuses above: `--say` deletes
  its reply first.
- How often Webex can be asked before it says to wait: the check stays far below the limits it
  documents.
- Real time: Webex pushes messages only to a public web address, or through its own software.

## 8. Your messages

### Switching it on

**File › Options › Webex › Use Webex messaging**, then **Allow messaging**: the browser asks for the
messages' permissions with the meetings', in one sign-in. Until it is done, the meetings' sign-in stays
as it was. If your organisation refuses the integration, Options says so with Webex's own code; what to
ask your administrator is in section 7.

The first time, the 30 most recently active spaces are copied, in about two minutes; the others when you
open them. Nothing of it is unread or announced.

### What you can do

- **The list** has your spaces and one-to-one conversations, favourites first, then the most recent;
  **All**, **Unread** and **Favorites** filter it. A line over it says when Webex can't be reached or
  asks to wait, and until when; and what else keeps messages waiting: a sign-in to do again, or a copy that
  can't be written (a disk full), as nothing is sent that couldn't be written down first.
- **A conversation** shows its messages, whom they mention, what they answer (as a quote; Webex has one
  level of answers), its files, and **External** before anyone who isn't proven to be of your
  organisation. Scrolling up asks Webex for older messages.
- **Who is from outside**: Webex says it by a space's members, which Quatrelle reads for the spaces your
  list shows, a few a minute, and asks for again within the hour when Webex doesn't give them. Until then a
  one-to-one conversation says **Not checked** and shows the person's address rather than the name they chose,
  as soon as one of their messages gives it. A group says **External** once someone from outside is known.
  Quatrelle reads 500 members at most: past them, the list of members says that the others weren't checked.
- **Writing**: bold, italic, links, `@` for a member or for everyone in a group, emoji, several files (each
  a message of its own, the text with the last), up to 7,439 bytes of text. ↑ edits your last message.
  Edit and Delete your own; Webex takes ten edits of a message. A message without any look goes exactly as you
  typed it. One with bold, a link or a mention goes as Markdown, which would lose its margins, its blank
  lines and its spaces in a row: spaces that don't break (U+00A0, four for a tab) stand for them, so it looks
  as you typed it. Copied from Quatrelle, they are plain spaces; copied from the Webex application, they stay
  what they are.
- **New conversation** (Ctrl+N) looks someone up in your organisation's directory, or takes a whole
  address. The conversation is made with its first message.
- **Images** shared in the space you have open show in their messages: a click opens one, its name comes
  when the pointer rests on it, and the arrow in its corner saves it. **Files** are fetched when you click, never by themselves: opened, or saved where you choose, 100 MB at
  most. One that could run a program is shown in its folder, not opened. If your organisation's antivirus
  is still at it, Quatrelle waits a minute at most and says so; one it couldn't check asks first.
- **Open in Webex** and **Call in Webex**, for a one-to-one conversation, hand over to the Webex
  application.
- **Notifications** have their card in File › Options › Notifications, and each conversation its bell. A
  message found more than ten minutes after it was written (the computer slept) is counted, not
  announced.
- **A conversation is read** once its last messages are on screen, in the window in front. Scrolled up in
  it, what comes below stays unread and is announced.
- **Without the network**, the copy is there to be read, and what you write waits.

### When a message doesn't go

Nothing is lost, and nothing goes twice, without a word:

- A message is written to the disk before it is sent. Closing Quatrelle in the very moment it is still
  being taken asks first.
- If Webex's answer is lost, or says nothing sure, Quatrelle looks for the message in the space before
  anything else. Not found within a minute, it says **Not confirmed: it may be in Webex**, and you choose
  **Retry** (it is looked for once more first) or **Delete**. It is never sent again by itself, as long as no
  real account has shown that a message a space doesn't list isn't in it (section 10, point 13).
- What isn't sent stays under its conversation, with why. Over the list, Quatrelle names the
  conversations where that is so, and shows what no conversation leads to: the first message of one that
  was never made, or what you wrote in one you are no longer in. Each can be copied whole.
- What waited as Quatrelle closed goes when it starts again, once it was looked for in the space. Written
  a day ago or more (a message, an edit, a deletion, the first message of a conversation), it doesn't: it
  says since when it waits, and you choose. Nor does a message where so much was written since that
  Quatrelle can't tell whether it is there.
- A file that waited as Quatrelle closed is sent only once you say **Retry**.
- One message never holds the others for ever: one that gets nowhere, Webex answering all along, is said
  not to be confirmed, and you choose; the rest goes on.
- A message Quatrelle couldn't take (its disk is full, too many wait already) is held in memory alone.
  Switching the messaging off says how many there are, apart from those its copy keeps: they are lost. If
  Webex no longer allows the messaging when you sign in again, a notice says how many would be lost on
  closing Quatrelle.
- Signing out, or in as someone else, deletes the copy and what waited in it: the first asks and says how
  many messages that is; the second says it as soon as it is known. Nothing one person wrote ever goes in
  another's name.

- **The others see that it came through an integration**: beside your name, Webex shows "via" and the name
  you gave yours at developer.webex.com. That is Webex's doing, for every program but its own.

### What isn't there

- **Webex doesn't tell it**: what you have already read elsewhere, who has read, the reactions. What is
  read is this computer's own.
- **Not yet**: searching the messages, who is available, people's photos, threads in a column,
  forwarding, a reminder on a message, archiving.
- **Not planned**, as it would take more permissions: creating a group, managing its members, teams.
- **Left out**: real time (Webex pushes only to a public web address, or through its own software, so
  Quatrelle asks every few seconds), interactive cards (their text shows, and that they are used in
  Webex), and the web app.

### Agents

An AI agent connected to Quatrelle ([mcp.md](mcp.md)) can't read your Webex messages: no command gives it
their text (a picture of the window, which it can ask for, shows the conversation open in it). What it would send, change, delete, mark or download asks you first, in words: the
conversation, the person with their address, the whole text, the files, and that it notifies everyone or
reaches someone outside your organisation when it does. What can't be named can't be allowed, nor what is
aimed at a conversation whose members aren't known yet: open it once first.

## 9. What Quatrelle keeps, and where it goes

**On your computer**, once the messaging is on:

| What | Where |
|---|---|
| A copy of the messages Quatrelle has read (5,000 at most for a space, the oldest going first), the spaces' titles, their members' names, addresses and organisations, how far you have read, your favourites and mutes, and what you wrote that hasn't gone yet, with the paths of its files | One data file, `webex-<16 letters and digits>.quatrelle`, in the folder of your data files, readable by your user account alone. It isn't encrypted by Quatrelle: your disk's encryption protects it, if you have it. |
| Your Webex id, name, address and organisation; the site; the client ID | Quatrelle's settings |
| The client secret and the sign-in | Your system's keychain, never in a file |
| A file you open | A folder of files handed to other applications, readable by you alone, cleared as Quatrelle closes (one opened a moment before stays until the next time). It isn't write-protected, as Talk's aren't and Teams' are: what you change in it goes with it, so save the file elsewhere to keep it. |
| Logs | Counts, statuses and durations. Never a name, an address, a title or a text. |

**A copy put back from a backup, or taken to another computer**, holds what waited to be sent when it was
made, which may have gone since. Quatrelle doesn't trust it alone: what was written less than a day before
is looked for in its space first, and goes only if it isn't found there; anything older asks you (section
8). A message that went, and that you deleted in Webex since, isn't found and goes again. The copy isn't
sealed either: a program that can write in your files could add a message to it, which would go in your
name.

**What goes out**: requests to `webexapis.com`, and, for a file you fetch, to the address Webex sends
Quatrelle to, without your sign-in when it isn't Webex's API. Nothing goes anywhere else: not to
Quatrelle's authors, not to a statistics service. The images shared in the space you have open are asked of
Webex as they come on screen, as its own application does: PNG, JPEG, GIF and WebP, 10 MB at most each. They
are kept in memory only, until you leave the space, wait when Webex has been asked much already, and one that Webex's antivirus stopped or couldn't look
into isn't shown. No link in a message is followed by itself.

**How it ends**:

- **Switching the messaging off** stops it, and asks whether the copy goes too.
- **Signing out** deletes the copy, your name and address from the settings, and the sign-in from the
  keychain. Webex isn't told to revoke it: the integration can be removed from your Webex account.
- Signing in as someone else deletes the copy of the one before.

What you delete here is deleted on this computer; Webex and your organisation keep messages by their own
rules, and an administrator may read them there. Quatrelle doesn't say that messages are end-to-end
encrypted: it reads them through Webex's API, in clear on your computer.

## 10. What a real account must still confirm of the messages

The messaging is tested against a fake Webex, and was tried once on a real one: two free accounts, on
24 December 2026. **Seen there**: the sign-in with the permissions of section 1 and no full access; spaces
and messages listed the newest first; a new message told within a minute; a mention read and written, and
what is typed (`*`, `_`, `<@all>`) kept as text; answers, edits and deletions; files both ways, by their
names; a first message to an address; signing out, which leaves nothing on the computer. **Seen with an
organisation's account**, on 28 December 2026, reading only: a hundred spaces, listed the most recently active
first; a thousand messages in one page; spaces of dozens of people; no answer about a limit in a check's
requests; a token for 14 days, renewed for 90. Reading through the
API leaves a space unread in the Webex application, and doesn't show you among those who read it.

What is supposed of the real one is written in one place in the code
(`crates/model/src/job/webex/chat/assumed.rs`), to be put right there. Still to be confirmed:

1. Whether adding the messages' scopes to an integration keeps the meetings signed in, and the exact code
   of an administrator's refusal.
2. A space of an organisation with hundreds of people (one of fifty was read).
3. What moves a space's `lastActivity`: a message, an edit, a deletion, someone joining. If it doesn't
   follow messages, new ones are found all the same, later (`docs/sync.md`). And whether a message shows in
   its space as soon as it moves it: `webex check --say` says after how long each does. Quatrelle allows a
   minute.
4. What Webex says at 20 requests a minute.
5. A mention of everyone, in a message's HTML and as it is sent.
6. What an answer to an answer becomes, and a thread whose first message is deleted.
7. What the 7,439 bytes of the longest message count.
8. Files: the redirects, the antivirus' codes, 100 MB sent.
9. The links that open the Webex application, on each system.
10. An eleventh edit; deleting an old message; writing where only moderators do.
11. A first message to an unknown address; whether the refresh token changes each time.
12. That a message sent while the network is cut is there once in the end.
13. That reading a space shows a message within a minute of its being sent, always, and the answers to a
    message as well: `webex check --say` says both (section 7, `message sent` and `reply sent`). Only then
    can a message that isn't found be sent again by itself (`ABSENCE_IS_PROOF`, `false` until then).
