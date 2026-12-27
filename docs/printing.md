# Printing

**File › Print** (Ctrl+P) shows the pages as they will print, on every system, in Quatrelle's own
window: the pages at the right, what is chosen at the left. Nothing is sent before **Print**. The
preview is drawn from the very document that is sent, so what is seen is what prints: while the pages
are laid out again after a choice, or the attachments made ready, **Print** can't be pressed.

It opens on what the window shows: in Mail the message read, those selected, or the list; the
calendar's days; the contacts; the tasks; and, from an appointment's or a contact's form, what the
form holds, saved or not. In a message's own window it opens there. **Quick print**, on a message's
menus, asks nothing: the message goes to the default printer at once. With no default printer, or for
a message longer than one document holds, the page opens instead and says why.

## 1. What is chosen

| Choice | |
|---|---|
| Printer | The system's printers. The last one picked is offered again until Quatrelle closes, else the system's default one; never another, even alone in the list: with neither, **Print** waits for one to be picked, and the page says so. |
| Copies | Made by the printer. One that makes none by itself is given them in the document, each starting on a new sheet when both sides are printed. More pages than one document holds (5,000) are refused, never fewer copies sent. |
| Style | Below. |
| Pages | All of them, or those typed: `1-3, 5, 8-`. Only those are in the document sent; each keeps its number. |
| Sides | One, or both, turned on the long edge or the short one. Not offered for a printer that says it prints on one side only. |
| Page setup | Upright or on its side, paper, margins; under **More choices…**, each margin and what is said over and under each page (its number, how many there are, the day it is printed, your name, the title, a text of your own). Kept for each style. |
| Text only | For mail: the words the reading pane shows, without their layout, pictures and colours (a table's row on a line, its cells between bars); nothing the message hides. Kept with the page setup. |
| The addresses of links | For mail: beside each link whose words don't say it, its address between parentheses. Off at first; kept with the page setup. A link whose words are themselves an address of another site has its true one said either way. |
| Attachments | The message's attachments printed after it: pictures, text files, PDFs and attached messages. The others are named as not printed. |

The other ways are at the foot of the choices: the system's own print window where there is one, the
pages saved as a PDF, or opened in the PDF viewer.

## 2. The styles

| Of | Style | |
|---|---|---|
| A message, an appointment, a contact, a task | Memo | Its title, its details, its text; a message as it reads (below). Several messages selected print one after the other, each on a new page. |
| The list of messages | Table | The list as it is shown, with its headings, its columns and their order; or the messages selected alone. |
| The contacts, the tasks | Table | The list as it is shown. |
| The calendar | Day, Week, Month | A page to each, the hours down the side as the view has them, a second time zone's beside them. |
| | Day, tasks and week in three columns | A page to a day: its hours, the tasks to do, its week. |
| | List | The days with something on them. |

A list or a calendar has your name, the page's number and the day it is printed under each page; a
message, its page's number.

### A message as it reads

A message in HTML prints as the reading pane shows it: its titles, bold, italic, underlined and struck
words, colours, sizes and typefaces (those this computer has), lists, quotes with a line down their
side, links, rules, tables and pictures. **Save as PDF** makes the same pages. Mail in plain text prints
as its text. A message that would take too long to lay out (made for that, in practice) prints as its
text alone, and the page and the paper say so.

- **Tables** keep their widths, lines, colours and merged cells. The headings of one that goes on to
  another page are said again there. One too wide for the paper is made smaller; past 40% of its size, its
  words are cut instead. No row is cut between two pages unless it's taller than half of one: then it's
  cut between two lines of its text.
- **Pictures** are the message's own, and those from the web that the message is already showing. None is
  asked for to print: one that isn't there prints as its description, a spacer or a tracking picture as
  nothing.
- **The page's own background** isn't printed; the colours of boxes and cells are. Pale words written for
  a dark page are made dark enough to be read on white, only where what's printed under them is pale: the
  white headings of a blue row stay white.
- **A title** is never left alone at the foot of a page.

## 3. How it reaches the printer

| System | |
|---|---|
| Windows | The print spooler, the page drawn by Windows' own PDF reader. No other program is started. |
| Linux, the BSDs, macOS | CUPS, through its own programs (`lpstat`, `lpoptions`, `lp`). |
| Linux and the BSDs, in a Flatpak or without CUPS | The desktop's print window (the XDG print portal), which asks for the printer and the copies. It is offered beside CUPS too. |
| The browser | The pages are handed over as a PDF, printed from its viewer. |

**Cancel** stops a document that hasn't gone. One stopped, or lost sight of, once it had begun to go is
said to be perhaps printed: the printer's queue tells, before it is tried again. Closing Quatrelle
waits a few seconds for a document on its way to the printer, or a PDF being saved; a PDF that couldn't
be written by then is told at the next start.

## 4. What is protected

- **The document:** written to a file only you can read, in a folder only you can open, just long
  enough for the printing system to take it, then removed.
- **An attachment** never reaches the printing system: a PDF's pages and a picture are drawn by
  Quatrelle, within the bounds it shows them with, and only their dots are printed. Nothing on the
  web is loaded to print, and no program is started for an attachment. What a PDF unpacks to is counted
  before it's drawn, as for its thumbnail and its preview (`mime::pdf`, [search.md](search.md)): one that
  would fill the memory, that asks for a password, or whose packings can't be told isn't drawn, and is said
  not to be readable. One protected against copying or printing that asks for no password is drawn, its
  streams counted in a copy in clear, which stays in memory. A long document of pictures kept without any
  loss (some twenty colour pages scanned at 300 dots an inch) is over what a file may unpack to, and isn't
  drawn either: **Open** gives it to the PDF reader. The pages Quatrelle made itself, shown before they're
  printed, aren't counted.
- **A message's body** is a stranger's: it's laid out from what the reading pane made of it, never from
  its HTML, away from the window's thread, and given up as soon as a choice makes it useless. Tables in
  tables are followed 40 deep, 200,000 lines laid out, 400 pictures read (96 MB of them, each within the
  limits it's shown with, a decoder that breaks down caught); what makes no sense as a length is held to
  the page. The work is counted too: each table is measured once and its cells laid out once, 20 million
  letters at most for a message, 100 million for a document. Saved by a command or an agent, it goes the
  same way; in the browser, which has no other thread, those bounds are what holds it.
- **A link's address** is said without the marks that turn letters around or don't show.
- **A printer's name** is chosen by whoever set it up, on the network too: one that could be taken
  for an option, a path or a command isn't offered. One that only announced itself on the network is
  neither chosen nor asked anything before it is picked.
- **A message that came encrypted** doesn't tell the printer's queue its subject: the job is called
  "Quatrelle".
- **What a printer's driver or a print server answers** is read guarded: one that breaks what reads it
  is said, and Quatrelle goes on. Its words are shown on a line, cleaned and cut.
- **An AI agent** can't print, and is asked about before it changes a page setup, which puts words over
  and under every page.
- **Bounds:** 500 pages to a document (the print page and its last page say when more was left out), 200 pages of PDFs
  attached, 5,000 rows to a list; the preview draws the pages on screen and keeps 96 MB of them.

## 5. What it doesn't do

A paragraph set in the middle or at the right outside of any table prints from the left, as the reading
pane shows it. A PDF has no Chinese, Japanese or Korean letters unless the fonts built into Quatrelle have
them (release builds have Japanese ones): the system's can't be put in it. `quatrelle-cli`, which draws no
picture, prints their descriptions, in the standard fonts. The printer's own
settings (trays, quality, staples) are in the system's print window. Pages per sheet, and a booklet,
aren't offered.
