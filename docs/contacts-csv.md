# Contacts as CSV

**File › Open & Export › Contacts (CSV)** brings in the contacts another program exported, and
writes those shown in People to a file Outlook, Google Contacts and Thunderbird read. A `.csv`
opened with Quatrelle does the same as **Import contacts**. Agents and the command line have
`file.open`, `file.add` and `contacts.exportCsv`.

A CSV holds less than a contact card (`.vcf`). To keep everything someone has on theirs, a picture
included, **Forward contact** makes their card; an Outlook data file (`.pst`) takes a whole account's.

## 1. Bringing a file in

The file is read first. A window says how many people it holds and where they would go, and nothing
is added before **Add**. Nobody there already is changed.

- **Programs:** Outlook in English and in French, Google Contacts (its present columns and the older
  ones), Thunderbird. The columns are known by their name, whatever their order.
- **Form:** commas, semicolons or tabs, or the separator Excel is told on a first line (`sep=;`);
  UTF-8, UTF-16, or Windows-1252 as older Outlooks write.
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
  or that says nothing, leaves such a date in the note, and so does a year of two digits.

What has no place on a card isn't lost without a word:

| In the file | What becomes of it |
|---|---|
| A second value for a field that holds one, a value past what a card holds, an e-mail address that isn't one, a kind of number of one's own (`Cabin`) | the contact's note, with the name of its column |
| A column no card has a field for, when something is in it | named in the window as ignored |
| A line with no name, address or number | counted as one that couldn't be read |

**Someone there already.** A CSV has no identifiers. A person is taken for one in the account's own
address books when they have an e-mail address and a name in common, or when one of the two has that
address and no name; without an address, a number and a name; without either, the whole line. Two
people of one address (a family, `contact@…`) both come in: having someone twice is better than
losing them. Names are compared by their words, whatever their order, case or accents.

**Limits:** 16 MB and 50,000 contacts a file. 2,000 people come in at once: opening the file again
takes the next ones.

## 2. Writing a file

The people shown are written: those of the search and of the address book chosen. The columns are
Outlook's, in English, in UTF-8. A few more are Quatrelle's own, which it reads back: the name as it is
shown, a nickname, a second mobile and other number, a second web page, and a fourth and fifth
e-mail address.

A number or an address past the columns of its kind takes one left free among the others. After the
export, a notice says how many contacts have something no column can hold (a picture, a file, an
instant-messaging address, a sixth e-mail address), and how many contact groups were left out: a
group isn't a person. What isn't said: the kind of an e-mail address or of a web page (work, home),
and the lines other programs keep on a card for themselves, which aren't written.

**Formulas.** A spreadsheet runs a cell that begins with `=`, `+`, `-` or `@`, and a name can be a
stranger's. Such a text is written with an apostrophe before it, also after a semicolon, a tab or a
line break inside it, where some spreadsheets cut; Quatrelle takes it off when it reads the file. A
number (`+33 2 40 00 00 01`) and a line of a list in a note (`- like this`) can do nothing and are
written as they are.

## 3. What was tried

Google Contacts' two CSV forms, its own and the one for Outlook, from a real address book (names and
e-mail addresses only). Files made after the other programs' own columns, and every shape of hostile
file we could think of (see `fuzz/README.md`, `contacts_csv`). Not tried: a file fresh from Outlook or
Thunderbird, and bringing our files into any of the three.
