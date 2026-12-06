// A Node host of `tinystore mcp`, reading its stdout as an MCP host does: spawn
// with stdio 'pipe', proc.stdout.on('data'). Each round asks for a line of
// exactly <big> bytes and, as its first bytes come, one of exactly <small>:
// the second answer's write starts as the pipe holds the first's last 64 KiB.
//
//   node host.mjs <rounds> <big> <small> <id>     with TINYSTORE_BIN naming tinystore

import { spawn } from 'node:child_process'

const [rounds = '200', big = String(4 << 20), small = '70000', id = '0'] = process.argv.slice(2)
const bin = process.env.TINYSTORE_BIN
const proc = spawn(bin, ['mcp', 'E:/tinystore-build/mcp-probe/store'], { stdio: 'pipe', windowsHide: true })
let stderr = ''
proc.stderr.setEncoding('utf8')
proc.stderr.on('data', text => {
	stderr += text
})
// a line with a six-digit id is 93 bytes and the string
const query = n => {
	const m = Number(n) - 93
	return `select substr(hex(zeroblob(${Math.ceil(m / 2)})),1,${m}) as s`
}
const call = (n, length) =>
	JSON.stringify({
		jsonrpc: '2.0',
		id: n,
		method: 'tools/call',
		params: { name: 'sql_query', arguments: { database: 'app', query: query(length) } },
	}) + '\n'
let round = 0
let lines = []
let line = 0
let sentSmall = true
let last = Date.now()
const began = Date.now()

function ask() {
	round++
	lines = []
	line = 0
	sentSmall = false
	proc.stdin.write(call(100000 + 2 * round, big))
}

proc.stdin.write(
	JSON.stringify({
		jsonrpc: '2.0',
		id: 0,
		method: 'initialize',
		params: { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'host', version: '0' } },
	}) + '\n',
)
let initialized = false
proc.stdout.on('data', data => {
	last = Date.now()
	let from = 0
	while (from < data.length) {
		const nl = data.indexOf(10, from)
		if (nl < 0) {
			line += data.length - from
			break
		}
		line += nl + 1 - from
		from = nl + 1
		if (!initialized) {
			initialized = true
			line = 0
			ask()
			continue
		}
		lines.push(line)
		line = 0
	}
	if (initialized && !sentSmall && (line > 0 || lines.length > 0)) {
		sentSmall = true
		proc.stdin.write(call(100000 + 2 * round + 1, small))
	}
	if (lines.length === 2) {
		const want = [Number(big), Number(small)]
		if (lines[0] !== want[0] || lines[1] !== want[1]) console.log(`${id}: round ${round} lines ${lines}`)
		if (round < Number(rounds)) ask()
		else proc.stdin.end()
	}
})
const watch = setInterval(() => {
	if (Date.now() - last > 20_000) {
		console.log(`${id}: STALLED at round ${round}, lines ${lines}, ${line} bytes of the next`)
		last = Date.now() + 60_000
		// stdin's end lets a server that waits for the next line say why it stopped
		proc.stdin.end()
		setTimeout(() => proc.kill(), 10_000).unref()
	}
}, 1000)
proc.on('close', code => {
	clearInterval(watch)
	console.log(
		`${id}: exit ${code} at round ${round} of ${rounds}, lines ${lines} + ${line}, ${Math.round((Date.now() - began) / 1000)} s; stderr: ${stderr.trim()}`,
	)
})
