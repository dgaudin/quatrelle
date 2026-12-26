# The message list, your way

Which columns the table shows, folder by folder or everywhere, and rules that change how a message
looks in the list.

## 1. Columns

The columns belong to the message list as a **table** (View › Layout). Two ways to choose them:

- **Right-click a heading:** the columns there are, each on or off; remove the one clicked; put back the
  order or the widths.
- **Choose columns…**, in the same menu and in View › View settings: every column with its place in the
  order, moved up or down, by keyboard too.

| Shown until removed | Added when you want them |
|---|---|
| Importance, message icon, attachments, From, Received, Size, Categories, Flag status | To, Cc, Sent on, In folder, Account, Sensitivity, Due date (of a follow-up), Expires; and the checkboxes |

The subject is always there and takes what the others leave. In Sent Items, "From" shows the recipients, as
before, unless the To column is there. Drag a heading's edge to widen its column, a heading to move it; click it to
sort. A list too narrow for every column leaves out the added ones first; they come back once it's wider.

**One folder or all.** Every folder shares the same columns, widths, order and sort until one is given its
own: *Only for this folder, with its sort order*. From there, *Apply to every folder* or *Apply to the
folders within it* gives what the folder shown has to the others. A folder's own follow it when it's
renamed or moved here, and go when it's deleted, or no longer on the server; at most 500 folders have some.

**Saved views** (View › Current view) keep the columns added, their order and their widths. A view saved by an earlier
version keeps reading: what it doesn't say stays as Quatrelle has it. Saved in a folder with columns of its own, a view is written and nothing
else changes: the other folders take it when it's chosen.

Without the From column, the sender's warning, the scam mark and *External* lead the subject.

The list prints with the columns it shows ([printing.md](printing.md)).

## 2. How messages look: conditional formatting

**Conditional formatting…** (the "By Date" menu, or View › View settings) lists the rules, in order. A rule is a name,
what to look at, and a look. It applies in cards as in the table, in every folder.

| It looks at | It gives |
|---|---|
| Unread, flagged, overdue (a follow-up whose day is past), expired | A text colour |
| The conditions of [mail rules](rules.md): sender, recipients, only to me, I'm in To or Cc, subject, importance, sensitivity, category, size, dates, attachments, mailing list, automatic mail | A light background |
| | Bold, italic, struck through |

- Everything a rule looks at must hold. **Every rule that holds counts:** one can give the bold and another the
  colour. When two give a colour, the first one's is kept; the same goes for the background.
- What needs the whole message isn't offered: its text, its headers, a meeting request. The list has only
  what it shows, and never asks a server for more to colour a row.
- **Quatrelle's own looks** stand under the rules, each turned on or off: unread mail in bold in the
  application's colour, expired mail dim and struck through. The bar at the side of unread mail stays either way.
- **Always readable:** the colour chosen is moved toward the theme's text until it has 4.5:1 against the row it's
  on (the background of a rule, a selected row, a striped one), in light and dark. A background is as pale as the text needs.
- **Never by colour alone:** a screen reader says the names of the rules that hold, after the message's own
  marks.
- The preview line keeps its own colour. On paper, bold and struck through print; italic and
  colours don't.
- **A rule isn't a proof:** the name shown and the subject are the sender's own words, so someone using a name you
  trust gets the look its rule gives; the sender's warnings show whatever the rules say.
- At most 50 rules.

## 3. What it costs

A row's rules are looked at once, then again only when the list, the rules, the categories or the minute change:
never at each frame, and only for rows on the screen. With no rule, nothing is looked at.

A folder of 200,000 messages, release build, the middle time a frame takes, the
two versions run one after the other (`list_big.rs`, an ignored test; scrolled is a screenful at every frame):

| | Before | With these columns and looks | With 6 rules and 3 columns added |
|---|---|---|---|
| Cards, still | 2.0 ms | 2.0 ms | 2.0 ms |
| Cards, scrolled | 2.4 ms | 2.3 ms | 2.6 ms |
| Table, still | 2.1 ms | 2.0 ms | 2.0 ms |
| Table, scrolled | 3.3 ms | 3.2 ms | 4.2 ms |

## 4. From a script or an assistant

Everything is a command (`quatrelle-cli commands` has their parameters): `view.column`, `view.columnOrder`,
`view.columnWidth`, `view.ownColumns`, `view.giveColumns`, `view.arrange`, `view.reverseSort` and
`view.formatting`. In a rule, a colour is a number from 0 to 25: the categories' colours. An assistant's change to the rules, giving a
folder's columns to others and removing From are asked in the window first.

## 5. When the preferences are damaged

They are read field by field: a column, a width or a folder that can't be read is left out and the others
stay. A rule from a newer version, or one that can't be read, does nothing and is written back as it was. Every
count and length is capped. The fuzz target `list_look` reads them as hostile.

**Going back to 1.14:** once it writes the preferences, the rules, the columns added, the folders' own and the
removal of From and Received are gone. A list sorted by one of the new columns is sorted by date there.
