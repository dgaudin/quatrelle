# Mail rules

**Home › Rules** lists the rules, in the order they run. A rule says what to look at, what to leave
alone and what to do. A rule marked **On the server** is also kept by the account's server, which runs it
while Quatrelle is closed. The others run on this computer: **Quatrelle has to be open**, and the rule's
window says so, with what keeps the server from running it.

## 1. What a rule looks at

All its conditions must hold, or any one of them. Any condition can also be an **exception**: one that
holds is enough for the rule to do nothing. A condition that can't be told (the message's text couldn't
be read) is neither true nor false: a rule that hangs on it does nothing.

Where each can run: **S** on the server, **H** on this computer only, **–** nowhere. "Here" is every
account, those without rules on their server (POP, JMAP, mail kept on this computer) included. Exchange
stands for every server that speaks EWS, grommunio included: Quatrelle treats them alike.

| Condition or exception | Exchange (EWS) | Microsoft 365 (Graph) | IMAP with Sieve | Here |
|---|---|---|---|---|
| Sender is, or contains | S | S | S | H |
| Sent to (To or Cc) | S | S | S | H |
| Subject contains | S | S | S | H |
| Text contains | S | S | H | H |
| Subject or text contains | S | S | H | H |
| Subject, sender or recipients contain | H | H | S | H |
| A given header contains | H | H | S | H |
| Any header contains | S | S | H | H |
| Importance, sensitivity | S | S | S | H |
| Has a category | S | S | H | H |
| Size | S | S | S | H |
| Received between two dates | S | H | S | H |
| Sent only to me | S | S | H | H |
| I'm in To, in Cc, in either, not in To | S | S | S | H |
| Meeting request | S | S | H | H |
| Has attachments | S | S | H | H |
| Mailing list (`List-Id`) | H | H | S | H |
| Newsletters and automatic mail | H | H | H | H |
| *Any one* of the conditions, instead of all | H | H | S | H |
| Mail **sent**, instead of mail that comes in | H | H | H | H |

- **Mail sent:** the rule runs on what appears in the account's Sent folder, sent from here or elsewhere,
  while Quatrelle is open. It sends nothing, and deletes nothing for good.
- On Exchange and Microsoft 365 a rule can hold one list of words, one size, one category for each kind of
  test. A rule with two of the same runs here.
- Sizes are in kilobytes. Dates and times are this computer's.

## 2. What a rule does

| Action | Exchange (EWS) | Microsoft 365 (Graph) | IMAP with Sieve | Here |
|---|---|---|---|---|
| Move to a folder, mark read, categorize, delete | S | S | S | H |
| Copy to a folder | S (one) | S (one) | S | H |
| Move to another account | H | H | H | H |
| Flag, pin | H | H | S | H |
| Delete for good | S | S | S | H |
| Forward, forward as an attachment | S | S | H | H |
| Redirect | S | S | S | H, but not on Exchange or Microsoft 365 |
| Reply with a template | H | H | H | H |
| Change the importance | S | S | – | – |
| Show a notification | H | H | H | H |
| Stop running other rules | S | S | S | H |

- **Forward** writes a message of yours with the original below it; **as an attachment** puts it in whole;
  **redirect** sends it on as it came, from its own sender. A redirected message isn't kept in Sent, and the
  recipient's server may refuse it, as it comes from a server that isn't its sender's.
- **Delete for good** skips Deleted Items. A rule does it only when each of its conditions and exceptions
  could be told. When the same rule also sends the message from this computer, it goes to Deleted Items
  instead, and only once the sending is on its way.
- **Reply with a template** takes one of your templates by its title.

## 3. Before mail leaves by itself

A rule that forwards every message to a stranger is how a mailbox is read for months without a sign.

- **It is asked first.** Saving, or turning on, a rule that forwards, redirects or replies shows each
  address in full, one a line, with characters nobody would see drawn as `�`. Nothing is kept before a yes. A
  new address is asked about again.
- **An AI agent can't say yes for you.** The question comes to the window, and the agent waits.
- **A rule from a file comes in turned off** when it sends; turning it on asks.
- **The mailbox watch** (File › Info) tells of forwards kept on this computer as well as on the server.
- **Run now** first says how many messages would leave at most, to whom, and how many would be deleted for
  good.

## 4. What is never sent

Two programs that answer each other never stop, so a rule run on this computer sends nothing:

- for mail written by a program, sent in bulk or by a list, for a delivery report, or for mail without a
  sender (RFC 3834);
- for your own mail, or mail one of your rules sent on already: what a rule sends carries a mark
  (`Auto-Submitted`, `X-Loop`);
- to the same sender twice in a week by the same rule, nor to an address nobody reads (`noreply@…`); a reply
  goes only when your address is in To or Cc;
- for mail that arrives more than two days late (a reply) or a week late (a forward);
- beyond **60 messages an hour** for each account. Quatrelle says so when it is reached; the others stay.

What goes is written down before it goes. If Quatrelle stops right then, the message may not have left:
it is never sent twice.

A rule the server runs follows the server's own limits.

## 5. Rules made in Outlook or on the server's web page

They're listed under **On the server, made elsewhere**. On Exchange and Microsoft 365, one with words in the
text, an exception or a forward can be read and changed here. Only what you changed is written; the rest goes
back as the server gave it. A rule with something Quatrelle doesn't know is listed, says so, and can't be
changed or run here: it stays as it is on the server.

Rules Outlook runs only on its own computer aren't given by the server, so they aren't listed. A Sieve
script written by hand is never changed.

## 6. Files of rules, and earlier versions

Rules made by an earlier version read and run as before. A rule with an exception, or anything version 1.14
didn't know, is written so that an earlier version leaves it aside rather than run it without its exception.
**An earlier version that then saves its rules loses those it left aside**: export them first (**Export…**)
if you go back. A rule from a later version is listed, does nothing, and is kept as it was written.

## 7. Limits

- When a rule needs a message's text or headers and they aren't on this computer, the message waits for them: 500
  messages at most for each account and three days, then the rule does nothing. **Run now** reads 2,000 messages
  at most, and stops when Quatrelle does.
- Encrypted mail can't be searched for words; forwarded, it goes whole, still encrypted.
- What Exchange, grommunio, Microsoft 365 and Sieve servers do with these rules was tried on this project's
  test servers and taken from their documentation, not tried on every real server.
