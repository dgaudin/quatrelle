# Contacts in a file

**File › Open & Export › Contacts** brings in the contacts another program exported, and writes yours
to a file. Two kinds of file:

| | CSV | Contact cards (`.vcf`) |
|---|---|---|
| Read by | Outlook, Google Contacts, Thunderbird, a spreadsheet | most address books, telephones |
| Holds | what its columns can | everything Quatrelle has: pictures, files, every address, the lines other programs keep |

A `.csv` or a `.vcf` opened with Quatrelle does the same as **Import contacts**.

**Whose contacts go out:** everyone's, of every account; those of one address book when it's chosen in
People; and when the page is opened from People, those the search there finds. The page says how
many, and which, before the file is written, and the notice says it again after.

**Where contacts brought in go:** the address book chosen in People, else the one of the account on
screen. With more than one that can be written, the question asked before anything is added has the
list of them, each with its account; another picked, the file is read again for who is there already.
One shared with you to be read only isn't in the list. A calendar file has its list of calendars
the same way.

**Agents and the command line** have `file.open`, `file.add`, `contacts.exportCsv` and
`contacts.exportVcf`. An agent can use them, and you're asked each time first: for an export, the
question says where the file would be saved, how many contacts would be in it, and which.

## 1. Bringing a CSV in

The file is read first. A window says how many people it holds and where they would go, and nothing
is added before **Add**. Nobody there already is changed.

- **Programs:** Outlook in English and in French, Google Contacts (its present columns and the older
  ones), Thunderbird. The columns are known by their name, whatever their order.
- **Form:** commas, semicolons or tabs, or the separator Excel is told on a first line (`sep=;`);
  UTF-8, UTF-16, or Windows-1252 as older Outlooks write.
- **Outlook's own columns:** what it writes for everyone (`SMTP`, `Normal`, `Unspecified`, `False`,
  the initials, an address shown by the name and itself) is passed over. What a card has no field for
  (children, hobby, language, location, referred by, the four of the user's own…) goes to the note
  with its name. An address given by Exchange's internal name is read from the name it's shown by.
- **Title:** beside a column for the job, `Title` is what comes before the name (`Dr.`); alone, it is
  the job.
- **Several values in one cell**, as Google writes them (`a@x.example ::: b@x.example`), are as many.
  Its own groups (`* myContacts`) aren't made categories, nor is `myContacts` from its `.vcf`.
- **Address beside Street:** Google's export for Outlook has both. The street's columns are the
  street, and `Address` is taken for the whole address said again (a supposition): it's left out
  when the street is in it, else it goes to the note. Alone, it is the street.
- **Dates:** `03/04/1980` is April or March as the computer that wrote it was set. The file says
  which when one of its dates can be read one way only (`25/12/2001`, `12/25/2001`), in any line and
  either column; else Outlook's columns in French mean the day comes first. A file with both orders,
  or that says nothing, leaves such a date in the note. A year of two digits, as Outlook writes it, is
  the last one that isn't to come, once the order is known.

What has no place on a card isn't lost without a word:

| In the file | What becomes of it |
|---|---|
| A second value for a field that holds one, a value past what a card holds, an e-mail address that isn't one, a kind of number of one's own (`Cabin`) | the contact's note, with the name of its column |
| A column no card has a field for, when something is in it | named in the window as ignored |
| A line with no name, address or number | counted as one that couldn't be read |
| Lines after a quote that is never closed, which takes them into its cell | each counted as one that couldn't be read |

**Someone there already.** A CSV has no identifiers. A person is taken for one in the account's own
address books when they have an e-mail address and a name in common, or when one of the two has that
address and no name; without an address, a number and a name; without either, a name and the rest of
the line, its categories aside. Two
people of one address (a family, `contact@…`) both come in: having someone twice is better than
losing them. Names are compared by their words, whatever their order, case or accents.

**Limits:** 16 MB and 50,000 contacts a file. 2,000 people come in at once: opening the file again
takes the next ones.

## 2. Writing a CSV

The columns are Outlook's, in English, in UTF-8. A few more are Quatrelle's own, which it reads back: the name as it is
shown, a nickname, a second mobile and other number, a second web page, and a fourth and fifth
e-mail address.

A number or an address past the columns of its kind takes one left free among the others. After the
export, a notice also says how many contacts have something no column can hold (a picture, a file, an
instant-messaging address, a sixth e-mail address), and how many contact groups were left out: a
group isn't a person. What isn't said: the kind of an e-mail address or of a web page (work, home),
and the lines other programs keep on a card for themselves, which aren't written.

Categories are separated by commas, as Outlook does. One with a comma or a semicolon in it is written
between quotes, which Quatrelle reads back as one category; Outlook, which has no such name, makes it
two.

**Formulas.** A spreadsheet runs a cell that begins with `=`, `+`, `-` or `@`, and a name can be a
stranger's. Such a text is written with an apostrophe before it, also after a semicolon, a tab or a
line break inside it, where some spreadsheets cut; Quatrelle takes it off when it reads the file. A
number (`+33 2 40 00 00 01`) and a line of a list in a note (`- like this`) can do nothing and are
written as they are.

## 3. One file of contact cards

**Export contacts (.vcf)** writes one card after the other, as **Forward contact** writes one. A contact in two accounts under one
identifier is there once if both say the same, else twice.

What is still on a server is asked for, and the notice says how many cards it's missing from: a
contact's own picture on Exchange and Microsoft 365, and the members of an Exchange group. The same
export a moment later has them (500 pictures are asked for each time, those that failed before after
the others). Two things it doesn't wait for, and says apart: the pictures a server didn't give though
it was asked more than once, and those past the 64 MB of pictures kept at once, which only an
address book or a search with fewer of them has. Left out, and said: a contact
group with a member who has no address or can't be read here (past 500 members on Exchange), and a
picture too big to be kept on this computer. The others go with all their members, by their
addresses. The follow-up flag, which is Quatrelle's own, isn't written.

The file is written as it's made and holds at most 256 MB, some eight thousand contacts with a
picture each: past that it's refused, one address book or one search at a time being less.

**Reading one back**, or another program's: a card is known by its identifier. One without (Google's
file has none) is known as a CSV's line is. An Exchange or Microsoft 365 account gives its own
identifiers to what comes in, so there a card is also known by what it says, each one there standing
for one of the file. 2,000 people, or 64 MB of pictures, come in at once: opening the file again
takes the next ones. A card cut short, or longer than 16 MB, is counted as one that couldn't be read;
an e-mail address that isn't one goes to the note. In the browser a file of 16 MB at most is read.

## 4. What was tried

Google Contacts' three exports of a real address book (names and e-mail addresses only): its own CSV,
the one for Outlook, and its `.vcf`. Classic Outlook in French: its CSV of ninety-two columns, for one
made-up contact, and its own card (vCard 2.1) with a picture. Files made after the other programs' own columns, and every shape
of hostile file we could think of (see `fuzz/README.md`, `contacts_csv` and `vcard`). Not tried: a
file fresh from Outlook in another language or from Thunderbird, bringing our files into any of the three, and a real Exchange
or Microsoft 365 account.
