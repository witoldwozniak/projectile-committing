import { expect, test } from "bun:test"
import { join } from "node:path"
import { setApart } from "./apart.ts"

test("all of OpenCode's variables are taken out, and nothing else", () => {
	const env = { PATH: "/bin", OPENCODE_CONFIG: "/x", opencode_config: "/y", MY_OPENCODE_NOTES: "/z", OPENCODE: "1", OPENCODE_NEW: "" }
	expect(setApart(env)).toEqual(["OPENCODE_CONFIG", "OPENCODE_NEW", "opencode_config"])
	expect(env as object).toEqual({ PATH: "/bin", MY_OPENCODE_NOTES: "/z", OPENCODE: "1" })
	expect(setApart(env)).toEqual([])
})

/** Those that OpenCode 2.6.7 reads or sets, and that somebody has looked at. All of them are taken out of what the user has. When a new
 * version has others, look what they do: whether the team needs one, or whether something else than a variable of this kind
 * brings settings in. */
const KNOWN = `API_KEY BROWSER_ALLOW_PRIVATE_LAN CLAUDE_PATH CLI_CONFIG_CONTENT CLIENT CODEMODE_SNAPSHOT CONFIG CONFIG_CONTENT CONFIG_DIR
CONFIG_PROJECT_DISABLE DB DIRECT_TRACE DISABLE_AUTOUPDATE DISABLE_CHANNEL_DB DISABLE_CLAUDE_CODE DISABLE_CLAUDE_CODE_PROMPT DISABLE_CLAUDE_CODE_SKILLS DISABLE_FFF
DISABLE_FILEWATCHER DISABLE_FREE_MODELS DISABLE_GZIP DISABLE_MODELS_FETCH DISABLE_PROJECT_CONFIG DRIVE DRIVE_RENDERER EDITOR_SSE_PORT FAST_BOOT FILEWATCHER_DISABLE FLAGS
GITLAB_AUTH_CLIENT_ID GIT_BASH_PATH LOG_LEVEL MODELS_PATH MODELS_URL PASSWORD PHOTON_WASM_PATH PRINT_LOGS PTY_BIN PTY_HANDOFF PTY_SOCKET_DIR
REPO_CLONE_GITHUB_BASE_URL RIPGREP_PATH ROUTE SERVER_PASSWORD SERVICE_BIND_TIMEOUT_MS SERVICE_REGISTRATION_INTERVAL_MS SESSION_ID SHOW_TTFD SIMULATE
SSH_ASKPASS_PORT SSH_ASKPASS_TOKEN STORY STORY_MEDIA TERMINAL TEST_HOME TOOL_GUIDANCE TUI_CHANNEL WEB_DIR WORKTREE_BASE WORKTREE_PATH ZED_DB`.split(/\s+/)

test("OpenCode reads no variable of its own that nobody has looked at", async () => {
	const program = await Bun.file(join(import.meta.dir, "node_modules/@opencode/cli-linux-x64/bin/opencode")).bytes()
	const text = Buffer.from(program.buffer, program.byteOffset, program.byteLength).toString("latin1")
	const found = new Set([...text.matchAll(/(?<![A-Z0-9_])OPENCODE_([A-Z][A-Z_]*[A-Z])(?![A-Z_])/g)]
		// Two can stand beside each other in the program without anything between them.
		.flatMap(([, name]) => name!.split("OPENCODE_")))
	expect(found.has("CONFIG")).toBe(true)
	expect([...found].filter((name) => !KNOWN.includes(name)).sort()).toEqual([])
})
