import sys
def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            raise SystemExit(f"{p}: expected one of {old[:50]!r}: {s.count(old)}")
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='\n').write(s)
edit('src/tx.ts', [
("""import type { Link } from './connection.ts'""", """import { AsyncLocalStorage } from 'node:async_hooks'

import type { Link } from './connection.ts'"""),
("""/** How many times tx runs its function before a key it read that keeps changing is ConflictError. */
const runs = 5
""", """/** How many times tx runs its function before a key it read that keeps changing is ConflictError. */
const runs = 5

// Whether the caller runs inside a transaction's function, as its async
// context carries it: a lock's hold refuses to wait there.
const inside = new AsyncLocalStorage<boolean>()

/** Whether the caller runs inside the function of a store's transaction. */
export function insideStoreTx(): boolean {
	return inside.getStore() === true
}
"""),
("""		const tx = new Tx(link)
		const returned = await fn(tx)""", """		const tx = new Tx(link)
		const returned = await inside.run(true, () => fn(tx))"""),
])
edit('src/sql.ts', [
("""const running = new AsyncLocalStorage<readonly Running[]>()
""", """const running = new AsyncLocalStorage<readonly Running[]>()

/** Whether the caller runs inside the function of a database's transaction. */
export function insideDatabaseTx(): boolean {
	return running.getStore()?.some(each => !each.ended) === true
}
"""),
])
print('ok')
