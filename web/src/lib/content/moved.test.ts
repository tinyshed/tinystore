import { expect, test } from 'bun:test'
import { execFileSync } from 'node:child_process'

import { movedPages } from '../../../server/moved'
import { slugOf, urlOf } from './nav'
import { checkout } from './repo'
import { loadSite } from './site'

/** The last release whose docs were a handbook and a guide a feature. */
const before = 'v0.15.0'

test('every page of the docs before they were written again leads to a page', async () => {
	const site = await loadSite()
	const pages = new Set(site.pages.map(page => page.url))
	const old = execFileSync('git', ['ls-tree', '-r', '--name-only', before, 'docs'], {
		cwd: checkout(),
		encoding: 'utf8',
	})
		.split('\n')
		.filter(file => file.endsWith('.md'))
		.map(file => urlOf(slugOf(file)))

	expect(old.length).toBeGreaterThan(150)
	expect(old.filter(url => !pages.has(url) && !movedPages.has(url))).toEqual([])
})

test('a page that moved leads to a page and a heading that exist, and hides none', async () => {
	const site = await loadSite()
	const headings = new Map(
		site.pages.map(page => [page.url, new Set(page.headings.map(heading => heading.id))]),
	)
	const nowhere = [...movedPages.values()].filter(to => {
		const [url = '', heading] = to.split('#')
		return !headings.has(url) || (heading !== undefined && !headings.get(url)?.has(heading))
	})

	expect(nowhere).toEqual([])
	expect([...movedPages.keys()].filter(url => headings.has(url))).toEqual([])
})
