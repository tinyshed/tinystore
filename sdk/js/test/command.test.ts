// The tinystore command this package installs, bin/tinystore.js, run as bunx
// and npx run it: under Bun, and under Node where Node is installed.

import { expect, test } from 'bun:test'
import { spawnSync } from 'node:child_process'
import { join } from 'node:path'

const binary = process.env.TINYSTORE_BIN
const served = binary !== undefined && binary !== 'unused'

const command = join(import.meta.dirname, '..', 'bin', 'tinystore.js')
const node = spawnSync('node', ['--version']).status === 0 ? ['node'] : []
/** The runtime these tests run in, and Node beside it. */
const runtimes = [process.execPath, ...node]

function run(
	runtime: string,
	args: string[],
	env: Record<string, string | undefined> = process.env,
) {
	const ran = spawnSync(runtime, [command, ...args], { env, encoding: 'utf8' })
	return { code: ran.status, stdout: ran.stdout, stderr: ran.stderr }
}

test.skipIf(!served)(
	'the tinystore command runs the binary, with its output and its exit code',
	() => {
		for (const runtime of runtimes) {
			const version = run(runtime, ['version'])
			expect(version.code, `${runtime}: ${version.stderr}`).toBe(0)
			expect(version.stdout).toStartWith('tinystore ')

			const unknown = run(runtime, ['nothing'])
			expect(unknown.code).toBe(2)
			expect(unknown.stderr).toContain('no command nothing')
		}
	},
)

test('the tinystore command without its platform package says so', () => {
	const none = run(process.execPath, ['version'], { ...process.env, TINYSTORE_BIN: '' })
	expect(none.code).toBe(1)
	expect(none.stderr).toContain(`@tinyshed/tinystore-${process.platform}-${process.arch}`)
	expect(none.stderr).toContain('was not installed')
})
