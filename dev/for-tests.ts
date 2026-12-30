// Gives the team's server a stand-in model and other settings of OpenCode. `team/start.ts` takes none of them out of its
// variables (`team/apart.ts`), so a test has Bun load this file first: `bun --preload dev/for-tests.ts team/start.ts`.

import { FOR_TESTS } from "../team/apart.ts"

/** Holds the variables for the server, as JSON. Without this file it means nothing. */
export const HOLDS = "STAND_IN_FOR_OPENCODE"

Object.assign(globalThis, { [FOR_TESTS]: JSON.parse(process.env[HOLDS] ?? "{}") })
