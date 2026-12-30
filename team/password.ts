// How the programs beside the server get its password.

/** For the programs beside the server: the password comes as the first line of their input (`crates/opencode/src/server.rs`). Every
 * program of the user can read the variables that another one was started with, and so could what an agent runs. */
export const BY_INPUT = { PROJECTILE_COMMITTING_PASSWORD_BY_INPUT: "1" }

/** Tells `program` the password. It isn't given as a `Blob`: Bun may put that into memory which stays open as the input. */
export function tellPassword(program: Bun.Subprocess<"pipe", any, any>, password: string) {
	// One that ended before that says by its end why. Anything else is a fault.
	const ended = (problem: NodeJS.ErrnoException) => {
		if (problem.code !== "EPIPE") throw problem
	}
	try {
		Promise.resolve(program.stdin.write(`${password}\n`)).catch(ended)
		Promise.resolve(program.stdin.end()).catch(ended)
	} catch (problem) {
		ended(problem as Error)
	}
}
