# Gaps

What Quatrelle lacks compared with the everyday Outlook mail workflow, ranked by how often people
hit it; a row marked *In progress* is being worked on. v1 scope follows
[storytold/artcraft#2177](https://github.com/storytold/artcraft/issues/2177); the items it
deferred (calendar, contacts, Exchange, PST import, a web build) are now in, with the limits
below. What each version brought is under [Done](#done); the milestones are in
[ROADMAP.md](../ROADMAP.md).

_Status: version 1.16.0, in development._

## Open

| # | Gap | Notes |
|---|---|---|
| 1 | **Rules: what remains of Outlook's wizard** | Exceptions, the text, headers, importance, sensitivity, category, size, dates, sent only to me, meeting requests; forward, redirect, reply with a template, copy, delete for good, notify; rules on mail sent; and Outlook's rules changed here are there ([docs/rules.md](rules.md)). Not there: playing a sound of one's own, printing, starting a program, a flag with its day, removing categories, words in the sender's address alone, a contact group or an address book as the sender. An IMAP server's Sieve could look at the text (`body`, RFC 5173) and at attachments (`mime`, RFC 5703): here, such a rule runs on this computer. The importance is changed by an Exchange or Microsoft 365 server alone, and mail there is redirected by the server alone. A Sieve server's rules made elsewhere can't be changed here. A rule for every message (no condition, no exception) is listed when a server has one, but can't be made or run here. *Supposed, as Microsoft's pages don't say:* any one of several exceptions is enough for Exchange, and a server rule naming two categories is left unread, as either or both could be meant. Two computers that both run the same rule that sends each send it: what was sent is noted on each. An own Sieve script of 1.14 or before that another program changed keeps marking after it files, until a rule is changed here; so does one whose rule had a part Sieve can't do (1.14 left it out). When Exchange itself refuses one rule of several sent at once, it does none of them: the one it names is shown as the server has it, the others go again at the next connection. A rule put at a place another has is supposed to push that one down, which Microsoft's pages don't say. Tried on the fake servers only. |
| 2 | **Printing: what's left** | File › Print shows the pages as they print on every system and sends them to the printer ([docs/printing.md](printing.md)). A message prints as it reads; what doesn't yet: a paragraph set in the middle or at the right outside a table (the reading pane has it at the left too), the colour of a box around tables and words of a size of 0 (as in the pane: the first isn't drawn, the others are read), Chinese and Korean letters (and Japanese ones in a build without the fonts of craft-fonts: the system's collections can't be put in a PDF), a table of more than 1,500 cells as a table (it prints as lines, as it's shown), and the pictures in `quatrelle-cli`'s PDFs. Outlook's booklets, contact cards and phone list aren't there, nor its Weekly Agenda; Quatrelle doesn't print several pages to a sheet, and the printer's own settings (trays, quality, staples) are in the system's print window only. A note, a conversation and a message being written have no Print. Attached Office documents aren't printed, only named. Tried on Windows through the driver of "Microsoft Print to PDF" and on Linux through CUPS' filters, never yet on paper; macOS' `lp` not at all. |
| 3 | **The organisation's address book: Microsoft 365, and what a real server must confirm** | On-premises Exchange lists it, searches it, opens a colleague's card and keeps a copy (`docs/sync.md`). **Microsoft 365** says it can't: the permissions an account has given (`Mail`, `Calendars`, `Contacts`) don't read other people. `User.ReadBasic.All` would give names and addresses to list and search; job title, department, office, manager and reports take `User.Read.All`, which an administrator must grant for everyone; neither is asked for until the owner decides, as existing accounts would have to sign in again. A search there would also go without the `People.Read` ranking. **To confirm on a real Exchange:** that `/mapi/nspi/` answers this client, the columns it fills, the offline copy's window sizes, and that every version gives the manager and reports in `ContactDataShape`; written from Microsoft's specifications and tried against a fake server. The department and the office can't be sorted or filtered by, and other address lists than the global one (rooms, a site's) aren't offered. LDAP directories aren't read. |
| 4 | **Microsoft 365: the category list and Focused Inbox, what remains** | A message's categories, Focused and Other are the mailbox's (`sync.md`), tried on the fake server only. A category made, recoloured or deleted here isn't written to the mailbox's list (`masterCategories`): put on a message, it goes by its name alone. A category kept here from before that is also the mailbox's under one of the first names (Work, Personal…) stays here when it is taken off in Outlook. Focused Inbox turned off in a mailbox that used it isn't seen: its new mail is all Focused. Senders always sorted here before aren't sent to the mailbox, and its own list of them can't be seen or changed here. *Supposed, as Microsoft's pages don't say:* a mailbox with Focused Inbox off says `focused` of all its mail; a message's categories have no check of a change made elsewhere between the reading and the writing. |
| 5 | **Recall** | A sent message can be sent again or made the start of a new one, but not recalled on Exchange or Microsoft 365 (a recall that arrives is recognised). Microsoft documents a recall in the beta version of Microsoft Graph only ([message: recall](https://learn.microsoft.com/en-us/graph/api/message-recall?view=graph-rest-beta)), which it doesn't support for programs in use, and version 1.0 has none; EWS has [no operation](https://learn.microsoft.com/en-us/exchange/client-developer/web-service-reference/ews-operations-in-exchange) for it, and what the message Outlook sends for one (`IPM.Outlook.Recall`) must hold isn't specified. Exchange Online recalls within one organisation, or in another that allows it, never over the Internet nor from an on-premises server ([its limits](https://learn.microsoft.com/en-us/exchange/mail-flow-best-practices/work-with-cloud-based-message-recall)). |
| 6 | **Sending options: what's left** | Sensitivity, expiry, delivery receipt and the sent copy's folder are there ([docs/sending.md](sending.md)). The message in Sent lists who it was delivered to and who read it, as the mail received says: how Exchange, grommunio and Microsoft 365 word their own reports in MIME is from Microsoft's pages, not tried on a real mailbox. On JMAP, one that asked only for a delivery receipt has to be asked about (**Tracking**). The list of messages doesn't show the counts. A delayed message whose copy goes elsewhere than Sent isn't left to Exchange or Microsoft 365: Quatrelle has to be running at its time. Mail kept by an earlier version isn't struck as expired before its folder is listed again. On JMAP the copy doesn't name who was in Bcc. A reply to a private message isn't marked private; whether Outlook's is wasn't found in Microsoft's pages. No account-wide default for these, as Outlook has for sensitivity and receipts. How Microsoft 365 takes these fields on a draft is from its documentation, not tried on a real mailbox. |
| 7 | **Signatures: kept on this computer, and not changed with From** | Signatures are one named list for every account, each account having one for new messages and one for replies and forwards, or none. The list stays on this computer: those Outlook keeps in a Microsoft 365 or Exchange mailbox (roaming signatures) aren't read, nor these written there. A message whose From is changed to another account keeps the signature it has: choose another from **Signature**. There, one changed by hand is known by what it's like, at the end of what was written; a command, or a message whose account changes by itself, takes its place only where it stands word for word. One chosen for a message that has none goes in at the cursor, as Outlook is supposed to do (its help doesn't say). A shared mailbox, or another address of the account, has no signature of its own. A signature takes four pictures of 500 KB at most and no table, but in its HTML. |
| 8 | **Contact groups: what a real server must still confirm** | They are made, changed, copied, deleted and written to in every account (`docs/sync.md`, "Contact groups"; People › New contact group). Tried on the fake servers only: (a) on Exchange and grommunio, that members added by `AppendToItemField` and taken out by `DeleteItemField` with a member's key are taken as documented: what the server answers afterwards is read back, and a change it didn't keep is said and its group shown again; that a new group is made with the members given (`CreateItem`): those it lacks are sent again at the next sync; (b) the vCard 3 form (`X-ADDRESSBOOKSERVER-KIND`, `X-ADDRESSBOOKSERVER-MEMBER`) comes from public descriptions of what Apple's servers and Horde write, not from a specification: written where the address book doesn't say it takes vCard 4. Not there: Microsoft Graph has no contact groups, so a Microsoft 365 account's stay on this computer and aren't seen in Outlook; a group of more than 5,000 members is read and written to, not changed; a member with no address (a contact without one) is shown in the group and gets nothing; more than 500 people at once aren't sent to (the field's limit). |
| 9 | **Delegate access: what a real server must confirm, and what's left** | On an Exchange server or grommunio, the mailbox's owner sees, adds, changes and takes off their delegates (File › Info › Account; [docs/delegates.md](delegates.md)), tried on a fake server only, which answers as Microsoft's pages show or as gromox's code does. *Supposed, as no page says:* that what an `UpdateDelegate` leaves out stays as it is, that where the meeting requests go can be sent with no delegate, and what a mailbox that never had a delegate answers. A delegate answers, in the owner's name, a meeting request received for them, on the meeting in the owner's calendar. *Supposed:* that Exchange takes that answer from a delegate there (Microsoft's pages say so without showing it, and an error code speaks of a refusal: it would be said, with nothing sent); that the overlaps it counts for a meeting in someone's calendar are that calendar's; and gromox's ways, read in its code. Not there: a cancellation or a guest's answer received for someone acted on (their server does it), a new time proposed or the meeting forwarded in their name, a request naming several occurrences of a series, a meeting their server didn't put in their calendar. Microsoft Graph has no operation for delegates, says that a request came to one without saying whose, and answers only in the signed-in user's own calendars: Microsoft 365 leaves both to Outlook. |
| 10 | **Sharing a calendar or an address book: what a real server must confirm, and what's left** | A calendar, contacts and a task list are shared on CalDAV and CardDAV servers (`oc:share`, `CS:share`), a calendar on Microsoft 365, without asking existing accounts for anything more ([docs/sharing.md](sharing.md)), tried on fake servers only. *Supposed, as no page says:* that Nextcloud leaves out someone it doesn't know without a word (what it lists after is what's shown), and that its search for people gives their name and address; that Microsoft 365 takes these requests for a calendar other than the first at `/me/calendars/{id}`; that a server waiting for an answer lets its notification be deleted once answered, and gives the calendar the name sent with the answer (else it keeps its sender's, which may be one of one's own). Not there: Microsoft 365's contacts and tasks (Graph has no permission for them), a delegate made there (shown and kept only), a public link made or removed, one's own end put to a calendar shared by someone else, a share on a JMAP server, IMAP's folder rights (`ACL`, RFC 4314). An invitation waiting is read when it's asked for, not announced; the alarms of a calendar just accepted ring as one's own do. |
| 11 | **Tasks on CalDAV servers: what's left** | A CalDAV or Nextcloud account's task lists are read and written ([sync.md](sync.md), "Task lists on a CalDAV server"), tried on a fake server only: a real Nextcloud and another server must confirm it. A task kept here before moves to the server alone, by hand, one at a time. A step can't be moved to another list with its place under its task kept; a task moved to another account leaves its steps behind. Occurrences changed one by one (`RECURRENCE-ID`) stay on the server as they are and aren't shown. A list deleted then made again under the same name may be refused while the server keeps the first in its trash. Two accounts that see the same list hold the same tasks: a change made in the second's goes through the first's. |
| 12 | **Recurring tasks: what's left** | Tasks repeat on every account ([sync.md](sync.md), "Tasks that repeat"), tried on fake servers only. To confirm on real ones: that Exchange makes the next occurrence as a task is marked complete (Microsoft's documentation of `UpdateItem` says so) and what grommunio does (Quatrelle makes it when the server hasn't and the series has no end; one with an end is left complete, and said, as it may have been its last time; a repeat the server doesn't keep is said too); that Microsoft To Do makes it too when the change comes through Graph (**supposed**: its documentation doesn't say), and that it keeps a monthly repeat on the nth weekday. Skipping one time isn't offered on Exchange and grommunio: that documentation says a change of a repeating task's days makes a task of its own and moves the series on, so a skip could pass two; whether writing `task:Recurrence` alone does it is to try on a real server. A day changed there is sent, and what the server made of it read. Microsoft To Do can't count from the day a task was done. A rule with several days of the month or a position in them (`BYSETPOS`) is followed, but shown as Custom; one by hours or less is kept and not followed. A task printed or saved as PDF says how often it repeats, not how many weeks or months apart; one put in a data file loses the time it's due by, and its place under another. |
| 13 | **Keyboard: what's left** | Ctrl+Shift+I in an open message, which shows its blocked pictures in Outlook; F6 and the keys that open a new item in a message's own window; the ribbon's letters in an appointment's window. The rest is in [`keyboard.md`](keyboard.md). |
| 14 | **Accessibility: what's left** | Controls, fields and lists are said by a screen reader, the message gone to by the arrows is read, and the system's high contrast is followed ([accessibility.md](accessibility.md)). What a reader is sent is checked by tests, not by ear: still to be heard with NVDA and Narrator on Windows, Orca on Linux and VoiceOver on a Mac. Not there: a table in a message read as a table, by its rows and columns; the calendar gone through with the arrows; Windows' own order of reading a message as one document. |
| 16 | **Searching inside attachments: what's left** | What the files attached to the mail kept here say is found, with the file and its words shown ([search.md](search.md)). Off until turned on. Not read: Junk Email, Office's formats from before 2007 (`.doc`, `.xls`, `.ppt`), Outlook's `.msg`, what's in an archive, a scan with no text behind it, and PDFs that are protected, even with no password asked for, or whose packings can't be counted beforehand (those, and the ones that ask for a password, have no thumbnail, preview nor printing either); a PDF in Chinese, Japanese or Korean that counts on its reader's own tables; Arabic and Hebrew in a PDF are read in the order they're drawn, so a phrase may not be found. Mail not on this computer is searched inside its files by Exchange alone, and only for a plain word; what it finds shows no file. The browser version reads no file. A number is found only in a phrase with a word, and the words of a message's files past the first 3,000 different ones aren't. The files' words are held in memory once a search was made, 256 MB at most: past that, the folders with the oldest mail are left out, which the options say. A message deleted leaves its room in the data file to be used again, as mail does. AI agents don't search the files. The reading waits for Quatrelle's own window to be quiet: it doesn't know whether another program is in use, nor whether a laptop is on its battery. `attachment:` is about a file's name everywhere: what Exchange finds by what a file holds is checked by the files' names, asked of the server without the files, and left out. An IMAP or JMAP server has no word for a name, so mail not downloaded there isn't found by one. |
| 17 | **Columns and conditional formatting: what's left** | The columns are chosen, sized and ordered for every folder or one alone, and rules change how a message looks ([message-list.md](message-list.md)). Not there: fields Outlook has beyond those (Start date, Reminder, Changed, the sender's own words), fields of one's own, a formula in a column, a table sorted by two columns. The rules are the same in every folder and every saved view, where Outlook keeps some for each view; they choose a colour, bold, italic and struck through, not a typeface nor a size. A rule that needs the message's text or its headers isn't offered. The cards keep their own arrangement: the columns are the table's. |
| 18 | **Default options: what is left of Outlook's** | Set in File › Options: the typeface, size and colour of new messages and of replies, what becomes of the original in a reply and in a forward, the reminders of new events, the folder shown at start, emptying Deleted Items on quitting, and a second time zone in the Day and Week views. Not there: a third time zone, and the second one in the Schedule view; a theme or stationery for new messages; folders within Deleted Items, which quitting leaves as they are. The line down the side of a quoted original, or its indent, goes out and shows in the message being written, but the reading pane draws neither, in Quatrelle's replies or anyone's. |
| 19 | **Sensitivity labels and protected messages** | An organisation's sensitivity labels are neither shown nor set, and a message the organisation protected with rights management (`.rpmsg`) can't be read. |
| 20 | **Microsoft 365: files attached as OneDrive or SharePoint links** | A file is attached as a copy, or as a link to the user's Nextcloud; a Microsoft 365 account can't attach a OneDrive or SharePoint file as a shared link with its rights. |
| 21 | **Contacts in a file: what the real programs must still confirm** | They come in and go out as CSV and as one `.vcf` ([docs/contacts-files.md](contacts-files.md)). Tried with Google Contacts' own exports (names and addresses) and with classic Outlook's in French (one contact, its CSV and its card), not with a file fresh from Thunderbird; our files were brought into none of them, and the pictures and groups of a real Exchange or Microsoft 365 account weren't exported. Known limits: exporting a big Exchange or Microsoft 365 address book asks for up to 500 pictures ahead of the mail, which can be a few minutes late meanwhile; someone kept in two accounts with something different in each goes out twice, and is there twice once the file is read back into one account; on Exchange, opening a big CSV again for the rest of it can add a second time someone with neither address nor number whose card the server changed. |
| 22 | **Voting: what's left** | Voting buttons are sent and answered on Exchange and Microsoft 365 only. The answers are counted above the message sent ([docs/sending.md](sending.md)), but those of a distribution list's members are shown apart, not counted: the list's members aren't looked up. The table of answers can't be copied or exported. Tried against the fake servers only. |
| 23 | **Browser version: accounts other than JMAP** | The web build syncs JMAP accounts over `fetch`, with push, and keeps its cache in IndexedDB; the server must allow the page (CORS). A browser can't open IMAP or SMTP connections, so IMAP accounts would need a relay server that holds the password and speaks JMAP to the page: a server product of its own, not built. |
| 24 | **Right-to-left: inside the editor, Hebrew in the browser** | The window mirrors and right-to-left mail and interface text read right to left. Right-to-left mail is selected with the pointer as it reads (the Craft apps' egui counts its letters right), as part of the message's one selection (Ctrl+A, Shift with the arrows, a drag that scrolls) and copied as written; a right-click copies the line or the whole message too. In the message editor a line that mixes right-to-left and left-to-right words is shown in the order egui lays it out (reordering it would put the caret in the wrong places). Release builds draw Arabic, Japanese and Thai in the browser with fonts from [storytold/craft-fonts](https://github.com/storytold/craft-fonts); it has no Hebrew or Korean font yet, and its Simplified Chinese one is too large for the page, so those still need the system (the desktop app) until craft-fonts has them. In the calendar, the month grids (the Month view and the small months at the side) go from the right, the weeks' numbers with them; the Day, Week and Schedule views, the headings over the grids and the date boxes' small month still go from the left. |
| 25 | **Outlook data files: what the `.pst` libraries can't do** | Mail, contacts, calendar items, notes and tasks come in (tasks to Tasks, with their due day, done or not); export writes them all inside the `.pst` as Outlook's own items (the mail read or not, flagged, with its categories and attachments; the calendar, contacts, contact groups, notes and tasks in the file's own folders), and nothing beside it. An attached message comes in as an attached `.eml` with its own files, down to a few levels (`crates/net/src/data_files/pst/embedded.rs`). A data file's import is followed in the status bar (folder, messages of the total) and can be stopped there or from the account's right-click menu, then gone on with from the same menu, with no message twice; one cut short by a quit or a crash is offered the same way at the next start and never goes on by itself. |
| 26 | **Drag attachments out on a Wayland-only desktop** | Works on Windows, macOS, and Linux and the BSDs under X11 (XDND), and on Wayland desktops through XWayland, which the window opens on by default unless a screen is scaled (XWayland text is blurred there, so the window opens on Wayland at start: the compositor is asked for its screens' scale; `QUATRELLE_X11=1` keeps XWayland and its drag out, at the cost of blurred text). With a scaled screen, `QUATRELLE_WAYLAND=1`, or on a desktop without XWayland, the window is native Wayland, where it would need the compositor's data-device drag from the window's own Wayland connection, which egui's window layer doesn't share (reaching it would take unsafe code). Native Wayland also can't place a message from the list dragged onto a message being written in a window of its own (#270): the desktop doesn't tell an app where its windows are, so a drop there can't be told from one anywhere else. |
| 27 | **On-premises Exchange: Kerberos, not yet confirmed on a real domain** | EWS can sign in with Kerberos under `Negotiate` (the logon security *Negotiate* or *Kerberos*, with the realm and confirmed domain controllers, `docs/kerberos.md`): the SPNEGO token with the AP-REQ is made through the confirmed controllers and sent with the request whole, the TLS channel binding in the authenticator, the AP-REP checked; a server that only takes Kerberos can be signed in to. All of it is tested against the fake KDC and fake EWS only. A real domain (a Windows AD or Keycloak KDC with an Exchange SPN) must still confirm the sign-in through a confirmed controller, the service ticket for `HTTP/<host>` accepted by EWS, the channel binding with Extended Protection on, and the guard (a refused password sent once, unanswered controllers left alone ten minutes). It can also sign in with this computer's session, without a password (the Kerberos ticket Windows holds, or `kinit`'s on Linux and FreeBSD; `docs/kerberos.md`): confirmed under Linux with an Active Directory of Samba and a grommunio server, and its part that signs in, called from a test program, reported to work on a Windows domain with Exchange 2016, with and without the channel binding (issue #3); not yet the whole app there, nor with Extended Protection on. Left out of it: NTLM with the session (what it sends can be guessed offline and relayed), macOS, Flatpak. ActiveSync is licensed and out of scope. |
| 28 | **Public folders on Exchange Online** | Public folders list and sync on on-premises Exchange through EWS. Exchange Online reaches them only through EWS, which Microsoft blocks there from October 2026 and removes in April 2027, and Microsoft Graph has no public folders; its suggested replacement, Microsoft 365 Groups, needs permissions only a tenant's administrator can grant. |
| 29 | **Webex: what a real account must still confirm, and what its messaging lacks** | Built and tested against a fake Webex; its messaging was tried on a real one, between two free accounts, and with an organisation's. *Meetings*: made on a real one, at the right time; still to confirm: an update, that a delete takes it off the site, a repeat and `"recurrence": null` when it's removed, that no second invitation goes out, and the extended property on real on-premises Exchange (`docs/webex.md`, section 6). Webex is expected to refuse several days or dates in a monthly or yearly rule (not tried); the error is shown, nothing is converted. *Messages*: what is left of section 10, among it an organisation's big spaces, what moves a space's `lastActivity` (new messages are found all the same, later, if it doesn't follow them), a mention of everyone, the antivirus, that a message sent while the network is cut is there once, and that one a space doesn't list isn't in it: until then, one whose answer was lost is never sent again unasked (section 10); `quatrelle-cli webex check` answers several (section 7). Also to measure there: whether `lastActivity` is always a few milliseconds past the last message's `created`, in which case each new message has its space read three times (at once, at 10 s and at 60 s) instead of once; nothing is lost nor told twice. Not there yet: search, presence, people's photos, threads in a column, forwarding, reminders on a message, archiving. What is read is this computer's own, as Webex says nothing of it, nor of reactions. A new message is seen within some fifteen seconds, not at once: Webex pushes only to a public address. |
| 30 | **Sending: a certificate Windows distrusts, below the root** | IMAP, POP, Sieve, HTTPS and SMTP trust the bundled Mozilla roots and the system's own, less the certificates in Windows' Untrusted Certificates (`Disallowed`). IMAP, POP, Sieve and HTTPS also refuse a server or intermediate certificate listed there; SMTP goes through lettre, which takes roots but no verifier of ours, so it checks only that the root isn't distrusted. |
| 31 | **OpenPGP: what isn't done yet** | Your own OpenPGP key works in the desktop app only: in the browser, OpenPGP mail sent to you stays locked, and nothing is signed or encrypted with OpenPGP there (the page keeps no secret keys yet). A PGP block is read only in a message that is one plain text, not in HTML or beside attachments. Keys made here are version 4; mail is encrypted as SEIPDv1, which every OpenPGP program reads, to version 4 and version 6 keys alike. Post-quantum keys (ML-KEM, ML-DSA) can't be encrypted to yet, nor their signatures checked. A key's trust is where it came from: one you imported, or confirmed by its fingerprint in File › Info › Security, signs as its owner; one that only came with their mail checks their signatures in the warning colour, since anyone can send a key in someone's name. No web of trust, no key servers, no WKD (they're other people's servers). Sending OpenPGP through Exchange (EWS) hasn't been tried on a real server: Exchange turns what it's given into its own form, and a signature may not survive it (the check to make first: a message signed from the Exchange account, read through an account on another service, then the other way round). |
| 32 | **Exchange's online archive: read-only on screen, the archive policy, and Exchange Online** | The archive's folders are listed under the account and read on the server (never synced, nothing kept, searched in the folder on view): `docs/sync.md`. It is read-only on screen (every move, delete, archive, junk and folder edit refused first, the commands greyed). The archive policy of a message or folder is set from the right-click menu (the server's personal archive tags, `GetUserRetentionPolicyTags`; the tag a message carries is read when it is opened, a folder's with the folder list; the change goes through the journal and is put back with a notice when the server refuses it or has moved the message into the archive meanwhile); never tried on a real server, so the exact XML of `item:ArchiveTag` / `folder:ArchiveTag` and the day from `item:RetentionDate` are from the documentation only. Later: moving mail between the mailbox and the archive, archiving by age into it. Its tasks aren't read: the My Tasks pane lists the archive read-only but holds nothing of it yet, as it does for a shared mailbox's tasks. Exchange through EWS only: Microsoft Graph doesn't expose the archive. Never tried on a real server yet. |
| 33 | **Signed mail and sender checks: what they don't cover** | S/MIME chains end at the roots this computer trusts for the web, plus the root of a certificate you imported: there is no separate list of authorities for email, and certificate policies aren't read. RSA keys are measured, in S/MIME and OpenPGP alike: one under 2048 bits isn't encrypted to and vouches for no certificate (in OpenPGP, for none of the subkeys it binds: they count as short as it), a signature made with one holds but is said to prove little, and under 1024 bits it doesn't hold; the length of DSA and Elgamal keys isn't looked at. Post-quantum S/MIME covers ML-DSA (signatures and certificates checked; your own key from a `.p12` signs) and ML-KEM (encrypted to; your own key opens mail); SLH-DSA isn't read. A correspondent's S/MIME certificate that changes (a renewal, or another authority's for the same address) replaces the one kept without a word, as long as it is trusted. A sender's certificate kept before only trusted ones were is no longer encrypted to until a signed message from them brings it again. Mail said to come from your own organisation is flagged only when the receiving server wrote that the check of its domain failed (`dmarc=fail` in `Authentication-Results`); a server that writes nothing there (on-premises Exchange without a gateway that does) gives nothing to go by, and Exchange's own `X-MS-Exchange-Organization-AuthAs` isn't read. An encrypted message written without protected header fields has only its outer ones: a Reply-To added on the way isn't told from the sender's. The scam check puts the first 4,000 characters of a message to the model. A PGP block in a text is opened where the message is shown, within 4 MB. A list's or newsletter's header no longer excuses a sender warning: a list that sends under its members' names warns until its address is known (written to, or saved as a contact). |
| 34 | **Files from outside: what isn't covered yet** | An attachment that is a web page (`.html`, `.svg`) or an Office document whose macros can run (`.docm`, `.xlsm`, `.pptm`, and the old binary `.doc`, `.xls`, `.ppt`) asks before it opens, saying what opening it can do; once answered, it opens in its program as any document does. Only the files that run code by themselves are held back entirely (programs, scripts, shortcuts, installers, link and settings files that start something). A saved attachment is marked as come from the internet on Windows only (macOS's quarantine mark isn't written; Quatrelle isn't published for macOS yet). Two Windows paths are covered by tests of their rules but have not been tried on a Windows PC yet: Explorer showing a share's program in its folder, and the installer's `--handed` entries. |
| 35 | **MailTips: Exchange and Microsoft 365 only, and only some of what they say** | A message being written asks its Exchange (EWS `GetMailTips`) or Microsoft 365 (Graph `getMailTips`) account what it says about the recipients once per set, once they're written, one question at a time (one left 30 seconds unanswered no longer holds the next; a recipient whose tips the server hasn't ready is asked about again, twice; a tip answered under the recipient's main address is the one typed), and shows an automatic reply, a full mailbox, the organisation's own tip, restricted delivery, a list's members outside the organisation, moderation and an address the server doesn't know. IMAP accounts have no such operation (the standard has none) and the browser reaches neither service, so neither shows tips. The largest message a recipient accepts is compared with the message's own size as it is drawn (a floor: the HTML body and the encoding's overhead aren't counted), and a message larger than it says so; the tip's scope (internal, external, partner) is read but not shown on its own. Informational only: nothing here holds a message back. The local missing-attachment reminder reads what the user wrote (not the signature, a reply's subject as it came, nor the original under it), in every language the interface speaks (English, French, Spanish, German, Italian, Portuguese, Dutch, Russian, Japanese, Korean, Simplified Chinese, Traditional Chinese, Arabic and Hebrew). |
| 36 | **Teams meetings: not yet confirmed on a real account** | Built and tested against a fake Graph only. A real account must still confirm the permission page (`OnlineMeetings.ReadWrite`, with the administrator's consent where it is required), a create, an update and a delete through `/me/onlineMeetings`, that no second invitation goes out, the extended property `TeamsMeetingId` on real on-premises Exchange (set, and taken off an appointment whose meeting is taken out), and the hosts of the links Teams gives (`docs/teams.md`, section 8). In a Microsoft 365 mailbox's calendar, where Exchange Online makes the meeting as the appointment is saved, it was tried against the fake Graph only: a real Exchange Online must still show that the meeting is made, that it takes the mark sent again with each change of an appointment you organize, and that the invitation stays joinable after a change, since each change sends the notes back as plain text. |
| 37 | **Tasks and flags: what is still left out** | Exchange (EWS) keeps a flag's start and due days and its reminder, and Graph keeps the dates; Graph has no reminder on a flag, so it stays on this computer, and IMAP, JMAP, POP and local accounts keep all three there (the server's own wins where it has them). A shared mailbox's tasks and an Exchange online archive's tasks aren't read yet: the My Tasks lists are there (the archive's read-only) but empty; someone else's Tasks, opened by their address, are read, read-only. A task made from a message keeps a link to it (its Message-ID, opened again from the task when the message is on this computer) only where the account's tasks are kept on this computer: an Exchange account's task keeps none (Outlook keeps the message in the task as a file, which isn't written). Steps are kept on CalDAV servers and on this computer: neither Exchange nor Microsoft To Do have subtasks as separate tasks (To Do's checklist items aren't separate task resources). A Microsoft 365 account's tasks are read from and written to its Microsoft To Do lists through Graph (`/todo`). |
| 38 | **Calendar groups: Exchange writes tried on the fake only, and what moving can't cover** | Outlook's Calendar pane groups are read from Exchange's navigation shortcuts ([MS-OXOCFG] 2.2.9) and Microsoft 365's `calendarGroups`, shown in the server's order, folded and ticked, and made, renamed, deleted and moved from the group header's menu. On Exchange the shortcuts are written with `CreateItem` / `UpdateItem` / `DeleteItem` on associated items of the Common Views folder, only for the Calendar section and only for shortcuts Quatrelle reads whole; the group header's id and a member's group id are binary properties, and a new header carries a save stamp and flags. They have been tried on the fake EWS only, never on a real mailbox; a real mailbox must confirm a group made in Quatrelle, seen in Outlook, then renamed and deleted. `CreateItem` with `<t:IsAssociated>true</t:IsAssociated>` is read-only in the EWS schema ([MS-OXWSCORE] 2.2.4.24): a server that refuses it says so and the group isn't made. Adding a person's or room's calendar to a group from Address Book or Room List isn't wired yet: those calendars open as before, and `calendar.moveTo` puts a calendar in a group only when its shortcut already exists (one Outlook made). Microsoft Graph v1.0 can't move an existing calendar between groups, and keeps no order for the groups: those entries are greyed with the reason. Dragging a calendar onto a header or a row moves it to that group; a calendar's own Move up / Move down reorders it on this computer, and a group's Move up / Move down changes the server's order on Exchange. When the Common Views folder doesn't carry the English name, it is found by the root folder holding `IPM.Microsoft.WunderBar.Link` shortcuts; in a mailbox whose older navigation bar kept its shortcuts in another root folder, that folder could be taken for Common Views. Not seen on a real account; a found folder is kept for the session, and a probe that fails is asked again at the next sync. |
| 39 | **Rules on one header, on Exchange** | A rule can look at any header by its name, here and on an IMAP (Sieve) server. Exchange's and Microsoft 365's server rules look for words anywhere in the header, not in one field: such a rule runs on this computer there, and so does one on a mailing list's `List-Id` (#288). |
| 40 | **On-premises Exchange behind a proxy that pools its connections** | NTLM signs in a connection, not a request. Behind a proxy that passes requests on over a shared set of its own connections to the server (Envoy, as it's set up by default), a connection signs in with no other request of Quatrelle's to that server begun meanwhile, from its first request until its answer to the challenge is sent (one stuck holds the others back 10 seconds at most; requests already out, long downloads included, go on), a sign-in whose connection closed with its challenge starts again on a new one, and a sign-in refused with a password the server took earlier is done again once, one at a time (refused again, that password isn't tried again in the run until the server takes it). A request already out that ends between a challenge and its answer frees a connection of the proxy's first, which gets the answer: once Quatrelle has seen the proxy share its connections (a connection signed in told to sign in, or a password the server took refused), a sign-in waits for the requests out (30 seconds at most), none begun meanwhile, so behind such a proxy a message opened during a long sync can wait for it; before that, such a sign-in is refused, then done again. Two accounts of different people on one such server can still be answered as each other: once signed in, a request carries no sign-in, and the proxy hands it to whichever of its connections is free, signed in by either account; signing every request in would take two more round trips each. The server's administrators can keep each client connection to one of the server's (Envoy's `connection_pool_per_downstream_connection`), as NTLM needs. A proxy that closes its connections to the server every few requests can't carry NTLM: some sign-ins are refused. |
| 41 | **Meeting rooms on calendar servers: not yet confirmed on a real one** | **Rooms…** beside a meeting's place, and the Room Finder, list a CalDAV server's rooms and equipment (its principals of kind `ROOM` or `RESOURCE`, found by a `principal-property-search`, or else in the principal collections other than the people's) as they list Exchange's room lists and Microsoft 365's rooms. Built and tested against the fake CalDAV server and the fake EWS (grommunio's room lists by domain included) only: a real Nextcloud (Calendar Resource Management), Stalwart and SOGo must still confirm the listing, a booking and a clash. SOGo names its rooms persons: none is listed there. A room SOGo turns down (booked at that time) leaves the meeting unsaved on the server, the sync saying why each time, until its time or its room is changed. Where Quatrelle mails a meeting's invitations itself, a room the server didn't list (typed by its address) gets one by mail, as a person does; one it listed is left to the server to book. A room's size and what's in it aren't shown. |
| 42 | **Exchange rules turned off in Outlook, and those it runs only on its computer** | Outlook keeps them in its own copy of an Exchange mailbox's rules, in a form of its own that isn't read; the server gives only the rules it runs (`GetInboxRules`). So a rule on mail sent, or one that shows an alert, made in Outlook isn't listed. The Rules dialog says they aren't when the server says the copy is there (`OutlookRuleBlobExists`), and a change of a rule on the server asks first, as Exchange makes it only once that copy is replaced (#214). |
| 43 | **Drawn by the processor on Windows: costly frames** | On a Windows PC where DirectX 12 offers no graphics card (no driver from the card's maker, a card too old for DirectX 12, Remote Desktop), Windows' software renderer (WARP) draws the window, and each frame keeps every core of the processor busy for a tenth of a second or more: moving the pointer over the window or dragging it uses the whole processor, and dragging stutters; an idle window draws a frame every 20 seconds, each costing up to a few seconds of processor time spread over its cores. The way out is the graphics card maker's driver: `quatrelle.log` names the display drivers Windows has when this happens. Over Remote Desktop, the policy *Use hardware graphics adapters for all Remote Desktop Services sessions* lets the session use the card. The software renderer spreads each frame over all the cores yet gains little from them, and egui draws the whole window for each frame, one for every pointer move and window move. Vulkan isn't tried instead: a card with a Vulkan driver has a DirectX 12 one that Quatrelle draws with, and on PCs without a graphics card, starting Vulkan (with OpenGL) kept the window from opening (`apps/quatrelle/src/graphics.rs`). |
| 44 | **Following up mail sent: what isn't done yet** | A message flagged while it's written (Message › Tags › Follow up) is flagged in Sent once its copy is there and marked complete when a reply comes. A message flagged after it was sent, or flagged in Outlook, isn't marked complete by a reply. A reply counts only by the message it answers (`In-Reply-To`, its last 100 `References`), never by its subject, and not in Drafts, Junk Email or Deleted Items, nor an automatic answer or the user's own mail; one never answered is let go 60 days after it went or was due. A draft's follow-up is kept in Quatrelle's own data (a header in the draft would go to the recipients): opened on another computer, the draft has none. Outlook's flag for the recipients isn't offered. Mark those complete by hand, or choose the follow-up again on the other computer. |
| 45 | **A server that offers only older encryption** | A mail server that takes only TLS 1.0 or 1.1, or TLS 1.2 with RSA or DHE key exchange or CBC ciphers alone, can't be used: Quatrelle refuses it, and its error names the version and cipher the server chose, and a DHE key's length, so the server's administrator knows what to turn on (TLS 1.3, or TLS 1.2 with ECDHE and AES-GCM or ChaCha20). A host's other servers (its SMTP server, or IMAP) may already have it. rustls has none of the older kinds, on purpose: RSA key exchange keeps no forward secrecy, and a 1024-bit DHE key is too short. Using the system's TLS for such a server, when the user asks, would be a second TLS path through `net/src/stream.rs`. Only POP, IMAP and the account check's SMTP over SSL/TLS from the start say it; after STARTTLS, and over HTTPS, the refusal keeps its own words |
| 46 | **Microsoft 365: mail moved between two mailboxes** | Graph moves mail within one mailbox only, and no copy it files in another mailbox is the message: made from its MIME source (`/$value`) it is a draft, received when it is made, and neither can be changed after; made from its fields it loses the other headers (Bcc, Reply-To, its thread), its parts (an invitation) and its date of arrival. (Mail from another account does go so, said before it goes: row 67. Its thread, its signature, its Bcc and its date are kept since.) So a move between the account's own mailbox and a shared one, or between two shared ones, is refused and the mail stays where it was. A whole copy needs Microsoft's mailbox import and export API (`MailboxItem.ImportExport`, which an administrator consents to): not asked for yet. Exchange (EWS) and grommunio accounts move it by a checked copy. |
| 47 | **Nextcloud Talk meetings: not yet confirmed on a real server** | An appointment's Talk meeting is built and tested against a fake Nextcloud only. A real server must still confirm the browser sign-in and the typed user name and password route, a create, a rename, a move (detaching an event conversation) and a delete, and that the extended property `TalkLink` survives on real on-premises Exchange (`docs/talk.md`, section 7). Signing in with the account's own OpenID Connect token (`docs/talk.md`, section 1) is tested against the fake only: a real Keycloak and `user_oidc` must still confirm it. |
| 48 | **OpenID Connect sign-in for EWS: not yet confirmed on a real provider** | An account can sign in on its organisation's own page (issuer + public client ID, `docs/oauth.md`): the issuer's discovery document, the browser sign-in with PKCE S256, the ID token checked (issuer, audience, expiry, nonce, `email` = the account's address), the token carried to EWS as `Bearer`, Autodiscover asked with it on the account's own host only. The page is found from the address alone, from what the Exchange server announces. All of it is tested against the in-memory fake provider and fake EWS only; a real Keycloak or grommunio in `oidc` mode must still confirm the page found, the sign-in, the token's acceptance by EWS, and the refresh. The command line has no such sign-in in this version. Rules hidden from `GetInboxRules` (made with a MAPI editor) stay invisible, as the rule watch says. |
| 49 | **Nextcloud files: not yet confirmed on a real server** | Attaching files of the user's Nextcloud as links or copies, a link's rights and password, big files put up as links, and links kept in drafts (`docs/nextcloud-files.md`) are built and tested against a fake Nextcloud only. A real server must still confirm a folder's listing, a link made, changed, read back and taken off (Can edit, downloads not allowed, a last day, a password, a server's own rules), a copy fetched and a big file put up. Folders can't be shared, uploads go in one piece (100 MB at most), and of several big files attached at once only the first is offered as a link. A link whose answer never came back (the connection cut once the server had made it) stays on the server, unknown to Quatrelle: nobody was given it, but it isn't taken off, and Try again makes another; remove it in Nextcloud (taking it off safely needs the server's list of the file's links before and after the request, so that a link the message already carries is never the one removed). |
| 50 | **Drafts on JMAP, Microsoft 365 and Exchange: a draft's copies told apart by their Message-ID** | A draft saved again before Drafts has been read back since its last save has no copy to replace by its id: the earlier copies are found by the draft's Message-ID and removed for good, only those still in Drafts (one sent meanwhile stays). Two copies of one draft made by another program, which keeps the Message-ID, are taken for one: saving one of them twice in a row, before Drafts is read again, removes the other as well. Telling them apart needs each copy saved here remembered by its own id, from its save until Drafts is read again, in the engine and in the sync alike. |
| 51 | **Files dragged over the window on native Wayland: their list read without a limit** | When a drag that offers files (`text/uri-list`) enters the window on native Wayland, the window layer (the `storytold/winit` fork, `src/platform_impl/linux/wayland/seat/dnd.rs`, `read_file_drag`) asks for the list before any drop and reads it to the end of the pipe, with no size limit, no limit on the number of paths and no time limit; after a drop, leaving the window no longer stops the reading. A buggy or hostile local app (a sandboxed one is enough) whose drag passes over the window can make Quatrelle's memory grow until the system stops it, and a list of a few megabytes makes hundreds of thousands of hovered files, copied at each frame. It takes the user's own drag from that app. The fix belongs in `storytold/winit`: hold the list to 1 MiB and a few thousand paths, cancel the drag past them (`cancel_file_drag`), and time out the reading after a drop, as its clipboard reading already is (16 MiB, with a time limit); its test, a source writing 2 MiB without closing, the buffer kept under the limit and the drag cancelled. |
| 52 | **Proposing a new time on a calendar server that schedules: two messages to the organizer** | A guest's proposal of a new time (iTIP `COUNTER`) goes out as mail from Quatrelle: no CalDAV server carries one (RFC 6638 schedules requests, answers and cancellations only). On a server that schedules (RFC 6638), a meeting the server put in the calendar itself has its answer taken to the organizer by the server as well, so the organizer gets both the proposal and the answer. A guest's copy can't keep its answer from the server (RFC 6638 §3.2.2.1), and leaving the answer off it would leave the guest's own calendar without one, so the single message Exchange sends isn't to be had there. An answer sent with a message (the reply's `COMMENT`) is in the same case: the message is mailed besides the server's own answer. |
| 53 | **AI agents: no organisation profile, and nothing run while Quatrelle is closed** | An organisation can't turn AI agents off for its people, keep them to reading, or keep them to its own accounts: there is no organisation profile (#245), and each person chooses in File › Options › AI agents (agents on or off, commands asked about, accounts kept from them). With Quatrelle closed, agents read its data folder but run no command and see no window: only the open window asks about a command. What they read is what's on this computer: a message not downloaded yet is listed without its text, and a search reads the text of 1,000 messages at most, saying how many it left. |
| 59 | **Mail merge: what a real server must confirm, and what's left** | It is built and tested against fake servers only ([docs/mail-merge.md](mail-merge.md)): how a real Exchange, grommunio or Microsoft 365 paces a few hundred messages, and what it answers when it has had enough, is still to be seen. Signed or encrypted messages, a file of their own for each person, rules ("if this, write that"), a spreadsheet read without saving it as CSV, and labels aren't offered. |
| 58 | **Messages saved as `.msg`: not yet confirmed in Outlook** | The files follow the format Microsoft publishes and Quatrelle reads them back, but Outlook hasn't opened one yet: an invitation, signed mail and the accents of an HTML text are what to look at. A message encrypted with OpenPGP is in the file as the two parts it came in, which Quatrelle puts together again and opens; Outlook shows them as two attachments. Quatrelle opens message files up to 64 MB, and writes bigger ones. The browser version saves emails (`.eml`) only. |
| 60 | **Exchange: assigned tasks** | A task request (`IPM.TaskRequest`) is left aside: a task someone assigns can't be accepted or declined, and no task can be assigned to someone. |
| 62 | **RSS feeds** | Feeds aren't read. |
| 63 | **Invitations into the calendar as they arrive: only once the message is downloaded** | On an account whose server doesn't put invitations in the calendar itself (IMAP, POP, JMAP), a meeting's request, update or cancellation goes into the calendar, and a guest's answer is recorded, once the message's source is on this computer. The sync downloads the newest mail ahead (up to 2 MB a message), so most are taken as they arrive. A message that is a calendar and nothing else says so in its header and is downloaded for it; one with parts, as most invitations come, can't be told from other mail by its header, so where it isn't downloaded ahead (an account that keeps its mail on the server, a bigger message) it is taken when it's opened. At most 1000 such messages wait, those looked at longest ago let go first, in memory: one still waiting when Quatrelle closes is answered from its card. Asking an IMAP server for each new message's parts (`BODYSTRUCTURE`) would tell the invitations apart; it isn't done. |
| 64 | **Messages: some boxes side by side still fill the row** | Buttons in a line and a flex row's boxes are as wide as what they hold when they all fit on one line. A row with a width or a colour of its own, one that spreads its boxes (`justify-content: space-between`), a box floated to the right, and a flex row inside centred words still share the whole width. A table of two or three columns with no width set shares it evenly too, where a browser makes each column as wide as its words. |
| 65 | **Answering without telling the organizer: not yet confirmed on real servers** | **Don't tell the organizer**, under Accept, Tentative and Decline, is tested against the fake servers only. On Exchange the answer is kept with `SaveOnly`, what it would have sent filed in Deleted Items (Drafts otherwise): a real Exchange and grommunio must confirm that they take that folder for an answer. On a calendar server that schedules (RFC 6638), the user's copy is stored with `SCHEDULE-AGENT=CLIENT` and `Schedule-Reply: F`: a server that goes by neither for a copy it put there itself tells the organizer all the same, and nothing in its answer says so. An answer given so and still waiting to go (offline) is known as one by 1.12 and later only: Quatrelle 1.11 started again on the same data folder sends it as any answer, and the organizer is told. Let it go before going back to an older version. |
| 66 | **Exchange and Microsoft 365: a change writes only what was changed, field by field; not yet confirmed on real servers** | An appointment changed here keeps how the server had it (`StoredEvent::was`), and only the fields changed here are written, so what was changed there meanwhile stays (EWS `ews_pim/push/fields.rs`, Graph `graph_pim/changed.rs`). A field changed on both sides is still the one made here, and the guests are one field: a guest taken off on the server while the list was changed here comes back with it. The last guest taken off here is taken off on the server, which is asked to tell them; whether a real Exchange sends that cancellation, with no guest left, isn't confirmed. All of it is tested against the fake servers only. |
| 67 | **Mail between accounts: what is still left out** | Messages move and copy between any two accounts (`docs/sync.md`, « Mail from one account to another »), by the user, a rule or a Quick Step; Ctrl+Z brings them back. Not yet: whole folders from one account to another; an appointment from one calendar to another; the browser, which refuses; into Microsoft 365, messages encrypted with PGP/MIME, which Exchange has no form for, and files of 3 MB or more in a shared mailbox, which Graph refuses (both stay, and it's said), a message's other header lines (said before it goes), and the title and reminder of its follow-up, which Graph has no place for: they are kept on this computer, and said. The day a follow-up was marked complete becomes, in Microsoft 365, the day it came there. A draft whose text alone was changed since it was moved isn't told from the one moved: Ctrl+Z brings it back as it is now. The size an Exchange server or a Microsoft 365 mailbox takes at most isn't known in advance: its refusal says it. Tried on the fakes only: a real Exchange, Microsoft 365 and Gmail must still confirm it (in Microsoft 365, above all: that a message made with an S/MIME class is given back signed, its outer header written otherwise at most (one whose signed part is would be refused and stay), that the conversation's properties are taken, that the mark of an unfinished message can be searched for and changed, that an upload session answers a `GET` with where it is, and that a lot over the 150 MB taken in five minutes goes through), and that real servers give `APPENDLIMIT` and `maxSizeUpload` as their RFCs say. |
| 68 | **macOS: no voice messages in Talk** | On a Mac neither the microphone's button nor the sound player is shown, and a sound shared in a conversation opens with another app. The crate that reaches the microphone and the speakers on Windows (`cpal` 0.17) links two functions macOS has only had since 14.2, and an app that links them doesn't start on older ones; Quatrelle runs from 11.0 on. An earlier `cpal` (0.16) or `coreaudio-rs` may do; the app would also need `NSMicrophoneUsageDescription` in its `Info.plist` and the `com.apple.security.device.audio-input` entitlement. The rest of the way (`quatrelle-sound`, the window) is the same on every system. |
| 69 | **Nextcloud Talk before 21.1: a group left half made when Quatrelle closes** | A server without `conversation-creation-all` takes a new group's people one at a time, and the first message goes after the last of them. If Quatrelle is closed, or the account stopped, before that, the group stays with the people added so far, those left aren't added, and the message isn't sent: it was never in the outbox. To do: when the worker stops, end the additions under way as those that wait too long are, so that the message goes to the people who are there or stays to be sent. |
| 70 | **Nextcloud Talk: what is left to confirm on a real server (teams, leaving groups, joining an open conversation, conversations of other servers, some answers of the server)** | Writing to a colleague, a group and its people, polls (made, voted in, changed, ended; their answers are numbered from 0), voice messages from a phone and from the browser heard here, and the read ticks were confirmed on a real Nextcloud (`docs/talk.md`, section 8). So were, on one with threads: a voice message recorded here, heard in the browser and on an iPhone; two files sent together with their words, and a picture pasted; a message sent without notifying; one scheduled, changed, then sent; the column of files and links; how long messages last, and a group opened to guests with a password then closed; the note to self; the pictures of the list; who has read the last message; and threads, begun and answered here and in the browser, with their files, voice messages, bell and notifications. Still to confirm there: a voice message recorded here heard with Talk on Android; that a team is added by the id the directory gives for it; what adding someone who is already there answers; and that removing a group takes out the people who are there only through it. The tests open no real microphone. Of what followed, details known from a fake Nextcloud only: that the first of several files is numbered 001 and that Talk's own apps show them together; that a conversation of another server takes files; how late a scheduled message goes, and whether the server gives how many wait or only that some do; whether polls are among what was shared, and how a share says it isn't to be saved (`hide-download`); that an empty password takes it off; that one stays in an open conversation once the session joining begins is ended, and that it can be ended without its cookies when the answer was lost; how the SVG of an emoji is made; and whether a conversation of two says that the other person's photo changed (`avatarVersion`). Of threads: what a reply says of its thread, and whether a plain answer that quotes a message names one; how long after its first message a thread is made, and that a message says so; who follows a thread without asking (its author, those who reply), and whether one left at the conversation's level stays among those followed; how a notification names the thread; where a file goes when its thread is gone or the message it answers has expired; what is left of a thread whose first message was deleted or expired; and whether a conversation of another server lists, renames and follows its threads. |
| 71 | **Nextcloud Talk: what is known and left of threads and of messages not sent** | A thread can't be started later, though the server takes a title with a scheduled message. A message "Not sent" to a conversation that was deleted, or that the user has left, can't be reached any more: a notice says that it wasn't sent, but that conversation is no longer in the list. |
| 72 | **Teams with people outside the organisation: not yet confirmed on a real account, and what is left** | Writing to someone of another organisation by their address, documents for them, a first message from a stranger, and who comes in to a meeting are there (`docs/teams.md`, People outside your organization), built and tested against a fake Graph only. A stranger is behind a barrier in a conversation of two and in a group; not in a meeting's conversation, as in Teams: one comes in it by the meeting, and "External" on each message is all that tells. A real account, with someone of another organisation who knows, must still confirm what Microsoft doesn't write: that an address and its domain begin a conversation, alone and in a group; that a message goes before they accept, and what they see; whether the address Graph shows of a member is proven by their organisation (it is taken for their word until then); the members of a group another organisation made, refused or cut to the user alone; their presence; OneDrive's refusal the first time, and its page then its `/invite` once the file was shared there; the lobby and the presenters changed on a meeting, one Exchange Online made included; Teams' own page and a call with an address outside. `quatrelle-cli teams check --outside` tells most of it. Not there: adding someone to a conversation, mentioning someone outside, a meeting begun at once from a conversation, a personal Teams account (Graph has no way), inviting to the directory, which stays the organisation's to do. A OneDrive spread over several regions has its other hosts taken for another organisation's. What was asked with the network down is not checked again when it goes: a chat marked read, renamed, or a message pinned goes even if someone from outside came in meanwhile (messages, their changes, reactions and files are checked). A conversation of two whose other person Graph no longer names is shown as External. The interface's words for it are translated, not read again by native speakers. |
| 73 | **Phone calls** | Quatrelle doesn't telephone. A company's Cisco CUCM may take it one day as an encrypted phone of another make: `quatrelle-cli phone check` (`docs/phone.md`) registers a test line over TLS for a moment and says whether it does. It was tried against a server of the tests' own and Asterisk, not yet a real CUCM. Calls, sound, SRTP and anything in the window wait for that answer. |
| 74 | **Files found on Nextcloud: not yet confirmed on a real server** | The window that attaches from Nextcloud looks for a file by its name in every folder, and lists the recent files and the favorites ([nextcloud-files.md](nextcloud-files.md)), tried on a fake server only, written after Nextcloud's manual. A real one must show: that a name is found whatever its case; that `%` and `_` in it are taken as they are, escaped as RFC 5323 has it (Quatrelle asks once more otherwise); a user's id with a space or an accent in the search's scope; and how long a search takes in a big account (it is given a minute). Left as they are: one search goes at a time, so one that takes the server long holds back the next one typed (the network takes four at once); and Quatrelle's second question to a server without the escape is for none known so far, to be taken out if a real one needs none. |

## Done

### v0.1 — Read and send
IMAP/SMTP accounts with keychain passwords; unified inbox; local cache with incremental sync
(CONDSTORE, UIDVALIDITY, IDLE, offline change replay); date-grouped list with conversations,
filters, multi-select and drag to folder; reading pane right/bottom/off with conversation strip
and picture previews; reply / reply all / forward with quoting and signatures; drafts; delete /
archive / junk / move / flag / read; offline search with field operators; dark mode; CLI; sample
mailbox; packaging for every desktop.

### v0.2 — Daily driver
- **Folders:** create, rename, move (drag) and delete, favourites chosen by the user.
- **Outbox:** mail that can't go out is kept and sent on reconnect; refusals stay with the error.
- **Contacts autocomplete:** recipients suggested from mail already seen.
- **Notifications:** desktop notifications for new mail, unread count in the window title. One page,
  File › Options › Notifications, for the mail, the reminders, Talk and Teams (shown or not, which
  messages, the sound, the text or only who), Do not disturb (for a while, or quiet hours) and what
  the desktop itself hides; a bell in each conversation's header for its own level.
- **Organising:** colour categories (IMAP keywords), pinning, snooze, inbox rules, Focused/Other.
- **HTML mail:** shown formatted (headings, lists, links, quotes), pictures from the web only on
  request, remembered per sender.
- **Rich-text compose** with inline pictures, sent as HTML with a plain-text twin.

### v0.3 — Modern sign-in
- **QRESYNC:** expunges and flag changes arrive with the `SELECT` (`VANISHED (EARLIER)`).
- **Autoconfig:** the domain's autoconfig, the Mozilla ISPDB, MX and SRV records (RFC 6186); a domain that
  publishes nothing is asked whether an Exchange server answers for it, which is then proposed (1.16).
- **OAuth 2.0:** Gmail and Microsoft 365 through the browser (RFC 8252 + PKCE), XOAUTH2 for IMAP
  and SMTP.

### v0.4 — Media and Craft integration
- **Attachments:** text-like previews, attached emails, PDF thumbnails (first page) and video
  frames from ffmpeg, Open in the Craft app for the file, Save all, dragging out to other apps
  (Windows and macOS).
- **Print and export:** print through a PDF, Save as PDF, Save as `.eml`.
- **Languages:** ten besides English (Spanish, French, German, Brazilian Portuguese, Italian,
  Russian, Japanese, Korean, Simplified and Traditional Chinese), following the system or chosen
  in Options.
- **JMAP:** a second transport (RFC 8620/8621) behind the same jobs and events, with push over
  the session's event stream.
- **HTML colours and tables**, adjusted for contrast.

### v0.5 — Beyond mail
- **Messages in windows:** double-click (or *Open in new window*) opens a message in a window of
  its own.
- **The File page:** account information, server settings, automatic replies (Sieve vacation over
  ManageSieve, JMAP's VacationResponse), the space used (IMAP QUOTA, JMAP Quota, Exchange's folder
  sizes and limits), Folder Size (each folder's size here and on the server, as Outlook's Local
  Data and Server Data), emptying Deleted Items and Junk, rules, Options and About.
- **Calendar and contacts:** day, week and month views, events with recurrences and time zones
  (iCalendar), people (vCard), synced with CalDAV / CardDAV (found through RFC 6764); meeting
  invitations by mail (iTIP/iMIP): accept, tentative, decline, and inviting guests.
- **Outlook data files:** File › Open & Export opens a `.pst` as a mailbox on this computer, with
  its folders, messages, attachments and flags.
- **Exchange Online:** Microsoft Graph as a third transport: folders, sync, changes, drafts,
  sending and automatic replies.
- **Web build:** `apps/quatrelle-web`, the same window in the browser over JMAP and `fetch`
  (`quatrelle-jmap` shared with the desktop), with downloads, the browser's file picker and a
  `?sample` mailbox.

### v0.6 — Outlook's reach
- **Writing like Outlook:** new mail in a window of its own (an option), replies that pop out,
  the tall Send button beside From, To and Cc (which open the address book, Select Names),
  formatting written as it will look from the Message ribbon or Outlook's shortcuts (font size,
  bold, italic, underline, strikethrough, colours, bullets and numbering, alignment, indent,
  links, pictures, undo), the original under a rule with its own formatting, and "Want to save
  your changes?" on closing.
- **Exchange Online calendars and contacts** through Graph, both ways.
- **On-premises Exchange:** Exchange Web Services as a fourth transport, signed in with NTLMv2
  (or Basic): folders, sync, changes, drafts, sending and automatic replies.
- **Outlook data files:** contacts and calendar items (recurrences included) come in; any
  account's mail exports to a new `.pst`.
- **Newsletter layouts:** HTML mail laid out with tables keeps its columns (side by side when
  there's room, one under the other when not), widths, coloured cells and centring.
- **Arabic and Hebrew**, and right-to-left text in mail and the interface put in reading order
  line by line (the Unicode Bidirectional Algorithm), joined, and set against the right edge; a
  font with those scripts is found when the main one lacks them.
- **The browser:** push (the event stream read through `fetch`) and the cache kept in IndexedDB
  between visits.
- **Video frames without ffmpeg** from the system's own thumbnailer (the Windows Shell, Quick
  Look, a Linux video thumbnailer).
- **Dragging attachments out on Linux and the BSDs** under X11, through XDND.

### v0.7 — The open gaps closed
- **CSS layouts:** flexbox rows, grids, inline-block and floated boxes keep their columns too.
- **On-premises Exchange calendars and contacts** through EWS, both ways (recurrences included,
  no meeting mail sent), and **Autodiscover** finding the server from the email address.
- **Right-to-left windows:** in Arabic and Hebrew the window mirrors (folders on the right, the
  reading pane on the left), and right-to-left paragraphs line up on the right while writing.
- **Outlook data files:** tasks with a due date come into the calendar; export writes the
  calendar and contacts beside the `.pst` as `.ics` and `.vcf`.

### v0.8 — POP and Outlook's own data files
- **POP accounts** (RFC 1939, SSL/TLS or STARTTLS): new Inbox mail is downloaded once and kept in
  folders on this computer, with a copy left on the server unless asked otherwise, as Outlook's
  POP accounts do. Drafts, Sent Items and moves stay on this computer.
- **"Use an existing data file":** a POP account can start from an old `.pst`, whose mail comes
  in before the account first connects.
- **Real Outlook data files:** checked against `.pst` files from a current Outlook; a file Outlook
  has open says so, an `.ost` (Outlook's offline copy of a server account) is explained, and the
  RSS Feeds folder and an empty Outbox aren't brought in.
- **Data files, as Outlook's:** each account is one `.quatrelle` file in Documents\Quatrelle
  Files (an opened `.pst` gets one too), as Outlook keeps `.pst` files in Outlook Files; mail
  kept before comes into them by itself. File › Options › Data files shows and moves the folder
  (at the next start, every file checked before the old ones go); each account's Mailbox
  settings show its file and save a copy as a `.pst`.

### v0.9 — Outlook's everyday commands
- **POP server copies, as Outlook's settings:** kept on the server, removed after a number of
  days (14 for new accounts) and/or once deleted from Deleted Items.
- **From an audit against Outlook:** View › Arrange by (date, sender, recipient, subject, size,
  flag, attachments) and Reverse sort, with their headings; a Send / Receive tab with Send all
  and Work offline (kept across starts; drafts, sent mail and changes wait on this computer);
  Undo (Ctrl+Z) for moves, deletes, flags and categories; Filter (categorized, important, to or
  Cc me); Delete › Ignore the conversation; New items (event, contact); a minimizable folder
  pane; File › Save As, Save Attachments, Print and Exit; High / Low importance and read
  receipts when writing, and the importance of incoming mail in the list.
- **Bugs fixed along the way:** a draft whose save failed (offline, server down) was lost; it's
  kept and saved when the account connects. Grouped list headings were spaced as messages; the
  ribbon cut off its last buttons in a narrow window.

### v0.10 — Windows, folders and rules as Outlook keeps them
- **Windows remembered:** the main window opens where it was and at its size, maximized if it
  was (Restore returns to its normal size); message and compose windows open where the last one
  was.
- **Subfolders where they belong:** a folder made in the Inbox shows under the Inbox (it showed
  after Deleted Items); the account menu's New folder starts in the folder open now.
- **Run a rule now:** a new rule can run at once on the mail already in the Inbox, as Outlook's
  rule wizard offers; Run now in the rules list does the same.
- **Attachments open, as Outlook's:** small chips with a thumbnail, name and size; double-click
  opens one, ▾ (or right-click) gives Preview, Open, Save As and Save All Attachments. Open never
  worked: a press on it started a drag-out, and on Windows the file was handed over in a way
  apps such as Acrobat ignored. A message window's attachments act on its own message. Chips
  share the width in columns and wrap onto more rows (in the reading pane and in compose), with
  a scroll bar past three rows (two in compose); the body and the ▾ each light up under the
  pointer, which stays an arrow, and a click selects a chip.
- **New mail filed by rules is announced**, as Outlook does (not what a rule deletes or marks
  read).
- **From a second audit against Outlook:**
  - **Search tab** while searching: where to look, From / Sent To / Subject, Has Attachments,
    Unread, Categorized, Flagged and Important (`is:important`, `is:categorized`), Close Search.
  - **Follow Up:** flag for today, tomorrow, this week, next week or no date, Mark complete and
    Clear flag (the ribbon's Flag ▾ and the right-click menu); the reading pane says when it's
    due (red once overdue) and when mail came with high or low importance. The day is kept on
    this computer, as Outlook keeps it for IMAP accounts.
  - **Delay delivery** (its day picked in a month and its time in a list, or typed; held in the Outbox until its time, dated when it goes; Quatrelle has to
    be running, except on Microsoft 365 and on an Exchange server reached through MAPI over
    HTTP, which keep it in the account's Outbox until then) and **Replies to** (a Reply-To) while writing.
  - **Menus as Outlook's:** Quick print, Ignore and Find related on a message; Reply with
    meeting and Forward as attachment (the original as an `.eml`) under the reading pane's ⋯;
    Delete all… (to Deleted Items) and Properties… on a folder; Open file location and Account
    settings… on an account.
  - **Hover everywhere:** rows light up in a tint of the app colour (the grey was all but
    invisible on the folder pane), buttons in a stronger grey; the list's filter tabs, By Date,
    the File and ribbon tabs, calendar events, days and hours, and colour swatches gained one.
  - **Fixed:** the language menu drew Japanese, Korean and Chinese as boxes unless the interface
    was in one of them (and so did mail in them); a chip's tooltip said "Double-click to open
    it"; "Pin", "Unpin" and "Always move to Focused/Other" weren't translated.

### v0.11 — Notes, previews and Exchange beyond the mailbox
From [issue #1](https://github.com/ZIDAN44/mailcraft/issues/1), an Exchange user's list:
- **Attachment previews in the reading pane:** a click on an attachment shows it in place of
  the message (Back to message, Open, Save As): pictures, a PDF's pages, text, attached mail,
  and Word documents, Excel workbooks and PowerPoint slides read by Quatrelle itself.
- **Notes**, as Outlook's: coloured sticky notes (Ctrl+5), kept in an Exchange mailbox's
  Notes folder (EWS) or on this computer. Since 1.4 each note opens in a window of its own
  (double-click, Enter or New note), in its colour, resized by its edges, several at once; its
  size is the note's, read from and written to Exchange and `.pst` files, sent once a resize
  ends. It is written in Markdown, formatted as it is typed with the marks left pale (titles,
  bold, italic, struck, code, quotes, lists, ticks a click ticks, links opened by Ctrl+click
  through the usual check), with a small bar and Ctrl+B, Ctrl+I, Enter and Tab for lists; the
  grid's tiles show the notes so formatted. In the browser the window is drawn inside the page.
- **People in three layouts** (Outlook's Change View): the list with an a–z index, business
  cards, and a phone list.
- **Other people's Exchange calendars**, opened by their address (read-only), through Graph or
  EWS; and **public folders** on on-premises Exchange, under a folder of their own.
- **Dutch** interface.
- **Outlook.com and Hotmail:** the Add account dialog and the account's status say they need
  Microsoft sign-in rather than asking for a password again and again; release builds carry
  the sign-in once the repository has its secret.
- **Fixed:** the list's filter tabs ran into "By Date" in long-worded languages; the status
  bar counted mail in People and Calendar.

### v0.12 — Microsoft sign-in that works
Microsoft sign-in, tried end to end once the release builds carried a registration:
- **The sign-in page opens:** on Windows, web addresses went through the way files are opened
  and nothing appeared, so Sign in with Microsoft waited on a page that never opened (and links
  from mail went nowhere). They go to Windows' URL handler.
- **"Sign in again", not "Password needed",** for accounts that sign in in the browser; the link
  opens the sign-in.
- **A refusal says why:** an account the server turns down (a Microsoft account with no mailbox
  Graph can reach) was asked again and again and sat at "Connecting…"; it stops with the reason
  until Send / Receive.
- **Sent Items catches up:** Graph and Exchange file the copy a moment after sending; it showed
  only at the next poll. Sent Items is read again a few seconds later.
- **Tokens name their permissions:** each token request says what it's for (a personal
  account's token could otherwise cover reading but not sending), and an SMTP refusal says
  whether the sign-in covered sending. A Microsoft account made with a Gmail address sends
  only once an Outlook.com address is its primary alias ([docs/oauth.md](oauth.md)).
- **Fixed:** small dialogs opened as tall as the last big one, their buttons halfway down (and
  OK, Connect and Remove wore the send icon); opening People widened the folder pane for every
  module.

### v0.13 — The open gaps, again
- **Microsoft sign-in in release builds:** the test builds carry Quatrelle's Microsoft Entra
  registration (the repository secret), so Outlook.com, Hotmail and Live accounts sign in
  ([docs/oauth.md](oauth.md)); the gap is closed.
- **With which account someone's calendar, contacts, tasks or mailbox open (1.16):** the window shows it
  when several accounts can, and it's the user's to choose. Until then the address's own domain
  proposes one, or the account whose address book the person was picked in. Only that account's server is
  asked, for the names typed too, and a refusal names it; the people listed are its
  directory's, another list being one click away, and those offered as a name is typed are its own
  first, never another account's. Closing one leaves the same person's open in
  another account. Without an account, the commands take the first, as before.
- **Other people's calendars can be changed** where their owner made this account an editor:
  Graph reads the calendar's `canEdit` (with `Calendars.ReadWrite.Shared`), EWS the folder's
  EffectiveRights; new events go into the owner's calendar, and changes and deletions reach it
  too. Those they didn't allow stay read-only, and only those say "read-only".
- **HTML layout: background pictures and placed boxes:** a picture behind a table, a cell or a
  box (`background`, `background-image: url(…)`, `background: … url(…)`) is drawn behind its
  content, cropped to cover it, and held back like the message's other web pictures until
  they're allowed (its colour shows meanwhile); boxes placed with `position: absolute` in a
  `position: relative` one (a label on a picture) sit over it at their offsets, as wide as their
  text unless they say. Text now takes its cell's or table's `color`, so white on a dark band
  stays white.
- **Outlook's notes from a data file:** importing a `.pst` brings its Notes folders' notes into
  Quatrelle's notes, with their colour and time (they were left out).
- **Right-to-left mail can be copied:** a right-click on Arabic or Hebrew text in the reading
  pane copies the line, or the whole message, as written (selecting it with the pointer isn't
  possible: egui's layout miscounts right-to-left letters).
- **Several accounts, as Outlook keeps them:** Quatrelle opens on the first account's Inbox (All
  Inboxes stays in Favorites), accounts move up and down from their right-click menu (the order is
  kept), and the status bar says one thing for all of them ("All folders are up to date",
  "Updating…", "2 accounts disconnected"), each account's own status on hover, with only those
  that need a password or a sign-in shown on their own.
- **Quatrelle's own data files:** a POP account can start from a `.quatrelle` file as well as a
  `.pst`, and File › Open a data file opens one as a mailbox of its own (read from a copy, so
  the file itself isn't touched).
- **The folder pane remembers:** Favorites, accounts and folders with folders in them collapse,
  and stay as they were left from one start to the next; accounts can also be dragged into a
  new order.

### v0.14 — What testers asked for
From issues #1 and #2, each reproduced first (an IMAP server that answers as Outlook.com does,
an Exchange report as it arrived), then fixed and tried again.
- **Microsoft sign-in, the ways it failed:** a Hotmail account added with a password switches to
  Sign in with Microsoft from the status bar and keeps its mail; adding one offers no password;
  "User is authenticated but not connected" (IMAP off, or another account picked in the browser)
  says what to do instead of asking to sign in again, the address the browser signed in as is
  tried, and **Use Microsoft Graph** moves the account off IMAP; Automatic replies on an account
  that can't connect no longer leave the status on "Connecting…".
- **Generated HTML mail:** pictures without a description keep their place (only trackers go);
  pictures are found by `cid:` (%-escapes too), Content-Location or file name; style sheets
  colour cells and text (tag, class, id and descendant selectors); sized text reads as headings;
  rows' colours, whole-column widths and centred pictures, and light stripes, as Outlook shows
  them.
- **Search:** typing stays quick on a big mailbox (each message's words read once; a moment
  after the last key); the box at the top searches People and Notes where you are.
- **Reading:** mail is marked read when shown (after a wait), once another is chosen, or only
  when opened in its own window.
- **Signatures from the message:** Insert signature and Signatures… on the Message ribbon.
- **Notes** arrange by title, colour or last change.
- **Calendar:** events in their category's colour (categories kept with Exchange, Graph and
  CalDAV, chosen on the event); calendars ticked to show or hide; side by side in day and week;
  up to six months in the side pane.
- **People:** the List view's columns are chosen and sort by the one clicked; an organisation's
  shared contacts and calendars in Exchange public folders come in, read-only.
- **Automatic replies on Exchange:** another reply for outside the organisation, and to whom.
- **Mail kept on this computer:** the newest 1,000, 5,000, 20,000 or all of each folder, 40 to
  1,000 downloaded ahead (EWS now pages past the first 1,000).
- **Open folder** opens it (Explorer on Windows).

### v0.15 — What testers asked for, again
From issue #1's next round, each reproduced first (the Exchange test server answering as
Exchange 2013 and later do, Outlook's clipboard as it copies a signature), then fixed and tried
again.
- **Side by side** is Outlook's: each calendar shown in a pane of its own with its days, under a
  heading in its colour with × to hide it; a click in a pane adds the event to that calendar.
- **Someone else's Exchange calendar** opens editable for an editor: a folder's `Modify` right is
  the owner's alone (it's about the folder), so `CreateContents` says it.
- **Public folder contacts and calendars on Exchange 2013 and later:** reading inside a public
  folder is routed to the public folder mailbox holding it (`PR_REPLICA_LIST`, Autodiscover,
  `X-AnchorMailbox` and `X-PublicFolderMailbox`); one that still can't be read says why.
- **Pasted from Outlook, Word or a web page:** HTML on the clipboard keeps its bold, italics,
  colours and links (Word's paragraphs as lines, its pictures left behind); font sizes don't
  carry over yet.
- **Signatures keep their look:** the signature editor is a message editor of its own; what's
  formatted there or pasted is kept as HTML and goes into new messages, replies and Insert
  signature formatted.
- **Select Names** opens with the address book chosen ("Always open with this address book"):
  everyone, every contact, or one account's contacts or shared ones; long names and addresses are
  cut short with "…".

### v0.16 — Contacts as Outlook keeps them
From issue #1's third round, each reproduced first (the Exchange test server answering as the
tester's does, a contact as Exchange keeps it, Outlook's clipboard), then fixed and tried again.
- **Contacts' fields:** every number keeps what it is (business, home, mobile, fax, pager,
  other; two of business and home on Exchange), business, home and other addresses and the
  birthday are fields of their own, read and written with vCard (`ADR`, `BDAY`), Exchange
  (`PhysicalAddresses`, `Birthday`), Graph and Outlook data files. The contact form is Outlook's
  (three emails, a field per number, one address at a time); People shows each with its kind, and
  the List view has columns for fax, the addresses and birthdays.
- **People's address books** list each account's and an organisation's shared ones (public
  folders); a click shows one alone.
- **Signatures keep sizes and typefaces:** pasted HTML's `font-size`, `font-family` and
  `<font>` become the text's size (whole points: 7.5 is 8) and typeface, sent with the message;
  the editor shows the sizes in its own font.
- **Backspace** right after a whole recipient takes all of it, as Outlook does with a resolved
  name.
- **Someone's Exchange calendar** is editable when its events' own rights say so, for servers
  whose answer about the folder doesn't.
- **Sending and automatic replies never wait behind a sync:** each account has a second, quiet
  connection for them (the main one keeps syncing), signed in with the same token; a message
  that can't go yet goes to the main connection's Outbox, and Sent Items is read after.
- **Address suggestions** under To, Cc and Bcc are as wide as the longest one, and a click
  anywhere on a row takes it.
- **A log file:** `quatrelle.log` in the data folder (the previous run's kept as
  `quatrelle.old.log`, at most 4 MB a run): accounts' statuses and errors, how long a sync took,
  what a calendar or public folder said; never a message's content or a password.
- **French:** a value filled in at run time never comes straight after « de », « le », « que » or
  another word French elides before a vowel (« de Anna »); a test checks the catalog.
- **Public folders on Exchange 2013 and later:** listing is routed to the account's hierarchy
  mailbox (Autodiscover's `PublicFolderInformation`); anything not found while there are public
  folders is asked again in the mailboxes holding their content, so their mail syncs too; a server
  with public folders that won't list them says why in the status bar.

- **Big data files** (measured with generated files: 3 GB, 9.4 GB of 800,000 messages, and
  64.5 GB of 800,000 messages with attachments):
  - Importing wrote each message in a transaction of its own, waiting for the disk each time:
    now 2,000 messages or 16 MB a transaction. 386 messages a second became about 6,000.
  - Each message was parsed twice more for its summary and preview: now the rebuilt headers
    alone, the preview from the item's text.
  - Every folder's list was held to the end, and a folder's whole list at once: now a list goes
    out a page at a time, once its messages' sources are written. Memory for the 9.4 GB file
    peaked at 624 MB (1.74 GB before); the 64.5 GB file took 13 minutes, under 850 MB.
  - The data file kept each value in a power-of-two run of pages (6.4 GB for a 3 GB file): big
    values now go in pieces that fill their pages, and everything is compressed when that saves a
    tenth (mail and lists are text). The 9.4 GB file's cache came to 8.6 GB (17.2 GB before).
  - Exporting wrote a hundred messages at a time, and the writer rewrites a folder's table each
    time: now up to 2,000 or 48 MB.
- **Big mailboxes in the app:**
  - A folder's list is kept in pages of 4,096 by number; only pages that changed are written
    (one flag in a folder of 440,000 rewrote all of it), and told which messages changed only
    theirs are made again.
  - Moving or deleting read the whole source folder again for every message, and lookups went
    through whole lists: deleting 8,000 took 65 s, now 0.2 s; marking a folder read is linear.
  - Lists kept in memory are limited (300,000 summaries besides the folders on screen), the
    least recently used let go; search keeps its word index but not every body's text (read
    again only when a query needs it, in a 48 MB cache), each word's documents in an array, and
    plain words are settled by the index: a repeated search of 800,000 messages takes 2 s (73 s
    before), its peak 2.5 GB (3.5 GB).
  - A local account's change recounted every folder (reading all of them): now the folders it
    touched; a big one keeps the counts it saved when it opens.
  - The message list's rows (and their date headings) were made again every frame: now once per
    change of the list.
- **Still to do for big mailboxes:** the first search of everything reads every body to build its
  index (75 s for 800,000 messages; an index kept on disk would save it); the reading library
  holds a big folder's table of contents while importing it (about 400 MB for 440,000 messages);
  a search matching most of a huge mailbox holds every match's summary.

- **Everyday fixes:**
  - Prefetch over Graph and EWS: an error on one message aborted the rest of the folder. It's
    skipped (fetched on open instead); an auth error, or three errors in a row, still abort.
  - Replied/Forwarded flags were set when a reply was queued in the Outbox. They're now owed,
    saved in `pending-marks.json`, and set on delivery; Edit carries them over, removing the
    queued message drops them.
  - Search: whitespace after a bare `field:` split the query into plain words. The parser now
    joins it to the next token.
  - `contact.delete` from the ribbon or the card ran without confirmation; a dialog comes first.
  - vCard 2.1 `QUOTED-PRINTABLE` values (with `CHARSET`, and `=` soft breaks) were shown raw;
    they're decoded (UTF-8, else Windows-1252 for the single-byte Western sets).
  - New mail called RequestUserAttention, which on Windows keeps the taskbar entry highlighted
    until focus returns. The system notification and the title's unread count remain.
  - Gmail: an EXPUNGE in a label folder only archives to All Mail, so permanent deletes there
    (`mail.delete` with `permanent`, a replaced or sent draft's old copy) left the message. On
    servers with `X-GM-EXT-1` they move into Trash and are expunged by the UIDs COPYUID reports.
  - Prefilled To/Cc on replies (and To/Cc/Bcc of a message pulled back from the Outbox) had no
    trailing separator, so typing appended to the last address. They end with `; ` now.
- **The File pages and the reading pane:**
  - Options was a column of radio buttons and checkboxes: now cards of settings, one a row, the
    control on the right (switches for on/off, joined buttons for a few choices). Account
    information and Open & Export use the same rows; Info's Server settings, Password,
    Signature and Remove account each have a button instead of a menu behind a tile.
  - Export: the tile and a row of address buttons both exported (the first account unless one
    was clicked). One list of accounts now, beside one Export… button; the file is named after
    the account's address (it was "Mail.pst" for an account with no display name) and Save as
    offers Outlook data file (*.pst).
  - The Outbox/Export icon had a stray stroke (its tray's edge drawn closed); From's menu showed
    "▾" as an empty box (no such glyph in the system fonts): drawn now.
  - To, Cc and Bcc: a suggestion clicked lost the box's focus on the button's release, so the
    next address needed another click. The box keeps the cursor now.
  - Print wrote its PDF to a temporary folder: it asks where it goes, then opens it.
  - Ctrl+A in a message's text selected the whole message list as well; with text selected
    there, Ctrl+A and Ctrl+C are the text's. In the attachments, Ctrl+A selects them all and
    Ctrl+click picks some or lets one go, and a click elsewhere or Esc lets go of them all; several
    selected save together (`attachment.saveAll` with `indices`).
  - Rules: `rules.export` and `rules.import` (Open & Export, and the Rules dialog), Quatrelle's
    own file, each rule's account by its address (one this computer doesn't have comes in off).
    The Rules dialog shows a rule a line, scrolls, has a find box past six rules, and Run all.

### v0.17 — Copy and paste, and public folder contacts
- **The clipboard:** nothing could be pasted (a signature copied from Outlook, or text into any
  box) or copied out since egui 0.37, which made the clipboard a feature of eframe's own, left
  out with its default features. It's named now, and a test checks it stays named. Seen in the
  app: text pasted into the search box, a formatted signature copied from Word pasted with its
  sizes, typefaces and colours, text copied out reaching the system clipboard.
- **Public folder contacts and calendars:** Exchange answers FindFolder with each folder in an
  element of its kind (`Folder`, `ContactsFolder`, `CalendarFolder`, `TasksFolder`,
  `SearchFolder`) and only `Folder` was read, so the organisation's shared address books and
  calendars were passed over without a word. Every kind is read, in the answer's order (the
  mailbox's own folder list now pages by the right count too). The fake Exchange answers the
  same way, which its public folder test failed on until then, and the log says how many public
  address books and calendars were found.

### v0.18 — Shared mailboxes and the contact card
- **Shared mailboxes (Exchange):** none showed, and none could be added. The ones Autodiscover
  names (`AlternativeMailbox`, delegate and team mailboxes the account has full access to; an
  archive isn't one, a legacy name is resolved to its address) open under the account by
  themselves; others are added by address in Info › Account settings › Shared mailboxes, and
  removed there. Each is listed with its `Mailbox` and the `X-AnchorMailbox` header, its mail
  folders only, under its name (the address too when two share one); one with no access is
  logged and passed over. The fake Exchange has shared mailboxes, and its test lists and syncs
  them. Not yet: Exchange Online accounts connected through Microsoft Graph.
- **The contact card:** From, To and Cc names in a message's header are links: a click opens a
  card with the name, the address (which starts a message to them), Send email, Add to contacts
  or Edit contact, and Copy address; right-click has the same. Add to contacts opens a new
  contact with the name and address filled in. `mail.new` takes `to`.
- **Enter in one-field dialogs:** the password, shared calendar and shared mailbox dialogs gave
  the field its focus back before looking for the Enter that ended input, so only the button
  submitted them. A headless test presses Enter.
- **A removed account's data file stays:** removing an account deleted its `.quatrelle` file
  with all the mail in it. Outlook leaves a removed account's `.pst` on disk (Microsoft: removing
  one only disconnects it), and so does Quatrelle now: the file is closed and no one's, the
  Remove dialog names it, and the notice says where it is. The same address added again gets a
  file of its own (`address (2).quatrelle`), the kept one untouched; Open & Export's picker
  starts in Quatrelle Files, and the kept file opens there as a mailbox of its own. A file that
  failed to open, and an account moving to Graph (starting again from the server), still go.

### v0.19 — Shared mailboxes of their own, and SMTP's own sign-in
- **A shared mailbox is a mailbox of its own:** it showed as a folder inside the account's
  mailbox, its Inbox drawn as any folder. As Outlook, it now comes after the account's folders
  under its name, with an arrow that collapses it (its unread mail beside the name then), and its
  Inbox, Drafts, Sent Items… with their icons and in their places; pinned to Favorites, a folder
  says whose it is. Each folder knows the mailbox it's in and the role it has there (asked of
  Exchange in one GetFolder); its own role stays Other, so the account's Inbox, notifications and
  rules aren't taken for the shared one's, and its top and special folders can't be renamed,
  moved or deleted. Its menu has Send / Receive, New folder, Remove (one added by hand) and Add
  shared mailbox, which an Exchange account's menu has too. A tester who couldn't find
  "Shared mailboxes" was on v0.17, before it was added to Info › Account settings.
- **Exchange's folder names:** a mailbox made in Dutch showed "Inbox", "Sent Items"… where Outlook
  shows the names Exchange gave them ("Postvak IN", "Verzonden items"). Special folders from
  Exchange (EWS and Graph) keep the server's name, shown as it is rather than translated; IMAP and
  JMAP folders are as before.
- **Messages from other folders in a conversation:** the conversation above a message lists its
  messages in the same mailbox's other folders too (your answers in Sent Items, what was filed
  away), greyed and indented with their folder's name, from the mail kept on this computer; never
  Deleted Items or Junk. The open folder's list and counts stay its own, and so does what's done
  to a conversation from the list. View › Conversation settings › Include mail from other
  folders (also in File › Options › Mail) turns it off.
- **The conversation above a message:** the reading pane listed every message of a conversation
  above the one opened even when the list wasn't grouped by conversation, and nothing turned it
  off. As Outlook, it shows only while View › Conversations is on, and turning that on or off
  changes the open message at once.
- **The outgoing server's own sign-in (issue #3):** IMAP or POP and SMTP shared one user name and
  password, so an account whose servers sign in differently couldn't send. Add account and Server
  settings have "The outgoing server has its own user name and password"; its password is kept in
  the keychain apart from the account's and never in Quatrelle's files, stays when left empty in
  Server settings, and is forgotten with the account. Sending without it says where to enter it
  rather than signing in as the IMAP user; a test checks the SMTP server sees its own user.

### v0.20 — A window on every Windows PC
- **No GPU, no window:** on some Windows PCs without a GPU the app never showed its window. The
  process stayed in the background, kept later launches out (its data files were open: "open in
  another copy of Quatrelle") and crashed when Windows shut it down. wgpu started Vulkan and
  OpenGL as well as DirectX 12; without a GPU those load only leftover or overlay drivers and
  Windows' OpenGL 1.1 software renderer, while DirectX 12 works through WARP. On Windows only
  DirectX 12 starts now, and Quatrelle picks the adapter: a real GPU first (discrete, or
  integrated with `WGPU_POWER_PREF=low`), WARP when there's none, all of them and the choice in
  `quatrelle.log`. Shaders are compiled with FXC, part of Windows, rather than any
  `dxcompiler.dll` on the search path. `WGPU_BACKEND` still overrides it, and
  `WGPU_FORCE_FALLBACK_ADAPTER=1` draws with WARP.
- **A window that can't open says why:** an error or a panic while the window opens shows a
  message box with the reason, what may help and where the log is, and the process ends.
- Checked on a PC with an RTX 4070 Ti SUPER, an integrated Radeon and WARP: the GPU draws (185 MB
  of its memory, the others none); forced, WARP draws the whole window (200 MB on the Basic
  Render Driver); with no adapter, the message shows and the process exits on OK.
- **What the other Craft apps learnt:** their fixes to shared ground (graphics start-up,
  Windows, Linux, packaging) were read across sixteen repositories and checked against
  Quatrelle; the ones that applied are in:
  - the device asks for the adapter's own limits and whole texture size (a GPU short of egui's
    fixed limits, or a window wider than 8192 pixels, ended the start); after its first frames
    a wgpu error is logged rather than ending the app; Intel Macs leave out wgpu's indirect-call
    validation, which Metal's Intel compiler aborts on; Linux draws on the desktop's GPU;
  - on Windows a window saved maximized no longer appears, vanishes and appears again at
    start-up (measured 6 times in 6; now shown once, maximized, through the patched winit);
  - on Linux the window opens through XWayland when there is one, so attachments drag in and
    out on Wayland desktops (a stale `DISPLAY` opens on Wayland), and clipboard reads give up
    after two seconds instead of freezing the window while another app hangs;
  - the DMG is built with `hdiutil create`, as `makehybrid` left Finder information on the app
    that `codesign --strict` rejects, and the MSI says Quatrelle needs Windows 10 or later
    rather than installing an app that can't start on 7 or 8.
- **WordCraft, PdfCraft, DeckCraft and GridCraft, every change to their desktop glue:** the
  four closest siblings' 367 commits to their desktop apps, packaging and build tools were read
  one by one (not by keyword), and these adopted:
  - winit 0.30.13 as PdfCraft carries it (now storytold/winit, the fork the apps share): a
    window dragged to a monitor with another scale on Windows 11, input methods on Windows
    (Korean), X11, Wayland and macOS, and windows created maximized;
  - windows come back on screen when their monitor went, and fit a screen smaller than they were;
  - an argument that isn't Unicode no longer ends the app or the CLI before they start, messages
    on start-up can't panic on a broken standard error, and quitting on macOS no longer crashes;
  - `quatrelle.exe` declares per-monitor DPI awareness;
  - files handed to other apps (an opened attachment, video frames) go in a folder of the user's
    own, not in a shared `/tmp`.
  Looked at and left: OpenGL fallbacks (DirectX 12 with WARP covers a PC without a GPU),
  egui's keyboard zoom (Quatrelle binds none of its keys), GridCraft's damaged-font guard
  (egui 0.37 skips such a font; a test keeps it so), links (Quatrelle already opens only web and
  mail links), single-instance hand-off and portable mode (features of their own), WordCraft's
  built-in file browser for Linux desktops without a file chooser (a feature of its own), and
  app-specific fixes.
- **Calendars from issue #1, each reproduced first** (a fake Exchange with two accounts, a Dutch
  mailbox, a shared mailbox's calendar and a Teams meeting as Teams writes it):
  - every account's own calendar was "Calendar" in one colour; with several accounts they're
    listed under each one's address, an account's own calendar in the account's colour (its
    events too) and named as the server names it ("Agenda"); side by side, two of one name say
    whose each is;
  - a shared mailbox's calendar never showed; it's read with the mailbox, named after it,
    editable as its rights say (one not shared with the account is passed over quietly);
  - a meeting's links couldn't be opened from its notes; Join meeting opens its Teams, Zoom,
    Meet or Webex link (Graph's `onlineMeeting.joinUrl`, else the first meeting link in its
    body, read whole from the HTML: the text's footnotes cut a 904-character link to 395), and
    its notes' links are listed to open;
  - a meeting in two calendars at once didn't open (a click started a new event behind it).
- **Check for updates (File › About):** the newest release from GitHub (pre-releases included,
  and a later test build of this version told by the build's commit), Download offering this
  system's installer (or the release page on Linux), What's new; nothing installs by itself.
- **A Microsoft 365 sign-in kept on Windows (issue #5):** "the sign-in couldn't be kept in the
  keychain: password encoded as UTF-16 is longer than platform limit of 2560 chars". Credential
  Manager holds 2560 bytes an entry and the keyring crate wrote UTF-16, so nothing over 1280
  characters fit, and a Microsoft refresh token is about 2,000. Reproduced on Credential Manager;
  a secret is now kept as UTF-8 over as many entries as it needs (earlier passwords still read,
  leftover parts removed), tested there growing, shrinking and removed.
- **Online only, and a portable copy that leaves nothing behind (issue #4):** asked for to run
  Quatrelle from a USB stick or on a shared PC with no mail left there, and without downloading
  thousands of messages. Reproduced first: one IMAP account, five messages, twenty seconds, and
  its data file (557 KB) held every subject and body; the password was in Credential Manager.
  - **Online only, per account** (Add account, Account settings, File › Options › Mail): the
    store holds that account's folders, lists, message sources, changes waiting for the server,
    Outbox, calendars, contacts and notes in memory (`Store::set_online_only`); turned on, what
    was kept comes into memory and its data file goes; turned off, it's written out again; at
    start it's held in memory from the outset (a data file left by a crash goes). Nothing is
    downloaded in full ahead of reading: a message comes when it's opened. Its snoozed mail is
    remembered without the subject, its notifications name neither sender nor subject (Windows
    keeps them), and attachments opened with other apps go from the temporary folder when
    Quatrelle closes. Not for POP, whose mail has no other home, nor the sample mailbox. As
    Thunderbird's "Keep messages for this account on this computer" off, the list still comes
    from the server at each start.
  - **Portable** (the Craft apps' scheme, as PdfCraft and PhotoCraft): `portable.txt` or
    `Quatrelle.portable` beside the app (beside the `.app` on macOS) keeps the account list,
    the window's state, the log and the data files in `QuatrelleData` there; passwords and
    sign-ins stay in memory (asked again at the next start), nothing goes to the registry, and
    a new account starts with Online only ticked. A folder that can't be written turns it off
    and says why. The Windows portable zip ships `portable.txt`.
  - Checked with the app against a fake IMAP server: online only, the mail listed and opened,
    the app killed, and none of its subjects or bodies anywhere in the data folder; portable,
    `%APPDATA%`, Documents, Credential Manager and the registry the same before and after.
    Turning online only on for an account that already kept mail removes its data file, but
    the disk may still hold what the file held until it's overwritten: for no trace at all, add
    the account with Online only ticked. What another app has open (an attachment in Word) stays
    until that app lets it go, and what Windows keeps of its own (its search index, if the
    data folder is indexed; the GPU driver's shader cache) is outside Quatrelle's reach.

### v0.21 — Finding the mail that isn't here
- **Search reaches the server:** a search only looked at what this computer kept, and what it keeps
  is bounded (a thousand headers and forty bodies per folder by default), so a word in an old
  message — a February 2005 one, here — found nothing. The search now also asks Exchange's own
  index (`FindItem` + `QueryString` over every folder of the account, two hundred hits at most),
  and its findings are merged with the local ones as Outlook merges them: shown after them, once
  each (same message, same row), cleared with the next query. A hit can be read, kept, and marked
  read or moved like any other: its item id is numbered as a sync numbers it, and that numbering
  is saved.
  - The query goes to the server in its own words: the words themselves, and the fields both
    understand (`from:`, `to:`, `subject:`, a phrase in quotes); what only the local index can
    answer for (`is:unread`, `keyword:…`, a negation) stays here rather than being sent as
    nonsense.
  - IMAP accounts ask their server's own `SEARCH` too (the words anywhere, `from:`/`to:`/
    `subject:`/`body:`, unread/flagged/keywords, a leading `-` as `NOT`; a word outside ASCII as a
    UTF-8 literal). A hit older than this computer's window is fetched into its folder so it can
    be opened. Searching all folders asks the biggest first and stops at eighty folders or five
    seconds; JMAP accounts and the browser still answer from this computer alone.
### v0.21 — One Quatrelle at a time
- **Started again, the running Quatrelle comes forward:** a second launch (a second click on the
  taskbar or Start, a shortcut, a `mailto:` handler) opened another window on the same data,
  whose accounts' data files were open in the first ("open in another copy of Quatrelle"), and
  its log replaced the running one's. Now the first Quatrelle on a data folder listens on a
  socket in the user's own scratch folder, named after the data folder and the Windows session
  or display, and a later launch on that data asks it to show its window and leaves before it
  touches anything. The window comes out of the taskbar and in front (on Wayland it asks for
  attention, as it can't put itself in front), handled while minimized too. Another data folder
  is another Quatrelle. Launches started together take turns, a socket left by a crash is
  replaced, and any failure leaves the launch a window of its own, as before. As PdfCraft does
  (`single_instance.rs`); macOS, where Finder already brings a running app forward, gets it for
  launches from a terminal or a script.
- Checked in the app: the first window minimized behind Notepad, a second launch leaves in 181 ms
  and the window is restored and in front; after a clean close or a kill, the next launch opens.
- **Shared mailboxes as mailboxes of their own (issue #1):** a shared mailbox an account opens
  was listed under that account, in the folder pane and the calendar. Each is now a mailbox of
  its own there, after its account at first, and moves as an account does (drag its heading, or
  Move up and Move down in its menu); the order is kept with the settings, and the calendar
  list follows it, each shared mailbox's calendar under its own name.
- **Invitations that read, dialogs that fit (issue #1):** an Exchange invitation's notes came as
  Exchange makes HTML text, each link written after its words in angle brackets, and showed so
  in the notes box, long Google links and all; the dialog grew taller than the window, its title
  and buttons off screen (a 2160-pixel screen at 150%). The notes now read as the invitation
  does: each link under its words (`Join with Google Meet`, `View all guest info`, a guest's
  name, Google's Yes, No and More options), long addresses shortened, phone links as text, with
  Edit notes for the box. Every dialog stays within the window, what doesn't fit scrolling.
- **Mail past what's kept (issue #4):** past the newest 1,000 a folder keeps (File › Options),
  nothing could be seen or searched. The end of a folder's list now says how many more its
  server has, with Show more (as many again, kept for that folder across syncs:
  `windows.json` with the account, for every kind of account); the end of a search has Search
  the server, which asks IMAP servers (`UID SEARCH`, UTF-8 words as literals) in the folders
  searched, and what they find comes into those folders' lists and the results, found by words
  in mail not downloaded too. Bringing in older mail takes the newest of what isn't kept, so a
  message found by searching doesn't leave a gap.
- **Online only made clearer (issue #4):** its explanation now says that sending goes straight
  to the server, that only mail that can't go yet waits, and which calendars, contacts and notes
  stay (those on a server) and which go (those kept only in Quatrelle). Closing with unsent mail
  or changes not yet on the server of an online-only account asks first. An account with no
  password kept (a portable copy's) asks for it when Quatrelle starts, once. File › Options says
  where the account list and settings are (the app folder, not the data files' folder in
  Documents, where 3dluvr looked).
- Checked in the app against fake IMAP (1,500 messages, online only) and Exchange servers: the
  shared mailbox moved above its account, in the calendar list too; the Google invitation read
  with its links, the dialog scrolled to its Save; Show more brought the 501 others; Message 120,
  not kept, found by Search the server and opened; offline, a flag change made closing ask, and
  Close anyway closed; a portable copy asked for its password at its second start.
- **Searching the server for every kind of account (gap #7):** Search the server asked IMAP
  servers only; an Exchange, Microsoft 365 or JMAP account said it couldn't. Each now asks its
  server its own way: JMAP an `Email/query` filter (`text`, `from`, `subject`, `NOT`, the `$seen`
  and `$flagged` keywords), Microsoft Graph `$search` (KQL, the whole quoted) or, for the read and
  flag state alone, `$filter`, and EWS a `QueryString` (AQS) or a `Restriction`. What a user types
  can't break out of the query (quotes and backslashes dropped, XML escaped). What's found stays
  in its folder past the newest kept, as IMAP keeps what it fetches: each sync checks the server
  still has it there and follows its read and flag state, and drops it when it's gone. The
  browser searches JMAP servers and shows more too (its own `windows.json`).
- **JMAP folders kept no more than one request's worth:** a JMAP folder kept at most the server's
  `maxObjectsInGet` messages (often 500, 100 on some), whatever it was to keep, so Show more
  showed nothing more. The newest are now asked a page at a time.
- **The reading pane's header in a narrow pane:** the date ran over the sender's address; it now
  keeps its room, or goes under the sender when the pane is too narrow, and Reply, Forward,
  Print, Save and More wrap instead of being cut off.
- Checked in the app against a fake Exchange server (1,500 in a folder, 1,000 kept): Message 321
  found by Search the server and opened; a second search and a sync kept it; Show more brought
  the other 499; a query of quotes, a backslash and `]]>` asked without an error. And in the
  browser against a fake JMAP server (601 in a folder): 300 kept (100 before), Search the server
  and Show more (all 601).
- **Edits made mid-sync:** the pool handed a flag change, move or delete to the account
  thread, which only picked it up after a full sync (minutes on a big Exchange mailbox). Until
  then a folder refresh could repaint the old state, and quitting discarded the job. The pool now
  writes the edit to the cache and `ops.json` itself; the thread uploads between folders and
  re-applies queued edits to any folder it refreshes. `write_atomic` gives each call its own
  temporary file, since two threads may now write the same file.
- **Graph `$batch`:** the immutable-id preference was sent only on the outer request, so batched
  message fetches returned ids in the other format; the next sync didn't recognise them and fetched
  again, and server-search hits vanished. Every entry now carries the header. Batches shrink to 4
  entries and 429 entries are retried after `Retry-After`. When more than 20 messages are new, the
  summaries come from the listing instead of one request per message; the downloaded source later
  supplies threading and importance.
- **Message windows:** saved geometry went into the viewport builder every frame, and since all
  message windows share one saved place, moving one pulled the others onto it. Geometry is now
  applied only as a window first appears.
- **Exchange calendars and contacts:** several non-recurring appointments with the same UID were
  merged into one (now `<uid>/<start>`); a birthday saved without a year showed the placeholder
  1604 (now "20 February", and saved back with the placeholder); folders with
  `PidTagAttributeHidden` set, and their subfolders at any depth, are no longer listed.
- **Connecting:** the two address families alternate, each attempt limited to 3 s unless it's the
  last candidate, and IPv4 leads after an IPv6 miss; a connection whose exchange failed is never
  reused; the account reports Online as soon as mail is done, with calendars and contacts after.
- **Test builds update themselves (v0.22):** File › About only linked to a newer build. A build
  from the unsigned test-build workflow now checks for the next one shortly after start and about
  hourly, downloads the installer matching how it was installed (Windows `.msi` or portable
  `.zip`, macOS `.dmg`, Linux `.AppImage`), accepts it only if its size and SHA-256 match the
  release's record, and installs it as Quatrelle closes, or at once from **Restart to update**
  (status bar, File › About). `.deb`, `.rpm`, Flatpak and FreeBSD copies keep the Download link.
  `QUATRELLE_NO_AUTO_UPDATE=1` turns it off. Releases update themselves too, once signed:
  `docs/updates.md`.

### v0.22 — Outlook's everyday tools
- **Reminders:** an event's reminder (Outlook's list, None to 2 weeks; 15 minutes for a new
  one) is the VALARM it carries, kept by CalDAV and mapped to Exchange's and Graph's own
  fields. When one comes due a Reminders window opens (each with its time and how soon,
  overdue in red; Dismiss, Dismiss All, Open Item, Snooze from 5 minutes to a day or "0 minutes
  before start") and a desktop notification is shown once. Answers are kept per occurrence.
- **Junk Email lists:** Block sender, Never block sender and Never block sender's domain (the
  ribbon's Junk drop-down and the message's menu), and both lists in File › Options. Blocked
  senders' mail goes to Junk as it arrives; safe senders' mail filed in Junk by the server comes
  back to the Inbox, and their pictures load. Not junk can also trust the sender.
- **Clean Up:** Clean up conversation and Clean up folder (Delete drop-down) move to Deleted
  Items each message a later reply in its chain quotes in full, as whole words; never one
  unread, flagged, pinned, categorized, not downloaded, or with attachments the reply lacks.
  Undo brings them back.
- **Search Folders:** saved searches in the folder pane (unread, flagged, important,
  categorized, with attachments, large, pinned, from specific people, or any search), over every
  folder but Deleted Items and Junk. The search language gains `larger:`/`smaller:` and lists
  in `from:`/`to:`.
- **Quick Steps:** named sets of marks and one move, from the ribbon, a message's right-click
  menu or Ctrl+Shift+1 to 9. A step can also mark follow-up complete and open a reply, reply-all,
  forward or new message in a window, filled in (nothing is sent; one message only). Four ready-made
  steps (forward to my manager, write to the team, handled, reply then delete) are added the first
  time the menu opens and ask for their address or folder at the first click.
- **Calendar:** the Work Week view (Monday to Friday).
- **Writing:** Insert date & time (written out, as numbers, with the time, or the time alone)
  and Word count (words, characters with and without spaces, paragraphs, lines; the selection's
  when there is one).
- **Reliability found on the way:** settings are saved every few seconds when they change, not
  only on a clean close; the log's terminal echo and the CLI no longer panic when their output
  is gone; the ribbon drops labels from its end when the window is too narrow for them; Junk's
  high-water mark is set when the folder is known; changes made with `quatrelle-cli run` now
  reach the server with the next `sync` (they were dropped).
- **Several messages at once:** New mail, Reply or Forward while a message is being written
  opens another window, as Outlook does; the first stays open (it was dropped, unsaved). Each
  window keeps its own selection and undo, and its dialogs show in it. Closing Quatrelle with
  messages written asks to save them; saved, each is kept on this computer at once and filed in
  Drafts on the server at the next connection.
- **Notifications from a portable copy** say Quatrelle when an installed Quatrelle is on the
  computer (its Start menu shortcut is what Windows goes by); a portable copy alone still shows
  under Windows PowerShell's name, since naming it would mean writing to the registry or the
  Start menu.
- **Motion:** hovers and selections ease in and out (ribbon buttons, folders, messages; the
  selection bar grows from its middle), the ribbon tab's underline glides to the tab chosen, the
  folder pane slides between its full and minimized widths, a message just opened fades up into
  the reading pane, and notices slide in and fade away. Coming in decelerates, leaving
  accelerates, in 100 to 250 ms, on cubic Bézier curves solved in `motion.rs`. Play animations
  (File › Options) turns it all off, egui's own fades and smooth scrolling included. The
  ribbon is one height on every tab, so switching tabs no longer nudges the window below.
- **Issue #4 again, on Dovecot:** Show more did nothing there. A server with QRESYNC (Dovecot
  has it) syncs a folder from what its `SELECT` says, and that way never took in the larger
  window; both ways now do. Search the server searched each folder whole in one `UID SEARCH`,
  showed nothing until every folder was done, and went on after Esc (Dovecot reads every
  message when it has no text index). A folder is now searched newest first, a range of message
  numbers at a time (`UID SEARCH 2501:3000 TEXT …`, the ranges growing while the server answers
  within a second and shrinking past four), what each range finds shown at once; clearing the
  search box, a new search or leaving the folder stops it between two ranges, and the account
  goes on with its other work. JMAP, Graph and EWS show theirs a folder at a time and stop the
  same way, in the browser too.
- **The search box, as Outlook's:** where to look on its left (Current Folder, Subfolders,
  Current Mailbox, the default, or All Mailboxes; kept for the next searches, and in the
  Search tab and the list's header too); the last ten searches drop down from it (kept on
  Enter, a pick, or leaving the box with a search in it, never every word typed; Clear recent
  searches; in memory only while an account is kept online only, since what's searched for
  tells what the mail says); and Advanced search under the chevron on its right (words, From, To, Subject,
  message text, has attachments, unread, flagged, high importance, and other terms kept as
  written), filled from what's in the box and written back to it.
- **Attach Item and message headers:** Attach Item, beside Attach File in the message's ribbon,
  sends a message (its source, an `.eml`), a contact (a `.vcf`) or an appointment with its
  changed occurrences (an `.ics`) along as a file, chosen from a folder, the address book or
  the calendar on this computer, words typed narrowing them. Message headers (the reading pane's
  ⋯ and the File page) shows the open message's header lines, with Copy, as a message's
  Properties do in Outlook. Save as… in the list's right-click menu saves the messages selected
  as `.eml` files: one where asked, several in a folder, each under its subject (or as Outlook
  message files, since 1.16).
- **Microsoft 365 categories, Focused and Other from the mailbox (1.15):** a category put on in Outlook
  shows here with its colour, one put on or taken off here goes to the mailbox and leaves the others;
  those kept on this computer before stay, and go with the next change of their message. A message
  is moved to Focused or Other alone, or its sender always.
- **Exchange categories as Outlook keeps them:** a category put on a message in Outlook shows here,
  one put on here goes to Exchange (by its name, as Outlook writes it), and taking one off goes
  both ways; Outlook's master category list gives each category its colour (all 25 of Outlook's:
  the palette has Quatrelle's eight and Outlook's others) and adds the ones not made here. Pins
  and Quatrelle's other keywords stay on this computer.
- Checked in the app against Dovecot 2.3 in Docker (3,000 messages, 25 kept, online only),
  the build before the fix first: Show more sent `SELECT … (QRESYNC …)` and nothing else, the
  list still 25; now it fetches the next 25 (`UID FETCH 2951:2975`), 50 shown. Search the server
  for "needle" asked `UID SEARCH 2501:3000`, `1501:2500`, `1:1500` and showed its 30.
- Not done: Copy Folder, Read Aloud, and spell checking
  (needs a dictionary Quatrelle can ship). IMAP METADATA (RFC 5464, suggested on issue #4) is
  for annotations on mailboxes, not for searching; a server's own text index (Dovecot's FTS) is
  used by the same `SEARCH` without Quatrelle asking anything else, and a fuzzy search (RFC 6203)
  is left for when a server that offers it can be tested.
- **Folder Size** (File › Info and a folder's Properties): each folder's size here (Local Data)
  and on Exchange (Server Data), its items and its size with its subfolders', the mailbox's
  limits where the server tells them; Exchange 2016 tells none over EWS.
- **Certificates from the Exchange address book:** encrypting to someone who never sent signed
  mail looks their certificate up (`ResolveNames`, `UserSMIMECertificate`/`MSExchangeCertificate`).
- **Outlook's copy of the rules:** when Exchange refuses a change because of it, the Rules dialog
  offers to replace it (`RemoveOutlookRuleBlob`), saying what's lost. Known from the list of the
  rules (`OutlookRuleBlobExists`), a rule made elsewhere is turned on or off, changed or deleted
  after one question, the copy replaced first (#214). One from people (named by their address or,
  inside the organization, by their name) or with several words is changed here too, written over
  what the server has: what wasn't changed goes back as the server wrote it.
- **Assistant:** a language model the user sets in Options (an OpenAI-compatible
  `chat/completions`: Ollama, LM Studio, vLLM, OpenAI, Mistral…; the key in the keychain; the
  Options say the text of the messages asked about is sent there). An `http://` address reaches
  only this computer or a private network (127/8 and `::1`, 10/8, 172.16/12, 192.168/16,
  100.64/10, 169.254/16 and fe80::/10, fc00::/7): what its name resolves to is checked at each
  connection and each redirect, and connected to as checked; a server on the internet takes
  `https://`, and is refused in words otherwise, nothing sent. Its address, then its key,
  then the model: picked from the ones the server lists (`GET …/models`, asked again when the
  address or key changes, or with the button beside), or typed. In the reading pane:
  Summarize (the whole conversation for a message in one), Suggest a reply (then Reply with this
  text), File it (one of the account's folders and categories, as buttons); the answer closes
  with the cross at its top right, unused. In the message
  window's Review tab and the reading pane's bar: Rewrite the text written (correct, shorter, more
  formal, friendlier, in English), the selection alone when there is one. What Markdown and the
  editor can carry comes back — emphasis, code, lists, headings, links, colours, sizes, pictures —
  the rest takes the part's common look; Use is one undo step and refuses if the part changed.
  Azure OpenAI's own addresses and key header aren't.
- **A reply in the reading pane, as Outlook's:** reading another message (or opening another
  folder) sets it aside in Drafts and shows that message; read again, its message brings the
  reply back as it was left (one left as it came, nothing typed, goes). Pop out and Discard are
  buttons above it; Discard takes its copy out of Drafts too. A draft in Drafts opens to carry on
  writing it (double-click), its message found again by its `In-Reply-To` (marked Replied once
  it's sent). A message a reply waits for is marked `[Draft]` in red in the list, as Outlook's
  (from the replies set aside and each account's Drafts, by `In-Reply-To`: read from a draft's
  source, which a server's Drafts downloads with its list). A server account's copies go by one
  `Message-ID`, found in Drafts by it once listed: replaced at each save, and gone once the
  message is sent (they stayed). A message being written is also saved on its own every few
  minutes while it changes (File › Options › Mail › Save drafts as you write), as Outlook saves
  items not sent yet; on an IMAP server without UIDPLUS each save leaves the copy it replaced
  marked deleted until Drafts is expunged, so save less often there.
- **The original quoted under a reply** has its header in the interface's language (`De :`,
  `Envoyé : lundi 26 octobre 2026 10:07`…); the subject keeps `Re:` and `Fwd:`, which every mail
  program reads.
- **The reading pane's header stays put** while the message scrolls under it, as Outlook's: the
  subject, who it's from and to and when, what's to know about it and Reply… (it scrolls itself
  past nearly half the pane, a long list of recipients).
- **A table of figures stays a table:** four columns or more of text are laid out as a browser
  lays them out, each column as wide as its content, the table as wide as they are, scrolling
  sideways when it's wider than the pane, as Outlook shows it. Their cells went one under the
  other (no column of twelve could be 140 wide). Only a layout's two or three columns squeezed
  narrower than that stack now; one the message asks narrow (a signature's logo) no longer does.
- **Webex messages** (`docs/webex.md`, sections 8 to 10): a module beside Teams and Talk, off until
  switched on in File › Options › Webex, with the meetings' sign-in and more permissions. Spaces and
  one-to-one conversations are read from a copy on this computer and written in: bold, italic, mentions,
  answers, edits, deletions, new conversations, files both ways, notifications, unread and favourites kept
  here, offline reading and an outbox. A message whose answer was lost is looked for, and said not
  to be confirmed when it isn't found; what isn't sent is always shown.
- **Webex Meeting makes a real meeting** (`docs/webex.md`): the button's click schedules a meeting
  on the user's Webex site through its REST API (title, times, time zone and repeat from the
  appointment; link, number, password and video address from the answer); the
  Webex rooms (several, kept in Options › Webex; a room's link and lines go into the appointment,
  and its `CONFERENCE` line into the calendar) stay as choices in the button's menu. The user's own
  integration (client id and secret in Options, the secret and refresh token in the keychain,
  redirect port 53683). Saving the appointment updates the meeting, deleting it deletes the meeting,
  a window closed unsaved deletes the one it made; only events the user organizes are followed, and
  guests get no second invitation. The id rides on the event in iCalendar, EWS and Graph.
- **Teams with people outside the organisation** (`docs/teams.md`): a conversation begins with a whole address
  typed, or with someone met in another; a refusal says its two causes and offers Teams' own page or a mail.
  A file is shared with each person outside apart: those OneDrive refuses are named, nothing is posted, and
  the file's page or a mail with it are the ways out; an option keeps files inside. Whoever writes first from
  outside is said by the address Teams gives, with what doesn't add up, and nothing goes to them nor opens
  before they are accepted. An appointment chooses who comes in to its Teams meeting without waiting and who
  presents, and opens the meeting's conversation. What an AI agent asks to do in Teams is said in words, with
  everyone outside by name and address.
- **Teams meetings from the calendar** (`docs/teams.md`): a Teams Meeting button in the appointment
  window makes a standalone Teams meeting through Microsoft Graph (`/me/onlineMeetings`) for a
  calendar that isn't a Microsoft 365 mailbox, and writes the link as the place, a block in the
  notes and the conference. The permission `OnlineMeetings.ReadWrite` is asked for apart, at
  **Authorize Teams meetings**, never at the conversations' sign-in; File › Options › Calendar can
  make every meeting with guests a Teams meeting. Saving the appointment updates the meeting,
  deleting it deletes the meeting, a window closed unsaved deletes the one it made; only events the
  user organizes are followed, and a Webex meeting and a Teams meeting exclude each other. The id
  rides on the event in iCalendar and EWS. Links and values from Teams' answer are checked first. In
  a Microsoft 365 mailbox's calendar the appointment itself is marked, and Exchange Online makes the
  meeting as it's saved.
- **A damaged Outlook data file can't end Quatrelle:** the `.pst` reader is now a fixed copy of
  `outlook-pst-rw` (the owner's `dgaudin/outlook-pst-rs`, MailCraft's `craft/rw-1.2.14` branch),
  one crate that reads and writes. A data, subnode or B-tree page that points back at itself is
  an error, where the stack overflowed and the whole program ended (no `catch_unwind` catches
  that); a value, a table's rows or a heap is read up to the size it declares, so blocks named
  over and over (a 525 KB file fanning out to 3.8 GB) add nothing past it, and a value declared
  over 256 MB is an error before any of it is read. Attached messages (`PtypObject`) and
  zero-byte files come in; both were left out.
- **Exchange's online archive, read from the server (first lot):** an Exchange account's archive
  mailbox (Outlook's "Online Archive", which Autodiscover names) shows as a tree of its own
  under the account, after its folders and shared mailboxes. A folder of it is read on the
  server when it's opened (its newest few hundred, then a page at a time), a message when it's
  opened, a search in the folder on view; nothing of it is synced in the background, listened
  to, or written to this computer (the store holds its folders in memory), and its Inbox or
  Sent Items are never taken for the account's. A search of the mailbox or of every mailbox
  doesn't look there, as in Outlook. The fake Exchange has an archive mailbox, and its tests
  read a folder of twenty thousand messages a page at a time.
- **A message's text selects as one text** (adapted from upstream `0eeb5d6a` and `eb02aee6`): a
  formatted message is drawn in pieces (a line's words, its bold words and links, a table's cells,
  a quote, a right-to-left line, a long text's blocks), and each was an egui label with a
  selection of its own: Ctrl+A took only the piece clicked, Shift with the arrows (Home and End
  too) went to the message list instead, and a selection dragged past the top or bottom of the
  reading pane neither scrolled nor grew; a message's own window was the same. A plain message
  was a text box that couldn't be typed in, whole but on its own. The pieces are now one text with
  one selection (`reading/body/text_selection.rs`), in the reading pane and in a message's own
  window, for every kind of body (plain, formatted, tables, quotes, right to left, a long text in
  parts, a message whose text came first): Ctrl+A selects the whole message and a copy has it in
  reading order, a line break between lines; Shift with the arrows, Home, End and Ctrl goes on
  across lines and blocks and keeps its end in view; Shift+click, double- and triple-click work
  across them; a drag held at or past the view's edge scrolls, faster the farther out (not on the
  last line before the edge), the wheel scrolls during a drag, and the selection keeps growing
  either way; the shading of a line of several pieces runs on without a seam. The scroll bar
  beside the text leaves the selection as it is. Clicked into, the text has Ctrl+A, Ctrl+C and
  Shift with the arrows; a click in the message list gives them back to it (Ctrl+A there selects
  every message), and so does another message shown in its place. A message's own window gives
  them to its text from the start. On a touch screen a finger dragged over the text scrolls it.
  The find bar's finds, plain text's addresses (links opened with a click), pictures and the
  right-click copy of right-to-left text are as they were.
- **Network input, after a security review:** server settings found from an address through
  DNS records alone (a mail exchanger or an SRV record leading off the address's domain, which
  anyone on the network can answer) are shown in the Add account dialog and wait for a tick
  before Connect; the command line wants `--accept-found`; what the domain says over HTTPS in
  its own name, and the ISP database about it, are taken as before. A server without
  encryption is never taken from a found configuration. DNS queries have random ids and take
  an answer only for the question asked. CalDAV and CardDAV send the password only to a server
  that asks for it, on a site of the account's servers or one the user allowed: the address's
  own domain is asked where the calendars are, and the user is asked first if it wants the
  password. A panic in an account's work no longer stops the account (the work in hand is
  given up and it connects again); three answers the IMAP parsing library panicked on are read
  as not understood; an Exchange appointment's recurrence end is read as text; one ManageSieve
  answer is capped as a whole.
- **Signed mail and senders, after a security review:** a signature vouches for the sender
  shown. A signed part can name another sender than the one its message came from (header
  protection): that sender is shown only when the signature is trusted for that address;
  otherwise the message keeps the sender it came from. Protected header fields replace only
  what a reader sees and answers to, never what the receiving server wrote, and a Reply-To or Cc
  added outside them is dropped. An OpenPGP key that only came with someone's mail checks their
  signatures without the trusted seal ("the signature holds, but its key isn't confirmed"),
  until it is imported or confirmed by its fingerprint (File › Info › Security, **Confirm**);
  a confirmed key is never replaced by mail, a key that replaced another says so on every
  message it signs until then, and a message dated ahead of the clock can't keep its key
  against later ones. A signing subkey or a signature that ran out is said; only signatures
  over a message (binary or text) count; a PGP block in a text is opened within 4 MB. S/MIME:
  only a certificate trusted for its sender is kept to encrypt to, checked again each time; an
  authority signs only what its own certificate allows (name constraints, path length, the
  right to sign certificates, its extended key usage, no unread critical extension); a
  signature's content is hashed once, with eight signers at most; no authority is asked about
  the withdrawal of a chain that isn't trusted. Links open through the organisation's link
  check (Microsoft's Safe Links, Proofpoint's URL Defense) instead of around it, the address
  they lead to still shown on hover. What a message says of itself excuses nothing: a list or
  bulk header no longer puts out a sender warning, an address that's believed (yours, your
  organisation's, a known or safe sender's) is flagged when the receiving server couldn't
  confirm it (DMARC failed), and a scam verdict answers only for the message judged, not for
  another sent under the same Message-ID.
- **Files and the computer, after a security review:** a calendar or contacts file opened with
  Quatrelle (`.ics`, `.vcf`) is read first: a question says how many events or people it
  holds and which calendar or address book they would go to, and nothing is added before the
  answer. What is added invites nobody (the guests and organizer a file names are left out, on
  every kind of account), leaves alone an event or a person already there under the same
  identifier, and is bounded (500 events, 2000 people a file). A video or a PDF attachment
  shows its kind's icon until its chip is clicked: only then is it handed to ffmpeg, the
  system's thumbnailer or the PDF renderer, and ffmpeg reads files only. A link to a network
  share never starts a program: a file there that would run code is shown in its folder, on
  every system, and the question asked before a share opens says so. On the command line,
  options come first: nothing after a link or a file is read as one, and the Windows
  installer's entries put `--handed` before what they hand over. The data files and the
  Quatrelle Files folder are their owner's alone (0600 and 0700), ones from an earlier
  version closed when next opened or moved; a folder of your own that the files were moved to
  keeps its access. More kinds of files count as running code and aren't opened from a
  message (remote desktop and Java Web Start files, macOS link files, themes, add-ins, web
  queries…). An Outlook data file's folders are each read once, 20 000 at most, their names
  kept within 255 characters; an Outlook message file is read within its own size.

### Since v0.22
- **Delegates of an Exchange mailbox (1.16):** File › Info › Account › Delegates lists who acts for the
  mailbox's owner, and adds, changes and takes them off: a level in each of six folders, copies of the
  meeting requests, the private items, and where the requests go. A summary with whole addresses comes
  before any write; only what changed is sent, person by person; what the server refused or didn't keep
  is said, and someone taken off loses their rights in the folders too. The mailbox watch tells of any
  delegate made elsewhere, and AI agents have no part in it ([delegates.md](delegates.md)).
- **Mail merge (1.16):** a message of their own to each of a list, from contacts picked in People, the
  people in To or a CSV file: fields in the text and the subject, each message looked at before it
  goes, everything said before anything is sent, then sent one after the other from the Outbox,
  counted, and stopped at a word ([mail-merge.md](mail-merge.md)).
- **A delegate answers for someone (1.16):** a meeting request received for someone else, on Exchange or
  grommunio, says for whom, with their whole address, and is accepted, answered maybe or declined in
  their name, on the meeting in their own calendar, with what it overlaps there. Who it's for is the
  server's word, never the message's; anything not as it was shown is said, and nothing is sent; nothing
  goes in the delegate's own name or calendar instead ([delegates.md](delegates.md#answering-for-someone)).
- **Contacts in a file (1.15):** File › Open & Export brings in the contacts Outlook (English and
  French), Google Contacts and Thunderbird export, and contact cards; and writes the people shown as
  CSV under Outlook's columns, or as one `.vcf` with their pictures and everything else they have
  ([contacts-files.md](contacts-files.md)). What a card has no place for goes to its note or is
  named; the same file brought in again adds nobody twice, and two people of one address are two. An
  export says what it couldn't take, and no name in a CSV can be a formula in a spreadsheet.
- **Talk: writing to colleagues, and groups (1.13):** New conversation finds people, groups, teams,
  e-mail addresses and people of other servers in the server's directory, and makes the
  conversation as the first message goes. A moderator adds and removes people and makes
  moderators, from a window with everyone's role.
- **Talk: polls (1.13):** made, voted in, changed and ended from the conversation, the results as
  the server gives them.
- **Talk: voice messages (1.13):** recorded from the box, listened to, then sent, on Windows, Linux
  and FreeBSD; every sound shared has a player (WAV, MP3, AAC-LC). The microphone opens on its
  button alone, and closes when the recording is no longer in sight.
- **Talk: files, silent and later (1.13):** several files, chosen, dropped or pasted, go together with
  what is written, each once; a message can go without notifying anyone, or be left to the server to
  send at a time, then changed or deleted.
- **Talk: files and links (1.13):** what was shared in a conversation is listed by kind in a column
  beside it, and each leads back to its message.
- **Talk: a conversation's settings (1.13):** its moderators set how long messages last, guests and
  their password, whom it is open to, read-only, the waiting room and who writes @all.
- **Talk: open conversations, note to self (1.13):** those a server opens to its users are found and
  joined; the user's own notes open from the same menu.
- **Talk: conversations' pictures (1.13):** the list shows the picture or the emoji chosen, or the
  other person's photo.
- **Talk: who voted, muted microphone (1.13):** the names are under each answer of a poll that gives
  them; a recording that hears only silence says that the microphone may be muted.
- **Talk: threads (1.13):** a thread opens beside its conversation, with its own box; it is started
  with a title, renamed and followed, and its replies no longer mix with the other messages. Which
  threads have new replies is remembered on this computer, as Talk doesn't say it.
- **Talk: ticks in a second or two (1.13):** in the open conversation, the ticks and "Read by" follow
  as people read, instead of with the list.
- **Talk: what expires, what is read (1.13):** a message set to expire goes at its time, by the
  server's clock, from the conversation, the copy, the list, the quotes and the search; the ticks
  on one's own messages are shown only to those who share their own reading; one's own message can
  be deleted at any age where the server allows it.
- **Releases signed by the run that drafts them (1.12):** the signing called from a release run gets
  the update key, and 1.12.0's checksums were signed with nothing done by hand.
- **Send again, and a new message from any (1.15):** a message of one's own opens to be corrected and
  sent again: its recipients (Bcc when its copy has them), subject, text with its look, pictures,
  files, importance, receipt and voting buttons, a table's or a newsletter's columns kept, under a
  new `Message-ID`; nothing goes before Send. Someone else's is the start of a new message, from
  the user, which is said first; its Bcc, Reply-To, receipt and thread aren't taken, nor what its
  HTML hides. Only what's in Sent Items is one's own: mail that came in from the user's address, or
  a message file, is someone else's. Encryption and a signature are put back where the account can, else losing them is
  said. A meeting's message, a draft and what waits in the Outbox say what to do instead. From a
  message window's Actions, Respond › More, ⋯ and the list's right-click menu.
- **Defaults for writing, the calendar and quitting (1.15):** in File › Options, the typeface, size and
  colour of new messages, and those of replies and forwards when they differ: they're those of the
  words typed, while the signature, the original and its header keep their own. The original in a
  reply, and apart from it in a forward, below as before, further in, marked down its side (a line in
  HTML; in plain text `>`, or another sign, before each line), attached (naming no one who had it in
  Bcc), or, in a reply, left out. The reminder new appointments start with, and that of all-day events (18 hours, as
  Outlook's). The folder shown at start: the Inbox, the last one shown or one chosen. Emptying
  Deleted Items on quitting, off at first: it asks each time, once nothing else can call the close
  off, with each account's number of messages, deletes those alone and waits for no server; a message put back from another device meanwhile
  stays, on JMAP and Microsoft 365 too, where a deletion made offline would have found it by its id.
  A second time zone's hours in the Day and Week views, right on the days either zone's clocks
  change; appointments are drawn at their own hour on those days, where they were an hour off.
- **Follow-up titles (1.6):** a flag's own text (`PidLidToDoTitle`) is written from the follow-up
  window and `mail.flag`, kept when the message is flagged again, and taken off by Clear Flag.
- **Talk presence (1.11):** the status of the people in a conversation (a dot on its row, a
  status line, the participants), and one's own status and message, set from the Talk list and
  turned to away when the window is quiet.
- **Who was in Bcc (1.15):** the user's own copy of a message sent names them on IMAP and POP too, as Exchange's
  and Microsoft 365's did; the message that goes out never does. Sent again, it goes to them too; attached
  to another message, it no longer names them.
- **Named signatures (1.15):** a list of signatures for every account, made, renamed, copied and
  deleted in one window; each account's new messages get one, its replies and forwards another, or
  none. **Signature**, in a message, lists them with the one there marked: another takes its place,
  the text around it left as it is and never the original quoted, even when it was changed by hand;
  Undo brings back the one that was there. Each account's signature is in the list to begin with.
  Drafts opened again know which one they have.
- **What a message asks of its sending (1.15):** sensitivity, expiry, a delivery receipt, and where its
  copy goes or that none is kept, together in Options › Properties ([sending.md](sending.md)). A
  delivery report is shown with the message it's about, for those it went to alone; where the copy here says
  nothing of a Bcc (JMAP), what became of an address in neither To nor Cc is said, and that it isn't vouched for.
- **Contact groups (1.15):** made, changed, copied, moved and deleted in every account, from people's
  cards or addresses typed; a message, a meeting or a forwarded meeting goes to their people, once
  they've been seen. No member is lost on the way: one a server doesn't keep is sent again or said,
  and a move or a copy that would leave someone out is refused.
- **Screen readers, the keyboard's ring and high contrast (1.16):** every control and field has a name, the
  arrows take the reader from message to message, notices and questions are read as they show; the control
  the keyboard is on is outlined; the system's high contrast is followed, a Windows contrast theme with its
  colours, or turned on in the options ([accessibility.md](accessibility.md)).
- **Put right after 1.15 was used every day (1.16):** the copy of a message goes in the folder chosen for
  it on Exchange and Microsoft 365; Quatrelle closes at once after Deleted Items was emptied of
  thousands of messages; the account, address book or calendar a file goes to is chosen; and a question
  about a message being written is asked in its window alone. Deleted Items is emptied on Exchange with
  the appointments and tasks in it; a new message's notification stays up on Linux (it went as it
  showed, its sound alone heard); and the program a file or a link opens in comes to the front, on
  Linux too. The line beside an original in a reply is
  written the way Outlook writes its own, which shows it (tried), beside an original that came in
  plain text too, which had a sign before each line instead.
- **A long conversation keeps its place (1.16):** scrolled to the top with 500 messages held, the page
  before comes in above what is being read, which stays where it is, in Teams, Talk and Webex; the view
  stayed at the top and a turn of the wheel went through thousands of messages. So it does when that page
  comes in parts, and higher up in a full conversation as new messages come.
- **One's own accounts as guests (1.16):** a meeting whose guests are all the user's other accounts is
  announced, changed and called off as with anyone: it was saved without inviting them, and nothing said
  so. The invitation comes into the other account as someone's, to be answered there, and the answer is
  noted on that guest alone. The list of times in the appointment's window has each time on one line, and
  opens on the one written.
- **What colleagues marked private stays private (1.16):** in a colleague's calendar opened here, a
  private appointment shows when it is and nothing else, as Outlook shows it. Exchange sends it whole
  to anyone who may read the calendar and leaves it to the program to hide it: its title and place
  showed in the day, week and month views. Nothing but its time is kept any more, on disk included,
  and what was kept goes as Quatrelle starts; their private contacts and tasks aren't kept at all.
  Someone let to see them (a delegate, a mailbox opened in full) sees them, where the server says so
  (`ViewPrivateItems`, `canViewPrivateItems`); grommunio doesn't, and withholds them itself, so a
  delegate it lets see them sees their times alone here. A message marked private in a mailbox opened
  here isn't hidden: the server's own permissions decide who reads it.
- **A meeting declined, or removed once called off, takes its mail with it (1.16):** declined from the
  calendar on a server other than Exchange, a meeting leaves it, as it did when declined in its
  message; it stayed there, declined. Removed from the calendar once its organizer called it off, its
  cancellation and invitations go to Deleted Items, as when it's removed from the cancellation; and the
  cancellation of a meeting that isn't in the calendar any more can be deleted from its card.
- **A message saved as an Outlook message file (1.16):** *Save as Outlook message (.msg)…* beside
  *Save as email (.eml)…*, for the message read or, under *Save As*, those selected in the list. The file holds the
  whole message: its text and HTML, who it is from, for and to answer, its files, pictures and
  attached messages, its header, whether it is read, flagged and categorized; an invitation as the
  meeting it is, signed and encrypted mail with the very bytes that were signed or sealed, so that
  its signature verifies and it opens once Quatrelle reads the file back. A text that comes after
  the first (a mailing list's footer) goes in as an attachment, as Exchange has it. A message such
  a file can't hold whole isn't saved, and says why. Commands, scripts and AI agents get it by a
  name ending in `.msg`, or `"format": "msg"`. On Linux and FreeBSD, the packages say what such a
  file is, which the desktops' own list of file types doesn't: double-clicked, it opens in Quatrelle
  (from an archive unpacked by hand, once `update-mime-database` was run on its `share/mime`).
- **What a saved message holds, and how it is written (1.16):** saved as `.eml` or `.msg`, a
  message keeps who was in blind copy: it is its sender's own copy, as Outlook keeps it, and worth
  a thought before the file is given to someone (attached to a message or forwarded, it goes
  without them). What Quatrelle notes in a message's header for itself (`X-Quatrelle-…`) stays out.
  The file is written beside and put in its place at once: a full disk, or Quatrelle stopped
  halfway, leaves the file that was there.
- **A returned mail's report exported to `.pst` (1.16):** it is an ordinary message in the file, whose
  text says what happened. Written as Outlook's own kind of report, without the properties one has
  for each address that failed, it could name the person it came to instead. It comes back into
  Quatrelle as the report it is.
- **A Markdown file attached reads as a page (1.16):** a `.md` file previews with its titles, lists,
  tables, boxes and code laid out, where its marks were shown; a link above it shows it as text. Raw
  HTML in it is dropped, its pictures are their description, and one over 256 KB is shown as text. A
  message in plain text opened from a file, or attached, has its text in its window, which was empty.
- **Two contacts under one identifier (1.16):** an address book copied from one account to another, or a
  card two address books of an account have, left which contact was meant to chance: each is now picked,
  opened, changed, marked, moved, printed, put in a group and deleted by itself, a message to one of two
  groups goes to its own people, and an account's two books both show theirs (the last one read hid the
  other's). A command naming an identifier two contacts have is refused, saying where they are;
  `contact.list` gives each contact's `ref`, which names it alone. Left: a contact another program moves to
  another address book while it's open here has to be opened again.
- **Finding a file on Nextcloud (1.16):** the window that attaches from Nextcloud opens on the files last
  changed, has the favorites and the folders beside them, and looks for a name in every folder as it
  is typed, each file found with its folder. One click opens a folder, a box before each file picks it, the
  files picked in several folders go together, Back comes back where one was, the columns sort, and
  the keyboard does it all ([nextcloud-files.md](nextcloud-files.md)). Each kind of file has its icon there,
  and among a message's attachments.
- **An organisation's sign-in page found by itself (1.16):** adding an Exchange account whose
  organisation signs people in on a page of its own (OpenID Connect), the address is enough, as in
  Outlook: the page its server announces is shown with its host, and opened by a click. The two values
  copied by hand until now can still be typed, and an account's settings fill them in once the box is
  ticked ([oauth.md](oauth.md)). Cancel stops waiting for the browser and goes back to the application
  ID.
- **A Send undone (1.16):** File › Options › Mail, *Let me undo a send* (off at first; 5 or 10 seconds):
  the message leaves the screen and a notice in the corner counts down to when it goes. Undo there, or
  Ctrl+Z outside a text, opens it again as it was, where it was. Until then nothing is sent and the
  message it answers isn't marked: it's still a message being written, out of sight, its copy in
  Drafts. Quitting sends it at once and waits for it; ended by a power cut, Quatrelle says at its next start
  that it's in Drafts. A mail merge waits as a whole, once its summary was agreed to: none of it is made
  before, and its list changed meanwhile, it comes back to be looked at again. A message with a time of its
  own to go at, a meeting, a script and an AI agent don't wait. Left: the editor's own steps to undo (Ctrl+Z in the text) start over in a
  message brought back; and Quatrelle closed all the same while one is going, its next start doesn't say
  whether it went.
- **The keyboard (1.15):** the ribbon by its letters (Alt or F10), F6 from pane to pane, Ctrl+Y to a
  folder by its name, and Outlook's keys that make a new item from any module
  ([keyboard.md](keyboard.md)).
- **POP: changes as Quatrelle closes, or offline (1.15):** what's deleted, moved or marked is carried
  out before Quatrelle goes, even while the account's server keeps it waiting; working offline, a
  message moved is filed in its new folder.
- **The organisation's address book (1.15):** on on-premises Exchange, the address book's window lists
  everyone, a page asked as it's scrolled to, with their job title, department, office and phone, and
  searches by name; a colleague's card (phones, manager, reports, each opened by a click) from the list,
  a contact or a sender, asked only when it's clicked; a copy kept on this computer on request, looked up
  without the server and as a name is typed, or, without one, the 2,000 people seen last with their day.
- **Sharing on Nextcloud, CalDAV and Microsoft 365 (1.15):** a calendar shared with a person, or a group on
  Nextcloud, to read or to edit, from the same window as on Exchange; on Microsoft 365, availability alone or
  with titles and places too. Who has it is listed, changed and taken off one by one; the whole address and the
  level are shown before anything is written, only what changes is sent, and a public link made on the server is
  said. A calendar shared by someone on a server that waits for an answer is accepted or declined
  ([sharing.md](sharing.md)).
- **Printing (1.15):** File › Print, and Ctrl+P, show the pages as they'll print on every system, and
  send them to the printer chosen, on Windows and macOS as on Linux ([printing.md](printing.md)): copies,
  pages, sides, paper, margins and what's said over and under each page, kept for each style. The list of
  messages prints as a table, several messages one after the other, the calendar in three columns too, with
  the second time zone's hours; a message's attachments print with it. A message prints as it reads: letters, colours, lists, quotes,
  tables whose headings come back on each page, its pictures, or its text alone; none is fetched for it. PDFs, saved ones as well, have Hebrew
  and Arabic in the order they're read (they were backwards), and the letters of the desktop's own font on
  GNOME and Red Hat (they were `?`).
- **Tasks: a calendar server's lists, repeats and steps (1.15):** a CalDAV or Nextcloud account's task
  lists are there with their names and colours, read and written field by field, also offline; the
  tasks kept on this computer stay there until they're moved. A task repeats by days, weeks, months or
  years, with an end, or again some days after it was done: marked complete it goes on to the next, once
  whatever the devices; one time can be skipped. Steps show under their task
  ([sync.md](sync.md)).
- **Mail rules (1.15):** any condition can be an exception, and a rule looks at the message's text, a
  header, its importance, sensitivity, category, size and dates, and at how it's addressed to you. It can
  forward, redirect, answer with a template, copy, notify and delete for good, and run on mail sent. What a
  server can't do runs here, and the rule says Quatrelle must be open ([rules.md](rules.md)). No mail leaves by itself
  before each address was shown in full; nothing answers a program or a list, twice a sender in a week,
  or more than 60 times an hour. What you agreed to is kept with the rule: changed since, it's off until
  you see it. Outlook's rules with the text, an exception or a forward are changed here, what
  isn't understood left as it is.
- **The message list, your way (1.15):** the table's columns are chosen from sixteen in a window or by a
  right-click on a heading (recipients, Cc, sent on, folder, account, sensitivity, due date and expiry are new),
  dragged to a width and an order, for every folder or one alone, given to the others in one click, and
  kept by saved views. Rules change how a message looks, in cards and in the table: a colour, a
  background, bold, italic, struck through, by the conditions of mail rules or by where the message stands
  (unread, flagged, overdue, expired). Any colour is brought to one that reads, a screen reader says the rule's name,
  and unread and expired mail's own looks can be turned off ([message-list.md](message-list.md)).
- **Notifications that answer (1.15):** a new message's can be marked as read, deleted or flagged from its
  notification, on Linux, the BSDs and Windows, long after as well; a conversation's has Reply and Mark as read
  on Windows too. The button acts on the message shown and no other, Delete goes to Deleted Items with Undo in
  the window, and what couldn't be done is said. Which mail is told is chosen: all of it, what stays in the
  Inbox, Focused, contacts and favorites, or none, for one account apart too ([notifications.md](notifications.md)).
- **What became of a message sent (1.15):** above it, its votes counted and, for each recipient, their last answer, whether
  it was delivered and whether it was read, with the dates, from the mail received on any kind of account. An answer or a
  receipt from someone it wasn't sent to is shown apart and never counted, as is one the server says is forged. Nothing is
  kept, sent or written to the server ([sending.md](sending.md)).
- **Small things from Outlook (1.15):** a folder's right-click menu sets its row to count all its items, between
  brackets, rather than the unread ones, folder by folder; an Exchange message not downloaded yet is listed with its first
  lines where the server gives them (Exchange 2013 and later: tried on a fake server only); and the pointer
  resting on Calendar, People or Tasks at the window's edge shows the month and what comes next, the favorite
  people or the tasks to do, without leaving the mail (Alt+Down on the button does it by the keyboard).
  **Junk Email's level** (File › Options › Junk Email) says what else than blocked senders' mail goes to Junk
  as it arrives in the Inbox: nothing, as before and at first; low, what the server marked as junk and left
  there and look-alike domains; high, also strangers' mail sent in bulk or not addressed to the user; safe
  lists only, all but the people known. Never the contacts', the organisation's, whoever was written to, nor a
  delivery report; and **safe recipients** are the mailing lists whose mail is never junk. It goes by the
  message's fields, never by its words: nothing learns. The server's mark is read from the header IMAP and JMAP list a message with, and
  Microsoft 365 where only a few come at once; not from Exchange's list (EWS), nor from Microsoft 365's longer
  ones, so low files less there. Mail taken out of Junk, here or on another device, isn't put back by a level (a
  month of it remembered on this computer, 5000 messages an account), nor is mail already read when it comes;
  one filed, taken out and left unread elsewhere before this computer ever saw it can't be told from new mail.
  And an IMAP folder can be **unsubscribed from** (its menu), or the server's folders ticked one by one (IMAP
  folders…): one unsubscribed from leaves the list and this computer, never the server. Every other folder is
  shown as before, subscribed to or not, unless only the subscribed ones are asked for (a server that says none
  is subscribed to hides none then). The folders with a
  role (Inbox, Sent, Archive…, so Gmail's All Mail) can't be hidden: mail is filed there.
- **Search inside attachments (1.15):** a word written in a PDF, a Word, Excel, PowerPoint or OpenDocument
  file, a text or an attached message finds its message, and the list shows the file and the words around;
  `infile:` looks only there, `attachment:` stays the file's name. The files of the mail kept here are read
  while nobody is at the window, nothing is downloaded for it, and what is protected or in Junk Email is left
  out. It's off until File › Options › Search, or a search with `infile:`, turns it on; turned off, what was
  read is removed ([search.md](search.md)).
