// The runtime of Node: every transport through node:net and node:tls, a
// Windows named pipe and a Unix socket included.

import { accessSync, constants, statSync } from 'node:fs'
import { readFile } from 'node:fs/promises'
import { createRequire } from 'node:module'
import net from 'node:net'
import { delimiter, join } from 'node:path'
import tls from 'node:tls'

import manifest from '../../package.json' with { type: 'json' }
import { ClosedError } from '../errors.ts'
import type { Runtime, TlsOptions, Transport, TransportEvents } from '../runtime.ts'
import { address, heldBy, platformPackage, spawnDetached, spawnPrivate } from './shared.ts'

export const nodeRuntime: Runtime = {
	client: `tinystore-js/${manifest.version} node/${process.versions.node}`,
	windows: process.platform === 'win32',
	connect,
	spawnPrivate,
	spawnDetached,
	readFile: async path => {
		try {
			return await readFile(path)
		} catch (err) {
			if ((err as { code?: string }).code === 'ENOENT') {
				return undefined
			}
			throw err
		}
	},
	which,
	packaged,
}

function connect(
	endpoint: string,
	events: TransportEvents,
	options?: TlsOptions,
	signal?: AbortSignal,
): Promise<Transport> {
	const at = address(endpoint)
	switch (at.kind) {
		case 'pipe':
		case 'unix':
			return connected(net.createConnection(at.path), 'connect', events, signal)
		case 'tcp':
			return connected(
				net.createConnection({ host: at.host, port: at.port, noDelay: true }),
				'connect',
				events,
				signal,
			)
		case 'tls':
			return connected(connectTLS(at.host, at.port, options), 'secureConnect', events, signal)
	}
}

/**
 * A TLS socket checking the certificate against the name asked for, or the
 * host, and trusting the given certificates beside Node's own: Node's ca
 * replaces them otherwise.
 */
function connectTLS(host: string, port: number, options?: TlsOptions): tls.TLSSocket {
	const name = options?.serverName ?? host
	const given = options?.ca === undefined ? [] : [options.ca].flat()
	const socket = tls.connect({
		host,
		port,
		// a server name is a DNS name: one that is an address is checked, not sent
		...(net.isIP(name) === 0 ? { servername: name } : {}),
		checkServerIdentity: (_, certificate) => tls.checkServerIdentity(name, certificate),
		...(given.length === 0 ? {} : { ca: [...tls.rootCertificates, ...given] }),
	})
	return socket.setNoDelay(true)
}

/**
 * A transport once the socket is ready: a socket's write queues what the
 * kernel does not take yet, in order, so the session hands a whole frame over
 * and forgets it. A signal that aborts before then destroys the socket.
 */
function connected(
	socket: net.Socket,
	ready: 'connect' | 'secureConnect',
	events: TransportEvents,
	signal?: AbortSignal,
): Promise<Transport> {
	return new Promise((resolve, reject) => {
		let open = false
		let ended = false
		const end = (err: Error) => {
			if (!ended) {
				ended = true
				events.end(err)
			}
		}
		const abort = () => {
			reject(signal?.reason)
			socket.destroy()
		}
		if (signal?.aborted) {
			abort()
			return
		}
		signal?.addEventListener('abort', abort, { once: true })
		socket.once(ready, () => {
			open = true
			signal?.removeEventListener('abort', abort)
			const hold = heldBy([socket])
			resolve({
				write: bytes => void socket.write(bytes),
				hold,
				close: () => {
					hold(true)
					socket.end()
				},
			})
		})
		socket.on('data', (data: Uint8Array) => events.data(data))
		socket.on('error', err => {
			if (open) {
				end(err)
				return
			}
			signal?.removeEventListener('abort', abort)
			reject(err)
		})
		socket.on('end', () => end(new ClosedError('the server ended the connection')))
		socket.on('close', () => end(new ClosedError('the connection closed')))
	})
}

/** The executable a name finds on PATH, with an extension of PATHEXT on Windows. */
function which(name: string): string | undefined {
	const windows = process.platform === 'win32'
	const extensions = windows ? (process.env.PATHEXT ?? '.EXE;.CMD;.BAT;.COM').split(';') : ['']
	for (const dir of (process.env.PATH ?? '').split(delimiter)) {
		for (const extension of dir === '' ? [] : extensions) {
			const path = join(dir, name + extension)
			if (executable(path, windows)) {
				return path
			}
		}
	}
	return undefined
}

function executable(path: string, windows: boolean): boolean {
	try {
		if (!statSync(path).isFile()) {
			return false
		}
		if (!windows) {
			accessSync(path, constants.X_OK)
		}
		return true
	} catch {
		return false
	}
}

/** A file of the platform's package, installed beside this one. */
function packaged(file: string): string | undefined {
	try {
		return createRequire(import.meta.url).resolve(`${platformPackage()}/${file}`)
	} catch {
		return undefined
	}
}
