// Finds a secret as it is, reversed, and in the forms that programs print by themselves. They can look in more ways than anybody can
// list, so what is printed is read back instead, and looked through for the secret:
//
// - Hex in both cases, together or with what programs put between: spaces, line ends, `:`, `-`, `,`, `0x`, `\x` and `%`. A dump, such
//   as of `xxd` or `od`, breaks a secret into lines, so each part of it counts that is long enough, and the text beside the digits too.
// - `%41` as in addresses.
// - `\u0041`, `\x41`, `\"`, `\\`, `\/` and `\n` as in JSON.
// - Base64, also for addresses, and Base32 in both cases, also broken into lines of any length.
//
// A secret that was changed in any other way isn't found.
//
// It works on pieces as they come: `find` says up to where nothing can change any more.

export type Range = [from: number, to: number]

export interface Found {
	/** What to hide, in order and apart from each other. */
	ranges: Range[]
	/** Before this nothing changes any more, whatever comes. */
	safe: number
}

/** So many bytes of a secret in hex are hidden also without the rest. Fewer could stand in any text, and say little. */
const PART = 6
/** A secret that is shorter than this isn't looked for in hex. */
const LEAST = 4
/** Behind a finished line, so many digits from within a secret have to fit before the next piece is waited for. Otherwise the end of
 * a line such as `port 3000` would often come late. */
const FITS = 4
/** So many signs can stand between two digits. */
const BETWEEN = 8
/** So much of a line is looked through for the text that stands beside the digits. */
const LINE = 4096
/** The same for Base64 and Base32, which go on over the end of a line. */
const BEGUN = 4
/** Shorter pieces of Base64 and Base32 could stand in any text. */
const SHORTEST = 8
/** An escape is at most so long: two halves of a sign, as `\ud83d\ude00`. */
const ESCAPE = 12

const NONE = 255
const GAP = 254
/** What each byte is: a digit, something between digits, or neither. */
const KINDS = new Uint8Array(256).fill(NONE)
for (const [digit, sign] of [..."0123456789abcdef"].entries()) for (const one of [sign, sign.toUpperCase()]) KINDS[one.charCodeAt(0)] = digit
for (const sign of " \t\r\n:-,\\xX%") KINDS[sign.charCodeAt(0)] = GAP
const [ZERO, PERCENT, BACKSLASH, NEWLINE, RETURN, U] = [0x30, 0x25, 0x5c, 0x0a, 0x0d, 0x75]
const isX = (byte: number | undefined) => byte === 0x78 || byte === 0x58

const ESCAPES = new Map(Object.entries({ n: 10, r: 13, t: 9, b: 8, f: 12, '"': 34, "'": 39, "\\": 92, "/": 47 }).map(([sign, means]) => [sign.charCodeAt(0), means]))

export class Forms {
	readonly #hex: Hex
	readonly #readings: { words: Words; read: (bytes: Buffer) => Text }[]

	constructor(whole: string[]) {
		const secrets = whole.flatMap(parts)
		const plain = secrets.map((secret) => Buffer.from(secret))
		const reversed = secrets.map((secret) => Buffer.from([...secret].reverse().join("")))
		this.#hex = new Hex(plain)
		// In an address a space can be a plus.
		const address = secrets.flatMap((secret) => [secret, secret.replaceAll(" ", "+")]).map((secret) => Buffer.from(secret))
		this.#readings = [
			{ words: new Words([...plain, ...reversed]), read: itself },
			// Also without the first signs, which can stand on a line before that was let through already.
			{ words: new Words(plain.flatMap(encoded).flatMap((word) => Array.from({ length: BEGUN }, (_, less) => word.subarray(less)))), read: together },
			{ words: new Words(address), read: (bytes) => meaning(bytes, PERCENT, percent) },
			{ words: new Words(plain), read: (bytes) => meaning(bytes, BACKSLASH, backslash) },
		]
	}

	/** `last`: nothing comes after `bytes`. */
	find(bytes: Buffer, last: boolean): Found {
		const { ranges, lines, safe: first } = this.#hex.find(bytes, last)
		let safe = first
		for (const { words, read } of this.#readings) {
			const text = read(bytes)
			for (const [from, to] of words.find(text.bytes)) ranges.push([text.place(from), text.place(to - 1) + text.size(to - 1)])
			if (last) continue
			const begins = words.beginning(text.bytes)
			// A finished line isn't kept back for a sign or two at its end.
			if (read !== together || bytes.at(-1) !== NEWLINE || text.bytes.length - begins >= BEGUN) safe = Math.min(safe, text.place(begins))
		}
		// Between the two signs of `\\` the second would mean something else.
		let signs = 0
		while (bytes[safe - 1 - signs] === BACKSLASH) signs++
		if (safe < bytes.length && signs % 2 === 1) safe--
		const all = merged(ranges)
		// What began before stays whole.
		for (const [from, to] of [...all, ...lines].sort((a, b) => b[0] - a[0])) if (from < safe && to > safe) safe = from
		return { ranges: all.filter(([from]) => from < safe), safe }
	}

	/** How many of `bytes` are what is left of a secret at each end, if something was cut off there: at least `least` signs of it. */
	cut(bytes: Buffer, least: number): [before: number, after: number] {
		let [before, after] = [0, 0]
		for (const { words, read } of this.#readings) {
			const text = read(bytes)
			const length = text.bytes.length
			// An escape may be cut too, and then what is left of it means nothing.
			for (let from = 0; from < length && text.place(from) < ESCAPE; from++) {
				const long = words.ending(text.bytes.subarray(from))
				if (long >= least) before = Math.max(before, text.place(from + long))
			}
			const begins = words.beginning(text.bytes)
			if (length - begins >= least) after = Math.max(after, bytes.length - text.place(begins))
		}
		return [before, after]
	}
}

/** What a secret is looked for as: itself, and each line of one with several. */
function parts(secret: string): string[] {
	const lines = secret.split(/\r?\n/).filter((line) => line.trim().length >= 6)
	const all = [secret, secret.trim(), ...(secret.trim().includes("\n") ? lines : [])]
	return [...new Set(all)].filter((part) => part.length > 0)
}

/** `ranges` in order, with those that overlap as one. */
export function merged(ranges: Range[]) {
	const all: Range[] = []
	for (const [from, to] of ranges.sort((a, b) => a[0] - b[0])) {
		const before = all.at(-1)
		if (before && from < before[1]) before[1] = Math.max(before[1], to)
		else all.push([from, to])
	}
	return all
}

/** What a text has in it as Base64 and Base32, wherever it stands in what was encoded: three bytes become four characters, so there
 * are three ways, and five become eight, so there are five. The characters at both ends are left out, because they also depend on
 * what stands beside it. */
function encoded(bytes: Buffer): Buffer[] {
	const ways = (count: number, bits: number, how: (bytes: Buffer) => string) =>
		Array.from({ length: count }, (_, before) => how(Buffer.concat([Buffer.alloc(before), bytes])).slice(Math.ceil((before * 8) / bits), Math.floor(((before + bytes.length) * 8) / bits)))
	const found = [
		...ways(3, 6, (all) => all.toString("base64")).flatMap((text) => [text, text.replaceAll("+", "-").replaceAll("/", "_")]),
		...ways(5, 5, base32).flatMap((text) => [text, text.toLowerCase()]),
	]
	return found.filter((text) => text.length >= SHORTEST).map((text) => Buffer.from(text))
}

function base32(bytes: Buffer) {
	let [text, value, bits] = ["", 0, 0]
	for (const byte of bytes) {
		value = ((value << 8) | byte) & 0xffff
		bits += 8
		for (; bits >= 5; bits -= 5) text += "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"[(value >> (bits - 5)) & 31]
	}
	return text
}

/** What `bytes` mean, and where each byte of it stands in them. */
interface Text {
	bytes: Buffer
	/** Behind the last one: the end, or an escape that is cut there. */
	place: (at: number) => number
	/** How many signs the byte at this place is made of. */
	size: (at: number) => number
}

const itself = (bytes: Buffer): Text => ({ bytes, place: (at) => at, size: () => 1 })

/** Without the line ends. */
function together(bytes: Buffer): Text {
	const [read, places] = [Buffer.allocUnsafe(bytes.length), new Int32Array(bytes.length + 1)]
	let length = 0
	for (let at = 0; at < bytes.length; at++) {
		const byte = bytes[at]!
		if (byte === NEWLINE || byte === RETURN) continue
		places[length] = at
		read[length++] = byte
	}
	places[length] = bytes.length
	return { bytes: read.subarray(0, length), place: (at) => places[at]!, size: () => 1 }
}

/** What stands for something else, and how long it is. `"cut"`: it isn't all there yet. */
type Escape = { size: number; means: number | Buffer } | "cut" | undefined

function meaning(bytes: Buffer, sign: number, escape: (bytes: Buffer, at: number) => Escape): Text {
	if (!bytes.includes(sign)) return itself(bytes)
	const [read, places, sizes] = [Buffer.allocUnsafe(bytes.length), new Int32Array(bytes.length + 1), new Uint8Array(bytes.length)]
	let length = 0
	let end = bytes.length
	const add = (byte: number, at: number, size: number) => {
		places[length] = at
		sizes[length] = size
		read[length++] = byte
	}
	for (let at = 0; at < bytes.length; ) {
		const found = bytes[at] === sign ? escape(bytes, at) : undefined
		if (found === "cut") {
			end = at
			break
		}
		if (!found) add(bytes[at]!, at++, 1)
		else {
			for (const byte of typeof found.means === "number" ? [found.means] : found.means) add(byte, at, found.size)
			at += found.size
		}
	}
	places[length] = end
	return { bytes: read.subarray(0, length), place: (at) => places[at]!, size: (at) => sizes[at]! }
}

/** The number that `count` digits at `at` make, or -1. `"cut"`: so far they are digits, and then nothing comes. */
function digits(bytes: Buffer, at: number, count: number): number | "cut" {
	let number = 0
	for (let next = at; next < at + count; next++) {
		if (next >= bytes.length) return "cut"
		const kind = KINDS[bytes[next]!]!
		if (kind > 15) return -1
		number = number * 16 + kind
	}
	return number
}

function percent(bytes: Buffer, at: number): Escape {
	const number = digits(bytes, at + 1, 2)
	return number === "cut" ? "cut" : number < 0 ? undefined : { size: 3, means: number }
}

function backslash(bytes: Buffer, at: number): Escape {
	const next = bytes[at + 1]
	if (next === undefined) return "cut"
	if (isX(next)) {
		const number = digits(bytes, at + 2, 2)
		return number === "cut" ? "cut" : number < 0 ? undefined : { size: 4, means: number }
	}
	if (next !== U) return ESCAPES.has(next) ? { size: 2, means: ESCAPES.get(next)! } : undefined
	const first = digits(bytes, at + 2, 4)
	if (first === "cut") return "cut"
	if (first < 0) return undefined
	const alone = { size: 6, means: Buffer.from(String.fromCharCode(first)) }
	if (first < 0xd800 || first >= 0xdc00) return alone
	for (const [behind, sign] of [BACKSLASH, U].entries()) {
		if (at + 6 + behind >= bytes.length) return "cut"
		if (bytes[at + 6 + behind] !== sign) return alone
	}
	const second = digits(bytes, at + 8, 4)
	if (second === "cut") return "cut"
	return second >= 0xdc00 && second < 0xe000 ? { size: ESCAPE, means: Buffer.from(String.fromCharCode(first, second)) } : alone
}

/** Finds any of many words in one go, however many they are. */
class Words {
	readonly #all: Buffer[]
	readonly #short: Buffer[]
	/** By their first four bytes. */
	readonly #long = new Map<number, Buffer[]>()
	/** Tells quickly that none begins like this. */
	readonly #begin = new Uint8Array(65536)

	constructor(words: Buffer[]) {
		this.#all = [...new Map(words.map((word) => [word.toString("latin1"), word])).values()].filter((word) => word.length > 0)
		this.#short = this.#all.filter((word) => word.length < 4)
		for (const word of this.#all) {
			if (word.length < 4) continue
			const key = word.readInt32BE()
			const others = this.#long.get(key)
			if (others) others.push(word)
			else this.#long.set(key, [word])
			this.#begin[spread(key)] = 1
		}
	}

	find(text: Buffer): Range[] {
		const found: Range[] = []
		for (const word of this.#short) for (let at = text.indexOf(word); at >= 0; at = text.indexOf(word, at + 1)) found.push([at, at + word.length])
		const begin = this.#begin
		let key = 0
		for (let at = 0; at < text.length; at++) {
			key = (key << 8) | text[at]!
			if (begin[spread(key)] === 0 || at < 3) continue
			for (const word of this.#long.get(key) ?? []) if (word.compare(text, at - 3, Math.min(text.length, at - 3 + word.length)) === 0) found.push([at - 3, at - 3 + word.length])
		}
		return found
	}

	/** Where the end of `text` begins that is the beginning of a word. */
	beginning(text: Buffer) {
		let first = text.length
		for (const word of this.#all)
			for (let at = Math.max(0, text.length - word.length + 1); at < first; at++) if (text[at] === word[0] && word.compare(text, at, text.length, 0, text.length - at) === 0) first = at
		return first
	}

	/** How much `text` begins with that is the end of a word. */
	ending(text: Buffer) {
		let most = 0
		for (const word of this.#all) for (let length = Math.min(word.length, text.length); length > most; length--) if (word.compare(text, 0, length, word.length - length) === 0) most = length
		return most
	}
}

const spread = (key: number) => Math.imul(key, 0x9e3779b1) >>> 16

/** `lines`: from digits to the text beside them, which is found only together with them. */
type Dump = Found & { lines: Range[] }

class Hex {
	readonly #secrets: Buffer[]
	/** By their last eight digits: the parts of the secrets, in digits. */
	readonly #parts = new Map<number, string[]>()
	/** Tells quickly that none ends like this. */
	readonly #ends = new Uint8Array(65536)
	/** Digits that parts begin with, and those that a whole secret begins with. */
	readonly #beginnings = new Set<string>()
	readonly #starts = new Set<string>()
	/** Four letters of a secret, and where they stand in it. */
	readonly #letters = new Map<number, [secret: Buffer, at: number][]>()

	constructor(secrets: Buffer[]) {
		this.#secrets = secrets.filter((secret) => secret.length >= LEAST)
		for (const secret of this.#secrets) {
			const all = secret.toString("hex")
			const part = Math.min(PART, secret.length)
			for (let at = 0; at + 4 <= secret.length; at++) {
				const key = secret.readUInt32BE(at)
				const others = this.#letters.get(key)
				if (others) others.push([secret, at])
				else this.#letters.set(key, [[secret, at]])
			}
			for (let at = 0; at + part <= secret.length; at++) {
				const digits = all.slice(at * 2, (at + part) * 2)
				const end = Number.parseInt(digits.slice(-8), 16)
				const others = this.#parts.get(end)
				if (!others) this.#parts.set(end, [digits])
				else if (!others.includes(digits)) others.push(digits)
				this.#ends[end & 0xffff] = 1
				for (let length = 1; length < digits.length; length++) {
					this.#beginnings.add(digits.slice(0, length))
					if (at === 0) this.#starts.add(digits.slice(0, length))
				}
			}
		}
	}

	find(bytes: Buffer, last: boolean): Dump {
		const ranges: Range[] = []
		if (this.#secrets.length === 0) return { ranges, lines: [], safe: bytes.length }
		const [parts, ends] = [this.#parts, this.#ends]
		/** Where the last sixteen digits stand. */
		const places = new Int32Array(16)
		let [count, tail, gap] = [0, 0, 0]
		const place = (back: number) => places[(count - back) & 15]!
		const digits = (length: number, without = 0) => Array.from({ length }, (_, at) => KINDS[bytes[place(length + without - at)]!]!.toString(16)).join("")
		for (let at = 0; at < bytes.length; at++) {
			const kind = KINDS[bytes[at]!]!
			if (kind === NONE || (kind === GAP && ++gap > BETWEEN)) {
				count = gap = 0
				continue
			}
			if (kind === GAP) continue
			if (bytes[at] === ZERO && isX(bytes[at + 1])) {
				at++
				continue
			}
			gap = 0
			places[count++ & 15] = at
			tail = ((tail << 4) | kind) >>> 0
			if (count < 8 || ends[tail & 0xffff] === 0) continue
			for (const part of parts.get(tail) ?? []) if (part.length <= count && digits(part.length) === part) ranges.push([place(part.length), at + 1])
		}
		let safe = bytes.length
		if (!last) {
			const line = bytes.at(-1) === NEWLINE
			const waits = (digits: string) => this.#beginnings.has(digits) && (!line || digits.length >= FITS || (digits.length > 1 && this.#starts.has(digits)))
			// `0` may be the beginning of `0x`, and then it is no digit.
			for (const without of bytes.at(-1) === ZERO ? [0, 1] : [0])
				for (let length = Math.min(count - without, PART * 2 - 1); length > 0; length--) if (waits(digits(length, without))) safe = Math.min(safe, place(length + without))
		}
		return this.#beside(bytes, merged(ranges), safe, last)
	}

	/** Adds the text of a dump that stands behind the digits. */
	#beside(bytes: Buffer, ranges: Range[], safe: number, last: boolean): Dump {
		const more: Range[] = []
		const lines: Range[] = []
		for (const [index, [from, to]] of ranges.entries()) {
			const end = bytes.indexOf(NEWLINE, to)
			const until = Math.min(end < 0 ? bytes.length : end, to + LINE)
			// The next digits of the same line have the same text behind them.
			if (ranges[index + 1] !== undefined && ranges[index + 1]![0] < until) continue
			if (end < 0 && !last && bytes.length - to < LINE) safe = Math.min(safe, from)
			for (let at = to; at + 4 <= until; at++)
				for (const [secret, begins] of this.#letters.get(bytes.readUInt32BE(at)) ?? []) {
					const end = at + common(bytes, at, until, secret, begins)
					more.push([at, end])
					lines.push([from, end])
				}
		}
		return { ranges: [...ranges, ...more], lines, safe }
	}
}

/** How many bytes are the same from `at` in `bytes` and from `from` in `secret`. */
function common(bytes: Buffer, at: number, until: number, secret: Buffer, from: number) {
	let length = 0
	while (at + length < until && from + length < secret.length && bytes[at + length] === secret[from + length]) length++
	return length
}
