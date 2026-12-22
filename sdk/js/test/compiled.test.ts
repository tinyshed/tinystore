// A program compiled into one executable, on a machine where the package is
// not installed: it finds the server's binary and the core's library beside
// itself. A program that bun runs looks beside bun for neither.

import { afterAll, beforeAll, expect, test } from 'bun:test'
import { spawnSync } from 'node:child_process'
import {
	copyFileSync,
	mkdirSync,
	mkdtempSync,
	realpathSync,
	renameSync,
	writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, join } from 'node:path'

import { platformPackage } from '../src/runtime/shared.ts'
import { removed } from './ways.ts'

const exe = process.platform === 'win32' ? '.exe' : ''
const binary = process.env.TINYSTORE_BIN
const library = process.env.TINYSTORE_LIBRARY
// under Node the suite has no bundler to compile a program with
const compiles = typeof Bun !== 'undefined'
const ready = compiles && binary !== undefined && binary !== 'unused' && library !== undefined

// a path with forward slashes, on Windows too: Bun 1.4's bundler resolves no file: URL
const index = join(import.meta.dirname, '..', 'src', 'index.ts').replaceAll('\\', '/')

/** Opens a store each way in a directory of its own, and prints what came of it. */
const program = `
import { open } from ${JSON.stringify(index)}
const said = {}
for (const how of ['private', 'embedded']) {
	said[how] = await open(process.argv[2] + '-' + how, { [how]: true }).then(
		async store => {
			await store.bucket('notes').set('a', 'kept')
			const kept = await store.bucket('notes').get('a')
			await store.close()
			return kept
		},
		err => err.name + ': ' + err.message,
	)
}
console.log(JSON.stringify(said))
`

let base: string
let source: string
/** The compiled program, in a folder with nothing else. */
let app: string

beforeAll(() => {
	// its real path, as process.execPath gives it: macOS's is under a link, a Windows runner's a short name
	base = realpathSync.native(mkdtempSync(join(tmpdir(), 'tinystore-compiled-')))
	source = join(base, 'program.ts')
	writeFileSync(source, program)
	app = join(base, 'app', `app${exe}`)
	mkdirSync(join(base, 'app'))
	if (ready) {
		const built = spawnSync(process.execPath, ['build', '--compile', source, '--outfile', app], {
			encoding: 'utf8',
		})
		if (built.status !== 0) {
			throw new Error(`bun build --compile failed: ${built.stderr}`)
		}
	}
}, 60_000)

afterAll(() => removed(base))

let runs = 0

/** What a program says of each way, with no variable and no PATH to find tinystore by. */
function run(executable: string, ...args: string[]): { private: string; embedded: string } {
	const env = { ...process.env, PATH: '', Path: '' }
	for (const name of ['TINYSTORE_BIN', 'TINYSTORE_LIBRARY', 'TINYSTORE_ADDON']) {
		delete env[name as keyof typeof env]
	}
	runs++
	const ran = spawnSync(executable, [...args, join(base, `store-${runs}`)], {
		env,
		encoding: 'utf8',
	})
	expect(ran.status, ran.stderr).toBe(0)
	return JSON.parse(ran.stdout)
}

test.skipIf(!ready)(
	'a compiled program finds the binary and the library beside itself, and says so when they are not',
	() => {
		const folder = join(base, 'app')
		const server = `tinystore${exe}`
		const core = basename(library!)
		const missing = (file: string) =>
			`${platformPackage()} is not installed, and ${basename(file)} is not beside this program in ` +
			`${folder}; copy ${file} of that package there`

		// a folder of the binary's name is not the binary
		mkdirSync(join(folder, server))
		expect(run(app)).toEqual({
			private: `ClosedError: no tinystore binary: ${missing(`bin/${server}`)}, put tinystore on PATH, or set TINYSTORE_BIN`,
			embedded: `InvalidError: an embedded store needs the core: ${missing(`lib/${core}`)}, pass library, or set TINYSTORE_LIBRARY`,
		})

		renameSync(join(folder, server), join(folder, 'data'))
		copyFileSync(binary!, join(folder, server))
		copyFileSync(library!, join(folder, core))
		expect(run(app)).toEqual({ private: 'kept', embedded: 'kept' })
	},
	60_000,
)

test.skipIf(!ready)(
	'a compiled program named tinystore does not take itself for the server',
	() => {
		const folder = join(base, 'itself')
		mkdirSync(folder)
		const itself = join(folder, `tinystore${exe}`)
		copyFileSync(app, itself)
		expect(run(itself).private).toStartWith('ClosedError: no tinystore binary: ')
	},
	60_000,
)

test.skipIf(!ready)(
	'a program that bun runs takes no file beside bun',
	() => {
		const folder = join(base, 'runtime')
		mkdirSync(folder)
		const bun = join(folder, `bun${exe}`)
		copyFileSync(process.execPath, bun)
		copyFileSync(binary!, join(folder, `tinystore${exe}`))
		copyFileSync(library!, join(folder, basename(library!)))
		const said = run(bun, source)
		expect(said.private).toContain(`${platformPackage()} is not installed; install it, put`)
		expect(said.embedded).toContain(`${platformPackage()} is not installed; install it, pass`)
	},
	60_000,
)
