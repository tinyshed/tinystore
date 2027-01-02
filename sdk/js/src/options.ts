// An options object is plain, and a name the SDK does not know would go
// nowhere: `tll` on a bucket reached the store as no expiry at all. So the
// names of every options object are checked against those its type declares,
// before anything is sent.

import { mistake } from './errors.ts'

/** The names of an options type, those of every shape where it is a union. */
type NamesOf<T> = T extends unknown ? keyof T & string : never

/** Names as a check reads them: `true`, or the names of the options that the option holds. */
export interface Known {
	readonly [name: string]: true | Known
}

/**
 * The names an options type declares, each given once. The compiler refuses a
 * list that lacks one or has one too many, so an option added to the type and
 * not here does not compile:
 *
 *     const bucketNames = named<BucketOptions>({ ttl: true, idle: true, type: true, encrypted: true })
 *
 * An option whose value is options too gives their names in place of `true`.
 */
export function named<T>(names: { readonly [Name in NamesOf<T>]: true | Known }): Known {
	// without a prototype, so that an option `constructor` is as unknown as any
	return Object.assign(Object.create(null), names)
}

/**
 * Refuses a name of `given` that `known` does not hold, naming the nearest
 * it does or, when none is near, all of them. An option given as undefined
 * says nothing and passes; so does an instance of a class, whose other fields
 * are its own. A query's names are its fields, which `said` says.
 */
export function checkOptions(
	what: string,
	given: object | undefined,
	known: Known,
	said: 'option' | 'field' = 'option',
): void {
	for (const name in given) {
		const names = known[name]
		if (names === true) {
			continue
		}
		const value = (given as Record<string, unknown>)[name]
		if (names !== undefined) {
			if (typeof value === 'object' && value !== null) {
				checkOptions(`${what}: ${name}`, value, names, said)
			}
		} else if (value !== undefined && isPlain(given as object)) {
			throw unknown(what, name, Object.keys(known), said)
		}
	}
}

/** Whether an object is a literal, of this realm or another, as a test runner's is. */
function isPlain(value: object): boolean {
	const prototype = Object.getPrototypeOf(value)
	return prototype === null || Object.getPrototypeOf(prototype) === null
}

function unknown(what: string, name: string, known: readonly string[], said: string) {
	const near = nearest(name, known)
	const all = known.length === 0 ? 'none' : known.map(each => `\`${each}\``).join(', ')
	const hint = near === undefined ? `it takes ${all}` : `did you mean \`${near}\`?`
	return mistake('option/unknown', `${what}: no ${said} \`${name}\`; ${hint}`)
}

/**
 * The known name fewest edits away, within a third of its letters, whatever
 * its case and underscores: `tll` is ttl, `content_type` is contentType. One
 * that holds the other whole is near too: `names` is name, `defaultTtl` is ttl.
 */
function nearest(name: string, known: readonly string[]): string | undefined {
	const plain = (each: string) => each.replace(/[_-]/g, '').toLowerCase()
	const given = plain(name)
	let near: string | undefined
	let least = Number.POSITIVE_INFINITY
	for (const each of known) {
		const word = plain(each)
		const [short, long] = word.length < given.length ? [word, given] : [given, word]
		const most = Math.max(1, Math.floor(long.length / 3))
		const held = short.length > 2 && long.includes(short)
		const edits = held ? Math.min(most, long.length - short.length) : editsBetween(given, word)
		if (edits <= most && edits < least) {
			near = each
			least = edits
		}
	}
	return near
}

/** How many letters to change, add, drop or swap with the next to make one word the other. */
function editsBetween(a: string, b: string): number {
	let before: number[] = []
	let last = Array.from({ length: b.length + 1 }, (_, at) => at)
	for (let i = 1; i <= a.length; i++) {
		const row = [i]
		for (let j = 1; j <= b.length; j++) {
			const same = a[i - 1] === b[j - 1]
			let least = Math.min(last[j]! + 1, row[j - 1]! + 1, last[j - 1]! + (same ? 0 : 1))
			if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) {
				least = Math.min(least, before[j - 2]! + 1)
			}
			row.push(least)
		}
		before = last
		last = row
	}
	return last[b.length]!
}
