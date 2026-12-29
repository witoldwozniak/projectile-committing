# The page for the phone

The same views as the window's, one at a time and with a phone's layout, as a page that `projectile-committing-phone` serves.
How to set it up, what keeps others out and how to work on it is in
[crates/phone-server/README.md](../phone-server/README.md).

| Folder | What it holds |
|---|---|
| `src/` | The app: what is open, the layout, what is kept on the phone, and the scenes for the gallery |
| `page/` | What the browser loads first, and the worker that keeps the files and shows notifications |
| `tests/` | The app in a real browser in a phone's size, and the program on the computer, against a real OpenCode server |

## Known limits

- When an agent wants to write a file, the window looks whether one is there already. That takes a command on the computer, which a
  phone may not start, so the request says that it isn't known.
- When a request is answered elsewhere, the app takes its notification away. Chromium forgets a notification when a page asks
  for the list of them while it is being shown, and the app asks when a request comes or goes. So a notification that is shown
  at just that moment may stay until the user closes it. The computer sends one four seconds after its request, so this takes
  two requests close together.
