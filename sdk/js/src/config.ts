// A program's settings as one typed value, as docs/guides/config/README.md has it: a
// declaration, then objects, files and the environment in the order the
// program writes them, each declaring again what came before, and the live
// settings' changes, which the store keeps and every process sees. The core
// reads the layers, checks the rules and keeps the changes. This module
// spells the declaration as data, reads the program's own files and
// variables, which belong to it and not to the server, and follows the config
// on one stream that every handle and watcher of it in the process shares.

import { readFile } from 'node:fs/promises'

import type { Connection, Idempotence, Link } from './connection.ts'
import { CancelledError, ConflictError, InvalidError, UnavailableError } from './errors.ts'
import { unsent } from './handles.ts'
import { checkOptions, named } from './options.ts'
import { Race } from './race.ts'
import { check, isSchema, type StandardSchemaV1 } from './schema.ts'
import { ConnectionLostError, type Stream } from './session.ts'
import { type DurationText, ms, spelled } from './time.ts'
import type { Read } from './wire/codec.ts'
import {
	type ConfigLine,
	ConfigOpen,
	type ConfigOrigin,
	ConfigReset,
	ConfigUpdate,
	ConfigValue,
	Handle,
	methods,
} from './wire/protocol.ts'

// what marks a setting and a layer: text keys, so that a program's own keys
// never are one and the types say them in a published declaration
const mark = '~setting'
const layerMark = '~layer'

// The declaration as the core reads it: docs/guides/config/README.md, and
// crates/tinystore/src/config/data.rs, which reads this JSON.
type Kind =
	| 'text'
	| 'integer'
	| 'number'
	| 'boolean'
	| 'duration'
	| 'object'
	| 'any'
	| { list: Item }
type Item = ({ kind: Kind } & Rules) | { group: Group }
type Group = Record<string, Node>
type Node = Described | { group: Group }

interface Rules {
	min?: number
	max?: number
	oneOf?: string[]
}

interface Described extends Rules {
	kind: Kind
	default?: unknown
	required?: boolean
	live?: boolean
	secret?: boolean
	/** of a map of entries, each entry's group; its kind is 'object', as an older release reads it */
	entries?: Group
	/** of a chosen group, the key of the setting beside it whose value names its group */
	chosenBy?: string
	/** of a chosen group, each group by the name its chooser gives it; its kind is 'object' too */
	groups?: Record<string, Group>
}

/**
 * A setting its declaration says more of than a default would: its rules, a
 * secret, one a layer must give, or one that may change while the program
 * runs. `V` is what the program reads it as, `Live` whether it may change,
 * and `Given` whether it has a default or is required, as a declaration needs.
 */
export interface Setting<
	V,
	Live extends boolean = false,
	Given extends boolean = true,
	IsSecret extends boolean = false,
> {
	readonly [mark]: Described
	/** what the program reads it as; nothing at run time */
	readonly '~value'?: V
	readonly '~live'?: Live
	readonly '~given'?: Given
	readonly '~secret'?: IsSecret
}

/**
 * A map of named entries, as `entries` declares one: each entry the group
 * `G`, read as its settings are.
 */
export interface Entries<G> extends Setting<Readonly<Record<string, Value<G>>>> {
	/** what an object in code gives each entry; nothing at run time */
	readonly '~entries': G
}

/**
 * A group whose settings are those of one of `G`, the one a text setting
 * beside it names, as `chosenBy` declares one: each of `G`'s groups read as
 * its settings are.
 */
export interface Chosen<G> extends Setting<Value<G[keyof G]>> {
	/** what an object in code gives the group; nothing at run time */
	readonly '~chosen': G
}

/** A setting's text that prints as *** wherever it goes; `reveal` gives it. */
export class Secret {
	readonly #text: string

	constructor(text: string) {
		this.#text = text
	}

	/** The secret's text, where the program hands it to what needs it. */
	reveal(): string {
		return this.#text
	}

	toString(): string {
		return '***'
	}

	toJSON(): string {
		return '***'
	}

	[Symbol.for('nodejs.util.inspect.custom')](): string {
		return '***'
	}
}

/** What a program reads of a declaration: a setting as its value, a group as its settings. */
export type Value<D> =
	D extends Setting<infer V, boolean, boolean, boolean>
		? V
		: D extends string
			? string
			: D extends number
				? number
				: D extends boolean
					? boolean
					: D extends null
						? null
						: D extends readonly (infer I)[]
							? readonly Value<I>[]
							: D extends object
								? { readonly [K in keyof D]: Value<D[K]> }
								: never

type LiveIn<D> =
	D extends Setting<unknown, infer L, boolean, boolean>
		? L
		: D extends readonly unknown[]
			? false
			: D extends object
				? true extends { [K in keyof D]: LiveIn<D[K]> }[keyof D]
					? true
					: false
				: false

/** The live settings a change may name, each as the program reads it, at any depth. */
export type Changes<D> = {
	readonly [K in keyof D as LiveIn<D[K]> extends true ? K : never]?: D[K] extends Setting<
		infer V,
		true,
		boolean,
		boolean
	>
		? V
		: Changes<D[K]>
}

/** An object in code over the declaration: any of its settings, at any depth, a secret as text. */
export type Overlay<D> = {
	readonly [K in keyof D]?: D[K] extends Entries<infer G>
		? Readonly<Record<string, Overlay<G>>>
		: D[K] extends Chosen<infer G>
			? Overlay<G[keyof G]>
			: D[K] extends Setting<infer V, boolean, boolean, boolean>
				? V extends Secret
					? string
					: V
				: D[K] extends readonly unknown[]
					? Value<D[K]>
					: D[K] extends object
						? Overlay<D[K]>
						: Value<D[K]>
}

/** A file a config reads: TOML, YAML or JSON by its extension. */
export interface FileLayer {
	readonly [layerMark]: 'file'
	readonly path: string
	readonly optional: boolean
	readonly secrets: boolean
}

/** The environment a config reads. */
export interface EnvLayer {
	readonly [layerMark]: 'env'
	readonly prefix: string
	/** a setting's own variable, by its path */
	readonly vars: Readonly<Record<string, string>>
	readonly files: readonly string[]
	readonly from: Readonly<Record<string, string | undefined>> | undefined
	readonly empty: 'unset' | undefined
	readonly unknown: 'refuse' | undefined
}

/** A layer of a config's list: an object in code, a file, the environment, or nothing. */
export type Layer<D> = FileLayer | EnvLayer | Overlay<D> | false | null | undefined

export interface FileOptions {
	/** a file that may be absent: then it declares nothing, and explain says so */
	optional?: boolean | undefined
	/**
	 * false refuses a secret the file gives, for a file committed beside the
	 * code: its secrets come from the environment, and the error names the
	 * variable and its _FILE that give one, never the file
	 */
	secrets?: boolean | undefined
}

const fileNames = named<FileOptions>({ optional: true, secrets: true })

/** Settings' own variables by their paths: `{ port: 'PORT', db: { url: 'DATABASE_URL' } }`. */
export interface Vars {
	readonly [key: string]: string | Vars
}

export interface EnvOptions {
	/** the variable a setting reads instead of its prefixed one: `{ port: 'PORT' }` */
	vars?: Vars | undefined
	/** `.env` files to read; a variable of the process wins over theirs. Bun loads `.env` itself. */
	files?: readonly string[] | undefined
	/** variables to read instead of `process.env`, for tests; `files` are still read */
	from?: Readonly<Record<string, string | undefined>> | undefined
	/**
	 * what `PORT=` is, as docker compose's `${PORT:-}` passes a variable nobody
	 * set: `'unset'` reads it as if it were not there. When absent, it is the
	 * setting's text, `''`, which a number and a boolean refuse.
	 */
	empty?: 'unset' | undefined
	/**
	 * what a misspelt variable does: `'refuse'` keeps the config from opening.
	 * When absent, it is said once on stderr, and in the notes of `explain`.
	 */
	unknown?: 'refuse' | undefined
}

const envNames = named<EnvOptions>({
	vars: true,
	files: true,
	from: true,
	empty: true,
	unknown: true,
})

export interface ConfigOptions<V> {
	/**
	 * the program's own check of the whole value, at open and before a change
	 * is kept: a Standard Schema such as zod's or valibot's, or a function
	 * that throws
	 */
	validate?: StandardSchemaV1 | ((value: V) => unknown) | undefined
	/** refuses to open while a kept change no longer fits, rather than ignoring it and saying so */
	strict?: boolean | undefined
}

const configNames = named<ConfigOptions<unknown>>({ validate: true, strict: true })

export interface UpdateOptions {
	/** keeps the change only while the config is at this version, else ConflictError */
	ifVersion?: number | undefined
}

const updateNames = named<UpdateOptions>({ ifVersion: true })

/** A setting's line of explain. */
export interface ExplainLine {
	readonly path: string
	/** as JSON, a duration spelled, a secret as ***, unset for none */
	readonly value: string
	/** the layer that gave it: APP_PORT, app.yaml, layer 2, the declaration, a change */
	readonly from: string
	/** the values it went over, newest first */
	readonly over: string
	/**
	 * Every value the setting was given, newest first: its own, then the ones
	 * it went over. `from` is `String(given[0].from)`. It is empty from a
	 * server before 0.1.1. `console.table` and a spread leave it out, and JSON
	 * keeps it.
	 */
	readonly given: readonly ExplainGiven[]
}

/** A value a setting was given, and where it came from. */
export interface ExplainGiven {
	/** as JSON, a duration spelled, a secret as ***, unset for none */
	readonly value: string
	readonly from: ExplainOrigin
}

/**
 * Where a value came from: the declaration, a layer in the list by its place,
 * the declaration 1, a file, a variable, or a change. `String(origin)` is the
 * text a line's `from` says: `the declaration`, `layer 2`, `app.yaml`,
 * `APP_PORT in .env`, `a change, version 7, 2026-10-13 14:03:05 UTC`. A kind
 * from a newer server is kept as it was sent, and its text is the kind.
 */
export type ExplainOrigin =
	| { readonly kind: 'declaration' }
	| { readonly kind: 'layer'; readonly place: number }
	| { readonly kind: 'file'; readonly path: string }
	| {
			readonly kind: 'env'
			readonly variable: string
			/** the .env file that set the variable */
			readonly dotenv?: string
			/** the file a NAME_FILE variable named */
			readonly file?: string
	  }
	| { readonly kind: 'change'; readonly version: number; readonly at: Date }

/** Every setting's line, for console.table, and what was read and not used. */
export type Explained = readonly ExplainLine[] & { readonly notes: readonly string[] }

type Token = StringConstructor | NumberConstructor | BooleanConstructor
type Of<T> = T extends StringConstructor
	? string
	: T extends NumberConstructor
		? number
		: T extends BooleanConstructor
			? boolean
			: never
type Primitive = string | number | boolean
type Widened<V> = V extends string
	? string
	: V extends number
		? number
		: V extends boolean
			? boolean
			: V extends readonly (infer I)[]
				? Widened<I>[]
				: V

/** The bounds of a number: the smallest and the largest it may be. */
export interface Bounds {
	min?: number | undefined
	max?: number | undefined
}

/** The bounds of a duration, each a duration's text. */
export interface DurationBounds {
	min?: DurationText | undefined
	max?: DurationText | undefined
}

/** The entries a map of entries' declaration gives, each as an object in code gives one. */
export interface EntriesOptions<G> {
	default?: Readonly<Record<string, Overlay<G>>> | undefined
}

const entriesNames = named<EntriesOptions<unknown>>({ default: true })

/** A list's default and how many items it holds at least and at most. */
export interface ListOptions<V> extends Bounds {
	default?: readonly V[] | undefined
}

const listNames = named<ListOptions<unknown>>({ min: true, max: true, default: true })

function setting<V, L extends boolean = false, G extends boolean = true, S extends boolean = false>(
	described: Described,
): Setting<V, L, G, S> {
	return Object.freeze({ [mark]: described }) as unknown as Setting<V, L, G, S>
}

function describedOf(value: unknown): Described | undefined {
	return typeof value === 'object' && value !== null && mark in value
		? (value as { [mark]: Described })[mark]
		: undefined
}

function layerOf(value: unknown): string | undefined {
	return typeof value === 'object' && value !== null && layerMark in value
		? (value as { [layerMark]: string })[layerMark]
		: undefined
}

function kindOf(token: Token): Kind {
	return token === String ? 'text' : token === Number ? 'number' : 'boolean'
}

/** What `required` and `optional` mark: a type, `String`, or a rule. */
function ruleOf(given: Token | Setting<unknown, boolean, boolean, boolean>): Described | undefined {
	return typeof given === 'function' ? { kind: kindOf(given) } : describedOf(given)
}

function bounds(rules: Bounds | undefined): Rules {
	const out: Rules = {}
	if (rules?.min !== undefined) {
		out.min = rules.min
	}
	if (rules?.max !== undefined) {
		out.max = rules.max
	}
	return out
}

/**
 * A setting that prints as *** wherever it goes and that only a layer gives:
 * `secret(String)` must be given, `secret('')` has a default.
 */
export function secret(given: StringConstructor | string): Setting<Secret, false, true, true> {
	if (given === String) {
		return setting({ kind: 'text', secret: true, required: true })
	}
	if (typeof given !== 'string') {
		throw new InvalidError('a secret is text: secret(String), or secret with its default text')
	}
	return setting({ kind: 'text', secret: true, default: given })
}

/** A setting with no default: a layer must give it, or the config does not open. */
export function required<T extends Token>(type: T): Setting<Of<T>>
export function required<V>(rule: Setting<V, false, false>): Setting<V>
export function required(
	given: Token | Setting<unknown, boolean, boolean, boolean>,
): Setting<unknown> {
	const inner = ruleOf(given)
	if (inner === undefined) {
		throw new InvalidError('required takes String, Number, Boolean, or a rule without its default')
	}
	refuseEntries(inner)
	if (inner.secret === true) {
		throw new InvalidError('a secret is required already: secret(String)')
	}
	if (inner.live === true) {
		throw new InvalidError('live is the outermost mark: live(required(…))')
	}
	const { default: _default, ...rest } = inner
	return setting({ ...rest, required: true })
}

/**
 * A setting with no value until a layer gives one: `optional(String)` reads as
 * `string | null`, `optional(secret(String))` as `Secret | null`, and
 * `optional(int({ min: 1 }))` as `number | null`. explain says it is unset.
 */
export function optional<T extends Token>(type: T): Setting<Of<T> | null>
export function optional<V, S extends boolean>(
	rule: Setting<V, false, boolean, S>,
): Setting<V | null, false, true, S>
export function optional(
	given: Token | Setting<unknown, boolean, boolean, boolean>,
): Setting<unknown, false, true, boolean> {
	const inner = ruleOf(given)
	if (inner?.live === true) {
		throw new InvalidError('live is the outermost mark: live(optional(…))')
	}
	if (inner === undefined || inner.default !== undefined) {
		throw new InvalidError(
			'optional takes String, Number, Boolean, secret(String) or a rule without its default',
		)
	}
	refuseEntries(inner)
	const { required: _required, ...rest } = inner
	return setting({ ...rest, default: null })
}

/**
 * A setting that may change while the program runs: its change is kept in
 * the store, goes over every layer until it is reset, and reaches every
 * process. `live(100)`, `live(int(100, { min: 0 }))`, `live(required(String))`.
 */
export function live<V>(rule: Setting<V, false, true>): Setting<V, true>
export function live<const V extends Primitive | readonly Primitive[]>(
	value: V,
): Setting<Widened<V>, true>
export function live(given: unknown): Setting<unknown, true> {
	if (isPlainObject(given) && describedOf(given) === undefined && Object.keys(given).length > 0) {
		throw new InvalidError('a mark goes on a setting, not on a group: mark each of its settings')
	}
	const inner = describedOf(given) ?? declaredValue(given, 'live')
	refuseEntries(inner)
	if (inner.secret === true) {
		throw new InvalidError('a secret is never live')
	}
	if (inner.live === true) {
		throw new InvalidError('live twice')
	}
	return setting({ ...inner, live: true })
}

/** A whole number in its bounds: `int(8080, { min: 1, max: 65535 })`; `int({ min: 1 })` goes in required. */
export function int(rules?: Bounds): Setting<number, false, false>
export function int(fallback: number, rules?: Bounds): Setting<number>
export function int(first?: number | Bounds, rules?: Bounds): Setting<number, boolean, boolean> {
	if (typeof first === 'number') {
		return setting({ kind: 'integer', default: first, ...bounds(rules) })
	}
	return setting({ kind: 'integer', ...bounds(first) })
}

/**
 * One of a set of texts, its default first: `oneOf('info', ['debug', 'warn', 'error'])`
 * reads as 'info' | 'debug' | 'warn' | 'error'; `oneOf(['eu', 'us'])` goes in required.
 */
export function oneOf<const O extends readonly [string, ...string[]]>(
	values: O,
): Setting<O[number], false, false>
export function oneOf<const T extends string, const O extends readonly string[]>(
	fallback: T,
	others: O,
): Setting<T | O[number]>
export function oneOf(
	first: string | readonly string[],
	others: readonly string[] = [],
): Setting<string, boolean, boolean> {
	if (typeof first === 'string') {
		return setting({ kind: 'text', default: first, oneOf: [first, ...others] })
	}
	return setting({ kind: 'text', oneOf: [...first] })
}

/** A duration, read as one is written: `duration('30s')`, `duration({ max: '1h' })` in required. */
export function duration(rules?: DurationBounds): Setting<DurationText, false, false>
export function duration(fallback: DurationText, rules?: DurationBounds): Setting<DurationText>
export function duration(
	first?: DurationText | DurationBounds,
	rules?: DurationBounds,
): Setting<DurationText, boolean, boolean> {
	const [fallback, given] = typeof first === 'string' ? [first, rules] : [undefined, first]
	const described: Described = { kind: 'duration' }
	if (given?.min !== undefined) {
		described.min = ms(given.min)
	}
	if (given?.max !== undefined) {
		described.max = ms(given.max)
	}
	return setting(fallback === undefined ? described : { ...described, default: fallback })
}

/**
 * A list: of `String`, `Number` or `Boolean`, of a rule, or of groups, each
 * item checked; its `min` and `max` count its items. A list written as a
 * value, `['localhost']`, needs no `list`.
 */
export function list<T extends Token>(
	item: T,
	options?: ListOptions<Of<T>>,
): Setting<readonly Of<T>[]>
export function list<V>(
	item: Setting<V, false, boolean>,
	options?: ListOptions<V>,
): Setting<readonly V[]>
export function list<G extends object>(
	item: G,
	options?: ListOptions<Value<G>>,
): Setting<readonly Value<G>[]>
export function list(item: unknown, options: ListOptions<unknown> = {}): Setting<unknown> {
	checkOptions('list', options, listNames)
	return setting({
		kind: { list: itemOf(item) },
		default: options.default ?? [],
		...bounds(options),
	})
}

function itemOf(item: unknown): Item {
	if (item === String || item === Number || item === Boolean) {
		return { kind: kindOf(item as Token) }
	}
	const inner = describedOf(item)
	if (inner !== undefined) {
		refuseEntries(inner)
		if (inner.live === true || inner.secret === true) {
			throw new InvalidError("a list's items are neither live nor secret: the list is one setting")
		}
		const { kind, min, max, oneOf } = inner
		return { kind, ...bounds({ min, max }), ...(oneOf === undefined ? {} : { oneOf }) }
	}
	if (isPlainObject(item)) {
		return { group: declaredGroup(item, '[]') }
	}
	throw new InvalidError(`a list of ${String(item)}: of String, Number, Boolean, a rule or a group`)
}

/**
 * A map of named entries, each the group `item` declares, whose fields are
 * settings of their own, with their own marks: a file gives an entry field
 * by field, and `APP_INSTANCE_AIMEE_PASSWORD`, or its `_FILE`, one field of
 * the entry `aimee` that a layer before it made. A map written as a value,
 * `{}`, is one setting, given whole.
 */
export function entries<G extends object>(item: G, options: EntriesOptions<G> = {}): Entries<G> {
	checkOptions('entries', options, entriesNames)
	if (!isPlainObject(item) || describedOf(item) !== undefined || Object.keys(item).length === 0) {
		throw new InvalidError(
			'an entry is a group of settings: entries({ host: String, password: secret(String) })',
		)
	}
	const described = {
		kind: 'object' as const,
		default: options.default ?? {},
		entries: declaredGroup(item, '*'),
	}
	return setting(described) as unknown as Entries<G>
}

/**
 * A group whose settings are those of one of `groups`, the one the text
 * setting beside it, `by`, names: `settings: chosenBy('plugin', { postgres,
 * stripe })` reads an instance's settings as postgres's when its `plugin` is
 * 'postgres'. Its fields are settings of their own, with their own marks; a
 * field of a group not chosen is refused, and so is a `plugin` that names no
 * group. A layer after the one that chose a group may choose another: then
 * what the layers gave the first is dropped, and explain says so.
 */
export function chosenBy<const G extends Readonly<Record<string, object>>>(
	by: string,
	groups: G,
): Chosen<G> {
	const named = Object.entries(groups)
	if (typeof by !== 'string' || by === '' || !isPlainObject(groups) || named.length === 0) {
		throw new InvalidError(
			"a chosen group: chosenBy('plugin', { postgres: { host: String }, stripe: { key: secret(String) } })",
		)
	}
	const declared: Record<string, Group> = {}
	for (const [name, group] of named) {
		if (!isPlainObject(group) || describedOf(group) !== undefined) {
			throw new InvalidError(`chosenBy: ${name} is a group of settings, not a setting`)
		}
		declared[name] = declaredGroup(group, name)
	}
	const described = { kind: 'object' as const, default: {}, chosenBy: by, groups: declared }
	return setting(described) as unknown as Chosen<G>
}

/** A mark around a map of entries or a chosen group, which marks none of their settings. */
function refuseEntries(inner: Described): void {
	if (inner.entries !== undefined) {
		throw new InvalidError('entries take no mark: each of their fields carries its own')
	}
	if (inner.groups !== undefined) {
		throw new InvalidError('a chosen group takes no mark: each of its settings carries its own')
	}
}

/**
 * A file a config reads: TOML, YAML or JSON by its extension, a relative path
 * the program's. `file('dashbin.toml', { secrets: false })` refuses a secret it
 * gives.
 */
export function file(path: string, options: FileOptions = {}): FileLayer {
	checkOptions(`file ${JSON.stringify(path)}`, options, fileNames)
	return Object.freeze({
		[layerMark]: 'file' as const,
		path,
		optional: options.optional === true,
		secrets: options.secrets !== false,
	})
}

/**
 * Reads settings from environment variables: `env('APP')` reads
 * `APP_LIMITS_RPS` for `limits.rps`. An empty prefix reads the plain names:
 * `env('')` reads `LIMITS_RPS`.
 */
export function env(prefix: string, options: EnvOptions = {}): EnvLayer {
	checkOptions(`env ${JSON.stringify(prefix)}`, options, envNames)
	return Object.freeze({
		[layerMark]: 'env' as const,
		prefix,
		vars: flattened(options.vars ?? {}, ''),
		files: [...(options.files ?? [])],
		from: options.from,
		empty: options.empty,
		unknown: options.unknown,
	})
}

function flattened(vars: Vars, path: string): Record<string, string> {
	const out: Record<string, string> = {}
	for (const [key, value] of Object.entries(vars)) {
		const at = path === '' ? key : `${path}.${key}`
		if (typeof value === 'string') {
			out[at] = value
		} else {
			Object.assign(out, flattened(value, at))
		}
	}
	return out
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
	if (typeof value !== 'object' || value === null || Array.isArray(value)) {
		return false
	}
	const proto = Object.getPrototypeOf(value)
	return proto === Object.prototype || proto === null
}

function declaredGroup(value: Record<string, unknown>, path: string): Group {
	const group: Group = {}
	for (const [key, field] of Object.entries(value)) {
		group[key] = declaredNode(field, path === '' ? key : `${path}.${key}`)
	}
	return group
}

function declaredNode(value: unknown, path: string): Node {
	const described = describedOf(value)
	if (described !== undefined) {
		return described
	}
	if (isPlainObject(value) && Object.keys(value).length > 0) {
		return { group: declaredGroup(value, path) }
	}
	return declaredValue(value, path)
}

/** A setting a plain default declares: its kind is its default's. */
function declaredValue(value: unknown, path: string): Described {
	switch (typeof value) {
		case 'string':
			return { kind: 'text', default: value }
		case 'number':
			return { kind: 'number', default: value }
		case 'boolean':
			return { kind: 'boolean', default: value }
		case 'function':
			throw new InvalidError(
				`${path}: a type is no default; required(${(value as Token).name}) declares one a layer must give`,
			)
		case 'undefined':
			throw new InvalidError(`${path}: a setting has a default, or is required`)
	}
	if (value === null) {
		return { kind: 'any', default: null }
	}
	if (Array.isArray(value)) {
		return { kind: { list: plainItem(value[0]) }, default: value }
	}
	if (isPlainObject(value)) {
		return { kind: 'object', default: {} }
	}
	throw new InvalidError(`${path}: ${String(value)} is no default a config keeps`)
}

function plainItem(first: unknown): Item {
	switch (typeof first) {
		case 'string':
			return { kind: 'text' }
		case 'number':
			return { kind: 'number' }
		case 'boolean':
			return { kind: 'boolean' }
		default:
			return { kind: 'any' }
	}
}

/** Every setting's path, as the core names its variable, every map of entries' and every chosen group's. */
function paths(group: Group, path: string): string[] {
	return Object.entries(group).flatMap(([key, node]) => {
		const at = path === '' ? key : `${path}.${key}`
		if ('group' in node) {
			return paths(node.group, at)
		}
		const chosen = Object.values(node.groups ?? {}).flatMap(inner => paths(inner, at))
		return node.groups === undefined ? [at] : [...new Set(chosen)]
	})
}

/** Every map of entries' path, whose entries' variables begin with its own. */
function entryMaps(group: Group, path: string): string[] {
	return Object.entries(group).flatMap(([key, node]) => {
		const at = path === '' ? key : `${path}.${key}`
		return 'group' in node ? entryMaps(node.group, at) : node.entries === undefined ? [] : [at]
	})
}

/**
 * A setting's variable: the prefix and its path in upper snake case, as Go,
 * Python and the core name it (testdata/config/env.json).
 *
 *     'APP', 'limits.maxRps' → APP_LIMITS_MAX_RPS
 */
export function envName(prefix: string, path: string): string {
	const chars = [...path]
	let name = ''
	chars.forEach((c, i) => {
		if (c === '.' || c === '-') {
			name += '_'
			return
		}
		const before = chars[i - 1]
		const after = chars[i + 1]
		if (i > 0 && isUpper(c) && before !== undefined) {
			const lowerAfter = after !== undefined && isLower(after)
			if (isLower(before) || isDigit(before) || (isUpper(before) && lowerAfter)) {
				name += '_'
			}
		}
		name += c.toUpperCase()
	})
	return prefix === '' ? name : `${prefix}_${name}`
}

const isUpper = (c: string) => c !== c.toLowerCase() && c === c.toUpperCase()
const isLower = (c: string) => c !== c.toUpperCase() && c === c.toLowerCase()
const isDigit = (c: string) => c >= '0' && c <= '9'

/** A file's text, none when it does not exist. */
async function readText(path: string): Promise<string | undefined> {
	try {
		return await readFile(path, 'utf8')
	} catch (err) {
		if ((err as NodeJS.ErrnoException).code === 'ENOENT') {
			return undefined
		}
		throw new InvalidError(`${path}: ${(err as Error).message}`)
	}
}

/** A layer as the core reads it, its files and variables read here. */
async function layerData(
	layer: unknown,
	place: number,
	declared: Group,
): Promise<object | undefined> {
	if (layer === false || layer === null || layer === undefined) {
		return undefined
	}
	const kind = layerOf(layer)
	if (kind === 'file') {
		const { path, optional, secrets } = layer as FileLayer
		const text = await readText(path)
		const refused = secrets ? {} : { secrets: false }
		return { file: { name: path, optional, ...refused, ...(text === undefined ? {} : { text }) } }
	}
	if (kind === 'env') {
		return { env: await envData(layer as EnvLayer, declared) }
	}
	if (isPlainObject(layer)) {
		return { object: layer, place }
	}
	throw new InvalidError(`layer ${place}: an object, file(…) or env(…)`)
}

/**
 * What the environment gives, read here: the variables of every setting,
 * those with the prefix and, with none, those a letter from a setting's,
 * never the rest of the process's, the files their NAME_FILE names, and the
 * .env files' text.
 */
async function envData(layer: EnvLayer, declared: Group): Promise<object> {
	const windows = process.platform === 'win32'
	const key = (name: string) => (windows ? name.toUpperCase() : name)
	const named = paths(declared, '').map(path => layer.vars[path] ?? envName(layer.prefix, path))
	const wanted = new Set(named.flatMap(name => [key(name), key(`${name}_FILE`)]))
	// an entry's field is named by its key, so its map's variable is what it begins with
	const starts = entryMaps(declared, '').map(path => key(`${envName(layer.prefix, path)}_`))
	if (layer.prefix !== '') {
		starts.push(key(`${layer.prefix}_`))
	}
	const variables: Record<string, string> = {}
	for (const [name, value] of Object.entries(layer.from ?? process.env)) {
		const k = key(name)
		const read = () =>
			wanted.has(k) ||
			starts.some(start => k.startsWith(start)) ||
			(layer.prefix === '' && named.some(setting => isMisspelt(k, key(setting))))
		if (value !== undefined && read()) {
			variables[k] = value
		}
	}
	const dotenv: { name: string; text: string }[] = []
	for (const name of layer.files) {
		const text = await readText(name)
		if (text !== undefined) {
			dotenv.push({ name, text })
		}
	}
	const files: Record<string, string> = {}
	const namedFiles = [...Object.entries(variables), ...dotenv.flatMap(d => fileVariables(d.text))]
	for (const [name, path] of namedFiles) {
		if (name.endsWith('_FILE')) {
			const text = await readText(path)
			if (text !== undefined) {
				files[path] = text
			}
		}
	}
	const { prefix, vars, empty, unknown } = layer
	return { prefix, vars, variables, files, dotenv, empty, unknown }
}

/**
 * Whether a name is one edit from a setting's: a letter added, dropped or
 * changed, or two neighbours swapped. The core says which it may have meant;
 * this picks what it is sent.
 */
function isMisspelt(name: string, setting: string): boolean {
	const [long, short] = name.length < setting.length ? [setting, name] : [name, setting]
	let at = 0
	while (at < short.length && long[at] === short[at]) {
		at++
	}
	const [rest, other] = [long.slice(at), short.slice(at)]
	if (long.length > short.length) {
		return rest.slice(1) === other
	}
	const swapped = rest[0] === other[1] && rest[1] === other[0] && rest.slice(2) === other.slice(2)
	return name !== setting && (rest.slice(1) === other.slice(1) || swapped)
}

/** The NAME_FILE lines of a .env file's text, whose files the core cannot read. */
function fileVariables(text: string): [string, string][] {
	const found: [string, string][] = []
	for (const line of text.split('\n')) {
		const match = /^\s*(?:export\s+)?([\p{L}_][\p{L}\p{Nd}_]*_FILE)\s*=\s*(.*?)\s*$/u.exec(line)
		if (match !== null) {
			found.push([match[1]!, match[2]!.replace(/^(['"])(.*)\1$/, '$2')])
		}
	}
	return found
}

/**
 * A value as the program reads it: a duration spelled, a secret wrapped, a
 * chosen group as the group its chooser names, all of it frozen.
 */
function viewed(group: Group, value: unknown): unknown {
	const source = (isPlainObject(value) ? value : {}) as Record<string, unknown>
	const out: Record<string, unknown> = {}
	for (const [key, node] of Object.entries(group)) {
		if ('group' in node) {
			out[key] = viewed(node.group, source[key])
		} else if (node.groups !== undefined) {
			const name = source[node.chosenBy ?? '']
			const chosen = typeof name === 'string' ? node.groups[name] : undefined
			out[key] = viewed(chosen ?? {}, source[key])
		} else {
			out[key] = viewedSetting(node, source[key])
		}
	}
	return Object.freeze(out)
}

function viewedSetting(described: Described, value: unknown): unknown {
	const item = described.entries
	if (item !== undefined) {
		const each = Object.entries(isPlainObject(value) ? value : {})
		return Object.freeze(Object.fromEntries(each.map(([key, entry]) => [key, viewed(item, entry)])))
	}
	if (described.secret === true) {
		// one declared optional is null until a layer gives it
		return value === null ? null : new Secret(typeof value === 'string' ? value : '')
	}
	return viewedKind(described.kind, value)
}

function viewedKind(kind: Kind, value: unknown): unknown {
	if (kind === 'duration' && typeof value === 'number') {
		return spelled(value)
	}
	if (typeof kind === 'object' && Array.isArray(value)) {
		const item = kind.list
		const items = value.map(each =>
			'group' in item ? viewed(item.group, each) : viewedKind(item.kind, each),
		)
		return Object.freeze(items)
	}
	return frozen(value)
}

function frozen(value: unknown): unknown {
	if (typeof value === 'object' && value !== null && !Object.isFrozen(value)) {
		for (const inner of Object.values(value)) {
			frozen(inner)
		}
		Object.freeze(value)
	}
	return value
}

/** A partial value over a whole one: the groups it names merged, anything else replaced. */
function merged(value: unknown, changes: unknown): unknown {
	if (!isPlainObject(value) || !isPlainObject(changes)) {
		return changes
	}
	const out: Record<string, unknown> = { ...value }
	for (const [key, change] of Object.entries(changes)) {
		out[key] = merged(value[key], change)
	}
	return out
}

type Watcher<V> = (next: V, previous: V | undefined) => void
type Answer = Read<typeof ConfigValue.fields>
type SentLine = Read<typeof ConfigLine.fields>
type SentOrigin = Read<typeof ConfigOrigin.fields>

/**
 * A line as the store sent it. `given` is not enumerable, so that
 * `console.table(config.explain())` shows the four columns it always showed,
 * and toJSON gives it back to JSON.stringify.
 */
function explainLine(line: SentLine): ExplainLine {
	const shown = {
		path: line.path ?? '',
		value: line.value ?? '',
		from: line.from ?? '',
		over: (line.over ?? []).join(', '),
	}
	const given = (line.given ?? []).map(each => ({
		value: each.value ?? '',
		from: explainOrigin(each.from ?? {}),
	}))
	const json = {
		toJSON() {
			return { ...shown, given }
		},
	}
	return Object.defineProperties(shown, {
		given: { value: given },
		toJSON: { value: json.toJSON },
	}) as ExplainLine
}

const originMethods = {
	toString(this: ExplainOrigin): string {
		return originText(this)
	},
}

/** Where a value came from, only the fields its kind names, its text the core's `from`. */
export function explainOrigin(sent: SentOrigin): ExplainOrigin {
	return Object.defineProperty(originOf(sent), 'toString', { value: originMethods.toString })
}

function originOf(sent: SentOrigin): ExplainOrigin {
	switch (sent.kind) {
		case 'layer':
			return { kind: 'layer', place: sent.place ?? 0 }
		case 'file':
			return { kind: 'file', path: sent.path ?? '' }
		case 'env':
			return {
				kind: 'env',
				variable: sent.variable ?? '',
				...(sent.dotenv === undefined ? {} : { dotenv: sent.dotenv }),
				...(sent.file === undefined ? {} : { file: sent.file }),
			}
		case 'change':
			return { kind: 'change', version: sent.version ?? 0, at: new Date(sent.at ?? 0) }
		case 'declaration':
		case undefined:
			return { kind: 'declaration' }
		default:
			// a kind from a newer server, kept as it was sent
			return { kind: sent.kind } as unknown as ExplainOrigin
	}
}

/** The text the core's `from` says: crates/tinystore/src/config/explain.rs, Origin's Display. */
function originText(origin: ExplainOrigin): string {
	switch (origin.kind) {
		case 'declaration':
			return 'the declaration'
		case 'layer':
			return `layer ${origin.place}`
		case 'file':
			return origin.path
		case 'env':
			if (origin.dotenv !== undefined) {
				return `${origin.variable} in ${origin.dotenv}`
			}
			return origin.file === undefined ? origin.variable : `${origin.variable}, ${origin.file}`
		case 'change':
			return `a change, version ${origin.version}, ${origin.at.toISOString().slice(0, 19).replace('T', ' ')} UTC`
	}
	// a kind from a newer server says itself
	return (origin as { kind: string }).kind
}

/**
 * A program's settings as one typed value, read from memory: open one with
 * `store.config(name, [declaration, ...layers])`.
 */
export class Config<D> {
	readonly name: string
	readonly #link: Link
	readonly #declared: Group
	readonly #open: Uint8Array
	readonly #check: ((value: unknown) => Promise<void>) | undefined
	readonly #handles = new WeakMap<Connection, Promise<number>>()
	readonly #watchers = new Set<Watcher<Value<D>>>()
	/** what lets the event loop go for each watch of the program's */
	readonly #holding = new Set<() => void>()
	#value: Value<D>
	#version = 0
	#lines: ExplainLine[] = []
	#notes: string[] = []
	/** the notes of variables that name no setting, until they were said */
	#unknown: string[] = []
	/** why validate refused the newest value the store sent, a change another program made */
	#refused: InvalidError | undefined
	#taking: Promise<void> = Promise.resolve()
	#newer: (() => void)[] = []
	#stream: Stream | undefined
	#stopped = false
	/** the loop that follows the config, which ends once it is stopped */
	#following: Promise<void> = Promise.resolve()

	private constructor(
		link: Link,
		name: string,
		declared: Group,
		open: Uint8Array,
		check: ((value: unknown) => Promise<void>) | undefined,
	) {
		this.#link = link
		this.name = name
		this.#declared = declared
		this.#open = open
		this.#check = check
		this.#value = viewed(declared, {}) as Value<D>
	}

	/** Opens a config from its list: the declaration first, then its layers in order. */
	static async open<D>(
		link: Link,
		name: string,
		layers: readonly unknown[],
		options: ConfigOptions<Value<D>>,
	): Promise<Config<D>> {
		checkOptions(`config ${name}`, options, configNames)
		const { declared, open } = await opening(name, layers, options.strict === true)
		const config = new Config<D>(link, name, declared, open, checkerOf(name, options.validate))
		await link.run('read', connection => config.#handleOn(connection))
		await config.#taking
		if (config.#refused !== undefined) {
			throw config.#refused
		}
		config.#sayUnknown()
		config.#following = config.#follow()
		return config
	}

	/** Says each variable that names no setting where the program's own warnings go. */
	#sayUnknown(): void {
		for (const note of this.#unknown.splice(0)) {
			process.stderr.write(`config ${this.name}: ${note}\n`)
		}
	}

	/** The settings as they are now: a read of memory, so read it where it is used. */
	get value(): Value<D> {
		return this.#value
	}

	/** The version of the changes the value holds, which `ifVersion` takes. */
	get version(): number {
		return this.#version
	}

	/**
	 * Changes live settings: the ones `changes` names are kept in the store, go
	 * over every layer until they are reset, and reach every handle of the
	 * config. The value they make passes validate first; all are kept or none.
	 * When another change came first it waits a moment and is made on the newer
	 * settings; it is ConflictError only once others came first for 30 seconds.
	 */
	async update(changes: Changes<D>, options: UpdateOptions = {}): Promise<void> {
		checkOptions(`config ${this.name}: update`, options, updateNames)
		const race = new Race()
		for (;;) {
			const version = options.ifVersion ?? this.#version
			await this.#check?.(merged(this.#value, changes))
			const body = (handle: number) =>
				ConfigUpdate.encode({ handle, version, changes: JSON.stringify(changes) })
			try {
				await this.#call('write', methods['config.update'], body)
				return
			} catch (err) {
				if (!(err instanceof ConflictError) || options.ifVersion !== undefined) {
					throw err
				}
				if (!(await race.nextTry())) {
					throw new ConflictError(
						`config ${this.name}: other changes came first each time it was tried, for 30 seconds`,
						err.what,
					)
				}
				await this.#newerThan(version)
			}
		}
	}

	/** Drops the change kept of the setting or the group at `path`, or of every setting. */
	async reset(path = ''): Promise<void> {
		await this.#call('write', methods['config.reset'], handle =>
			ConfigReset.encode({ handle, path }),
		)
	}

	/**
	 * Calls `watcher` with the settings now, then with each change and the value
	 * before it, made in this process or another. It returns the call that stops it.
	 */
	watch(watcher: (next: Value<D>, previous: Value<D> | undefined) => void): () => void {
		const unhear = this.hear(watcher)
		// a program that watches goes on running for the next change
		const letGo = this.#stopped ? () => {} : this.#link.hold()
		this.#holding.add(letGo)
		return () => {
			unhear()
			this.#holding.delete(letGo)
			letGo()
		}
	}

	/**
	 * Calls `watcher` as `watch` does, for the SDK's own use: it keeps no program running.
	 * @internal
	 */
	hear(watcher: Watcher<Value<D>>): () => void {
		this.#watchers.add(watcher)
		watcher(this.#value, undefined)
		return () => {
			this.#watchers.delete(watcher)
		}
	}

	/**
	 * Every setting with its value, the layer that gave it and what it went
	 * over, as text, and in `given` as data.
	 */
	explain(): Explained {
		const refused =
			this.#refused === undefined ? [] : [`a value validate refused: ${this.#refused.message}`]
		return Object.assign([...this.#lines], { notes: [...this.#notes, ...refused] })
	}

	/**
	 * Stops following the config: the store closes. It resolves once the
	 * stream that follows it is cancelled, so that the store's connection
	 * ends after its CANCEL: a stream the server still ran would keep a
	 * private child, or a sidecar's connection, draining for ten seconds.
	 */
	stop(): Promise<void> {
		this.#stopped = true
		this.#watchers.clear()
		for (const letGo of this.#holding) {
			letGo()
		}
		this.#holding.clear()
		this.#stream?.cancel()
		for (const wake of this.#newer.splice(0)) {
			wake()
		}
		return this.#following
	}

	/** Runs a call on the config's handle on the link's connection, and takes the value it answers. */
	async #call(
		idempotence: Idempotence,
		method: number,
		body: (handle: number) => Uint8Array,
	): Promise<void> {
		await this.#link.run(idempotence, async connection => {
			const handle = await this.#handleOn(connection)
			await this.#take(ConfigValue.decode(await connection.session.call(method, body(handle))))
		})
	}

	/** The config's handle on a connection, opened there first, its value taken. */
	#handleOn(connection: Connection): Promise<number> {
		let handle = this.#handles.get(connection)
		if (handle === undefined) {
			handle = connection.session.call(methods['config.open'], this.#open).then(
				async body => {
					const opened = ConfigValue.decode(body)
					await this.#take(opened)
					return opened.handle ?? 0
				},
				(err: unknown) => {
					throw unsent(err)
				},
			)
			this.#handles.set(connection, handle)
			handle.catch(() => this.#handles.delete(connection))
		}
		return handle
	}

	/** Takes a value the store sent, in the order it came; an older one than this has is left. */
	#take(answer: Answer): Promise<void> {
		this.#taking = this.#taking.then(() => this.#accept(answer))
		return this.#taking
	}

	async #accept(answer: Answer): Promise<void> {
		const version = answer.version ?? 0
		if (version < this.#version || (version === this.#version && this.#lines.length > 0)) {
			return
		}
		const next = viewed(this.#declared, JSON.parse(answer.value ?? '{}')) as Value<D>
		try {
			await this.#check?.(next)
		} catch (err) {
			this.#refused = err instanceof InvalidError ? err : new InvalidError((err as Error).message)
			if (this.#lines.length > 0) {
				process.stderr.write(
					`version ${version}: ${this.#refused.message}; the value before it stays\n`,
				)
			}
			return
		}
		const previous = this.#value
		this.#refused = undefined
		this.#value = next
		this.#version = version
		this.#lines = (answer.lines ?? []).map(explainLine)
		this.#notes = answer.notes ?? []
		this.#unknown = answer.unknown ?? []
		for (const wake of this.#newer.splice(0)) {
			wake()
		}
		for (const watcher of this.#watchers) {
			try {
				watcher(next, previous)
			} catch (err) {
				process.stderr.write(`config ${this.name}: a watcher threw: ${(err as Error).message}\n`)
			}
		}
	}

	/** Waits until a version later than `version` came, or a second passed. */
	#newerThan(version: number): Promise<void> {
		if (this.#version > version || this.#stopped) {
			return Promise.resolve()
		}
		return new Promise(resolve => {
			const timer = setTimeout(resolve, 1000)
			this.#newer.push(() => {
				clearTimeout(timer)
				resolve()
			})
		})
	}

	/**
	 * Follows the config on one stream until the store closes: a lost
	 * connection or a server going away follows again on the next one.
	 */
	async #follow(): Promise<void> {
		while (!this.#stopped) {
			try {
				const stream = await this.#link.run('read', async connection => {
					const handle = await this.#handleOn(connection)
					if (this.#stopped) {
						return undefined
					}
					const opened = await connection.session.open(
						methods['config.follow'],
						Handle.encode({ handle }),
						true,
					)
					// kept before its first answer, so that a stop meanwhile cancels it
					this.#stream = opened
					if (this.#stopped) {
						opened.cancel()
					}
					await opened.next()
					return opened
				})
				if (stream === undefined) {
					return
				}
				this.#stream = stream
				if (this.#stopped) {
					stream.cancel()
					return
				}
				for (;;) {
					const event = await stream.next()
					stream.consumed(event.body.length)
					if (event.end) {
						break
					}
					await this.#take(ConfigValue.decode(event.body))
				}
			} catch (err) {
				if (this.#stopped) {
					return
				}
				const passing =
					err instanceof ConnectionLostError ||
					err instanceof UnavailableError ||
					err instanceof CancelledError
				if (!passing) {
					// a config whose server died keeps no program running
					await new Promise(resolve => setTimeout(resolve, 1000).unref())
				}
			}
		}
	}
}

/** A config's declaration read from its list, and the open that sends it with its layers. */
async function opening(name: string, layers: readonly unknown[], strict: boolean) {
	const [declaration, ...rest] = layers
	if (!isPlainObject(declaration)) {
		throw new InvalidError(`config ${name}: the list's first entry is its declaration, an object`)
	}
	const declared = declaredGroup(declaration, '')
	const data = await Promise.all(rest.map((layer, at) => layerData(layer, at + 2, declared)))
	const open = ConfigOpen.encode({
		name,
		declaration: JSON.stringify(declared),
		layers: JSON.stringify(data.filter(layer => layer !== undefined)),
		strict,
	})
	return { declared, open }
}

/** A program's settings read once, as `loadConfig` gives them: nothing changes them while it runs. */
export interface LoadedConfig<D> {
	readonly name: string
	readonly value: Value<D>
	/** Every setting with its value and the layer that gave it, as `Config`'s says. */
	explain(): Explained
}

/** Reads a config from its list on a connection to no store. */
export async function loadedOn<D>(
	connection: Connection,
	name: string,
	layers: readonly unknown[],
	validate: ConfigOptions<Value<D>>['validate'],
): Promise<LoadedConfig<D>> {
	const { declared, open } = await opening(name, layers, false)
	const answer = ConfigValue.decode(await connection.session.call(methods['config.load'], open))
	const value = viewed(declared, JSON.parse(answer.value ?? '{}')) as Value<D>
	await checkerOf<Value<D>>(name, validate)?.(value)
	for (const note of answer.unknown ?? []) {
		process.stderr.write(`config ${name}: ${note}\n`)
	}
	const lines = (answer.lines ?? []).map(explainLine)
	const notes = answer.notes ?? []
	return { name, value, explain: () => Object.assign([...lines], { notes: [...notes] }) }
}

/** The check a config's validate makes of a whole value, throwing InvalidError when it refuses. */
function checkerOf<V>(
	name: string,
	validate: ConfigOptions<V>['validate'],
): ((value: unknown) => Promise<void>) | undefined {
	if (validate === undefined) {
		return undefined
	}
	if (isSchema(validate)) {
		return async value => {
			const checked = await check(validate, value)
			if ('issues' in checked) {
				throw new InvalidError(`config ${name}: ${checked.issues}`)
			}
		}
	}
	return async value => {
		try {
			await validate(value as V)
		} catch (err) {
			throw err instanceof InvalidError
				? err
				: new InvalidError(`config ${name}: ${(err as Error).message}`)
		}
	}
}
