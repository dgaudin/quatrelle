# Nextcloud Talk: meetings and conversations

This page has two parts: a Talk meeting made for an appointment (sections 1 to 7), and Talk's
conversations read and written in Quatrelle's own module (section 8).

Quatrelle's Talk Meeting button makes a real Talk conversation on the user's own Nextcloud server,
through Nextcloud's public OCS API, signed in as the person using it. The conversation is public:
guests join with its link. The link goes into the appointment's place and notes, and the
invitation then leaves by the calendar of the appointment's account, as for any meeting. Quatrelle
never builds a link from a guess: it is made from the address the user typed and the token Talk
answers with.

Nothing in Quatrelle ships with a Nextcloud address. The server is a setting of each mail account
(section 1); the same sign-in will serve other Nextcloud features later. The button and its
settings are not in the browser build, which only speaks JMAP.

## 1. Setting the server and signing in

**File › Info**, with the account chosen, has a **Nextcloud** section.

- *Server address*: the address of the server, for example `https://cloud.example.org` or
  `https://example.org/nextcloud`. It must start with `https://`; an address that doesn't, or
  that holds a user name or password, is refused, and the refusal never repeats what was typed.
  Once it is saved Quatrelle asks the server whether it is installed (and not in maintenance), and
  after sign-in what it offers: an address that isn't a Nextcloud server stays saved, and the
  section says what that check found. Nothing is asked before an address is typed, and none is
  looked for by itself.
- **Sign in** opens the system browser on Nextcloud's own sign-in page (Login Flow v2), so that
  whatever the server asks (an organization's single sign-on, a second step) is done there. The
  section says "Waiting for the browser…" with **Cancel**; Quatrelle waits up to 20 minutes. When
  Nextcloud answers, the section says "Signed in as" the login Nextcloud gave. The page, its
  answer and the server named in it must all be on the address's own server, or nothing is kept.
  A connection that fails while Quatrelle waits is tried again, up to five times in a row; the
  sixth ends the wait. A sign-in that ends after the account's server was changed or removed keeps nothing, and
  its app password is revoked on the server it was made on.
- **Another way: user name and password…** opens a small window for servers where the browser
  route isn't possible. The password typed is exchanged at once for an app password and then
  forgotten; it goes nowhere else. The window says that this skips the organization's sign-in page
  and its second step, so an app password made in Nextcloud's security settings is better than the
  user's own password. When the server says that what was typed is already an app password,
  Quatrelle keeps it only once it has signed in with it; the same answer from a proxy or a
  firewall in front of the server keeps nothing. A user name or password the server refuses is
  said as such, with the ways through two-step verification: **Sign in**, or an app password.
- **Sign out** revokes the app password on the server and clears it from Quatrelle. If the server
  refuses the revocation, the local copy is still cleared and the section says so. Until the
  sign-out has finished, signing in again is refused with the reason.
- Signed in, but the server no longer takes the sign-in (the app password revoked there): the
  section offers **Sign in** beside **Sign out**. A new sign-in replaces the app password, and the
  one before is revoked on the server; one Quatrelle received but couldn't keep (the sign-in was
  cancelled as it ended, or the keychain refused it) is revoked too.

**Signing in with the organization's account.** An account that signs in to its mail through
OpenID Connect (an identity provider such as Keycloak) needs no separate Nextcloud sign-in: once a
server address is saved, Quatrelle first offers the account's own access token to Nextcloud, as an
`Authorization: Bearer` header, and when Nextcloud takes it the section says "Signed in with your
organization's sign-in as" the user it knows, with no button. The token goes only to the account's
Nextcloud address over `https`, and only if that server is on the account's own site or one the
account trusts; otherwise Quatrelle asks, naming the Nextcloud server, before the sign-in goes
there, and "Don't allow" is the default answer. Quatrelle asks for no other token for Nextcloud: it
is the account's one. Two settings are needed on the server: the provider is registered in the
`user_oidc` app with bearer-token checking on (`--check-bearer=1`), and the token's audience must include the Nextcloud client of the identity provider. If Nextcloud refuses the
token, Quatrelle falls back to the app password, tried once per start of the program or per
sign-in, never in a loop; a request carries one credential, never both. **Sign out** revokes the
app password only, and never sends the token.

What Quatrelle keeps is the app password, in the system keychain under the account and the
server's origin (never in a file or a log, and never the typed password), and the login name in
the account's settings. Each server's app password is kept apart: signing out of one server, or
undoing a sign-in made there, never reads or forgets another server's. Removing the account signs
out of its server first. A server without Talk is said so, in the section and on the button.

The same sign-in lets a message attach files of the user's Nextcloud, as links or copies, and send
a file too big for a message as a link: see [Nextcloud files](nextcloud-files.md).

## 2. In the appointment window

The **Talk Meeting** button sits in a writable appointment's ribbon beside **Join** and the Teams
and Webex buttons. It shows once an account has a server.

- A plain click, or **New Talk meeting** in its menu: needs a title and a start, else it says so
  and sends nothing. Not signed in, it opens File › Info at the Nextcloud section. Otherwise the
  window says "Creating the Talk meeting…" under its ribbon while Talk makes a public conversation
  named after the title (cut at 255 characters). At most 16 meetings are asked for at once. On the
  answer:
  - the place is set to the meeting link, unless one was typed;
  - the notes gain, in the interface's language, the line "Join the Talk meeting:" and the link;
  - Join works, as for any meeting link.
- The server used is the appointment's account's; if that account has none and there is just one
  elsewhere, that one; if there are several, the menu offers **New Talk meeting on** each account.
  When two accounts have the same server, the one signed in to it makes and follows the meeting,
  and a meeting is deleted by the account that made it.
- **Remove the Talk meeting** takes the block out of the notes, and the place if it is the link.
  The conversation is deleted when the appointment is saved, at once if it was made in this window
  and never saved. It is the only way a meeting is deleted: erasing its line and link from the
  notes and the place by hand (or notes cut at their length limit) keeps the meeting with the
  appointment.
- The button is greyed, with the reason, when the server has no Talk, when the appointment
  already has its Talk meeting, when it already has a Teams meeting, a Webex meeting or a Webex
  room (and those buttons are greyed by Talk in turn), or when the appointment isn't one the user
  organizes.

Errors show in the window and change nothing in the appointment: "Sign in to Nextcloud again" when
the server refuses the sign-in, "Talk isn't installed on this Nextcloud server", or "Nextcloud
answered {status}: {message}" with the server's own words. A Talk failure never stops the
appointment from being saved.

### Event conversations

When the server offers it, an appointment that doesn't repeat gets an *event* conversation, tied to
its start and end: it appears among Talk's upcoming events, and Talk deletes it by itself some time
after the end if nobody used it. A repeating appointment, or a server without that feature, gets an
ordinary conversation. Quatrelle decides from what the server says it can do, never from its
version number.

## 3. What follows the appointment

The meeting's link is kept on the event, and Quatrelle alone follows it: a change made in another
calendar program or on a phone doesn't reach Talk.

- **A changed title** renames the conversation. An event conversation can't be renamed, so
  Quatrelle first detaches it from its dates (it then stays until Quatrelle deletes it).
- **Changed times, or a repeat added**, detach an event conversation too, since the end Talk keeps
  would be wrong.
- **Deleting or cancelling the appointment** deletes the conversation. One already gone counts as
  deleted.
- **One occurrence of a series** is not the series: deleting or moving one sends nothing to Talk.
- **Whose events are followed.** Only an event the user organizes, or a lone appointment with no
  organizer, no guests and no answer of the user's, and whose kept link is on one of the user's own
  Nextcloud servers. Another person's invitation, or a link that points elsewhere, never makes
  Quatrelle call Nextcloud, whatever the event carries. Changing or removing an account's server
  stops the following of links that are no longer on it; Join still works.
- **A link from elsewhere is never kept**: an appointment read from an `.ics` file opened or
  imported, copied to another calendar, attached to a message, or from a calendar subscribed to
  carries no Talk meeting, whatever its file said.
- **A window closed without saving** deletes the conversation it made, and so does quitting
  Quatrelle with such a window open (the quit waits at most 3 seconds). A crash, or a delete the
  server refuses, can leave a conversation on the server; it is visible in Talk and can be deleted
  there.

## 4. Where the link lives

| Kept in | As |
|---|---|
| iCalendar (the local cache, `.ics`) | `X-QUATRELLE-TALK-LINK` |
| Exchange, through EWS | an extended property named `TalkLink` in a property set of Quatrelle's own |
| Microsoft Graph | the same property as a `singleValueExtendedProperties` entry |

The whole link is kept, to know which server to act on. When it is read it must be an `https`
address ending in `/call/<token>` (with or without `index.php`), with a token of the shape Talk
uses and a bounded length; anything else is dropped. The link is never written into an invitation
Quatrelle sends or answers, and never read from one it receives. Removing the meeting takes the
property off the server's copy too (EWS deletes it; Graph writes it empty, read back as none).

## 5. Commands

`nextcloud.settings`, `nextcloud.signIn`, `nextcloud.cancelSignIn`, `nextcloud.signInPassword`,
`nextcloud.signOut`, `talk.createMeeting`, `talk.updateMeeting` and `talk.deleteMeeting`; `event.create` and
`event.update` take `"talkLink"?: string`, which is only the appointment's own meeting or one
`talk.createMeeting` made in this run: any other link is refused. All but `nextcloud.cancelSignIn` are asked about before an AI agent runs
them, and `nextcloud.signInPassword` is not available to agents at all: a password is typed by the
user, in the window. At most 16 meetings are asked for at once, and 64 updates on their way.

## 6. Server settings an administrator may need

- **Talk** (the *spreed* app) must be installed, with conversations of API version 4; public
  conversations must be allowed.
- Signing in by the browser needs Nextcloud's Login Flow v2, and the server must name itself with
  the same address as the one typed in Quatrelle (behind a proxy, set `overwrite.cli.url` and the
  trusted proxies so it does).
- Creating app passwords must not be forbidden for the user. A server that enforces two-factor
  authentication only takes the browser sign-in, or an app password typed in the other window.
- Single sign-in through an identity provider is done by the browser page, not by Quatrelle.

## 7. What a real server must still confirm

The tests run against a fake Nextcloud only. By hand, on a real one whose Talk has threads, points 9 to
14, 16 and 17 were found to work as they are used day to day; left of them are the numbering of files
sent together, a share that forbids the download, a setting the administrator imposes, a photo that
changes, and conversations of another server. With a server that has Talk, confirm once:

1. **Sign in** by the browser works, the section names the login, and **Sign out** revokes the
   app password in the user's security settings.
2. The typed user name and password route gives an app password, and a second-factor account is
   refused with "Nextcloud refused this user name or password. If your account has two-step
   verification, use Sign in, or an app password from Nextcloud's security settings"; an app
   password typed there is kept once it signs in.
3. **Create:** the button makes a public conversation named after the title, and its link opens
   in the browser; an event conversation appears in Talk's upcoming events.
4. **Rename and move:** a new title renames the conversation; new times detach it and it stays.
5. **Delete:** deleting the appointment, and closing the window unsaved, remove the conversation.
6. A server without Talk, or one in maintenance, is said so in words.
7. On a real on-premises Exchange, the extended property `TalkLink` is stored with the
   appointment and read back after a sync.
8. A server on a sub-path (`https://example.org/nextcloud`) and one without address rewriting
   build working links.
9. **Who has read:** the picture, or "Read by everyone", comes under the right message as the other
   people read, and nothing does once either side stops sharing their reading in Talk's settings.
10. **Several files:** three files with a text arrive once each, in order, the text with the last,
    in the conversation's own folder; Talk's own apps show them together (the first is numbered
    001). A conversation of another server takes them too.
11. **Send without notifying:** nobody's phone rings for a text, a file or a voice message sent so.
12. **Scheduled messages:** one goes at its time, or how late; what the list says of it then; one
    changed and one deleted here are so in Talk.
13. **Files and links:** the kinds are those Talk shows, polls among them or not, and a file whose
    share forbids the download has no **Save as…**.
14. **Settings:** each is changed in Talk as here; a password is taken off; what the administrator
    imposes comes back with the refusal.
15. **Open conversations:** once joined, the user is still a participant after Quatrelle has ended
    the session, and is notified of what is written; a password is asked for where there is one.
16. **Pictures:** an emoji chosen in Talk is drawn in the list, and a colleague's new photo comes,
    at the latest a day after.
17. **Threads:** one started here, by a text and by a file, is one thread in Talk, with its title;
    replies of each kind go in it; one started in Talk leaves the conversation here within seconds,
    its replies with it; a plain answer that quotes a message stays in the conversation; the bell here
    and Talk's agree; the notification of a reply opens its thread. In a conversation of another
    server too.

## 8. Conversations: the Talk module

With an account signed in to a Nextcloud server whose Talk can chat (section 1), the **Talk**
module appears beside Mail and Calendar. It lists the user's conversations from every such
account, newest first, and shows the open one with its messages and a box to write in, in the same
screen Teams' chats use. A server whose Talk is too old to chat is said so in words, and the module
stays closed for it. The module is not in the browser build.

### Who is in a conversation

- **Accounts**: other Nextcloud users, with their names.
- **Guests**: people who joined a public conversation by its link. A guest is always marked as
  one beside the name they gave, whatever that name is.
- **Users of other servers (federated)**: shown with their server after the name. A conversation
  of another server is listed once the user has accepted its invitation: invitations wait at the
  top of the list with **Accept** and **Decline**.
- **Apps and bots** are marked as such; deleted users are shown as deleted.

A public conversation has a link, which its guests come in by. It is built from the address the user
typed and the token Talk answered with, never from a guess, and **Copy the link** and **Join the
call** are in the conversation's bar. Calls are joined in the browser; they are not held inside
Quatrelle.

### Writing to colleagues, and starting a group

**New conversation**, at the head of the list and on the ribbon, or Ctrl+N in Talk, opens a pane
where the conversation is written, in the place of the one open. **New conversation with a
customer**, under its arrow, makes a public conversation instead
([below](#a-conversation-started-from-a-mail)).

- **To:** holds the people picked. A name or an address typed is looked up, after a short pause, in
  the directory of the user's Nextcloud: its accounts and, where the server lets them be invited,
  its groups and teams, e-mail addresses and people of other servers. What each is (**Group**,
  **Team**, **E-mail**, **Other server**) stands before its name, and only what the directory gave
  can be picked: 20 at most. With several accounts signed in to a server, **With the account** says
  whose directory it is; changing it lets go of the people picked.
- **One person**: the conversation of two. If there is one already it opens, and the message goes
  to it.
- **Several people, a group or a team**: a group conversation, with a **Group name (optional)**;
  without one it takes the names of its people. Everyone in a group or a team joins, and people
  added to it later may too. The server sends an e-mail address an invitation, and guests may then
  join with the link. Some servers only let their users write to one person at a time: the pane
  says so.
- **Enter creates the conversation and sends the first message**, its text alone; files are shared
  once it is open. Nothing is made before, and it needs the network. Whoever the server didn't add
  is named, with why; when no one could be added the message isn't sent, and waits in the
  conversation's box.
- **When Talk doesn't answer**, the group may have been created all the same. The pane says to look
  at the list first, and Quatrelle never asks a second time by itself.
- Esc sets the pane aside and **New conversation** brings it back as it was; **Cancel** lets it go.

### The people of a conversation

**Participants**, in the conversation's bar, lists who is there. In a group or a public conversation
of the user's own server, **Manage people…** (at the foot of that list, in the conversation's menu
and on the ribbon) opens a window with everyone and their role: owners, moderators, the others by
name, then groups and teams; the first 1,000.

A moderator can:

- **add people**, found as in a new conversation, 20 at a time. Those the server refuses stay in the
  field, with why; when inviting an e-mail address has opened the conversation to guests, the window
  says so;
- **make a moderator** of an account or a guest, or **take back moderator rights**, from the ⋯ of
  their row;
- **remove** someone, asked first with their name and the conversation's. Removing a group or a team
  takes out the people who are here only through it.

An owner can't be removed or changed from here, and the user's own way out is **Leave**. Anyone else
sees the list alone, or, where the server keeps it for the moderators, a line that says so. The list
is always the server's, read again after each change.

No one can be added to a conversation of two: **Add people…**, at the foot of its participants,
starts a new group with that person, and the conversation stays as it is. The people of a
conversation of another server are changed there.

### A conversation started from a mail

- **New conversation with a customer**, in the module, makes a public conversation with the name
  the user gives and opens a new mail with its link in it.
- **Reply by Talk**, on a mail received (beside Reply on the ribbon and in the mail's menu), makes
  a conversation named after the mail's subject (reply prefixes taken off, cut to Talk's longest
  name) and opens the reply with the link at its top.
- **Send the link by mail**, in a conversation's bar, opens a new mail with its link.

The link comes after a short sentence the user can change. Nothing is sent by itself: the mail
opens written, for the user to read and send.

### Threads

On a server whose Talk has threads (22 and later), a discussion can be kept apart from the rest: a
message with a title, and what answers it. The conversation shows that first message alone, with
its title, how many replies it has, when the last came, and **New replies** when there are some the
user hasn't seen. The replies are read in the thread.

- **Seeing them.** **Threads**, in the conversation's bar and menu, lists those of the conversation,
  the most recently active first. Over the messages, a band names those with new replies. In the list
  of conversations, the threads' icon comes before a last message written in one.
- **Opening one.** A click on the line under its first message, in the band or in a list opens it
  beside the conversation, in a column whose width is kept, or in the messages' place in a narrow
  window. What leads to a reply (a quote, a search, a notification) opens its thread at that reply.
  The cross, the arrow or Esc closes it. What was shared and the threads take the same column, one at
  a time.
- **Replying.** The thread has its own box and its own draft. A text, files, a voice message, a poll
  and a message sent later go in it, as in a conversation. **Reply** on its first message opens it.
  Another thread opened, or this one closed, stops a recording, which waits in its thread.
- **Starting one.** **Start a thread…**, under the paperclip, asks for a title (200 characters at
  most), then for its first message: a text, or one file without a text. It can't be started later,
  nor, with a text, without notifying. A message already sent can't be made into a thread: Talk has
  no way to.
- **Renaming one.** **Rename the thread…**, under its ⋯, is for its author and the moderators, and is
  for everyone. Talk can neither delete nor lock a thread.
- **Following one.** The bell of a thread has every reply announced; a second click leaves it to the
  conversation's setting again, and the arrow beside it has the other levels. **Followed threads**, at
  the head of the list, has those of every conversation, as the server lists them. It is read again
  when it is opened and when a thread's bell is changed here, else every five minutes.

**New replies are known on this computer alone.** Talk has one read mark for a conversation and all
its threads, so the count of unread messages includes the replies, here as on the phone, and goes once
the conversation is read. Quatrelle therefore remembers how far each thread was seen here: "New
replies" stays until that thread is on screen, or until **Mark as read** on the conversation. Another
device knows nothing of it. A thread met for the first time counts as seen as far as the conversation
was read.

**Without the network**, a thread shows the replies kept on this computer, and says so. A text written
in one, or that starts one, waits in the outbox; renaming, following, files, voice messages and polls
are refused. A page of old replies read from the server is shown and not kept.

**When a thread is gone from the server**, it closes, and the conversation, which stays, says so. The
replies kept on this computer are messages of the conversation again. What was written for it never
goes in the conversation by itself, and is found there: a message "Not sent", under the name of its
thread, to be sent again, copied or deleted; what was being written in its box, as soon as the
conversation's own is empty; a voice message, which can be listened to, sent to the conversation or
let go.

**A message that isn't sent** though it waited to be, in a thread that isn't open or a conversation that
isn't on screen, is said by a notice that names both. It is in the thread while that one is open, else
in the conversation.

**On a server without threads**, none of this is there, nothing is asked, and every message is in the
conversation. So is a reply whose thread Quatrelle doesn't know yet, until the server lists it.

### Polls

Where the server's Talk has polls, the paperclip of a group or a public conversation offers
**Create a poll…**: a question, 2 to 20 answers, **Anonymous poll** (nobody sees who voted for what)
and **Several answers allowed**. Talk has none in a conversation of two or in the note to self, and
none is made or voted in where the user can't write.

- **Voting.** A poll is a card in the conversation: choose, then **Vote**. The vote can be changed
  or taken back until the poll ends.
- **Results.** The counts come once the user has voted, and who voted for what once the poll has
  ended; an anonymous poll gives its counts at the end and never a name. The server decides: the
  card shows what it sends. Percentages are of the people who voted, so with several answers allowed
  they can add up to more than 100. The names are under each answer, as many as fit on a line and
  the others counted, the user first; **Who voted** opens the whole list, answer by answer. Without
  names, nothing is said of them.
- **Ending.** Its author or a moderator can end a poll, asked first: for everyone, for good.
- **Notifying.** The server makes no poll without notifying: in a conversation where what is sent
  notifies no one, the paperclip's menu and the poll's window say that a poll does all the same.
- **Online only.** A poll or a vote never waits in the outbox, where it could go once the poll has
  ended. When the answer to a new poll is lost, the window says it may have been created, and
  Quatrelle doesn't make it again by itself.
- **Very long polls.** One of more than 100 answers is shown cut, and voted in from Talk: a vote
  from here would take the place of a choice that isn't shown.
  A poll with thousands of named votes is shown cut the same way.

### Voice messages

**Recording.** The microphone's button, beside the paperclip, records; the recording takes the place
of the box, with a red mark, how long it is and how loud. **Stop** ends it, and **Discard** (or Esc)
lets it go, asked first when it is longer than 5 seconds. The microphone opens on that button alone:
no command, shortcut or option opens it, so an AI agent can't. It closes on Stop or Discard, after
**10 minutes**, and at once when:

- the user goes to another conversation, another module or the File page;
- the window is minimized, put away, closed, or covered (where the system says so);
- a call rings;
- the computer went to sleep: nothing it hears once awake is recorded;
- the recording is no longer on screen, for any other reason.

Some systems (Windows, and Linux under X11) don't tell a program that the screen was locked, or that
another desktop is shown. So it closes too once Quatrelle's window hasn't had the keyboard for **one
minute**.

What was recorded until then is kept in its conversation, with why it stopped.

**A muted microphone** gives silence rather than an error. The recording's bar says so while it
records, and no longer once something is heard: at once where the sound server says that the
microphone is muted (PulseAudio and PipeWire, asked again while the silence lasts), else after three
seconds of perfect silence, as some microphones take two to wake. The recording goes on: turn the
microphone on and speak. Stopped with nothing but silence in it, it is deleted, and why stays under
the box.

**Listening back, then sending.** Stopping sends nothing: the recording can be listened to, then
sent with **Send**, or discarded. It doesn't wait in the outbox: one that couldn't be sent stays
over the box, with why and **Send again**. If the answer was lost, or the account was signed out or
stopped while it went, Quatrelle looks for the message in the conversation before sending it again:
one that arrived after all isn't sent twice. Closing Quatrelle while one is on its way, or while one
recorded wasn't sent, asks first, and says in which conversation it is: **Close anyway** deletes it.

**Where the recording goes.** It is a WAV file (16 kHz, mono; about 2 MB a minute), one of the kinds
Talk takes as a voice message.

- *On this computer*, it is readable by the user alone, in `quatrelle/voice` under
  `$XDG_RUNTIME_DIR`, or the cache folder without it (Linux and FreeBSD), or in `quatrelle-voice`
  in the user's temporary folder (Windows), in a folder of the running Quatrelle's own. It stays
  there only for as long as Quatrelle shows it: it is deleted as soon as the server has the message,
  when it is discarded, and when Quatrelle closes. One left by a Quatrelle that was stopped without
  closing (a crash, the power cut) is deleted at the next start; those of another Quatrelle still
  open are left alone.
- *On the server*, it is put among the user's own files, in the folder Talk names for attachments,
  as `Voice message <date> <time>.wav`, and shared with the conversation. It stays there, as any
  file shared does.

**Listening.** A voice message, and any other sound shared in a conversation, has a player: play and
pause, a line to move along, the speed (1×, 1.5× or 2×; the voice gets higher with it) and, under
⋯, **Open**, **Save as…** and **Open in browser**. With the keyboard, Space plays or pauses, ← and →
move by 5 seconds. Nothing is fetched before the click, so how long a sound is isn't known until
then; it comes from the user's own Nextcloud, into memory and never onto the disk. It stops when the
user leaves the conversation, records, or is called.

**Formats.** WAV, MP3 and AAC-LC in MP4 are played, up to 25 MiB and two hours. The last is what
phones record, often under a name in `.mp3`: Quatrelle goes by the file's first bytes, not by its
name. Another kind (Opus, WebM, HE-AAC) can't be played here: the player says so, with the ways to
open or save it.
A build with `--no-default-features` (package `quatrelle`) leaves the AAC decoder out.

**What it takes.** A server whose Talk takes voice messages; on Linux and FreeBSD, a sound server
that speaks PulseAudio's protocol (PipeWire with `pipewire-pulse`, or PulseAudio). With no
microphone, or one the system keeps from Quatrelle, the button says why. On macOS there is no sound
yet: neither the button nor the player is shown, and a sound opens with another app.

**The Flatpak package's access to sound.** Flatpak shuts an app in, and lets it out by permissions.
Quatrelle's package asks for sound (`--socket=pulseaudio`), and Flatpak has no smaller permission
for it. What it gives, whether voice messages are used or not:

- the speakers **and the microphone**, at any time, without the system asking the user;
- what the computer plays, another app's call included, and the other apps' streams;
- the sound devices themselves (`/dev/snd`).

Quatrelle opens the microphone only as said above, and never records what the speakers play. That is
how Quatrelle behaves, not a limit the sandbox sets: a flaw in it could be used to listen. Without
voice messages the permission serves nothing else, and it can be taken away:

```bash
flatpak override --user --nosocket=pulseaudio ai.storyteller.quatrelle
```

It counts from the next start: the microphone's button and the player then say that no sound server
answers, and the rest of Quatrelle is unchanged. `--socket=pulseaudio` in the same command gives it
back. The other packages (`.deb`, `.rpm`, the archives, Windows) aren't shut in: there Quatrelle has
the sound of any program the user runs, by the system's own privacy settings.

### Files, both ways

**Sending.** Files are chosen with the paperclip, dropped on the conversation, or copied in the
system's file manager and pasted (Ctrl+V); a picture copied is pasted the same way. They wait over
the box, 10 at most, each of 1 byte to 100 MiB: nothing goes before Enter. What is written goes with
them, on the last one. Ctrl+Shift+V pastes the text alone. A message being changed, a private reply
and a new conversation take no file.

- **All are put on the server first, then shared one after the other**, each as a message of its
  own. A file that can't be read or is refused doesn't keep the others back; a cut network or a
  lost sign-in stops there, and a full server shares what it took.
- **What didn't go comes back in the box**, with the text if it didn't go either, and why. Sent
  again, each file is first looked for in the conversation, so it isn't shared twice. A share whose
  answer was lost is looked for as well, and never asked again by itself. A file that went without
  Quatrelle having been able to say so (its account stopped as it went), then added anew, may be the
  same share or a second one that is wanted: it isn't shared, it comes back in the box said to be in
  the conversation already, and sent once more it is shared a second time.
- **Where they are put.** Where the server keeps a folder for each conversation, they wait there
  under a name made at random, which the others don't see, until Talk moves them to their place.
  Everywhere else, and in a conversation of another server, they go in the folder Talk names for
  attachments, each shared from there. A server that announces the first way and then doesn't have
  it is served the second.
- **Closing Quatrelle** while files are on their way asks first. Files on their way can't be
  called back.

**Receiving.** A file shared in a conversation opens with the system's app or is saved where the
user says; one whose share asks that it not be saved is only opened. It is fetched from the user's
own Nextcloud over WebDAV, never from a link in the message, and a file that isn't on the user's
server is only opened by its link, in the browser, on a click. At most 512 MiB come down; four
transfers run at once, off the conversation's own thread. Names are made safe before anything is
written, files are readable by the user alone, and a name that could run code is never opened: its
folder is shown. A conversation on another server takes and gives files only where Talk allows it.

The user's files are named, on the server, by the user's own id, which an identity provider may
have chosen differently from the login. Quatrelle reads it from the server after signing in, and
uses the login until it has.

### Without notifying, and later

The clock beside the emoji button has both.

- **Send without notifying** is the conversation's, for texts, files, voice messages and scheduled
  messages, until it is taken back or Quatrelle closes. A line over the box says so all that time.
  A poll has no such choice. Where the server can't keep a file silent, neither files nor voice
  messages are offered meanwhile.
- **Send later** takes a time, at most a year ahead; Enter then schedules the message, and the next
  one goes at once again. Its text alone goes: Talk sends no file later.

**The server sends a scheduled message**, not Quatrelle, which can be closed. It does so when its
own tasks run, so sometimes a few minutes late. A line under the conversation's bar says how many
wait; **Show** opens them, each with its time, the thread it goes in when there is one, **Change…**
(its text and its time) and **Delete**. There is no "send now": Talk has none, and deleting one to send
it again could send it twice.

- **"The server says this one wasn't sent: look at the conversation first."** Talk can say so of a
  message that did go. Quatrelle shows what it says and sends nothing again.
- **When Talk's answer is lost**, the list is read to know whether the message is in it. If that
  doesn't tell, Quatrelle says it may have been scheduled, and the text comes back in the box. Asked
  for again, it is looked for first.

### Files and links of a conversation

**Files and links**, in the conversation's bar and menu, opens a column beside the messages (in
their place in a narrow window, but never over a recording): pictures and videos, files, links,
voice messages, sounds, recordings of calls, places, cards, polls and the rest. The newest of each
come first; **Show all** has one kind, a page of 100 at a time, up to 1,000 messages in all. They
open, play and are saved as in the conversation, and **Go to the message**, under ⋯, shows where one
was shared. Nothing of it is kept on this computer.

### The settings of a conversation

**Conversation settings…**, in the conversation's menu and on the ribbon, is for its moderators. A
change is made at the click and shown once the server has agreed; a refusal is said under its line.

| Setting | Which conversations | What can keep it as it is |
|---|---|---|
| Messages expire after (1 or 8 hours, 1 day, 1 or 4 weeks, never) | groups, public ones, those of two, the note to self | the administrator |
| Name, description | groups, public ones, the note to self | a calendar event the conversation is for |
| Guests can join with the link | groups, public ones | a protected conversation |
| Password | public ones | the server can want one: it can't be taken off then |
| Open to: its participants, or the users of the server | groups, public ones | the administrator; a protected conversation, or one for announcements |
| Read-only | groups, public ones | |
| Waiting room, until a time or until it is taken off | groups, public ones | |
| Who can write @all: everyone, or the moderators | groups, public ones | the administrator |

- A breakout room has neither guests nor waiting room of its own. A conversation of another server
  has none of these settings here.
- What the administrator imposes is only known when the server refuses: the line then shows the
  value imposed, with a lock.
- **Letting guests in is asked first**, with the password they will need. On an older Talk, which
  takes the password after the opening, a conversation whose password is refused is closed again;
  if even that fails, it is shown open, as it is.
- **A password is never shown**, only whether there is one.

### Open conversations, and the note to self

Both are under the arrow of **New conversation**.

- **Open conversations…** lists those the server lets its users join without being added, 200 at
  most, found by name. **Join** makes the user a participant, whom the others see; a password is
  asked for where there is one. Joining tells Talk that the user is looking at the conversation,
  and Talk then notifies them of nothing: Quatrelle ends that at once. If Talk doesn't keep the user
  in the conversation afterwards, the window says so and offers the browser.
- **Note to self** opens the user's conversation with themself, made by the server if there is none
  yet. With several accounts, it is the current one's, else the first that has one.

### The pictures of conversations

The list shows the picture chosen for a conversation, or the other person's photo in one of two;
the others keep the drawing of their kind. An emoji chosen as a picture is drawn by Quatrelle itself.
Pictures are asked for only for the rows on screen, from the user's own server, and kept beside the
copy of the conversations: 600 of them and 32 MiB at most for an account. A photo is asked for again
after a day, as Talk may not say that it changed.

### What is marked read, and when

Reading never moves the read marker. A conversation is marked read, up to its last message, the
replies of its threads included, only while it is open and its window is looked at (the module on
screen, the window in front) and its last messages are on screen; in the background, scrolled up, or
while a thread has its place, nothing is marked,
and a conversation left unread keeps its count. A message the
user sends is theirs, not news.

One of the user's own messages has a tick, and two once everyone has read it. The ticks, and who has
read, follow within a second or two in the open conversation, and with the list in the others. Talk
lets each person keep to themselves how far they have read, and that goes both ways: a user who has
chosen so sees no ticks.

Under the last of the user's messages that has been read, and under that one only, the conversation
says who has:

- **With one other person**, their small round picture, as the list's; its tooltip, and what a screen
  reader says, is "Read by" and their name. It goes down as they read on.
- **In a group**, "Read by everyone", discreetly.

Talk says one thing only: the last message read by all those who share how far they read. It names
nobody and gives no time, so Quatrelle shows neither, nor who of a group has read and who hasn't.
Someone who keeps their reading to themselves isn't counted, and Talk doesn't say who they are: the
tooltip of "Read by everyone" says so. When nobody but the user is counted, Talk's mark is the
user's own reading, and proves nothing. So who has read is said only as far as Talk's answers prove
that it was someone else: up to the mark, while it is behind the user's own reading. When it reaches
it, whoever was counted may have read, have left, or keep it to themselves by now. With one other
person, their picture then comes down if they have had the conversation open since; otherwise, and
in a group, the next message sent from Quatrelle says how far they had read, and until then only the
two ticks show. What the answers show against it (a message read by all as it is sent) takes the mark
and the second tick away. Teams' chats have no such mark: Graph gives none.

### Messages that expire

A conversation can be set, in Talk, to let its messages expire. Past its time a message goes from
the conversation, from the copy kept on this computer, from the list's last line, from the quotes
of it, the pinned band and the results of a search, without a word: with the server out of reach
too, and at the start for what expired while Quatrelle was closed. Where the server's clock is
ahead of this computer's, one of those can be seen again until the server first answers.

The time is the server's, not this computer's alone: Quatrelle learns from the server's answers how
far apart the two clocks are, so a computer that is an hour ahead doesn't lose a message an hour
early. A difference of more than a day isn't believed.

### Notifications

A new message in a conversation that isn't on screen, or that is scrolled up, is announced as a desktop notification, by
the same rules as Teams'. File › Options › Notifications has Talk's own settings: whether its
messages are announced, which ones (all, direct messages and mentions, or none), the sound, whether
what is written shows or only who wrote and where, and whether a call rings with a sound. Until one
of them is changed they are what Teams' were. **What the conversation is set to on the server comes
first**: while Talk's notifications are shown, a conversation set there to all messages is announced
whichever messages the page asks for, and one set to nothing never is. The bell in the conversation's header shows its level, struck through when nothing
is announced, and has the menu's choices.

**A reply in a thread** is announced by the thread's own level, or by the conversation's when it has
none, under both names ("Budget 2027 › Delivery"); a muted conversation stays silent. With the
conversation on screen and the thread closed, only a reply that mentions the user, or one of a thread
followed for all its replies, is announced: the band shows the rest.

A click on the notification opens the conversation at the message, in its thread when it has one. On
Windows, and on Linux and BSD where the desktop shows buttons, **Reply** opens it with the keyboard in the box to
write in, and **Mark as read** marks the conversation, the window left as it is. Nothing is typed in
the notification.

While Do not disturb holds (the page's "Silence everything", or its quiet hours) nothing is
announced, and what came meanwhile isn't told afterwards: the badges and counts have it. A call
still rings, unless "Talk calls still ring" is off.

Not announced: one's own messages, system
messages, silent ones, those of a conversation whose notifications are off, those of a
conversation that only tells of mentions unless the message names the user, and, when only direct
messages and mentions are asked for, the others. Nothing is announced before an account's first
listing is complete, and each message is announced once.

### Without the network, and on an older Talk

**A message the server breaks on** each time (one with an emoji its database can't write, say) waits by
itself, longer each time, and those written after it in its conversation wait behind it, in their order;
those of the other conversations go. After five tries it is said not to be confirmed, to be sent again
or discarded, and the next one goes.

**Without the network**, a text written still waits in the outbox, silent or not, and the pictures
come from this computer. All the rest here is refused in a sentence and nothing waits for the
network: files (they come back in the box), scheduled messages, settings, joining, what was shared, and
the note to self when it isn't listed yet. A conversation opened to guests hours later would be a
surprise.

**On an older Talk**, what it can't do isn't offered. Quatrelle goes by what the server announces,
never by its version:

| Talk announces | Without it |
|---|---|
| `media-caption` | the text goes as a message of its own, after the files; files and voice messages always notify |
| `attachments/conversation-subfolders` (a setting) | files go in the attachments folder |
| `silent-send` | no **Send without notifying** |
| `scheduled-messages` | no **Send later**, nor list |
| `rich-object-list-media` | no **Files and links** |
| `federated-shared-items` | neither files nor **Files and links** in a conversation of another server |
| `threads` | no threads: their replies are among the other messages |
| `note-to-self` | no **Note to self** |
| `listable-rooms` | no **Open conversations…**, nor **Open to** |
| `avatar` | the drawings of each kind |
| `room-description`, `read-only-rooms`, `webinary-lobby`, `message-expiration`, `mention-permissions` | that setting isn't in the window |
| `conversation-creation-password` | the password is given right after the opening to guests |
| `chat-permission` | a conversation where the user alone may not write is only known by the server's refusal |

A conversation of another server has no scheduled messages.

### Commands

What this section describes is done by commands too (`talk.…`; `quatrelle-cli commands` lists them
with their parameters), all but recording and playing. Those that reach other people are asked about
before an AI agent runs them: among them `talk.startWith`, `talk.addPeople`, `talk.removePerson`,
`talk.setModerator`, `talk.startThread`, `talk.renameThread`, `talk.notifyThread`,
`talk.createPoll`, `talk.vote`, `talk.closePoll`, `talk.sendFiles`, `talk.schedule`,
`talk.reschedule`, `talk.unschedule`, `talk.configure` (one setting at a time), `talk.joinRoom`,
`talk.note` and `talk.sendVoice`, which sends a WAV file and records nothing. Those that only read
aren't: `talk.threads`, `talk.openThread`, `talk.shared`, `talk.scheduled`, `talk.openRooms` and
`talk.avatar` among them. What the user recorded in the window is theirs alone to send, from there:
`talk.sendVoice` refuses it, and so does any command an AI agent asks for.

The question says in words what would happen: the account, the conversation and how many are in it,
each person with what they are and their id, whether a group joins or guests may, and, whole, the
message, the poll or the answers chosen, the path of each file, when a message goes, what a setting
will do, and that no one is notified. A password is said to be there, never shown. What it can't
name can't be allowed, and what changed since it was asked is asked again. The sound of a voice
message is copied as the agent asks: what is allowed is the copy, whatever becomes of the agent's
file. What an agent looks for or reads never takes the place of what the window shows. A change made
with no window open on the conversation's people (an agent's, or one closed meanwhile) says what it
came to by a notification.

### What is hostile in it

Everything Talk sends is a stranger's: names, texts, counts, dates and file names are bounded, put
on one line and drawn cut; a token out of Talk's pattern is never put in an address; a server's
words of an error are not shown beyond a few known ones. Nothing is fetched for the user on a
stranger's say: no link, no remote picture, no sound; the previews of shared images come from the
user's own server alone. Messages going out are kept on disk before they are sent, so they outlive
a restart, and a send whose answer was lost is looked for before it is sent again.

- **People.** A colleague's name can be borrowed, by a guest, a group or someone of another server:
  what someone is comes before their name, whole, however long the name; the people found show their
  ids beside their names, as do two people of a conversation with the same name, and the question
  before someone is taken out. Only someone the directory gave is added, only someone of the list last read is
  changed, and nothing goes to a conversation that isn't the one asked for. A right the server
  announces only shows an entry: its refusal decides.
- **Threads.** A title is a stranger's: one line of 200 characters, always after the threads' icon. A
  mark on a message never hides it by itself: only a reply of a thread the server has said to be one
  leaves the conversation, and a thread known has its line in **Threads**. At most 50 threads are
  asked of a conversation, 200 kept and 500 followed, in answers of at most 8 MiB, and a burst of new
  ones costs one reading every 3 seconds. A thread that is gone never takes its conversation with it.
  What is sent names its thread, and is refused when that isn't the one open.
- **Polls.** At most 100 answers and 5,000 voters' names are read, in an answer of at most 1 MiB, and
  50 polls kept; only the names in sight are laid out. A burst of votes
  costs one reading of a poll every 3 seconds, and only of the polls on screen.
- **Sounds.** A sound received is told by its first bytes, never by its name or what its sender says
  it is. It is decoded a fraction of a second at a time, never whole, within caps on its size, its
  length, its channels, its rate and its tables; its loudness is kept within bounds, and a decoder
  that fails ends that sound and nothing else.
- **Files to send.** Each is looked at again as it goes: an ordinary file, still the one that was
  read first. The folder the server names must be inside the user's files, and only a file under a
  random name Quatrelle made is ever deleted there. 8 lots of files wait at most for an account.
- **What was shared.** The first look is read for at most 2 MiB, a page for 8 MiB and 500 messages;
  a kind that isn't known is left out, and a list that turns in circles ends. Nothing is fetched
  without a click but the preview of an image of the user's own server.
- **Scheduled messages.** At most 100 are read, in 1 MiB; one is named to the server by its number,
  digits alone.
- **Settings.** The rights announced only grey a line: the server's refusal decides. Its words are
  shown for a refused password alone: one line of 200 characters, between quotes, left out when it
  repeats the password. A password is never in the copy nor the log.
- **Open conversations.** Their names and descriptions are strangers': cleaned, cut, never a link.
  Nothing is joined without a click. The session's cookies go back with the call that ends it, and
  nowhere else.
- **Pictures of conversations.** Chosen by a moderator, perhaps on another server: at most 2 MiB, no
  redirect followed, PNG, JPEG, GIF or WebP by the first bytes, decoded within bounds off the
  window's thread. An SVG is never drawn: at most 64 KiB is read, for its emoji alone. The copy is
  named by the content and checked against it when read.
- **The microphone** is the user's to protect: opened by a click alone, never without the recording
  in sight, and closed when it is lost from view, after a minute without the keyboard (a locked
  screen isn't always told), and when the computer slept.

### Not done

- Calls inside Quatrelle, audio or video.
- Drafts of polls.
- Files sent later, and a scheduled message sent at once.
- Banning someone, a person's own rights, and changing a conversation's picture.
- Files sent together shown together: each is a message of its own.
- A thread started later, deleted or locked, or made from a message already sent.
- The microphone and the sound player on macOS.

What a real server must still confirm is in section 7 and, with the rest, in [the list of
gaps](gaps.md) (row 70).
