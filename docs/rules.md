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
- **"Me"** is every address known for the account: its own, the one it signs in with, those you've sent
  mail from through it, and each of them with a detail (`you+shop@…`). The rule's window lists them. An
  alias the server gives you but that was never used here isn't known here: a rule about "me" that the server
  runs is therefore left to the server, and never done again on this computer. It then stops no rule that
  runs here either, even when it says to stop the others.
- **Attachments on IMAP:** the list only guesses, from a message's headers, whether files came with it. That
  is enough to file or mark it; a rule that deletes or sends reads the message itself first.
- **A condition left empty is refused**, wherever the rule comes from (the window, a command, a file), and
  no rule goes to a server with a part missing: it would reach more mail than it says.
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
  could be told. It can't go by your *not* being among those a message is for ("I'm not in To", an exception
  "I'm in To" or "in Cc"), nor by your being alone ("Sent only to me"): with an address of yours that isn't known
  here, it would delete your own mail. The window and the commands refuse it, and say to choose **Delete**
  (Deleted Items) instead; a rule kept like that is turned off when Quatrelle opens, and that's said. Only a
  rule that Exchange or Microsoft 365 runs may: they know all your addresses. A Sieve script doesn't. When the same rule also sends the message from this computer, it goes to Deleted Items
  instead, and only once the sending is on its way.
- **Reply with a template** takes one of your templates by its title.

## 3. Before mail leaves, or is deleted for good, by itself

A rule that forwards every message to a stranger is how a mailbox is read for months without a sign.

- **It is asked first.** Saving, or turning on, a rule that forwards, redirects or replies shows each
  address in full, one a line, with characters nobody would see drawn as `�`. Nothing is kept before a yes. A
  new address is asked about again. So is a rule that deletes for good, and again when what it looks at
  changes.
- **Your yes is kept with the rule**, address by address. A rule whose file was changed to send elsewhere is
  off when Quatrelle opens, and says so. A rule that replies is off once its template is changed, until you
  turn it on again. These notes come from your yes alone: no command, file or agent can give them, nor what a
  server notes of a rule (its id, its place, why it was refused).
- **An AI agent can't say yes for you.** The question comes to the window, and the agent waits. It is asked again
  whenever an agent changes which mail such a rule looks at, even when you agreed to the address before. Nor
  can an agent put a rule on your server.
- **A rule from a file comes in turned off** when it sends or deletes for good; turning it on asks. What another
  computer's server knew it by is left out, and **no rule from a file goes to your server**: it runs here until you
  tick *On the server* in its window. One that only a server can do comes in turned off.
- **A rule that sends, refused by the server, is turned off**, and its window says why: a server that won't
  forward your mail isn't gone round. To run it on this computer, take it off the server and turn it on:
  that asks too.
- **The mailbox watch** (File › Info) tells of forwards kept on this computer as well as on the server.
- **Run now** first says how many messages would leave at most, to whom, and how many would be deleted for
  good.

## 4. What is never sent

Two programs that answer each other never stop, so a rule run on this computer sends nothing:

- for mail written by a program, sent in bulk or by a list, for a delivery report, or for mail without a
  sender (RFC 3834);
- for your own mail, or mail one of your rules sent on already: what a rule sends carries a mark
  (`Auto-Submitted`, `X-Loop`);
- the same message twice, within 30 days, even put back in the Inbox under another number; nor back to
  whoever wrote it;
- for a message whose header is too long to be read whole (500 lines, 256 KB): it may say that a program
  wrote it;
- to the same sender twice in a week by the same rule, nor to an address nobody reads (`noreply@…`); a reply
  goes only when your address is in To or Cc;
- for mail that arrives more than two days late (a reply) or a week late (a forward);
- beyond **60 messages an hour** for each account. Quatrelle says so when it is reached; the others stay.

Some programs answer without saying so. When mail that answers what a rule sent less than ten minutes ago
would make the rule send again, for the second time from the same sender, **the rule is turned off** and
Quatrelle says so.

What goes is written down before it goes. If Quatrelle stops right then, the message may not have left:
it is never sent twice.

A rule the server runs follows the server's own limits.

## 5. Rules made in Outlook or on the server's web page

They're listed under **On the server, made elsewhere**. On Exchange and Microsoft 365, one with words in the
text, an exception or a forward can be read and changed here. Only what you changed is written; the rest goes
back as the server gave it. A rule with something Quatrelle doesn't know is listed, says so, and can't be
changed or run here: it stays as it is on the server. That holds for your own rules too: one of them given
such a part elsewhere (an exception added in Outlook, say) isn't written over, and Quatrelle says to change
it there.

Exchange and Microsoft 365 keep each rule by itself, so Quatrelle sends only the rules that are new, changed
or in another place. One that can't be written, or that Microsoft 365 refuses, keeps no other from going: the
refusal names it, and it alone is marked refused.

A rule that is new, or in another place, goes after the one before it in your list, wherever that one is among
the rules made elsewhere; first in your list, it takes the place of the first of yours there. Two rules of the same name are two rules.

A rule your server doesn't have yet as it reads here says **Not sent to the server yet**: the server can't be
reached, the folder it files into isn't there, or the server refused another rule sent with it and couldn't be
read since. It goes with the next change of your rules, or at the next connection.

Rules Outlook runs only on its own computer aren't given by the server, so they aren't listed. A Sieve
script written by hand is never changed.

## 6. Files of rules, and earlier versions

Rules made by an earlier version read and run as before. A rule with an exception, or anything version 1.14
didn't know, is written so that an earlier version leaves it aside rather than run it without its exception;
so is a rule that comes after one of those that stops the others. They are also kept in a second file
(`rules-whole.json`) that earlier versions never open: if you go back to one, it lists them turned off and
empty, and once you return they are as they were. One renamed or deleted there stays so. A rule from a later version is listed, does nothing, and is kept as it was written.

**Sieve scripts of versions 1.0 to 1.14** filed a message before marking it, so the filed message lacked its
mark (read, flag, category). Quatrelle writes its own script again the first time it reads it, with the same
rules, asking nothing. It knows its own script by its statements, each to the letter, and by the rules its first lines
name, however those are written. It leaves alone a script another program has changed, or that isn't the one
running. A script whose rule had a part Sieve can't do (1.14 left that part out) isn't known as its own: save the
rule again to have it written.

## 7. Limits

- When a rule needs a message's text or headers and they aren't on this computer, the message waits for them: 500
  messages at most for each account and three days, then the rule does nothing. **Run now** reads 2,000 messages
  at most, and stops when Quatrelle does.
- A message that takes too long to read (two minutes for those read together) isn't waited for: rules that look at
  its text or headers do nothing with it, and Quatrelle says so.
- A message over 25 MB isn't read for the rules: what needs its text or headers isn't known.
- Two computers with the same rule, both run here, each send: the note of what was sent stays on each.
- Encrypted mail can't be searched for words; forwarded, it goes whole, still encrypted.
- What Exchange, grommunio, Microsoft 365 and Sieve servers do with these rules was tried on this project's
  test servers and taken from their documentation, not tried on every real server.
