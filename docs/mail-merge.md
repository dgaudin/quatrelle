# Mail merge

A message written once, and a copy of its own for each person of a list, with their name and what
you know of them in it. Nobody sees anybody else's address. It's for a few dozen or a few hundred
people, from your contacts or a list kept in a spreadsheet; it is no newsletter tool: it follows no
opening and adds no unsubscribe link.

## Beginning one

- **From People:** pick several contacts (Ctrl, Shift) or a contact group, then **Mail merge** in the
  ribbon or their right-click menu. In the List view arranged by category, company or location, a
  heading picks everyone under it. With none picked together, the ribbon's button takes everyone shown
  (a search shows only some), and says so.
- **From a message:** **Options › Mail merge**. The people in **To** are the list; it stays there,
  to be added to or taken from.
- **From a file:** in the band, **Take a list from a file…**: a CSV file, as a spreadsheet saves one,
  a row a person and each column a field. Its people take the place of those in To. The addresses'
  column is found by its name, or by what's in it, and can be changed.

Replies and forwards aren't offered: they go to the people in them.

## Fields

**Insert a field** puts one where the cursor is, in the text or the subject, written `«First name»`:
first name, last name, full name, company, job title, email address, phone, city, then the file's
columns. A field keeps the look of the text it's in. For what a file has no column for, your contacts
are looked at.

- A field is read only by its exact name, and only while the message is a mail merge. Quotes with
  spaces (`« like these »`) are left alone. What looks like a field and names none is said: it goes as
  it is.
- Where someone has nothing for a field, nothing is written, or what the band's **Write instead** box
  says. The band counts them.
- A field works in a pasted table too, not in the address of a link (said).
- Someone of the list mentioned with `@` is named to the others without their address.

**Preview** shows each person's message in place of the text, one after the other.

## Sending

**Send** says first what would go: how many messages, from which address, how big together, who's left
out and why, what's empty, which addresses are there twice, and what's checked before any message goes
(an address that looks like another's, a file said and missing), over the whole list. What you agree to
is what goes: if the text or the list has changed since, it's said again.

With *Let me undo a send* on (File › Options › Mail), it then waits those 5 or 10 seconds as any message
does. Undo opens it again as it was, and none of it was made.

The messages are then made, with how far they are, and can be cancelled: none goes before they're all
in the Outbox. From there they go one after the other, behind any other mail, and the status bar says
`Mail merge: 12 of 42 sent`. **Stop what hasn't gone** takes the rest out of the Outbox there and then.
The one being handed to the server at that moment may go, and is counted if it does. How it ended is
said once.

- A message the server refuses stays in the Outbox with why; the others go. A server that says no for
  good once its day's quota is spent refuses each of those left.
- If the server asks to wait, or can't be reached, the rest wait and are tried again after a minute,
  then two, up to fifteen.
- If it takes nothing from the sender, or refuses the sign-in, the rest wait and aren't tried again by
  themselves: that's said, and they go on once the account connects again, or at **Send now**.
- With a delayed time, they all go at that time. Until then the status bar says when, and **Stop what
  hasn't gone** is there. On Exchange, grommunio and Microsoft 365 the server keeps them until their
  time: stopping takes them back from it, a few at a time, and the status bar counts those still to
  come. The server not answering, they're asked for again as soon as it does. One it won't give back
  may still be sent, and is said to; those that went by then are counted as sent.
- If Quatrelle stops while they're being made, none is sent, and that's said as it starts again. If it
  stops while they're going, the rest go when it's back. One that was being handed to the server at that
  very moment may have gone: it isn't sent again by itself, and the Outbox says so.
- What's counted as sent is what was written down as sent, message by message: one that left the Outbox
  any other way isn't.

## What isn't possible

| | |
|---|---|
| Cc and Bcc | They'd get every message: empty them first |
| Signed or encrypted messages | Not yet: turn both off |
| A different file for each person | The files attached are the same for all |
| More than 1,000 people, or 200 MB together | Refused whole, never cut; share a big file as a link |
| Someone with no address, or several in one cell | Left out, and said |
| In the browser | It keeps no Outbox |
| AI agents | A message to a whole list is yours alone to make and send |

The same address twice: a contact is written to once; a file's rows each get their message, which is
said.

A **draft** keeps that it's a mail merge, its fields and what's written in place of the empty ones. Its
people are kept in the draft's Bcc, so that sent from another program as it stands, it shows nobody the
others; they're looked up in your contacts again when it's opened. A file's list isn't kept: the band
asks for it again.

**Back to an ordinary message**, in the band, ends the merge before anything is sent: what's written
stays, and goes to everyone in To together.

## What's hostile, and what's done about it

A contact's card or a file's cell can come from a stranger. Each value is cut at 2,000 characters
(said), loses control characters and those the editor gives a meaning to, and goes in as text before
any HTML or header is made of it: it can add no header, no picture and no field. A cell with several
addresses writes to none of them. A file is read within the bounds of a contacts file, a big one off
the window's thread (`fuzz/`, `merge_list`).
