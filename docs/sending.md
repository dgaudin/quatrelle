# What a message asks of its sending

**Options › Properties**, on a message being written, holds together what it says of itself and what
it asks of its sending: importance, sensitivity, receipts, where replies go, when it goes, when it
expires, and where its copy is kept. Nothing changes before **OK**. The ribbon's own buttons (read
receipt, delivery receipt, delay delivery, replies to) set the same things; **Properties** is lit
when the message has some its form doesn't show, and its tooltip lists them.

They stay with the message: in its draft, in the Outbox, while it waits for a delayed time, and when
Quatrelle stops and starts again.

## 1. Sensitivity

Normal, Personal, Private or Confidential. It is a word to the recipients, not a protection: the
message isn't encrypted and can be passed on. It goes as the `Sensitivity` header (RFC 2156), and as
Exchange's and Microsoft 365's own field. A message received with one says so above its text. A reply
to it isn't marked the same.

## 2. Expiry

A day and a time after which the message is no longer worth reading. It goes as the `Expires` header
(RFC 2156) and as `PidTagExpiryTime` on Exchange and Microsoft 365; `Expiry-Date`, its older name, is
read too. A message that has expired is greyed and struck through in the list and says so above its
text. **It is never deleted for that.** Sending one that will have expired by the time it goes is
asked about first.

Mail kept on this computer by an earlier version is struck once its folder is listed again; opened,
it says so already.

## 3. Delivery receipt

A request that the recipients' servers report the message's arrival. Whether a report comes back is
theirs to decide.

| Account | How it is asked |
|---|---|
| IMAP, POP (SMTP) | RFC 3461 (`NOTIFY`, `RET=HDRS`, `ENVID`), only where the server announces `DSN` |
| JMAP | the same, only where the account's `submissionExtensions` name `DSN` |
| Exchange | `IsDeliveryReceiptRequested` |
| Microsoft 365 | `isDeliveryReceiptRequested`, on a draft that is then sent |

Where the server offers none, nothing is sent: the message stays open and the next **Send** asks
whether to go without. From the Outbox, where no one is there to be asked, it goes without one and a
notice says so.

**A report received** (RFC 3464) is matched with the message it's about: by the envelope's id, which
Quatrelle sets to the message's `Message-ID`, or by the message returned with it. What became of it is
shown for each recipient, with a link to the message sent. Anyone can write such a report: one that
matches nothing found in Sent (or, from one of your addresses, in another of the account's own folders)
is shown as matching nothing, and what it claims isn't repeated. Whoever had a message knows its id, so
a report is believed only for those the message was sent to, by its To, Cc and the Bcc of its copy: any
other address it names (a list's member, or one made up) is said to be one the message wasn't sent to
from here. No report changes or sends anything. A **read receipt** received (RFC 8098) is matched and shown
the same way, for the one who sent it.

## 4. What became of it: votes and receipts

Above a message you sent that asked for a vote, a delivery receipt or a read receipt: how many chose
each answer and how many haven't answered, how many had it, didn't get it, read it or deleted it unread. **Show
each recipient** lists them, with what each answered and when, and what was said of its delivery and of its
reading. For a message that asked for nothing, **More actions › Tracking** looks all the same.

It is worked out from the mail received, when the message is shown and again as mail comes in while it stays
open. Nothing of it is kept, and nothing is written to the server. The accounts all go the same way:

| What | How it is known |
|---|---|
| A vote | `PidLidVerbResponse` (Exchange, Microsoft 365), or a reply whose subject starts with one of the choices |
| Which message it answers | the reply's `In-Reply-To` and `References` |
| A delivery report | RFC 3464, matched by the envelope's id or the message returned with it |
| A read receipt | RFC 8098, matched by its `Original-Message-ID` |

- The last answer of each person counts, once. A message read then deleted counts as read, and a delay ends
  with what came of it.
- **What counts comes from someone the message was sent to**, by its To, Cc and the Bcc of its copy. An answer or a
  receipt from anyone else (a list's member, or a stranger who knows the message's id) is shown under **Not
  counted**, with the reason. So is one your server says isn't from who it claims (`dmarc=fail`). A server that
  checks nothing leaves a well-made forgery looking like the person it names.
- Junk isn't looked through; Trash is.
- A report that is in the mailbox but not on this computer is downloaded, twenty for a message at most. The card
  says how many are still to come.
- Up to 2,000 recipients are followed, 20,000 answers and reports weighed and 1,000 sources read for a message,
  away from the window. Past that, the card says some may be missing.
- The copy Quatrelle files itself (IMAP, POP) notes that a delivery receipt was asked for; the message that
  goes out never does. On JMAP the copy can't say it, nor who was in Bcc: use **Tracking**.

## 5. The copy of the message sent

In Sent as usual, in another folder of the same account, or nowhere.

| Account | What happens |
|---|---|
| IMAP | the copy is put in the folder chosen, or none is |
| POP | the same, among the folders on this computer |
| JMAP | stored in the folder chosen; with no copy, deleted by the server as the message is submitted |
| Exchange | the server is told as the message goes |
| Microsoft 365 | the server files the copy in Sent Items by itself; it is then moved, or deleted there (its administrator's recoverable items may keep it for a time) |
| Gmail over SMTP | the choice isn't offered: the server keeps every copy by itself; one made before the message went to that account is let go of |

The copy names whoever was in **Bcc**, and the message that goes out never does. Not on JMAP, where the
copy is the very message handed to the server. Attached to another message (forwarded as an attachment,
attached to a new one, or the original of an answer), a copy or a draft names no one in **Bcc** any more,
nor says what Quatrelle notes in it.

A draft's place for its copy is written in the draft, which its server keeps: a folder that isn't among
those offered (a public folder, a shared mailbox's, one that has gone) gives way to Sent as the draft is
opened.

What happens to the copy never sends the message again. A folder that has gone gives way to Sent, and a
copy Microsoft 365 won't let go of, or hadn't filed after about fifteen seconds, stays in Sent Items: a
notice says so each time.

A **delayed** message whose copy goes elsewhere than Sent waits in Quatrelle's Outbox, on Exchange and
Microsoft 365 too: the server, sending it by itself, would only know of Sent Items. Quatrelle has to be
running at its time.

## 6. From a command

`compose.update` takes `sensitivity`, `expires`, `deliveryReceipt` and `sentCopy`
(`quatrelle-cli commands` says how). When an agent asks to send a message, the question shown says what
it asks for, that no copy will be kept included.

`mail.tracking` gives what became of a message sent (`key`, or the message open): the votes counted, each
recipient, and what isn't counted. While it's still being looked for it answers `waiting`.
