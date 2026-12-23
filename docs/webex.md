# Webex: a scheduled meeting for an appointment

Quatrelle's Webex Meeting button makes a real scheduled meeting on the user's Webex site, through
Webex's public REST API (`https://webexapis.com/v1/meetings`), signed in as the person using it.
The invitation carries the title, the times and the time zone of the appointment, and the link,
meeting number, password and video address Webex answers with; Quatrelle never builds a link
itself. Webex personal rooms stay, as explicit choices in the button's menu (section 2).

Nothing in Quatrelle ships with a Webex registration: Webex's token request needs a client secret
even with PKCE, and a secret must not be built into an application. Each person or organisation
registers an integration of their own (step 1), and types its client id and secret into Options.

## 1. Registering the integration (once)

On [developer.webex.com](https://developer.webex.com), signed in with the Webex account that will
schedule the meetings.

1. **My Webex Apps › Create a New App › Create an Integration**.
   - *Name* and *Icon*: anything; people see them on the consent page.
   - *Redirect URI(s)*: `http://127.0.0.1:53683/`. Webex matches the address exactly, port
     included, so Quatrelle's sign-in listens on this port and no other (File › Options › Webex
     shows the address, with a Copy button).
   - *Scopes*: `meeting:schedules_read`, `meeting:schedules_write` and `spark:people_read`
     (the last one only names the signed-in account in Options). Quatrelle asks for exactly these;
     the check of section 7 asks for others.
2. **Add Integration**. Copy the **Client ID** and the **Client Secret**. The secret is shown once.
3. In Quatrelle, **File › Options › Webex** (a section of its own, after Calendar):
   - *Site*: the Webex site, for example `example.webex.com`. Never built in.
   - *Client ID* and *Client secret*. The secret goes to the system keychain when the box is left
     and is never shown again; it is not written to any file or log.
   - **Sign in to Webex** opens the browser. Approve the permissions; Options then shows the
     account, with Sign out. The refresh token is kept in the keychain too, and the access token
     in memory only.

Quatrelle uses the expiries Webex returns for the access token, but never trusts one beyond a
day: it is renewed at least daily. The refresh token (Webex lets it lapse after about 90 days
unused) is kept until Webex refuses it. A refresh may return a new refresh token, which replaces
the old one. If the sign-in can't be renewed, the window says "Sign in to Webex again", Options
shows the account as signed out, still naming who it was, and **Sign in to Webex** there signs in
again; the Webex Meeting button goes to Options too, and the window keeps its message.

The Options page is not drawn in the browser build: there is no loopback sign-in there.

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

File › Options › Calendar, under "Webex rooms": one row per room with its name (up to 80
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

## 6. What a real account must still confirm

The tests run against a fake Webex only; no real server was called. With an integration
registered, confirm once:

1. The browser sign-in works on port 53683, and Options shows the account.
2. **Create:** New Webex meeting returns a link, number, password and video address, and the
   meeting is on the site with the title, times and time zone.
3. **Update:** moving the appointment moves the meeting.
4. **Delete:** deleting the appointment removes the meeting.
5. Removing a repeat sends `"recurrence": null` and Webex accepts it.
6. An appointment with guests sends no second invitation from Webex.
7. On a real on-premises Exchange, the extended property `WebexId` is stored with the
   appointment and read back after a sync.
8. Whether Exchange copies the `WebexId` named property into the meeting request it sends to
   guests. Quatrelle's own invitations never carry the id, but Exchange may add the property to
   the guest's copy. It is harmless (a guest is not the organizer, so the id is never acted on),
   and only the sentence that the id is not written into an invitation depends on it.

## 7. Checking what Webex allows

Quatrelle doesn't read Webex spaces yet. `quatrelle-cli webex check` tells what a chat could do with
your own account, before one is built: it signs in with your integration, reads, and prints counts,
yes or no, HTTP statuses, durations and the hosts of files and photos. Never a name, an address, a
title, a text, an id or a link: what it prints on the standard output can be sent as it is. What is
for you alone (the sign-in address, the questions) goes to the error output.

It reads only, unless you ask for `--say`. Sixty requests at most, one at a time; if Webex asks to
wait (HTTP 429), it stops and says so.

### Before

The integration of section 1 serves, with more scopes. On developer.webex.com, **My Webex Apps**, open
it and tick, besides those it has: `spark:rooms_read`, `spark:messages_read`, `spark:memberships_read`,
`spark:people_read` and `spark:kms`; and `spark:messages_write` for `--say`. Never `spark:all`, which is
full access to the account. The Redirect URI stays `http://127.0.0.1:53683/`. Whether
new scopes sign out the meetings already signed in isn't documented (the last question asks it); a
separate integration leaves them alone. Name it as you like, but Webex's terms of use refuse "Webex"
or "Cisco" in an application's name: "Quatrelle" is fine.

Leave a space unread that someone else wrote in, and copy its link (in Webex, the space's settings):
one of the questions at the end is whether it stayed unread.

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
| `messages looked at` | How many carry each field. |
| `tags of the html of those that mention someone` | The names of the tags and attributes, no value; `?` stands for a word that isn't HTML's or Webex's. |
| `replies` | Whether a reply can answer a reply, and what Webex says of a message that was answered and isn't among those read (HTTP 404: deleted). |
| `members` | What comes with each, and how many are of another organisation. |
| `files`, `a file's head` | The hosts of the files' addresses, and the answer to `HEAD` for one, which downloads nothing. |
| `photos` | The hosts of a few people's photos. None is asked. |
| `lastActivity` | Whether the space, and the hundred, moved while the check read. |
| `headers about a limit` | The rate limit's headers, if any was seen. |
| `message sent`, `changed`, `reply sent`, `deleted` | With `--say`: how soon reading shows each, and whether it moved the space's `lastActivity`. |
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
