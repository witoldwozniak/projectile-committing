// Whether one list of rules lets more through than another, over everything that could ever be asked. Rules are compared by
// their patterns. Where that can't tell, the answer is yes.

import type { Rule } from "./denied.ts"

const RANK = { deny: 0, ask: 1, allow: 2 }

/** `otherwise` is what holds where no rule fits. The last rule that fits wins, as in OpenCode. */
export function allowsMore(rules: readonly Rule[], than: readonly Rule[], otherwise: Rule["effect"]): boolean {
	const first: Rule = { action: "*", resource: "*", effect: otherwise }
	const [ours, theirs] = [[first, ...rules], [first, ...than]]
	const later = (list: Rule[], at: number, rule: Rule) => list.slice(at + 1).some((one) => holds(one, rule))
	return ours.some((rule, at) => {
		if (later(ours, at, rule)) return false
		// What their side says about all that this rule decides.
		return theirs.some(
			(other, index) =>
				RANK[other.effect] < RANK[rule.effect] &&
				meet(other, rule) &&
				// A later rule decides there: on their side for everything of this one or of both, and on ours, which is then looked at itself.
				!theirs.slice(index + 1).some((one) => holds(one, other) || holds(one, rule)) &&
				!later(ours, at, other),
		)
	})
}

const holds = (outer: Rule, inner: Rule) => contains(outer.action, inner.action) && contains(outer.resource, inner.resource)
const meet = (one: Rule, other: Rule) => overlap(one.action, other.action) && overlap(one.resource, other.resource)

/** A pattern with ` *` at its end also fits without that (`match` in denied.ts). */
const forms = (pattern: string) => {
	const plain = pattern.replaceAll("\\", "/")
	return plain.endsWith(" *") ? [plain, plain.slice(0, -2)] : [plain]
}

/** Whether all that fits `inner` surely fits `outer`. */
export function contains(outer: string, inner: string): boolean {
	return forms(inner).every((one) => forms(outer).some((pattern) => fits(pattern, one, (sign, char) => sign === char || (sign === "?" && char !== "*"), false)))
}

/** Whether something could fit both. On some systems capitals make no difference, so they never do here. */
export function overlap(one: string, other: string): boolean {
	return forms(one.toLowerCase()).some((a) => forms(other.toLowerCase()).some((b) => fits(a, b, (x, y) => x === y || x === "?" || y === "?", true)))
}

/** Walks two patterns side by side. A `*` of the first takes any signs of the second, and with `both` also the other way. */
function fits(one: string, other: string, same: (a: string, b: string) => boolean, both: boolean) {
	let ends = Array.from({ length: other.length + 1 }, (_, at) => at === 0 || (both && /^\**$/.test(other.slice(0, at))))
	for (const sign of one) {
		const next: boolean[] = []
		for (let at = 0; at <= other.length; at++) {
			const char = other[at - 1]
			next[at] =
				(sign === "*" && (ends[at]! || (at > 0 && next[at - 1]!))) ||
				(at > 0 && ((sign !== "*" && char !== "*" && ends[at - 1]! && same(sign, char!)) || (both && char === "*" && (next[at - 1]! || ends[at]!))))
		}
		ends = next
	}
	return ends[other.length]!
}
