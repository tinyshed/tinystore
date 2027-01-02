// What a transaction changed, as docs/sql/history-and-undo.md has it: an undo,
// which takes it back column by column, and a preview, which says every row it
// would change and keeps none of it.

import { named } from './options.ts'
import type { SqlValue } from './wire/codec.ts'
import type { SqlRowChange, SqlUndone } from './wire/protocol.ts'

/** A row's key: the value of its column, a list of them for a key of several, or its rowid in a table without one. */
export type RowKey = SqlValue | SqlValue[]

/** A row that an undo left, or left in part, as others made it since. */
export interface Skipped {
	table: string
	key: RowKey
	/**
	 * the columns somebody changed since; none when the row as a whole cannot
	 * go back: another holds its key or a unique value of it, other rows
	 * refer to it, or the row it refers to is gone
	 */
	columns: string[]
}

/** What an undo took back. */
export interface Undone {
	/** the rows that went back, in whole or in some of their columns */
	undone: number
	/** what stayed, since somebody changed it after the transaction did */
	skipped: Skipped[]
	/** takes this undo back in its turn, given to `db.undo`; none when it changed nothing, as the second undo of one id does */
	redo?: string
}

export interface UndoOptions {
	/** takes back all of it or none: ConflictError, and nothing changed, when anything was changed since */
	ifUnchanged?: boolean
}

export const undoNames = named<UndoOptions>({ ifUnchanged: true })

/** What a transaction would do to one row. */
export interface RowChange {
	table: string
	key: RowKey
	op: 'insert' | 'update' | 'delete'
	/** the columns an update changes as they are, or the whole row a delete takes; none of an insert */
	before?: Record<string, SqlValue>
	/** the same columns as they would be, or the whole row an insert adds; none of a delete */
	after?: Record<string, SqlValue>
}

/** What a transaction answered, and every row it would have changed. */
export interface Preview<T> {
	value: T
	/** one a row, in the order the transaction first touched each */
	changes: RowChange[]
}

function keyOf(values: readonly unknown[] = []): RowKey {
	const key = values as SqlValue[]
	return key.length === 1 ? (key[0] as SqlValue) : [...key]
}

export function undoneOf(answer: ReturnType<typeof SqlUndone.decode>): Undone {
	const skipped = (answer.skipped ?? []).map(({ table = '', key, columns }) => ({
		table,
		key: keyOf(key),
		columns: [...(columns ?? [])],
	}))
	const redo = answer.redo === undefined ? {} : { redo: answer.redo }
	return { undone: answer.undone ?? 0, skipped, ...redo }
}

export function rowChangeOf(change: ReturnType<typeof SqlRowChange.decode>): RowChange {
	const columns = change.columns ?? []
	const cells = (values: readonly unknown[] | undefined) =>
		values &&
		Object.fromEntries(columns.map((column, at) => [column, (values[at] ?? null) as SqlValue]))
	const [before, after] = [cells(change.before), cells(change.after)]
	return {
		table: change.table ?? '',
		key: keyOf(change.key),
		op: (change.op ?? 'update') as RowChange['op'],
		...(before && { before }),
		...(after && { after }),
	}
}
