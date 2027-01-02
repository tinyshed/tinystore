import { type Stats, statSync } from 'node:fs'
import { basename, dirname, join, resolve } from 'node:path'

import { type Backup, type BackupOptions, backup } from './backup.ts'
import { bytesOf, type Files, type FilesOptions, openFiles, type Size } from './blobs.ts'
import { currentSignal } from './cancel.ts'
import { Channel } from './channels.ts'
import { Clock } from './clock.ts'
import {
	Config,
	type ConfigOptions,
	type Layer,
	type LoadedConfig,
	loadedOn,
	type Value,
} from './config.ts'
import {
	asking,
	checkDurability,
	checkMaxSeries,
	type Durability,
	embedded,
	Link,
	privateChild,
	remote,
	type SelfMetrics,
	sidecar,
} from './connection.ts'
import { type Directory, type DirectoryOptions, openDirectory } from './directory.ts'
import { ClosedError, InvalidError } from './errors.ts'
import { Instruments } from './instruments.ts'
import {
	type Alert,
	type AlertOptions,
	openAlert,
	openQueue,
	openSchedule,
	type Queue,
	type QueueOptions,
	type Run,
	type Schedule,
	type ScheduleOptions,
	type ScheduleWhen,
	type Worker,
} from './jobs.ts'
import {
	Bucket,
	type BucketOptions,
	bucketOpen,
	Counters,
	type CountersOptions,
	countersOpen,
	type Values,
	valuesOf,
} from './kv.ts'
import {
	type CalendarWindow,
	Quota,
	quotaOpen,
	type Rate,
	RateLimit,
	type RateLimitOptions,
	rateLimitOpen,
} from './limits.ts'
import { Lock, type LockOptions, Semaphore, type SemaphoreOptions } from './locks.ts'
import { type Logger, sayOwn } from './logger.ts'
import { Metrics } from './metrics.ts'
import { Once, type OnceOptions, onceOpen } from './once.ts'
import { checkOptions, named } from './options.ts'
import {
	AllEvents,
	type Events,
	type EventsOptions,
	openEvents,
	type StoreLoggerOptions,
	storeLogger,
} from './records.ts'
import { bunRuntime } from './runtime/bun.ts'
import { closeAtExit, closedBefore } from './runtime/exit.ts'
import { nodeRuntime } from './runtime/node.ts'
import { platformPackage } from './runtime/shared.ts'
import { type Runtime, type TlsOptions, tlsNames } from './runtime.ts'
import type { StandardSchemaV1 } from './schema.ts'
import {
	dropIndex,
	type IndexInfo,
	type IndexOptions,
	indexOpen,
	listIndexes,
	type ManyFound,
	type ManyQuery,
	SearchIndex,
	searchMany,
} from './search.ts'
import {
	type AnyTables,
	type Database,
	type DatabaseOptions,
	type DatabaseReader,
	openDatabase,
	openReader,
} from './sql.ts'
import { type Duration, ms, type Time, unixMs } from './time.ts'
import type { CallTracer, TraceCalls, TraceCallsOptions } from './trace-calls.ts'
import { runTx, type Tx } from './tx.ts'

/** The names of `traceCalls`, here so that nothing of a trace is loaded when none is kept. */
const traceNames = named<TraceCallsOptions>({ sample: true, slowerThan: true })

export interface OpenOptions {
	/**
	 * A server of this process's own, a child on stdin and stdout that lives
	 * and dies with it, rather than the directory's shared sidecar: tests,
	 * scripts, one process alone.
	 */
	private?: boolean
	/**
	 * The core inside this process, loaded from its library, rather than a
	 * server beside it: no process and no socket. No other process can open
	 * the directory meanwhile: to share it, leave `embedded` out in each.
	 */
	embedded?: boolean
	/**
	 * Lets the `tinystore` command line write to this store while the
	 * program runs: the store listens on a socket, or on Windows a named
	 * pipe, that only the user it runs as may reach. Needs `embedded`: a
	 * sidecar lets the command line in already.
	 */
	cli?: boolean
	/**
	 * The core for `embedded`: under Bun the C library, TINYSTORE_LIBRARY when
	 * absent, and under Node its addon, tinystore.node, TINYSTORE_ADDON when
	 * absent; then this platform's package's, or the one beside a program
	 * `bun build --compile` made.
	 */
	library?: string | undefined
	/**
	 * Measures the store into its own metrics, under names that start with
	 * `tinystore_`: its commits and their waits, its files, its memory and
	 * the machine it runs on, which `{ system: false }` leaves out. Off
	 * unless asked for; a sidecar found running keeps its own.
	 */
	selfMetrics?: SelfMetrics
	/**
	 * The metrics series the store holds at most: a new series past them is
	 * a LimitError. 100,000 unless given; a sidecar found running keeps its own.
	 */
	maxSeries?: number
	/**
	 * What the store's work holds at once, in bytes or as `'1GiB'`: a call that
	 * alone wants more is a LimitError naming `store memory`. 256 MiB unless
	 * given; a sidecar found running keeps its own.
	 */
	memory?: Size
	/** The tinystore binary: when absent TINYSTORE_BIN, this platform's package's, the one beside a compiled program, or PATH's. */
	binary?: string
	/**
	 * How long a sidecar this process starts stays once its last connection
	 * has gone: 30 s unless given, 0 for ever. One found running keeps its own.
	 */
	idle?: Duration
	/**
	 * Runs the store on a test's clock, starting at this time, which
	 * `store.clock` moves forward instead of a test waiting: keys expire, jobs
	 * come due and records age at once. Needs `private` or `embedded`.
	 */
	clock?: Time
	/**
	 * How far a commit of the store's files goes before it returns. Unless
	 * given, kv, jobs, files, search and every database commit `'full'`, and
	 * records and metrics `'os'`; given, every file commits so. `'os'` does
	 * not wait for the disk, so a write returns in microseconds, survives this
	 * program's crash, and may be lost with the last others to a power loss.
	 * It is the store's, set by whoever opens it first: a sidecar found
	 * running with another, or with none when this asks one, is refused. A
	 * database may say its own, `store.database('audit', { durability: 'full' })`.
	 */
	durability?: Durability
	/**
	 * The file of the store's encryption key, which seals the values of its
	 * encrypted buckets: 64 hex digits, as `openssl rand -hex 32` writes, kept
	 * apart from the store's data. The store reads it and never makes it.
	 * Without it the key is `encryption.key` in the store's directory, which the
	 * store makes when the first encrypted bucket opens. A sidecar found
	 * running keeps the key it was started with.
	 */
	encryptionKeyFile?: string
	/**
	 * The files of the store's older keys, which open the values they sealed
	 * and seal nothing new: a key being rotated out, until `reseal` has sealed
	 * every value again, or one found after a restore that left it out. Each
	 * file must be there. A sidecar found running keeps the keys it was
	 * started with.
	 */
	olderEncryptionKeys?: string[]
	/**
	 * Makes the store a node: it keeps a log of each file it writes, serves
	 * its files to other nodes, and copies the files of the node it takes
	 * from, reading them here and passing their writes to their home. A draft,
	 * as its names are:
	 *
	 *     const store = await open('./data', { embedded: true, node: { from: ['eu.internal:7444'] } })
	 */
	node?: NodeOptions | undefined
	/**
	 * Keeps the calls this program makes inside `withTrace`, for
	 * `store.calls({ traceId })` to read: a statement's text and never its
	 * values. `true` keeps every trace's, for development; `{ sample: 0.01,
	 * slowerThan: '200ms' }` one trace in a hundred and every slow one. They
	 * are kept seven days in the stream `tinystore_calls`. Off unless asked for.
	 */
	traceCalls?: boolean | TraceCallsOptions
}

/** What a store's node is: whom it copies, and where it serves. */
export interface NodeOptions {
	/** where this node takes the files it copies, `host:port`, tried in order */
	from?: string[] | undefined
	/** where other nodes take files from this one, `host:port` */
	serve?: string | undefined
	/** the files it copies, as `kv.db` or `sql/app.db`; every file but its own records and metrics when absent */
	files?: string[] | undefined
	/** what it says to the node it takes from, and asks of the nodes that take from it; embedded alone */
	token?: string | undefined
	/** the file of that token, for a server this process starts */
	tokenFile?: string | undefined
	/** a write of a file this node writes answers once a node copying it holds the commit */
	synchronous?: boolean | undefined
	/** the nodes, by address or id, a synchronous commit waits for one of; any node copying the file when absent */
	synchronousWith?: string[] | undefined
	/**
	 * this node is the home of the catalog, which names each file's home: one
	 * node of a network, chosen by a person; the others then write each file
	 * they make once their claim of its name won, and need no `files`
	 */
	catalog?: boolean | undefined
	/** where other nodes reach this one, `host:port`, when `serve` listens on every interface */
	advertise?: string | undefined
	/** plain TCP on links beyond this machine, which anyone on the way reads; without it such a link takes TLS */
	insecure?: boolean | undefined
}

const nodeNames = named<NodeOptions>({
	from: true,
	serve: true,
	files: true,
	token: true,
	tokenFile: true,
	synchronous: true,
	synchronousWith: true,
	catalog: true,
	advertise: true,
	insecure: true,
})
/** What `open` takes, which a test's openers take beside their own. */
export const openNames = named<OpenOptions>({
	private: true,
	embedded: true,
	cli: true,
	library: true,
	maxSeries: true,
	memory: true,
	binary: true,
	idle: true,
	clock: true,
	durability: true,
	encryptionKeyFile: true,
	olderEncryptionKeys: true,
	selfMetrics: named<{ system: boolean }>({ system: true }),
	node: nodeNames,
	traceCalls: traceNames,
})

/** What a server is, as its WELCOME said it to this store's connection. */
export interface Status {
	/** its version: v0.1.0, or (devel) for one built from a checkout */
	server: string
	protocol: number
	/** the engines it serves */
	engines: string[]
	/** admin may change a schema and drop records; data reads and writes; read only reads */
	capability: 'admin' | 'data' | 'read'
}

export interface ConnectOptions {
	/** the token of a line of the server's tokens file, admin, data or read */
	token: string
	tls?: TlsOptions
	/** keeps the calls this program makes inside `withTrace`, as `open`'s `traceCalls` does */
	traceCalls?: boolean | TraceCallsOptions
}

const connectNames = named<ConnectOptions>({ token: true, tls: tlsNames, traceCalls: traceNames })

/** A store's link, for the testing module, which watches its calls. */
export let linkOf: (store: Store) => Link

/** Has a store keep the calls of its traces. */
let traced: (store: Store, tracer: CallTracer) => void

/**
 * The store in a directory, as another process serves it. Close it once, as
 * a Go program closes its tinystore.Store: `await using store = await open(dir)`.
 */
export class Store implements AsyncDisposable {
	readonly metrics: Metrics
	/** The test's clock of a private or embedded store opened with `clock`; on any other, its calls are InvalidError. */
	readonly clock: Clock
	readonly #link: Link
	/** the configs open, by what opened them, so that the same open shares one stream */
	readonly #configs = new Map<
		string,
		{ config: Promise<{ stop(): Promise<void> }>; validate: unknown }
	>()
	readonly #workers = new Set<Worker>()
	readonly #loggers = new Set<Logger>()
	readonly #instruments: Instruments
	#tracer: CallTracer | undefined
	#closing = false

	static {
		linkOf = store => store.#link
		traced = (store, tracer) => {
			store.#tracer = tracer
		}
	}

	constructor(link: Link) {
		this.#link = link
		this.clock = new Clock(link)
		this.#instruments = new Instruments(link)
		this.metrics = new Metrics(link, this.#instruments)
	}

	/**
	 * A stream of events by name, made with its first event: events appended
	 * whole and read back by time and by what they hold. Without a name, every
	 * stream, to read.
	 *
	 *     const audit = store.events('audit', { keep: '365d' })
	 *     await audit.append('role.changed', { user: 42, role: 'admin' })
	 *     const page = await store.events().list({ since: '1h', minLevel: 'warn' })
	 */
	events(): AllEvents
	events(stream: string, options?: EventsOptions): Events
	events(stream?: string, options?: EventsOptions): Events | AllEvents {
		return stream === undefined
			? new AllEvents(this.#link)
			: openEvents(this.#link, stream, options)
	}

	/**
	 * A logger of the stream: each line printed as it is logged and kept
	 * within a second, and a call never waits; what its buffer has no room
	 * for is dropped and counted. The store's close hands over what it holds.
	 * Its options are the config `log`'s, whose level a change of any process
	 * sets for every logger of the store once each has its config open:
	 *
	 *     const log = store.logger('api', { redact: secrets })
	 *     log.info('signed in', { user: 42 })
	 *     const settings = await store.config('log', [{ level: live('info') }])
	 *     await settings.update({ level: 'debug' })
	 */
	logger(stream: string, options?: StoreLoggerOptions): Logger {
		const [logger, log] = storeLogger(this.#link, stream, options)
		this.#loggers.add(logger)
		this.config('log', log.layers).then(
			config => void config.hear(value => log.take(value.level)),
			(err: unknown) => {
				if (!this.#closing) {
					saidUnfollowed(err)
				}
			},
		)
		return logger
	}

	/**
	 * A bucket of values by key, JSON unless `type` says otherwise:
	 *
	 *     const sessions = store.bucket<Session>('sessions', { idle: '30d' })
	 *     const codes = store.bucket<number>('login-codes', { ttl: '15m', type: 'int' })
	 *     const seen = store.bucket('stripe-events', { ttl: '7d' })   // keys alone: a set
	 */
	bucket<T = unknown>(name: string, options?: BucketOptions): Bucket<T> {
		const values = valuesOf(options?.type) as Values<T>
		return new Bucket<T>(this.#link, name, bucketOpen(name, options), values, [])
	}

	/** Numbers by key that only add up: `store.counters('login-attempts', { ttl: '15m' })`. */
	counters(name: string, options?: CountersOptions): Counters {
		return new Counters(this.#link, name, countersOpen(name, options), [])
	}

	/** A smooth rate of requests a key: `store.rateLimit('api', { rate: '100/s', burst: 20 })`. */
	rateLimit(name: string, options: RateLimitOptions): RateLimit {
		return new RateLimit(this.#link, name, rateLimitOpen(name, options), [])
	}

	/**
	 * Uses by key in named windows, all of them or none, each counted from a
	 * key's first use: `store.quota('ai', { daily: '100/1d', weekly: '300/7d' })`;
	 * or in a local day, week or month:
	 * `{ daily: { limit: 100, calendar: 'day', timeZone: 'Europe/Moscow' } }`.
	 */
	quota<W extends string>(name: string, windows: Record<W, Rate | CalendarWindow>): Quota<W> {
		return new Quota<W>(this.#link, name, quotaOpen(name, windows), [])
	}

	/**
	 * Documents of one type set by id and found again by their words, by
	 * vectors the program's model gives them, or by both:
	 *
	 *     const articles = store.index<Article>('articles', { fields: { title: 2, body: 1 } })
	 *     const { hits } = await articles.search('как испечь хлеб')
	 *
	 * Opening an index with other settings than it holds changes it, and
	 * never waits for the work a change needs: change an index by opening it
	 * with other options under the same name, and never version its name.
	 */
	index<T = unknown>(name: string, options?: IndexOptions): SearchIndex<T> {
		return new SearchIndex<T>(this.#link, name, indexOpen(name, options))
	}

	/**
	 * Opens an index as `index` does and reads it again beside itself in the
	 * background: a change `rebuild: 'manual'` left waiting, or its documents
	 * numbered again. It answers once the rebuild began; `ready()` waits for it.
	 */
	async reindex<T = unknown>(name: string, options?: IndexOptions): Promise<SearchIndex<T>> {
		const index = new SearchIndex<T>(this.#link, name, indexOpen(name, options, true))
		await index.status()
		return index
	}

	/**
	 * One question asked of several indexes in one call, each with its own
	 * options, as a "find anything" box asks it:
	 *
	 *     const found = await store.search({ text, in: [{ index: courses, boost: 2, limit: 5 }, { index: people }] })
	 *
	 * `groups` holds each index's hits in the order asked, with `more`, or the
	 * error it failed with while the others answer; `merged` merges every
	 * group's hits by reciprocal rank fusion, the hit at rank `r` of its group
	 * weighing `boost / (60 + r)`, since scores of two indexes cannot be
	 * compared. The store's indexes are searched in one snapshot; a table's
	 * index in its database's, and groups of different files are not one moment.
	 */
	search(query: ManyQuery): Promise<ManyFound> {
		return searchMany(this.#link, query)
	}

	/** Drops an index and every document it holds, in the background; says whether there was one. */
	dropIndex(name: string): Promise<boolean> {
		return dropIndex(this.#link, name)
	}

	/** Every index the store holds: its documents and vectors, when it was last opened, and a rebuild under way. */
	indexes(): Promise<IndexInfo[]> {
		return listIndexes(this.#link)
	}

	/**
	 * Messages of one type that every subscriber listening when one is
	 * published receives, in memory and at most once:
	 * `const chat = store.channel<Chat>('chat'); await chat.under(roomId).publish(message)`.
	 */
	channel<T = unknown>(name: string): Channel<T> {
		return new Channel<T>(this.#link, name)
	}

	/**
	 * Keys held one holder at a time, across every program of the store:
	 * `await store.lock('invoices').hold(invoice.id, lease => charge(invoice, lease.fence))`.
	 */
	lock(name: string, options?: LockOptions): Lock {
		return new Lock(this.#link, name, options)
	}

	/** Keys held by up to `limit` at a time: `store.semaphore('uploads', { limit: 3 })`. */
	semaphore(name: string, options: SemaphoreOptions): Semaphore {
		return new Semaphore(this.#link, name, options)
	}

	/** A function run once a key, its JSON answer kept a day unless `keep` says: `store.once<Receipt>('charges')`. */
	once<T = unknown>(name: string, options?: OnceOptions): Once<T> {
		return new Once<T>(this.#link, name, onceOpen(name, options), [])
	}

	/**
	 * A queue of jobs of one type, JSON, run in the order of their time; a
	 * Standard Schema, zod's or valibot's, gives it its type and checks each
	 * value before a handler gets it:
	 *
	 *     const emails = store.queue<Email>('emails', { attempts: 20, backoff: { initial: '5s', max: '30m' } })
	 *     const refreshes = store.queue('refreshes', { schema: Refresh, concurrency: { total: 8, group: 2 } })
	 */
	queue<S extends StandardSchemaV1>(
		name: string,
		options: QueueOptions<StandardSchemaV1.InferOutput<S>> & { schema: S },
	): Queue<StandardSchemaV1.InferOutput<S>>
	queue<T = unknown>(name: string, options?: QueueOptions<T>): Queue<T>
	queue(name: string, options: QueueOptions & { schema?: StandardSchemaV1 } = {}): Queue<unknown> {
		return openQueue(this.#link, this.#workers, name, options)
	}

	/**
	 * A repeat the code owns: one repeating job under name, and handler run at
	 * each of its times, started at once as a queue's work is. The code's
	 * repeat replaces the one kept each time the program opens it.
	 *
	 *     store.schedule('cleanup', { cron: '10 3 * * *', timeZone: 'Europe/Berlin' }, async run => {
	 *       await purgeDeletedBefore(daysBefore(run.at, 30))
	 *     })
	 */
	schedule(
		name: string,
		when: ScheduleWhen,
		handler: (run: Run) => unknown,
		options?: ScheduleOptions,
	): Schedule {
		return openSchedule(this.#link, this.#workers, name, when, handler, options)
	}

	/**
	 * A condition the program checks on a repeat, started at once as a
	 * schedule is. Once every check has found it for as long as `for`, one
	 * `Notice` goes to the `notify` queue, and one more once a check no
	 * longer finds it. What the checks found is kept through a restart.
	 *
	 *     const notices = store.queue<Notice>('notices')
	 *     store.alert('queue-long', {
	 *       every: '1m', for: '5m', notify: notices,
	 *       check: async () => (await emails.counts()).waiting > 1000,
	 *     })
	 */
	alert(name: string, options: AlertOptions): Alert {
		return openAlert(this.#link, this.#workers, name, options)
	}

	/**
	 * Runs fn as one transaction over the handles it takes in with
	 * `tx.with(handle)`, and gives back what fn returns. Reads go at once;
	 * writes commit together when fn returns, after a check that nothing it
	 * read has changed, and fn runs again a moment later when something did, so
	 * it does nothing else that must happen once. It throws ConflictError only
	 * once other writes came first for 30 seconds.
	 *
	 *     await store.tx(async tx => {
	 *       const left = (await tx.with(stock).get(sku)) ?? 0
	 *       if (left < 1) throw new SoldOut()
	 *       await tx.with(stock).set(sku, left - 1)
	 *     })
	 */
	tx<T>(fn: (tx: Tx) => T | Promise<T>): Promise<T> {
		return runTx(this.#link, fn)
	}

	/**
	 * A program's settings as one typed value: the declaration first, every
	 * setting with its default, then objects, files and the environment, each
	 * over the ones before it, and a live setting's change over them all.
	 *
	 *     const config = await store.config('app', [
	 *       { port: 8080, db: { url: secret(String) }, limits: { rps: live(100) } },
	 *       file('app.yaml'),
	 *       env('APP', { vars: { port: 'PORT' } }),
	 *     ])
	 *
	 * It follows every change, whoever makes it, until the store closes; the
	 * same config opened again in the process shares its one stream.
	 */
	async config<D extends object>(
		name: string,
		layers: readonly [D, ...NoInfer<Layer<D>>[]],
		options: ConfigOptions<Value<D>> = {},
	): Promise<Config<D>> {
		const key = JSON.stringify([name, layers, options.strict === true])
		const found = this.#configs.get(key)
		if (found !== undefined && found.validate === options.validate) {
			return found.config as unknown as Promise<Config<D>>
		}
		const config = Config.open<D>(this.#link, name, layers, options)
		this.#configs.set(key, { config, validate: options.validate })
		config.catch(() => this.#configs.delete(key))
		return config
	}

	/**
	 * The calls made inside a trace, summed by what they are, of whichever
	 * process made them: kept by a store opened with `traceCalls`, for seven
	 * days. A trace nothing was kept of has a `count` of 0.
	 *
	 *     const seen = await store.calls({ traceId })
	 *     console.log(seen.summary())
	 *     // 51 calls, 14 ms
	 *     //   ×50 sql.one app select title from pages where id = ?  (9 ms)
	 *     //    ×1 sql.all app select id from pages  (1 ms)
	 */
	async calls(options: { traceId: string }): Promise<TraceCalls> {
		checkOptions('calls', options, named<typeof options>({ traceId: true }))
		const { traceId } = options
		const { readCalls } = await import('./trace-calls.ts')
		// what this program gathered is read at once, rather than once it settled
		await this.#tracer?.flush(traceId.toLowerCase())
		return readCalls(this.#link, traceId)
	}

	/**
	 * A backup of every engine of the store as one zip, made while the store
	 * keeps working, written beside `path` and renamed once whole, so that a
	 * backup that fails leaves no zip. A file of the program's goes in only
	 * when `include` names it, and the store's encryption key only when
	 * `includeEncryptionKey` asks; `tinystore restore` puts it back into an empty
	 * directory, every byte checked. Through a server, it takes an admin's
	 * token.
	 *
	 *     const backup = await store.backup('backup-2026-10-13.zip', { include: ['secret.key'] })
	 *     if (backup.keyLeftOut) console.warn('keep encryption.key apart: the backup opens with it alone')
	 */
	backup(path: string, options: BackupOptions = {}): Promise<Backup> {
		return backup(this.#link, path, options)
	}

	/**
	 * What the server this store reaches is: its version, the protocol the
	 * connection speaks, the engines it serves and what the connection may do.
	 * A client newer than its server learns here what it may ask for; a call
	 * past it is UnimplementedError, naming the server's version.
	 */
	async status(): Promise<Status> {
		const agreed = await (await this.#link.connection()).session.welcomed
		return {
			server: agreed.server,
			protocol: Number(agreed.protocol),
			engines: [...agreed.engines],
			capability: agreed.capability as Status['capability'],
		}
	}

	/**
	 * A named set of files by path, written whole and replaced whole:
	 *
	 *     const avatars = store.files('avatars')
	 *     const reports = store.files('reports', { ttl: '24h', maxFileSize: '2GiB' })
	 */
	files(name: string, options?: FilesOptions): Files {
		return openFiles(this.#link, name, options)
	}

	/**
	 * A folder of the store's machine under a name, which the store lists and
	 * reads and never writes; over a token, the server's own by its name:
	 *
	 *     const movies = store.directory('movies', { path: 'D:/Movies' })
	 *     const photos = store.directory('photos', { path: '/mnt/photos', every: '15m', ignore: ['*.part', '.*'] })
	 */
	directory(name: string, options?: DirectoryOptions): Directory {
		return openDirectory(this.#link, name, options)
	}

	/**
	 * The application's database name, sql/<name>.db, once its migrations
	 * are applied and checked: a migration that fails, or one changed after
	 * it was applied, is told here, at the start. Without migrations the file
	 * opens as it is, an empty one when there is none.
	 *
	 *     const db = await store.database('app', { migrations: `${import.meta.dir}/migrations` })
	 *     const db = await store.database('app', { migrations: { '0001_notes.sql': 'create table notes (…)' } })
	 *
	 * With the types `tinystore types` writes from the migrations,
	 * `store.database<App>('app', { migrations })`, each of its tables has its
	 * row's type by its name.
	 */
	database<Tables = AnyTables>(name: string, options?: DatabaseOptions): Promise<Database<Tables>> {
		return openDatabase<Tables>(this.#link, this.#workers, name, options)
	}

	/**
	 * Reads several of the store's databases in one statement, each by its
	 * name as SQL's schema, up to ten. It only reads: a write goes through a
	 * database of its own, and no transaction is over two. Each is read as it
	 * stood when the statement first read it, which is no one moment of them all.
	 *
	 *     const both = store.reader([lms, university])
	 *     const enrolled = await both.all<{ title: string }>`
	 *       select c.title from lms.enrolments e
	 *       join university.courses c on c.id = e.course_id
	 *       where e.user_id = ${userId}`
	 *
	 * A name SQL reads as something else is quoted, `"my-app".notes`. Open it
	 * once, beside the databases.
	 */
	reader(databases: readonly Database[]): DatabaseReader {
		return openReader(this.#link, databases)
	}

	/**
	 * Stops every worker, each once its handlers under way have answered,
	 * ingests the instruments' last values, hands over the loggers' lines and
	 * cancels every config's stream, then every subscription, `each` loop,
	 * tail and watch, whose loops end `ClosedError`, and closes the
	 * connection. A private child is waited for until it has exited, so that
	 * the directory is free once this returns; the directory's sidecar goes
	 * once it has been idle.
	 *
	 * A store left open keeps no program running: one that has nothing left
	 * to wait for, no call, worker, subscription, watch, tail or held lock,
	 * closes its stores and ends. `process.exit()` and a signal close nothing.
	 */
	async close(): Promise<void> {
		this.#closing = true
		closedBefore(this)
		await Promise.all([...this.#workers].map(worker => worker.stop()))
		await this.#instruments.stop()
		await Promise.all([...this.#loggers].map(logger => logger.stop()))
		await Promise.all(
			[...this.#configs.values()].map(({ config }) =>
				config.then(
					opened => opened.stop(),
					() => {},
				),
			),
		)
		await this.#tracer?.close()
		await this.#link.close()
	}

	[Symbol.asyncDispose](): Promise<void> {
		return this.close()
	}
}

let unfollowed = false

/** Says once in a process that a store's logger follows no config `log`, its level then the code's and the environment's. */
function saidUnfollowed(err: unknown): void {
	if (!unfollowed) {
		unfollowed = true
		sayOwn('warn', 'a logger follows no config log', {
			error: err instanceof Error ? err.message : String(err),
		})
	}
}

/** Bun's own runtime under Bun, and Node's under Node. */
const runtime: Runtime = typeof Bun === 'undefined' ? nodeRuntime : bunRuntime

/**
 * Opens the store in a directory through its sidecar, found through SERVE or
 * started, or through a private child when asked. It returns once the server
 * has answered, so that a directory that cannot be served fails here. Under
 * withSignal it stops waiting once the signal aborts, CancelledError saying
 * what it waited for, and keeps no connection:
 *
 *     const store = await withSignal(AbortSignal.timeout(2000), () => open('./data'))
 */
export async function open(dir: string, options: OpenOptions = {}): Promise<Store> {
	return openWith(runtime, dir, options)
}

/** Opens as `open` does, the store made by `make`: a test's store, which removes its directory at close. */
export async function openMade<S extends Store>(
	dir: string,
	options: OpenOptions,
	make: (link: Link) => S,
): Promise<S> {
	return openWith(runtime, dir, options, make)
}

export async function openWith<S extends Store = Store>(
	runtime: Runtime,
	dir: string,
	options: OpenOptions = {},
	make: (link: Link) => S = link => new Store(link) as S,
): Promise<S> {
	checkDirectory(dir)
	checkOptions('open', options, openNames)
	const binary = () => findBinary(runtime, options.binary)
	const idle = options.idle === undefined ? undefined : ms(options.idle)
	if (options.private === true && options.embedded === true) {
		throw new InvalidError('a store is private or embedded, not both')
	}
	if (options.clock !== undefined && options.private !== true && options.embedded !== true) {
		throw new InvalidError(
			"a clock is a private or an embedded store's: a shared sidecar runs on the system's time",
		)
	}
	if (options.cli === true && options.embedded !== true) {
		throw new InvalidError(
			'cli is for an embedded store: a sidecar or a server lets the command line write already',
		)
	}
	const clock = options.clock === undefined ? undefined : new Date(unixMs(options.clock))
	const durability = options.durability
	checkDurability(durability, 'open')
	checkMaxSeries(options.maxSeries)
	const memory = options.memory === undefined ? undefined : bytesOf(options.memory)
	if (memory === 0) {
		throw new InvalidError('open: a memory of 0 bytes, which holds no work')
	}
	const started = {
		durability,
		memory,
		encryptionKeyFile: options.encryptionKeyFile,
		olderEncryptionKeys: options.olderEncryptionKeys,
		node: options.node,
		selfMetrics: options.selfMetrics,
		maxSeries: options.maxSeries,
	}
	const dial =
		options.embedded === true
			? embedded(runtime, resolve(dir), () => findLibrary(runtime, options.library), started, {
					clock,
					cli: options.cli,
				})
			: options.private === true
				? privateChild(runtime, dir, binary, clock, started)
				: sidecar(runtime, dir, binary, { idle, ...started })
	const link = new Link(asking(dial, dir, durability))
	const store = make(link)
	await reached(link, `open ${dir}`)
	await traceCallsOf(store, link, options.traceCalls)
	closeAtExit(store, link)
	return store
}

/** Starts keeping the calls of traces when asked; nothing of it is loaded, and no call looks at it, when not. */
async function traceCallsOf(
	store: Store,
	link: Link,
	asked: boolean | TraceCallsOptions | undefined,
): Promise<void> {
	if (asked === undefined || asked === false) {
		return
	}
	try {
		const { CallTracer } = await import('./trace-calls.ts')
		traced(store, new CallTracer(link, asked))
	} catch (err) {
		await link.close()
		throw err
	}
}

export interface LoadOptions<V> extends Pick<ConfigOptions<V>, 'validate'> {
	/** the core's library, as `open`'s `library` is */
	library?: string | undefined
}

const loadNames = named<LoadOptions<unknown>>({ validate: true, library: true })

/**
 * Reads a program's settings as `store.config` does, with no store: no
 * directory, nothing written, and nothing to close. It reads its layers once,
 * so a `live` setting is refused.
 *
 *     const { value } = await loadConfig('worker', [
 *       { redis: { url: secret(String) }, concurrency: int(4) },
 *       env('WORKER'),
 *     ])
 */
export async function loadConfig<D extends object>(
	name: string,
	layers: readonly [D, ...NoInfer<Layer<D>>[]],
	options: LoadOptions<Value<D>> = {},
): Promise<LoadedConfig<D>> {
	checkOptions(`config ${name}`, options, loadNames)
	const link = new Link(embedded(runtime, '', () => findLibrary(runtime, options.library)))
	try {
		return await loadedOn<D>(await link.connection(), name, layers, options.validate)
	} finally {
		await link.close()
	}
}

/**
 * Connects to a remote server: tls:// checks the server's certificate before
 * the token leaves; tcp:// sends the token in the clear, for a network its
 * operator trusts. Under withSignal it stops waiting once the signal aborts,
 * as open does.
 */
export async function connect(url: string, options: ConnectOptions): Promise<Store> {
	checkOptions(`connect ${url}`, options, connectNames)
	const link = new Link(remote(runtime, url, options.token, options.tls))
	await reached(link, `connect ${url}`)
	const store = new Store(link)
	await traceCallsOf(store, link, options.traceCalls)
	closeAtExit(store, link)
	return store
}

/**
 * Waits for the link's first connection under the caller's signal. A caller
 * who gives up, or a dial that fails, closes the link, which stops the dial
 * and closes what it made.
 */
async function reached(link: Link, of: string): Promise<void> {
	try {
		await link.connection(currentSignal(), of)
	} catch (err) {
		await link.close()
		throw err
	}
}

// two letters or more before a colon: an address, never a Windows drive
const address = /^([a-z][a-z0-9+.-]+):/i

/**
 * Refuses an address where a directory belongs: open('tcp://…') would make a
 * folder of that name and start a server in it, rather than reach the one
 * meant. Refuses a directory that is a file, or sits under one, in the core's
 * words, before a server starts or the core loads, so that every way says it
 * alike.
 *
 *     open('tcp://db.internal:7070')       → use connect
 *     open('pipe:tinystore-d761f24b7e59')  → open the directory it serves
 *     open('C:/data')                      → a directory
 */
function checkDirectory(dir: string): void {
	const scheme = address.exec(dir)?.[1]?.toLowerCase()
	if (scheme === 'tcp' || scheme === 'tls') {
		throw new InvalidError(
			`open takes a store's directory, and ${dir} is a server's address: connect('${dir}', { token }) reaches it`,
		)
	}
	if (scheme !== undefined) {
		throw new InvalidError(
			`open takes a store's directory, and ${dir} is an address: open the directory its server serves, and it is found through SERVE`,
		)
	}
	const absolute = resolve(dir)
	const file = fileInTheWay(absolute)
	if (file === absolute) {
		throw new InvalidError(`store ${absolute} is a file, not a directory`)
	}
	if (file !== undefined) {
		throw new InvalidError(`store ${absolute}: ${file} is a file, not a directory`)
	}
}

/**
 * The first of a directory and the folders above it that is there, when it
 * is a file: what keeps the directory from being made.
 */
function fileInTheWay(dir: string): string | undefined {
	for (let path = dir; ; path = dirname(path)) {
		let found: Stats | undefined
		try {
			found = statSync(path)
		} catch {
			found = undefined
		}
		if (found !== undefined) {
			return found.isDirectory() ? undefined : path
		}
		if (dirname(path) === path) {
			return undefined
		}
	}
}

function findBinary(runtime: Runtime, given: string | undefined): string {
	const executable = runtime.windows ? 'tinystore.exe' : 'tinystore'
	const found =
		given ??
		process.env.TINYSTORE_BIN ??
		runtime.packaged(`bin/${executable}`) ??
		besideProgram(executable) ??
		runtime.which('tinystore')
	if (found === undefined || found === '') {
		throw new ClosedError(
			`no tinystore binary: ${notPackaged(`bin/${executable}`)}, put tinystore on PATH, or set TINYSTORE_BIN`,
		)
	}
	return found
}

/**
 * The core an embedded store loads: under Bun the C library, under Node its
 * addon; the one given, the variable's, this platform's package's, or the
 * one beside a compiled program.
 */
function findLibrary(runtime: Runtime, library: string | undefined): string {
	const node = typeof Bun === 'undefined'
	const variable = node ? 'TINYSTORE_ADDON' : 'TINYSTORE_LIBRARY'
	const file = node
		? 'tinystore.node'
		: ({ win32: 'tinystore_ffi.dll', darwin: 'libtinystore_ffi.dylib' }[
				process.platform as string
			] ?? 'libtinystore_ffi.so')
	const found =
		library ?? process.env[variable] ?? runtime.packaged(`lib/${file}`) ?? besideProgram(file)
	if (found === undefined || found === '') {
		throw new InvalidError(
			`an embedded store needs the core: ${notPackaged(`lib/${file}`)}, pass library, or set ${variable}`,
		)
	}
	return found
}

/**
 * Whether this program is one executable: made by `bun build --compile`, or
 * Node's single executable application. It runs where nothing is installed.
 */
function isCompiled(): boolean {
	return typeof Bun === 'undefined'
		? process.getBuiltinModule?.('node:sea')?.isSea() === true
		: Bun.isStandaloneExecutable
}

/**
 * A file of the platform's package copied beside a compiled program. Any
 * other program runs in bun or node, whose folder is not its own: npm puts
 * its global commands there, and one may be another version's `tinystore`.
 */
function besideProgram(file: string): string | undefined {
	const path = join(dirname(process.execPath), file)
	// a program named tinystore would start itself for its server
	const itself = path.toLowerCase() === process.execPath.toLowerCase()
	if (!isCompiled() || itself) {
		return undefined
	}
	// a folder of that name may be the program's data
	return statSync(path, { throwIfNoEntry: false })?.isFile() ? path : undefined
}

/** What an error says of a file of the platform's package that was not found: where it was looked for, and what to do. */
function notPackaged(file: string): string {
	const from = platformPackage()
	return isCompiled()
		? `${from} is not installed, and ${basename(file)} is not beside this program in ` +
				`${dirname(process.execPath)}; copy ${file} of that package there`
		: `${from} is not installed; install it`
}
