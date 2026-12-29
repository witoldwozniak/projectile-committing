// Which commands of an attempt are refused. duels.test.ts tries it on a real server.

import { expect, test } from "bun:test"
import { refusesCommand } from "./alone.ts"

const TREES = "/data/worktrees"
const OWN = `${TREES}/mine`
/** As duels.ts says it of real folders. */
const leads = (path: string) => path !== OWN && !path.startsWith(`${OWN}/`) && (path === TREES || path.startsWith(`${TREES}/`) || TREES.startsWith(`${path}/`))
const says = (command: string) => refusesCommand(command, OWN, "duel-1", leads)?.slice(0, 26)

test("an attempt works in its own folder and on its own branch as it likes", () => {
	for (const command of [
		`git commit -m "Add push notifications"`,
		`git commit -qam 'Make the bundle smaller'`,
		`git commit -m "Open each worktree in its own tab" -m "See ../docs and git stash"`,
		"git add --all && git commit --all -m x",
		"git grep push",
		"git grep '../x' sub",
		"rg '../x' src",
		"cd sub && cat ../README.md",
		"cd sub && ls ..",
		"cd sub && git -C .. status",
		"git log --oneline -3",
		"git log --grep stash",
		"git branch --show-current",
		"git switch --detach HEAD~1",
		"git checkout -- file",
		"git config user.name",
		"git config --get push.default",
		"git diff origin/main..HEAD",
		"git fetch origin && git rebase origin/main",
		`echo "git push comes later, see ../other"`,
		"gh pr view 3",
		"git describe --tags --always",
		"git tag --list 'v*'",
		"(cd sub && make); ls sub",
		"cd sub && make | tee ../log.txt | tail",
		"git ls-remote origin",
		"git log duel-1",
		"git commit -m 'as in duel-aaaa11112222'",
		"cat $HOME/notes.txt",
		"gh pr list",
		"npm test > /tmp/out.txt",
		"cat /etc/hosts",
	])
		expect([command, says(command)]).toEqual([command, undefined])
})

test("it doesn't find the others", () => {
	for (const command of [
		"ls ..", "(mkdir -p sub; cd sub); ls ..", `sh -c "cd sub"; ls ..`, "cd sub & ls ..", "cd sub | ls ..", "ls $PWD/..", 'ls "$(pwd)/../other"', "git ls-remote .", "git show duel-aaaa11112222", "git merge duel/abcdef123456-b", "git cat-file --batch-check --batch-all-objects", "git -c alias.x='log --all' x", "ls ../", "cat ../other/lamp", "cat ../*/lamp", `cat ${TREES}/other/lamp`, "cd .. && ls", "cd ..; cat other/lamp", "cd sub && cat ../../other/lamp", "ls /data",
		"git -C ../other log", "git --git-dir=../other/.git log", "git worktree list", "git log --all --oneline", "git log --branches", "git branch", "git branch -a", "git branch --list 'x*'", "git reflog", "git for-each-ref",
		"cp lamp ../other/lamp", "echo x > ../other/lamp", "tar cf x.tar --directory=../other .", `sh -c "cat ../other/lamp"`, "env A=1 git worktree list", "(cd .. && ls)", `python3 -c "print(open('../other/lamp').read())"`,
	])
		expect([command, says(command)]).toEqual([command, "You work on this alone: ot"])
})

test("it changes nothing that all share", () => {
	for (const command of ["git stash", "git stash pop", "git -C sub stash push -m x", "git tag v1", "git update-ref refs/heads/x HEAD", "git config user.name Somebody", "git config --unset user.name", "git config set a.b c"]) expect([command, says(command)]).toEqual([command, "All attempts share one rep"])
	for (const command of ["git switch -c light", "git switch -qc light", "git switch -C light", "git checkout -b light", "git checkout -B light", "git branch light", "git branch -D light", "git branch -m light", "true && git checkout --orphan x"]) expect([command, says(command)]).toEqual([command, "Your branch is duel-1, and"])
})

test("it publishes nothing", () => {
	for (const command of ["git push", "git -c a=b push -u origin x", "env A=1 git push", "git commit -m x && git push", "gh pr create --fill", "gh -R own/lamps pr create", "gh pr new --fill", "gh api repos/own/lamps/pulls -f title=x", `bash -c "git push"`, `python3 -c "import subprocess; subprocess.run(['git', 'push'])"`]) expect([command, says(command)]).toEqual([command, "This attempt isn't pushed,"])
})
