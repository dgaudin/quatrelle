# Accessibility

Quatrelle is made to be used with a screen reader (Narrator and NVDA on Windows, Orca on Linux,
VoiceOver on a Mac), without a mouse, and in high contrast.

## With a screen reader

- **The message list:** Up and Down go from message to message, and each is read as it's reached: who
  it's from, its subject, when, what it carries (unread, flagged, attachments, a sender to check), its
  categories and the names of your rules that hold; then its place, "3 of 120". Enter opens it.
- **Every control has a name:** buttons drawn as an icon, the ribbon, folders, days, appointments,
  contacts, tasks, the rows of the dialogs' lists. A day of a calendar is said with its full date and how
  many appointments it has; an appointment with when, where and in which calendar.
- **Fields go by the words beside them,** those anyone reads on the screen, in the same form: a line of a
  message shown next to a field is never taken for its name. A box for a day and one for a time say which
  they are.
- **A link in a chat** is said with where it goes, as the pointer over it shows; so is a quote with who
  wrote it.
- **What's chosen is said to be selected,** in lists, folders and calendars; only a box to tick is ticked.
  A folder says how deep it is, and whether the folders in it are shown.
- **Notices are read as they show:** at once for an error or a warning, once the reader has finished
  otherwise. Each is read once.
- **A question that waits for an answer** is read as it opens, by its title, and Escape is always its
  safe answer.
- **F6** goes from pane to pane, each said by its name ([keyboard.md](keyboard.md)).

A message's own page is read as text, paragraph by paragraph.

## Where the keyboard is

From the first Tab, arrow or F6, the control the keyboard is on has a ring round it, in every window,
until the mouse is used. A text box shows its own cursor.

## High contrast

The interface in few colours that stand well apart: text at 7:1 at least on what's under it (level AAA of
the [Web Content Accessibility Guidelines](https://www.w3.org/TR/WCAG22/#contrast-enhanced)), what's
chosen at 3:1 from the rest, an edge round fields, buttons and appointments. A message's own colours are
kept where they can be read, else adjusted.

It is on whenever your system asks for it:

| System | Where |
|---|---|
| Windows | Settings › Accessibility › Contrast themes. The theme's own colours are used |
| GNOME, KDE, and others whose settings portal says it | The desktop's accessibility settings, High contrast |
| macOS | System Settings › Accessibility › Display › Increase contrast (not tried on a Mac yet) |
| The browser | As the browser says the system asks for it |

Elsewhere, or to have it in Quatrelle alone: File › Options › General › **High contrast**. It comes before
the system's accent colour; Theme still chooses light or dark, unless a Windows contrast theme does.

To see the text larger: File › Options › General › Text size, or Ctrl and + ; the system's own text size
is followed too.

## What's left

See number 14 in [gaps.md](gaps.md). A control you can't reach, or that isn't said well, is a bug: please
[open an issue](https://github.com/dgaudin/quatrelle/issues).
