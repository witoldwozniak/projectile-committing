// OpenCode itself with the files in this folder, for tests. Nothing it does leaves its temporary home.

import { mkdtempSync, readFileSync, realpathSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { standIns } from "../sign-ins.ts"
import { mustRun, onFreePort } from "../test-port.ts"

const PLUGINS = ["command-center.pull-requests", "command-center.canvas", "projectile-committing.links", "projectile-committing.claude-names", "projectile-committing.usage", "projectile-committing.setups", "projectile-committing.tasks"]
const headers = { authorization: `Basic ${btoa("opencode:test")}`, "content-type": "application/json" }

export class TestServer {
	private constructor(
		readonly home: string,
		readonly port: number,
		private process: Bun.Subprocess,
		private readonly settings?: object,
	) {}

	/** `settings` come on top of those in this folder, such as a stand-in for a model. */
	static start(settings?: object): Promise<TestServer> {
		return onFreePort((port) => TestServer.#startOn(port, settings))
	}

	static async #startOn(port: number, settings?: object): Promise<TestServer> {
		const home = realpathSync(mkdtempSync(join(tmpdir(), "projectile-committing-test-")))
		standIns(join(home, "bin"))
		const server = new TestServer(home, port, TestServer.#spawn(home, port, settings), settings)
		await server.#isThere()
		return server
	}

	get url() {
		return `http://127.0.0.1:${this.port}`
	}

	/** As after a crash: nothing has time to end well. It has the same home again, and the same port. */
	async killAndStart() {
		this.process.kill("SIGKILL")
		await this.process.exited
		this.process = TestServer.#spawn(this.home, this.port, this.settings)
		await this.#isThere()
	}

	static #spawn(home: string, port: number, settings?: object): Bun.Subprocess {
		return Bun.spawn([join(import.meta.dir, "../node_modules/@opencode/cli-linux-x64/bin/opencode"), "serve", "--port", String(port)], {
			cwd: home,
			env: {
				PATH: `${join(home, "bin")}:${process.env.PATH}`,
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
			stderr: Bun.file(join(home, "server.log")),
		})
	}

	/** Waits until it has loaded the roles and the plugins. */
	async #isThere() {
		let last: unknown
		for (let tries = 0; tries < 100; tries++) {
			try {
				mustRun(this.process, this.port, () => readFileSync(join(this.home, "server.log"), "utf8"))
			} catch (problem) {
				await this.stop()
				throw problem
			}
			try {
				const plugins = await this.list("plugin")
				const active = PLUGINS.filter((id) => plugins.some((plugin) => plugin.id === id && plugin.state.status === "active"))
				if (active.length === PLUGINS.length && (await this.list("agent")).some((agent) => agent.id === "coordinator")) return
				last = `Only these plugins are active: ${active.join(", ")}`
			} catch (problem) {
				last = problem
			}
			await Bun.sleep(200)
		}
		await this.stop()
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
