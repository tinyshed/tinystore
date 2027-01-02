// The skill the package carries for AI agents, skills/tinystore/SKILL.md: its
// program runs, its calls are in skill-calls.ts, which the type check reads,
// and it stays short, since a model reads all of it before it writes a line.

import { expect, test } from 'bun:test'
import { spawnSync } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'

import { removed, until } from './ways.ts'

const root = join(import.meta.dirname, '..')
const skill = readFileSync(join(root, 'skills/tinystore/SKILL.md'), 'utf8')
const calls = readFileSync(join(import.meta.dirname, 'skill-calls.ts'), 'utf8')
const served = process.env.TINYSTORE_BIN !== undefined && process.env.TINYSTORE_BIN !== 'unused'

/** What the skill writes as code and no program does: files, commands, parts of a name and words a search meets. */
const prose = [
	'1.0',
	'node_modules/@tinyshed/tinystore/dist/*.d.ts',
	'@tinyshed/tinystore/testing',
	'sql.d.ts',
	'jobs.d.ts',
	'kv.d.ts',
	'blobs.d.ts',
	"'0002_what_it_does.sql'",
	'in (…)',
	'false',
	'pear',
	'pears',
	'npx',
	'bunx @tinyshed/tinystore status ./data',
	'bunx @tinyshed/tinystore sql ./data app "select …"',
]

test('the skill is at most 1,200 words', () => {
	expect(skill.split(/\s+/).filter(Boolean).length).toBeLessThanOrEqual(1200)
})

test('every call the skill names is one the types take', () => {
	const checked = squeezed(calls.replace(/^\s*\/\/.*$/gm, ''))
	const unchecked = spans(skill).filter(
		span => !prose.includes(span) && !checked.includes(squeezed(span)),
	)
	expect(unchecked).toEqual([])
})

// the default way, a sidecar, as a program that follows the skill opens its store
test.skipIf(!served)('the skill’s program runs as it is written', async () => {
	const dir = mkdtempSync(join(tmpdir(), 'tinystore-skill-'))
	const source = /```ts\n([\s\S]*?)```/.exec(skill)?.[1] ?? ''
	const sdk = pathToFileURL(join(root, 'src/index.ts')).href
	// its server leaves at once, so that the test's directory can go
	const program = source
		.replace("'@tinyshed/tinystore'", JSON.stringify(sdk))
		.replace("open('./data')", "open('./data', { idle: 1 })")
	writeFileSync(join(dir, 'program.ts'), program)
	const ran = spawnSync(process.execPath, ['program.ts'], { cwd: dir, encoding: 'utf8' })
	expect(ran.stderr).toBe('')
	expect(ran.stdout).toBe('sent book\n')
	await until(() => !existsSync(join(dir, 'data', 'server', 'SERVE')))
	await removed(dir)
})

/** The code between backticks outside the program, without what the table of mistakes calls wrong. */
function spans(markdown: string): string[] {
	const text = markdown
		.replace(/^---\n[\s\S]*?\n---\n/, '')
		.replace(/^```[\s\S]*?^```/gm, '')
		.replace(/^\|[^|]*\|/gm, '|')
	return [...text.matchAll(/(`+)([\s\S]*?[^`])\1(?!`)/g)].map(found =>
		(found[2] ?? '').replace(/\s+/g, ' ').trim(),
	)
}

/** Code as a formatter cannot change it: no space, and no comma before a bracket that closes. */
function squeezed(code: string): string {
	return code.replace(/\s+/g, '').replace(/,([)\]}])/g, '$1')
}
