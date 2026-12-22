// The bytes docs/wire.md spells out, testdata/wire/vectors.json, which the
// server is tested against too: read and written through this SDK's own
// codec. The messages' vectors are protocol.test.ts's.

import { describe, expect, test } from 'bun:test'
import { createHmac } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'

import { checkHeader, frame, headerSize, parseHeader } from '../src/wire/frame.ts'
import { Reader, Writer } from '../src/wire/msgpack.ts'

type Notation =
	| null
	| boolean
	| { uint: string }
	| { int: string }
	| { float: string }
	| { str: string }
	| { bin: string }
	| { array: Notation[] }
	| { map: [Notation, Notation][] }

interface Vectors {
	values: { name: string; hex: string; value: Notation; canonical?: string }[]
	refused: { name: string; hex: string; as: string }[]
	frames: {
		name: string
		hex: string
		header: { length: number; kind: number; flags: number; method: number; stream: number }
		body?: Notation
		raw?: string
	}[]
	'refused frames': { name: string; hex: string; 'max body'?: number }[]
	proofs: { name: string; secret: string; challenge: string; proof: string }[]
}

const vectors: Vectors = JSON.parse(
	readFileSync(resolve(import.meta.dirname, '../../../testdata/wire/vectors.json'), 'utf8'),
)

const unhex = (s: string) => new Uint8Array(Buffer.from(s, 'hex'))
const hex = (b: Uint8Array) => Buffer.from(b).toString('hex')

/** Reads a value as the notation it is expected in says, and returns it in that notation. */
function read(r: Reader, want: Notation): Notation {
	if (want === null) {
		if (!r.nil()) {
			throw new Error('not nil')
		}
		return null
	}
	if (typeof want === 'boolean') {
		return r.bool()
	}
	if ('uint' in want) {
		return { uint: String(r.uint64()) }
	}
	if ('int' in want) {
		return { int: String(r.int64()) }
	}
	if ('float' in want) {
		return { float: bitsOf(r.float()) }
	}
	if ('str' in want) {
		return { str: r.str() }
	}
	if ('bin' in want) {
		return { bin: hex(r.bin()) }
	}
	if ('array' in want) {
		const items: Notation[] = []
		r.items(i => {
			items.push(read(r, want.array[i] ?? null))
		})
		return { array: items }
	}
	if ('map' in want) {
		const pairs: [Notation, Notation][] = []
		const value = (i: number) => read(r, want.map[i]?.[1] ?? null)
		const first = want.map[0]?.[0]
		if (first !== undefined && first !== null && typeof first === 'object' && 'str' in first) {
			r.names(name => {
				pairs.push([{ str: name }, value(pairs.length)])
			})
		} else {
			r.fields(key => {
				pairs.push([{ uint: String(key) }, value(pairs.length)])
				return true
			})
		}
		return { map: pairs }
	}
	throw new Error(`a vector of ${JSON.stringify(want)}`)
}

/** Writes a value of the notation canonically: a map's keys ascending. */
function write(w: Writer, value: Notation): void {
	if (value === null) {
		w.nil()
	} else if (typeof value === 'boolean') {
		w.bool(value)
	} else if ('uint' in value) {
		w.uint(BigInt(value.uint))
	} else if ('int' in value) {
		w.int(BigInt(value.int))
	} else if ('float' in value) {
		w.float(floatOf(value.float))
	} else if ('str' in value) {
		w.str(value.str)
	} else if ('bin' in value) {
		w.bin(unhex(value.bin))
	} else if ('array' in value) {
		w.array(value.array.length)
		for (const item of value.array) {
			write(w, item)
		}
	} else if ('map' in value) {
		const pairs = [...value.map].sort(([a], [b]) => compareKeys(a, b))
		w.map(pairs.length)
		for (const [k, v] of pairs) {
			write(w, k)
			write(w, v)
		}
	} else {
		throw new Error(`a vector of ${JSON.stringify(value)}`)
	}
}

function compareKeys(a: Notation, b: Notation): number {
	if (
		a !== null &&
		typeof a === 'object' &&
		'uint' in a &&
		b !== null &&
		typeof b === 'object' &&
		'uint' in b
	) {
		return Number(BigInt(a.uint) - BigInt(b.uint))
	}
	const x = (a as { str: string }).str
	const y = (b as { str: string }).str
	return x < y ? -1 : x > y ? 1 : 0
}

function bitsOf(f: number): string {
	const view = new DataView(new ArrayBuffer(8))
	view.setFloat64(0, f)
	return view.getBigUint64(0).toString(16).padStart(16, '0')
}

function floatOf(bits: string): number {
	const view = new DataView(new ArrayBuffer(8))
	view.setBigUint64(0, BigInt(`0x${bits}`))
	return view.getFloat64(0)
}

function readAs(r: Reader, as: string): void {
	switch (as) {
		case 'any':
			r.skip()
			return
		case 'uint':
			r.uint64()
			return
		case 'int':
			r.int64()
			return
		case 'float':
			r.float()
			return
		case 'str':
			r.str()
			return
		case 'bin':
			r.bin()
			return
		case 'map':
			r.fields(() => false)
			return
	}
	throw new Error(`a refused vector read as ${as}`)
}

/**
 * A NaN whose payload is not the one JavaScript makes: a number keeps no NaN's
 * payload, which a float's bits in a bin or a column carry instead.
 */
function isOddNaN(value: Notation): boolean {
	if (value === null || typeof value !== 'object' || !('float' in value)) {
		return false
	}
	return Number.isNaN(floatOf(value.float)) && value.float !== bitsOf(Number.NaN)
}

describe('values', () => {
	for (const v of vectors.values) {
		test(v.name, () => {
			const r = new Reader(unhex(v.hex))
			if (isOddNaN(v.value)) {
				expect(r.float()).toBeNaN()
				r.end()
				return
			}
			expect(read(r, v.value)).toEqual(v.value)
			r.end()
			const w = new Writer()
			write(w, v.value)
			expect(hex(w.bytes())).toBe(v.canonical ?? v.hex)
		})
	}
})

describe('refused', () => {
	for (const v of vectors.refused) {
		test(v.name, () => {
			expect(() => {
				const r = new Reader(unhex(v.hex))
				readAs(r, v.as)
				r.end()
			}).toThrow(/invalid message/)
		})
	}
})

describe('frames', () => {
	for (const v of vectors.frames) {
		test(v.name, () => {
			const bytes = unhex(v.hex)
			const h = parseHeader(bytes)
			checkHeader(h, 1 << 20)
			expect(h).toEqual(v.header)
			const body = bytes.subarray(headerSize, headerSize + h.length)
			if (v.raw !== undefined) {
				expect(hex(body)).toBe(v.raw)
				return
			}
			const r = new Reader(body)
			expect(read(r, v.body ?? null)).toEqual(v.body ?? null)
			r.end()
			const w = new Writer()
			write(w, v.body ?? null)
			expect(hex(frame(h.kind, h.flags, h.method, h.stream, w.bytes()))).toBe(v.hex)
		})
	}
})

describe('refused frames', () => {
	for (const v of vectors['refused frames']) {
		test(v.name, () => {
			expect(() => checkHeader(parseHeader(unhex(v.hex)), v['max body'] ?? 1 << 20)).toThrow()
		})
	}
})

describe('proofs', () => {
	for (const v of vectors.proofs) {
		test(v.name, () => {
			const proof = createHmac('sha256', unhex(v.secret)).update(unhex(v.challenge)).digest()
			expect(hex(proof)).toBe(v.proof)
		})
	}
})

test('a byte written as the buffer grows is kept', () => {
	// one byte each, past the buffer's first growths at 128, 256, 512 and 1024
	const w = new Writer()
	const written = Array.from({ length: 1100 }, (_, n) => n % 100)
	for (const n of written) {
		w.uint(n)
	}
	expect([...w.bytes()]).toEqual(written)
})
