# Desktop notifications

What Quatrelle tells on the desktop is chosen in one page, **File › Options › Notifications**: new mail,
reminders, Talk, Teams and Webex, each with its own card, and Do not disturb over them all. This page is
about new mail; the chats' own rules are in [talk.md](talk.md), [teams.md](teams.md) and
[webex.md](webex.md).

## 1. Which mail is told

| Choice | What shows a notification |
|---|---|
| **All new mail** (as Quatrelle comes) | What comes to an Inbox, a message a rule here then files in another folder too |
| **What stays in the Inbox** | The same, less what a rule files elsewhere |
| **Focused only** | What the Inbox sorts under Focused, whether its tabs are shown or not |
| **My contacts and favorites** | What someone in your contacts, or one of your favorite people, writes |
| **None** | Nothing |

With several accounts, each can have a choice of its own, or follow the one above. Whatever is chosen, a rule
that says "show a notification" shows one, and so does a snoozed message that comes back: you asked for those.
Mail the server itself files in another folder isn't told, nor mail older than a day.

The envelope in the notification area and the counts are about all new mail: they follow their own settings.

## 2. The buttons

The notification of **one** message can have **Mark as read**, **Delete** and **Flag**; the page says which. A
click on the notification itself opens the message.

| | New mail | A conversation | The click |
|---|---|---|---|
| **Linux, BSD** | The three, where the desktop says it shows buttons | Reply, Mark as read | Opens the message; under native Wayland, the desktop only brings the window forward |
| **Windows** | The three, on the screen and in the notification center | Reply, Mark as read | Opens the message |
| **macOS** | None | None | Opens the message |

- A button acts on the message its notification shows, wherever the window is and whatever is selected in it,
  an hour later as well. Moved or deleted meanwhile, that message isn't looked for: nothing is done, and it's
  said in the window, on the desktop too when nobody is looking at it. The notification keeps which message it
  is (its Message-ID and date), not only its place: another one that came to that place is left alone.
- **Delete** puts it in Deleted Items, never further, that message alone and not its conversation. The window
  says so with **Undo** beside it, and Ctrl+Z works as for any other. A message in Deleted Items already, or in a
  mailbox that has none, has no such button.
- **Flag** sets the flag; pressed on a message that has one, it leaves it.
- Several messages told at once have no buttons, nor has a message whose notification doesn't say which it is
  (an account kept online only) or that a rule filed elsewhere as it came.
- The notifications of new mail go once their mail is read, with their account when it's taken off, and as
  Quatrelle closes: nothing would answer them.

The command behind them is `mail.fromNotification`; the buttons are yours to press, so AI agents can't run it.
`notify.mail` changes the choices.

## 3. What is protected

- **Who wrote chooses nothing.** The buttons' words and number are Quatrelle's. A name and a subject are put on
  one line of at most 300 characters, without control characters or those that turn the text around, and are
  shown as text: their markup is escaped where the desktop reads some, and written through the document's own
  functions on Windows.
- **In front of a locked screen.** There are no buttons while the computer is locked, or when Quatrelle can't
  tell, and one shown before does nothing if it's pressed then; what is shown there is the desktop's choice, and
  *Show the subject*. A conversation's buttons are left out only when it's known to be locked. It's read from systemd's session and the desktop's screen saver on Linux, from the lock and
  sign-in screens on Windows. A screen locker that tells neither (some tiling desktops') isn't seen; on a desktop
  where neither is there to ask (FreeBSD, light desktops without `logind` nor a screen saver on the bus), new
  mail's notifications have no buttons.
- **Only the notification server is believed.** On Linux and the BSDs any program of the session can send a
  signal that looks like a press: it counts only when it comes from the connection that showed the notification.
- **What the desktop hides stays hidden.** Its own Do Not Disturb and settings are read, on GNOME, KDE and
  Windows, only for the page to say so.
