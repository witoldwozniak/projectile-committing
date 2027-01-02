// OpenCode itself with the files in this folder, for tests. Nothing it does leaves its temporary home.

import { mkdtempSync, readFileSync, realpathSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { mustRun, onFreePort } from "../test-port.ts"

const PLUGINS = ["command-center.pull-requests", "command-center.canvas", "projectile-committing.links", "projectile-committing.claude-names", "projectile-committing.usage", "projectile-committing.setups", "projectile-committing.tasks"]
const headers = { authorization: `Basic ${btoa("opencode:test")}`, "content-type": "application/json" }

export class TestServer {
	private constructor(
		readonly home: string,
		readonly url: string,
		private readonly process: Bun.Subprocess,
	) {}

	/** `settings` come on top of those in this folder, such as a stand-in for a model. */
	static start(settings?: object): Promise<TestServer> {
		return onFreePort((port) => TestServer.#startOn(port, settings))
	}

	static async #startOn(port: number, settings?: object): Promise<TestServer> {
		const home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-test-")))
		const log = join(home, "server.log")
		const child = Bun.spawn([join(import.meta.dir, "../node_modules/@opencode/cli-linux-x64/bin/opencode"), "serve", "--port", String(port)], {
			cwd: home,
			env: {
				PATH: process.env.PATH,
				HOME: home,
				OPENCODE_CONFIG_DIR: import.meta.dir,
				OPENCODE_CONFIG_PROJECT_DISABLE: "1",
				OPENCODE_DISABLE_MODELS_FETCH: "1",
				OPENCODE_DISABLE_FREE_MODELS: "1",
				OPENCODE_SERVER_PASSWORD: "test",
				GH_TOKEN: "test",
				...(settings && { OPENCODE_CONFIG_CONTENT: JSON.stringify(settings) }),
			},
			stdout: "ignore",
			stderr: Bun.file(log),
		})
		const server = new TestServer(home, `http://127.0.0.1:${port}`, child)
		let last: unknown
		for (let tries = 0; tries < 100; tries++) {
			try {
				mustRun(child, port, () => readFileSync(log, "utf8"))
			} catch (problem) {
				await server.stop()
				throw problem
			}
			try {
				const plugins = await server.list("plugin")
				const active = PLUGINS.filter((id) => plugins.some((plugin) => plugin.id === id && plugin.state.status === "active"))
				if (active.length === PLUGINS.length && (await server.list("agent")).some((agent) => agent.id === "coordinator")) return server
				last = `Only these plugins are active: ${active.join(", ")}`
			} catch (problem) {
				last = problem
			}
			await Bun.sleep(200)
		}
		await server.stop()
		throw new Error(`OpenCode doesn't load the roles and the plugins. ${last}`)
	}

	async list(path: string): Promise<any[]> {
		return ((await (await this.call("GET", path)).json()) as { data: any[] }).data
	}

	call(method: string, path: string, body?: unknown, signal?: AbortSignal): Promise<Response> {
		return fetch(`${this.url}/api/${path}`, { method, headers, signal, body: body === undefined ? undefined : JSON.stringify(body) })
	}

	/** A socket of the server, with its sign-in. */
	socket(path: string): WebSocket {
		return new WebSocket(`${this.url.replace("http", "ws")}/api/${path}`, { headers } as unknown as string[])
	}

	async stop() {
		this.process.kill()
		await this.process.exited
		rmSync(this.home, { recursive: true, force: true })
	}
}
