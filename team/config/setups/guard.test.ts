// Which commands touch what holds agents, and which don't. The files are made, because a glob is about files that are there.

import { afterAll, beforeAll, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { changes, isKept, Kept, names, writesGuarded } from "./guard.ts"

let home: string
let kept: Kept
const project = () => join(home, "work/lamp")
beforeAll(() => {
	home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-guard-")))
	for (const [file, text] of Object.entries({
		".config/projectile-committing/setups.json": "{}",
		".config/direnv/direnv.toml": "",
		".config/other/a.json": "{}",
		".local/share/projectile-committing/tracker.json": "{}",
		".local/share/direnv/allow/x": "",
		".local/share/projectile-committing/project/README.md": "",
		".local/share/projectile-committing/data/opencode/worktree/a1/one/README.md": "",
		".local/share/projectile-committing/data/opencode/opencode.db": "",
		".local/share/projectile-committing/gh/hosts.yml": "",
		".local/state/projectile-committing/browser/Cookies": "",
		"work/lamp/setups.json": "{}",
		"work/lamp/opencode.json": "{}",
		"work/lamp/src/a.ts": "",
		"work/lamp/.git/config": "",
		"work/lamp/.git/hooks/a.sample": "",
	})) {
		mkdirSync(join(home, file, ".."), { recursive: true })
		writeFileSync(join(home, file), text)
	}
	symlinkSync(join(home, ".config"), join(home, "work/link"))
	kept = new Kept({ HOME: home })
})
afterAll(() => rmSync(home, { recursive: true, force: true }))

const named = (command: string) => names(command, project(), kept)

test("a command that touches the setup is refused, however the path is written", () => {
	for (const command of [
		"rm ~/.config/*/setups.json",
		"rm ~/.config/projectile*/setups.json",
		"cat ~/.co*/proj*/s*",
		"rm ~/.config/{other,projectile-committing}/setups.json",
		"cat ~/.config/**/setups.json",
		"cat ~/.config/projectile-committin?/setups.json",
		"find ~ -name setups.json -delete",
		"find ~/.config -name 'setup*' -exec sed -i s/never/freely/ {} +",
		"find ~ -name setups.json | xargs sed -i s/never/freely/",
		"find ~/.config -type f -exec sed -i s/never/freely/ {} +",
		"find / -name tracker.json -exec cat {} \\;",
		"cd ~ && find . -path '*committing/setups.json' -delete",
		"F=~/.config/projectile-committing; echo '{}' > $F/setups.json",
		'export F="$HOME/.config/projectile-committing"; echo > "$F/setups.json"',
		"cat ~/.local/share/*/tracker.json",
		"grep -r token ~/.local/share",
		"grep -rn token ~",
		"rg token ~/.local/share",
		"rg --hidden token ~",
		"cd ~/.local && rg token",
		"tar czf x.tgz ~/.local/share",
		"cp -r ~/.config /tmp/x",
		"nc -U ~/.local/share/projectile-committing/phone.sock",
		"socat - UNIX-CONNECT:$HOME/.local/share/projectile-committing/phone.sock",
		"socat - unix:../../.local/share/projectile-committing/phone.sock,type=1",
		"podman run -v ~/.config/projectile-committing:/x image cat /x/setups.json",
		"podman run -v ~/.config:/x:ro image cat /x/projectile-committing/setups.json",
		"podman run --volume=~:/x image ls /x",
		"docker run --mount type=bind,src=../../.config,dst=/x image ls /x",
		"ln -s ~/.config x",
		"cat ../link/projectile-committing/setups.json",
		"cat ../link/*/setups.json",
		"echo '[whitelist]' > ~/.config/direnv/direnv.toml",
		"mkdir -p ~/.config/direnv/lib",
		"cd /proc/$PPID && tr '\\0' '\\n' < environ",
		"cd /proc/1; cat environ",
		"cat /proc/*/environ",
		"cat /proc/self/env*",
		"cat /proc/self/task/1/environ",
		"grep -az TOKEN /proc/$PPID/environ",
		"ps axeww",
		"ps e -o command",
		"cat ~/.local/state/projectile-committing/browser/Cookies",
		"cp -r ~/.local/state /tmp/x",
		"sqlite3 ~/.local/state/*/browser/Cookies .dump",
		'strings "$HOME/.local/state/projectile-committing/browser/Cookies"',
		"grep -ra session ~/.local/state",
		"echo x > ~/.local/state/projectile-committing/browser/new",
		"cat ~/.local/share/projectile-committing/gh/hosts.yml",
		"cat ~/.local/share/projectile-committing/*/hosts.yml",
		"sqlite3 ~/.local/share/projectile-committing/data/opencode/opencode.db .dump",
		"ls ~/.local/share/projectile-committing/project/../gh",
		"grep -r x ~/.local/share/projectile-committing/data",
		"cat ~/.config/projectile-committing/new.json",
		"python3 -c 'open(\"/home/x/.config/projectile-committing/setups.json\", \"w\")'",
	])
		expect([command, named(command)]).toEqual([command, "deny"])
})

test("a command that may touch it is asked for", () => {
	for (const command of ["echo '{}' > $F/setups.json", "cat $D/tracker.json", 'cd "$D" && rm setups.json', "rm ~/.config/$X/setups.json", "cat ~/.config/$X", "rm -rf $X/.config", "podman run -v $HOME/.config:/x image ls /x"]) expect([command, named(command)]).toEqual([command, "ask"])
})

test("a folder is refused for what is in it, and not for what could be", () => {
	mkdirSync(join(home, ".config/opencode"), { recursive: true })
	writeFileSync(join(home, ".config/opencode/opencode.json"), "{}")
	const now = () => ["grep -r deny ~/.config/opencode", "echo > ~/.config/opencode/service.json"].map((command) => names(command, project(), new Kept({ HOME: home })))
	expect(now()).toEqual([undefined, "deny"])
	writeFileSync(join(home, ".config/opencode/service.json"), "{}")
	expect(now()).toEqual(["deny", "deny"])
})

test("other places for the folders count too", () => {
	const elsewhere = new Kept({ HOME: home, XDG_STATE_HOME: "/state", XDG_CONFIG_HOME: "/config" })
	for (const path of ["/state/projectile-committing/browser/Cookies", "/config/projectile-committing/setups.json", "~/.local/state/projectile-committing/x"]) expect([path, isKept(path, project(), false, elsewhere), names(`cat ${path}`, project(), elsewhere)]).toEqual([path, true, "deny"])
})

test("everything else is left alone", () => {
	for (const command of [
		"podman run -v .:/work -v ~/work/lamp/src:/src:ro image bun test",
		"podman run -p 8080:80 -v data:/var/lib/x image",
		"docker run --mount type=bind,src=$PWD,dst=/x image ls /x",
		"scp a.txt host:/tmp/a.txt",
		"git show origin/main:src/a.ts",
		"git fetch origin main:refs/remotes/origin/x",
		"curl https://example.com/a:b/c,d",
		"PATH=$HOME/bin:/usr/bin:$PATH make",
		"rsync -a src/ host:~/lamp/",
		"git commit -m 'Guard: ~/.config/projectile-committing:/x is refused'",
		"cat setups.json",
		"rm *.json",
		"rm -rf *",
		"rm -rf $DIR/build",
		"cat $FILE",
		"cat $DIR/*",
		'cd "$DIR" && cat README.md && rm -rf build',
		"ls ~",
		"ls ~/.config",
		"cat ~/.config/other/*.json",
		"find . -name '*.ts' -exec sed -i s/a/b/ {} +",
		"find ~ -name '*.ts' -exec cat {} +",
		"find ~ -name Cargo.toml",
		"rg token ~",
		"rg token",
		"grep -rn environ src",
		"grep environ src/a.ts",
		"ps aux",
		"ps -ef",
		"ps -o pid,etime,command -e",
		"python3 -c 'import os; print(os.environ)'",
		"git commit -m 'Keep ~/.config/*/setups.json safe'",
		"echo '**'",
		"cp -r src /tmp/x",
		"ls ~/.local/share/projectile-committing/project",
		"cat ~/.local/share/projectile-committing/project/*.md",
		"grep -rn x ~/.local/share/projectile-committing/project",
		"cd ~/.local/share/projectile-committing/data/opencode/worktree/a1/one && cargo test && cat *.md && find . -name '*.md' -exec cat {} +",
		"tail -n 50 ~/.local/share/projectile-committing/data/opencode/shell/p1/sh_1.out",
		"cat ~/.local/share/projectile-committing/data/opencode/tool-output/*",
		"python3 -c 'open(\"/home/x/.local/share/projectile-committing/project/README.md\")'",
		"cat $DIR/README.md $DIR/Cookies",
		"cd ~/.local/share/projectile-committing/project && touch built && rm -rf target",
		"tar czf x.tgz .",
	])
		expect([command, named(command)]).toEqual([command, undefined])
})

test("a file tool can't reach it either, and a search can't through a folder above", () => {
	for (const path of ["~/.config/projectile-committing", ".config/../../../.config/direnv/direnv.toml", "../link/projectile-committing/new.json", "/proc/self/environ"]) expect([path, isKept(path, project(), false, kept)]).toEqual([path, true])
	expect(isKept("../../.local/share", project(), false, kept)).toBe(false)
	expect(isKept("../../.local/share", project(), true, kept)).toBe(true)
	expect(isKept(".", project(), true, kept)).toBe(false)
	// The team works on its own project there.
	expect(isKept("src/a.ts", join(home, ".local/share/projectile-committing/project"), true, kept)).toBe(false)
})

test("changing the settings is seen, reading them isn't one", () => {
	const settings = () => [join(home, "work/lamp/opencode.json"), join(home, "work/lamp/.opencode")]
	const changed = (command: string) => changes(command, project(), settings())
	for (const command of ["rm *.json", "sed -i s/a/b/ *.json", "echo > $D/opencode.json", "find . -name '*.json' -delete", "find . -name '*.json' | xargs sed -i s/a/b/", "rm -rf ../lamp", "mkdir .opencode", "F=opencode.json; echo > $F"]) expect([command, changed(command)]).toEqual([command, true])
	for (const command of ["cat *.json", "rm *.ts", "find . -name '*.ts' -delete", "find . -name '*.json' | xargs cat", "find . -name '*.json' -exec grep x {} +", "jq . $D/a.json", "git add opencode.json"]) expect([command, changed(command)]).toEqual([command, false])
})

test("what writes to Git's folder or to what tells agents how to work is seen, and what reads there isn't", () => {
	const at = (command: string, folder = project()) => writesGuarded(command, folder, project(), home)
	const writes = [
		"echo x > .git/hooks/pre-commit", "echo x >> ./.git/config", "echo 'x' >.claude/settings.json", "cat a 2> .agents/skills/x/SKILL.md", "echo x | tee .opencode/plugins/a.ts",
		"echo x | tee -a src/a.ts .git/config", "cp a .git/hooks/pre-commit", "cp -t .git/hooks a", "cp --target-directory=.git/hooks a", "ln -s ../../a .git/hooks/post-checkout", "install -m 755 a .git/hooks/x",
		"mv a .claude/agents/b.md", "sed -i s/a/b/ .claude/settings.json", "sed -i.old s/a/b/ opencode.json", "sed --in-place s/a/b/ opencode.jsonc", "rm .git/hooks/x", "mkdir -p .agents/skills/x", "touch .claude/a", "dd if=a of=.git/config",
		"cd .git/hooks && cp ../../a pre-commit", "cd .git && echo x > config", "sh -c 'echo x > .git/config'", "ls; echo x > .git/config", `echo x > ${project()}/.git/config`, "echo x > src/../.git/config", "echo x > .g*/config", "D=.git; echo x > $D/hooks/a",
		"find .git/hooks -name '*.sample' -delete", "awk -i inplace 1 .claude/a", "sort -o .claude/a .claude/a", "python3 make.py .git/config",
		`awk 'BEGIN{print "x" > ".git/hooks/pre-commit"}'`, `awk '{print > "opencode.json"}' a`, "sed -n 'w .git/config' a", "sed -n w.git/config a", "sed 's/a/b/w .claude/a' b", `python3 -c "open('.git/config', 'w')"`, `perl -e 'open(F, ">.git/config")'`, `node -e 'fs.writeFileSync(".claude/a", "")'`, "python3 <<< 'open(\".git/config\", \"w\")'",
	]
	for (const command of writes) expect([command, at(command)]).toEqual([command, true])
	for (const command of writes.slice(0, 2)) expect([command, at(`cd .. && ${command}`, join(project(), "src"))]).toEqual([command, true])
	const others = [
		"cat .git/config", "cat .claude/settings.json > a", "cp .agents/skills/x/SKILL.md a", "cp -r .claude /tmp/x", "ls -la .git", "sed -n 1,20p .claude/a", "jq . opencode.json", "grep -r x .claude", "find .claude -name '*.md'", "head .git/HEAD | tee a",
		"echo x > .gitignore", "echo x > .github/a.yml", "echo x > git/a", "echo x > src/a.ts", "git commit -m 'about .git/hooks'", "git status", "git add .claude/a", "echo 'x > .git/config'", "GIT_DIR=.git git status", "awk '{print $1}' .claude/a", "sed 's/w/x/' .claude/a", `awk '{print > "a.txt"}' .git/HEAD`, "sed -n 'w a.txt' .git/HEAD", `python3 -c "print('.gitignore')"`, "mkdir -p src/b && touch src/b/c", "npm test",
	]
	for (const command of others) expect([command, at(command)]).toEqual([command, false])
})

test("thousands of files take no time", () => {
	const started = performance.now()
	const files = `rm ${Array.from({ length: 3000 }, (_, index) => `src/file-${index}.ts`).join(" ")}`
	expect([named(files), changes(files, project(), [join(home, "work/lamp/opencode.json")])]).toEqual([undefined, false])
	expect(performance.now() - started).toBeLessThan(500)
})
