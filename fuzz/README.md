# Fuzzing

Fuzz targets for the parsers that read network and disk input (CLAUDE.md, "Never crash"). This
is its own Cargo workspace, outside the main one, so the main build never needs nightly or
libFuzzer. `.github/workflows/fuzz.yml` runs every target weekly on Linux.

| Target | What it reads |
|---|---|
| `mime_parse` | a message source: parse, list summary, search text, HTML body, attachments; told signed or encrypted from its header alone, never wrongly told it isn't (an `application/pkcs7-mime` that doesn't say which, by its CMS's content type) |
| `index_text` | a message source read for search: boundaries found, text parts decoded, files counted and named but never decoded, pictures the HTML shows told from files |
| `html` | an HTML body: text (a MailTip's short piece too), formatted lines, columns, CSS, links and pictures; a mention of the reader looked for outside what it quotes, and mentions written out as they go; Quatrelle's markup |
| `ical` | an iCalendar file, written back and read again (a guest's kind, `CUTYPE`, kept on its line); a WebDAV `multistatus` answer, the rooms and equipment among its principals within their caps, and a booking turned down in the server's words (SOGo's `409`); a link's shape for the log |
| `vcard` | a vCard file, each card written back and read again |
| `http` | an HTTP answer read whole and streamed to a file (lengths, chunks, to the end), a download's `Content-Range`; GitHub's release list, `SHA256SUMS.txt`, its quota header and tags |
| `imap` | everything an IMAP server sends through a session (greeting to MOVE, with a folder sync and a message's text first) |
| `ntlm` | a server's NTLMv2 challenge (its target information, lengths and offsets) and the authenticate message built from it: every field inside the message it says it is, the target information within its cap |
| `tls_kx` | TLS's hybrid key exchange X25519MLKEM768: the bytes as a server's share completing a fresh client exchange, as the X25519 share a server without the hybrid answers, and as a client's share on the server's side: a share of any length but the exact one refused, one of that length a 64-byte secret (ML-KEM's implicit rejection for a ciphertext that doesn't decapsulate) unless X25519 refuses its key |
| `dns` | MX and SRV answers in the wire format (RFC 1035): lengths, compression pointers that only go backwards, counts; read only for the question asked, the records within the cap, and a query built only of names DNS can carry |
| `ews` | Exchange's answers as hostile XML: the folder list (`FindFolder`) and a folder's changes (`SyncFolderItems`), the items a `FindItem` lists with their marks, response codes and refusals, the directory (`ResolveNames`, `FindPeople`'s people holding the query, `ExpandDL`, a contact group read whole with its members as Exchange lists them or as Outlook keeps them, its certificates), the Inbox rules (and the XML a rule goes back as, new or written over the server's own, read back as one rule with the change in it), the rule watch's delegates (`GetDelegate`), hidden folders and the Inbox's associated items page by page, reminders, archive tags and MailTips (`ReplyBody` or `OofReply`); counts, names and items within their caps, a refusal an `Err` |
| `ews_pim` | Exchange's appointments (times, pattern, guests, categories, deleted and changed occurrences), contact cards (their categories, private mark and flag), the contacts and task folders a listing names, notes and tasks, Outlook's calendar shortcuts (`WlinkAddressBookEID` read only after its lengths are checked), and the room lists and rooms (`GetRoomLists`, `GetRooms`, Exchange's or grommunio's), each within its caps |
| `ews_permissions` | a folder's permissions as Exchange answers them (`GetFolder`'s `PermissionSet`, a calendar's `CalendarPermissions`): entries, names, addresses, SIDs, outside identities and the entries it can't name within their caps and on one line, a refusal an `Err`; who may read its mail as the rule watch says it; the set written back as an update carries it, and read again with the same people and levels |
| `graph` | Microsoft Graph's JSON answers: folder pages and their `value`, a listing's `@odata.nextLink` followed only on the same server, a message's headers and marks, an event and its recurrence written back, a contact, MailTips |
| `pop` | everything a POP3 server sends through a session (greeting, sign-in, `UIDL`, `RETR` with dot-stuffing and the final dot, `DELE`, `QUIT`) read over any `Read + Write`, then a download of the first 16 KiB into the cache: lines, messages and ids within their caps, a refusal an `Err` |
| `sieve` | ManageSieve's answers (capabilities, literals, `OK`/`NO`/`BYE` with their codes) over any `Read + Write`, and the script read back: its settings and rules read from the same bytes, written again (its automatic replies answering addresses taken from those bytes) and read back the same |
| `sieve_foreign` | Another program's Sieve script (a webmail's filters), read in one pass for its automatic reply and the scripts it includes: the subject, the text and the names kept stay within their caps, with no character that would spoof what's shown |
| `autoconfig` | the autoconfig / ISPDB XML read for an address, and what `discover_with` makes of hostile lookups' answers: settings always encrypted, hosts only host names, servers reached through DNS marked for the user, the registrable domain of a host |
| `webex` | Webex's API answers: a meeting (a usable id and link, its number, password and SIP address cleaned and bounded) and why a request was refused (403 alone, else its words on one line) |
| `oauth` | a token endpoint's answer (JSON, error codes, `expires_in`, the ID token's claims) and the request line the browser sends to the loopback redirect (`code`, `state`, `error`, and the `AADSTS` code alone kept): a busy answer stays a connection failure, a refusal an `Err` |
| `jmap` | a JMAP server's answers (split at form feeds) through sign-in, folder list and folder sync; push events; URLs |
| `search` | the search box: the query language, its dates placed on any clock, a query checked against a message and its text, folding, the index, the Advanced form, JMAP filters, modified UTF-7; lookalike senders, known names on other addresses, External |
| `signature` | a sender's name, address and message text (split at the first two line breaks): the author's own part, the signature's addresses and sites, the name asked of the directory, the signature checked against the sender |
| `archive_tags` | Exchange's list of retention policy tags (`GetUserRetentionPolicyTags`, XML) read by `tags_listed`: only personal archive tags, a GUID for an id, a name that can be shown, days within bounds, each once, at most the cap |
| `import_journal` | the journal of a data file's import (`import.json`, an account document) read back to go on with it: refused or read within its caps (folders, item ids in all), then written and read again the same |
| `templates` | My templates' file (`templates.json`) read as hostile: at most the most kept, the rest passed over unread, each title once on one line without control characters, each text and HTML to its length; each template's text and look as they go into a message, with no picture and nothing from the web, and made again under the same title |
| `follow_ups` | The follow-ups of mail sent to follow up (`reply-watches.json`) and of drafts (`draft-follow-ups.json`) read as hostile: at most 1000 entries each, each Message-ID once and as one is kept (no brackets, whitespace or control characters, 998 characters at most), days and reminders between 1601 and 9999; the ids a message names as the ones it answers, its last 100 `References` at most |
| `keymap` | The user's own keyboard shortcuts (`keymap.json`) read as hostile, a byte order mark taken off: at most 64 KB and 500 entries, no command Quatrelle asks about first (removing an account, emptying a folder, deleting for good) and no key the window keeps bound, a key that begins two keys never bound alone, what's left out shown short and without control characters |
| `scam_answer` | a language model's answer to the scam check (its JSON object, score and reasons read within bounds), then the request, the local signs and the kept document built from the same bytes |
| `pgp` | OpenPGP keys, encrypted and signed messages, detached and cleartext signatures, inline PGP, Autocrypt headers; a secret key that opens, extended |
| `pgp_mime` | a message source read for OpenPGP: PGP/MIME signed or encrypted, inline PGP, its `Autocrypt:` headers and attached keys, taken apart and put back; PGP/MIME never told unprotected from its header alone; written signed, then encrypted |
| `pst` | an Outlook data file: a good exported file with the input as byte patches, or a whole file |
| `msg` | an Outlook message file (`.msg`): properties, recipients, files, attached messages, named properties, read into a standard message and read back as received mail |
| `pst_append` | mail added to an Outlook data file already there, damaged any way (five-byte patches to a good file, or a whole file: encoded as Outlook encodes its own, or in the ANSI format), as an export adds to one: its special folders looked up, a message with properties, named ones, a file, an attached message and a file read as it is written appended, then one taken out; every panic counts, and so does an append or a deletion that succeeds but loses mail |
| `pst_item` | a `.pst` mail item rebuilt as a message from hostile property values: the headers made from them (Thread-Index, Thread-Topic, Sensitivity) stay on clean lines of their own; recipients' one-off entry ids; categories as keywords; an original header's `multipart/report` type |
| `pst_props` | text in a data file's properties: an HTML body or an 8-bit string in its code page (a declared charset, byte-order marks), and the bytes in every code page Quatrelle reads |
| `pst_recurrence` | a `.pst` appointment's recurrence pattern: its rule, deleted occurrences and changed ones (their times, 8-bit and UTF-16 subjects and rooms), each changed one an event replacing one occurrence; the calendar they make written and read again; and a rule, zone and changed occurrences as the export writes their pattern, read back as a series |
| `pst_pim_text` | what an export to a data file keeps in a contact's and a task's text (a card's lines after it, a task's rule) read back into the card and the task, held to what they keep; a task's rule as the recurrence pattern the export writes, which the import reads |
| `markdown` | a note's Markdown (from Exchange or a data file): its lines and segments inside the text, in order, covering it, within the caps; the window's edits (Bold, Italic, Title, List, Tick, Link, Enter, a tick ticked) at positions taken from the same bytes, their selection inside the text, a tick changing one byte or none |
| `markdown_paste` | text pasted into a message read as Markdown: told from ordinary text, written as HTML within its caps (raw HTML dropped, a picture its description, a link only to the web or to mail), pasted as the editor's text and styles with no line mark left, then sent; the same bytes as clipboard HTML looked through for a code block of Markdown |
| `markdown_from_html` | a received HTML body written as Markdown for the reading pane's Markdown view (its formatted lines, links as sent and cleaned) within its cap, then read back as pasted Markdown |
| `rewrite` | a language model's answer read for Rewrite, with 0 to 4 pictures in the part sent: never a panic, each picture back exactly once, no sent marker or internal mark left, and a bounded result whatever the answer |
| `teams_html` | a Teams message's HTML (its sender writes it) read into its text: the text and its runs within their caps, a hosted image only by a safe id of this message's own address, links and outside pictures only `http(s)`; the same bytes as a plain-text body; written back for sending, and the same bytes as typed with bold and italic ranges: at most `SEND_MAX` bytes of the writer's own tags and entities (no picture, script, style or attribute but a web link's) |
| `teams_json` | Graph's answers about Teams (chats, members, messages, presence, meetings; a server's, carrying what senders wrote) read into the model: never a panic, the readers run without their guards too; ids, lists, names on one line and bodies within their caps; a deleted or unshowable message keeps no content; a meeting kept only with a plausible id and Teams' own links, each of its values plain or empty |
| `teams_store` | the local copy of the Teams chats (`Teams.quatrelle`) read back as a hostile file: its identity, chats' records under their keys or another's, pages that don't hold together or hold more than a page, the outbox's records; opened, listed, read a window and a page at a time, written to, the outbox read back and emptied: never a panic, and what's read back within its caps (ids, lists, bodies as kept, deleted messages bare, messages going out in order and within the outbox's caps); its search index (old segments, stubs, tranches, what a rollback leaves) read back within its caps, and a second opening finding the same hits |
| `teams_index` | a chat's search tranche (`index/<hash>/<n>.json`, read back from the copy as hostile) within its caps, a message's words taken out and put in, cut as the writer cuts and written: each piece read back the same, within its caps and a tranche's count, no edge between two messages of one millisecond unless a piece holds only that millisecond (a run longer than a tranche, or past a tranche's bytes) |
| `trust` | the URLs and hosts servers hand out (DAV hrefs, `EwsUrl`, `Location`): `url_host` and `site`, a site staying itself and reading back |
| `text_first` | Exchange's `GetItem` answer (XML), Graph's message (JSON) or an IMAP server's answers to a text first (`BODYSTRUCTURE`, then the header and text parts), picked by the first byte, built into a message's text and read back with `parse_text_first` and `parse`; each of Exchange's response messages read as a refusal (`check_message`, the fields its `MessageXml` names); the same bytes read as an Autodiscover answer naming the online archive (`archive_named`: its name and address bounded); Exchange's and Graph's MailTips answers (`mail_tips_read`: at most the cap, each for an address, texts bounded) |
| `data_file` | an account's data file as a version before R3 may have left it, damaged any way (files whole and in pieces, raw or compressed, `META` and its cursor): `META` read, compressed again as Compact Now does (stopped after a batch, gone on with, then once more), and every file that read back before reads back the same |
| `tnef` | Outlook's `winmail.dat`: its files, body and attached messages, compressed RTF and the HTML or text in it, and as a message's attachment |

## Running

Linux or macOS (or WSL), with a nightly toolchain and `cargo install cargo-fuzz`:

```bash
cd fuzz
cargo +nightly fuzz run -O imap corpus/imap seeds/imap -- -dict=dicts/imap.dict -max_total_time=300
```

`seeds/` holds a hand-written valid input per target and `dicts/` the protocol's keywords, both
to get the fuzzer past the first line quickly; `corpus/` and `artifacts/` stay out of git. A
crash leaves its input in `artifacts/<target>/`: replay it with
`cargo +nightly fuzz run -O <target> <file>`, fix the code, and add the input to a regression test
next to the code (never only to the corpus).

Every panic counts as a crash, even one Quatrelle's own `catch_unwind` fences would catch (the
HTML converter's, for instance): there the message would lose its formatting, so it is worth a
fix. The exception is `pst`, where `pst::import` fences the outlook-pst reader and reports the
file as damaged, the right answer for a damaged file: that target aborts only on a panic in
Quatrelle's own code, and a panic in the reader (built from the fixed copy pinned in
`[patch.crates-io]`) is not one. Its seeds are the patches' starting point and a whole file whose
first attachment holds a message and whose second is a zero-byte file (as `pst/tests/reader.rs`
makes it), so the reader's paths for those are fuzzed too.
