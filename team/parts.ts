// The parts that GitHub runs the tests of this folder in, side by side (the job `team` in ../.github/workflows/check.yml).
// One after the other they take longer than a job may. `bun parts.ts <part>` prints the test files of one.
//
// A file is in the first part that takes it, and the last one takes every file. So each is in exactly one, also a new
// one that nobody put anywhere. parts.test.ts shows it, and that the workflow runs these parts and no others.

/** In this order. The sweeps through a duel are long, so each has a part. `stops-ways-duels` has three long files about
 * tasks, `start` one file that takes as long as all of `rest`, and `setups` what guards the agents. */
export const PARTS: [name: string, takes: RegExp][] = [
	["duel-kills-until-odd", /^config\/tasks\/duel-kills-until-odd\./],
	["duel-kills-until-even", /^config\/tasks\/duel-kills-until-even\./],
	["duel-kills-after", /^config\/tasks\/duel-kills-after\./],
	["kills", /^config\/tasks\/.*kill/],
	["stops-ways-duels", /^config\/tasks\/(stops|ways|duels)\.test\.ts$/],
	["tasks", /^config\/tasks\//],
	["start", /^start\.test\.ts$/],
	["setups", /^config\/setups\//],
	["rest", /^/],
]

/** The part that runs `file`, a path from this folder. */
export const partOf = (file: string) => PARTS.find(([, takes]) => takes.test(file))![0]

/** The test files of this folder that Git knows. */
export function tests() {
	const { exitCode, stdout, stderr } = Bun.spawnSync(["git", "ls-files", "*.test.ts"], { cwd: import.meta.dir })
	if (exitCode !== 0) throw new Error(`git ls-files failed: ${stderr.toString().trim()}`)
	return stdout.toString().split("\n").filter(Boolean)
}

if (import.meta.main) {
	const [part] = process.argv.slice(2)
	const files = tests().filter((file) => partOf(file) === part)
	// Without files `bun test` would run all of them, and a part that was named wrongly would look like one that passed.
	if (files.length === 0) {
		console.error(`No test file is in the part "${part}". The parts are: ${PARTS.map(([name]) => name).join(", ")}.`)
		process.exit(1)
	}
	console.log(files.map((file) => `./${file}`).join("\n"))
}
