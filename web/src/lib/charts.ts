import type { Attachment } from 'svelte/attachments'

interface Shown {
	name: string
	text: string
	kind: 'bar' | 'line'
	tone: string
}

/**
 * Shows a category's values beside the pointer over a chart of HTML that
 * arrives through {@html}: the build drew each category's place as an
 * invisible `rect.chart-hit` holding its name and values, and this lights the
 * one under the pointer, or under a finger's tap, and writes them in a card.
 */
export function charts(html: string): Attachment<HTMLElement> {
	return node => {
		void html
		const tip = document.createElement('div')
		tip.className = 'chart-tip'
		tip.hidden = true
		tip.setAttribute('role', 'tooltip')
		let lit: SVGRectElement | undefined

		const hide = () => {
			lit?.classList.remove('lit')
			lit = undefined
			tip.hidden = true
		}
		const show = (event: PointerEvent) => {
			const hit = (event.target as Element | null)?.closest<SVGRectElement>('rect.chart-hit')
			if (hit === null || hit === undefined) return hide()
			if (hit !== lit) {
				lit?.classList.remove('lit')
				hit.classList.add('lit')
				lit = hit
				fill(tip, hit)
			}
			if (!tip.isConnected) document.body.append(tip)
			tip.hidden = false
			place(tip, event.clientX, event.clientY)
		}
		// a pointer anywhere but over a chart's place puts the card away, and so does a pointer
		// that leaves the window; a finger's tap elsewhere is a pointer down elsewhere
		const away = (event: PointerEvent) => {
			if (!(event.target as Element | null)?.closest('rect.chart-hit')) hide()
		}
		node.addEventListener('pointermove', show)
		node.addEventListener('pointerdown', show)
		document.addEventListener('pointermove', away)
		document.addEventListener('pointerdown', away)
		document.documentElement.addEventListener('pointerleave', hide)
		window.addEventListener('scroll', hide, { passive: true })
		return () => {
			node.removeEventListener('pointermove', show)
			node.removeEventListener('pointerdown', show)
			document.removeEventListener('pointermove', away)
			document.removeEventListener('pointerdown', away)
			document.documentElement.removeEventListener('pointerleave', hide)
			window.removeEventListener('scroll', hide)
			tip.remove()
		}
	}
}

function fill(tip: HTMLElement, hit: SVGRectElement): void {
	const values = JSON.parse(hit.dataset.values ?? '[]') as Shown[]
	const title = document.createElement('span')
	title.className = 'chart-tip-title'
	title.textContent = hit.dataset.category ?? ''
	const rows = values.flatMap(value => {
		const mark = document.createElement('span')
		mark.className = `chart-tip-mark ${value.kind} ${value.tone}`
		const name = document.createElement('span')
		name.textContent = value.name
		const text = document.createElement('span')
		text.className = 'chart-tip-value'
		text.textContent = value.text
		return [mark, name, text]
	})
	tip.replaceChildren(title, ...rows)
}

/** Beside the pointer, turned to whichever side of it the screen has room on. */
function place(tip: HTMLElement, x: number, y: number): void {
	const { width, height } = tip.getBoundingClientRect()
	const offset = 14
	const left = x + offset + width > window.innerWidth ? x - offset - width : x + offset
	const top = y - offset - height < 0 ? y + offset : y - offset - height
	tip.style.left = `${Math.max(4, left)}px`
	tip.style.top = `${Math.max(4, top)}px`
}
