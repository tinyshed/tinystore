/* ------------------------------------------------------------------ the journey of a write */
(() => {
	const $ = id => document.getElementById(id)
	const s = { lang: 'bun', mode: 'embedded', busy: false, t: 16, play: 0 }
	const code = {
		bun: ['await sessions', ".set('k7q2', session)"],
		python: ['await sessions', '.set("k7q2", session)'],
		go: ['err := sessions', '.Set(ctx, "k7q2", s)'],
		rust: ['sessions', '.set("k7q2", &s)?;'],
	}
	const file = { bun: 'app.ts', python: 'app.py', go: 'main.go', rust: 'main.rs' }
	const link = { embedded: ['Pipe', 'in memory'], sidecar: ['Socket', 'on this machine'], remote: ['Network', 'over TLS'] }

	function model() {
		const st = s.lang === 'rust'
			? [{ id: 'core', label: 'Core', sub: 'kv engine', t: 20 }, { id: 'writer', label: 'Writer', sub: 'one per file', t: 46 }, { id: 'disk', label: 'Disk', sub: 'fsync', t: 76 }]
			: [{ id: 'sdk', label: 'SDK', sub: 'packs the call', t: 10 }, { id: 'link', label: link[s.mode][0], sub: link[s.mode][1], t: 22 },
				{ id: 'core', label: 'Core', sub: 'kv engine', t: 36 }, { id: 'writer', label: 'Writer', sub: 'one per file', t: 56 }, { id: 'disk', label: 'Disk', sub: 'fsync', t: 80 }]
		const [core, writer, disk] = st.slice(-3)
		const zones = [
			{ id: 'travel', from: 0, to: core.t, name: 'on its way' },
			{ id: 'queue', from: core.t, to: writer.t, name: 'in line' },
			{ id: 'sync', from: writer.t, to: disk.t, name: 'writing' },
			{ id: 'ok', from: disk.t, to: 100, name: 'confirmed' },
		]
		return { st, zones, okAt: disk.t, writerAt: writer.t }
	}
	const zoneOf = (m, t) => m.zones.find(z => t < z.to) ?? m.zones.at(-1)

	// two drawings of one scene: wide, and tall for a phone
	function geometry(m) {
		const tall = $('w-art').clientWidth < 600
		const n = m.st.length
		if (tall) return {
			tall, W: 360, H: 650,
			app: { x: 24, y: 16, w: 312, h: 120 },
			disk: { cx: 180, top: 520, h: 96, rx: 120 },
			start: { x: 70, y: 150 }, end: { x: 70, y: 500 },
			at: i => ({ x: 70, y: 190 + i * (270 / (n - 1)) }),
		}
		return {
			tall, W: 960, H: 300,
			app: { x: 22, y: 66, w: 214, h: 168 },
			disk: { cx: 846, top: 92, h: 120, rx: 92 },
			start: { x: 250, y: 150 }, end: { x: 748, y: 150 },
			at: i => ({ x: 300 + i * (400 / (n - 1)), y: 150 }),
		}
	}

	function position(m, g, t) {
		const pts = [{ t: 0, ...g.start }, ...m.st.map((st, i) => ({ t: st.t, ...g.at(i) }))]
		for (let i = 1; i < pts.length; i++) if (t <= pts[i].t) {
			const a = pts[i - 1], b = pts[i], k = (t - a.t) / (b.t - a.t)
			return { x: a.x + (b.x - a.x) * k, y: a.y + (b.y - a.y) * k }
		}
		return pts.at(-1)
	}

	const esc = t => t.replace(/&/g, '&amp;').replace(/</g, '&lt;')

	function drawArt(m, g, t) {
		const z = zoneOf(m, t), done = t >= m.okAt
		const p = position(m, g, Math.min(t, m.okAt))
		const a = g.app, d = g.disk
		const bubble = done ? ['bubble-ok', 'ok ✓'] : ['bubble-wait', 'waiting for ok…']
		const value = t < m.writerAt ? ['muted', 'no value yet'] : z.id === 'sync' ? ['val-maybe', 'writing…'] : ['val-new', "{ device: 'iPhone' }"]
		const stations = m.st.map((st, i) => {
			const q = g.at(i), on = t >= st.t
			const lx = g.tall ? q.x + 28 : q.x, anchor = g.tall ? 'start' : 'middle'
			const ly = g.tall ? q.y + 1 : q.y + 40
			return `<circle class="station ${on ? 'on' : ''}" cx="${q.x}" cy="${q.y}" r="10"/>
				<text x="${lx}" y="${ly}" text-anchor="${anchor}" class="strong" font-size="14.5" font-weight="650">${st.label}</text>
				<text x="${lx}" y="${ly + 17}" text-anchor="${anchor}" class="muted" font-size="12">${st.sub}</text>`
		}).join('')
		const road = `<line class="road" x1="${g.start.x}" y1="${g.start.y}" x2="${g.end.x}" y2="${g.end.y}"/>
			<line class="road-done" x1="${g.start.x}" y1="${g.start.y}" x2="${done ? g.end.x : p.x}" y2="${done ? g.end.y : p.y}"/>`
		const writer = g.at(m.st.length - 2)
		const others = s.busy && z.id === 'queue' ? [1, 2, 3, 4, 5].map(k => {
			const ox = g.tall ? writer.x + 150 + (k % 3) * 40 : writer.x - 30 - k * 9, oy = g.tall ? writer.y - 34 + Math.floor(k / 3) * 30 : writer.y - 44 - (k % 2) * 6
			return `<rect class="ghost" x="${ox - 15}" y="${oy - 10}" width="30" height="20" rx="4"/>`
		}).join('') + `<text x="${g.tall ? writer.x + 150 : writer.x - 70}" y="${g.tall ? writer.y + 40 : writer.y - 66}" class="muted" font-size="12" text-anchor="${g.tall ? 'start' : 'middle'}">+5 other writes join</text>` : ''
		const env = done ? '' : `<g transform="translate(${p.x} ${p.y})">
			<rect class="env" x="-19" y="-13" width="38" height="26" rx="5"/><path class="env-line" d="M-13 -6 L0 4 L13 -6"/>
			${s.busy && t >= m.writerAt ? '<text x="0" y="-19" text-anchor="middle" class="strong mono" font-size="12" font-weight="600">×6</text>' : ''}</g>`
		const arc = done ? (g.tall
			? `<path class="ok-arc" d="M${d.cx + 90} ${d.top + 4} C 330 380, 330 260, ${a.x + a.w - 30} ${a.y + a.h + 6}"/><rect class="ok-fill" x="300" y="300" width="44" height="22" rx="11"/><text x="322" y="315" text-anchor="middle" fill="#fff" font-size="12.5" font-weight="700">ok</text>`
			: `<path class="ok-arc" d="M${d.cx - 40} ${d.top + 128} C 640 280, 300 280, ${a.x + a.w - 40} ${a.y + a.h + 2}"/><rect class="ok-fill" x="470" y="257" width="44" height="22" rx="11"/><text x="492" y="272" text-anchor="middle" fill="#fff" font-size="12.5" font-weight="700">ok</text>`) : ''
		const bolt = `<g transform="translate(${done ? (g.tall ? 180 : a.x + a.w / 2) : p.x} ${done ? (g.tall ? a.y + a.h + 4 : a.y - 18) : p.y - (g.tall ? 0 : 34)})"><text x="${g.tall && !done ? 26 : 0}" y="5" text-anchor="middle" font-size="18" class="err-t">⚡</text></g>`
		const lines = code[s.lang]
		return `<svg viewBox="0 0 ${g.W} ${g.H}" role="img" aria-label="A write travelling from your app to the disk">
			<rect class="shape" x="${a.x}" y="${a.y}" width="${a.w}" height="${a.h}" rx="12"/>
			<path d="M${a.x} ${a.y + 28} H${a.x + a.w}" stroke="var(--border)"/>
			${[0, 1, 2].map(k => `<circle cx="${a.x + 16 + k * 14}" cy="${a.y + 14}" r="4" class="soft" stroke="var(--strong)"/>`).join('')}
			<text x="${a.x + a.w - 12}" y="${a.y + 18}" text-anchor="end" class="muted mono" font-size="11.5">${file[s.lang]}</text>
			<text x="${a.x + 16}" y="${a.y + 56}" class="strong mono" font-size="13.5">${esc(lines[0])}</text>
			<text x="${a.x + 28}" y="${a.y + 76}" class="strong mono" font-size="13.5">${esc(lines[1])}</text>
			<rect class="${bubble[0]}" x="${a.x + 16}" y="${a.y + (g.tall ? 88 : 104)}" width="${done ? 64 : 136}" height="26" rx="13"/>
			<text x="${a.x + 30}" y="${a.y + (g.tall ? 105 : 121)}" class="${bubble[0]}-t" font-size="13" font-weight="650">${bubble[1]}</text>
			${road}${stations}${others}
			<ellipse class="shape" cx="${d.cx}" cy="${d.top + d.h}" rx="${d.rx}" ry="16"/>
			<rect x="${d.cx - d.rx}" y="${d.top}" width="${d.rx * 2}" height="${d.h}" fill="var(--card)"/>
			<path d="M${d.cx - d.rx} ${d.top} V${d.top + d.h} M${d.cx + d.rx} ${d.top} V${d.top + d.h}" stroke="var(--strong)" stroke-width="1.5"/>
			<ellipse class="shape" cx="${d.cx}" cy="${d.top}" rx="${d.rx}" ry="16"/>
			<text x="${d.cx}" y="${d.top - 26}" text-anchor="middle" class="strong" font-size="14" font-weight="650">kv.db on disk</text>
			<text x="${d.cx}" y="${d.top + 46}" text-anchor="middle" class="muted mono" font-size="12">sessions / k7q2</text>
			<text x="${d.cx}" y="${d.top + 72}" text-anchor="middle" class="${value[0]} mono" font-size="13.5" font-weight="600">${esc(value[1])}</text>
			${arc}${env}${bolt}
		</svg>`
	}

	function drawRange(m) {
		$('w-zones').innerHTML = m.zones.map(z => `<span class="z-${z.id}" style="width:${z.to - z.from}%"></span>`).join('')
		$('w-names').innerHTML = m.zones.map(z => `<span style="left:${(z.from + z.to) / 2}%">${z.name}</span>`).join('')
			+ `<div class="ok-tick" style="left:${m.okAt}%; top:-30px"></div>`
	}

	function outcome(m, t) {
		const z = zoneOf(m, t)
		const six = s.busy
		const o = {
			travel: ['Nothing is lost.', 'nothing yet', 'no value', 'The write hadn’t reached the writer, and your app wasn’t told ok. It sees an error and can simply try again.', ['DUR-01']],
			queue: ['Nothing is lost.', 'nothing yet', 'no value', six ? 'All six writes were waiting in line for kv.db’s only writer. A write that never started writes nothing: there is no half-written value to clean up.' : 'The write was waiting in line for kv.db’s only writer. A write that never started writes nothing: there is no half-written value to clean up.', ['DUR-04']],
			sync: ['All or nothing.', 'nothing yet', 'either no value or the new one, never half', six ? 'The six writes share one commit, so after the restart all six are there or none is. Your app wasn’t told ok, so it reads the keys to find out.' : 'The disk was storing the write. After the restart it is either all there or not there at all. Your app wasn’t told ok, so it reads the key to find out.', ['DUR-01', 'DUR-02']],
			ok: ['Nothing is lost.', six ? 'ok, six times' : 'ok', "{ device: 'iPhone' }", six ? 'One disk sync confirmed all six writes, and only then did each caller hear ok. From that moment no crash can take them back.' : 'Your app heard ok only after the disk confirmed the write. From that moment no crash can take it back.', ['DUR-01']],
		}[z.id]
		$('w-out').className = `outcome3 ${z.id === 'sync' ? 'maybe' : 'safe'}`
		$('w-out').innerHTML = `
			<div class="o-cell verdict-cell"><small>If the power goes out now</small><b>${z.id === 'sync' ? '◐' : '✓'} ${o[0]}</b></div>
			<div class="o-cell"><small>Your app heard</small><b>${o[1]}</b></div>
			<div class="o-cell"><small>After the restart the disk has</small><b>${o[2]}</b></div>
			<div class="o-why"><span>${o[3]}</span><span class="mini-chips">${o[4].map(c => `<span>${c}</span>`).join('')}</span></div>`
	}

	function render() {
		const m = model(), g = geometry(m)
		$('w-art').innerHTML = drawArt(m, g, s.t)
		drawRange(m)
		outcome(m, s.t)
		$('w-t').value = s.t
	}

	function play() {
		if (s.play) { cancelAnimationFrame(s.play); s.play = 0; $('w-play').textContent = '▶ Play'; return }
		if (s.t >= 99) s.t = 0
		$('w-play').textContent = '❚❚ Pause'
		let last = performance.now()
		const step = now => {
			s.t = Math.min(100, s.t + (now - last) / 70); last = now
			render()
			if (s.t >= 100) { s.play = 0; $('w-play').textContent = '↻ Play again'; return }
			s.play = requestAnimationFrame(step)
		}
		s.play = requestAnimationFrame(step)
	}

	$('w-t').addEventListener('input', e => { if (s.play) play(); s.t = +e.target.value; render() })
	$('w-play').onclick = play
	for (const [id, key] of [['w-lang', 'lang'], ['w-mode', 'mode']]) $(id).addEventListener('click', e => {
		const b = e.target.closest('button'); if (!b || b.disabled) return
		s[key] = b.dataset.v
		for (const o of $(id).children) o.setAttribute('aria-pressed', String(o === b))
		for (const o of $('w-mode').children) o.disabled = s.lang === 'rust'
		render()
	})
	$('w-busy').onchange = e => { s.busy = e.target.checked; render() }
	addEventListener('resize', render)
	render()
})();

/* ------------------------------------------------------------------ the home that dies */
(() => {
	const $ = id => document.getElementById(id)
	const names = { us: 'America', eu: 'Europe', ru: 'Russia' }
	const M = [
		{ who: 'Alice', text: 'Is Friday still on?' },
		{ who: 'Bob', text: 'Yes, 7 pm at the usual place.', from: 'us' },
		{ who: 'Bob', text: 'Make it 8 pm, sorry!', from: 'us' },
		{ who: 'Dana', text: 'Great, see you at 7!', from: 'eu' },
	]
	let at = 0, sync = false

	// each step says what changes; the steps before it are already applied
	function steps() {
		const raw = [
			{ t: 'A normal day', has: { us: [0, 1], eu: [0, 1], ru: [0, 1] }, flow: [['us', 'eu', 1], ['us', 'ru', 1]], ms: { 1: sync ? 94 : 2 },
				say: sync ? 'Bob sends a message. America, the home, waits until Europe has it too, and only then tells Bob “sent”: 94 ms, one round trip across the Atlantic.'
					: 'Bob sends a message. America, the home, stores it and tells Bob “sent” in 2 ms. Europe and Russia get their copies a moment later.', chips: [sync ? 'REPL-09' : 'REPL-05'] },
			{ t: 'The cable is cut', cut: true,
				say: 'The cable to America is cut. Europe and Russia keep showing the chat from their own copies. From where they are, a cut cable and a dead server look exactly the same.', chips: ['REPL-05'] },
			{ t: 'Bob writes again', has: { us: [0, 1, 2] }, mark: { 'us:2': sync ? 'warned' : 'alone' }, ms: { 2: sync ? 5000 : 2 },
				say: sync ? 'Bob sends “Make it 8 pm”. America waits for Europe to have it. After 5 seconds it gives up and tells Bob’s app “committed_locally”: stored here, but not safe yet. The app can warn Bob.'
					: 'Bob sends “Make it 8 pm”. America still runs, so it stores the message and tells Bob “sent” in 2 ms. But the message can’t leave America.', chips: [sync ? 'REPL-09' : 'REPL-05'] },
			{ t: 'Europe can’t write', err: true,
				say: 'Dana tries to answer from Europe. Only the home writes, and America can’t be reached. After a short retry her app gets a clear error, never a fake “sent”. Reading still works.', chips: ['REPL-06'] },
			{ t: 'Europe takes over', home: 'eu', err: false,
				cli: '$ tinystore node promote ./eu --from us.internal:7444\nus.internal:7444 does not answer\nsql/chat.db: home at epoch 2',
				say: 'An operator, sure that America is down, makes Europe the home. Russia now copies from Europe. Europe never received “Make it 8 pm”.', chips: ['REPL-08'] },
			{ t: 'Dana writes', has: { eu: [0, 1, 3], ru: [0, 1, 3] }, flow: [['eu', 'ru', 3]], ms: { 3: sync ? 50 : 2 },
				say: sync ? 'Dana sends “See you at 7!”. Europe, the new home, waits until Russia has it, then tells her “sent”: 50 ms.'
					: 'Dana sends “See you at 7!”. Europe, the new home, stores it and tells her “sent” in 2 ms. Russia gets a copy.', chips: ['REPL-08'] },
			{ t: 'America returns', cut: false, back: true, has: { us: [0, 1, 2, 3] }, mark: { 'us:2': 'lost' }, flow: [['eu', 'us', 3]],
				cli: '$ tinystore node demote ./us\nsql/chat.db: 1 commit dropped, now a copy of eu.internal:7444',
				say: 'America comes back as a copy of Europe. It throws away “Make it 8 pm”, which no other server ever had, logs that it did, and takes Dana’s message.', chips: ['REPL-08', 'REPL-07'] },
		]
		let state = { home: 'us', cut: false, back: false, err: false, has: { us: [0], eu: [0], ru: [0] }, mark: {}, ms: {} }
		return raw.map(step => {
			state = {
				...state, ...step, has: { ...state.has, ...(step.has ?? {}) }, mark: { ...state.mark, ...(step.mark ?? {}) },
				ms: { ...state.ms, ...(step.ms ?? {}) }, flow: step.flow ?? [], cli: step.cli,
			}
			return state
		})
	}

	function geometry() {
		const tall = $('h-art').clientWidth < 600
		return tall
			? { tall, W: 360, H: 470, n: { us: [180, 92], eu: [88, 300], ru: [272, 372] } }
			: { tall, W: 960, H: 370, n: { us: [200, 230], eu: [540, 118], ru: [800, 250] } }
	}

	function drawArt(st, g) {
		const P = g.n
		const cables = [['us', 'eu', '90 ms'], ['us', 'ru', '140 ms'], ['eu', 'ru', '50 ms']].map(([a, b, lat]) => {
			const touchesUs = a === 'us'
			const cut = st.cut && touchesUs
			const used = st.home === 'eu' ? (a === 'eu' || b === 'eu') && !(a === 'us' && !st.back) : touchesUs
			const live = st.flow.some(([x, y]) => (x === a && y === b) || (x === b && y === a))
			const cls = cut ? 'cut' : live ? 'live' : used ? '' : 'idle'
			const [x1, y1] = P[a], [x2, y2] = P[b], mx = (x1 + x2) / 2, my = (y1 + y2) / 2
			return `<line class="cable ${cls}" x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}"/>
				${cut ? `<circle cx="${mx}" cy="${my}" r="15" fill="var(--card)" stroke="var(--bad)" stroke-width="2"/><text x="${mx}" y="${my + 6}" text-anchor="middle" font-size="16" class="err-t">✂</text>`
					: cls === 'idle' || g.tall ? '' : `<text x="${mx}" y="${my - 12}" text-anchor="middle" class="lat">${lat} round trip</text>`}`
		}).join('')
		const nodes = ['us', 'eu', 'ru'].map(n => {
			const [x, y] = P[n], home = st.home === n, down = n === 'us' && st.cut
			const pill = down ? ['pill-down', 'CUT OFF', 78] : home ? ['pill-home', '★ HOME', 76] : ['pill-copy', 'COPY', 56]
			const sub = down ? 'can’t reach the others' : home ? 'every write happens here' : 'reads its own copy'
			return `${home && !down ? `<circle class="halo" cx="${x}" cy="${y}" r="58"/>` : ''}
				<circle class="node ${home && !down ? 'home' : ''} ${down ? 'down' : ''}" cx="${x}" cy="${y}" r="42"/>
				<ellipse class="db ${home ? 'home' : ''}" cx="${x}" cy="${y - 12}" rx="16" ry="6"/>
				<path class="db ${home ? 'home' : ''}" d="M${x - 16} ${y - 12} V${y + 12} A16 6 0 0 0 ${x + 16} ${y + 12} V${y - 12} M${x - 16} ${y} A16 6 0 0 0 ${x + 16} ${y}"/>
				<rect class="${pill[0]}" x="${x - pill[2] / 2}" y="${y - 74}" width="${pill[2]}" height="22" rx="11"/>
				<text x="${x}" y="${y - 59}" text-anchor="middle" class="${pill[0]}-t" font-size="11.5" font-weight="700" letter-spacing=".05em">${pill[1]}</text>
				<text x="${x}" y="${y + 66}" text-anchor="middle" class="strong" font-size="16" font-weight="680">${names[n]}</text>
				<text x="${x}" y="${y + 84}" text-anchor="middle" class="muted" font-size="12.5">${sub}</text>
				${n === 'eu' && st.err ? `<rect class="err-box" x="${x - 92}" y="${y + 94}" width="184" height="26" rx="8"/><text x="${x}" y="${y + 112}" text-anchor="middle" class="err-t" font-size="12.5" font-weight="650">Can’t reach the home</text>` : ''}`
		}).join('')
		const dots = st.flow.map(([a, b], i) => {
			const [x1, y1] = P[a], [x2, y2] = P[b]
			return `<circle class="dot" r="8" cx="0" cy="0" opacity="0"><animateMotion begin="indefinite" dur="1s" fill="freeze" path="M${x1} ${y1} L${x2} ${y2}"/>
				<animate attributeName="opacity" begin="indefinite" dur="1s" values="1;1;0" keyTimes="0;.85;1" fill="freeze"/></circle>`
		}).join('')
		return `<svg viewBox="0 0 ${g.W} ${g.H}" role="img" aria-label="Three servers and the cables between them">${cables}${dots}${nodes}</svg>`
	}

	function render(animate) {
		const all = steps(), st = all[at], g = geometry()
		$('h-art').innerHTML = drawArt(st, g)
		if (animate) $('h-art').querySelectorAll('animate, animateMotion').forEach(a => a.beginElement())
		$('h-steps').innerHTML = all.map((x, i) => `<button class="step ${i < at ? 'past' : ''}" ${i === at ? 'aria-current="step"' : ''} data-i="${i}"><span class="n">${i + 1}</span><span class="t">${x.t}</span></button>`).join('')
		$('h-tell').innerHTML = `<p>${st.say}</p>${st.cli ? `<pre>${st.cli}</pre>` : ''}<div class="mini-chips" style="margin-top:8px">${st.chips.map(c => `<span>${c}</span>`).join('')}</div>`
		$('h-prev').disabled = at === 0
		$('h-next').disabled = at === all.length - 1
		const fresh = new Set(st.flow.map(([, b, id]) => `${b}:${id}`))
		$('h-chats').innerHTML = ['us', 'eu', 'ru'].map(n => {
			const role = n === 'us' && st.cut ? 'cut off' : st.home === n ? 'home' : 'copy'
			return `<div class="chatcol"><h5>${names[n]}<span class="${role === 'home' ? 'home' : ''}">${role}</span></h5>
				${st.has[n].map(id => {
					const m = M[id], mark = st.mark[`${n}:${id}`]
					const flag = { alone: 'Only on America’s disk', warned: 'Bob was told: not safe yet', lost: 'Lost: never left America' }[mark] ?? ''
					const cls = mark === 'warned' ? 'alone' : mark ?? ''
					return `<div class="bub ${cls} ${fresh.has(`${n}:${id}`) && animate ? 'new' : ''}"><div class="by"><span class="${m.who}">${m.who}</span>${m.from === n && st.ms[id] ? `<span class="ms">${st.ms[id]} ms</span>` : ''}</div>
						<span class="txt">${m.text}</span>${flag ? `<span class="flag">${flag}</span>` : ''}</div>`
				}).join('')}</div>`
		}).join('')
		$('h-end').innerHTML = at === all.length - 1 ? `<div class="end-note"><b>${sync ? 'Bob’s “Make it 8 pm” is lost, but Bob was warned.' : 'Bob’s “Make it 8 pm” is lost, and Bob was told it was sent.'}</b>
			<span>${sync ? 'His app got “committed_locally” instead of “sent”. The price is speed: each message waited a round trip, 94 ms instead of 2.'
				: 'By default the home answers before any copy has the message, so a failover can lose its last few seconds. Turn on Synchronous mode above to see the other trade-off.'}</span></div>` : ''
		$('h-steps').querySelectorAll('.step').forEach(b => b.onclick = () => { at = +b.dataset.i; render(true) })
	}

	$('h-prev').onclick = () => { at--; render(false) }
	$('h-next').onclick = () => { at++; render(true) }
	$('h-sync').onchange = e => { sync = e.target.checked; render(true) }
	document.getElementById('home').addEventListener('keydown', e => {
		if (e.key === 'ArrowRight' && at < 6) { at++; render(true) }
		if (e.key === 'ArrowLeft' && at > 0) { at--; render(false) }
	})
	addEventListener('resize', () => render(false))
	render(true)
})();
