---
status: accepted
date: 2026-12-29
decision-makers: the maintainer
---

# Put changed code into the open window while developing the app

## Context and problem statement

Whoever works on the app wants to see a change in the running window. Until now they built and started it again by hand.
Should the window restart by itself, or stay open and take the changed code?

## Considered options

1. Build and restart the window after each change
2. Put the changed functions into the open window, with Rune's feature `hot`
3. Neither

## Decision outcome

Chosen: into the open window, because that is more convenient for the maintainer. What this gives and needs is in
[dev/README.md](../../dev/README.md), "While you change the window".

### Consequences

- It needs one more program, `dx`, in the version that the pinned Rune names. It moves with Rune.
- A change that can't go into an open window restarts it, so the restart had to be built too.
- The installed app is the same with and without it: only a copy of the sources in `target/hot` has the feature.
- The choice is easy to undo: `dev/hot.ts`, its test, `dev/hot/` and one check in `App::connect` go.

## Pros and cons of the options

Seconds from saving to the new picture, measured in a trial before the choice, on 4 cores without a graphics card:

| Changed | Into the open window | Build and restart |
|---|---|---|
| `crates/app` | 3.4 to 3.8 | 3.4 to 3.8 |
| `crates/duel` | 3.7 to 4.0 | 5.1 to 5.2 |
| `crates/projects` | 4.6 to 5.5 | 5.3 to 5.4 |
| `crates/look` | 12.3 to 12.8 | 5.8 to 6.3 |

### Build and restart

- Good: simpler, and no other program is needed.
- Good: faster for a change in the shared styles.
- Bad: the window closes each time, and opens at its start.

### Into the open window

- Good: the conversation, what is being written and the place in it stay.
- Bad: slower for a change in the shared styles, because `dx` builds the crates one after the other.

### Neither

- Good: no work and nothing to maintain.
- Bad: every change means a build and a start by hand.
