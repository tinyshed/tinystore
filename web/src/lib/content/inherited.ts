/** One name of a generated API page, and the calls under it. */
export interface Item {
	name: string
	code: string
	/** markdown */
	doc: string
	members?: Item[]
}

/**
 * A handle's calls as its page lists them: those a base gives it first, each
 * as the handle's own where it declares it again. So a reader of a queue finds
 * `Queue.add` there, whichever class of the source declares it. Both are given
 * under the handle's name.
 */
export function withInherited(own: Item[], inherited: Item[]): Item[] {
	const calls = new Map(inherited.map(item => [item.name, item]))
	for (const item of own) {
		calls.set(item.name, item)
	}
	return [...calls.values()]
}
