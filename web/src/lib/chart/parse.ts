/**
 * A chart: a ```mermaid fence of an `xychart-beta`, which GitHub draws as it
 * is and the site draws in its own colours when it is built.
 *
 *     xychart-beta                                  bars up; `xychart-beta horizontal`, bars across
 *       title "Counting a day of events, ms"        a title, optional
 *       x-axis [0.13, 0.14]                         the categories, one a value of each series
 *       x-axis "rows" 0 --> 1000000                 or a range the values spread over evenly
 *       y-axis "ms" 0 --> 800                       the values' title and range, both optional
 *       bar "before" [670, 812]                     a series of bars, named for the legend
 *       line "after" [0.4, 0.5]                     a series drawn as a line
 *
 * Only this much of Mermaid is read: a line it does not know fails the page
 * rather than drawing something other than what GitHub draws.
 */

export type Orientation = 'vertical' | 'horizontal'
export type Kind = 'bar' | 'line'

/** A value as written, so that a label shows `0.40` where the author wrote it. */
export interface Value {
	number: number
	text: string
}

export interface Series {
	kind: Kind
	/** the legend's name for it, which every series of a chart of several has */
	name?: string
	values: Value[]
}

/** The axis the series run along: named categories, or a range the values spread over evenly. */
export type Categories =
	| { title?: string; names: string[] }
	| { title?: string; range: [number, number] }

export interface Chart {
	orientation: Orientation
	title?: string
	categories: Categories
	values: { title?: string; range?: [number, number] }
	series: Series[]
}

export class ChartError extends Error {
	constructor(
		readonly line: number,
		message: string,
	) {
		super(`chart line ${line}: ${message}`)
	}
}

// past four series a reader matches colours to the legend rather than reads the chart
const mostSeries = 4

export function isChart(source: string): boolean {
	return /^xychart(-beta)?\b/.test(firstLine(source).text)
}

export function parseChart(source: string): Chart {
	const lines = source.split('\n')
	const header = firstLine(source)
	const start = /^xychart-beta(?:\s+(horizontal|vertical))?$/.exec(header.text)
	if (start === null) {
		throw new ChartError(
			header.at,
			'a chart starts with `xychart-beta`, or `xychart-beta horizontal`',
		)
	}
	let title: string | undefined
	let categories: Categories | undefined
	let values: Chart['values'] | undefined
	const series: Series[] = []

	for (let index = header.at; index < lines.length; index++) {
		const line = (lines[index] ?? '').trim()
		const at = index + 1
		if (line === '' || line.startsWith('%%')) continue
		const [keyword = '', rest = ''] = split(line)
		const tokens = tokenize(rest, at)
		switch (keyword) {
			case 'title':
				title = once(title, at, 'title', text(tokens, at, 'a title'))
				break
			case 'x-axis':
				categories = once(categories, at, 'x-axis', categoriesOf(tokens, at))
				break
			case 'y-axis':
				values = once(values, at, 'y-axis', valuesOf(tokens, at))
				break
			case 'bar':
			case 'line':
				series.push(seriesOf(keyword, tokens, at))
				break
			default:
				throw new ChartError(
					at,
					`${JSON.stringify(keyword)} is not a line of a chart: title, x-axis, y-axis, bar or line`,
				)
		}
	}
	return checked(
		{
			orientation: (start[1] as Orientation | undefined) ?? 'vertical',
			title,
			categories: categories ?? missing(header.at, 'a chart names its x-axis'),
			values: values ?? {},
			series,
		},
		lines.length,
	)
}

/** What a chart must hold that no single line of it says. */
function checked(chart: Chart, last: number): Chart {
	if (chart.series.length === 0) throw new ChartError(last, 'a chart draws a `bar` or a `line`')
	if (chart.series.length > mostSeries) {
		throw new ChartError(last, `a chart draws ${mostSeries} series at most`)
	}
	if (chart.series.length > 1 && chart.series.some(series => series.name === undefined)) {
		throw new ChartError(
			last,
			'every series of a chart of several is named, `bar "before" [...]`, for its legend',
		)
	}
	const count = chart.series[0]?.values.length ?? 0
	if (chart.series.some(series => series.values.length !== count)) {
		throw new ChartError(last, 'every series has as many values as the others')
	}
	if ('names' in chart.categories && chart.categories.names.length !== count) {
		throw new ChartError(
			last,
			`the x-axis names ${chart.categories.names.length} categories and a series has ${count} values`,
		)
	}
	const range = chart.values.range
	if (range !== undefined) {
		const outside = chart.series
			.flatMap(series => series.values)
			.find(value => value.number < range[0] || value.number > range[1])
		if (outside !== undefined) {
			throw new ChartError(
				last,
				`${outside.text} is outside the y-axis, ${range[0]} --> ${range[1]}`,
			)
		}
	}
	return chart
}

function firstLine(source: string): { text: string; at: number } {
	const lines = source.split('\n')
	const index = lines.findIndex(line => line.trim() !== '' && !line.trim().startsWith('%%'))
	return { text: (lines[index] ?? '').trim(), at: index + 1 }
}

function split(line: string): [string, string] {
	const space = line.search(/\s/)
	return space < 0 ? [line, ''] : [line.slice(0, space), line.slice(space).trim()]
}

function once<T>(known: T | undefined, at: number, what: string, value: T): T {
	if (known !== undefined) throw new ChartError(at, `a chart has one ${what}`)
	return value
}

function missing(at: number, message: string): never {
	throw new ChartError(at, message)
}

type Token =
	| { kind: 'text'; value: string; quoted: boolean }
	| { kind: 'number'; value: Value }
	| { kind: '[' | ']' | ',' | '-->' }

function tokenize(text: string, at: number): Token[] {
	const tokens: Token[] = []
	let rest = text.trim()
	while (rest !== '') {
		const quoted = /^"([^"]*)"/.exec(rest)
		const number = /^-?\d+(?:\.\d+)?(?=[\s,\]]|-->|$)/.exec(rest)
		const mark = /^(-->|\[|\]|,)/.exec(rest)
		const word = /^[^\s,[\]"]+/.exec(rest)
		if (quoted) {
			tokens.push({ kind: 'text', value: quoted[1] as string, quoted: true })
			rest = rest.slice(quoted[0].length)
		} else if (number) {
			tokens.push({ kind: 'number', value: { number: Number(number[0]), text: number[0] } })
			rest = rest.slice(number[0].length)
		} else if (mark) {
			tokens.push({ kind: mark[0] as '[' | ']' | ',' | '-->' })
			rest = rest.slice(mark[0].length)
		} else if (word) {
			tokens.push({ kind: 'text', value: word[0], quoted: false })
			rest = rest.slice(word[0].length)
		} else {
			throw new ChartError(at, `${JSON.stringify(rest.slice(0, 12))} has no closing quote`)
		}
		rest = rest.trimStart()
	}
	return tokens
}

/** A title: one quoted text, or the words of the line as they are. */
function text(tokens: Token[], at: number, what: string): string {
	const [first] = tokens
	if (tokens.length === 1 && first?.kind === 'text' && first.quoted) return first.value
	if (tokens.length > 0 && tokens.every(token => token.kind === 'text' && !token.quoted)) {
		return tokens.map(token => (token.kind === 'text' ? token.value : '')).join(' ')
	}
	throw new ChartError(at, `${what} is a quoted text, "like this"`)
}

/** An axis's title before what follows it, quoted or a single word. */
function axisTitle(tokens: Token[]): [string | undefined, Token[]] {
	const [first, ...rest] = tokens
	return first?.kind === 'text' ? [first.value, rest] : [undefined, tokens]
}

function categoriesOf(tokens: Token[], at: number): Categories {
	const [title, rest] = axisTitle(tokens)
	if (rest[0]?.kind === '[') {
		const names = list(rest, at, 'the x-axis').map(token =>
			token.kind === 'text' ? token.value : token.kind === 'number' ? token.value.text : '',
		)
		return { title, names }
	}
	const range = rangeOf(rest)
	if (range === undefined) {
		throw new ChartError(at, 'the x-axis is `[a, b, c]` or a range, `0 --> 100`')
	}
	return { title, range }
}

function valuesOf(tokens: Token[], at: number): Chart['values'] {
	const [title, rest] = axisTitle(tokens)
	if (rest.length === 0) return { title }
	const range = rangeOf(rest)
	if (range === undefined)
		throw new ChartError(at, 'the y-axis is its title and a range, `0 --> 100`')
	return { title, range }
}

function rangeOf(tokens: Token[]): [number, number] | undefined {
	const [low, arrow, high] = tokens
	if (tokens.length !== 3 || low?.kind !== 'number' || arrow?.kind !== '-->') return undefined
	if (high?.kind !== 'number' || high.value.number <= low.value.number) return undefined
	return [low.value.number, high.value.number]
}

function seriesOf(kind: Kind, tokens: Token[], at: number): Series {
	const [name, rest] = axisTitle(tokens)
	const values = list(rest, at, `a ${kind}`).map(token => {
		if (token.kind !== 'number') {
			const written = token.kind === 'text' ? token.value : token.kind
			throw new ChartError(at, `a ${kind}'s values are numbers, not ${JSON.stringify(written)}`)
		}
		return token.value
	})
	if (values.length === 0) throw new ChartError(at, `a ${kind} has a value at least`)
	return { kind, ...(name !== undefined ? { name } : {}), values }
}

/** `[a, b, c]`, the whole of what is left of the line. */
function list(tokens: Token[], at: number, what: string): Token[] {
	if (tokens[0]?.kind !== '[' || tokens.at(-1)?.kind !== ']') {
		throw new ChartError(at, `${what} is a list in brackets, [a, b, c]`)
	}
	const items: Token[] = []
	const inside = tokens.slice(1, -1)
	for (let index = 0; index < inside.length; index += 2) {
		const item = inside[index]
		const comma = inside[index + 1]
		if (item === undefined || item.kind === ',' || item.kind === '[' || item.kind === ']') {
			throw new ChartError(at, `${what} has an empty place in its list`)
		}
		if (comma !== undefined && comma.kind !== ',') {
			throw new ChartError(at, `${what}'s items are separated by commas`)
		}
		if (comma !== undefined && index + 2 >= inside.length) {
			throw new ChartError(at, `${what}'s list ends with a comma`)
		}
		items.push(item)
	}
	return items
}
