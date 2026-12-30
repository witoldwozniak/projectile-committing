import { expect, test } from "bun:test"
import { Forms } from "./forms.ts"
import { HIDDEN, hidden, replaced } from "./run.ts"

/** Always the same numbers, so that what fails once fails again. */
function numbers(seed: number) {
	return (below: number) => {
		seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
		return Math.floor((seed / 2 ** 32) * below)
	}
}

const SIGNS = [..."abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 \"'\\/+%&=?:~#<>\t\nżé☂😀"]
const bytesOf = (text: string) => [...Buffer.from(text)]
const two = (byte: number) => byte.toString(16).padStart(2, "0")
const percent = (text: string) => bytesOf(text).map((byte) => `%${two(byte)}`).join("")
const units = (text: string) => Array.from({ length: text.length }, (_, at) => `\\u${text.charCodeAt(at).toString(16).padStart(4, "0")}`).join("")

function base32(text: string) {
	const bits = bytesOf(text).map((byte) => byte.toString(2).padStart(8, "0")).join("")
	const signs = (bits.match(/.{1,5}/g) ?? []).map((five) => "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"[Number.parseInt(five.padEnd(5, "0"), 2)])
	return signs.join("").padEnd(Math.ceil(signs.length / 8) * 8, "=")
}

const lines = (text: string, long: number, end = "\n") => (text.match(new RegExp(`.{1,${long}}`, "g")) ?? []).join(end)

/** Each gets the secret with something before and behind it, as programs do that encode a whole text. */
const WAYS: Record<string, (text: string) => string> = {
	hex: (text) => bytesOf(text).map(two).join(""),
	"large hex": (text) => bytesOf(text).map(two).join("").toUpperCase(),
	...Object.fromEntries([" ", ":", "-", ",", ", ", "\n"].map((between) => [`hex with ${JSON.stringify(between)}`, (text: string) => bytesOf(text).map(two).join(between)])),
	"hex with 0x": (text) => bytesOf(text).map((byte) => `0x${two(byte)}`).join(", "),
	"hex with \\x": (text) => bytesOf(text).map((byte) => `\\x${two(byte)}`).join(""),
	"hex in pairs": (text) => bytesOf(text).map(two).join("").replace(/.{4}/g, "$& "),
	"percent for some": encodeURIComponent,
	"percent with plus": (text) => new URLSearchParams({ text }).toString(),
	"percent for all": percent,
	JSON: (text) => JSON.stringify(text),
	"JSON with \\/": (text) => JSON.stringify(text).replaceAll("/", "\\/"),
	"JSON in ASCII": (text) => JSON.stringify(text).replace(/[^ -~]/g, units),
	"JSON with \\u for all": units,
	Base64: (text) => Buffer.from(text).toString("base64"),
	"Base64 for addresses": (text) => Buffer.from(text).toString("base64url"),
	"Base64 in lines": (text) => lines(Buffer.from(text).toString("base64"), 20, "\r\n"),
	Base32: base32,
	"small Base32": (text) => base32(text).toLowerCase(),
	"Base32 in lines": (text) => lines(base32(text), 20),
	reversed: (text) => [...text].reverse().join(""),
}

function random(next: (below: number) => number, least: number, more: number) {
	return Array.from({ length: least + next(more) }, () => SIGNS[next(SIGNS.length)]!).join("")
}

test("a secret is hidden in each form, whatever stands beside it", () => {
	const next = numbers(1)
	for (const [name, way] of Object.entries(WAYS)) {
		for (let round = 0; round < 150; round++) {
			// Without white space at its ends, which are cut off from what is looked for.
			const secret = `k${random(next, 12, 40)}k`
			const [before, behind] = [random(next, 0, 9), random(next, 0, 9)]
			const said = hidden(way(before + secret + behind), [secret])
			expect([name, secret, said]).toEqual([name, secret, expect.stringContaining(HIDDEN)])
			// What is left of it is less than what stands beside it, and one letter at each end.
			const rest = said.replaceAll(HIDDEN, "").length
			const beside = way(before + behind).length + way("ab").length + 12
			expect([name, secret, before, behind, said, rest - beside < 1]).toEqual([name, secret, before, behind, said, true])
		}
	}
})

/** What is let through when `all` comes in pieces, each as long as `size` says. */
function inPieces(all: Buffer, secret: string, size: (from: number) => number) {
	const forms = new Forms([secret])
	const said: Buffer[] = []
	let left = Buffer.alloc(0)
	for (let at = 0; at < all.length; ) {
		const end = at + size(at)
		left = Buffer.concat([left, all.subarray(at, end)])
		at = end
		const { ranges, safe } = forms.find(left, at >= all.length)
		said.push(replaced(left.subarray(0, safe), ranges))
		left = Buffer.from(left.subarray(safe))
	}
	return Buffer.concat(said).toString()
}

test("wherever a form is cut into pieces, the same is hidden as in one", () => {
	const next = numbers(2)
	for (const [name, way] of Object.entries(WAYS)) {
		for (let round = 0; round < 60; round++) {
			const secret = `k${random(next, 4, 30)}k`
			const all = Buffer.from(way(`${random(next, 0, 6)}${secret}${random(next, 0, 6)}`))
			const most = round % 2 ? 1 : 12
			expect([name, secret, inPieces(all, secret, () => 1 + next(most))]).toEqual([name, secret, hidden(all.toString(), [secret])])
		}
	}
	// Each line for itself, wherever the secret begins on the first one.
	for (let before = 0; before < 30; before++) {
		const secret = "lamp-oil-4711-and-more"
		for (const way of ["Base64 in lines", "Base32 in lines"]) {
			const all = Buffer.from(`${WAYS[way]!("x".repeat(before) + secret)}\n`)
			const said = inPieces(all, secret, (from) => all.indexOf("\n", from) + 1 - from)
			// A sign or two at each end, the padding and the ends of lines.
			const beside = WAYS[way]!("x".repeat(before)).length + 12
			expect([way, before, said, said.replaceAll(HIDDEN, "").length <= beside]).toEqual([way, before, said, true])
		}
	}
	const key = Buffer.from("k\nlamp-oil-4711\n")
	for (let at = 1; at < key.length; at++) expect(inPieces(key, "k\nlamp-oil-4711", (from) => (from === 0 ? at : key.length))).toBe(`${HIDDEN}\n`)
	// The end of a piece looks like the beginning of the secret reversed, and stands between the two signs of an escape.
	const secret = 'nab"cdef\\'
	const all = Buffer.from(JSON.stringify(`\\${secret}`))
	for (let at = 1; at < all.length; at++) expect([at, inPieces(all, secret, (from) => (from === 0 ? at : all.length))]).toEqual([at, `"\\\\${HIDDEN}"`])
})

test("a dump in lines tells the secret neither in digits nor in the text beside them", () => {
	const next = numbers(3)
	for (let round = 0; round < 300; round++) {
		const secret = Array.from({ length: 24 + next(30) }, () => SIGNS[next(62)]).join("")
		const all = Buffer.from("x".repeat(next(16)) + secret)
		const dump = Array.from({ length: Math.ceil(all.length / 16) }, (_, row) => {
			const line = all.subarray(row * 16, row * 16 + 16)
			return `${(row * 16).toString(16).padStart(8, "0")}: ${line.toString("hex").replace(/.{4}/g, "$& ").padEnd(40)} ${line}\n`
		}).join("")
		const said = hidden(dump, [secret])
		expect(inPieces(Buffer.from(dump), secret, () => 1 + next(30))).toBe(said)
		for (let at = 0; at + 6 <= secret.length; at++) {
			const piece = secret.slice(at, at + 6)
			expect([dump, said.includes(piece)]).toEqual([dump, false])
			expect([dump, said.replaceAll(" ", "").includes(Buffer.from(piece).toString("hex"))]).toEqual([dump, false])
		}
	}
})

test("what has nothing of a secret in it stays as it is", () => {
	const next = numbers(4)
	const secrets = Array.from({ length: 20 }, () => Array.from({ length: 8 + next(40) }, () => SIGNS[next(62)]).join(""))
	for (const [name, way] of Object.entries(WAYS)) {
		for (let round = 0; round < 40; round++) {
			const text = way(random(next, 1, 400))
			expect([name, hidden(text, secrets)]).toEqual([name, text])
		}
	}
	expect(hidden("half a sign: \ud83d", secrets)).toBe("half a sign: \ud83d")
	expect(hidden("6c61 and lamp", ["lamp-oil-4711"])).toBe("6c61 and lamp")
})

test("the end of a finished line isn't kept back for a secret that it hardly looks like", () => {
	const next = numbers(5)
	for (let round = 0; round < 50; round++) {
		const forms = new Forms([Array.from({ length: 12 + next(30) }, () => SIGNS[next(62)]).join("")])
		for (const line of ["listening on port 3000\n", "port 6\n", "took 36 s\n", "\n", ...SIGNS.map((sign) => `ends in ${sign}\n`)]) expect(forms.find(Buffer.from(line), false)).toEqual({ ranges: [], safe: Buffer.byteLength(line) })
	}
})
