# Git for the server

A repository can name programs in its own settings, and Git starts them without a question: a filter when it compares a file, a
hook when it makes a worktree. OpenCode's server looks at the changes of a project as soon as somebody opens it. A clone doesn't
bring such settings, but a folder that was unpacked does, and an agent can write them.

So `git` in this folder stands in front of the real one on the server's `PATH`. For what the server itself runs, and what our
plugins run, it

- takes away what the repository names as a program (the list is `programs` in `git`), its hooks, and addresses that are
  commands (`ext::`). Where the settings outside of the repository have the same, theirs hold: those of the system, and the
  team's own file, which stands in for the user's `~/.gitconfig` (`environment` in `../start.ts`);
- leaves Git LFS as `git lfs install --local` sets it up, without the programs that the repository names for Git LFS. That is
  about Git's settings. In the file `.lfsconfig`, which this doesn't read, Git LFS itself takes no such names (tried with 3.8.1);
- has differences always look the same, whatever the user or the repository set: without colors, with `a/` and `b/`, and
  without programs that show them;
- looks into a repository inside of the project only when that one names no program. Otherwise only its commits count.

Commands of agents, terminals and all other programs have the real Git, as it is. Who asks, it knows by its parent: the server
starts its own calls itself, and gets the number of its process as it starts (`started` in `front.ts`). When that is missing, the
settings are taken away.

When the settings of a repository can't be read, Git doesn't run, and says why. Each call takes a few milliseconds longer: 5,
and 10 for a difference, where Git alone took 2 and 4 (measured in a small cloud computer).

`front.test.ts` has a trap for each kind of setting, on OpenCode itself.
