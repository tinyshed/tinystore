import { describe, expect, test } from 'bun:test'
import { join } from 'node:path'
import type { Element } from 'hast'
import { toHtml } from 'hast-util-to-html'

import { drawDiagrams } from '../content/diagram'
import { fencesOf, mermaidFences } from '../diagram/fences'
import { ChartError, isChart, parseChart } from './parse'
import { format, niceTicks, renderChart, widths } from './render'

const docs = join(import.meta.dir, '../../../../docs')
const kitchenSink = join(import.meta.dir, '../../../kitchen-sink.md')

describe('a chart', () => {
	test('reads a title, both axes and named series as GitHub draws them', () => {
		const chart = parseChart(
			[
				'%% a comment',
				'xychart-beta',
				'  title "Counting a day, ms"',
				'  x-axis "release" [0.13, "0.14 rc", next]',
				'  y-axis "ms" -100 --> 900',
				'  bar "before" [670, 812, 790]',
				'  line "after" [0.40, 96, -1.5]',
			].join('\n'),
		)
		expect(chart).toEqual({
			orientation: 'vertical',
			title: 'Counting a day, ms',
			categories: { title: 'release', names: ['0.13', '0.14 rc', 'next'] },
			values: { title: 'ms', range: [-100, 900] },
			series: [
				{
					kind: 'bar',
					name: 'before',
					values: [
						{ number: 670, text: '670' },
						{ number: 812, text: '812' },
						{ number: 790, text: '790' },
					],
				},
				{
					kind: 'line',
					name: 'after',
					values: [
						{ number: 0.4, text: '0.40' },
						{ number: 96, text: '96' },
						{ number: -1.5, text: '-1.5' },
					],
				},
			],
		})
	})

	test('reads bars across, a range for its x-axis and a series without a name', () => {
		const chart = parseChart('xychart-beta horizontal\n  x-axis rows 1 --> 3\n  bar [1, 2, 3]')
		expect(chart.orientation).toBe('horizontal')
		expect(chart.categories).toEqual({ title: 'rows', range: [1, 3] })
		expect(chart.series[0]?.name).toBeUndefined()
	})

	test('is told from a flowchart by its first line', () => {
		expect(isChart('\n%% note\nxychart-beta\n  bar [1]')).toBe(true)
		expect(isChart('flowchart LR\n  a --> b')).toBe(false)
	})

	test('refuses what GitHub would draw otherwise, naming the line', () => {
		const refused = (source: string) => {
			try {
				parseChart(source)
			} catch (error) {
				if (error instanceof ChartError) return error.message
				throw error
			}
			throw new Error('parsed')
		}
		expect(refused('xychart\n  bar [1]')).toBe(
			'chart line 1: a chart starts with `xychart-beta`, or `xychart-beta horizontal`',
		)
		expect(refused('xychart-beta\n  x-axis [a]\n  area [1]')).toContain('chart line 3: "area"')
		expect(refused('xychart-beta\n  bar [1]')).toBe('chart line 1: a chart names its x-axis')
		expect(refused('xychart-beta\n  x-axis [a, b]\n  bar [1]')).toContain(
			'the x-axis names 2 categories and a series has 1 values',
		)
		expect(refused('xychart-beta\n  x-axis [a]\n  bar "x" [1]\n  line [2]')).toContain(
			'every series of a chart of several is named',
		)
		expect(refused('xychart-beta\n  x-axis [a]\n  y-axis 0 --> 10\n  bar [11]')).toContain(
			'11 is outside the y-axis, 0 --> 10',
		)
		expect(refused('xychart-beta\n  x-axis [a, b]\n  bar [1, x]')).toContain(
			'chart line 3: a bar\'s values are numbers, not "x"',
		)
		expect(refused('xychart-beta\n  x-axis [a, b]\n  bar [1 2]')).toContain('separated by commas')
		expect(refused('xychart-beta\n  x-axis 10 --> 1\n  bar [1]')).toContain('chart line 2')
		expect(refused('xychart-beta\n  title "a\n  x-axis [a]\n  bar [1]')).toContain(
			'has no closing quote',
		)
		const five = Array.from({ length: 5 }, (_, at) => `  bar "s${at}" [1]`).join('\n')
		expect(refused(`xychart-beta\n  x-axis [a]\n${five}`)).toContain('4 series at most')
	})
})

describe('its scale', () => {
	test('steps 1, 2, 2.5 or 5 times a power of ten, covering the values', () => {
		expect(niceTicks(0, 1240, 6)).toEqual([0, 250, 500, 750, 1000, 1250])
		expect(niceTicks(0, 2.72, 6)).toEqual([0, 0.5, 1, 1.5, 2, 2.5, 3])
		expect(niceTicks(-3, 7, 5)).toEqual([-4, -2, 0, 2, 4, 6, 8])
	})

	test('writes a tick with the decimals its step needs and its thousands grouped', () => {
		expect([0, 0.5, 1].map(tick => format(tick, [0, 0.5, 1]))).toEqual(['0.0', '0.5', '1.0'])
		expect(format(1250, [0, 1250])).toBe('1,250')
	})
})

describe('every chart of the docs and the kitchen sink', () => {
	const all = [...mermaidFences(docs), ...fencesOf(kitchenSink, join(kitchenSink, '..'))].filter(
		fence => isChart(fence.source),
	)

	test('there are charts to check', () => {
		expect(all.length).toBeGreaterThanOrEqual(3)
	})

	for (const { where, source } of all) {
		test(`${where}: draws at both widths, every number a number and every value in its place`, () => {
			const chart = parseChart(source)
			for (const [width, orientation] of [
				[widths.wide, chart.orientation],
				[widths.narrow, 'horizontal'],
			] as const) {
				const svg = renderChart(chart, 'a chart', width, orientation)
				const html = toHtml(svg)
				expect(html).not.toMatch(/NaN|Infinity|undefined/)
				const places = hits(svg)
				expect(places).toHaveLength(chart.series[0]?.values.length ?? 0)
				for (const place of places) {
					const { x, y, width: across, height } = place.properties
					expect(Number(x)).toBeGreaterThanOrEqual(0)
					expect(Number(y)).toBeGreaterThanOrEqual(0)
					expect(Number(x) + Number(across)).toBeLessThanOrEqual(width + 0.5)
					expect(Number(height)).toBeGreaterThan(0)
				}
			}
		})
	}
})

describe('a page with a chart', () => {
	test('names a chart that does not parse as a problem of the page, which fails the build', async () => {
		const problems: string[] = []
		const source = 'xychart-beta\n  bar [1]'
		const drawn = await drawDiagrams(
			{ type: 'root', children: [{ type: 'code', lang: 'mermaid', value: source }] },
			problems,
		)
		expect(problems).toEqual(['chart line 1: a chart names its x-axis'])
		expect(drawn.get(source)?.properties.className).toContain('diagram-broken')
	})

	test('draws it twice, bars across for a phone, each category holding its values for a pointer', async () => {
		const source = fencesOf(kitchenSink, docs).find(fence => isChart(fence.source))?.source ?? ''
		const drawn = await drawDiagrams(
			{ type: 'root', children: [{ type: 'code', lang: 'mermaid', value: source }] },
			[],
		)
		const figure = drawn.get(source)
		const svgs = figure?.children.filter(
			(child): child is Element => child.type === 'element' && child.tagName === 'svg',
		)
		expect(svgs).toHaveLength(2)
		const [first] = hits(svgs?.[0] as Element)
		expect(first?.properties.dataCategory).toBe('count')
		expect(JSON.parse(String(first?.properties.dataValues))).toEqual([
			{ name: 'before', text: '670', kind: 'bar', tone: 'chart-grey-1' },
			{ name: 'after', text: '0.4', kind: 'bar', tone: 'chart-accent' },
		])
		expect(String(svgs?.[0]?.properties.ariaLabel)).toStartWith(
			'A chart, Four reads, ms (made-up numbers): count: before 670 ms, after 0.4 ms;',
		)
	})
})

function hits(svg: Element): Element[] {
	const found: Element[] = []
	const walk = (node: Element) => {
		for (const child of node.children) {
			if (child.type !== 'element') continue
			const classes = child.properties.className
			if (Array.isArray(classes) && classes.includes('chart-hit')) found.push(child)
			walk(child)
		}
	}
	walk(svg)
	return found
}
