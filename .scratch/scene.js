/*
 * A scene: a short animation written as text in a ```scene fence.
 *
 *     actor app  "Your app"  at 10,50 icon=app      who is on stage, where (percent), and how it looks
 *     link app core                                  a cable between two actors
 *     set disk "k7q2: no value"                      an actor's line of state; `add` appends one
 *     mark us home                                   home, copy, down: a badge and a halo
 *
 *     step "Your app calls set."                     each step is a caption and what happens under it
 *       send app -> core "set"                       a packet flies along an arc; `lost`, `color=ok`
 *       & send app -> disk "x"                       `&` runs with the action before it
 *       pulse core | say app "ok ✓" | cut us eu | strike us "line" | wait 400
 *
 * GitHub shows the fence as this text, and an agent reads it as text; the site plays it.
 */
const SCENE = (() => {
	const svgNS = 'http://www.w3.org/2000/svg'
	const ease = t => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2)
	const out = t => 1 - Math.pow(1 - t, 3)
	const reduced = () => matchMedia('(prefers-reduced-motion: reduce)').matches

	// --- the text ---------------------------------------------------------------
	function parse(text) {
		const scene = { actors: {}, order: [], links: [], setup: [], steps: [] }
		let step = null
		for (const raw of text.split('\n')) {
			const line = raw.trim()
			if (line === '' || line.startsWith('#')) continue
			const together = line.startsWith('&')
			const words = tokens(together ? line.slice(1).trim() : line)
			const verb = words[0]
			if (verb === 'actor') {
				const [, id, label] = words
				const at = words[words.indexOf('at') + 1].split(',').map(Number)
				const opts = options(words)
				scene.actors[id] = { id, label, x: at[0], y: at[1], icon: opts.icon ?? 'box' }
				scene.order.push(id)
				continue
			}
			if (verb === 'step') {
				step = { caption: words[1], actions: [] }
				scene.steps.push(step)
				continue
			}
			const action = { verb, together, words, opts: options(words) }
			if (verb === 'send') Object.assign(action, { from: words[1], to: words[3], label: words[4] ?? '' })
			else Object.assign(action, { a: words[1], b: words[2] })
			;(step ? step.actions : scene.setup).push(action)
		}
		return scene
	}

	function tokens(line) {
		return [...line.matchAll(/"([^"]*)"|(\S+)/g)].map(m => m[1] ?? m[2])
	}

	function options(words) {
		const o = {}
		for (const w of words) {
			const m = /^(\w+)=(.+)$/.exec(w)
			if (m) o[m[1]] = m[2]
			else if (w === 'lost' || w === 'ghost' || w === 'slow') o[w] = true
		}
		return o
	}

	// --- what persists: badges, lines, cables -------------------------------------
	function initial(scene) {
		const st = { actor: {}, links: {} }
		for (const id of scene.order) st.actor[id] = { lines: [], badge: null }
		return st
	}

	const key = (a, b) => [a, b].sort().join('|')

	function apply(st, act) {
		const a = st.actor[act.a]
		switch (act.verb) {
			case 'set': a.lines = [{ text: act.b }]; break
			case 'add': a.lines.push({ text: act.b, fresh: true }); break
			case 'strike': for (const l of a.lines) if (l.text === act.b) l.struck = true; break
			case 'mark': a.badge = act.b === 'copy' ? 'copy' : act.b; break
			case 'link': st.links[key(act.a, act.b)] = { a: act.a, b: act.b, cut: false }; break
			case 'cut': { const l = st.links[key(act.a, act.b)]; if (l) l.cut = true; break }
		}
	}

	// --- the player -------------------------------------------------------------------
	class Player {
		constructor(root, text) {
			this.scene = parse(text)
			this.root = root
			this.at = 0
			this.run = 0
			this.playing = false
			root.innerHTML = `
				<div class="sc-stage"><div class="sc-bar"><i></i></div><svg xmlns="${svgNS}"></svg></div>
				<div class="sc-foot">
					<button class="sc-play" aria-label="Play">▶</button>
					<div class="sc-cap" aria-live="polite"><span class="sc-n"></span><p></p></div>
					<div class="sc-dots"></div>
				</div>`
			this.svg = root.querySelector('svg')
			this.bar = root.querySelector('.sc-bar i')
			root.querySelector('.sc-play').onclick = () => (this.playing ? this.pause() : this.play())
			this.dots = root.querySelector('.sc-dots')
			this.dots.innerHTML = this.scene.steps.map((_, i) => `<button aria-label="Step ${i + 1}"></button>`).join('')
			this.dots.querySelectorAll('button').forEach((b, i) => (b.onclick = () => this.go(i, true)))
			new ResizeObserver(() => this.layout()).observe(root)
			new IntersectionObserver(es => es.forEach(e => {
				if (e.isIntersecting && !this.started) { this.started = true; this.play() }
			}), { threshold: 0.5 }).observe(root)
			this.layout()
		}

		layout() {
			const tall = this.root.clientWidth < 560
			if (tall === this.tall && this.svg.childNodes.length) return
			this.tall = tall
			this.W = tall ? 440 : 1000
			this.H = tall ? 900 : 440
			this.svg.setAttribute('viewBox', `0 0 ${this.W} ${this.H}`)
			this.paint(this.stateBefore(this.at))
			this.caption()
		}

		pos(id) {
			const a = this.scene.actors[id]
			return this.tall ? { x: (a.y / 100) * this.W, y: (a.x / 100) * this.H } : { x: (a.x / 100) * this.W, y: (a.y / 100) * this.H }
		}

		stateBefore(i) {
			const st = initial(this.scene)
			for (const act of this.scene.setup) apply(st, act)
			for (const step of this.scene.steps.slice(0, i)) for (const act of step.actions) apply(st, act)
			for (const a of Object.values(st.actor)) for (const l of a.lines) l.fresh = false
			return st
		}

		// the still picture: cables, then actors, then a layer for what moves
		paint(st) {
			this.state = st
			const links = Object.values(st.links).map(l => this.cable(l)).join('')
			const actors = this.scene.order.map(id => this.actor(id, st.actor[id])).join('')
			this.svg.innerHTML = `<g class="sc-links">${links}</g><g class="sc-actors">${actors}</g><g class="sc-fx"></g>`
			this.fx = this.svg.querySelector('.sc-fx')
		}

		cable(l) {
			const p = this.pos(l.a), q = this.pos(l.b)
			const mx = (p.x + q.x) / 2, my = (p.y + q.y) / 2
			return `<g class="sc-cable ${l.cut ? 'cut' : ''}" data-k="${key(l.a, l.b)}"><line x1="${p.x}" y1="${p.y}" x2="${q.x}" y2="${q.y}"/>
				${l.cut ? `<g transform="translate(${mx} ${my})"><circle r="17"/><text y="6" text-anchor="middle">✂</text></g>` : ''}</g>`
		}

		actor(id, s) {
			const p = this.pos(id), a = this.scene.actors[id]
			const badge = s.badge === 'home' ? ['home', '★ HOME'] : s.badge === 'down' ? ['down', 'CUT OFF'] : s.badge === 'copy' ? ['copy', 'COPY'] : null
			const lines = s.lines.slice(-3).map((l, i) =>
				`<text class="sc-line ${l.struck ? 'struck' : ''} ${l.fresh ? 'fresh' : ''}" y="${68 + i * 18}" text-anchor="middle">${esc(l.text)}</text>`).join('')
			return `<g class="sc-actor ${s.badge ?? ''}" data-id="${id}" transform="translate(${p.x} ${p.y})">
				${s.badge === 'home' ? '<circle class="sc-halo" r="54"/>' : ''}
				<g class="sc-tile"><rect x="-34" y="-34" width="68" height="68" rx="18"/>${icon(a.icon)}</g>
				${badge ? `<g class="sc-badge ${badge[0]}" transform="translate(0 -50)"><rect x="-${badge[1].length * 4 + 12}" y="-11" width="${badge[1].length * 8 + 24}" height="22" rx="11"/><text y="4" text-anchor="middle">${badge[1]}</text></g>` : ''}
				<text class="sc-label" y="52" text-anchor="middle">${esc(a.label)}</text>
				${lines}
			</g>`
		}

		caption() {
			const step = this.scene.steps[this.at]
			const cap = this.root.querySelector('.sc-cap')
			cap.querySelector('.sc-n').textContent = `${this.at + 1} / ${this.scene.steps.length}`
			cap.querySelector('p').textContent = step.caption
			cap.classList.remove('in'); void cap.offsetWidth; cap.classList.add('in')
			this.dots.querySelectorAll('button').forEach((b, i) => {
				b.classList.toggle('done', i < this.at)
				b.toggleAttribute('aria-current', i === this.at)
			})
		}

		play() {
			this.playing = true
			this.root.querySelector('.sc-play').textContent = '❚❚'
			if (this.finished) { this.finished = false; this.go(0, true); return }
			this.go(this.at, true)
		}

		pause() {
			this.playing = false
			this.run++
			this.root.querySelector('.sc-play').textContent = '▶'
			this.paint(this.stateBefore(this.at + 1))
			this.bar.style.width = '100%'
		}

		async go(i, animate) {
			const run = ++this.run
			this.at = i
			this.paint(this.stateBefore(i))
			this.caption()
			if (!animate) return
			if (!this.playing) { this.playing = true; this.root.querySelector('.sc-play').textContent = '❚❚' }
			const step = this.scene.steps[i]
			const groups = []
			for (const act of step.actions) act.together && groups.length ? groups.at(-1).push(act) : groups.push([act])
			const total = groups.length
			for (const [g, group] of groups.entries()) {
				this.bar.style.width = `${(g / total) * 100}%`
				await Promise.all(group.map(act => this.act(act, run)))
				if (run !== this.run) return
			}
			this.bar.style.width = '100%'
			await this.sleep(Math.max(1600, step.caption.length * 38), run)
			if (run !== this.run) return
			if (i + 1 < this.scene.steps.length) this.go(i + 1, true)
			else { this.finished = true; this.playing = false; this.root.querySelector('.sc-play').textContent = '↻' }
		}

		sleep(ms, run) {
			return new Promise(r => setTimeout(() => r(run === this.run), reduced() ? Math.min(ms, 300) : ms))
		}

		tween(ms, draw, run) {
			if (reduced()) ms = 1
			return new Promise(resolve => {
				const t0 = performance.now()
				const frame = now => {
					if (run !== this.run) return resolve(false)
					const t = Math.min(1, (now - t0) / ms)
					draw(t)
					t < 1 ? requestAnimationFrame(frame) : resolve(true)
				}
				requestAnimationFrame(frame)
			})
		}

		async act(act, run) {
			switch (act.verb) {
				case 'send': return this.send(act, run)
				case 'pulse': return this.pulse(act.a, run)
				case 'say': return this.say(act, run)
				case 'wait': return this.sleep(Number(act.a), run)
				default: {
					// a change that persists, shown with a small flourish
					apply(this.state, act)
					const st = this.state
					this.paint(st)
					if (act.verb === 'cut') this.snap(act, run)
					if (act.verb === 'mark' || act.verb === 'add' || act.verb === 'strike' || act.verb === 'set') this.pop(act.a)
					return this.sleep(act.verb === 'cut' ? 700 : 450, run)
				}
			}
		}

		// a packet along an arc: up when it goes right, down when it comes back, a trail behind it
		async send(act, run) {
			const p = this.pos(act.from), q = this.pos(act.to)
			const dx = q.x - p.x, dy = q.y - p.y, dist = Math.hypot(dx, dy)
			const bend = Math.min(140, dist * 0.22) * (dx >= 0 ? -1 : 1) * (this.tall ? -1 : 1)
			const cx = (p.x + q.x) / 2 - (dy / dist) * bend, cy = (p.y + q.y) / 2 + (dx / dist) * bend
			const path = `M${p.x} ${p.y} Q${cx} ${cy} ${q.x} ${q.y}`
			const colour = act.opts.color ?? (act.opts.ghost ? 'ghost' : 'accent')
			const g = document.createElementNS(svgNS, 'g')
			g.setAttribute('class', `sc-send ${colour}`)
			const label = act.label
			const w = Math.max(30, label.length * 7.6 + 22)
			g.innerHTML = `<path class="sc-trail" d="${path}"/><g class="sc-packet"><rect x="${-w / 2}" y="-14" width="${w}" height="28" rx="14"/><text y="5" text-anchor="middle">${esc(label)}</text></g>`
			this.fx.append(g)
			const trail = g.querySelector('.sc-trail'), pack = g.querySelector('.sc-packet')
			const len = trail.getTotalLength()
			trail.style.strokeDasharray = `${len}`
			const stop = act.opts.lost ? 0.55 : 1
			const ms = (act.opts.slow ? 1.6 : 1) * (650 + dist * 0.9)
			const ok = await this.tween(ms * stop, t => {
				const k = ease(t) * stop
				const pt = trail.getPointAtLength(len * k)
				pack.setAttribute('transform', `translate(${pt.x} ${pt.y}) scale(${0.8 + 0.2 * Math.min(1, t * 4)})`)
				trail.style.strokeDashoffset = `${len * (1 - k)}`
			}, run)
			if (!ok) return
			if (act.opts.lost) {
				g.classList.add('lost')
				pack.querySelector('text').textContent = '✕ ' + label
				await this.tween(700, t => { pack.style.opacity = `${1 - t}`; trail.style.opacity = `${0.6 * (1 - t)}` }, run)
			} else {
				this.pulse(act.to, run)
				await this.tween(380, t => { pack.style.opacity = `${1 - out(t)}`; trail.style.opacity = `${0.5 * (1 - t)}` }, run)
			}
			g.remove()
		}

		async pulse(id, run) {
			const p = this.pos(id)
			const ring = document.createElementNS(svgNS, 'circle')
			ring.setAttribute('class', 'sc-ring')
			ring.setAttribute('cx', p.x); ring.setAttribute('cy', p.y)
			this.fx.prepend(ring)
			const tile = this.svg.querySelector(`.sc-actor[data-id="${id}"] .sc-tile`)
			await this.tween(520, t => {
				ring.setAttribute('r', 34 + 30 * out(t))
				ring.style.opacity = `${0.7 * (1 - t)}`
				tile?.setAttribute('transform', `scale(${1 + 0.08 * Math.sin(Math.PI * t)})`)
			}, run)
			ring.remove()
		}

		async say(act, run) {
			const p = this.pos(act.a)
			const text = act.b, w = text.length * 7.8 + 26
			const g = document.createElementNS(svgNS, 'g')
			const colour = act.opts.color ?? 'plain'
			g.setAttribute('class', `sc-say ${colour}`)
			const above = p.y > 120
			const y = above ? p.y - 96 : p.y + 128
			g.innerHTML = `<rect x="${-w / 2}" y="-17" width="${w}" height="34" rx="12"/><path d="${above ? 'M-7 16 L0 25 L7 16' : 'M-7 -16 L0 -25 L7 -16'}"/><text y="5" text-anchor="middle">${esc(text)}</text>`
			g.setAttribute('transform', `translate(${p.x} ${y})`)
			this.fx.append(g)
			await this.tween(320, t => { g.style.opacity = `${t}`; g.setAttribute('transform', `translate(${p.x} ${y + (1 - out(t)) * 10}) scale(${0.9 + 0.1 * out(t)})`) }, run)
			await this.sleep(500, run)
		}

		async snap(act, run) {
			const el = this.svg.querySelector(`.sc-cable[data-k="${key(act.a, act.b)}"] g`)
			if (!el) return
			const t0 = el.getAttribute('transform')
			await this.tween(420, t => el.setAttribute('transform', `${t0} scale(${out(t) * (1 + 0.3 * Math.sin(Math.PI * t))}) rotate(${(1 - t) * -40})`), run)
		}

		pop(id) {
			const el = this.svg.querySelector(`.sc-actor[data-id="${id}"]`)
			el?.classList.add('sc-pop')
		}
	}

	function icon(name) {
		const s = 'class="sc-ic"'
		switch (name) {
			case 'app': return `<rect ${s} x="-20" y="-16" width="40" height="32" rx="5"/><path ${s} d="M-20 -7 H20"/><circle class="sc-icf" cx="-14" cy="-11.5" r="1.8"/><circle class="sc-icf" cx="-8.5" cy="-11.5" r="1.8"/><path ${s} d="M-11 2 l5 4 l-5 4 M-2 10 H8"/>`
			case 'box': return `<path ${s} d="M0 -19 L17 -10 V10 L0 19 L-17 10 V-10 Z M-17 -10 L0 -1 L17 -10 M0 -1 V19"/>`
			case 'chip': return `<rect ${s} x="-14" y="-14" width="28" height="28" rx="4"/><rect class="sc-icf" x="-6" y="-6" width="12" height="12" rx="2"/><path ${s} d="M-8 -14 V-20 M0 -14 V-20 M8 -14 V-20 M-8 14 V20 M0 14 V20 M8 14 V20 M-14 -8 H-20 M-14 0 H-20 M-14 8 H-20 M14 -8 H20 M14 0 H20 M14 8 H20"/>`
			case 'gate': return `<path ${s} d="M-18 18 V-6 A18 18 0 0 1 18 -6 V18"/><path ${s} d="M-8 18 V2 M0 18 V2 M8 18 V2"/><circle class="sc-icf" cx="0" cy="-10" r="3"/>`
			case 'disk': return `<ellipse ${s} cx="0" cy="-12" rx="18" ry="6"/><path ${s} d="M-18 -12 V12 A18 6 0 0 0 18 12 V-12 M-18 0 A18 6 0 0 0 18 0"/>`
			case 'server': return `<rect ${s} x="-17" y="-19" width="34" height="16" rx="4"/><rect ${s} x="-17" y="3" width="34" height="16" rx="4"/><circle class="sc-icf" cx="-9" cy="-11" r="2"/><circle class="sc-icf" cx="-9" cy="11" r="2"/><path ${s} d="M2 -11 H10 M2 11 H10"/>`
			case 'people': return `<circle ${s} cx="-8" cy="-7" r="6"/><circle ${s} cx="9" cy="-7" r="6"/><path ${s} d="M-19 15 a11 9 0 0 1 22 0 M-2 15 a11 9 0 0 1 22 0"/>`
			default: return `<circle ${s} r="14"/>`
		}
	}

	const esc = t => String(t).replace(/&/g, '&amp;').replace(/</g, '&lt;')

	return { parse, Player }
})()
