# The page for the phone

The same views as the window's, one at a time and with a phone's layout, as a page that `projectile-committing-phone` serves.
How to set it up, what keeps others out and how to work on it is in
[crates/phone-server/README.md](../phone-server/README.md).

| Folder | What it holds |
|---|---|
| `src/` | The app: what is open, the layout, what is kept on the phone, and the scenes for the gallery |
| `page/` | What the browser loads first, and the worker that keeps the files and shows notifications |
| `tests/` | The app in a real browser in a phone's size, and the program on the computer, against a real OpenCode server |

## What waits for the user

The number on "Home" is how much its list has, and so is the one on the app's icon. Both come from `projects::waiting`, with which
the window counts too. The icon keeps its last number while the app is closed, or can't know what waits.

Whether agents that write to each other a lot go on is asked there too. The app looks for that question every ten seconds while it
is open, and at once when the user comes back to it.

## What was written and not sent

It stays in the browser, by page. It is written down one second after the last letter, every ten seconds while somebody types
without a pause, and at once when the user leaves the app. So when the phone ends the page, at most that much is lost.

The next page takes over what a page left behind that is gone, and never what belongs to one that is open. Each page holds a
lock of the browser, which ends with it however it ends. An open page looks for the words of others every ten seconds.

When a conversation was deleted, its words go on in a new one, with a line that says where they were. So does a comment on a
file that wasn't finished. The line is left out only for a conversation that never began, because its first message was
refused. One that the computer already had when the user opened it did begin, whatever was heard of its last message.

## Known limits

- Files with a message that wasn't sent are kept up to 2 MB together. Larger ones have to be added again, and the app names them.

- When an agent wants to write a file, the window looks whether one is there already. That takes a command on the computer, which a
  phone may not start, so the request says that it isn't known.
- When a request or a Worker's question is answered elsewhere, or a duel doesn't need the user any more, the app takes the notification away. Chromium forgets a notification when a page asks
  for the list of them while it is being shown, and the app asks when a request comes or goes. So a notification that is shown
  at just that moment may stay until the user closes it. The computer sends one four seconds after its request, so this takes
  two requests close together.
