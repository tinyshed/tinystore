// `just build`, `just python-core` and `just node-core`: the core ready for an
// SDK's suite, in target/core/ as tools/core.sh lays it out, compiled only when
// its source is new here. A core built once stays on a shelf, target/cores/,
// under a digest of all that made it, so that who changes an SDK alone, or goes
// back to a commit, compiles no Rust.
//
//     bun tools/core.ts           target/core/, for Bun, Go and Node
//     bun tools/core.ts python    and its module beside the Python SDK's sources
//
// The digest is of contents, uncommitted edits included, so no old core can be
// taken for a new one. CI and a release build their own: this refuses to run there.

import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
	copyFileSync,
	cpSync,
	existsSync,
	mkdirSync,
	readdirSync,
	readFileSync,
	renameSync,
	rmSync,
	statSync,
	utimesSync,
	writeFileSync,
} from 'node:fs'
import { join } from 'node:path'

const root = new URL('..', import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1')
const shelf = join(root, 'target', 'cores')
const ready = join(root, 'target', 'core')
/** Names the core that lies in target/core/; written last, so that a copy cut short names none. */
const readyKey = join(ready, 'KEY')
/** One core is some 95 MB. */
const keptCores = 5

/** What a core is made of, beside the machine and the variables that reach rustc. */
const sources = ['crates', 'Cargo.toml', 'Cargo.lock', '.cargo', 'rust-toolchain.toml', 'tools/core.sh']
const reachesRustc = /^(\w*RUSTFLAGS|CARGO_PROFILE_RELEASE_\w+|RUSTUP_TOOLCHAIN|LIBSQLITE3_FLAGS|CC|CFLAGS|TRIPLE)$/

function fail(message: string): never {
	console.error(`core: ${message}`)
	process.exit(1)
}

/** The digest of everything a core is built from, as it lies on the disk now. */
function keyOfSources(): string {
	const listed = spawnSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard', '--', ...sources], {
		cwd: root,
		encoding: 'utf8',
		maxBuffer: 64 << 20,
	})
	if (listed.status !== 0) fail(`git ls-files failed: ${listed.stderr}`)
	const digest = createHash('sha256').update(`${process.platform} ${process.arch}\0`)
	for (const name of Object.keys(process.env).filter((name) => reachesRustc.test(name)).sort()) {
		digest.update(`${name}=${process.env[name]}\0`)
	}
	for (const file of [...new Set(listed.stdout.split('\0').filter(Boolean))].sort()) {
		// git lists a file deleted and not committed yet
		if (!existsSync(join(root, file))) continue
		const bytes = readFileSync(join(root, file))
		digest.update(`${file}\0${bytes.length}\0`).update(bytes)
	}
	return digest.digest('hex').slice(0, 32)
}

/** Git's own sh on Windows, where PowerShell, which runs a recipe there, has none on its PATH. */
function shell(): string {
	if (process.platform !== 'win32') return 'sh'
	const git = spawnSync('git', ['--exec-path'], { encoding: 'utf8' }).stdout.trim()
	const found = join(git, '..', '..', '..', 'bin', 'sh.exe')
	return existsSync(found) ? found : 'sh'
}

/** Builds the core into a directory of this process's own, and shelves it unless its source changed meanwhile. */
function build(key: string): string {
	const made = join(shelf, `.building-${process.pid}`)
	const run = spawnSync(shell(), ['tools/core.sh', `target/cores/.building-${process.pid}`], { cwd: root, stdio: 'inherit' })
	if (run.status !== 0) {
		rmSync(made, { recursive: true, force: true })
		process.exit(run.status ?? 1)
	}
	if (keyOfSources() !== key) {
		rmSync(made, { recursive: true, force: true })
		fail('the source changed while it was built; run it again')
	}
	const shelved = join(shelf, key)
	// another run may have built the same source beside this one
	if (existsSync(shelved)) rmSync(made, { recursive: true, force: true })
	else renamed(made, shelved)
	return shelved
}

/** Windows refuses to rename a directory while its scanner reads what was just written there. */
function renamed(from: string, to: string): void {
	for (let tried = 1; ; tried++) {
		try {
			return renameSync(from, to)
		} catch (error) {
			if (tried === 50) throw error
			Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 100)
		}
	}
}

/** Removes the cores unused for longest, past the few that are kept. */
function prune(): void {
	const cores = readdirSync(shelf).filter((name) => /^[0-9a-f]{32}$/.test(name))
	const byUse = cores.map((name) => ({ name, used: statSync(join(shelf, name)).mtimeMs })).sort((a, b) => b.used - a.used)
	for (const { name } of byUse.slice(keptCores)) rmSync(join(shelf, name), { recursive: true, force: true })
}

/** Puts a shelved core into target/core/, unless it lies there already, when a process may have it loaded. */
function place(shelved: string, key: string): void {
	if (existsSync(readyKey) && readFileSync(readyKey, 'utf8') === key) return
	try {
		// first, since the rest may fail half way, on a library a process has loaded
		rmSync(readyKey, { force: true })
		rmSync(ready, { recursive: true, force: true })
		cpSync(shelved, ready, { recursive: true })
		writeFileSync(readyKey, key)
	} catch (error) {
		fail(`target/core/ is in use, by a test or a server still running: ${error}`)
	}
}

/** Python loads its module from beside its sources, where an older one may be loaded and so not writable. */
function placeForPython(): void {
	const module = process.platform === 'win32' ? '_core.pyd' : '_core.abi3.so'
	const from = join(ready, 'python', module)
	const to = join(root, 'sdk', 'python', 'src', 'tinystore', module)
	if (!existsSync(to) || !readFileSync(from).equals(readFileSync(to))) copyFileSync(from, to)
}

if (process.env.CI !== undefined) fail('CI and a release build their own core, with tools/core.sh, and read no shelf')
mkdirSync(shelf, { recursive: true })
const key = keyOfSources()
const known = existsSync(join(shelf, key))
const shelved = known ? join(shelf, key) : build(key)
// a core's age on the shelf is counted from its last use
utimesSync(shelved, new Date(), new Date())
prune()
place(shelved, key)
if (process.argv[2] === 'python') placeForPython()
console.log(`core: ${key}, ${known ? 'from target/cores/, nothing compiled' : 'built'}, in target/core/`)
