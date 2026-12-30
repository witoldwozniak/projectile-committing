---
status: accepted
date: 2026-12-30
decision-makers: the maintainer
---

# Agents' commands see the whole computer, and a small model checks them

## Context and problem statement

A command that an agent runs can read whatever the user can read. How much of the computer should it see, and what stops one that would do
harm?

## Considered options

1. Leave it: commands see everything that the user sees
2. Hide the usual places of secrets from commands
3. Show commands only the folders that the user lists
4. Commands see everything, secrets are kept in Proton Pass, and a small model checks risky commands before they run

## Decision outcome

Chosen: the fourth. Secrets belong in Proton Pass and not in files, so there is less for a command to find. A small model reads what an agent
is about to do and stops what looks dangerous, as "auto mode" of Claude Code does. The maintainer knows that this is no wall, and accepts the
risk that is left.

### Consequences

- A new permission stands beside "Ask first", "Accept edits" and "Full access": "Auto". How it works is in [the plan](../plan.md#auto).
- What the setup forbids or asks for holds before the small model is asked, and the model can't lift it.
- The checks take time and use a part of the user's limits.
- The choice is easy to undo: "Auto" is one of four choices for each conversation, and the hiding of folders can still be built.

## Pros and cons of the options

### Leave it

- Good: everything works that works in a terminal.
- Bad: with "Full access" nothing looks at what a command does.

### Hide the usual places of secrets

- Good: a command can't read a key that lies in one of them, whatever it tries.
- Bad: agents lose rootless Podman, `sudo` and programs with windows.
- Bad: automations aren't covered.

### Show only what the user lists

- Good: the strictest. What isn't listed can't be read or changed.
- Bad: the same losses, and a list to keep.

### Everything visible, secrets in Proton Pass, and a small model that checks

- Good: nothing is lost, and there are fewer requests than with "Ask first".
- Good: it also catches what isn't about secrets, such as deleting files that nobody can bring back.
- Bad: a model can be wrong in both directions, and somebody who knows it can hide from it.
