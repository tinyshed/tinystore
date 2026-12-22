// Configs as docs/guides/config/README.md has them over the protocol, through each way a
// store is reached: a declaration in layers, each declaring again what came
// before, the rules of one value the core checks, live settings whose change
// every handle sees on one stream, secrets that print as ***, and the names,
// .env files and durations every language reads alike (testdata/config/env.json).

import { afterAll, beforeAll, describe, expect, test } from 'bun:test'
import { mkdtempSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { inspect } from 'node:util'

import { envName, explainOrigin } from '../src/config.ts'
import { parseDotenv } from '../src/dotenv.ts'
import {
	ConflictError,
	chosenBy,
	duration,
	entries,
	env,
	file,
	InvalidError,
	int,
	list,
	live,
	loadConfig,
	ms,
	oneOf,
	optional,
	required,
	Secret,
	type Store,
	secret,
	spelled,
} from '../src/index.ts'
import { caught, removed, until, ways } from './ways.ts'

const vectors = JSON.parse(
	readFileSync(
		join(import.meta.dirname, '..', '..', '..', 'testdata', 'config', 'env.json'),
		'utf8',
	),
) as {
	names: [string, string, string][]
	dotenv: { name: string; text: string; want?: Record<string, string>; refused?: number }[]
	spans: [string, number | null][]
}

describe('what every language reads alike', () => {
	test("a setting's variable is its prefix and its path in upper snake case", () => {
		for (const [prefix, path, want] of vectors.names) {
			expect(envName(prefix, path)).toBe(want)
		}
	})

	test('a .env file reads as the core reads one', () => {
		for (const { name, text, want, refused } of vectors.dotenv) {
			if (refused === undefined) {
				expect(parseDotenv(text), name).toEqual(want ?? {})
			} else {
				expect(() => parseDotenv(text), name).toThrow(`line ${refused}:`)
			}
		}
	})

	// ms and spelled come from the package's root, the parser the store's own calls use
	test('a duration reads and spells back as the core reads one', () => {
		for (const [text, want] of vectors.spans) {
			if (want === null) {
				expect(() => ms(text), text).toThrow(InvalidError)
			} else {
				expect(ms(text), text).toBe(want)
				expect(ms(spelled(want)), text).toBe(want)
			}
		}
		expect(spelled(5_400_000)).toBe('1h30m')
		expect(ms('60d')).toBe(5_184_000_000)
		for (const refused of [-1, Number.NaN, Number.POSITIVE_INFINITY]) {
			expect(() => ms(refused), String(refused)).toThrow(InvalidError)
		}
	})

	test('a secret prints as *** wherever it goes, and reveal gives it', () => {
		const url = new Secret('postgres://user:password@host')
		const shown = [
			String(url),
			`${url}`,
			JSON.stringify({ url }),
			inspect({ url }),
			JSON.stringify({ ...url }),
		]
		for (const text of shown) {
			expect(text).not.toContain('password')
		}
		expect(url.reveal()).toBe('postgres://user:password@host')
	})

	test('a mark that means nothing is refused where it is written', () => {
		// @ts-expect-error a secret is never live
		expect(() => live(secret(String))).toThrow('a secret is never live')
		// @ts-expect-error a secret is required already
		expect(() => required(secret(String))).toThrow('a secret is required already')
		// @ts-expect-error a group is no setting
		expect(() => live({ rps: 1 })).toThrow('a mark goes on a setting, not on a group')
		expect(() => list(live(1) as never)).toThrow("a list's items are neither live nor secret")
		// @ts-expect-error a live setting marks live outermost
		expect(() => optional(live(1))).toThrow('live is the outermost mark: live(optional(…))')
		expect(() => optional(int(8080))).toThrow('optional takes String, Number, Boolean')
		expect(() => optional(secret(''))).toThrow('optional takes String, Number, Boolean')
	})

	test('an origin of a kind from a newer server keeps its kind, which is also its text', () => {
		const origin = explainOrigin({ kind: 'rule' })
		expect<object>(origin).toEqual({ kind: 'rule' })
		expect(String(origin)).toBe('rule')
	})
})

for (const way of ways) {
	describe.skipIf(!way.ready)(`configs through ${way.name}`, () => {
		let dir: string
		let store: Store

		beforeAll(async () => {
			dir = mkdtempSync(join(tmpdir(), 'tinystore-config-'))
			store = await way.open(dir)
		})

		afterAll(async () => {
			await store.close()
			await way.leave(dir)
			await removed(dir)
		})

		const declaration = () => ({
			port: int(8080, { min: 1, max: 65535 }),
			level: oneOf('info', ['debug', 'warn', 'error']),
			timeout: duration('30s'),
			origins: ['localhost'],
			db: { url: secret(String), pool: 10 },
			limits: { rps: live(int(100, { min: 0 })), burst: live(10) },
		})

		test('a config is its declaration, then each layer in the order written', async () => {
			const yaml = join(dir, 'app.yaml')
			writeFileSync(yaml, 'port: 8000\nlimits:\n  rps: 50\n')
			const config = await store.config('ordered', [
				declaration(),
				{ level: 'debug' as const },
				file(yaml),
				env('APP', { from: { APP_PORT: '9000', APP_DB_URL: 'postgres://local' } }),
			])
			const port: number = config.value.port
			expect([port, config.value.limits.rps, config.value.level]).toEqual([9000, 50, 'debug'])
			expect(config.value.timeout).toBe('30s')
			const lines = Object.fromEntries(config.explain().map(line => [line.path, line]))
			// given is not enumerable: the line equals its four columns, as console.table shows them
			expect<object | undefined>(lines.port).toEqual({
				path: 'port',
				value: '9000',
				from: 'APP_PORT',
				over: `8000 from ${yaml}, 8080 from the declaration`,
			})
			expect(lines.level?.from).toBe('layer 2')
			expect(lines['db.url']?.value).toBe('***')
		})

		// contract: CFG-11, CFG-06
		test('an entry takes each field from the layers, and a variable one field of an entry a layer made', async () => {
			const toml = join(dir, 'dashbin.toml')
			writeFileSync(toml, '[instance.aimee.settings]\nhost = "127.0.0.1"\nport = 15432\n')
			const secretFile = join(dir, 'pg')
			writeFileSync(secretFile, 'of-a-file\n')
			const site = {
				plugin: 'postgres',
				settings: {
					host: 'localhost',
					port: int(5432),
					password: secret(String),
					timeout: duration('30s'),
				},
			}
			const config = await store.config('dashbin', [
				{ instance: entries(site, { default: { local: { settings: { password: 'dev-only' } } } }) },
				file(toml),
				{ instance: { kazan: { settings: { host: '10.0.0.9' } } } },
				env('APP', {
					from: {
						APP_INSTANCE_AIMEE_SETTINGS_PASSWORD: 'of-a-variable',
						APP_INSTANCE_KAZAN_SETTINGS_PASSWORD_FILE: secretFile,
						APP_INSTANCE: '{"aimee":{"settings":{"port":6432}}}',
					},
				}),
			])
			const aimee = config.value.instance.aimee
			const shown = [
				aimee?.plugin,
				aimee?.settings.host,
				aimee?.settings.port,
				aimee?.settings.timeout,
			]
			expect(shown).toEqual(['postgres', '127.0.0.1', 6432, '30s'])
			expect(aimee?.settings.password.reveal()).toBe('of-a-variable')
			expect(config.value.instance.kazan?.settings.password.reveal()).toBe('of-a-file')
			expect(config.value.instance.local?.settings.password.reveal()).toBe('dev-only')
			expect(JSON.stringify(config.value)).not.toContain('of-a-variable')
			const lines = Object.fromEntries(config.explain().map(line => [line.path, line]))
			expect(lines['instance.aimee.settings.password']?.value).toBe('***')
			expect(lines['instance.aimee.settings.port']?.from).toBe('APP_INSTANCE')
			expect(lines['instance.aimee.settings.port']?.over).toBe(
				`15432 from ${toml}, 5432 from the declaration`,
			)
			expect(lines['instance.kazan.settings.host']?.from).toBe('layer 3')
			expect(JSON.stringify(config.explain())).not.toContain('of-a-file')

			const refused = await caught(
				store.config('dashbin-live', [{ instance: entries({ size: live(1) }) }]),
			)
			expect(refused).toBeInstanceOf(InvalidError)
			expect(String(refused)).toContain("instance.*.size: an entry's field is not live")
			expect(() => required(entries(site) as never)).toThrow('entries take no mark')
		})

		// contract: CFG-14, CFG-13, CFG-06
		test("an entry's settings are read, checked, masked and named by the group its plugin chooses", async () => {
			const plugins = {
				postgres: {
					host: 'localhost',
					port: int(5432, { min: 1, max: 65535 }),
					database: required(String),
					password: secret(String),
				},
				mysql: { host: 'localhost', port: int(3306), password: secret(String) },
				stripe: { key: secret(String) },
			}
			const declared = {
				instance: entries({ plugin: required(String), settings: chosenBy('plugin', plugins) }),
			}
			const aimee = (settings: string) =>
				`[instance.aimee]\nplugin = "postgres"\n[instance.aimee.settings]\n${settings}\n`
			const misspelt = join(dir, 'misspelt.toml')
			writeFileSync(misspelt, aimee('hots = "127.0.0.1"\ndatabase = "aimee"\npassword = "s3cret"'))
			const hots = await caught(store.config('plugins', [declared, file(misspelt)]))
			expect(hots).toBeInstanceOf(InvalidError)
			expect(String(hots)).toContain(
				'instance.aimee.settings.hots: no such setting; did you mean instance.aimee.settings.host?',
			)

			const toml = join(dir, 'plugins.toml')
			writeFileSync(toml, aimee('host = "127.0.0.1"\ndatabase = "aimee"\npassword = "s3cret"'))
			const config = await store.config('plugins', [
				declared,
				file(toml),
				env('DASHBIN', { from: { DASHBIN_INSTANCE_AIMEE_SETTINGS_PORT: '15432' } }),
			])
			const settings = config.value.instance.aimee?.settings as Record<string, unknown> | undefined
			expect([settings?.host, settings?.port, settings?.database]).toEqual([
				'127.0.0.1',
				15432,
				'aimee',
			])
			expect(settings?.password).toBeInstanceOf(Secret)
			const lines = Object.fromEntries(config.explain().map(line => [line.path, line]))
			expect(lines['instance.aimee.settings.password']?.value).toBe('***')
			expect(lines['instance.aimee.settings.port']?.from).toBe(
				'DASHBIN_INSTANCE_AIMEE_SETTINGS_PORT',
			)
			expect(JSON.stringify(config.explain())).not.toContain('s3cret')
			const defaulted = await store.config('plugins-default', [declared, file(toml)])
			const port = (defaulted.value.instance.aimee?.settings as { port?: number } | undefined)?.port
			expect(port).toBe(5432)

			const typo = await caught(
				store.config('plugins', [
					declared,
					file(toml),
					env('DASHBIN', { from: { DASHBIN_INSTANCE_AIMEE_PLUGIN: 'postgress' } }),
				]),
			)
			expect(String(typo)).toContain(
				'DASHBIN_INSTANCE_AIMEE_PLUGIN: "postgress" is not one of mysql, postgres, stripe; did you mean postgres?',
			)

			const switched = await store.config('plugins-switched', [
				declared,
				file(toml),
				env('DASHBIN', {
					from: {
						DASHBIN_INSTANCE_AIMEE_PLUGIN: 'mysql',
						DASHBIN_INSTANCE_AIMEE_SETTINGS_PASSWORD: 'p',
					},
				}),
			])
			const mysql = switched.value.instance.aimee?.settings as Record<string, unknown> | undefined
			expect([mysql?.host, mysql?.port, mysql?.database]).toEqual(['localhost', 3306, undefined])
			expect(switched.explain().notes).toEqual([
				`instance.aimee.settings: what ${toml} gave as postgres is dropped: instance.aimee.plugin is mysql, from DASHBIN_INSTANCE_AIMEE_PLUGIN`,
			])
			expect(() => required(chosenBy('plugin', plugins) as never)).toThrow(
				'a chosen group takes no mark',
			)
		})

		// contract: CFG-09, CFG-06
		test('explain gives every value a setting was given, newest first, with where each came from', async () => {
			const yaml = join(dir, 'given.yaml')
			writeFileSync(yaml, 'port: 8000\n')
			const dotenv = join(dir, 'given.env')
			writeFileSync(dotenv, 'APP_TIMEOUT=1m\n')
			const secretFile = join(dir, 'db-url')
			writeFileSync(secretFile, 'postgres://user:password@host\n')
			const config = await store.config('given', [
				declaration(),
				{ level: 'debug' as const },
				file(yaml),
				env('APP', { files: [dotenv], from: { APP_PORT: '9000', APP_DB_URL_FILE: secretFile } }),
			])
			const before = Date.now()
			await config.update({ limits: { rps: 200 } })
			const lines = Object.fromEntries(config.explain().map(line => [line.path, line]))
			expect(lines.port?.given).toEqual([
				{ value: '9000', from: { kind: 'env', variable: 'APP_PORT' } },
				{ value: '8000', from: { kind: 'file', path: yaml } },
				{ value: '8080', from: { kind: 'declaration' } },
			])
			expect(lines.level?.given).toEqual([
				{ value: '"debug"', from: { kind: 'layer', place: 2 } },
				{ value: '"info"', from: { kind: 'declaration' } },
			])
			expect(lines.timeout?.given).toEqual([
				{ value: '1m', from: { kind: 'env', variable: 'APP_TIMEOUT', dotenv } },
				{ value: '30s', from: { kind: 'declaration' } },
			])
			expect(lines['db.url']?.given).toEqual([
				{ value: '***', from: { kind: 'env', variable: 'APP_DB_URL_FILE', file: secretFile } },
			])
			const [change, declared] = lines['limits.rps']?.given ?? []
			expect(change?.from).toEqual({
				kind: 'change',
				version: config.version,
				at: expect.any(Date),
			})
			const at = change?.from.kind === 'change' ? change.from.at.getTime() : 0
			expect(at).toBeGreaterThanOrEqual(before - 1000)
			expect(at).toBeLessThanOrEqual(Date.now() + 1000)
			expect(declared).toEqual({ value: '100', from: { kind: 'declaration' } })
			for (const line of config.explain()) {
				const [own, ...over] = line.given
				expect([own?.value, String(own?.from)]).toEqual([line.value, line.from])
				expect(over.map(each => `${each.value} from ${each.from}`).join(', ')).toBe(line.over)
			}
			// console.table shows the four columns it showed before, and JSON keeps given
			expect(Object.keys(lines.port ?? {})).toEqual(['path', 'value', 'from', 'over'])
			expect(JSON.parse(JSON.stringify(lines.port)).given[0]).toEqual({
				value: '9000',
				from: { kind: 'env', variable: 'APP_PORT' },
			})
			expect(JSON.stringify(config.explain())).not.toContain('password')
		})

		test('a rule of one value is the core’s, and a refusal names the layer that gave it', async () => {
			const opening = (from: Record<string, string>) =>
				store.config('rules', [declaration(), env('APP', { from: { APP_DB_URL: 'u', ...from } })])
			const err = await caught(opening({ APP_PORT: '70000', APP_LEVEL: 'verbose' }))
			expect(err).toBeInstanceOf(InvalidError)
			expect((err as Error).message).toContain('APP_PORT: 70000 is above 65535')
			expect((err as Error).message).toContain(
				'APP_LEVEL: "verbose" is not one of info, debug, warn, error',
			)
			const config = await opening({ APP_TIMEOUT: '1m30s', APP_ORIGINS: 'a.com, b.com' })
			expect(config.value.timeout).toBe('1m30s')
			expect(config.value.origins).toEqual(['a.com', 'b.com'])
		})

		test('a required setting is given by a layer, or the config does not open, naming what would', async () => {
			const opening = (from: Record<string, string>) =>
				store.config('required', [
					{ region: required(String), workers: required(int({ min: 1 })), token: secret(String) },
					env('APP', { from }),
				])
			const err = await caught(opening({ APP_REGION: '' }))
			expect(err).toBeInstanceOf(InvalidError)
			expect((err as Error).message).toContain('region is required: set APP_REGION')
			expect((err as Error).message).toContain('token is required: set APP_TOKEN')
			const config = await opening({ APP_REGION: 'eu', APP_WORKERS: '4', APP_TOKEN: 't' })
			const token: Secret = config.value.token
			expect([config.value.region, config.value.workers, token.reveal()]).toEqual(['eu', 4, 't'])
		})

		// contract: CFG-15, CFG-06
		test('a setting with no value is null until a layer gives it, a secret too, and explain says unset', async () => {
			// a database on trust or peer auth, which takes no password
			const toml = join(dir, 'trusted.toml')
			writeFileSync(toml, '[db]\nhost = "db"\n')
			const declared = () => ({
				db: { host: 'localhost', password: optional(secret(String)) },
				port: optional(int({ min: 1 })),
				region: optional(String),
			})
			const config = await store.config('trusted', [
				declared(),
				file(toml),
				env('APP', { from: {} }),
			])
			const password: Secret | null = config.value.db.password
			const region: string | null = config.value.region
			expect([password, config.value.port, region]).toEqual([null, null, null])
			const lines = Object.fromEntries(config.explain().map(line => [line.path, line]))
			expect([lines['db.password']?.value, lines['db.password']?.from]).toEqual([
				'unset',
				'the declaration',
			])

			writeFileSync(toml, '[db]\npassword = "s3cret"\n')
			const given = await store.config('trusted-given', [
				declared(),
				file(toml),
				env('APP', { from: { APP_PORT: '5432', APP_REGION: '12345' } }),
			])
			expect(given.value.db.password?.reveal()).toBe('s3cret')
			expect([given.value.port, given.value.region]).toEqual([5432, '12345'])
			expect(JSON.stringify(given.explain())).not.toContain('s3cret')
			const refused = await caught(
				store.config('trusted-refused', [declared(), env('APP', { from: { APP_PORT: '0' } })]),
			)
			expect((refused as Error).message).toContain('APP_PORT: 0 is below 1')
		})

		// contract: CFG-16, CFG-06
		test('a file that refuses secrets names the variable that gives one, and never the secret', async () => {
			const toml = join(dir, 'committed.toml')
			writeFileSync(toml, '[db]\nhost = "db"\npassword = "s3cret"\n')
			const opening = (from: Record<string, string>) =>
				store.config('committed', [
					{ db: { host: 'localhost', password: secret(String) } },
					file(toml, { secrets: false }),
					env('APP', { from }),
				])
			const refused = ((await caught(opening({}))) as Error).message
			expect(refused).toContain(
				`${toml}: db.password: a secret is not read from ${toml}; set APP_DB_PASSWORD or APP_DB_PASSWORD_FILE`,
			)
			expect(refused).not.toContain('s3cret')
			writeFileSync(toml, '[db]\nhost = "db"\n')
			const missing = ((await caught(opening({}))) as Error).message
			expect(missing).toContain(
				'db.password is required: set APP_DB_PASSWORD or APP_DB_PASSWORD_FILE',
			)
			expect(missing).not.toContain('db.password in')
			const config = await opening({ APP_DB_PASSWORD: 's3cret' })
			expect([config.value.db.host, config.value.db.password.reveal()]).toEqual(['db', 's3cret'])
		})

		test('a file absent is refused unless optional, and a key no setting has is named', async () => {
			const missing = join(dir, 'missing.toml')
			const opening = (layers: Parameters<typeof file>[]) =>
				store.config('files', [
					{ port: 8080 },
					...layers.map(([path, options]) => file(path, options)),
				])
			expect(((await caught(opening([[missing]]))) as Error).message).toContain('no such file')
			const config = await opening([[missing, { optional: true }]])
			expect(config.explain().notes).toEqual([`${missing}: absent`])
			const json = join(dir, 'app.jsonc')
			writeFileSync(json, '{\n  // a comment\n  "prot": 1,\n}\n')
			expect(((await caught(opening([[json]]))) as Error).message).toContain(
				'prot: no such setting',
			)
		})

		test('a live setting changes for every handle, and reset gives the layers back', async () => {
			const layers = [
				declaration(),
				env('APP', { from: { APP_DB_URL: 'u', APP_LIMITS_RPS: '1000' } }),
			] as const
			const config = await store.config('live', layers)
			expect(await store.config('live', layers)).toBe(config)
			const other = await store.config('live', [
				{ limits: { rps: live(1), burst: live(1) } },
				env('APP', { from: {} }),
			])
			await config.update({ limits: { rps: 200 } })
			expect(config.value.limits.rps).toBe(200)
			const rps = config.explain().find(line => line.path === 'limits.rps')
			expect(rps?.from.startsWith('a change, version ')).toBe(true)
			expect(rps?.over).toBe('1000 from APP_LIMITS_RPS, 100 from the declaration')
			await until(() => other.value.limits.rps === 200)
			// @ts-expect-error port is not live
			const refused = await caught(config.update({ port: 1 }))
			expect((refused as Error).message).toContain('port is not live')
			await config.reset('limits.rps')
			expect(config.value.limits.rps).toBe(1000)
			await until(() => other.value.limits.rps === 1)
		})

		test('ifVersion refuses a change made since, and two changes of different settings both stay', async () => {
			const first = await store.config('versions', [{ a: live(1), b: live(2) }])
			const second = await store.config('versions', [{ a: live(1), b: live(2), c: 3 }])
			const shown = first.version
			await first.update({ a: 10 })
			await second.update({ b: 20 })
			await until(() => first.value.b === 20 && second.value.a === 10)
			const err = await caught(first.update({ a: 30 }, { ifVersion: shown }))
			expect(err).toBeInstanceOf(ConflictError)
			await first.update({ a: 40 }, { ifVersion: first.version })
			expect(first.value.a).toBe(40)
		})

		test('every watcher of a config is called now, then once for each change, until it stops', async () => {
			const config = await store.config('watched', [{ rps: live(100) }])
			const seen: [number, number | undefined][][] = [[], [], []]
			const stops = seen.map(calls =>
				config.watch((next, previous) => calls.push([next.rps, previous?.rps])),
			)
			await config.update({ rps: 200 })
			for (const calls of seen) {
				expect(calls).toEqual([
					[100, undefined],
					[200, 100],
				])
			}
			stops[0]?.()
			await config.update({ rps: 300 })
			expect(seen[0]).toHaveLength(2)
			expect(seen[1]).toHaveLength(3)
		})

		test('validate refuses a value at open, and a change it refuses keeps nothing', async () => {
			const atMost = (most: number) => (value: { readonly rps: number }) => {
				if (value.rps > most) {
					throw new Error(`rps past ${most}`)
				}
			}
			const refused = await caught(
				store.config('validated', [{ rps: live(5000) }], { validate: atMost(1000) }),
			)
			expect((refused as Error).message).toContain('rps past 1000')
			const config = await store.config('validated', [{ rps: live(100) }], {
				validate: atMost(1000),
			})
			const err = await caught(config.update({ rps: 2000 }))
			expect(err).toBeInstanceOf(InvalidError)
			expect(config.value.rps).toBe(100)
			const schema = {
				'~standard': {
					version: 1 as const,
					vendor: 'test',
					validate: (value: unknown) =>
						(value as { rps: number }).rps === 7 ? { issues: [{ message: 'not 7' }] } : { value },
				},
			}
			const checked = await store.config('schema', [{ rps: live(1) }], { validate: schema })
			expect(((await caught(checked.update({ rps: 7 }))) as Error).message).toContain('not 7')
		})

		test("a store's logger takes its level from the config log, which a change sets and reset gives back", async () => {
			const written: string[] = []
			const to = { write: (text: string) => void written.push(text) }
			const from = { APP_LOG_LEVEL: 'warning' }
			const log = store.logger('logged', {
				level: 'debug',
				console: 'json',
				to,
				env: env('APP', { from }),
			})
			const printed = (message: string) => written.some(line => line.includes(`"msg":"${message}"`))
			let probes = 0
			const probed = () => {
				probes++
				log.debug(`probe ${probes}`)
				return printed(`probe ${probes}`)
			}
			expect(probed()).toBe(false)
			const settings = await store.config('log', [{ level: live('info') }])
			await settings.update({ level: 'debug' })
			await until(probed)
			expect(printed(`probe ${probes}`)).toBe(true)
			const refused = await caught(settings.update({ level: 'verbose' }))
			expect(refused).toBeInstanceOf(InvalidError)
			expect((refused as Error).message).toContain(
				'"verbose" is not one of debug, trace, info, warn, error',
			)
			await settings.reset('level')
			await until(() => !probed())
			expect(printed(`probe ${probes}`)).toBe(false)
			log.warn('warned')
			expect(printed('warned')).toBe(true)
		})

		test('a list checks each item, and a list of groups fills its items’ defaults', async () => {
			const config = await store.config('lists', [
				{
					hosts: list(String, { default: ['localhost'], max: 2 }),
					upstreams: list({ host: required(String), port: int(80) }),
				},
				env('APP', { from: { APP_UPSTREAMS: '[{"host":"a.com"}]' } }),
			])
			expect(config.value.upstreams).toEqual([{ host: 'a.com', port: 80 }])
			const err = await caught(
				store.config('lists', [
					{ hosts: list(String, { max: 2 }) },
					env('APP', { from: { APP_HOSTS: 'a,b,c' } }),
				]),
			)
			expect((err as Error).message).toContain('APP_HOSTS: 3 items is above 2 items')
		})

		test('a store closed as its config begins to follow lets go of what served it at once', async () => {
			const own = mkdtempSync(join(tmpdir(), 'tinystore-config-close-'))
			const closing = await way.open(own)
			await closing.config('app', [{ port: 3000 }])
			const started = Date.now()
			await closing.close()
			await way.leave(own)
			expect(Date.now() - started).toBeLessThan(3000)
			await removed(own)
		})
	})
}

// contract: CFG-10
describe.skipIf(!ways.some(way => way.name === 'the core in this process' && way.ready))(
	'settings loaded with no store',
	() => {
		const settings = { redis: { url: secret('') }, concurrency: int(4), host: 'localhost' }

		test('read the same layers and rules, and write nothing', async () => {
			const cwd = readdirSync('.').sort()
			const from = { WORKER_CONCURRENCY: '8', WORKER_REDIS_URL: 'redis://a:b@c' }
			const config = await loadConfig('worker', [settings, { host: 'a' }, env('WORKER', { from })])
			expect([config.value.concurrency, config.value.host]).toEqual([8, 'a'])
			expect(config.value.redis.url.reveal()).toBe('redis://a:b@c')
			expect(config.explain().find(line => line.path === 'concurrency')?.from).toBe(
				'WORKER_CONCURRENCY',
			)
			expect(String(JSON.stringify(config))).not.toContain('redis://')
			expect(readdirSync('.').sort()).toEqual(cwd)
		})

		test('refuse a live setting, a value that does not read and what validate refuses', async () => {
			const refused = async (loading: Promise<unknown>) => {
				const err = await caught(loading)
				expect(err).toBeInstanceOf(InvalidError)
				return (err as Error).message
			}
			expect(await refused(loadConfig('worker', [{ rps: live(5) }]))).toContain('rps is live')
			const eighty = env('', { from: { CONCURRENCY: 'eighty' } })
			expect(await refused(loadConfig('worker', [settings, eighty]))).toContain(
				'CONCURRENCY: "eighty"',
			)
			const validate = () => {
				throw new Error('no redis')
			}
			expect(await refused(loadConfig('worker', [settings], { validate }))).toContain('no redis')
		})

		// contract: CFG-17
		test('read a variable set to nothing as absent, and refuse an unknown one, when told', async () => {
			const from = { PORT: '', HOST: '', TOKEN_FILE: '' }
			const declared = { port: 8080, host: 'localhost', token: secret('') }
			const config = await loadConfig('app', [declared, env('', { from, empty: 'unset' })])
			expect([config.value.port, config.value.host]).toEqual([8080, 'localhost'])
			expect(config.explain().notes).toContain('PORT: set to nothing, read as absent')
			const unknown = env('APP', { from: { APP_PROT: '1' }, unknown: 'refuse' })
			const err = await caught(loadConfig('app', [declared, unknown]))
			expect((err as Error).message).toContain(
				'APP_PROT: a variable with the prefix that names no setting',
			)
		})

		test('note a name a letter from an unset setting with no prefix, and an entry no layer made', async () => {
			const declared = { port: 8080, clients: entries({ token: secret(String) }) }
			const from = { PROT: '9000', PATH: '/bin', CLIENTS_SHOP_TOKEN: 's3cret' }
			const { notes } = (await loadConfig('app', [declared, env('', { from })])).explain()
			expect(notes).toEqual([
				'CLIENTS_SHOP_TOKEN: a variable that names no setting: no layer made the entry SHOP; ' +
					'give it in a file, or in CLIENTS as JSON',
				'PROT: a variable that names no setting; did you mean PORT?',
			])
		})
	},
)
