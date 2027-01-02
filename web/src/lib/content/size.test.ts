import { expect, test } from 'bun:test'
import { readdirSync, readFileSync } from 'node:fs'
import { join, relative } from 'node:path'

import { checkout } from './repo'

/**
 * The docs once grew to 156,000 words that nobody read, a page a feature. What
 * these bounds hold is a reader's time: when one is met, words go out of the
 * docs, as the `docs` skill says how, and the bound stays. Only the owner
 * raises one.
 */
const most = { pages: 48, words: 42_000, wordsOfAPage: 1_500, wordsOfASentence: 20 }

/** Every bound and promise stands on this page, in tables. */
const everyBound = 'operate/limits-and-promises.md'
const mostOfEveryBound = 3_500

/** Generated from the source, history, and the bytes for who writes a client. */
const beside = /^(reference|releases)\/|^wire\.md$/

/** A page's words without its code. */
function proseOf(markdown: string): string {
	return markdown.replace(/^```.*?^```$/gms, '').replace(/<!--.*?-->/gs, '')
}

function words(text: string): number {
	return text.split(/\s+/).filter(Boolean).length
}

/** The sentences of a page's paragraphs and lists: a table's cells and a heading are none. */
function sentencesOf(prose: string): string[] {
	const text = prose.replace(/^(\||#|>|<).*$/gm, '').replace(/\]\([^)]*\)/g, ']')
	return text.split(/(?<=[.!?:])\s+|\n\s*\n|^- /m).map(sentence => sentence.trim())
}

const docs = join(checkout(), 'docs')
const pages = (readdirSync(docs, { recursive: true, withFileTypes: true }) ?? [])
	.filter(entry => entry.isFile() && entry.name.endsWith('.md'))
	.map(entry => relative(docs, join(entry.parentPath, entry.name)).replaceAll('\\', '/'))
	.filter(page => !beside.test(page))
	.map(page => ({ page, prose: proseOf(readFileSync(join(docs, page), 'utf8')) }))

test('the docs stay small enough to read', () => {
	expect(pages.length).toBeLessThanOrEqual(most.pages)
	expect(pages.reduce((sum, { prose }) => sum + words(prose), 0)).toBeLessThanOrEqual(most.words)
	const long = pages
		.map(({ page, prose }) => ({ page, words: words(prose) }))
		.filter(each => each.words > (each.page === everyBound ? mostOfEveryBound : most.wordsOfAPage))
	expect(long).toEqual([])
})

test('a sentence is read once', () => {
	const hard = pages.flatMap(({ page, prose }) =>
		sentencesOf(prose)
			.filter(sentence => words(sentence) > most.wordsOfASentence)
			.map(sentence => `${page}: ${sentence}`),
	)
	expect(hard).toEqual([])
})

test('no word of the docs is filler or an id only we know', () => {
	const unwanted =
		/\b(simply|easily|powerful|seamless(ly)?|note that)\b|\b(STORE|KV|SQL|JOB|BLOB|SRCH|REC|MET|LOCK|CHAN|CFG|REPL|WIRE|DUR|ERR|SEC|CLI|MCP|BAK)-\d\d\b/gi
	const found = pages
		.filter(({ page }) => page !== everyBound)
		.flatMap(({ page, prose }) =>
			[...prose.replace(/`[^`]*`/g, '').matchAll(unwanted)].map(each => `${page}: ${each[0]}`),
		)
	expect(found).toEqual([])
})
