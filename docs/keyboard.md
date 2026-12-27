# The keyboard

Quatrelle's keys are classic Outlook's for Windows, as
[its public page of shortcuts](https://support.microsoft.com/en-us/office/keyboard-shortcuts-for-outlook-3cdeb221-7ae5-4c1d-8c1d-9e63216c1efd)
lists them (Cmd for Ctrl on a Mac). File › Options › General › **Keyboard shortcuts** shows them all,
your own included, with a box to find one.

## From any module

| Key | What it does |
|---|---|
| Ctrl+Y | Go to a folder, by its name. In a text being written: Redo |
| Ctrl+Shift+I, Ctrl+Shift+O | The Inbox, the Outbox |
| Ctrl+Shift+A | A new appointment |
| Ctrl+Shift+Q | A new meeting |
| Ctrl+Shift+C | A new contact |
| Ctrl+Shift+L | A new contact group. In a message's text: a bulleted list |
| Ctrl+Shift+K | A new task |
| Ctrl+Shift+G | The selected message's flag, with its dates and its reminder |
| Ctrl+Shift+F | The advanced search |
| F11 | Look for a person |
| F6, Shift+F6 | The next pane, the one before |

Those that open something work while a message is written in the reading pane too; Ctrl+Y,
Ctrl+Shift+G and Ctrl+Shift+L don't, nor does any key the text uses.

**F6** goes round the panes on screen: the ribbon, the folders, the messages, the reading pane, the
To-Do bar (in the other modules, their own). The pane it reaches is outlined until the mouse is used,
and a screen reader says its name. There, Tab goes from one control to the next; the arrows, Enter and
Delete act on what has the keyboard, no longer on the message list; in the reading pane, the arrows
and Page Up and Down scroll the message.

Wherever Tab or the arrows go, the control the keyboard is on has a ring round it until the mouse is used
([accessibility.md](accessibility.md)).

**A look at the calendar, the people or the tasks:** with the keyboard on Calendar, People or Tasks at the
window's edge (Tab goes there), Alt+Down shows beside it what the pointer resting on it shows, and goes in
it; Esc goes back to the button and does nothing else, and Tab out of it closes it.

## The ribbon by its letters

Press Alt and let it go, or press F10: each tab shows a letter. Type it, and each of the tab's
buttons shows its own, one letter or two; type those to press the button. A folded group (in a narrow
window) shows its buttons' letters once opened; a menu opened this way is gone through with the arrows
and Enter. In a window too narrow for the ribbon, Left and Right bring the buttons out of sight.

- **Esc** goes back a level, then puts the letters away. So do a click, Alt or F10 again, or any key
  with Ctrl or Alt, which then does what it always does.
- Alt with another key, AltGr, Alt+Tab and Alt with the digits of a character never show them.
- They are there in the main window, a message's own window and a message being written. What's typed
  for the ribbon never goes into the text.
- They come from the buttons' names in your language, no two alike in a tab, and stay the same from
  one time to the next. In Arabic, Chinese, Hebrew, Japanese, Korean and Russian they are Latin letters,
  from the English names.
- On a Mac, Option types characters: use F10. In the browser too, where F6 and F11 stay the browser's.

## Shortcuts of your own

To change some keys or add your own, write a `keymap.json` file in the
folder that holds Quatrelle's account list and settings: `%APPDATA%\Quatrelle` on Windows,
`~/Library/Application Support/Quatrelle` on a Mac, `$XDG_DATA_HOME/quatrelle` (usually
`~/.local/share/quatrelle`) on Linux and the BSDs, the folder named by `--data` or
`QUATRELLE_DATA`, or a portable copy's `QuatrelleData`. Quatrelle reads it as it starts: restart it
after a change. The browser version reads no such file.

Each entry is a key, or two keys pressed one after the other, and the command it runs, by the id
that `quatrelle-cli commands` lists:

```json
{
  "j": "list.next",
  "k": "list.prev",
  "g i": {"command": "folder.unified", "params": {"role": "inbox"}},
  "g s": {"command": "folder.unified", "params": {"role": "sent"}},
  "Ctrl+Shift+M": "mail.new",
  "Ctrl+R": null
}
```

- **A command:** its id, or `{"command": id, "params": {…}}` with the params it takes (those
  `--cmd 'id={…}'` gives it).
- **`null`:** the key does nothing; its own command is taken away.
- **Two keys:** a space between them (`g i`); the second within two seconds of the first. A key
  that begins two keys does nothing alone.
- **A key:** a letter, a digit or a key's name (`Enter`, `Delete`, `Down`, `PageUp`, `F5`,
  `Plus`, `Slash`…), after `Ctrl`, `Alt` and `Shift` (`Ctrl+Shift+R`). `Cmd` is the same as
  `Ctrl`, so one file serves a Mac and a PC. A letter is the same in either case: write `Shift`.

Yours come first: a key of the file that Quatrelle uses too, F10 included, does what the file says.
Every key the file doesn't name keeps Quatrelle's shortcut; the log says each one the file takes.
A single key without `Ctrl` or `Alt` still types in a text box, and Esc, Ctrl+E and Ctrl+F1 stay
the window's. On Windows, `Alt` and a digit alone (`Alt+1`) type a character by its code, so they
can't be bound there: such an entry is left out and named in the notice (with `Shift` or `Ctrl`
added, it can).

What Quatrelle asks about before doing it never runs from a key of your own: removing an account,
emptying or deleting a folder, deleting a contact, a task, a calendar or an address book, deleting
mail for good (`mail.deleteForGood`, or a `"permanent"` param), and trusting another domain or
server. A key bound to `mail.delete` asks first in Deleted Items, as Delete does.

The file is read as anything from outside is: at most 64 KB and 500 entries. A file Quatrelle
can't read leaves its own keys as they are, and says why. An entry it can't use (a command it
doesn't have, a key it doesn't know, a command it asks about first) is left out: Quatrelle names
it, and its log says why.
