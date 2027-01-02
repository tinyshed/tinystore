// What an answer or a file is made from, as it crosses to the core: its JSON.
// The core digests it, so that every language gives one digest for one input,
// whatever the order of an object's keys.

import { InvalidError } from './errors.ts'

const utf8 = new TextEncoder()

/**
 * The bytes an `input` goes as: bytes as the list of their numbers, and any
 * other value as JSON.stringify writes it. `undefined` is refused rather than
 * read as no input, since a body that was never set would then match any.
 */
export function inputBytes(
	what: string,
	options: { input?: unknown } | undefined,
): Uint8Array | undefined {
	if (options === undefined || !('input' in options)) {
		return undefined
	}
	let json: string | undefined
	try {
		const { input } = options
		json = JSON.stringify(
			input instanceof ArrayBuffer
				? Array.from(new Uint8Array(input))
				: input instanceof Uint8Array
					? Array.from(input)
					: input,
		)
	} catch (err) {
		throw new InvalidError(`${what}: an input JSON cannot write: ${(err as Error).message}`)
	}
	if (json === undefined) {
		throw new InvalidError(
			`${what}: an input JSON cannot write: undefined, a function or a symbol; leave input out to ask with none`,
		)
	}
	return utf8.encode(json)
}
