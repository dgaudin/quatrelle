# Keyboard shortcuts of your own

Quatrelle's keys are Outlook's. To change some or add your own, write a `keymap.json` file in the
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
