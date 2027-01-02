import { describe, expect, test } from 'bun:test'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

import { withInherited } from './inherited'
import { apiPages, escapeProse } from './reference'
import { checkout } from './repo'

describe('the API pages', () => {
	// go run and the TypeScript compiler take seconds, not the default five
	test('are what bun run reference writes from the source', () => {
		const root = checkout()
		for (const page of apiPages(root)) {
			const written = readFileSync(join(root, page.file), 'utf8')
			if (written !== page.markdown) {
				throw new Error(`${page.file} is not what the source says: run bun run reference in web/`)
			}
		}
	}, 60_000)

	// a queue's calls are declared on the base a transaction takes in, which its reader need not know
	test('list on a handle the calls its base gives it', () => {
		const calls = {
			'bun/jobs.md': ['Queue.add', 'Queue.work', 'Alert.runNow'],
			'bun/kv.md': ['Bucket.get', 'Bucket.list', 'RateLimit.allow'],
			'bun/records.md': ['Events.list', 'AllEvents.tail'],
			'python/jobs.md': ['Queue.add', 'Queue.work', 'Alert.run_now'],
			'python/kv.md': ['Bucket.get', 'Bucket.list', 'RateLimit.allow'],
			'go/jobs.md': ['Queue.Add', 'Queue.Work'],
			'go/kv.md': ['Bucket.Get', 'Bucket.List'],
			'rust/jobs.md': ['Queue.add', 'Queue.work'],
			'rust/kv.md': ['Bucket.get', 'Bucket.list'],
		}
		for (const [page, names] of Object.entries(calls)) {
			const lines = readFileSync(join(checkout(), 'docs/reference', page), 'utf8').split(/\r?\n/)
			for (const name of names) {
				expect({ page, name, listed: lines.includes(`### ${name}`) }).toEqual({
					page,
					name,
					listed: true,
				})
			}
		}
	})

	test('list no class that a store keeps to itself', () => {
		for (const page of ['bun/store.md', 'bun/metrics.md', 'python/store.md', 'python/metrics.md']) {
			const text = readFileSync(join(checkout(), 'docs/reference', page), 'utf8')
			expect(text).not.toMatch(/^## (Link|Instruments|CallTracer)$/m)
		}
	})

	test('list a call once, as the handle declares it over its base', () => {
		const call = (name: string, code: string) => ({ name, code, doc: '' })
		const inherited = [call('Queue.add', 'base'), call('Queue.get', 'base')]
		const own = [call('Queue.get', 'own'), call('Queue.work', 'own')]
		expect(withInherited(own, inherited).map(({ name, code }) => `${name} ${code}`)).toEqual([
			'Queue.add base',
			'Queue.get own',
			'Queue.work own',
		])
	})

	test('show a doc comment’s < as text, outside code', () => {
		expect(escapeProse('a Setting<string> and `Setting<string>`')).toBe(
			'a Setting&lt;string> and `Setting<string>`',
		)
		expect(escapeProse('Example:\n\n    const a: Array<number> = []')).toBe(
			'Example:\n\n    const a: Array<number> = []',
		)
	})
})
