# The app on the phone

The app runs in the phone's browser and stands on its home screen. `projectile-committing-phone` runs on the computer: it
serves the page, pairs phones, passes their requests on to OpenCode and the tracker, and sends notifications. The page is
`crates/phone`, which draws the same views as the window.

## Set it up

You need what the window needs (README.md in the main folder), and [bun](https://bun.sh) to build the page.

```sh
cargo install wasm-bindgen-cli --version 0.2.129 --locked --root target/tools   # the version in Cargo.lock
bun crates/phone/build.ts                                                       # the page, into target/phone
cargo build --release -p phone-server
target/release/projectile-committing-phone serve --address https://computer.example.ts.net/
```

It listens on `127.0.0.1:4180`, so the phone needs a way there. Both are encrypted, and `--address` names what the phone
opens:

- **Your private network.** With Tailscale, `tailscale serve --bg 4180` gives the port an HTTPS address that only your own
  devices reach.
- **A server of your own** that signs you in first. The computer opens a tunnel to it, such as
  `ssh -R 127.0.0.1:4180:127.0.0.1:4180 server`, and the server passes a path or a name on to that port. It may leave the path
  in the requests or take it out. It must not hold back answers until they are complete, because replies stream. Give the
  app a name of its own if other apps on that server aren't yours: pages under the same name can act for each other.

Then pair the phone, once:

1. On an iPhone, open the address in Safari, touch Share and "Add to Home Screen", and open the app from there. The app on the
   home screen has cookies of its own, and only it can get notifications.
2. With the app open on the computer, run `projectile-committing-phone pair` there in a terminal, and enter the code on the
   phone.
3. The app on the computer asks whether the phone is yours. Until you say so, the phone sees and does nothing, and after ten
   minutes the pairing ends. No command can say it.

`projectile-committing-phone phones` lists the paired phones, and `remove NAME` locks one out at once. A pairing ends by itself
after 400 days.

## What keeps others out

Behind this door are agents that run commands on the computer. What a server in front says about who is signed in is never
looked at, so a mistake there isn't enough to get in.

| Against | What is done |
|---|---|
| Somebody without a paired phone | Everything but the page's own files needs two secrets of 256 random bits: a cookie, which no script can read, and one that the page keeps and sends as a header. Only their SHA-256 is kept, and compared in constant time |
| Another program on the same computer | A browser sends the cookie to every port under the same name, so it opens nothing alone. The page's secret is only for pages of the same name and port |
| An agent that pairs a phone for itself | Agents may not run `projectile-committing-phone`: their commands are looked at (`team/config/setups/itself.ts`), another program stands in its place on their `PATH`, and it refuses by itself when it sees that an agent started it. And a new phone waits for the user's word |
| A phone that somebody else paired | Every window, the desktop and each phone that was paired before tell of it, and can remove it. A phone can't remove one that was paired before it |
| Guessing a code | It has 40 random bits, works once, ends after five minutes or five wrong tries, and there is only one at a time |
| A lost phone | `remove` counts from the next request on, and ends the streams that are open |
| Other websites | `Origin` and `Sec-Fetch-Site` have to be our own page's, `Host` one of the addresses, and the cookie is `SameSite=Strict`, `HttpOnly` and `Secure`. WebSockets are refused |
| A page in an answer | Answers may run nothing (`Content-Security-Policy: sandbox`), and the page loads nothing from elsewhere |
| Too much of what OpenCode can do | Only the calls in `src/calls.rs` are passed on, only for folders that OpenCode has a project or conversation in, and never those for terminals, commands, sign-ins and settings, nor going back in a conversation, which can change files. A message can bring files, but no address of one: OpenCode would show what is in any file of the user's. Web pages and terminals can't be put on the computer's display. Keys, and whatever else can hold a secret, are taken out of the lists of providers and settings. What is refused stands in the terminal |
| Another program that took the tracker's port | The tracker's token goes out only on a connection on which the tracker proved who it is ([format/README.md](../../format/README.md)) |
| Being used to call others | Notifications go only to the services of Apple, Google, Mozilla and Microsoft |

What stays open:

- **Whoever has the unlocked phone, or its cookie and what its page keeps, can run commands on the computer as you.** A phone
  writes to agents, answers approvals and sets how far agents may go, up to asking for nothing any more. Remove a phone that
  you lost at once.
- An agent that hides what it does can get past all that keeps it from this program, as it can with `opencode`: its commands run
  as the same user, so they can also answer the note about a new phone in the user's place, or read and write the files below.
  Only a sandbox would end that.
- Other pages under the same name and port, in another folder of it, can read what this page keeps. Give the app a name of its
  own (above).
- What the phone last knew stays in its browser for the time without a connection, and goes when it is removed and next opened.
- Notifications show on the lock screen, with what an agent asks for, unless the phone's own settings hide that. A removed
  phone may still get those that were sent before: one that was off gets them for up to 12 hours.

## Files

All are in `~/.local/share/projectile-committing`, for the user only:

| File | What it holds |
|---|---|
| `phones.json` | The paired phones, the fingerprints of their secrets, whether the user said that they are theirs, and where their notifications go |
| `phone-push-key.json` | The key that signs notifications. With a new one, each phone has to be opened once to get them again |
| `phone-told.json` | What each phone was told, so nothing is told twice |
| `phone.sock` | How the commands and the program that delivers reach the program that runs |

## Notifications

`src/notes.rs` says what is told: what waits for four seconds without being dealt with, and as the window's settings say, what
failed or finished. That another phone was paired is told whatever they say. A phone can't take one back that was answered elsewhere, so the app closes it when it is opened.

## Work on it

```sh
cargo test -p phone -p phone-server
cd crates/phone && bun install && bunx playwright install chromium && bun run check   # needs `bun install` in team/ too
bun crates/phone/build.ts --quick                                                     # larger, and much faster
```

Run the browser tests with `bun run test`, which gives each file a process of its own. In one process, as plain `bun test` does it,
the browser of a later file loses its connection to the tests and ends, and they wait for it in vain. Why isn't known.

`crates/phone/tests/world.ts` starts all that the phone needs: a real OpenCode server, the stand-in model, a stand-in for the
user's own server, one for the push service and one for the tracker. With the tracker's own program (`tracker/README.md` says how
to build it) they run like this:

```sh
cd crates/phone && PROJECTILE_COMMITTING_TRACKER=$PWD/../../tracker/build/projectile-committing-tracker bun test tests/phone.test.ts
```
