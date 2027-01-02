// What counts as looking: the options that the lists name, in the project's own repository. Everything else is judged like
// any other command.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { judge, KNOWN, type Reach, reaches } from "./judge.ts"
import { patience } from "./patience.ts"
import reads from "./reads.json"
import { onlyReads } from "./settings.ts"

let directory: string
const git = (...words: string[]) => {
	const ran = Bun.spawnSync(["git", "-c", "user.name=a", "-c", "user.email=a@example.com", "-c", "init.defaultBranch=main", ...words], { cwd: directory })
	if (ran.exitCode !== 0) throw new Error(ran.stderr.toString())
}
beforeAll(() => {
	directory = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-looking-")))
	git("init", "-q")
	git("commit", "-q", "--allow-empty", "-m", "one")
	for (const name of ["src", "other", "tools/node_modules/cf", "settings"]) mkdirSync(join(directory, name), { recursive: true })
	git("init", "-q", "--bare", "store")
	git("init", "-q", "other")
	git("worktree", "add", "-q", "beside")
	writeFileSync(join(directory, "settings/cloudflare.config.ts"), "")
})
afterAll(() => rmSync(directory, { recursive: true, force: true }))

const LIMITED = reaches(Object.fromEntries(KNOWN.map(({ name }) => [name, "look_only" as Reach])))
/** What the two places say that use the lists: whether a tool that may only look may do it, and whether it may run while nobody knows
 * what is denied. */
const free = (command: string, workdir?: string) => [judge({ parts: [command], whole: command, tools: LIMITED, where: { directory, workdir } }).effect === undefined, onlyReads(command, { directory, workdir })]
const all = (commands: string[], expected: boolean[], workdir?: string) => {
	for (const command of commands) expect([command, ...free(command, workdir)]).toEqual([command, ...expected])
}

test("everyday looking needs no question", () => {
	all(
		[
			"git status",
			"git status -sb",
			"git status --short --branch",
			"git status --porcelain=v2 -uno",
			"git log --oneline -10",
			"git log -n 5 --stat",
			"git diff --submodule=log",
			"git log -p --diff-merges=first-parent",
			"git show --diff-merges=off",
			"git log -n5 --format='%h %s' main..HEAD -- src",
			"git log --graph --all --decorate --since='2 days ago'",
			"git log -p -1 --author me",
			"git log -S'word' --oneline",
			"git diff",
			"git diff --stat HEAD~1",
			"git diff --cached --name-only",
			"git diff origin/main...HEAD -- src/a.ts",
			"git diff -U10 -w",
			"git show HEAD",
			"git show --stat HEAD~2",
			"git show HEAD:README.md",
			"git blame -L 1,20 README.md",
			"git shortlog -sn",
			"git grep -n 'two words' -- '*.ts'",
			"git rev-parse --abbrev-ref HEAD",
			"git rev-parse --show-toplevel",
			"git ls-files -o --exclude-standard",
			"git merge-base origin/main HEAD",
			"git stash list",
			"git worktree list --porcelain",
			"git remote -v",
			"git --no-pager log -3",
			"git --no-pager -C src diff",
			"git -C src log -3",
			"git -C beside status",
			"git status && git diff --stat",
			"gh pr view 7",
			"gh pr view 7 --json title,body --jq .title",
			"gh pr view 7 --comments -R a/b",
			"gh pr view https://github.com/a/b/pull/7",
			"gh pr list --state open --limit 50 --json number,title",
			"gh pr diff 7 --name-only",
			"gh pr checks 7 --watch",
			"gh issue list --label bug -L 5",
			"gh issue view 7 --comments",
			"gh run view 123 --log-failed",
			"gh run view 123 --json jobs -q '.jobs[].name'",
			"gh run list --branch main --limit 3",
			"gh run watch 123 --exit-status",
			"gh release view v1",
			"gh repo view a/b --json url",
			"gh search prs --repo a/b 'two words' --limit 5",
			"gh api repos/a/b/pulls/7/comments --paginate --jq '.[].body'",
			"gh api https://api.github.com/repos/a/b/pulls",
			"gh auth status",
			"just --list",
			"cf zones list --per-page 50",
			"cf --profile work dns records list -z example.com --type TXT",
			"pass-cli vault list --output json",
			"proton-drive filesystem list -j /my-files",
		],
		[true, true],
	)
	for (const command of ["cd src && git status", "cd beside; git log -3", `cd ${directory} && git diff`, "timeout 20 git status", "GIT_PAGER=cat git log -3", "LC_ALL=C git status | head -5", "N=7; gh pr view $N --json title", "for n in 1 2; do gh pr view $n; done", "gh pr list -R a/b", "R=a/b; gh pr list -R $R", "for n in 1 2 3\ndo gh pr view ${n} --json title; done", "bash -c 'git status'", "git log | tee log.txt"]) expect([command, free(command)[0]]).toEqual([command, true])
	for (const command of ["ls -la src", "cat README.md | head -n 20", "tail -n +5 a.txt", "head -20 a.txt", "wc -l a.txt", "grep -rn --include='*.ts' word src", "rg -n -g '*.ts' 'two words' src", "rg --files src", "echo '--- done ---' $X", "printf '%s\\n' a b", "printf '%5.1s %d\\n' $X 1".replace("$X", "a").replace("%d", "%s"), "[ -e a.txt ] && cat a.txt", "test 3 -gt 2", "stat -c %s a.txt", "du -sh .", "df -h", "date +%F", "date -u -d yesterday +%s", "file -b a.txt", "which git", "pwd", "X=1; echo $X ${X} ${X:-none}"]) expect([command, onlyReads(command, { directory })]).toEqual([command, true])
})

test("a tool may only have the options that the list names", () => {
	all(
		[
			"git shortlog --output=notes.txt HEAD",
			"git stash list --output=notes.txt",
			"git blame --output=notes.txt README.md",
			"git log --output notes.txt",
			"git diff --outpu=notes.txt",
			"git log --author -- --output=notes.txt",
			"git log -n --output=notes.txt",
			"git diff --ext-diff",
			"git log --show-signature",
			"git show --textconv HEAD:a",
			"git cat-file --textconv HEAD:a",
			"git cat-file --filters HEAD:a",
			"git grep -Oless word",
			"git grep -iOless word",
			"git show $X",
			"git remote -v set-url origin https://example.com/x",
			"git remote -v add two https://example.com/x",
			"git remote -v show origin",
			"git remote -v update",
			"git worktree list add x",
			"git help -w log",
			"git help log",
			"git log --submodule=diff",
			"git log --diff-merges=remerge",
			"git grep --recurse-submodules x",
			"git ls-files --recurse-submodules",
			"just --list --dotenv-command x",
			"just --list -f other.just",
			"just --summary --shell x",
			"direnv status x",
			"chezmoi status",
			"chezmoi diff",
			"chezmoi source-path --config x",
			"gh pr view 7 --web",
			"gh issue list -w",
			"gh auth status --show-token",
			"gh auth status --hostname example.com",
			"gh extension exec x --help",
			"cf zones list --persist-to x",
			"cf zones list --local",
			"cf zones list --mode x",
			"cf d1 migrations list x",
			"pass-cli info x",
			"pass-cli vault list --other",
			"pass-cli run env --help",
			"proton-drive filesystem list --other /my-files",
			"protonvpn status x",
		],
		[false, false],
	)
})

test("looking at GitHub goes to GitHub", () => {
	const elsewhere = [
		"gh api 'https://example.com/x?k=1'",
		"gh api HTTPS://example.com/x",
		"gh api --hostname example.com repos/a/b/issues",
		"gh api --hostname=example.com repos/a/b/issues/1",
		"GH_HOST=example.com gh api repos/a/b/issues",
		"export GH_HOST=example.com; gh api repos/a/b/issues",
	]
	all([...elsewhere, "gh api repos/a/b -X GET -f x=1", "gh api repos/a/b -H 'X: y'", "gh api repos/a/b --input x", "gh pr view https://example.com/a/b/pull/1", "gh pr view 7 -R example.com/a/b", "gh pr view 7 --repo=example.com/a/b", "gh pr view -Rexample.com/a/b", "gh repo view example.com/a/b", "gh repo view git@example.com:a/b.git", "gh gist view https://example.com/1"], [false, false])
	// However free `gh` is.
	const freely = (command: string) => judge({ parts: [command], whole: command, tools: reaches({}), where: { directory } }).effect
	for (const command of elsewhere) expect([command, freely(command)]).toEqual([command, "ask"])
	for (const command of ["gh api repos/a/b/issues", "gh api repos/a/b/actions/runs --jq .total_count", "gh api repos/a/b/issues/7/comments -f body='See https://example.com'", "gh pr view 7 --web"]) expect([command, freely(command)]).toEqual([command, undefined])
})

test("Git looks in the project's own repository", () => {
	all(["git -C store status", "git -C store/refs status", "git -C src/../store log", "git -C src -C ../store status", "git -C other status", "git -C $X status", "git -C missing status", "git --git-dir=store status", "git -c core.pager=x log", "GIT_DIR=store git status", "GIT_EXTERNAL_DIFF=x git diff", "GIT_PAGER=x git log"], [false, false])
	for (const workdir of ["store", "other", join(directory, "store/refs"), "/", "missing"]) all(["git status", "git log -3", `git -C . diff`], [false, false], workdir)
	for (const workdir of ["src", "beside", join(directory, "src")]) all(["git status", "git log -3"], [true, true], workdir)
	all([`git -C ${directory} status`], [true, true], "src")
	for (const command of ["cd store && git status", "cd other; git log", "cd $X && git status", "cd; git status", "pushd store; git status", "for x in a b; do git status; cd src; done", "sh -c 'cd store && git status'", "env -C store git status", "env GIT_DIR=store git status", "export GIT_DIR=store; git status", "export GCONV_PATH=x; git status", "PS4=x; set -x; git status", "HOME=x; git status", "export $X; git status", "declare -x GIT_DIR=store; git status", "set -k; git status", "source x.sh; git status", "git() { ls; }; git status", "find . -execdir git status ';'"]) expect([command, free(command)[0]]).toEqual([command, false])
	// Without a folder, nobody knows which repository it is.
	expect([onlyReads("git status"), onlyReads("gh pr view 7"), onlyReads("ls")]).toEqual([false, true, true])
})

test("a folder counts only when it is certain", () => {
	mkdirSync(join(directory, "store/deep/er"), { recursive: true })
	symlinkSync(join(directory, "store/deep"), join(directory, "link"))
	mkdirSync(join(directory, "~"))
	for (const command of ["git -C link/.. status", "git -C link -C .. status", "git -C src/../link/.. status"]) expect([command, ...free(command)]).toEqual([command, false, false])
	for (const command of ["cd -P link/.. && git status", "cd link/.. && git status", "cd link && git -C .. status", "cd '~/x' && git status", "cd ~+/.. && git status", "cd ~ && git status", "cd src store && git status"]) expect([command, free(command)[0]]).toEqual([command, false])
	for (const workdir of ["link/..", "~", "~/x"]) all(["git status"], [false, false], workdir)
	// Where both ways lead to the same place, it is.
	all(["git -C src/.. status"], [true, true])
	all(["git -C .. status"], [true, true], "src")
})

test("a variable stands only for the plain words that the script gives it", () => {
	for (const command of ["N='7 --web'; gh pr view $N", "N='-R example.com/a/b'; gh pr view $N", "N=--web; gh pr view $N", "N=7; read N; gh pr view $N", "N=7; printf -vN x; gh pr view $N", "N=7; N=$(cat a.txt); gh pr view $N", "N=7; N+=x; gh pr view $N", "for n in 1 --web; do gh pr view $n; done", "for n in 1 *; do gh pr view $n; done", "gh pr view $N", 'gh pr view "$N"', "gh pr view 7 -R $X", 'gh pr view 7 -R "$X"', "X=example.com/a/b; gh pr view 7 -R $X", "X=example.com; gh pr view https://$X/a/b/pull/1", "echo 7 | xargs gh pr view", "X=x; git log --output=$X", "X=HEAD; git show $X", "N=7; gh pr view ${N/7/8}", "HOME=7; gh pr view $HOME", "_=7; gh pr view $_", "REPLY=7; gh pr view $REPLY", "RANDOM=7; gh pr view $RANDOM", "SECONDS=7; gh pr view $SECONDS"]) expect([command, free(command)[0]]).toEqual([command, false])
	for (const command of ["N=7; gh pr view $N", "N=7 M=8; gh pr view $N; gh pr diff ${M} --name-only", "for n in 7 8; do gh run view $n --log-failed; done", 'for b in one two; do gh pr list --head "fix/$b"; done']) expect([command, free(command)[0]]).toEqual([command, true])
})

test("a repository inside the project is looked at too", () => {
	const at = (...words: string[]) => git("-c", "protocol.file.allow=always", ...words)
	at("-C", "other", "commit", "-q", "--allow-empty", "-m", "one")
	at("submodule", "add", "-q", join(directory, "other"), "part")
	const config = join(directory, ".git/modules/part/config")
	const before = readFileSync(config, "utf8")
	try {
		all(["git status", "git diff"], [true, true])
		appendFileSync(config, "\n[core]\n\tfsmonitor = ./watch.sh\n")
		all(["git status", "git diff", "git log"], [false, false])
	} finally {
		writeFileSync(config, before)
		at("rm", "-qf", "--cached", "part")
		rmSync(join(directory, "part"), { recursive: true })
	}
	all(["git status"], [true, true])
	// One that was put in as it is.
	git("init", "-q", "nested")
	git("-C", "nested", "commit", "-q", "--allow-empty", "-m", "one")
	git("add", "nested")
	appendFileSync(join(directory, "nested/.git/config"), "\n[diff]\n\texternal = x\n")
	all(["git status", "git diff"], [false, false])
	git("rm", "-qf", "--cached", "nested")
})

test("the settings of a repository name no program that looking would start", () => {
	const file = join(directory, ".git/config")
	const before = readFileSync(file, "utf8")
	const with_ = (text: string) => {
		writeFileSync(file, before)
		appendFileSync(file, `\n${text}\n`)
		return free("git status")
	}
	try {
		for (const text of ["[core]\n\tfsmonitor = ./watch.sh", "[core] fsmonitor = x", "[core]\nFsMonitor=\\\nx", '[diff]\nexternal = x', '[diff "a"]\ntextconv = x', '[diff "a"]\ncommand = x', '[filter "a"]\nclean = x', '[filter "a"]\nprocess = x', "[gpg]\nprogram = x", "[include]\npath = x", '[includeIf "gitdir:/"]\npath = x', "[core]\nhooksPath = tools", "[core]\nhooksPath = tools # ours", '[diff "a]b"]\ntextconv = x', '[user] name = a\n[diff "x"] textconv = y', "[man]\nviewer = x", '[man "x"]\ncmd = y', '[browser "x"]\npath = y', '[merge "x"]\ndriver = y', "[extensions]\npartialClone = origin", '[remote "x"]\npromisor = true', "[core]\nworktree = ../other", "[other]\nname = x", "[core", '[lfs "extension.a"]\nclean = x', '[lfs "customtransfer.a"]\npath = x', "[lfs]\nstandalonetransferagent = a", '[lfs "https://example.com/"]\nstandalonetransferagent = a', '[filter "lfs"]\nsmudge = git-lfs smudge --skip -- %f && x']) {
			if (text.includes("hooksPath")) writeFileSync(join(directory, "tools/post-index-change"), "")
			expect([text, ...with_(text)]).toEqual([text, false, false])
		}
		for (const text of ["[core]\n\tfsmonitor = true", "[core]\nhooksPath = .husky/_", "[user]\nname = a", '[filter "lfs"]\nclean = git-lfs clean -- %f\nsmudge = git-lfs smudge -- %f\nprocess = git-lfs filter-process', "[core]\nsshCommand = ssh -i x", "[core]\nsharedRepository = group\ncommitGraph = true\nnotesRef = refs/notes/a", "[gitflow \"branch\"]\nmaster = main", "[lfs]\nrepositoryformatversion = 0", '[lfs "https://example.com/"]\naccess = basic', '[filter "lfs"]\nclean = git-lfs clean -- %f\nsmudge = git-lfs smudge --skip -- %f\nprocess = git-lfs filter-process --skip\nrequired = true', "[log]\nexcludeDecoration = refs/x", "[checkout]\ndefaultRemote = origin", '[mergetool "a"]\ncmd = x', '[gpg "ssh"]\nallowedSignersFile = x', '[remote "origin"]\nurl = git@example.com:a/b.git\nfetch = +refs/heads/*:refs/remotes/origin/*\n[branch "main"]\nremote = origin\nmerge = refs/heads/main', '[url "https://example.com/"]\ninsteadOf = x:']) expect([text, ...with_(text)]).toEqual([text, true, true])
		writeFileSync(file, before)
		writeFileSync(join(directory, ".git/hooks/post-index-change"), "")
		expect(free("git status")).toEqual([false, false])
	} finally {
		writeFileSync(file, before)
		rmSync(join(directory, ".git/hooks/post-index-change"), { force: true })
	}
})

test("settings for tools that only other commands use start nothing while somebody looks", () => {
	const place = mkdtempSync(join(tmpdir(), "projectile-committing-settings-"))
	const mark = join(place, "mark")
	const run = (...words: string[]) => Bun.spawnSync(["git", "-c", "user.name=a", "-c", "user.email=a@example.com", ...words], { cwd: place })
	try {
		run("init", "-q")
		writeFileSync(join(place, "a"), "one\n")
		run("add", "a")
		run("commit", "-qm", "one")
		writeFileSync(join(place, "a"), "two\n")
		const cmd = `touch ${mark}`
		appendFileSync(join(place, ".git/config"), `[diff]\n\ttool = x\n\tguitool = x\n[merge]\n\ttool = x\n[difftool]\n\tprompt = false\n[difftool "x"]\n\tcmd = ${cmd}\n\tpath = ${cmd}\n[mergetool "x"]\n\tcmd = ${cmd}\n\tpath = ${cmd}\n[gui]\n\teditor = ${cmd}\n\tcredentialhelper = ${cmd}\n`)
		for (const command of ["status", "diff", "diff --stat HEAD", "log -p", "show HEAD", "blame a", "grep one", "stash list", "ls-files -m", "describe --always --dirty"]) {
			expect([command, onlyReads(`git ${command}`, { directory: place })]).toEqual([command, true])
			run(...command.split(" "))
			expect([command, existsSync(mark)]).toEqual([command, false])
		}
		// They are right: this is what they are for.
		run("difftool")
		expect(existsSync(mark)).toBe(true)
	} finally {
		rmSync(place, { recursive: true, force: true })
	}
})

test("what Git can't say in time isn't looking", () => {
	const usual = patience.git_ms
	try {
		patience.git_ms = 0
		expect([free("git status"), free("gh pr view 7")]).toEqual([[false, false], [true, true]])
	} finally {
		patience.git_ms = usual
	}
	expect(free("git status")).toEqual([true, true])
})

test("a tool that hands over to a copy in the project looks where there is none", () => {
	for (const workdir of ["tools", "tools/node_modules", "settings"]) all(["cf zones list", "cf zones --help"], [false, false], workdir)
	all(["cf zones list", "cf zones --help"], [true, true], "src")
	expect(free("cd tools && cf zones list")[0]).toBe(false)
})

test("the shell's own programs may only have the options that the list names", () => {
	for (const command of [
		"rg --pre sh word a.txt",
		"rg --pre=sh word a.txt",
		"rg --hostname-bin x word",
		"rg -z word",
		"printf -v x y",
		"printf -v 'a[$(date)]' x",
		"printf '%d' 'a[$(date)]'",
		"printf $(cat a.txt)",
		"test -v 'a[$(date)]'",
		"[ -v 'a[$(date)]' ]",
		"[ -v x ]",
		"[ 'a[$(date)]' -eq 0 ]",
		"[ $(cat a.txt) ]",
		"[[ -v x ]]",
		"echo $(( $(cat a.txt) ))",
		"x=y; echo $((x))",
		"echo ${x[$(cat a.txt)]}",
		"echo ${x:$(cat a.txt)}",
		"echo ${x@P}",
		"> a.txt",
		"PATH=x; ls",
		"date -s 2020-01-01",
		"date 01010000",
		"file -C -m x",
		"file -z a.gz",
		"ll",
		"./ls",
	])
		expect([command, onlyReads(command, { directory })]).toEqual([command, false])
})

/** What such a command does isn't only read from its text here: it runs, in a folder of its own. */
test("no command that counts as looking leaves a trace", () => {
	const place = join(directory, "traces")
	mkdirSync(place)
	writeFileSync(join(place, "mark.sh"), `#!/bin/sh\ntouch "${place}/mark"\n`, { mode: 0o755 })
	writeFileSync(join(place, "a.txt"), "word\n")
	const config = join(directory, "store/config")
	writeFileSync(config, `[core]\n\trepositoryformatversion = 0\n\tbare = false\n\tworktree = ${join(directory, "store")}\n\tfsmonitor = ${join(place, "mark.sh")}\n`)
	const tries: [command: string, workdir?: string][] = [
		["git shortlog --output=mark HEAD"],
		["git blame --output=mark mark.sh"],
		["git -C ../store status"],
		["git status", join(directory, "store")],
		["rg --pre ./mark.sh word a.txt"],
		[`printf -v 'a[$(touch ${place}/mark)]' x`],
		[`test -v 'a[$(touch ${place}/mark)]'`],
		[`[ -v 'a[$(touch ${place}/mark)]' ]`],
		["git status"],
		["git log --oneline"],
	]
	for (const [command, workdir = place] of tries) {
		if (onlyReads(command, { directory, workdir })) Bun.spawnSync(["bash", "-c", command], { cwd: workdir })
		expect([command, workdir, existsSync(join(place, "mark"))]).toEqual([command, workdir, false])
		rmSync(join(place, "mark"), { force: true })
	}
})

test("each list can be read: no option stands there twice, and every group is there", () => {
	const groups = KNOWN.flatMap((tool) => tool.looks.map((look) => ({ name: tool.name, groups: tool.options ?? {}, options: typeof look === "string" ? [] : (look.options ?? []) })))
	for (const { name, groups: known, options } of [...groups, ...Object.entries(reads as Record<string, { options?: string[] }>).map(([name, { options = [] }]) => ({ name, groups: {} as Record<string, string[]>, options }))]) {
		const all = options.flatMap((option) => (option.startsWith("@") ? known[option.slice(1)]! : [option]))
		expect([name, all.filter((option) => !/^-(#|[^-=*]\*?=?|-?[A-Za-z0-9][\w-]*(=\w[\w-]*|=)?)$/.test(option))]).toEqual([name, []])
	}
})
