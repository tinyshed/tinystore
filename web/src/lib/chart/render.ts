import type { Element, ElementContent } from 'hast'
import { s } from 'hastscript'

import type { Chart, Orientation, Series } from './parse'

/**
 * A chart as an SVG, drawn when the site is built. Like a diagram's, the SVG
 * names no colour: its classes take the site's tokens, so both themes draw it.
 * The last series is the one the chart is about, the release's own numbers, and
 * wears the accent; those before it are drawn in greys, as the landing page's
 * cards draw what TinyStore is compared with.
 */

// Geist Mono at 11.5px, as the stylesheet sets every word of a chart but its title
const monoWidth = 6.9
// Geist at 14px and weight 600, a little wider than its widest common letter, for the title's breaks
const titleWidth = 8.4
const titleLine = 20
const labelHeight = 16
const gap = 8

/** How wide a chart is drawn: the column's, and a phone's. */
export const widths = { wide: 760, narrow: 340 } as const

interface Box {
	left: number
	top: number
	width: number
	height: number
}

/**
 * The chart as an SVG element `width` units wide, turned `orientation`, its
 * description for those who cannot see it.
 */
export function renderChart(
	chart: Chart,
	description: string,
	width: number,
	orientation: Orientation = chart.orientation,
): Element {
	const header = headerOf(chart, width)
	const plot =
		orientation === 'vertical'
			? verticalPlot(chart, width, header.height)
			: horizontalPlot(chart, width, header.height)
	const height = Math.ceil(plot.height)
	return s(
		'svg.diagram.chart',
		{
			viewBox: `0 0 ${width} ${height}`,
			width,
			height,
			style: `width: min(100%, ${width}px)`,
			role: 'img',
			ariaLabel: description,
			xmlns: 'http://www.w3.org/2000/svg',
		},
		[...header.content, ...plot.content],
	)
}

/** The title, broken to the width, and a legend when there are several series. */
function headerOf(chart: Chart, width: number): { height: number; content: ElementContent[] } {
	const content: ElementContent[] = []
	let y = 0
	if (chart.title !== undefined) {
		for (const line of wrap(chart.title, Math.floor(width / titleWidth))) {
			y += titleLine
			content.push(s('text.chart-title', { x: 0, y: y - 5 }, line))
		}
		y += gap
	}
	if (chart.series.length > 1) {
		let x = 0
		y += labelHeight
		chart.series.forEach((series, index) => {
			const itemWidth = 18 + textWidth(series.name ?? '')
			if (x > 0 && x + itemWidth > width) {
				x = 0
				y += labelHeight + 4
			}
			content.push(legendItem(series, tone(chart, index), x, y - 4))
			x += itemWidth + 18
		})
		y += gap
	}
	return { height: y, content }
}

function legendItem(series: Series, className: string, x: number, y: number): Element {
	const mark =
		series.kind === 'bar'
			? s(`rect.chart-bar.${className}`, { x, y: y - 9, width: 10, height: 10, rx: 2 })
			: s(`path.chart-line.${className}`, { d: `M ${x} ${y - 4} h 12` })
	return s('g.chart-legend', [mark, s('text.chart-label', { x: x + 18, y }, series.name ?? '')])
}

/** Bars up, values along the left, categories along the bottom. */
function verticalPlot(
	chart: Chart,
	width: number,
	top: number,
): { height: number; content: ElementContent[] } {
	const values = valueScale(chart, width < widths.wide ? 4 : 6)
	const valueTexts = values.ticks.map(tick => format(tick, values.ticks))
	const valuesTitle = chart.values.title !== undefined ? labelHeight + 4 : 0
	const left = valuesTitle + Math.max(...valueTexts.map(textWidth)) + gap
	const categoriesTitle = chart.categories.title !== undefined ? labelHeight + 6 : 0
	const plotHeight = width < widths.wide ? 200 : 240
	// room above the highest bar for its value
	const box: Box = { left, top: top + labelHeight, width: width - left - 2, height: plotHeight }
	const bottom = box.top + box.height
	const count = chart.series[0]?.values.length ?? 0
	const slot = box.width / count
	const toY = linear(values.domain, [bottom, box.top])
	const toX = (index: number) => box.left + slot * (index + 0.5)

	const content: ElementContent[] = [
		...values.ticks.map((tick, index) =>
			gridline(tick === 0, box.left, toY(tick), box.left + box.width, toY(tick), [
				s(
					'text.chart-label.chart-tick',
					{ x: box.left - gap, y: toY(tick), textAnchor: 'end', dominantBaseline: 'central' },
					valueTexts[index] as string,
				),
			]),
		),
		...hits(chart, index => ({
			left: box.left + slot * index,
			top: box.top,
			width: slot,
			height: box.height,
		})),
		...categoryLabels(chart, slot, undefined, (index, text) =>
			s(
				'text.chart-label.chart-tick',
				{ x: toX(index), y: bottom + gap + 4, textAnchor: 'middle', dominantBaseline: 'hanging' },
				text,
			),
		),
		...bars(chart, slot, (bar, index) => {
			const start = toY(clamp(0, values.domain))
			const end = toY(bar.value)
			const center = toX(index) + bar.offset
			return {
				rect: rectOf(
					center - bar.thickness / 2,
					Math.min(start, end),
					bar.thickness,
					Math.abs(end - start),
				),
				label: {
					x: center,
					y: bar.value < 0 ? end + 4 : end - 4,
					textAnchor: 'middle',
					dominantBaseline: bar.value < 0 ? 'hanging' : 'auto',
				},
			}
		}),
		...lines(chart, (index, value) => [toX(index), toY(value)]),
	]
	let height = bottom + gap + 4 + labelHeight
	if (chart.categories.title !== undefined) {
		height += categoriesTitle
		content.push(
			s(
				'text.chart-label.chart-axis',
				{ x: box.left + box.width / 2, y: height - 4, textAnchor: 'middle' },
				chart.categories.title,
			),
		)
	}
	if (chart.values.title !== undefined) {
		const y = box.top + box.height / 2
		content.push(
			s(
				'text.chart-label.chart-axis',
				{
					x: 0,
					y,
					textAnchor: 'middle',
					dominantBaseline: 'hanging',
					transform: `rotate(-90 0 ${y})`,
				},
				chart.values.title,
			),
		)
	}
	return { height: height + 2, content }
}

/** Bars across, categories down the left, values along the bottom. */
function horizontalPlot(
	chart: Chart,
	width: number,
	top: number,
): { height: number; content: ElementContent[] } {
	const count = chart.series[0]?.values.length ?? 0
	const bands = chart.series.filter(series => series.kind === 'bar').length
	const thickness = bands > 1 ? 10 : 16
	const slot = Math.max(labelHeight + 10, bands * thickness + (bands - 1) * 2 + 14)
	const categoriesTitle = chart.categories.title !== undefined ? labelHeight + 4 : 0
	const left = categoriesTitle + Math.max(0, ...categoryTexts(chart).map(textWidth)) + gap + 2
	const values = valueScale(chart, width < widths.wide ? 4 : 6)
	const valueTexts = values.ticks.map(tick => format(tick, values.ticks))
	// room right of the longest bar for its value
	const right =
		Math.max(...chart.series.flatMap(series => series.values.map(value => textWidth(value.text)))) +
		gap
	const box: Box = { left, top, width: width - left - right, height: slot * count }
	const bottom = box.top + box.height
	const toX = linear(values.domain, [box.left, box.left + box.width])
	const toY = (index: number) => box.top + slot * (index + 0.5)

	const content: ElementContent[] = [
		...values.ticks.map((tick, index) =>
			gridline(tick === 0, toX(tick), box.top, toX(tick), bottom, [
				s(
					'text.chart-label.chart-tick',
					{ x: toX(tick), y: bottom + gap, textAnchor: 'middle', dominantBaseline: 'hanging' },
					valueTexts[index] as string,
				),
			]),
		),
		...hits(chart, index => ({
			left: box.left,
			top: box.top + slot * index,
			width: box.width,
			height: slot,
		})),
		...categoryLabels(chart, slot, labelHeight, (index, text) =>
			s(
				'text.chart-label.chart-tick',
				{ x: box.left - gap, y: toY(index), textAnchor: 'end', dominantBaseline: 'central' },
				text,
			),
		),
		...bars(
			chart,
			Number.POSITIVE_INFINITY,
			(bar, index) => {
				const start = toX(clamp(0, values.domain))
				const end = toX(bar.value)
				const center = toY(index) + bar.offset
				return {
					rect: rectOf(
						Math.min(start, end),
						center - bar.thickness / 2,
						Math.abs(end - start),
						bar.thickness,
					),
					label: {
						x: bar.value < 0 ? end - 6 : end + 6,
						y: center,
						textAnchor: bar.value < 0 ? 'end' : 'start',
						dominantBaseline: 'central',
					},
				}
			},
			thickness,
		),
		...lines(chart, (index, value) => [toX(value), toY(index)]),
	]
	let height = bottom + gap + labelHeight
	if (chart.values.title !== undefined) {
		height += labelHeight + 6
		content.push(
			s(
				'text.chart-label.chart-axis',
				{ x: box.left + box.width / 2, y: height - 4, textAnchor: 'middle' },
				chart.values.title,
			),
		)
	}
	if (chart.categories.title !== undefined) {
		const y = box.top + box.height / 2
		content.push(
			s(
				'text.chart-label.chart-axis',
				{
					x: 0,
					y,
					textAnchor: 'middle',
					dominantBaseline: 'hanging',
					transform: `rotate(-90 0 ${y})`,
				},
				chart.categories.title,
			),
		)
	}
	return { height: height + 2, content }
}

function gridline(
	zero: boolean,
	x1: number,
	y1: number,
	x2: number,
	y2: number,
	label: Element[],
): Element {
	return s('g', [
		s(zero ? 'path.chart-zero' : 'path.chart-grid', {
			d: `M ${round(x1)} ${round(y1)} L ${round(x2)} ${round(y2)}`,
		}),
		...label,
	])
}

/**
 * A category's place, invisible, which a pointer over it lights and whose
 * values `charts.ts` shows beside it: its name, then each series' value as
 * written and the tone it is drawn in.
 */
function hits(chart: Chart, placeOf: (index: number) => Box): Element[] {
	// a range's value alone does not say what it counts: 6 is `6 · documents, millions`
	const unit =
		'range' in chart.categories && chart.categories.title ? ` · ${chart.categories.title}` : ''
	return categoryNames(chart).map((name, index) => {
		const { left, top, width, height } = placeOf(index)
		const values = chart.series.map((series, at) => ({
			name: series.name ?? '',
			text: series.values[index]?.text ?? '',
			kind: series.kind,
			tone: tone(chart, at),
		}))
		return s('rect.chart-hit', {
			x: round(left),
			y: round(top),
			width: round(width),
			height: round(height),
			dataCategory: `${name}${unit}`,
			dataValues: JSON.stringify(values),
		})
	})
}

/** Each category's name: as written, or the value of a range it stands at. */
export function categoryNames(chart: Chart): string[] {
	if ('names' in chart.categories) return chart.categories.names
	const [low, high] = chart.categories.range
	const count = chart.series[0]?.values.length ?? 0
	return Array.from({ length: count }, (_, index) =>
		String(Number((count === 1 ? low : low + ((high - low) * index) / (count - 1)).toPrecision(6))),
	)
}

/**
 * The categories' names along their axis, every one that has room: a name
 * wider than its place shows every second, third… so that none runs into the
 * next. A range of numbers is named at its round values. Down the left, a
 * name takes its line's height and not its width.
 */
function categoryLabels(
	chart: Chart,
	slot: number,
	height: number | undefined,
	draw: (index: number, text: string) => Element,
): Element[] {
	if ('range' in chart.categories) {
		const [low, high] = chart.categories.range
		const count = chart.series[0]?.values.length ?? 1
		const across = slot * Math.max(count - 1, 1)
		const ticks = niceTicks(
			low,
			high,
			Math.max(2, Math.floor(across / (height === undefined ? 70 : 40))),
		).filter(tick => tick >= low && tick <= high)
		// a value stands where the range spreads its index: low at the first, high at the last
		const indexOf = (tick: number) =>
			count === 1 ? 0 : ((tick - low) / (high - low)) * (count - 1)
		return ticks.map(tick => draw(indexOf(tick), format(tick, ticks)))
	}
	const names = categoryTexts(chart)
	const widest = height ?? Math.max(...names.map(textWidth))
	const every = Math.max(1, Math.ceil((widest + gap) / slot))
	return names.flatMap((name, index) => (index % every === 0 ? [draw(index, name)] : []))
}

/** The categories' names, or a range's round values at their widest. */
function categoryTexts(chart: Chart): string[] {
	if ('names' in chart.categories) return chart.categories.names
	const [low, high] = chart.categories.range
	const ticks = niceTicks(low, high, 6)
	return ticks.map(tick => format(tick, ticks))
}

interface Bar {
	value: number
	text: string
	thickness: number
	/** from the middle of its category's place, so that a category's bars stand side by side */
	offset: number
}

interface Placed {
	rect: Element
	label: Record<string, string | number>
}

/**
 * Every bar series, a category's bars side by side in its place. A bar's value
 * stands at its end when every value has room there, and nowhere when one does
 * not: values that skip some read as though the others were missing.
 */
function bars(
	chart: Chart,
	slot: number,
	place: (bar: Bar, index: number) => Placed,
	fixed?: number,
): Element[] {
	const drawn = chart.series.flatMap((series, at) =>
		series.kind === 'bar' ? [{ series, at }] : [],
	)
	if (drawn.length === 0) return []
	const band = Math.min(slot * 0.72, 48 * drawn.length)
	const space = 2
	const thickness = fixed ?? (band - space * (drawn.length - 1)) / drawn.length
	const total = thickness * drawn.length + space * (drawn.length - 1)
	const roomy = drawn.every(({ series }) =>
		series.values.every(
			value => textWidth(value.text) <= (drawn.length > 1 ? thickness + space * 2 : slot - 4),
		),
	)
	return drawn.flatMap(({ series, at }, order) =>
		series.values.map((value, index) => {
			const offset = -total / 2 + order * (thickness + space) + thickness / 2
			const placed = place({ value: value.number, text: value.text, thickness, offset }, index)
			const className = tone(chart, at)
			placed.rect.properties.className = ['chart-bar', className]
			const label =
				roomy || fixed !== undefined
					? [s(`text.chart-label.chart-value.${className}`, placed.label, value.text)]
					: []
			return s('g', [placed.rect, ...label])
		}),
	)
}

/** Every line series, a dot at each value; its values written over them when it is the chart's only series. */
function lines(chart: Chart, point: (index: number, value: number) => [number, number]): Element[] {
	const labelled = chart.series.length === 1 && (chart.series[0]?.values.length ?? 0) <= 12
	return chart.series.flatMap((series, at) => {
		if (series.kind !== 'line') return []
		const className = tone(chart, at)
		const points = series.values.map((value, index) => point(index, value.number))
		const d = points
			.map(([x, y], index) => `${index === 0 ? 'M' : 'L'} ${round(x)} ${round(y)}`)
			.join(' ')
		return [
			s('g', [
				s(`path.chart-line.${className}`, { d }),
				...points.map(([x, y]) =>
					s(`circle.chart-dot.${className}`, { cx: round(x), cy: round(y), r: 3.5 }),
				),
				...(labelled
					? series.values.map((value, index) => {
							const [x, y] = points[index] as [number, number]
							return s(
								`text.chart-label.chart-value.${className}`,
								{ x: round(x), y: round(y - 10), textAnchor: 'middle' },
								value.text,
							)
						})
					: []),
			]),
		]
	})
}

/** The accent for the last series, the greys from the strongest for those before it. */
function tone(chart: Chart, index: number): string {
	const fromLast = chart.series.length - 1 - index
	return fromLast === 0 ? 'chart-accent' : `chart-grey-${fromLast}`
}

/**
 * The values' range and its round ticks: the author's range as written, or
 * one from zero, which a bar is measured from, to the farthest value, rounded
 * out to a tick.
 */
function valueScale(chart: Chart, most: number): { domain: [number, number]; ticks: number[] } {
	const numbers = chart.series.flatMap(series => series.values.map(value => value.number))
	const given = chart.values.range
	let low = given?.[0] ?? Math.min(0, ...numbers)
	let high = given?.[1] ?? Math.max(0, ...numbers)
	if (low === high) high = low + 1
	const ticks = niceTicks(low, high, most)
	if (given === undefined) {
		low = Math.min(low, ticks[0] as number)
		high = Math.max(high, ticks.at(-1) as number)
	}
	const domain: [number, number] = [low, high]
	return { domain, ticks: ticks.filter(tick => tick >= low && tick <= high) }
}

/** Ticks a round step apart, 1, 2, 2.5 or 5 times a power of ten, covering low to high in `most` steps or fewer. */
export function niceTicks(low: number, high: number, most: number): number[] {
	const rough = (high - low) / Math.max(most, 1)
	const power = 10 ** Math.floor(Math.log10(rough))
	const step = ([1, 2, 2.5, 5, 10].find(multiple => multiple * power >= rough) ?? 10) * power
	const first = Math.floor(low / step + 1e-9) * step
	const ticks: number[] = []
	for (let tick = first; tick < high + step - 1e-9; tick += step) {
		ticks.push(Number(tick.toPrecision(12)))
	}
	return ticks
}

/** A tick's number with as many decimals as its step needs, its thousands grouped. */
export function format(value: number, ticks: number[]): string {
	const decimals = Math.max(
		...ticks.map(tick => {
			const text = String(tick)
			return text.includes('.') ? (text.split('.')[1]?.length ?? 0) : 0
		}),
	)
	return value.toLocaleString('en-US', {
		minimumFractionDigits: decimals,
		maximumFractionDigits: decimals,
	})
}

function linear(domain: [number, number], range: [number, number]): (value: number) => number {
	const [d0, d1] = domain
	const [r0, r1] = range
	return value => r0 + ((value - d0) / (d1 - d0)) * (r1 - r0)
}

function clamp(value: number, [low, high]: [number, number]): number {
	return Math.min(Math.max(value, low), high)
}

function rectOf(x: number, y: number, width: number, height: number): Element {
	// a value of zero still shows where it stands
	const shown = Math.max(height, 1)
	const across = Math.max(width, 1)
	return s('rect', {
		x: round(x),
		y: round(y),
		width: round(across),
		height: round(shown),
		rx: Math.min(3, across / 2, shown / 2),
	})
}

const textWidth = (text: string) => [...text].length * monoWidth
const round = (value: number) => Math.round(value * 10) / 10

/** Words broken into lines of `most` characters, never inside a word. */
function wrap(text: string, most: number): string[] {
	const lines: string[] = []
	let line = ''
	for (const word of text.split(/\s+/)) {
		if (line !== '' && line.length + 1 + word.length > most) {
			lines.push(line)
			line = word
		} else {
			line = line === '' ? word : `${line} ${word}`
		}
	}
	if (line !== '') lines.push(line)
	return lines
}
