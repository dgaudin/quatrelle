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

The tests run against a fake Nextcloud only; no real server was called. With a server that has
Talk, confirm once:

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

A new conversation (a public one, whose guests come in by its link) is made from the module. The
link is built from the address the user typed and the token Talk answered with, never from a guess,
and **Copy the link** and **Join the call** are in the conversation's bar. Calls are joined in the
browser; they are not held inside Quatrelle.

### A conversation started from a mail

- **New conversation with a customer**, in the module, makes a public conversation with the name
  the user gives and opens a new mail with its link in it.
- **Reply by Talk**, on a mail received (beside Reply on the ribbon and in the mail's menu), makes
  a conversation named after the mail's subject (reply prefixes taken off, cut to Talk's longest
  name) and opens the reply with the link at its top.
- **Send the link by mail**, in a conversation's bar, opens a new mail with its link.

The link comes after a short sentence the user can change. Nothing is sent by itself: the mail
opens written, for the user to read and send.

### Files, both ways

A file shared in a conversation opens with the system's app or is saved where the user says. It is
fetched from the user's own Nextcloud over WebDAV, never from a link in the message, and a file
that isn't on the user's server is only opened by its link, in the browser, on a click. A file of
the user's is put on their Nextcloud, in the folder Talk names for attachments, then shared in the
conversation. At most 512 MiB come down and 100 MiB go up; four transfers run at once, off the
conversation's own thread. Names are made safe before anything is written, files are readable by
the user alone, and a name that could run code is never opened: its folder is shown. A
conversation on another server takes and gives files only where Talk allows it.

The user's files are named, on the server, by the user's own id, which an identity provider may
have chosen differently from the login. Quatrelle reads it from the server after signing in, and
uses the login until it has.

### What is marked read, and when

Reading never moves the read marker. A conversation is marked read, up to its last message shown,
only while it is open and its window is looked at (the module on screen, the window in front); in
the background nothing is marked, and a conversation left unread keeps its count. A message the
user sends is theirs, not news.

### Messages that expire

A conversation can be set, in Talk, to let its messages expire. Past its time a message goes from
the conversation, from the copy kept on this computer, from the list's last line, from the quotes
of it, the pinned band and the results of a search, without a word: with the server out of reach
too, and at the start for what expired while Quatrelle was closed.

### Notifications

A new message in a conversation that isn't on screen is announced as a desktop notification, by
the same rules as Teams' and the same settings. Not announced: one's own messages, system
messages, silent ones, those of a conversation whose notifications are off, those of a
conversation that only tells of mentions unless the message names the user, and, when only direct
messages and mentions are asked for, the others. Nothing is announced before an account's first
listing is complete, and each message is announced once.

### What is hostile in it

Everything Talk sends is a stranger's: names, texts, counts, dates and file names are bounded, put
on one line and drawn cut; a token out of Talk's pattern is never put in an address; a server's
words of an error are not shown beyond a few known ones. Nothing is fetched for the user on a
stranger's say: no link, no remote picture; the previews of shared images come from the user's own
server alone. Messages going out are kept on disk
before they are sent, so they outlive a restart, and a send whose answer was lost is looked for
before it is sent again.

### Not done

Calls inside Quatrelle, polls, and voice messages recorded from it.
