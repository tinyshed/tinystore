import { describe, expect, test } from 'bun:test'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

import { llmsFull, llmsIndex, sitemap } from './llms'
import { checkout } from './repo'
import { loadSite } from './site'

describe('the docs as a site', () => {
	test('build from docs/README.md: the index first, then every page it links, each with a title', async () => {
		const site = await loadSite()

		expect(site.pages[0]?.url).toBe('/docs')
		expect(site.pages.length).toBeGreaterThan(1)
		for (const page of site.pages) {
			expect(page.title).not.toBe('')
			expect(page.url).toStartWith('/docs')
			expect(page.html).not.toContain('<h1')
		}
	})

	test('have a part for each moment, and the index as the first page of the first', async () => {
		const site = await loadSite()

		expect([...new Set(site.nav.map(section => section.book))]).toEqual([
			'Start',
			'Engines',
			'Operate',
			'Reference',
			'Releases',
		])
		expect(
			site.nav.flatMap(section => section.items).filter(item => item.kind === 'planned'),
		).toEqual([])
		expect(site.pages.filter(page => page.url === '/docs')).toHaveLength(1)
		expect(site.pages[0]).toMatchObject({ book: 'Start', next: { url: '/docs/start/quickstart' } })
	})

	test('give an agent markdown whose links still lead somewhere', async () => {
		const site = await loadSite()
		const connect = site.pages.find(page => page.slug === 'start/connect')

		expect(connect?.markdown).toStartWith('# Connect')
		expect(connect?.markdown).not.toContain('](../')
		expect(llmsIndex(site)).toContain(`(${site.origin}/docs/start/connect.md)`)
		expect(llmsFull(site)).toContain(`Source: ${site.origin}/docs/start/connect`)
		expect(sitemap(site)).toContain(`<loc>${site.origin}/docs/start/connect</loc>`)
	})

	test('pin the newest release wherever a page names a version, so that no page asks for an old one', async () => {
		const site = await loadSite()
		const releases = readFileSync(join(checkout(), 'docs/releases/README.md'), 'utf8')
		const newest = releases.match(/\]\(v(\d+\.\d+)\.\d+\.md\)/)?.[1]
		const pins = [
			/tinystore(?:-cli)?\s*=\s*\{[^}\n]*version\s*=\s*"(\d+\.\d+)/g, // tinystore = { version = "0.7" }
			/tinystore(?:-cli)?\s*=\s*"(\d+\.\d+)/g,
			/(?:@tinyshed\/tinystore|tinystore(?:-cli)?)@v?(\d+\.\d+)/g, // bun add, cargo add, go get
			/tinyshed-tinystore==(\d+\.\d+)/g,
			/ghcr\.io\/tinyshed\/tinystore:(\d+\.\d+)/g,
			/served by tinystore (\d+\.\d+)/g, // what tinystore status prints
			/\*\*Version (\d+\.\d+)\.?\*\*/g,
			/status-(\d+\.\d+)-/g, // the README's badge
		]
		// what npm, PyPI, crates.io and GitHub show, which no page of the site is
		const readmes = [
			'README.md',
			'sdk/js/README.md',
			'sdk/python/README.md',
			'crates/tinystore/README.md',
			'crates/cli/README.md',
		]
		const old: string[] = []
		// a release's page and a benchmark name the version they were, or measured
		const current = (file: string) =>
			!file.startsWith('docs/releases/') && file !== 'docs/operate/benchmarks.md'
		const files = [
			...site.pages.filter(page => current(page.file)).map(page => page.file),
			...readmes,
		]
		for (const file of new Set(files)) {
			const text = readFileSync(join(checkout(), file), 'utf8')
			for (const pin of pins) {
				for (const [found, version] of text.matchAll(pin)) {
					if (version !== newest) old.push(`${file}: ${found}`)
				}
			}
		}

		expect(newest).toBeDefined()
		expect(old).toEqual([])
	})
})
