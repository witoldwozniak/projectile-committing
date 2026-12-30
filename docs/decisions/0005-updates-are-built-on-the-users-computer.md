---
status: accepted
date: 2026-12-30
decision-makers: the maintainer
---

# Updates are built on the user's computer, for now

## Context and problem statement

The app should update itself by a click in the window. Until now one updated it with Git and a script in a terminal. Where is
the new version built?

## Considered options

1. Download a version that GitHub built
2. Build it on the user's computer

## Decision outcome

Chosen for now: build on the user's computer, because nothing is published yet.

### Consequences

- The build tools have to be on the computer, so the page "Set up" gets them by a click too.
- An update takes minutes, so it is built in the background while the app goes on.
- The choice is easy to undo: a download can take the place of the build later, and the rest of the update stays the same.

## Pros and cons of the options

### Download a version that GitHub built

- Good: fast, and nothing is needed to build it.
- Bad: anybody can download it, and a version that others installed can't be taken back.

### Build on the user's computer

- Good: nothing is published.
- Bad: it needs Rust, Clang with `lld`, a C compiler and Blood, with room on the disk for the build.
- Bad: each update takes minutes.
