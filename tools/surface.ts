// `just surface`: how much a program's author has to know, held to a budget.
// The reference in docs/reference/ lists every public name of each language,
// written from its source, and surface.json holds how many there may be. A
// count above its budget fails and says which names are new: a call is worth
// its place, or an older one covers it, and the budget is raised by hand in
// the commit that adds it. A count below fails too, until `--lower` takes the
// budget down with it, so that what was made smaller stays so.
//
// A call a handle inherits is written on the page of each handle that has it,
// and counts once: what is the same word with the same signature and the same
// sentence is one thing to learn.

import { spawnSync } from 'node:child_process'
import { readdirSync, readFileSync, writeFileSync } from 'node:fs'

const root = new URL('..', import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1')
const reference = 'docs/reference'
const budgetFile = `${root}/tools/surface.json`
const languages = ['bun', 'python', 'go', 'rust']

interface Surface {
	/** methods, each where it is declared */
	calls: Set<string>
	/** types, functions and options */
	names: Set<string>
	/** what an options object or an answer holds, in Bun, whose objects stand for every language's */
	fields: Set<string>
}
type Kind = keyof Surface
type Counts = Record<string, Partial<Record<Kind, number>>>

/** What a language's pages list, `read` giving a page's text. */
function surfaceOf(language: string, pages: string[], read: (file: string) => string): Surface {
	const found: Surface = { calls: new Set(), names: new Set(), fields: new Set() }
	const declared = new Set<string>()
	for (const page of pages) {
		for (const item of read(`${reference}/${language}/${page}`).split(/^(?=#{2,3} )/m).slice(1)) {
			const [heading, ...rest] = item.split('\n')
			const name = heading.replace(/^#+ /, '').trim()
			if (heading.startsWith('## ')) {
				found.names.add(`${page}: ${name}`)
				if (language === 'bun') for (const field of fieldsOf(rest)) found.fields.add(`${page}: ${name}.${field}`)
				continue
			}
			// Go's signature begins with the handle it is a method of, which an inherited call differs in alone
			const said = rest.join('\n').trim().replace(/^func \(\w+ \*?\w+(\[[^\]]*\])?\) /m, 'func ')
			const own = `${page} ${name.split('.').at(-1)} ${said}`
			if (declared.has(own)) continue
			declared.add(own)
			found.calls.add(`${page}: ${name}`)
		}
	}
	return found
}

/** The fields of the interface an item's code declares; a class's are its calls' business. */
function fieldsOf(lines: string[]): string[] {
	if (!lines.some((line) => /^interface /.test(line))) return []
	return lines.flatMap((line) => line.match(/^ {4}(?:readonly )?(\w+)\??:/)?.[1] ?? [])
}

/** The names of a language that the last commit's reference, or the one before it, did not list. */
function added(language: string, kind: Kind, now: Surface): string[] {
	for (const commit of ['HEAD', 'HEAD~1']) {
		const pages = git('ls-tree', '--name-only', `${commit}:${reference}/${language}`).split('\n').filter(Boolean)
		const before = surfaceOf(language, pages, (file) => git('cat-file', 'blob', `${commit}:${file}`))
		const fresh = [...now[kind]].filter((name) => !before[kind].has(name))
		if (fresh.length > 0) return fresh
	}
	return []
}

function git(...args: string[]): string {
	return spawnSync('git', args, { cwd: root, encoding: 'utf8', maxBuffer: 1 << 28 }).stdout ?? ''
}

const budget: Counts = JSON.parse(readFileSync(budgetFile, 'utf8'))
const lower = process.argv.includes('--lower')
const problems: string[] = []
for (const language of languages) {
	const pages = readdirSync(`${root}/${reference}/${language}`).sort()
	const now = surfaceOf(language, pages, (file) => readFileSync(`${root}/${file}`, 'utf8'))
	for (const kind of Object.keys(budget[language]) as Kind[]) {
		const [count, most] = [now[kind].size, budget[language][kind] ?? 0]
		if (count > most) {
			const fresh = added(language, kind, now)
			problems.push(`${language}: ${count} ${kind}, and the budget is ${most}`, ...fresh.map((name) => `    new: ${name}`))
		} else if (count < most && lower) {
			budget[language][kind] = count
		} else if (count < most) {
			problems.push(`${language}: ${count} ${kind}, fewer than the budget's ${most}: run just surface --lower`)
		}
	}
}
if (lower) writeFileSync(budgetFile, `${JSON.stringify(budget, null, '\t')}\n`)
if (problems.length > 0) {
	console.error(problems.join('\n'))
	process.exit(1)
}
const said = languages.map((language) => `${language} ${Object.entries(budget[language]).map(([kind, n]) => `${n} ${kind}`).join(', ')}`)
console.log(`surface: ${said.join('; ')}`)
