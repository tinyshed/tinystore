// What package.json's exports give whoever imports the package: a program
// its code, Bun the sources and Node what is compiled from them, and a type
// checker the declarations, under whichever conditions it reads.

import { expect, test } from 'bun:test'
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'

const root = join(import.meta.dirname, '..')

interface Export {
	bun: { types: string; default: string }
	types: string
	default: string
}

const manifest = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8')) as {
	name: string
	exports: Record<string, Export>
}

const exported = Object.entries(manifest.exports)

// a project with customConditions: ["bun"] checked these sources under its own flags (#137)
test('every export gives its types from dist, under the bun condition too', () => {
	expect(exported.map(([path]) => path)).toEqual(['.', './testing'])
	for (const [path, conditions] of exported) {
		expect(conditions.types, path).toMatch(/^\.\/dist\/\w+\.d\.ts$/)
		expect(conditions.bun.types, path).toBe(conditions.types)
		// a condition is taken in its order: default first would hide the types
		expect(Object.keys(conditions), path).toEqual(['bun', 'types', 'default'])
		expect(Object.keys(conditions.bun), path).toEqual(['types', 'default'])
	}
})

test('Bun runs the sources, and Node what is compiled from them', () => {
	for (const [path, conditions] of exported) {
		const source = conditions.bun.default
		expect(existsSync(join(root, source)), source).toBe(true)
		expect(conditions.default, path).toBe(source.replace('/src/', '/dist/').replace(/ts$/, 'js'))
		const runs = typeof Bun === 'undefined' ? conditions.default : source
		expect(import.meta.resolve(join(manifest.name, path).replaceAll('\\', '/')), path).toBe(
			pathToFileURL(join(root, runs)).href,
		)
	}
})
