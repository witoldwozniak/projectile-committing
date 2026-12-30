# The app on the phone

The app runs in the phone's browser and stands on its home screen. `projectile-committing-phone` runs on the computer: it
serves the page, pairs phones, passes their requests on to OpenCode and the tracker, and sends notifications. The page is
`crates/phone`, which draws the same views as the window.

## From the first command to the first notification

For an iPhone with iOS 17.4 or newer and the installed app ([team/README.md](../../team/README.md)). The phone works only
while the app runs on the computer: with its window open, or while its agents still work.

**1. Install the phone's part.** In the folder `team` of this repository:

```sh
git pull
bun install
bun run install-app --phone
```

It first says how long it takes and how much space it needs. Later updates without `--phone` keep the phone's part.

*When it fails:* it says what is missing, and the app that was installed before stays as it was. Run the same command again:
it goes on from where it was.

**2. Give the computer an address that only your phone reaches.** Install [Tailscale](https://tailscale.com/download) on the
computer and on the phone, and sign in with the same account on both. Then, on the computer:

```sh
sudo tailscale serve --bg 4180
tailscale serve status
```

The second one shows the address, such as `https://computer.tail1234.ts.net`. Tailscale keeps this over a restart,
and `sudo tailscale serve reset` ends it.

*When it says that HTTPS isn't enabled:* open [the DNS page](https://login.tailscale.com/admin/dns), turn on MagicDNS and
"HTTPS Certificates", and run it again. The name of your computer then stands in a public list of certificates, so rename
the computer first if its name is private.

**3. Tell the app that address.** Put yours in:

```sh
~/.local/share/projectile-committing/app/bin/projectile-committing-phone setup --address https://computer.tail1234.ts.net/
```

*When it says that agents may not use this program:* you ran it in a terminal of an agent. Use one of your own.

**4. Start the app again.** Right-click its icon, "Stop the team", and open it again. It now starts the phone's side too.

**5. Put the app on the phone.** On the iPhone, with Tailscale on, open the address in Safari. Touch Share, then "Add to
Home Screen", and open the new icon. From here on use only that icon: it has its own memory, and only it gets notifications.

*When Safari can't open the page:* Tailscale has to be on, on both. *When it says that the app isn't running, or shows an
error 502:* do step 4 again. If that doesn't help, `~/.local/share/projectile-committing/phone.log` has the reason. *When it
says "This address isn't known here":* repeat step 3 with exactly the address that Safari shows, and then step 4.

**6. Pair it.** On the computer, with the app open:

```sh
~/.local/share/projectile-committing/app/bin/projectile-committing-phone pair
```

Enter the code on the phone within five minutes. The app on the computer then asks "Is this device yours?", with the name
that the phone shows too. Click "It's mine", and the phone goes on by itself. Until then it sees and does nothing.

*When the code isn't right any more:* run `pair` again. Five wrong tries end a code. *When nobody clicks within ten
minutes:* the pairing ends, so start this step again. *When you didn't pair anything and are asked:* click "Remove it".

*When the phone says that nothing is here yet:* write your first message to an agent on the computer. Then the project shows up
on the phone too.

**7. Turn on notifications.** The phone offers it right after pairing: touch "Turn on notifications", then "Allow".

*When it doesn't offer it:* you are in Safari and not in the app from the home screen. *When you said no:* iPhone Settings,
Notifications, and there the app. If it isn't listed, delete the icon and do steps 5 and 6 again.

**8. Try it.** On the computer, ask an agent for something that needs your approval, and lock the phone. After about four
seconds it tells you. Touch the notification to see the request and answer it.

*When nothing comes:* look whether the app's settings on the computer have notifications on, and whether a Focus on the
iPhone keeps them back. When you answer within four seconds, none is sent.

`projectile-committing-phone phones` lists the paired phones, and `remove NAME` locks one out at once. A pairing ends by
itself after 400 days.

**To get rid of the phone's part**, stop the team, and then:

```sh
sudo tailscale serve reset
rm -f ~/.local/share/projectile-committing/{phones,phone-serve,phone-told,phone-push-key}.json
rm -f ~/.local/share/projectile-committing/app/bin/projectile-committing-phone
```

The first line ends everything that Tailscale serves from this computer, so leave it out if there is more than this. No phone
gets in after that, and the next `bun run install-app` leaves the phone's part out.

## With a server of your own

In place of Tailscale, a server of your own can sign you in first. The computer opens a tunnel to it, such as `ssh -R
127.0.0.1:4180:127.0.0.1:4180 server`, and the server passes a path or a name on to that port, over HTTPS. It may leave the
path in the requests or take it out. It must not hold back answers until they are complete, because replies stream. Give the
app a name of its own if other apps on that server aren't yours: pages under the same name can act for each other. Name what
the phone opens with `--address`, and name it again for another address. `--listen` changes the port.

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
| Too much of what the window keeps | `window.json` also holds what the user typed and didn't send. Only the colors of the projects are taken out of it, for folders that OpenCode has, and what is said about a mistake in the file never quotes it |
| Too much of what the program that delivers takes | On its socket it takes any answer, also that a new phone is the user's. So `src/questions.rs` hands on one question only, whether agents that write to each other a lot go on, and takes only its two answers. A phone names a question by a random number that counts while that question is open, and never what the other program calls it |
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
| `phone-serve.json` | What `setup` kept. When it is there, the app starts this program. Its log is `phone.log` |
| `phone.sock` | How the commands and the program that delivers reach the program that runs |

## Notifications

`src/notes.rs` says what is told: what waits for four seconds without being dealt with, also a Worker's question about its task and whether agents that write to each other a
lot go on, and as the window's settings say, what
failed or finished. That another phone was paired is told whatever they say. A phone can't take one back that was answered
elsewhere, so the app closes it when it is opened.

When the program is stopped while it sends, it ends only once that is written down, so nothing rings again after the next
start. Killed or crashed in that moment, it sends that one again. Whether agents go on is told again after a start, when it is still open.

## Work on it

```sh
cargo test -p phone -p phone-server
cargo install wasm-bindgen-cli --version 0.2.129 --locked --root target/tools         # the version in Cargo.lock
cd crates/phone && bun install && bunx playwright install chromium && bun run check   # needs `bun install` in team/ too
bun crates/phone/build.ts --quick                                                     # larger, and much faster
```

Without the installed app, `projectile-committing-phone serve --address URL` serves the page from target/phone. It needs an OpenCode server, as the
window does, and the program that delivers.

Run the browser tests with `bun run test`, which gives each file a process of its own. In one process, as plain `bun test` does it,
the browser of a later file loses its connection to the tests and ends, and they wait for it in vain. Why isn't known.

`crates/phone/tests/world.ts` starts all that the phone needs: a real OpenCode server, the stand-in model, a stand-in for the
user's own server, one for the push service and one for the tracker. With the tracker's own program (`tracker/README.md` says how
to build it) they run like this:

```sh
cd crates/phone && PROJECTILE_COMMITTING_TRACKER=$PWD/../../tracker/build/projectile-committing-tracker bun test tests/phone.test.ts
```
