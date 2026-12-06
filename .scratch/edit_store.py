def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            raise SystemExit(f"{p}: expected one of {old[:50]!r}: {s.count(old)}")
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='\n').write(s)
edit('src/store.ts', [
("""import { type Logger, sayOwn } from './logger.ts'""", """import { Lock, type LockOptions, Semaphore, type SemaphoreOptions } from './locks.ts'
import { type Logger, sayOwn } from './logger.ts'"""),
("""	/** A function run once a key, its JSON answer kept a day unless `keep` says: `store.once<Receipt>('charges')`. */""", """	/**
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

	/** A function run once a key, its JSON answer kept a day unless `keep` says: `store.once<Receipt>('charges')`. */"""),
])
edit('src/index.ts', [
("""export type { Once, OnceOptions } from './once.ts'""", """export type {
	HoldOptions,
	Lease,
	Lock,
	LockOptions,
	Permit,
	Semaphore,
	SemaphoreOptions,
	Tried,
} from './locks.ts'
export type { Once, OnceOptions } from './once.ts'"""),
])
print('ok')
