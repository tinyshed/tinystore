// A Node parent of pipe-probe, reading its stdout as the SDK reads a private
// child's: spawn with stdio 'pipe', proc.stdout.on('data'). Asks for an answer,
// checks every byte of it against the probe's pattern, asks for the next.
//
//   node parent.mjs <rounds> <answer> <room> <nt|std> <spin|sleep> <id>
//
// FLOOD=<bytes> also sends that many bytes of noise on stdin with each ask,
// as a put sends a file; PROBE_* variables pass through to the probe.

import { spawn } from 'node:child_process'

const [rounds = '500', answer = '3000069', room = String(256 << 10), how = 'nt', retry = 'spin', id = '0'] =
	process.argv.slice(2)
const total = Number(answer)
const flood = Number(process.env.FLOOD ?? 0)
const noise = Buffer.alloc(flood, 'n')
const probe = 'E:/tinystore-build/probe/target/release/pipe-probe.exe'
const proc = spawn(probe, [answer, room, how, retry], { stdio: 'pipe', windowsHide: true })
let stderr = ''
proc.stderr.setEncoding('utf8')
proc.stderr.on('data', text => {
	stderr += text
})
// the pattern from any offset: byte g is g % 251
const pattern = Buffer.from(Uint8Array.from({ length: 251 + (4 << 20) }, (_, i) => i % 251))
let global = 0
let inAnswer = 0
let round = 0
let last = Date.now()
let bad = 0
const began = Date.now()

function ask() {
	round++
	inAnswer = 0
	if (flood > 0) proc.stdin.write(noise)
	proc.stdin.write('r')
}

proc.stdout.on('data', data => {
	last = Date.now()
	const from = global % 251
	if (Buffer.compare(data, pattern.subarray(from, from + data.length)) !== 0) {
		if (bad++ < 3) {
			let i = 0
			while (data[i] === pattern[from + i]) i++
			console.log(`${id}: byte ${global + i} is ${data[i]}, not ${(global + i) % 251}`)
		}
	}
	global += data.length
	inAnswer += data.length
	if (inAnswer > total) console.log(`${id}: answer ${round} has ${inAnswer} bytes`)
	if (inAnswer === total) {
		if (round < Number(rounds)) ask()
		else proc.stdin.end()
	}
})
const watch = setInterval(() => {
	if (Date.now() - last > 25_000) {
		console.log(`${id}: STALLED at answer ${round}, ${inAnswer} of ${total} bytes`)
		proc.kill()
	}
}, 1000)
proc.on('close', code => {
	clearInterval(watch)
	console.log(`${id}: exit ${code}, ${round} answers, ${global} bytes, ${bad} bad chunks, ${Math.round((Date.now() - began) / 1000)} s`)
	console.log(stderr.trimEnd())
})
ask()
