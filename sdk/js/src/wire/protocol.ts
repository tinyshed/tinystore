// Written by crates/protocol from protocol/*.wire; `just protocol` writes it again.

import {
	bin,
	bool,
	float,
	int,
	int64,
	key,
	kvValue,
	list,
	message,
	names,
	type Raw,
	type Read,
	readNames,
	type SqlValue,
	sqlValue,
	str,
	uint,
	writeNames,
} from './codec.ts'

export const methods = {
	'backup.write': 0x0801,
	'blobs.open': 0x0401,
	'blobs.put': 0x0402,
	'blobs.upload': 0x0403,
	'blobs.get': 0x0404,
	'blobs.head': 0x0405,
	'blobs.delete': 0x0406,
	'blobs.copy': 0x0407,
	'blobs.rename': 0x0408,
	'blobs.expire': 0x0409,
	'blobs.list': 0x040a,
	'blobs.usage': 0x040b,
	'blobs.clear': 0x040c,
	'blobs.read': 0x040d,
	'blobs.directory': 0x040e,
	'blobs.scan': 0x040f,
	'blobs.changes': 0x0410,
	'blobs.forget': 0x0411,
	'blobs.getOrCreate': 0x0412,
	'blobs.setMaxSize': 0x0413,
	'blobs.trim': 0x0414,
	/**
	 * reserve, commit and cancel join a transaction of the database that keeps the files
	 */
	'blobs.reserve': 0x0415,
	'blobs.slot': 0x0416,
	'blobs.commit': 0x0417,
	'blobs.cancel': 0x0418,
	/**
	 * of a set in a bucket: a file's address; one a browser puts a slot's bytes to; whether they are there, landing them
	 */
	'blobs.link': 0x0419,
	'blobs.slotLink': 0x041a,
	'blobs.check': 0x041b,
	/**
	 * Answers once the store has the message, not once anyone handled it; in a
	 * database's transaction, it is handed over once the transaction commits.
	 */
	'channels.publish': 0x0a01,
	/**
	 * Answers once the subscription is registered, then sends batches within the
	 * client's credit until it cancels: a client that grants none falls behind.
	 */
	'channels.subscribe': 0x0a02,
	/**
	 * Counts the subscriptions of every connection and of the program that holds
	 * the store: the branch's own and the recursive ones of it and above it.
	 */
	'channels.subscribers': 0x0a03,
	'config.open': 0x0701,
	/**
	 * The config's value now, then each time it changes, until the client
	 * cancels: one stream a config a process, whose value every handle and
	 * watcher of it there takes.
	 */
	'config.follow': 0x0702,
	'config.update': 0x0703,
	'config.reset': 0x0704,
	/**
	 * A config read once from its layers and kept nowhere: its handle is 0 and its
	 * version 0, and a live setting is refused. The one call of a connection to no
	 * store, which a pipe opened on no directory is.
	 */
	'config.load': 0x0705,
	'jobs.queue.open': 0x0201,
	'jobs.schedule.open': 0x0202,
	'jobs.add': 0x0203,
	'jobs.set': 0x0204,
	'jobs.update': 0x0205,
	'jobs.cancel': 0x0206,
	'jobs.get': 0x0207,
	'jobs.list': 0x0208,
	'jobs.work': 0x0209,
	'jobs.step': 0x020a,
	'jobs.keep': 0x020b,
	'jobs.watch': 0x020c,
	'jobs.tx': 0x020d,
	'jobs.counts': 0x020e,
	/**
	 * Adds the job under the call's id, or brings the one there to the call:
	 * what differs written, its time, attempts and steps kept.
	 */
	'jobs.upsert': 0x020f,
	/**
	 * A schedule's one run as soon as a worker is free, its later times as they
	 * were: a schedule's handle alone.
	 */
	'jobs.runNow': 0x0210,
	/**
	 * Gathers what arrives under one id into one job: see jobs.Gather.
	 */
	'jobs.gather': 0x0211,
	/**
	 * An alert's handle takes jobs.work, jobs.cancel and jobs.runNow as a
	 * schedule's does.
	 */
	'jobs.alert.open': 0x0212,
	'jobs.alert.get': 0x0213,
	/**
	 * A run that waits for an answer, and the answer given to its job: changed is
	 * whether this answer is the one the job gets. A job that is gone is not_found.
	 */
	'jobs.await': 0x0220,
	'jobs.answer': 0x0221,
	/**
	 * Settles a job in the state unknown: changed is whether it was.
	 */
	'jobs.settle': 0x0222,
	'jobs.runs': 0x0223,
	'kv.bucket.open': 0x0101,
	'kv.get': 0x0102,
	'kv.has': 0x0103,
	'kv.set': 0x0104,
	'kv.create': 0x0105,
	'kv.take': 0x0106,
	'kv.delete': 0x0107,
	'kv.expire': 0x0108,
	'kv.clear': 0x0109,
	'kv.list': 0x010a,
	'kv.reseal': 0x010b,
	'kv.count': 0x010c,
	'kv.counters.open': 0x0110,
	'kv.counters.add': 0x0111,
	'kv.counters.get': 0x0112,
	'kv.counters.delete': 0x0113,
	'kv.counters.clear': 0x0114,
	'kv.rateLimit.open': 0x0120,
	'kv.quota.open': 0x0121,
	/**
	 * An allow with a wait is answered once its turn came, or at once when it
	 * cannot come in time or 512 of the connection's wait already, so that they
	 * never take every stream it may have; a CANCEL leaves the line.
	 */
	'kv.allow': 0x0122,
	'kv.peek': 0x0123,
	'kv.reset': 0x0124,
	'kv.refund': 0x0125,
	/**
	 * Lets no request of a rate limit's key through until expiresAt, or for ttl
	 * from now; on disk as it answers. A shorter pause changes nothing.
	 */
	'kv.pause': 0x0126,
	/**
	 * Counts n uses in every window of a quota's key, past their limits too, and
	 * answers how the key stands after it.
	 */
	'kv.charge': 0x0127,
	'kv.once.open': 0x0130,
	'kv.once.run': 0x0131,
	'kv.once.get': 0x0132,
	'kv.once.delete': 0x0133,
	/**
	 * Inside a transaction of the database that keeps the answers, as get and
	 * delete are too: the answer kept, or not found, and the run is the client's
	 * until the transaction ends.
	 */
	'kv.once.claim': 0x0135,
	'kv.once.keep': 0x0136,
	'kv.tx': 0x0140,
	/**
	 * Answers once the key is held, or held past the wait, `in_use`; a CANCEL
	 * takes the ask out of its line.
	 */
	'locks.hold': 0x0901,
	/**
	 * A lease that ran out or was revoked is `lost`.
	 */
	'locks.renew': 0x0902,
	'locks.release': 0x0903,
	/**
	 * Up, with nobody waiting or holding, for a key nothing was ever asked of.
	 */
	'locks.state': 0x0904,
	'metrics.read': 0x0601,
	'metrics.latest': 0x0602,
	'metrics.aggregate': 0x0603,
	'metrics.explain': 0x0604,
	'metrics.names': 0x0605,
	'metrics.labelNames': 0x0606,
	'metrics.labelValues': 0x0607,
	'metrics.description': 0x0608,
	'metrics.damaged': 0x0609,
	'metrics.ingest': 0x060a,
	'metrics.describe': 0x060b,
	'metrics.delete': 0x060c,
	'metrics.flush': 0x060d,
	'metrics.instruments': 0x060e,
	'metrics.ingestPrometheus': 0x060f,
	/**
	 * Answers its RESPONSE at once; the store's memory for the whole text is
	 * taken before a piece is kept, and the last piece is answered once the text
	 * is written, every series or none. A cancel or a lost connection leaves
	 * nothing written and lets go of what came.
	 */
	'metrics.uploadPrometheus': 0x0610,
	/**
	 * A gauge's range replaced in one write: a read sees it as it was or as it
	 * is, never half; the same samples sent again write nothing.
	 */
	'metrics.replace': 0x0611,
	/**
	 * An ingest's message in pieces, as uploadPrometheus takes a text: written
	 * once the last piece came, every series or none.
	 */
	'metrics.upload': 0x0612,
	'metrics.compare': 0x0613,
	'metrics.compareGroups': 0x0614,
	'records.open': 0x0501,
	'records.append': 0x0502,
	'records.list': 0x0503,
	'records.count': 0x0504,
	'records.top': 0x0505,
	'records.aggregate': 0x0506,
	'records.streams': 0x0507,
	'records.fieldNames': 0x0508,
	'records.poll': 0x0509,
	'records.tail': 0x050a,
	'records.lines': 0x050b,
	'records.damaged': 0x050c,
	'records.drop': 0x050d,
	'records.fields': 0x050e,
	'records.largest': 0x050f,
	'records.delete': 0x0510,
	'records.sessions': 0x0511,
	'search.open': 0x0b01,
	'search.set': 0x0b02,
	'search.setMany': 0x0b03,
	/**
	 * Answers whether the index held the document.
	 */
	'search.delete': 0x0b04,
	'search.get': 0x0b05,
	'search.search': 0x0b06,
	'search.status': 0x0b07,
	/**
	 * Drops an index and every document it holds, in the background.
	 */
	'search.dropIndex': 0x0b08,
	'search.list': 0x0b09,
	/**
	 * Fails only where every index failed, with the first failure.
	 */
	'search.searchMany': 0x0b0a,
	/**
	 * Stops the server as its closing does: the streams running finish, every
	 * connection is told GOAWAY, and a sidecar gives back SERVE and its directory.
	 */
	'server.stop': 0x0001,
	'server.clock': 0x0002,
	'sql.open': 0x0301,
	'sql.query': 0x0302,
	'sql.exec': 0x0303,
	'sql.batch': 0x0304,
	'sql.tx': 0x0305,
	'sql.columns': 0x0306,
	'sql.describe': 0x0307,
	'sql.mirror': 0x0308,
	'sql.begin': 0x0309,
	'sql.add': 0x030a,
	'sql.commit': 0x030b,
	'sql.drop': 0x030c,
	'sql.reader': 0x030d,
	'sql.live.read': 0x0320,
	'sql.live.current': 0x0321,
	/**
	 * One change after another, as commits make them, until the client cancels or
	 * the store closes. The next is computed only once the client gave back the
	 * credit the last one took: a client gives a change's last part back when its
	 * program asks for the next, so that a slow one is sent fewer and larger.
	 */
	'sql.live.changes': 0x0322,
	/**
	 * Inside a transaction alone, as a call of sql.TxCall: a conflict when the
	 * answer is another, and the transaction stays as it was.
	 */
	'sql.live.expect': 0x0323,
	'sql.log.open': 0x0330,
	'sql.log.append': 0x0331,
	'sql.log.list': 0x0332,
	/**
	 * The entries after a number and then each as its commit makes it, until the
	 * client cancels or the store closes. The next page is read only once the
	 * client gave back the credit the last one took.
	 */
	'sql.log.tail': 0x0333,
	'sql.log.compact': 0x0334,
	'sql.log.drop': 0x0335,
	'sql.table.follow': 0x0336,
	'sql.table.changes': 0x0337,
	'sql.table.tail': 0x0338,
	'sql.table.unfollow': 0x0339,
	'sql.log.delete': 0x033a,
	/**
	 * Inside a transaction alone, as a call of sql.TxCall.
	 */
	'sql.undoable': 0x0340,
	'sql.undo': 0x0341,
	/**
	 * Inside a transaction opened with preview alone, as a call of sql.TxCall:
	 * every row changed so far, in as many answers as they take.
	 */
	'sql.preview': 0x0342,
	'sql.track': 0x0343,
	/**
	 * What a replace would change, nothing written: its difference in parts, each
	 * within the client's credit. Inside a transaction, a call of sql.TxCall too.
	 */
	'sql.mirror.diff': 0x0350,
	/**
	 * Inside a transaction alone, as a call of sql.TxCall.
	 */
	'sql.mirror.part': 0x0351,
	'sql.fork': 0x0360,
	/**
	 * Removes a fork at once: every handle of it is closed from then on.
	 */
	'sql.fork.drop': 0x0361,
} as const

export type Method = keyof typeof methods

/**
 * What a backup takes beside every engine's files: the files of the
 * program's it includes, by their paths inside the store's directory, and
 * whether it includes the store's encryption key.
 */
export const BackupWrite = message(
	'backup.Write',
	{
		include: [1, list(str)],
		includeEncryptionKey: [2, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.include !== undefined) {
				w.field(1)
				w.array(v.include.length)
				for (const item0 of v.include) {
					w.str(item0)
				}
				n++
			}
			if (v.includeEncryptionKey !== undefined) {
				w.field(2)
				w.bool(v.includeEncryptionKey)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $include: string[] | undefined
			let $includeEncryptionKey: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$include = items0
						break
					}
					case 2:
						$includeEncryptionKey = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { include: $include, includeEncryptionKey: $includeEncryptionKey }
		},
	},
)

/**
 * A piece of the zip, in order.
 */
export const BackupPiece = message(
	'backup.Piece',
	{
		bytes: [1, bin],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.bytes !== undefined) {
				w.field(1)
				w.bin(v.bytes)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $bytes: Uint8Array | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$bytes = r.bytes()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { bytes: $bytes }
		},
	},
)

/**
 * What the backup holds, once its zip has gone whole.
 */
export const BackupWritten = message(
	'backup.Written',
	{
		files: [1, uint],
		bytes: [2, uint],
		/** the store seals values with a key the backup does not hold */
		keyLeftOut: [3, bool],
		/** the databases opened with backup false, which it holds nothing of */
		excluded: [4, list(str)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.files !== undefined) {
				w.field(1)
				w.uint(v.files)
				n++
			}
			if (v.bytes !== undefined) {
				w.field(2)
				w.uint(v.bytes)
				n++
			}
			if (v.keyLeftOut !== undefined) {
				w.field(3)
				w.bool(v.keyLeftOut)
				n++
			}
			if (v.excluded !== undefined) {
				w.field(4)
				w.array(v.excluded.length)
				for (const item0 of v.excluded) {
					w.str(item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $files: number | undefined
			let $bytes: number | undefined
			let $keyLeftOut: boolean | undefined
			let $excluded: string[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$files = r.uint()
						break
					case 2:
						$bytes = r.uint()
						break
					case 3:
						$keyLeftOut = r.bool()
						break
					case 4: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$excluded = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { files: $files, bytes: $bytes, keyLeftOut: $keyLeftOut, excluded: $excluded }
		},
	},
)

/**
 * The bound of a set's builds: a getOrCreate past it waits for its turn, and
 * one past maxWaiting fails limit at once. One that waits for another's run of
 * its path is no build.
 */
export const BlobsBuilds = message(
	'blobs.Builds',
	{
		/** one at least */
		concurrency: [1, uint],
		/** any number when absent */
		maxWaiting: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.concurrency !== undefined) {
				w.field(1)
				w.uint(v.concurrency)
				n++
			}
			if (v.maxWaiting !== undefined) {
				w.field(2)
				w.uint(v.maxWaiting)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $concurrency: number | undefined
			let $maxWaiting: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$concurrency = r.uint()
						break
					case 2:
						$maxWaiting = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { concurrency: $concurrency, maxWaiting: $maxWaiting }
		},
	},
)

/**
 * A bucket of S3, or of a service that speaks as it does. The set keeps the
 * endpoint, the bucket and the prefix; its keys stay in the server's memory.
 */
export const BlobsS3 = message(
	'blobs.S3',
	{
		/** https:// and a host */
		endpoint: [1, str],
		bucket: [2, str],
		/** us-east-1 when empty */
		region: [3, str],
		/** what every object's key starts with */
		prefix: [4, str],
		accessKey: [5, str],
		secretKey: [6, str],
		/** how long an object stays once no file names it; 7 days when absent */
		keep: [7, uint],
		/** takes the prefix over from the store that wrote it first */
		adopt: [8, bool],
		/** path, https://host/bucket/key, or virtual, https://bucket.host/key; path when absent */
		addressing: [9, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.endpoint !== undefined) {
				w.field(1)
				w.str(v.endpoint)
				n++
			}
			if (v.bucket !== undefined) {
				w.field(2)
				w.str(v.bucket)
				n++
			}
			if (v.region !== undefined) {
				w.field(3)
				w.str(v.region)
				n++
			}
			if (v.prefix !== undefined) {
				w.field(4)
				w.str(v.prefix)
				n++
			}
			if (v.accessKey !== undefined) {
				w.field(5)
				w.str(v.accessKey)
				n++
			}
			if (v.secretKey !== undefined) {
				w.field(6)
				w.str(v.secretKey)
				n++
			}
			if (v.keep !== undefined) {
				w.field(7)
				w.uint(v.keep)
				n++
			}
			if (v.adopt !== undefined) {
				w.field(8)
				w.bool(v.adopt)
				n++
			}
			if (v.addressing !== undefined) {
				w.field(9)
				w.str(v.addressing)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $endpoint: string | undefined
			let $bucket: string | undefined
			let $region: string | undefined
			let $prefix: string | undefined
			let $accessKey: string | undefined
			let $secretKey: string | undefined
			let $keep: number | undefined
			let $adopt: boolean | undefined
			let $addressing: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$endpoint = r.str()
						break
					case 2:
						$bucket = r.str()
						break
					case 3:
						$region = r.str()
						break
					case 4:
						$prefix = r.str()
						break
					case 5:
						$accessKey = r.str()
						break
					case 6:
						$secretKey = r.str()
						break
					case 7:
						$keep = r.uint()
						break
					case 8:
						$adopt = r.bool()
						break
					case 9:
						$addressing = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				endpoint: $endpoint,
				bucket: $bucket,
				region: $region,
				prefix: $prefix,
				accessKey: $accessKey,
				secretKey: $secretKey,
				keep: $keep,
				adopt: $adopt,
				addressing: $addressing,
			}
		},
	},
)

/**
 * Where a call stands: the files, a folder's segments, a path within it.
 */
export const BlobsAt = message(
	'blobs.At',
	{
		handle: [1, uint],
		folder: [2, list(str)],
		path: [3, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.folder !== undefined) {
				w.field(2)
				w.array(v.folder.length)
				for (const item0 of v.folder) {
					w.str(item0)
				}
				n++
			}
			if (v.path !== undefined) {
				w.field(3)
				w.str(v.path)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $folder: string[] | undefined
			let $path: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$folder = items0
						break
					}
					case 3:
						$path = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, folder: $folder, path: $path }
		},
	},
)

/**
 * What a file carries: what serving it needs.
 */
export const BlobsInfo = message(
	'blobs.Info',
	{
		/** within the folder the call stood in */
		path: [1, str],
		size: [2, uint],
		/** the SHA-256 of its bytes in hex, quoted */
		etag: [3, str],
		contentType: [4, str],
		lastModified: [5, int],
		expires: [6, int],
		meta: [7, names(str)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.path !== undefined) {
				w.field(1)
				w.str(v.path)
				n++
			}
			if (v.size !== undefined) {
				w.field(2)
				w.uint(v.size)
				n++
			}
			if (v.etag !== undefined) {
				w.field(3)
				w.str(v.etag)
				n++
			}
			if (v.contentType !== undefined) {
				w.field(4)
				w.str(v.contentType)
				n++
			}
			if (v.lastModified !== undefined) {
				w.field(5)
				w.int(v.lastModified)
				n++
			}
			if (v.expires !== undefined) {
				w.field(6)
				w.int(v.expires)
				n++
			}
			if (v.meta !== undefined) {
				w.field(7)
				writeNames(w, v.meta, str.write)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $path: string | undefined
			let $size: number | undefined
			let $etag: string | undefined
			let $contentType: string | undefined
			let $lastModified: number | undefined
			let $expires: number | undefined
			let $meta: Record<string, string> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$path = r.str()
						break
					case 2:
						$size = r.uint()
						break
					case 3:
						$etag = r.str()
						break
					case 4:
						$contentType = r.str()
						break
					case 5:
						$lastModified = r.int()
						break
					case 6:
						$expires = r.int()
						break
					case 7:
						$meta = readNames(r, str.read)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				path: $path,
				size: $size,
				etag: $etag,
				contentType: $contentType,
				lastModified: $lastModified,
				expires: $expires,
				meta: $meta,
			}
		},
	},
)

/**
 * A write of a whole file: a put, or with create a write only where no file
 * is. Its bytes are in the message, or, for an upload, the DATA that follow.
 */
export const BlobsWrite = message(
	'blobs.Write',
	{
		handle: [1, uint],
		folder: [2, list(str)],
		path: [3, str],
		contentType: [4, str],
		meta: [5, names(str)],
		/** the file's own term, from its write */
		ttl: [6, uint],
		/** the ETag of the one file it may replace */
		ifMatch: [7, str],
		/** the body's length: one longer or shorter is refused */
		size: [8, uint],
		/** writes only where no file is */
		create: [9, bool],
		/** a put's whole body; nothing for an upload */
		bytes: [10, bin],
		/** a getOrCreate's stream on this connection: the write lands its run, only while that run's claim holds the path and only where no file is, and info is none when it did not */
		fill: [11, uint],
		/** the id of the path's reservation, which the bytes land in rather than the path: beside size alone, never contentType, meta, ttl, ifMatch, create or fill */
		slot: [12, uint],
		/** beside fill, a put's alone: the bytes go to the getOrCreates that waited for the run, as it ends, and are written nowhere; info is what they carry */
		uncached: [13, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.folder !== undefined) {
				w.field(2)
				w.array(v.folder.length)
				for (const item0 of v.folder) {
					w.str(item0)
				}
				n++
			}
			if (v.path !== undefined) {
				w.field(3)
				w.str(v.path)
				n++
			}
			if (v.contentType !== undefined) {
				w.field(4)
				w.str(v.contentType)
				n++
			}
			if (v.meta !== undefined) {
				w.field(5)
				writeNames(w, v.meta, str.write)
				n++
			}
			if (v.ttl !== undefined) {
				w.field(6)
				w.uint(v.ttl)
				n++
			}
			if (v.ifMatch !== undefined) {
				w.field(7)
				w.str(v.ifMatch)
				n++
			}
			if (v.size !== undefined) {
				w.field(8)
				w.uint(v.size)
				n++
			}
			if (v.create !== undefined) {
				w.field(9)
				w.bool(v.create)
				n++
			}
			if (v.bytes !== undefined) {
				w.field(10)
				w.bin(v.bytes)
				n++
			}
			if (v.fill !== undefined) {
				w.field(11)
				w.uint(v.fill)
				n++
			}
			if (v.slot !== undefined) {
				w.field(12)
				w.uint(v.slot)
				n++
			}
			if (v.uncached !== undefined) {
				w.field(13)
				w.bool(v.uncached)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $folder: string[] | undefined
			let $path: string | undefined
			let $contentType: string | undefined
			let $meta: Record<string, string> | undefined
			let $ttl: number | undefined
			let $ifMatch: string | undefined
			let $size: number | undefined
			let $create: boolean | undefined
			let $bytes: Uint8Array | undefined
			let $fill: number | undefined
			let $slot: number | undefined
			let $uncached: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$folder = items0
						break
					}
					case 3:
						$path = r.str()
						break
					case 4:
						$contentType = r.str()
						break
					case 5:
						$meta = readNames(r, str.read)
						break
					case 6:
						$ttl = r.uint()
						break
					case 7:
						$ifMatch = r.str()
						break
					case 8:
						$size = r.uint()
						break
					case 9:
						$create = r.bool()
						break
					case 10:
						$bytes = r.bytes()
						break
					case 11:
						$fill = r.uint()
						break
					case 12:
						$slot = r.uint()
						break
					case 13:
						$uncached = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				handle: $handle,
				folder: $folder,
				path: $path,
				contentType: $contentType,
				meta: $meta,
				ttl: $ttl,
				ifMatch: $ifMatch,
				size: $size,
				create: $create,
				bytes: $bytes,
				fill: $fill,
				slot: $slot,
				uncached: $uncached,
			}
		},
	},
)

/**
 * What a write wrote: none when a create found a file there.
 */
export const BlobsWritten = message(
	'blobs.Written',
	{
		info: [1, BlobsInfo],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.info !== undefined) {
				w.field(1)
				BlobsInfo.write(w, v.info)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $info: Read<typeof BlobsInfo.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$info = BlobsInfo.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { info: $info }
		},
	},
)

/**
 * A piece of a file's bytes: an upload's DATA from the client, a read's from
 * the server. A piece of a growing directory's file brings the file's size
 * and time as it was read, so that the reader sees it moved.
 */
export const BlobsPiece = message(
	'blobs.Piece',
	{
		bytes: [1, bin],
		size: [2, uint],
		lastModified: [3, int],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.bytes !== undefined) {
				w.field(1)
				w.bin(v.bytes)
				n++
			}
			if (v.size !== undefined) {
				w.field(2)
				w.uint(v.size)
				n++
			}
			if (v.lastModified !== undefined) {
				w.field(3)
				w.int(v.lastModified)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $bytes: Uint8Array | undefined
			let $size: number | undefined
			let $lastModified: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$bytes = r.bytes()
						break
					case 2:
						$size = r.uint()
						break
					case 3:
						$lastModified = r.int()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { bytes: $bytes, size: $size, lastModified: $lastModified }
		},
	},
)

/**
 * A get's answer: what the file carries, none when there is no file, and all
 * its bytes when they fit one message; a larger file's are left to blobs.read,
 * so that a read of a range sends no byte before it.
 */
export const BlobsGot = message(
	'blobs.Got',
	{
		info: [1, BlobsInfo],
		/** the whole file, or nothing when it is larger */
		bytes: [2, bin],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.info !== undefined) {
				w.field(1)
				BlobsInfo.write(w, v.info)
				n++
			}
			if (v.bytes !== undefined) {
				w.field(2)
				w.bin(v.bytes)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $info: Read<typeof BlobsInfo.fields> | undefined
			let $bytes: Uint8Array | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$info = BlobsInfo.read(r)
						break
					case 2:
						$bytes = r.bytes()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { info: $info, bytes: $bytes }
		},
	},
)

/**
 * A read of a file's bytes, as S3's GET with a range and If-Match: the whole
 * file, checked, its last piece sent once its bytes matched their SHA-256 and a
 * changed byte ending the stream corrupt instead; or a range, not checked.
 */
export const BlobsRead = message(
	'blobs.Read',
	{
		handle: [1, uint],
		folder: [2, list(str)],
		path: [3, str],
		/** the ETag a get gave: another file there, or none, is a conflict */
		ifMatch: [4, str],
		/** from the first byte when absent */
		offset: [5, uint],
		/** to the last byte when absent */
		length: [6, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.folder !== undefined) {
				w.field(2)
				w.array(v.folder.length)
				for (const item0 of v.folder) {
					w.str(item0)
				}
				n++
			}
			if (v.path !== undefined) {
				w.field(3)
				w.str(v.path)
				n++
			}
			if (v.ifMatch !== undefined) {
				w.field(4)
				w.str(v.ifMatch)
				n++
			}
			if (v.offset !== undefined) {
				w.field(5)
				w.uint(v.offset)
				n++
			}
			if (v.length !== undefined) {
				w.field(6)
				w.uint(v.length)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $folder: string[] | undefined
			let $path: string | undefined
			let $ifMatch: string | undefined
			let $offset: number | undefined
			let $length: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$folder = items0
						break
					}
					case 3:
						$path = r.str()
						break
					case 4:
						$ifMatch = r.str()
						break
					case 5:
						$offset = r.uint()
						break
					case 6:
						$length = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				handle: $handle,
				folder: $folder,
				path: $path,
				ifMatch: $ifMatch,
				offset: $offset,
				length: $length,
			}
		},
	},
)

export const BlobsHead = message(
	'blobs.Head',
	{
		info: [1, BlobsInfo],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.info !== undefined) {
				w.field(1)
				BlobsInfo.write(w, v.info)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $info: Read<typeof BlobsInfo.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$info = BlobsInfo.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { info: $info }
		},
	},
)

export const BlobsDelete = message(
	'blobs.Delete',
	{
		handle: [1, uint],
		folder: [2, list(str)],
		path: [3, str],
		ifMatch: [4, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.folder !== undefined) {
				w.field(2)
				w.array(v.folder.length)
				for (const item0 of v.folder) {
					w.str(item0)
				}
				n++
			}
			if (v.path !== undefined) {
				w.field(3)
				w.str(v.path)
				n++
			}
			if (v.ifMatch !== undefined) {
				w.field(4)
				w.str(v.ifMatch)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $folder: string[] | undefined
			let $path: string | undefined
			let $ifMatch: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$folder = items0
						break
					}
					case 3:
						$path = r.str()
						break
					case 4:
						$ifMatch = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, folder: $folder, path: $path, ifMatch: $ifMatch }
		},
	},
)

/**
 * A copy or a rename: from a path to another of the same folder. A file at
 * to is a conflict, unless ifMatch names the version to replace.
 */
export const BlobsMove = message(
	'blobs.Move',
	{
		handle: [1, uint],
		folder: [2, list(str)],
		from: [3, str],
		to: [4, str],
		ifMatch: [5, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.folder !== undefined) {
				w.field(2)
				w.array(v.folder.length)
				for (const item0 of v.folder) {
					w.str(item0)
				}
				n++
			}
			if (v.from !== undefined) {
				w.field(3)
				w.str(v.from)
				n++
			}
			if (v.to !== undefined) {
				w.field(4)
				w.str(v.to)
				n++
			}
			if (v.ifMatch !== undefined) {
				w.field(5)
				w.str(v.ifMatch)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $folder: string[] | undefined
			let $from: string | undefined
			let $to: string | undefined
			let $ifMatch: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$folder = items0
						break
					}
					case 3:
						$from = r.str()
						break
					case 4:
						$to = r.str()
						break
					case 5:
						$ifMatch = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, folder: $folder, from: $from, to: $to, ifMatch: $ifMatch }
		},
	},
)

export const BlobsExpire = message(
	'blobs.Expire',
	{
		handle: [1, uint],
		folder: [2, list(str)],
		path: [3, str],
		after: [4, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.folder !== undefined) {
				w.field(2)
				w.array(v.folder.length)
				for (const item0 of v.folder) {
					w.str(item0)
				}
				n++
			}
			if (v.path !== undefined) {
				w.field(3)
				w.str(v.path)
				n++
			}
			if (v.after !== undefined) {
				w.field(4)
				w.uint(v.after)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $folder: string[] | undefined
			let $path: string | undefined
			let $after: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$folder = items0
						break
					}
					case 3:
						$path = r.str()
						break
					case 4:
						$after = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, folder: $folder, path: $path, after: $after }
		},
	},
)

export const BlobsFound = message(
	'blobs.Found',
	{
		found: [1, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.found !== undefined) {
				w.field(1)
				w.bool(v.found)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $found: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$found = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { found: $found }
		},
	},
)

/**
 * A page of a folder's files, in the byte order of their paths.
 */
export const BlobsList = message(
	'blobs.List',
	{
		handle: [1, uint],
		folder: [2, list(str)],
		/** text within the folder */
		prefix: [3, str],
		/** a page's next */
		after: [4, str],
		/** 1000 at most, and when absent */
		limit: [5, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.folder !== undefined) {
				w.field(2)
				w.array(v.folder.length)
				for (const item0 of v.folder) {
					w.str(item0)
				}
				n++
			}
			if (v.prefix !== undefined) {
				w.field(3)
				w.str(v.prefix)
				n++
			}
			if (v.after !== undefined) {
				w.field(4)
				w.str(v.after)
				n++
			}
			if (v.limit !== undefined) {
				w.field(5)
				w.uint(v.limit)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $folder: string[] | undefined
			let $prefix: string | undefined
			let $after: string | undefined
			let $limit: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$folder = items0
						break
					}
					case 3:
						$prefix = r.str()
						break
					case 4:
						$after = r.str()
						break
					case 5:
						$limit = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, folder: $folder, prefix: $prefix, after: $after, limit: $limit }
		},
	},
)

export const BlobsPage = message(
	'blobs.Page',
	{
		files: [1, list(BlobsInfo)],
		next: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.files !== undefined) {
				w.field(1)
				w.array(v.files.length)
				for (const item0 of v.files) {
					BlobsInfo.write(w, item0)
				}
				n++
			}
			if (v.next !== undefined) {
				w.field(2)
				w.str(v.next)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $files: Read<typeof BlobsInfo.fields>[] | undefined
			let $next: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof BlobsInfo.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(BlobsInfo.read(r))
						}
						r.leave()
						$files = items0
						break
					}
					case 2:
						$next = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { files: $files, next: $next }
		},
	},
)

export const BlobsFolder = message(
	'blobs.Folder',
	{
		handle: [1, uint],
		folder: [2, list(str)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.folder !== undefined) {
				w.field(2)
				w.array(v.folder.length)
				for (const item0 of v.folder) {
					w.str(item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $folder: string[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$folder = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, folder: $folder }
		},
	},
)

export const BlobsUsage = message(
	'blobs.Usage',
	{
		count: [1, uint],
		size: [2, uint],
		/** the set's ceiling, none when it keeps none */
		maxSize: [3, uint],
		/** the files the ceiling removed since the store opened */
		evictions: [4, uint],
		/** the bytes held for files to come, which count toward the ceilings beside size */
		reserved: [5, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.count !== undefined) {
				w.field(1)
				w.uint(v.count)
				n++
			}
			if (v.size !== undefined) {
				w.field(2)
				w.uint(v.size)
				n++
			}
			if (v.maxSize !== undefined) {
				w.field(3)
				w.uint(v.maxSize)
				n++
			}
			if (v.evictions !== undefined) {
				w.field(4)
				w.uint(v.evictions)
				n++
			}
			if (v.reserved !== undefined) {
				w.field(5)
				w.uint(v.reserved)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $count: number | undefined
			let $size: number | undefined
			let $maxSize: number | undefined
			let $evictions: number | undefined
			let $reserved: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$count = r.uint()
						break
					case 2:
						$size = r.uint()
						break
					case 3:
						$maxSize = r.uint()
						break
					case 4:
						$evictions = r.uint()
						break
					case 5:
						$reserved = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				count: $count,
				size: $size,
				maxSize: $maxSize,
				evictions: $evictions,
				reserved: $reserved,
			}
		},
	},
)

/**
 * Holds the place of a file before its bytes come: its size counts toward the
 * set's ceiling and the folder's bound from the answer on, until a commit, a
 * cancel or a clear ends it or its hold runs out.
 */
export const BlobsReserve = message(
	'blobs.Reserve',
	{
		handle: [1, uint],
		folder: [2, list(str)],
		/** one that holds a live reservation is a conflict */
		path: [3, str],
		/** what its body is exactly */
		size: [4, uint],
		/** how long the place is held */
		hold: [5, uint],
		contentType: [6, str],
		meta: [7, names(str)],
		/** the file's own term, from its commit */
		ttl: [8, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.folder !== undefined) {
				w.field(2)
				w.array(v.folder.length)
				for (const item0 of v.folder) {
					w.str(item0)
				}
				n++
			}
			if (v.path !== undefined) {
				w.field(3)
				w.str(v.path)
				n++
			}
			if (v.size !== undefined) {
				w.field(4)
				w.uint(v.size)
				n++
			}
			if (v.hold !== undefined) {
				w.field(5)
				w.uint(v.hold)
				n++
			}
			if (v.contentType !== undefined) {
				w.field(6)
				w.str(v.contentType)
				n++
			}
			if (v.meta !== undefined) {
				w.field(7)
				writeNames(w, v.meta, str.write)
				n++
			}
			if (v.ttl !== undefined) {
				w.field(8)
				w.uint(v.ttl)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $folder: string[] | undefined
			let $path: string | undefined
			let $size: number | undefined
			let $hold: number | undefined
			let $contentType: string | undefined
			let $meta: Record<string, string> | undefined
			let $ttl: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$folder = items0
						break
					}
					case 3:
						$path = r.str()
						break
					case 4:
						$size = r.uint()
						break
					case 5:
						$hold = r.uint()
						break
					case 6:
						$contentType = r.str()
						break
					case 7:
						$meta = readNames(r, str.read)
						break
					case 8:
						$ttl = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				handle: $handle,
				folder: $folder,
				path: $path,
				size: $size,
				hold: $hold,
				contentType: $contentType,
				meta: $meta,
				ttl: $ttl,
			}
		},
	},
)

/**
 * A place held: what its commit publishes once its bytes landed, by a
 * blobs.put or a blobs.upload whose slot names its id.
 */
export const BlobsSlot = message(
	'blobs.Slot',
	{
		/** within the folder the call stood in */
		path: [1, str],
		id: [2, uint],
		size: [3, uint],
		contentType: [4, str],
		meta: [5, names(str)],
		/** when its hold runs out */
		expires: [6, int],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.path !== undefined) {
				w.field(1)
				w.str(v.path)
				n++
			}
			if (v.id !== undefined) {
				w.field(2)
				w.uint(v.id)
				n++
			}
			if (v.size !== undefined) {
				w.field(3)
				w.uint(v.size)
				n++
			}
			if (v.contentType !== undefined) {
				w.field(4)
				w.str(v.contentType)
				n++
			}
			if (v.meta !== undefined) {
				w.field(5)
				writeNames(w, v.meta, str.write)
				n++
			}
			if (v.expires !== undefined) {
				w.field(6)
				w.int(v.expires)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $path: string | undefined
			let $id: number | undefined
			let $size: number | undefined
			let $contentType: string | undefined
			let $meta: Record<string, string> | undefined
			let $expires: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$path = r.str()
						break
					case 2:
						$id = r.uint()
						break
					case 3:
						$size = r.uint()
						break
					case 4:
						$contentType = r.str()
						break
					case 5:
						$meta = readNames(r, str.read)
						break
					case 6:
						$expires = r.int()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				path: $path,
				id: $id,
				size: $size,
				contentType: $contentType,
				meta: $meta,
				expires: $expires,
			}
		},
	},
)

export const BlobsSlotFound = message(
	'blobs.SlotFound',
	{
		slot: [1, BlobsSlot],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.slot !== undefined) {
				w.field(1)
				BlobsSlot.write(w, v.slot)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $slot: Read<typeof BlobsSlot.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$slot = BlobsSlot.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { slot: $slot }
		},
	},
)

export const BlobsSlotAt = message(
	'blobs.SlotAt',
	{
		handle: [1, uint],
		folder: [2, list(str)],
		path: [3, str],
		id: [4, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.folder !== undefined) {
				w.field(2)
				w.array(v.folder.length)
				for (const item0 of v.folder) {
					w.str(item0)
				}
				n++
			}
			if (v.path !== undefined) {
				w.field(3)
				w.str(v.path)
				n++
			}
			if (v.id !== undefined) {
				w.field(4)
				w.uint(v.id)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $folder: string[] | undefined
			let $path: string | undefined
			let $id: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$folder = items0
						break
					}
					case 3:
						$path = r.str()
						break
					case 4:
						$id = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, folder: $folder, path: $path, id: $id }
		},
	},
)

/**
 * An address that reads a file from its set's bucket, whoever has it.
 */
export const BlobsLink = message(
	'blobs.Link',
	{
		handle: [1, uint],
		folder: [2, list(str)],
		path: [3, str],
		/** 7 days at most */
		ttl: [4, uint],
		/** what a browser saves the file as, rather than show it */
		download: [5, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.folder !== undefined) {
				w.field(2)
				w.array(v.folder.length)
				for (const item0 of v.folder) {
					w.str(item0)
				}
				n++
			}
			if (v.path !== undefined) {
				w.field(3)
				w.str(v.path)
				n++
			}
			if (v.ttl !== undefined) {
				w.field(4)
				w.uint(v.ttl)
				n++
			}
			if (v.download !== undefined) {
				w.field(5)
				w.str(v.download)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $folder: string[] | undefined
			let $path: string | undefined
			let $ttl: number | undefined
			let $download: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$folder = items0
						break
					}
					case 3:
						$path = r.str()
						break
					case 4:
						$ttl = r.uint()
						break
					case 5:
						$download = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, folder: $folder, path: $path, ttl: $ttl, download: $download }
		},
	},
)

export const BlobsLinked = message(
	'blobs.Linked',
	{
		/** none when no file is there; a slot's always is */
		url: [1, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.url !== undefined) {
				w.field(1)
				w.str(v.url)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $url: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$url = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { url: $url }
		},
	},
)

/**
 * A change of a set's ceiling, which every handle follows from its commit:
 * a lower one evicts at once, and one the set keeps already writes nothing.
 */
export const BlobsSetMaxSize = message(
	'blobs.SetMaxSize',
	{
		handle: [1, uint],
		/** none removes the ceiling */
		maxSize: [2, uint],
		/** evict or refuse; what the set does now when absent */
		whenFull: [3, str],
		/** changes it only while the set keeps this ceiling: another is a conflict */
		ifCurrent: [4, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.maxSize !== undefined) {
				w.field(2)
				w.uint(v.maxSize)
				n++
			}
			if (v.whenFull !== undefined) {
				w.field(3)
				w.str(v.whenFull)
				n++
			}
			if (v.ifCurrent !== undefined) {
				w.field(4)
				w.uint(v.ifCurrent)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $maxSize: number | undefined
			let $whenFull: string | undefined
			let $ifCurrent: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$maxSize = r.uint()
						break
					case 3:
						$whenFull = r.str()
						break
					case 4:
						$ifCurrent = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, maxSize: $maxSize, whenFull: $whenFull, ifCurrent: $ifCurrent }
		},
	},
)

/**
 * Removes files in the eviction's order until the set holds at most to
 * bytes, a batch of 10,000 a commit; a refusing set is invalid.
 */
export const BlobsTrim = message(
	'blobs.Trim',
	{
		handle: [1, uint],
		to: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.to !== undefined) {
				w.field(2)
				w.uint(v.to)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $to: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$to = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, to: $to }
		},
	},
)

export const BlobsTrimmed = message(
	'blobs.Trimmed',
	{
		evictions: [1, uint],
		/** the files' sizes, as usage counts them */
		freed: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.evictions !== undefined) {
				w.field(1)
				w.uint(v.evictions)
				n++
			}
			if (v.freed !== undefined) {
				w.field(2)
				w.uint(v.freed)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $evictions: number | undefined
			let $freed: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$evictions = r.uint()
						break
					case 2:
						$freed = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { evictions: $evictions, freed: $freed }
		},
	},
)

/**
 * Opens a directory by name: a folder of the server's machine, which the
 * store lists and reads and never writes. Its handle takes get, head, list,
 * usage and read as a set of files' does, each answered from the list the
 * last scan wrote but a get's and a read's bytes, which come from the disk;
 * every call that writes a file is invalid. A connection that came with a
 * token names no path: it opens the directory the server was given under the
 * name, and one the server was not given is invalid.
 */
export const BlobsDirectory = message(
	'blobs.Directory',
	{
		/** [a-z0-9][a-z0-9_-]{0,63}, never a set of files' name too */
		name: [1, str],
		/** the folder on the server's machine; the server's own when absent */
		path: [2, str],
		/** a scan on the store's background work, a period apart */
		every: [3, uint],
		/** names a scan passes over, * for any run of a name's characters */
		ignore: [4, list(str)],
		/** a read holds to no version and goes up to the size now */
		growing: [5, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.path !== undefined) {
				w.field(2)
				w.str(v.path)
				n++
			}
			if (v.every !== undefined) {
				w.field(3)
				w.uint(v.every)
				n++
			}
			if (v.ignore !== undefined) {
				w.field(4)
				w.array(v.ignore.length)
				for (const item0 of v.ignore) {
					w.str(item0)
				}
				n++
			}
			if (v.growing !== undefined) {
				w.field(5)
				w.bool(v.growing)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $path: string | undefined
			let $every: number | undefined
			let $ignore: string[] | undefined
			let $growing: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$path = r.str()
						break
					case 3:
						$every = r.uint()
						break
					case 4: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$ignore = items0
						break
					}
					case 5:
						$growing = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, path: $path, every: $every, ignore: $ignore, growing: $growing }
		},
	},
)

/**
 * What a scan found, and what the list holds once it ended.
 */
export const BlobsScanned = message(
	'blobs.Scanned',
	{
		added: [1, uint],
		changed: [2, uint],
		removed: [3, uint],
		/** what it met and could not list: a link, a folder it cannot read, another disk */
		skipped: [4, uint],
		count: [5, uint],
		size: [6, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.added !== undefined) {
				w.field(1)
				w.uint(v.added)
				n++
			}
			if (v.changed !== undefined) {
				w.field(2)
				w.uint(v.changed)
				n++
			}
			if (v.removed !== undefined) {
				w.field(3)
				w.uint(v.removed)
				n++
			}
			if (v.skipped !== undefined) {
				w.field(4)
				w.uint(v.skipped)
				n++
			}
			if (v.count !== undefined) {
				w.field(5)
				w.uint(v.count)
				n++
			}
			if (v.size !== undefined) {
				w.field(6)
				w.uint(v.size)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $added: number | undefined
			let $changed: number | undefined
			let $removed: number | undefined
			let $skipped: number | undefined
			let $count: number | undefined
			let $size: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$added = r.uint()
						break
					case 2:
						$changed = r.uint()
						break
					case 3:
						$removed = r.uint()
						break
					case 4:
						$skipped = r.uint()
						break
					case 5:
						$count = r.uint()
						break
					case 6:
						$size = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				added: $added,
				changed: $changed,
				removed: $removed,
				skipped: $skipped,
				count: $count,
				size: $size,
			}
		},
	},
)

/**
 * The changes of a directory past a cursor, from the first file it listed
 * when absent.
 */
export const BlobsSince = message(
	'blobs.Since',
	{
		handle: [1, uint],
		/** a page's next */
		after: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.after !== undefined) {
				w.field(2)
				w.str(v.after)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $after: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$after = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, after: $after }
		},
	},
)

export const BlobsChange = message(
	'blobs.Change',
	{
		/** the whole path in the directory */
		path: [1, str],
		/** added, changed or removed */
		change: [2, str],
		/** none once removed */
		info: [3, BlobsInfo],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.path !== undefined) {
				w.field(1)
				w.str(v.path)
				n++
			}
			if (v.change !== undefined) {
				w.field(2)
				w.str(v.change)
				n++
			}
			if (v.info !== undefined) {
				w.field(3)
				BlobsInfo.write(w, v.info)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $path: string | undefined
			let $change: string | undefined
			let $info: Read<typeof BlobsInfo.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$path = r.str()
						break
					case 2:
						$change = r.str()
						break
					case 3:
						$info = BlobsInfo.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { path: $path, change: $change, info: $info }
		},
	},
)

/**
 * A page of changes in the order the scans wrote them, 1000 at most; next is
 * always there, with no items the cursor to ask from after the next scan.
 */
export const BlobsChanges = message(
	'blobs.Changes',
	{
		items: [1, list(BlobsChange)],
		next: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.items !== undefined) {
				w.field(1)
				w.array(v.items.length)
				for (const item0 of v.items) {
					BlobsChange.write(w, item0)
				}
				n++
			}
			if (v.next !== undefined) {
				w.field(2)
				w.str(v.next)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $items: Read<typeof BlobsChange.fields>[] | undefined
			let $next: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof BlobsChange.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(BlobsChange.read(r))
						}
						r.leave()
						$items = items0
						break
					}
					case 2:
						$next = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { items: $items, next: $next }
		},
	},
)

/**
 * A getOrCreate of a path: the file there, or the run of the function that
 * makes it, handed to the client while no other run holds the path's claim.
 */
export const BlobsClaim = message(
	'blobs.Claim',
	{
		handle: [1, uint],
		folder: [2, list(str)],
		path: [3, str],
		/** how long the run holds the path; 10 minutes when absent */
		timeout: [4, uint],
		/** the JSON the file is made from: a file made from another, or from nothing the server knows, is made again */
		input: [5, bin],
		/** answers a file made from another input at once, stale; never without input */
		serveStale: [6, bool],
		/** how long the run's failure answers the getOrCreates of its input, which build nothing until then */
		backoff: [7, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.folder !== undefined) {
				w.field(2)
				w.array(v.folder.length)
				for (const item0 of v.folder) {
					w.str(item0)
				}
				n++
			}
			if (v.path !== undefined) {
				w.field(3)
				w.str(v.path)
				n++
			}
			if (v.timeout !== undefined) {
				w.field(4)
				w.uint(v.timeout)
				n++
			}
			if (v.input !== undefined) {
				w.field(5)
				w.bin(v.input)
				n++
			}
			if (v.serveStale !== undefined) {
				w.field(6)
				w.bool(v.serveStale)
				n++
			}
			if (v.backoff !== undefined) {
				w.field(7)
				w.uint(v.backoff)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $folder: string[] | undefined
			let $path: string | undefined
			let $timeout: number | undefined
			let $input: Uint8Array | undefined
			let $serveStale: boolean | undefined
			let $backoff: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$folder = items0
						break
					}
					case 3:
						$path = r.str()
						break
					case 4:
						$timeout = r.uint()
						break
					case 5:
						$input = r.bytes()
						break
					case 6:
						$serveStale = r.bool()
						break
					case 7:
						$backoff = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				handle: $handle,
				folder: $folder,
				path: $path,
				timeout: $timeout,
				input: $input,
				serveStale: $serveStale,
				backoff: $backoff,
			}
		},
	},
)

/**
 * A message published on a channel's branch, as docs/channels/README.md has
 * it: every subscription listening there now receives it.
 */
export const ChannelsPublish = message(
	'channels.Publish',
	{
		/** [a-z0-9][a-z0-9_-]{0,63} */
		name: [1, str],
		/** the branch's owners, 1 KiB together at most */
		under: [2, list(str)],
		/** the message, 1 MiB at most */
		value: [3, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.under !== undefined) {
				w.field(2)
				w.array(v.under.length)
				for (const item0 of v.under) {
					w.str(item0)
				}
				n++
			}
			if (v.value !== undefined) {
				w.field(3)
				w.str(v.value)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $under: string[] | undefined
			let $value: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$under = items0
						break
					}
					case 3:
						$value = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, under: $under, value: $value }
		},
	},
)

/**
 * A subscription of a branch, or of it and every branch below it.
 */
export const ChannelsSubscribe = message(
	'channels.Subscribe',
	{
		name: [1, str],
		under: [2, list(str)],
		recursive: [3, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.under !== undefined) {
				w.field(2)
				w.array(v.under.length)
				for (const item0 of v.under) {
					w.str(item0)
				}
				n++
			}
			if (v.recursive !== undefined) {
				w.field(3)
				w.bool(v.recursive)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $under: string[] | undefined
			let $recursive: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$under = items0
						break
					}
					case 3:
						$recursive = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, under: $under, recursive: $recursive }
		},
	},
)

/**
 * A channel's branch, for a count of who listens there.
 */
export const ChannelsBranch = message(
	'channels.Branch',
	{
		name: [1, str],
		under: [2, list(str)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.under !== undefined) {
				w.field(2)
				w.array(v.under.length)
				for (const item0 of v.under) {
					w.str(item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $under: string[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$under = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, under: $under }
		},
	},
)

/**
 * How many subscriptions a message published on a branch now would reach.
 */
export const ChannelsCount = message(
	'channels.Count',
	{
		subscribers: [1, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.subscribers !== undefined) {
				w.field(1)
				w.uint(v.subscribers)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $subscribers: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$subscribers = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { subscribers: $subscribers }
		},
	},
)

export const ChannelsMessage = message(
	'channels.Message',
	{
		/** the branch it was published under */
		under: [1, list(str)],
		value: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.under !== undefined) {
				w.field(1)
				w.array(v.under.length)
				for (const item0 of v.under) {
					w.str(item0)
				}
				n++
			}
			if (v.value !== undefined) {
				w.field(2)
				w.str(v.value)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $under: string[] | undefined
			let $value: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$under = items0
						break
					}
					case 2:
						$value = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { under: $under, value: $value }
		},
	},
)

/**
 * A config a program opens: its declaration and its layers as data, as
 * docs/config/README.md has them, with what the program read itself, a file's
 * text and its variables, since those belong to it and not to the server.
 */
export const ConfigOpen = message(
	'config.Open',
	{
		/** [a-z0-9][a-z0-9_-]{0,63} */
		name: [1, str],
		/** each setting's kind, rules, default and marks */
		declaration: [2, str],
		/** objects, files and the environment, in the order written */
		layers: [3, str],
		/** a kept change that no longer fits refuses the open */
		strict: [4, bool],
		/** as kv.db keeps it, for a command: the last declaration a program opened it with, */
		kept: [5, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.declaration !== undefined) {
				w.field(2)
				w.str(v.declaration)
				n++
			}
			if (v.layers !== undefined) {
				w.field(3)
				w.str(v.layers)
				n++
			}
			if (v.strict !== undefined) {
				w.field(4)
				w.bool(v.strict)
				n++
			}
			if (v.kept !== undefined) {
				w.field(5)
				w.bool(v.kept)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $declaration: string | undefined
			let $layers: string | undefined
			let $strict: boolean | undefined
			let $kept: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$declaration = r.str()
						break
					case 3:
						$layers = r.str()
						break
					case 4:
						$strict = r.bool()
						break
					case 5:
						$kept = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				declaration: $declaration,
				layers: $layers,
				strict: $strict,
				kept: $kept,
			}
		},
	},
)

/**
 * Where a value came from: its kind, and only the fields that kind names.
 */
export const ConfigOrigin = message(
	'config.Origin',
	{
		/** declaration, layer, file, env or change */
		kind: [1, str],
		/** a layer's place in the list, the declaration 1 */
		place: [2, uint],
		/** a file's path */
		path: [3, str],
		/** an env's variable */
		variable: [4, str],
		/** the .env file that set the variable */
		dotenv: [5, str],
		/** the file a NAME_FILE variable named */
		file: [6, str],
		/** a change's version */
		version: [7, int],
		/** when a change was made */
		at: [8, int],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.kind !== undefined) {
				w.field(1)
				w.str(v.kind)
				n++
			}
			if (v.place !== undefined) {
				w.field(2)
				w.uint(v.place)
				n++
			}
			if (v.path !== undefined) {
				w.field(3)
				w.str(v.path)
				n++
			}
			if (v.variable !== undefined) {
				w.field(4)
				w.str(v.variable)
				n++
			}
			if (v.dotenv !== undefined) {
				w.field(5)
				w.str(v.dotenv)
				n++
			}
			if (v.file !== undefined) {
				w.field(6)
				w.str(v.file)
				n++
			}
			if (v.version !== undefined) {
				w.field(7)
				w.int(v.version)
				n++
			}
			if (v.at !== undefined) {
				w.field(8)
				w.int(v.at)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $kind: string | undefined
			let $place: number | undefined
			let $path: string | undefined
			let $variable: string | undefined
			let $dotenv: string | undefined
			let $file: string | undefined
			let $version: number | undefined
			let $at: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$kind = r.str()
						break
					case 2:
						$place = r.uint()
						break
					case 3:
						$path = r.str()
						break
					case 4:
						$variable = r.str()
						break
					case 5:
						$dotenv = r.str()
						break
					case 6:
						$file = r.str()
						break
					case 7:
						$version = r.int()
						break
					case 8:
						$at = r.int()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				kind: $kind,
				place: $place,
				path: $path,
				variable: $variable,
				dotenv: $dotenv,
				file: $file,
				version: $version,
				at: $at,
			}
		},
	},
)

/**
 * A change of live settings, made on the version the program's value had.
 */
export const ConfigUpdate = message(
	'config.Update',
	{
		handle: [1, uint],
		/** a change made since is a conflict */
		version: [2, int],
		/** the settings it changes, in the declaration's shape */
		changes: [3, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.version !== undefined) {
				w.field(2)
				w.int(v.version)
				n++
			}
			if (v.changes !== undefined) {
				w.field(3)
				w.str(v.changes)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $version: number | undefined
			let $changes: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$version = r.int()
						break
					case 3:
						$changes = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, version: $version, changes: $changes }
		},
	},
)

/**
 * Drops the changes kept of a setting or of a group, or of every setting.
 */
export const ConfigReset = message(
	'config.Reset',
	{
		handle: [1, uint],
		/** empty for every change */
		path: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.path !== undefined) {
				w.field(2)
				w.str(v.path)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $path: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$path = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, path: $path }
		},
	},
)

/**
 * What a client says first.
 */
export const Hello = message(
	'Hello',
	{
		/** the newest the client speaks */
		protocol: [1, uint],
		/** a name and version, for logs */
		client: [2, str],
		/** required on TCP */
		token: [3, str],
		/** the largest body the client takes; the server's when absent */
		maxBody: [4, uint],
		/** the DATA the server may send a stream before the client grants more; 2 MiB when absent */
		streamCredit: [5, uint],
		/** 16 random bytes, when the client found the server through SERVE */
		challenge: [6, bin],
		/** the largest message the client sends and takes in several frames; it joins none when absent */
		maxMessage: [7, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.protocol !== undefined) {
				w.field(1)
				w.uint(v.protocol)
				n++
			}
			if (v.client !== undefined) {
				w.field(2)
				w.str(v.client)
				n++
			}
			if (v.token !== undefined) {
				w.field(3)
				w.str(v.token)
				n++
			}
			if (v.maxBody !== undefined) {
				w.field(4)
				w.uint(v.maxBody)
				n++
			}
			if (v.streamCredit !== undefined) {
				w.field(5)
				w.uint(v.streamCredit)
				n++
			}
			if (v.challenge !== undefined) {
				w.field(6)
				w.bin(v.challenge)
				n++
			}
			if (v.maxMessage !== undefined) {
				w.field(7)
				w.uint(v.maxMessage)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $protocol: number | undefined
			let $client: string | undefined
			let $token: string | undefined
			let $maxBody: number | undefined
			let $streamCredit: number | undefined
			let $challenge: Uint8Array | undefined
			let $maxMessage: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$protocol = r.uint()
						break
					case 2:
						$client = r.str()
						break
					case 3:
						$token = r.str()
						break
					case 4:
						$maxBody = r.uint()
						break
					case 5:
						$streamCredit = r.uint()
						break
					case 6:
						$challenge = r.bytes()
						break
					case 7:
						$maxMessage = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				protocol: $protocol,
				client: $client,
				token: $token,
				maxBody: $maxBody,
				streamCredit: $streamCredit,
				challenge: $challenge,
				maxMessage: $maxMessage,
			}
		},
	},
)

/**
 * What a server answers HELLO with: what the connection agrees.
 */
export const Welcome = message(
	'Welcome',
	{
		/** the one this connection speaks */
		protocol: [1, uint],
		/** its version */
		server: [2, str],
		/** 16 random bytes a start */
		instance: [3, bin],
		/** admin, data or read */
		capability: [4, str],
		/** the largest body either side sends */
		maxBody: [5, uint],
		/** the streams a client may have open at once */
		inFlight: [6, uint],
		/** the REQUEST and DATA bytes a client may send before credit comes back */
		connectionCredit: [7, uint],
		/** the DATA bytes a client may send a stream before credit comes back */
		streamCredit: [8, uint],
		/** what this server serves */
		engines: [9, list(str)],
		/** the store's clock */
		now: [10, int],
		/** the HMAC-SHA256 of HELLO's challenge, keyed with SERVE's secret */
		proof: [11, bin],
		/** full or os, when the store was opened with one: how far its files' commits go */
		durability: [12, str],
		/** the largest message either side sends in several frames, when HELLO gave one; absent, a message is one frame */
		maxMessage: [13, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.protocol !== undefined) {
				w.field(1)
				w.uint(v.protocol)
				n++
			}
			if (v.server !== undefined) {
				w.field(2)
				w.str(v.server)
				n++
			}
			if (v.instance !== undefined) {
				w.field(3)
				w.bin(v.instance)
				n++
			}
			if (v.capability !== undefined) {
				w.field(4)
				w.str(v.capability)
				n++
			}
			if (v.maxBody !== undefined) {
				w.field(5)
				w.uint(v.maxBody)
				n++
			}
			if (v.inFlight !== undefined) {
				w.field(6)
				w.uint(v.inFlight)
				n++
			}
			if (v.connectionCredit !== undefined) {
				w.field(7)
				w.uint(v.connectionCredit)
				n++
			}
			if (v.streamCredit !== undefined) {
				w.field(8)
				w.uint(v.streamCredit)
				n++
			}
			if (v.engines !== undefined) {
				w.field(9)
				w.array(v.engines.length)
				for (const item0 of v.engines) {
					w.str(item0)
				}
				n++
			}
			if (v.now !== undefined) {
				w.field(10)
				w.int(v.now)
				n++
			}
			if (v.proof !== undefined) {
				w.field(11)
				w.bin(v.proof)
				n++
			}
			if (v.durability !== undefined) {
				w.field(12)
				w.str(v.durability)
				n++
			}
			if (v.maxMessage !== undefined) {
				w.field(13)
				w.uint(v.maxMessage)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $protocol: number | undefined
			let $server: string | undefined
			let $instance: Uint8Array | undefined
			let $capability: string | undefined
			let $maxBody: number | undefined
			let $inFlight: number | undefined
			let $connectionCredit: number | undefined
			let $streamCredit: number | undefined
			let $engines: string[] | undefined
			let $now: number | undefined
			let $proof: Uint8Array | undefined
			let $durability: string | undefined
			let $maxMessage: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$protocol = r.uint()
						break
					case 2:
						$server = r.str()
						break
					case 3:
						$instance = r.bytes()
						break
					case 4:
						$capability = r.str()
						break
					case 5:
						$maxBody = r.uint()
						break
					case 6:
						$inFlight = r.uint()
						break
					case 7:
						$connectionCredit = r.uint()
						break
					case 8:
						$streamCredit = r.uint()
						break
					case 9: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$engines = items0
						break
					}
					case 10:
						$now = r.int()
						break
					case 11:
						$proof = r.bytes()
						break
					case 12:
						$durability = r.str()
						break
					case 13:
						$maxMessage = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				protocol: $protocol,
				server: $server,
				instance: $instance,
				capability: $capability,
				maxBody: $maxBody,
				inFlight: $inFlight,
				connectionCredit: $connectionCredit,
				streamCredit: $streamCredit,
				engines: $engines,
				now: $now,
				proof: $proof,
				durability: $durability,
				maxMessage: $maxMessage,
			}
		},
	},
)

/**
 * How a host opens the store in its own process: the pipe's open takes it,
 * and a server reads the same from its command line.
 */
export const StoreOptions = message(
	'store.Options',
	{
		/** full or os: how far a commit of the store's files goes before it returns; each engine's own when absent */
		durability: [1, str],
		/** the file of the store's encryption key, which the store only reads; encryption.key of its directory, made when needed, when absent */
		encryptionKeyFile: [2, str],
		/** makes the store a node, which keeps a log of each file it writes; from or serve make it one too */
		node: [3, bool],
		/** where the node takes the files it copies, host:port, tried in order */
		from: [4, list(str)],
		/** where other nodes take files from this one, host:port */
		serve: [5, str],
		/** the files it copies, as kv.db or sql/app.db; every file but its own records and metrics when empty */
		files: [6, list(str)],
		/** what it says to the node it takes from, and asks of the nodes that take from it */
		token: [7, str],
		/** a write of a file it writes answers once a node copying it holds the commit */
		synchronous: [8, bool],
		/** it is the home of the catalog, which names each file's home */
		catalog: [9, bool],
		/** where other nodes reach it, host:port; the address serve listens on when absent */
		advertise: [10, str],
		/** the nodes, by address or id, a synchronous commit waits for one of; any when empty */
		synchronousWith: [11, list(str)],
		/** plain TCP on links beyond this machine, which anyone on the way reads */
		insecure: [12, bool],
		/** measures the store into its own metrics.db, under names that start with tinystore_ */
		selfMetrics: [13, bool],
		/** with selfMetrics, leaves out the machine it runs on: its process's memory and processor, the system's */
		withoutSystem: [14, bool],
		/** the metrics series the store holds at most; 100,000 when absent */
		maxSeries: [15, uint],
		/** the files of the store's older keys, which open the values they sealed and seal none */
		olderEncryptionKeys: [16, list(str)],
		/** a test's clock, starting at this time, which server.clock moves; the system's clock when absent */
		clock: [17, int],
		/** lets the command line write to the store while the program runs, through an endpoint of the user's alone that server/SERVE names */
		cli: [18, bool],
		/** the bytes the engines' work holds at once; 256 MiB when absent */
		memory: [19, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.durability !== undefined) {
				w.field(1)
				w.str(v.durability)
				n++
			}
			if (v.encryptionKeyFile !== undefined) {
				w.field(2)
				w.str(v.encryptionKeyFile)
				n++
			}
			if (v.node !== undefined) {
				w.field(3)
				w.bool(v.node)
				n++
			}
			if (v.from !== undefined) {
				w.field(4)
				w.array(v.from.length)
				for (const item0 of v.from) {
					w.str(item0)
				}
				n++
			}
			if (v.serve !== undefined) {
				w.field(5)
				w.str(v.serve)
				n++
			}
			if (v.files !== undefined) {
				w.field(6)
				w.array(v.files.length)
				for (const item0 of v.files) {
					w.str(item0)
				}
				n++
			}
			if (v.token !== undefined) {
				w.field(7)
				w.str(v.token)
				n++
			}
			if (v.synchronous !== undefined) {
				w.field(8)
				w.bool(v.synchronous)
				n++
			}
			if (v.catalog !== undefined) {
				w.field(9)
				w.bool(v.catalog)
				n++
			}
			if (v.advertise !== undefined) {
				w.field(10)
				w.str(v.advertise)
				n++
			}
			if (v.synchronousWith !== undefined) {
				w.field(11)
				w.array(v.synchronousWith.length)
				for (const item0 of v.synchronousWith) {
					w.str(item0)
				}
				n++
			}
			if (v.insecure !== undefined) {
				w.field(12)
				w.bool(v.insecure)
				n++
			}
			if (v.selfMetrics !== undefined) {
				w.field(13)
				w.bool(v.selfMetrics)
				n++
			}
			if (v.withoutSystem !== undefined) {
				w.field(14)
				w.bool(v.withoutSystem)
				n++
			}
			if (v.maxSeries !== undefined) {
				w.field(15)
				w.uint(v.maxSeries)
				n++
			}
			if (v.olderEncryptionKeys !== undefined) {
				w.field(16)
				w.array(v.olderEncryptionKeys.length)
				for (const item0 of v.olderEncryptionKeys) {
					w.str(item0)
				}
				n++
			}
			if (v.clock !== undefined) {
				w.field(17)
				w.int(v.clock)
				n++
			}
			if (v.cli !== undefined) {
				w.field(18)
				w.bool(v.cli)
				n++
			}
			if (v.memory !== undefined) {
				w.field(19)
				w.uint(v.memory)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $durability: string | undefined
			let $encryptionKeyFile: string | undefined
			let $node: boolean | undefined
			let $from: string[] | undefined
			let $serve: string | undefined
			let $files: string[] | undefined
			let $token: string | undefined
			let $synchronous: boolean | undefined
			let $catalog: boolean | undefined
			let $advertise: string | undefined
			let $synchronousWith: string[] | undefined
			let $insecure: boolean | undefined
			let $selfMetrics: boolean | undefined
			let $withoutSystem: boolean | undefined
			let $maxSeries: number | undefined
			let $olderEncryptionKeys: string[] | undefined
			let $clock: number | undefined
			let $cli: boolean | undefined
			let $memory: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$durability = r.str()
						break
					case 2:
						$encryptionKeyFile = r.str()
						break
					case 3:
						$node = r.bool()
						break
					case 4: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$from = items0
						break
					}
					case 5:
						$serve = r.str()
						break
					case 6: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$files = items0
						break
					}
					case 7:
						$token = r.str()
						break
					case 8:
						$synchronous = r.bool()
						break
					case 9:
						$catalog = r.bool()
						break
					case 10:
						$advertise = r.str()
						break
					case 11: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$synchronousWith = items0
						break
					}
					case 12:
						$insecure = r.bool()
						break
					case 13:
						$selfMetrics = r.bool()
						break
					case 14:
						$withoutSystem = r.bool()
						break
					case 15:
						$maxSeries = r.uint()
						break
					case 16: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$olderEncryptionKeys = items0
						break
					}
					case 17:
						$clock = r.int()
						break
					case 18:
						$cli = r.bool()
						break
					case 19:
						$memory = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				durability: $durability,
				encryptionKeyFile: $encryptionKeyFile,
				node: $node,
				from: $from,
				serve: $serve,
				files: $files,
				token: $token,
				synchronous: $synchronous,
				catalog: $catalog,
				advertise: $advertise,
				synchronousWith: $synchronousWith,
				insecure: $insecure,
				selfMetrics: $selfMetrics,
				withoutSystem: $withoutSystem,
				maxSeries: $maxSeries,
				olderEncryptionKeys: $olderEncryptionKeys,
				clock: $clock,
				cli: $cli,
				memory: $memory,
			}
		},
	},
)

/**
 * The last frame of a connection.
 */
export const GoAway = message(
	'GoAway',
	{
		code: [1, str],
		message: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.code !== undefined) {
				w.field(1)
				w.str(v.code)
				n++
			}
			if (v.message !== undefined) {
				w.field(2)
				w.str(v.message)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $code: string | undefined
			let $message: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$code = r.str()
						break
					case 2:
						$message = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { code: $code, message: $message }
		},
	},
)

/**
 * A stream's last frame when it failed, with ERROR set: its kind's code, what
 * failed, and the item it names. A message refused is one too.
 */
export const Failure = message(
	'Failure',
	{
		code: [1, str],
		message: [2, str],
		what: [3, names(str)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.code !== undefined) {
				w.field(1)
				w.str(v.code)
				n++
			}
			if (v.message !== undefined) {
				w.field(2)
				w.str(v.message)
				n++
			}
			if (v.what !== undefined) {
				w.field(3)
				writeNames(w, v.what, str.write)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $code: string | undefined
			let $message: string | undefined
			let $what: Record<string, string> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$code = r.str()
						break
					case 2:
						$message = r.str()
						break
					case 3:
						$what = readNames(r, str.read)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { code: $code, message: $message, what: $what }
		},
	},
)

/**
 * What a call that opens something answers: its handle, which later calls name.
 */
export const Handle = message(
	'Handle',
	{
		handle: [1, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle }
		},
	},
)

/**
 * A message with nothing to say.
 */
export const Empty = message(
	'Empty',
	{},
	{
		write(w) {
			w.closeMap(w.openMap(), 0)
		},
		read(r) {
			for (let n = r.message(); n > 0; n--) {
				r.field()
				r.skip()
			}
			r.leave()
			return {}
		},
	},
)

/**
 * How many jobs of a queue run at once: in all, across every worker of the
 * store, and in each group.
 */
export const JobsConcurrency = message(
	'jobs.Concurrency',
	{
		total: [1, uint],
		group: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.total !== undefined) {
				w.field(1)
				w.uint(v.total)
				n++
			}
			if (v.group !== undefined) {
				w.field(2)
				w.uint(v.group)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $total: number | undefined
			let $group: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$total = r.uint()
						break
					case 2:
						$group = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { total: $total, group: $group }
		},
	},
)

/**
 * A span of a local calendar in a time zone: a done job holds its id until
 * the day, week or month it was done in ends.
 */
export const JobsCalendar = message(
	'jobs.Calendar',
	{
		/** day, week or month */
		calendar: [1, str],
		/** an IANA name, UTC among them */
		timeZone: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.calendar !== undefined) {
				w.field(1)
				w.str(v.calendar)
				n++
			}
			if (v.timeZone !== undefined) {
				w.field(2)
				w.str(v.timeZone)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $calendar: string | undefined
			let $timeZone: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$calendar = r.str()
						break
					case 2:
						$timeZone = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { calendar: $calendar, timeZone: $timeZone }
		},
	},
)

/**
 * The wait before a retry: initial, doubling each time up to max.
 */
export const JobsBackoff = message(
	'jobs.Backoff',
	{
		initial: [1, uint],
		max: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.initial !== undefined) {
				w.field(1)
				w.uint(v.initial)
				n++
			}
			if (v.max !== undefined) {
				w.field(2)
				w.uint(v.max)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $initial: number | undefined
			let $max: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$initial = r.uint()
						break
					case 2:
						$max = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { initial: $initial, max: $max }
		},
	},
)

/**
 * Jobs started in any span of per.
 */
export const JobsRate = message(
	'jobs.Rate',
	{
		count: [1, uint],
		per: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.count !== undefined) {
				w.field(1)
				w.uint(v.count)
				n++
			}
			if (v.per !== undefined) {
				w.field(2)
				w.uint(v.per)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $count: number | undefined
			let $per: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$count = r.uint()
						break
					case 2:
						$per = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { count: $count, per: $per }
		},
	},
)

/**
 * Hours in which a job does not run: from and to, HH:MM on the wall clock of
 * timeZone; a from after to wraps midnight. A time the store gives a job
 * inside them is their end.
 */
export const JobsQuiet = message(
	'jobs.Quiet',
	{
		from: [1, str],
		to: [2, str],
		/** an IANA name, UTC among them */
		timeZone: [3, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.from !== undefined) {
				w.field(1)
				w.str(v.from)
				n++
			}
			if (v.to !== undefined) {
				w.field(2)
				w.str(v.to)
				n++
			}
			if (v.timeZone !== undefined) {
				w.field(3)
				w.str(v.timeZone)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $from: string | undefined
			let $to: string | undefined
			let $timeZone: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$from = r.str()
						break
					case 2:
						$to = r.str()
						break
					case 3:
						$timeZone = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { from: $from, to: $to, timeZone: $timeZone }
		},
	},
)

/**
 * Opens a queue; an option left out takes its default.
 */
export const JobsQueueOpen = message(
	'jobs.QueueOpen',
	{
		/** [a-z0-9][a-z0-9_-]{0,63} */
		name: [1, str],
		/** 10 when absent, the first run counted */
		attempts: [2, uint],
		/** 1 s doubling to 1 h when absent */
		backoff: [3, JobsBackoff],
		/** how long one run may take: a minute when absent */
		timeout: [4, uint],
		/** one at a time in each worker when absent */
		concurrency: [5, JobsConcurrency],
		rate: [6, JobsRate],
		/** how long a done job's id stays taken */
		dedupe: [7, uint],
		/** how long a failed job stays: a week when absent; 0 not at all */
		keep: [8, uint],
		/** ten million when absent */
		maxWaiting: [9, uint],
		/** a database's handle: the queue lives in its file; jobs.db when absent */
		database: [10, uint],
		/** each group's starts, beside the queue's rate */
		groupRate: [11, JobsRate],
		/** in the place of dedupe: until the local unit a job was done in ends */
		dedupeCalendar: [12, JobsCalendar],
		/** hours in which the queue's jobs do not run */
		quiet: [13, JobsQuiet],
		/** a queue's handle, one kept in the same file: a job that failed for good is added to it, in that commit */
		failedTo: [14, uint],
		/** how long a done job with an id is kept to be read, its id free: when absent an hour with a result, not at all without; 0 not at all */
		keepDone: [15, uint],
		/** how long a run is kept, for jobs.runs: not at all when absent */
		keepRuns: [16, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.attempts !== undefined) {
				w.field(2)
				w.uint(v.attempts)
				n++
			}
			if (v.backoff !== undefined) {
				w.field(3)
				JobsBackoff.write(w, v.backoff)
				n++
			}
			if (v.timeout !== undefined) {
				w.field(4)
				w.uint(v.timeout)
				n++
			}
			if (v.concurrency !== undefined) {
				w.field(5)
				JobsConcurrency.write(w, v.concurrency)
				n++
			}
			if (v.rate !== undefined) {
				w.field(6)
				JobsRate.write(w, v.rate)
				n++
			}
			if (v.dedupe !== undefined) {
				w.field(7)
				w.uint(v.dedupe)
				n++
			}
			if (v.keep !== undefined) {
				w.field(8)
				w.uint(v.keep)
				n++
			}
			if (v.maxWaiting !== undefined) {
				w.field(9)
				w.uint(v.maxWaiting)
				n++
			}
			if (v.database !== undefined) {
				w.field(10)
				w.uint(v.database)
				n++
			}
			if (v.groupRate !== undefined) {
				w.field(11)
				JobsRate.write(w, v.groupRate)
				n++
			}
			if (v.dedupeCalendar !== undefined) {
				w.field(12)
				JobsCalendar.write(w, v.dedupeCalendar)
				n++
			}
			if (v.quiet !== undefined) {
				w.field(13)
				JobsQuiet.write(w, v.quiet)
				n++
			}
			if (v.failedTo !== undefined) {
				w.field(14)
				w.uint(v.failedTo)
				n++
			}
			if (v.keepDone !== undefined) {
				w.field(15)
				w.uint(v.keepDone)
				n++
			}
			if (v.keepRuns !== undefined) {
				w.field(16)
				w.uint(v.keepRuns)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $attempts: number | undefined
			let $backoff: Read<typeof JobsBackoff.fields> | undefined
			let $timeout: number | undefined
			let $concurrency: Read<typeof JobsConcurrency.fields> | undefined
			let $rate: Read<typeof JobsRate.fields> | undefined
			let $dedupe: number | undefined
			let $keep: number | undefined
			let $maxWaiting: number | undefined
			let $database: number | undefined
			let $groupRate: Read<typeof JobsRate.fields> | undefined
			let $dedupeCalendar: Read<typeof JobsCalendar.fields> | undefined
			let $quiet: Read<typeof JobsQuiet.fields> | undefined
			let $failedTo: number | undefined
			let $keepDone: number | undefined
			let $keepRuns: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$attempts = r.uint()
						break
					case 3:
						$backoff = JobsBackoff.read(r)
						break
					case 4:
						$timeout = r.uint()
						break
					case 5:
						$concurrency = JobsConcurrency.read(r)
						break
					case 6:
						$rate = JobsRate.read(r)
						break
					case 7:
						$dedupe = r.uint()
						break
					case 8:
						$keep = r.uint()
						break
					case 9:
						$maxWaiting = r.uint()
						break
					case 10:
						$database = r.uint()
						break
					case 11:
						$groupRate = JobsRate.read(r)
						break
					case 12:
						$dedupeCalendar = JobsCalendar.read(r)
						break
					case 13:
						$quiet = JobsQuiet.read(r)
						break
					case 14:
						$failedTo = r.uint()
						break
					case 15:
						$keepDone = r.uint()
						break
					case 16:
						$keepRuns = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				attempts: $attempts,
				backoff: $backoff,
				timeout: $timeout,
				concurrency: $concurrency,
				rate: $rate,
				dedupe: $dedupe,
				keep: $keep,
				maxWaiting: $maxWaiting,
				database: $database,
				groupRate: $groupRate,
				dedupeCalendar: $dedupeCalendar,
				quiet: $quiet,
				failedTo: $failedTo,
				keepDone: $keepDone,
				keepRuns: $keepRuns,
			}
		},
	},
)

/**
 * Opens a schedule: one repeating job the code owns, under its name, whose
 * repeat replaces the one kept.
 */
export const JobsScheduleOpen = message(
	'jobs.ScheduleOpen',
	{
		name: [1, str],
		every: [2, uint],
		/** five fields, with timeZone */
		cron: [3, str],
		/** an IANA name, UTC among them */
		timeZone: [4, str],
		attempts: [5, uint],
		backoff: [6, JobsBackoff],
		timeout: [7, uint],
		/** how long a run is kept, for jobs.runs: not at all when absent */
		keepRuns: [8, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.every !== undefined) {
				w.field(2)
				w.uint(v.every)
				n++
			}
			if (v.cron !== undefined) {
				w.field(3)
				w.str(v.cron)
				n++
			}
			if (v.timeZone !== undefined) {
				w.field(4)
				w.str(v.timeZone)
				n++
			}
			if (v.attempts !== undefined) {
				w.field(5)
				w.uint(v.attempts)
				n++
			}
			if (v.backoff !== undefined) {
				w.field(6)
				JobsBackoff.write(w, v.backoff)
				n++
			}
			if (v.timeout !== undefined) {
				w.field(7)
				w.uint(v.timeout)
				n++
			}
			if (v.keepRuns !== undefined) {
				w.field(8)
				w.uint(v.keepRuns)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $every: number | undefined
			let $cron: string | undefined
			let $timeZone: string | undefined
			let $attempts: number | undefined
			let $backoff: Read<typeof JobsBackoff.fields> | undefined
			let $timeout: number | undefined
			let $keepRuns: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$every = r.uint()
						break
					case 3:
						$cron = r.str()
						break
					case 4:
						$timeZone = r.str()
						break
					case 5:
						$attempts = r.uint()
						break
					case 6:
						$backoff = JobsBackoff.read(r)
						break
					case 7:
						$timeout = r.uint()
						break
					case 8:
						$keepRuns = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				every: $every,
				cron: $cron,
				timeZone: $timeZone,
				attempts: $attempts,
				backoff: $backoff,
				timeout: $timeout,
				keepRuns: $keepRuns,
			}
		},
	},
)

/**
 * Opens an alert: a schedule whose runs say whether a condition holds, each
 * by its answer's holds. Once it has held for `for`, one job goes to the queue
 * notify names, and one more once it no longer holds, each kept with the
 * answer that decided it. What the checks found stays through another open.
 */
export const JobsAlertOpen = message(
	'jobs.AlertOpen',
	{
		name: [1, str],
		/** a queue's handle, one kept in jobs.db */
		notify: [2, uint],
		/** the first check that finds the condition fires when absent */
		for: [3, uint],
		every: [4, uint],
		/** five fields, with timeZone */
		cron: [5, str],
		/** an IANA name, UTC among them */
		timeZone: [6, str],
		attempts: [7, uint],
		backoff: [8, JobsBackoff],
		timeout: [9, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.notify !== undefined) {
				w.field(2)
				w.uint(v.notify)
				n++
			}
			if (v.for !== undefined) {
				w.field(3)
				w.uint(v.for)
				n++
			}
			if (v.every !== undefined) {
				w.field(4)
				w.uint(v.every)
				n++
			}
			if (v.cron !== undefined) {
				w.field(5)
				w.str(v.cron)
				n++
			}
			if (v.timeZone !== undefined) {
				w.field(6)
				w.str(v.timeZone)
				n++
			}
			if (v.attempts !== undefined) {
				w.field(7)
				w.uint(v.attempts)
				n++
			}
			if (v.backoff !== undefined) {
				w.field(8)
				JobsBackoff.write(w, v.backoff)
				n++
			}
			if (v.timeout !== undefined) {
				w.field(9)
				w.uint(v.timeout)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $notify: number | undefined
			let $for: number | undefined
			let $every: number | undefined
			let $cron: string | undefined
			let $timeZone: string | undefined
			let $attempts: number | undefined
			let $backoff: Read<typeof JobsBackoff.fields> | undefined
			let $timeout: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$notify = r.uint()
						break
					case 3:
						$for = r.uint()
						break
					case 4:
						$every = r.uint()
						break
					case 5:
						$cron = r.str()
						break
					case 6:
						$timeZone = r.str()
						break
					case 7:
						$attempts = r.uint()
						break
					case 8:
						$backoff = JobsBackoff.read(r)
						break
					case 9:
						$timeout = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				notify: $notify,
				for: $for,
				every: $every,
				cron: $cron,
				timeZone: $timeZone,
				attempts: $attempts,
				backoff: $backoff,
				timeout: $timeout,
			}
		},
	},
)

/**
 * Where an alert stands, as its last check left it.
 */
export const JobsAlert = message(
	'jobs.Alert',
	{
		/** false once a cancel took it */
		found: [1, bool],
		/** clear, pending or firing */
		state: [2, str],
		/** when a check first found the condition that holds now */
		since: [3, int],
		/** when the last check began */
		checkedAt: [4, int],
		next: [5, int],
		/** why the last check failed; the state is of the check before it */
		error: [6, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.found !== undefined) {
				w.field(1)
				w.bool(v.found)
				n++
			}
			if (v.state !== undefined) {
				w.field(2)
				w.str(v.state)
				n++
			}
			if (v.since !== undefined) {
				w.field(3)
				w.int(v.since)
				n++
			}
			if (v.checkedAt !== undefined) {
				w.field(4)
				w.int(v.checkedAt)
				n++
			}
			if (v.next !== undefined) {
				w.field(5)
				w.int(v.next)
				n++
			}
			if (v.error !== undefined) {
				w.field(6)
				w.str(v.error)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $found: boolean | undefined
			let $state: string | undefined
			let $since: number | undefined
			let $checkedAt: number | undefined
			let $next: number | undefined
			let $error: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$found = r.bool()
						break
					case 2:
						$state = r.str()
						break
					case 3:
						$since = r.int()
						break
					case 4:
						$checkedAt = r.int()
						break
					case 5:
						$next = r.int()
						break
					case 6:
						$error = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				found: $found,
				state: $state,
				since: $since,
				checkedAt: $checkedAt,
				next: $next,
				error: $error,
			}
		},
	},
)

/**
 * A call on one job: an add, a set or an update.
 */
export const JobsCall = message(
	'jobs.Call',
	{
		handle: [1, uint],
		/** 1 to 1024 bytes; a set and an update need one */
		id: [2, str],
		value: [3, str],
		at: [4, int],
		/** from now; not beside at */
		delay: [5, uint],
		group: [6, str],
		/** a repeat, which needs an id */
		every: [7, uint],
		cron: [8, str],
		timeZone: [9, str],
		/** this job's own, in the place of its queue's; not 0 */
		dedupe: [10, uint],
		/** this job's own, in the place of dedupe */
		dedupeCalendar: [11, JobsCalendar],
		/** it leaves its queue this long after its last write unless written again; not 0 */
		ttl: [12, uint],
		/** it leaves its queue then; not beside ttl */
		expiresAt: [13, int],
		/** this job's own once it failed for good; 0 not at all */
		keep: [14, uint],
		/** this job's own hours in which it does not run, in the place of its queue's */
		quiet: [15, JobsQuiet],
		/** no quiet hours hold this job, its queue's neither; not beside quiet */
		noQuiet: [16, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.id !== undefined) {
				w.field(2)
				w.str(v.id)
				n++
			}
			if (v.value !== undefined) {
				w.field(3)
				w.str(v.value)
				n++
			}
			if (v.at !== undefined) {
				w.field(4)
				w.int(v.at)
				n++
			}
			if (v.delay !== undefined) {
				w.field(5)
				w.uint(v.delay)
				n++
			}
			if (v.group !== undefined) {
				w.field(6)
				w.str(v.group)
				n++
			}
			if (v.every !== undefined) {
				w.field(7)
				w.uint(v.every)
				n++
			}
			if (v.cron !== undefined) {
				w.field(8)
				w.str(v.cron)
				n++
			}
			if (v.timeZone !== undefined) {
				w.field(9)
				w.str(v.timeZone)
				n++
			}
			if (v.dedupe !== undefined) {
				w.field(10)
				w.uint(v.dedupe)
				n++
			}
			if (v.dedupeCalendar !== undefined) {
				w.field(11)
				JobsCalendar.write(w, v.dedupeCalendar)
				n++
			}
			if (v.ttl !== undefined) {
				w.field(12)
				w.uint(v.ttl)
				n++
			}
			if (v.expiresAt !== undefined) {
				w.field(13)
				w.int(v.expiresAt)
				n++
			}
			if (v.keep !== undefined) {
				w.field(14)
				w.uint(v.keep)
				n++
			}
			if (v.quiet !== undefined) {
				w.field(15)
				JobsQuiet.write(w, v.quiet)
				n++
			}
			if (v.noQuiet !== undefined) {
				w.field(16)
				w.bool(v.noQuiet)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $id: string | undefined
			let $value: string | undefined
			let $at: number | undefined
			let $delay: number | undefined
			let $group: string | undefined
			let $every: number | undefined
			let $cron: string | undefined
			let $timeZone: string | undefined
			let $dedupe: number | undefined
			let $dedupeCalendar: Read<typeof JobsCalendar.fields> | undefined
			let $ttl: number | undefined
			let $expiresAt: number | undefined
			let $keep: number | undefined
			let $quiet: Read<typeof JobsQuiet.fields> | undefined
			let $noQuiet: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$id = r.str()
						break
					case 3:
						$value = r.str()
						break
					case 4:
						$at = r.int()
						break
					case 5:
						$delay = r.uint()
						break
					case 6:
						$group = r.str()
						break
					case 7:
						$every = r.uint()
						break
					case 8:
						$cron = r.str()
						break
					case 9:
						$timeZone = r.str()
						break
					case 10:
						$dedupe = r.uint()
						break
					case 11:
						$dedupeCalendar = JobsCalendar.read(r)
						break
					case 12:
						$ttl = r.uint()
						break
					case 13:
						$expiresAt = r.int()
						break
					case 14:
						$keep = r.uint()
						break
					case 15:
						$quiet = JobsQuiet.read(r)
						break
					case 16:
						$noQuiet = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				handle: $handle,
				id: $id,
				value: $value,
				at: $at,
				delay: $delay,
				group: $group,
				every: $every,
				cron: $cron,
				timeZone: $timeZone,
				dedupe: $dedupe,
				dedupeCalendar: $dedupeCalendar,
				ttl: $ttl,
				expiresAt: $expiresAt,
				keep: $keep,
				quiet: $quiet,
				noQuiet: $noQuiet,
			}
		},
	},
)

/**
 * The job under an id; or, for a cancel, a job without one by the row a page
 * gave, its id left out.
 */
export const JobsId = message(
	'jobs.Id',
	{
		handle: [1, uint],
		id: [2, str],
		row: [3, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.id !== undefined) {
				w.field(2)
				w.str(v.id)
				n++
			}
			if (v.row !== undefined) {
				w.field(3)
				w.str(v.row)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $id: string | undefined
			let $row: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$id = r.str()
						break
					case 3:
						$row = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, id: $id, row: $row }
		},
	},
)

/**
 * Whether a call did what it asked: an add added, an update changed, a cancel
 * found a job.
 */
export const JobsChanged = message(
	'jobs.Changed',
	{
		changed: [1, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.changed !== undefined) {
				w.field(1)
				w.bool(v.changed)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $changed: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$changed = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { changed: $changed }
		},
	},
)

/**
 * A gather: the call's value, a JSON list, appended to the list of the job
 * under its id, which runs settle after the last gather and never later
 * than max after the gather that started it.
 */
export const JobsGather = message(
	'jobs.Gather',
	{
		/** its id, its list, its group and options; no at, delay or repeat */
		call: [1, JobsCall],
		settle: [2, uint],
		max: [3, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.call !== undefined) {
				w.field(1)
				JobsCall.write(w, v.call)
				n++
			}
			if (v.settle !== undefined) {
				w.field(2)
				w.uint(v.settle)
				n++
			}
			if (v.max !== undefined) {
				w.field(3)
				w.uint(v.max)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $call: Read<typeof JobsCall.fields> | undefined
			let $settle: number | undefined
			let $max: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$call = JobsCall.read(r)
						break
					case 2:
						$settle = r.uint()
						break
					case 3:
						$max = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { call: $call, settle: $settle, max: $max }
		},
	},
)

/**
 * What a gather did: whether it started the job, the items the job holds
 * now, and when it is due; a done job its dedupe holds gathers nothing,
 * count 0.
 */
export const JobsGathered = message(
	'jobs.Gathered',
	{
		added: [1, bool],
		count: [2, uint],
		at: [3, int],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.added !== undefined) {
				w.field(1)
				w.bool(v.added)
				n++
			}
			if (v.count !== undefined) {
				w.field(2)
				w.uint(v.count)
				n++
			}
			if (v.at !== undefined) {
				w.field(3)
				w.int(v.at)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $added: boolean | undefined
			let $count: number | undefined
			let $at: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$added = r.bool()
						break
					case 2:
						$count = r.uint()
						break
					case 3:
						$at = r.int()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { added: $added, count: $count, at: $at }
		},
	},
)

/**
 * A job as its queue holds it.
 */
export const JobsJob = message(
	'jobs.Job',
	{
		found: [1, bool],
		id: [2, str],
		value: [3, str],
		/** scheduled, waiting, running, blocked, unknown, done, failed or cancelled */
		state: [4, str],
		/** when it runs next; for one done or failed, when its last run was for; for one blocked, when its wait is over */
		at: [5, int],
		attempt: [6, uint],
		/** the jobs that run before a waiting one: exactly up to 10,000 */
		ahead: [7, uint],
		progress: [8, str],
		error: [9, str],
		group: [10, str],
		/** as the job keeps it: @every 30s +6178ms, 10 3 * * * Europe/Berlin */
		repeat: [11, str],
		/** the last run a handler finished */
		startedAt: [12, int],
		endedAt: [13, int],
		/** where a job without an id lies, which a cancel names it by */
		row: [14, str],
		/** a walk's: why the job's value no longer reads, the job left out */
		failure: [15, Failure],
		/** when it leaves its queue unless written again: its ttl's end, or its expiresAt */
		expiresAt: [16, int],
		/** ahead stopped counting at 10,000, more being there */
		aheadAtLeast: [17, bool],
		/** what a done job's last run answered */
		result: [18, str],
		/** the name of the answer a blocked job waits for */
		waitsFor: [19, str],
		/** the last run of a job that repeats that went well */
		successStartedAt: [20, int],
		successEndedAt: [21, int],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.found !== undefined) {
				w.field(1)
				w.bool(v.found)
				n++
			}
			if (v.id !== undefined) {
				w.field(2)
				w.str(v.id)
				n++
			}
			if (v.value !== undefined) {
				w.field(3)
				w.str(v.value)
				n++
			}
			if (v.state !== undefined) {
				w.field(4)
				w.str(v.state)
				n++
			}
			if (v.at !== undefined) {
				w.field(5)
				w.int(v.at)
				n++
			}
			if (v.attempt !== undefined) {
				w.field(6)
				w.uint(v.attempt)
				n++
			}
			if (v.ahead !== undefined) {
				w.field(7)
				w.uint(v.ahead)
				n++
			}
			if (v.progress !== undefined) {
				w.field(8)
				w.str(v.progress)
				n++
			}
			if (v.error !== undefined) {
				w.field(9)
				w.str(v.error)
				n++
			}
			if (v.group !== undefined) {
				w.field(10)
				w.str(v.group)
				n++
			}
			if (v.repeat !== undefined) {
				w.field(11)
				w.str(v.repeat)
				n++
			}
			if (v.startedAt !== undefined) {
				w.field(12)
				w.int(v.startedAt)
				n++
			}
			if (v.endedAt !== undefined) {
				w.field(13)
				w.int(v.endedAt)
				n++
			}
			if (v.row !== undefined) {
				w.field(14)
				w.str(v.row)
				n++
			}
			if (v.failure !== undefined) {
				w.field(15)
				Failure.write(w, v.failure)
				n++
			}
			if (v.expiresAt !== undefined) {
				w.field(16)
				w.int(v.expiresAt)
				n++
			}
			if (v.aheadAtLeast !== undefined) {
				w.field(17)
				w.bool(v.aheadAtLeast)
				n++
			}
			if (v.result !== undefined) {
				w.field(18)
				w.str(v.result)
				n++
			}
			if (v.waitsFor !== undefined) {
				w.field(19)
				w.str(v.waitsFor)
				n++
			}
			if (v.successStartedAt !== undefined) {
				w.field(20)
				w.int(v.successStartedAt)
				n++
			}
			if (v.successEndedAt !== undefined) {
				w.field(21)
				w.int(v.successEndedAt)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $found: boolean | undefined
			let $id: string | undefined
			let $value: string | undefined
			let $state: string | undefined
			let $at: number | undefined
			let $attempt: number | undefined
			let $ahead: number | undefined
			let $progress: string | undefined
			let $error: string | undefined
			let $group: string | undefined
			let $repeat: string | undefined
			let $startedAt: number | undefined
			let $endedAt: number | undefined
			let $row: string | undefined
			let $failure: Read<typeof Failure.fields> | undefined
			let $expiresAt: number | undefined
			let $aheadAtLeast: boolean | undefined
			let $result: string | undefined
			let $waitsFor: string | undefined
			let $successStartedAt: number | undefined
			let $successEndedAt: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$found = r.bool()
						break
					case 2:
						$id = r.str()
						break
					case 3:
						$value = r.str()
						break
					case 4:
						$state = r.str()
						break
					case 5:
						$at = r.int()
						break
					case 6:
						$attempt = r.uint()
						break
					case 7:
						$ahead = r.uint()
						break
					case 8:
						$progress = r.str()
						break
					case 9:
						$error = r.str()
						break
					case 10:
						$group = r.str()
						break
					case 11:
						$repeat = r.str()
						break
					case 12:
						$startedAt = r.int()
						break
					case 13:
						$endedAt = r.int()
						break
					case 14:
						$row = r.str()
						break
					case 15:
						$failure = Failure.read(r)
						break
					case 16:
						$expiresAt = r.int()
						break
					case 17:
						$aheadAtLeast = r.bool()
						break
					case 18:
						$result = r.str()
						break
					case 19:
						$waitsFor = r.str()
						break
					case 20:
						$successStartedAt = r.int()
						break
					case 21:
						$successEndedAt = r.int()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				found: $found,
				id: $id,
				value: $value,
				state: $state,
				at: $at,
				attempt: $attempt,
				ahead: $ahead,
				progress: $progress,
				error: $error,
				group: $group,
				repeat: $repeat,
				startedAt: $startedAt,
				endedAt: $endedAt,
				row: $row,
				failure: $failure,
				expiresAt: $expiresAt,
				aheadAtLeast: $aheadAtLeast,
				result: $result,
				waitsFor: $waitsFor,
				successStartedAt: $successStartedAt,
				successEndedAt: $successEndedAt,
			}
		},
	},
)

/**
 * A page of a queue's jobs: those whose ids start with a prefix, in the byte
 * order of their ids; with no prefix every job, those with ids first, then
 * those without as they run, then those without that failed, the last failed
 * first; with no prefix and the failed state the failed alone, the last first.
 */
export const JobsList = message(
	'jobs.List',
	{
		handle: [1, uint],
		prefix: [2, str],
		/** scheduled, waiting, running, blocked, unknown, done or failed */
		state: [3, str],
		/** the page before's next */
		after: [4, str],
		/** 100 when absent, 1000 at most */
		limit: [5, uint],
		/** a job whose value no longer reads comes as its failure in its place, not the page's */
		walk: [6, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.prefix !== undefined) {
				w.field(2)
				w.str(v.prefix)
				n++
			}
			if (v.state !== undefined) {
				w.field(3)
				w.str(v.state)
				n++
			}
			if (v.after !== undefined) {
				w.field(4)
				w.str(v.after)
				n++
			}
			if (v.limit !== undefined) {
				w.field(5)
				w.uint(v.limit)
				n++
			}
			if (v.walk !== undefined) {
				w.field(6)
				w.bool(v.walk)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $prefix: string | undefined
			let $state: string | undefined
			let $after: string | undefined
			let $limit: number | undefined
			let $walk: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$prefix = r.str()
						break
					case 3:
						$state = r.str()
						break
					case 4:
						$after = r.str()
						break
					case 5:
						$limit = r.uint()
						break
					case 6:
						$walk = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				handle: $handle,
				prefix: $prefix,
				state: $state,
				after: $after,
				limit: $limit,
				walk: $walk,
			}
		},
	},
)

export const JobsPage = message(
	'jobs.Page',
	{
		jobs: [1, list(JobsJob)],
		next: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.jobs !== undefined) {
				w.field(1)
				w.array(v.jobs.length)
				for (const item0 of v.jobs) {
					JobsJob.write(w, item0)
				}
				n++
			}
			if (v.next !== undefined) {
				w.field(2)
				w.str(v.next)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $jobs: Read<typeof JobsJob.fields>[] | undefined
			let $next: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof JobsJob.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(JobsJob.read(r))
						}
						r.leave()
						$jobs = items0
						break
					}
					case 2:
						$next = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { jobs: $jobs, next: $next }
		},
	},
)

/**
 * How many jobs a queue holds in each state, from one snapshot; a done job
 * has left it.
 */
export const JobsCounts = message(
	'jobs.Counts',
	{
		/** due later */
		scheduled: [1, uint],
		/** due, and no handler runs it yet */
		waiting: [2, uint],
		running: [3, uint],
		/** kept for the queue's keep */
		failed: [4, uint],
		/** waiting for an answer */
		blocked: [5, uint],
		/** ended without an answer, and not settled yet */
		unknown: [6, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.scheduled !== undefined) {
				w.field(1)
				w.uint(v.scheduled)
				n++
			}
			if (v.waiting !== undefined) {
				w.field(2)
				w.uint(v.waiting)
				n++
			}
			if (v.running !== undefined) {
				w.field(3)
				w.uint(v.running)
				n++
			}
			if (v.failed !== undefined) {
				w.field(4)
				w.uint(v.failed)
				n++
			}
			if (v.blocked !== undefined) {
				w.field(5)
				w.uint(v.blocked)
				n++
			}
			if (v.unknown !== undefined) {
				w.field(6)
				w.uint(v.unknown)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $scheduled: number | undefined
			let $waiting: number | undefined
			let $running: number | undefined
			let $failed: number | undefined
			let $blocked: number | undefined
			let $unknown: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$scheduled = r.uint()
						break
					case 2:
						$waiting = r.uint()
						break
					case 3:
						$running = r.uint()
						break
					case 4:
						$failed = r.uint()
						break
					case 5:
						$blocked = r.uint()
						break
					case 6:
						$unknown = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				scheduled: $scheduled,
				waiting: $waiting,
				running: $running,
				failed: $failed,
				blocked: $blocked,
				unknown: $unknown,
			}
		},
	},
)

/**
 * Starts the queue's worker for the client: the server claims its jobs as they
 * fall due and hands each over as a held job, no more at once than the
 * client's handlers, and the client answers each. A stop, or the server's
 * GOAWAY, hands no job more, and the server ends the stream with DATA·END once
 * the jobs the client holds are answered and written. The client's DATA·END
 * ends the worker at once, the attempt of a job it still holds failing.
 */
export const JobsWork = message(
	'jobs.Work',
	{
		handle: [1, uint],
		/** the handlers the client runs at once, 1024 at most: the queue's total, or one */
		concurrency: [2, uint],
		/** runDue: the server ends the stream once no job is due and none is held */
		untilIdle: [3, bool],
		/** a job whose last run ended without an answer: ask, its held job asks the client's check first; unknown, it is left unknown; run again when absent */
		check: [4, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.concurrency !== undefined) {
				w.field(2)
				w.uint(v.concurrency)
				n++
			}
			if (v.untilIdle !== undefined) {
				w.field(3)
				w.bool(v.untilIdle)
				n++
			}
			if (v.check !== undefined) {
				w.field(4)
				w.str(v.check)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $concurrency: number | undefined
			let $untilIdle: boolean | undefined
			let $check: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$concurrency = r.uint()
						break
					case 3:
						$untilIdle = r.bool()
						break
					case 4:
						$check = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, concurrency: $concurrency, untilIdle: $untilIdle, check: $check }
		},
	},
)

/**
 * A job the server hands the client's worker. Its run's number names it to the
 * answer, a step and a keep; a cancel sends it again, cancelled, so that its
 * handler stops.
 */
export const JobsHeld = message(
	'jobs.Held',
	{
		run: [1, uint],
		id: [2, str],
		value: [3, str],
		/** when the run was due */
		at: [4, int],
		/** the first being 1 */
		attempt: [5, uint],
		group: [6, str],
		cancelled: [7, bool],
		/** a run that fails now fails its job for good */
		lastAttempt: [8, bool],
		/** its last run ended without an answer: ask the check before the handler */
		ask: [9, bool],
		/** with ask: no attempt is left, and the handler does not run */
		spent: [10, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.run !== undefined) {
				w.field(1)
				w.uint(v.run)
				n++
			}
			if (v.id !== undefined) {
				w.field(2)
				w.str(v.id)
				n++
			}
			if (v.value !== undefined) {
				w.field(3)
				w.str(v.value)
				n++
			}
			if (v.at !== undefined) {
				w.field(4)
				w.int(v.at)
				n++
			}
			if (v.attempt !== undefined) {
				w.field(5)
				w.uint(v.attempt)
				n++
			}
			if (v.group !== undefined) {
				w.field(6)
				w.str(v.group)
				n++
			}
			if (v.cancelled !== undefined) {
				w.field(7)
				w.bool(v.cancelled)
				n++
			}
			if (v.lastAttempt !== undefined) {
				w.field(8)
				w.bool(v.lastAttempt)
				n++
			}
			if (v.ask !== undefined) {
				w.field(9)
				w.bool(v.ask)
				n++
			}
			if (v.spent !== undefined) {
				w.field(10)
				w.bool(v.spent)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $run: number | undefined
			let $id: string | undefined
			let $value: string | undefined
			let $at: number | undefined
			let $attempt: number | undefined
			let $group: string | undefined
			let $cancelled: boolean | undefined
			let $lastAttempt: boolean | undefined
			let $ask: boolean | undefined
			let $spent: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$run = r.uint()
						break
					case 2:
						$id = r.str()
						break
					case 3:
						$value = r.str()
						break
					case 4:
						$at = r.int()
						break
					case 5:
						$attempt = r.uint()
						break
					case 6:
						$group = r.str()
						break
					case 7:
						$cancelled = r.bool()
						break
					case 8:
						$lastAttempt = r.bool()
						break
					case 9:
						$ask = r.bool()
						break
					case 10:
						$spent = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				run: $run,
				id: $id,
				value: $value,
				at: $at,
				attempt: $attempt,
				group: $group,
				cancelled: $cancelled,
				lastAttempt: $lastAttempt,
				ask: $ask,
				spent: $spent,
			}
		},
	},
)

/**
 * The client's answer for a held job: how its run ended, or how far it got,
 * which settles nothing; or a stop, which names no run. An answer for a job a
 * cancel took settles nothing.
 */
export const JobsAnswer = message(
	'jobs.Answer',
	{
		run: [1, uint],
		/** done, retry, snooze, fail, wait, not-done, unknown, back, progress or stop */
		how: [2, str],
		/** when a retry or a snooze runs again; a retry without one waits its backoff */
		at: [3, int],
		/** why a retry or a failure */
		error: [4, str],
		/** 4 KiB at most */
		progress: [5, str],
		/** from now on the server's clock; not beside at */
		delay: [6, uint],
		/** with done, an alert's: whether its condition holds, which an alert's done says and no other's */
		holds: [7, bool],
		/** with done: what came of the job, 1 MiB at most */
		result: [8, str],
		/** with retry: the run ended without an answer, as a throw does, and nobody knows what it did */
		unanswered: [9, bool],
		/** with wait: the answer the job waits for */
		name: [10, str],
		/** with wait: for how long from its first wait; without an end when absent */
		timeout: [11, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.run !== undefined) {
				w.field(1)
				w.uint(v.run)
				n++
			}
			if (v.how !== undefined) {
				w.field(2)
				w.str(v.how)
				n++
			}
			if (v.at !== undefined) {
				w.field(3)
				w.int(v.at)
				n++
			}
			if (v.error !== undefined) {
				w.field(4)
				w.str(v.error)
				n++
			}
			if (v.progress !== undefined) {
				w.field(5)
				w.str(v.progress)
				n++
			}
			if (v.delay !== undefined) {
				w.field(6)
				w.uint(v.delay)
				n++
			}
			if (v.holds !== undefined) {
				w.field(7)
				w.bool(v.holds)
				n++
			}
			if (v.result !== undefined) {
				w.field(8)
				w.str(v.result)
				n++
			}
			if (v.unanswered !== undefined) {
				w.field(9)
				w.bool(v.unanswered)
				n++
			}
			if (v.name !== undefined) {
				w.field(10)
				w.str(v.name)
				n++
			}
			if (v.timeout !== undefined) {
				w.field(11)
				w.uint(v.timeout)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $run: number | undefined
			let $how: string | undefined
			let $at: number | undefined
			let $error: string | undefined
			let $progress: string | undefined
			let $delay: number | undefined
			let $holds: boolean | undefined
			let $result: string | undefined
			let $unanswered: boolean | undefined
			let $name: string | undefined
			let $timeout: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$run = r.uint()
						break
					case 2:
						$how = r.str()
						break
					case 3:
						$at = r.int()
						break
					case 4:
						$error = r.str()
						break
					case 5:
						$progress = r.str()
						break
					case 6:
						$delay = r.uint()
						break
					case 7:
						$holds = r.bool()
						break
					case 8:
						$result = r.str()
						break
					case 9:
						$unanswered = r.bool()
						break
					case 10:
						$name = r.str()
						break
					case 11:
						$timeout = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				run: $run,
				how: $how,
				at: $at,
				error: $error,
				progress: $progress,
				delay: $delay,
				holds: $holds,
				result: $result,
				unanswered: $unanswered,
				name: $name,
				timeout: $timeout,
			}
		},
	},
)

/**
 * A step of a held job's run: jobs.step asks for its kept answer, jobs.keep
 * keeps one.
 */
export const JobsStep = message(
	'jobs.Step',
	{
		run: [1, uint],
		/** 1 to 256 bytes */
		name: [2, str],
		/** jobs.keep's: 1 MiB at most */
		answer: [3, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.run !== undefined) {
				w.field(1)
				w.uint(v.run)
				n++
			}
			if (v.name !== undefined) {
				w.field(2)
				w.str(v.name)
				n++
			}
			if (v.answer !== undefined) {
				w.field(3)
				w.str(v.answer)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $run: number | undefined
			let $name: string | undefined
			let $answer: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$run = r.uint()
						break
					case 2:
						$name = r.str()
						break
					case 3:
						$answer = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { run: $run, name: $name, answer: $answer }
		},
	},
)

export const JobsKept = message(
	'jobs.Kept',
	{
		found: [1, bool],
		answer: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.found !== undefined) {
				w.field(1)
				w.bool(v.found)
				n++
			}
			if (v.answer !== undefined) {
				w.field(2)
				w.str(v.answer)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $found: boolean | undefined
			let $answer: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$found = r.bool()
						break
					case 2:
						$answer = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { found: $found, answer: $answer }
		},
	},
)

/**
 * Looks for the answer a held job's run waits for.
 */
export const JobsAwait = message(
	'jobs.Await',
	{
		run: [1, uint],
		/** 1 to 256 bytes */
		name: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.run !== undefined) {
				w.field(1)
				w.uint(v.run)
				n++
			}
			if (v.name !== undefined) {
				w.field(2)
				w.str(v.name)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $run: number | undefined
			let $name: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$run = r.uint()
						break
					case 2:
						$name = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { run: $run, name: $name }
		},
	},
)

/**
 * What a run that comes to a wait finds: the answer; or the wait over, without
 * one; or neither, and the client ends the run with how wait.
 */
export const JobsAwaited = message(
	'jobs.Awaited',
	{
		found: [1, bool],
		answer: [2, str],
		over: [3, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.found !== undefined) {
				w.field(1)
				w.bool(v.found)
				n++
			}
			if (v.answer !== undefined) {
				w.field(2)
				w.str(v.answer)
				n++
			}
			if (v.over !== undefined) {
				w.field(3)
				w.bool(v.over)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $found: boolean | undefined
			let $answer: string | undefined
			let $over: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$found = r.bool()
						break
					case 2:
						$answer = r.str()
						break
					case 3:
						$over = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { found: $found, answer: $answer, over: $over }
		},
	},
)

/**
 * An answer given to the job under an id, which its run waits for by name.
 */
export const JobsAnswerTo = message(
	'jobs.AnswerTo',
	{
		handle: [1, uint],
		id: [2, str],
		/** 1 to 256 bytes */
		name: [3, str],
		/** 1 MiB at most */
		answer: [4, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.id !== undefined) {
				w.field(2)
				w.str(v.id)
				n++
			}
			if (v.name !== undefined) {
				w.field(3)
				w.str(v.name)
				n++
			}
			if (v.answer !== undefined) {
				w.field(4)
				w.str(v.answer)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $id: string | undefined
			let $name: string | undefined
			let $answer: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$id = r.str()
						break
					case 3:
						$name = r.str()
						break
					case 4:
						$answer = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, id: $id, name: $name, answer: $answer }
		},
	},
)

/**
 * What a person says of a job in the state unknown: done, with a result, or
 * not done, after which it runs again or, with no attempt left, fails.
 */
export const JobsSettle = message(
	'jobs.Settle',
	{
		handle: [1, uint],
		id: [2, str],
		done: [3, bool],
		/** with done alone */
		result: [4, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.id !== undefined) {
				w.field(2)
				w.str(v.id)
				n++
			}
			if (v.done !== undefined) {
				w.field(3)
				w.bool(v.done)
				n++
			}
			if (v.result !== undefined) {
				w.field(4)
				w.str(v.result)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $id: string | undefined
			let $done: boolean | undefined
			let $result: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$id = r.str()
						break
					case 3:
						$done = r.bool()
						break
					case 4:
						$result = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, id: $id, done: $done, result: $result }
		},
	},
)

/**
 * The runs of a queue or a schedule that keeps them, the last started first.
 */
export const JobsRuns = message(
	'jobs.Runs',
	{
		handle: [1, uint],
		/** one job's */
		id: [2, str],
		/** the page before's next */
		after: [3, str],
		/** 100 when absent, 1000 at most */
		limit: [4, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.id !== undefined) {
				w.field(2)
				w.str(v.id)
				n++
			}
			if (v.after !== undefined) {
				w.field(3)
				w.str(v.after)
				n++
			}
			if (v.limit !== undefined) {
				w.field(4)
				w.uint(v.limit)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $id: string | undefined
			let $after: string | undefined
			let $limit: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$id = r.str()
						break
					case 3:
						$after = r.str()
						break
					case 4:
						$limit = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, id: $id, after: $after, limit: $limit }
		},
	},
)

export const JobsPastRun = message(
	'jobs.PastRun',
	{
		id: [1, str],
		/** when it was due */
		at: [2, int],
		attempt: [3, uint],
		startedAt: [4, int],
		/** absent while it runs */
		endedAt: [5, int],
		/** running, done, failed, retried, snoozed, blocked, unknown, died or cancelled */
		outcome: [6, str],
		error: [7, str],
		result: [8, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.id !== undefined) {
				w.field(1)
				w.str(v.id)
				n++
			}
			if (v.at !== undefined) {
				w.field(2)
				w.int(v.at)
				n++
			}
			if (v.attempt !== undefined) {
				w.field(3)
				w.uint(v.attempt)
				n++
			}
			if (v.startedAt !== undefined) {
				w.field(4)
				w.int(v.startedAt)
				n++
			}
			if (v.endedAt !== undefined) {
				w.field(5)
				w.int(v.endedAt)
				n++
			}
			if (v.outcome !== undefined) {
				w.field(6)
				w.str(v.outcome)
				n++
			}
			if (v.error !== undefined) {
				w.field(7)
				w.str(v.error)
				n++
			}
			if (v.result !== undefined) {
				w.field(8)
				w.str(v.result)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $id: string | undefined
			let $at: number | undefined
			let $attempt: number | undefined
			let $startedAt: number | undefined
			let $endedAt: number | undefined
			let $outcome: string | undefined
			let $error: string | undefined
			let $result: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$id = r.str()
						break
					case 2:
						$at = r.int()
						break
					case 3:
						$attempt = r.uint()
						break
					case 4:
						$startedAt = r.int()
						break
					case 5:
						$endedAt = r.int()
						break
					case 6:
						$outcome = r.str()
						break
					case 7:
						$error = r.str()
						break
					case 8:
						$result = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				id: $id,
				at: $at,
				attempt: $attempt,
				startedAt: $startedAt,
				endedAt: $endedAt,
				outcome: $outcome,
				error: $error,
				result: $result,
			}
		},
	},
)

export const JobsRunsPage = message(
	'jobs.RunsPage',
	{
		runs: [1, list(JobsPastRun)],
		next: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.runs !== undefined) {
				w.field(1)
				w.array(v.runs.length)
				for (const item0 of v.runs) {
					JobsPastRun.write(w, item0)
				}
				n++
			}
			if (v.next !== undefined) {
				w.field(2)
				w.str(v.next)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $runs: Read<typeof JobsPastRun.fields>[] | undefined
			let $next: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof JobsPastRun.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(JobsPastRun.read(r))
						}
						r.leave()
						$runs = items0
						break
					}
					case 2:
						$next = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { runs: $runs, next: $next }
		},
	},
)

/**
 * One write of a transaction: an add, a set or an update with its call, or a
 * cancel with its id or its row.
 */
export const JobsOp = message(
	'jobs.Op',
	{
		/** jobs.add, jobs.set, jobs.update, jobs.upsert or jobs.cancel */
		method: [1, uint],
		call: [2, JobsCall],
		id: [3, JobsId],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.method !== undefined) {
				w.field(1)
				w.uint(v.method)
				n++
			}
			if (v.call !== undefined) {
				w.field(2)
				JobsCall.write(w, v.call)
				n++
			}
			if (v.id !== undefined) {
				w.field(3)
				JobsId.write(w, v.id)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $method: number | undefined
			let $call: Read<typeof JobsCall.fields> | undefined
			let $id: Read<typeof JobsId.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$method = r.uint()
						break
					case 2:
						$call = JobsCall.read(r)
						break
					case 3:
						$id = JobsId.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { method: $method, call: $call, id: $id }
		},
	},
)

/**
 * A transaction of jobs.db across the wire: its writes, all applied or none.
 * One that fails names its place in what, as write.
 */
export const JobsTx = message(
	'jobs.Tx',
	{
		writes: [1, list(JobsOp)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.writes !== undefined) {
				w.field(1)
				w.array(v.writes.length)
				for (const item0 of v.writes) {
					JobsOp.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $writes: Read<typeof JobsOp.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof JobsOp.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(JobsOp.read(r))
						}
						r.leave()
						$writes = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { writes: $writes }
		},
	},
)

/**
 * What each write of a transaction did, in their order: whether an add added,
 * an update changed or a cancel found a job; a set changes always.
 */
export const JobsTxResults = message(
	'jobs.TxResults',
	{
		outcomes: [1, list(JobsChanged)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.outcomes !== undefined) {
				w.field(1)
				w.array(v.outcomes.length)
				for (const item0 of v.outcomes) {
					JobsChanged.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $outcomes: Read<typeof JobsChanged.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof JobsChanged.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(JobsChanged.read(r))
						}
						r.leave()
						$outcomes = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { outcomes: $outcomes }
		},
	},
)

/**
 * Opens a bucket of values by key. Its keys expire ttl after they are written,
 * or idle after they were last read or written; not both.
 */
export const KvBucketOpen = message(
	'kv.BucketOpen',
	{
		/** [a-z0-9][a-z0-9_-]{0,63} */
		name: [1, str],
		ttl: [2, uint],
		idle: [3, uint],
		/** a database's handle: the bucket lives in its file; kv.db when absent */
		database: [4, uint],
		/** its values are sealed with the server's encryption key; a read connection opens none */
		encrypted: [5, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.ttl !== undefined) {
				w.field(2)
				w.uint(v.ttl)
				n++
			}
			if (v.idle !== undefined) {
				w.field(3)
				w.uint(v.idle)
				n++
			}
			if (v.database !== undefined) {
				w.field(4)
				w.uint(v.database)
				n++
			}
			if (v.encrypted !== undefined) {
				w.field(5)
				w.bool(v.encrypted)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $ttl: number | undefined
			let $idle: number | undefined
			let $database: number | undefined
			let $encrypted: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$ttl = r.uint()
						break
					case 3:
						$idle = r.uint()
						break
					case 4:
						$database = r.uint()
						break
					case 5:
						$encrypted = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, ttl: $ttl, idle: $idle, database: $database, encrypted: $encrypted }
		},
	},
)

/**
 * A key's value with what a conditional write needs.
 */
export const KvEntry = message(
	'kv.Entry',
	{
		found: [1, bool],
		value: [2, kvValue],
		/** compared only for equality */
		version: [3, bin],
		/** absent for a key that never expires */
		expiresAt: [4, int],
		/** a page's entry alone */
		key: [5, key],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.found !== undefined) {
				w.field(1)
				w.bool(v.found)
				n++
			}
			if (v.value !== undefined) {
				w.field(2)
				kvValue.write(w, v.value)
				n++
			}
			if (v.version !== undefined) {
				w.field(3)
				w.bin(v.version)
				n++
			}
			if (v.expiresAt !== undefined) {
				w.field(4)
				w.int(v.expiresAt)
				n++
			}
			if (v.key !== undefined) {
				w.field(5)
				key.write(w, v.key)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $found: boolean | undefined
			let $value: Raw | undefined
			let $version: Uint8Array | undefined
			let $expiresAt: number | undefined
			let $key: string | Uint8Array | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$found = r.bool()
						break
					case 2:
						$value = kvValue.read(r)
						break
					case 3:
						$version = r.bytes()
						break
					case 4:
						$expiresAt = r.int()
						break
					case 5:
						$key = key.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { found: $found, value: $value, version: $version, expiresAt: $expiresAt, key: $key }
		},
	},
)

/**
 * What a write left: whether it wrote, and the version and expiry the key has
 * now, the live key's own when a create found one.
 */
export const KvWritten = message(
	'kv.Written',
	{
		written: [1, bool],
		version: [2, bin],
		expiresAt: [3, int],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.written !== undefined) {
				w.field(1)
				w.bool(v.written)
				n++
			}
			if (v.version !== undefined) {
				w.field(2)
				w.bin(v.version)
				n++
			}
			if (v.expiresAt !== undefined) {
				w.field(3)
				w.int(v.expiresAt)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $written: boolean | undefined
			let $version: Uint8Array | undefined
			let $expiresAt: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$written = r.bool()
						break
					case 2:
						$version = r.bytes()
						break
					case 3:
						$expiresAt = r.int()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { written: $written, version: $version, expiresAt: $expiresAt }
		},
	},
)

export const KvFound = message(
	'kv.Found',
	{
		found: [1, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.found !== undefined) {
				w.field(1)
				w.bool(v.found)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $found: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$found = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { found: $found }
		},
	},
)

/**
 * How many values a reseal sealed again with the sealing key.
 */
export const KvResealed = message(
	'kv.Resealed',
	{
		count: [1, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.count !== undefined) {
				w.field(1)
				w.uint(v.count)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $count: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$count = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { count: $count }
		},
	},
)

/**
 * A branch of a handle, for a clear, a reseal or a count; a clear and a reseal
 * take once's answers too.
 */
export const KvBranch = message(
	'kv.Branch',
	{
		handle: [1, uint],
		under: [2, list(key)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.under !== undefined) {
				w.field(2)
				w.array(v.under.length)
				for (const item0 of v.under) {
					key.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $under: (string | Uint8Array)[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: (string | Uint8Array)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(key.read(r))
						}
						r.leave()
						$under = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, under: $under }
		},
	},
)

/**
 * A page of a branch's own keys, in the byte order of their text.
 */
export const KvList = message(
	'kv.List',
	{
		handle: [1, uint],
		under: [2, list(key)],
		/** the key the page starts after */
		after: [3, key],
		/** 100 when absent, 1000 at most */
		limit: [4, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.under !== undefined) {
				w.field(2)
				w.array(v.under.length)
				for (const item0 of v.under) {
					key.write(w, item0)
				}
				n++
			}
			if (v.after !== undefined) {
				w.field(3)
				key.write(w, v.after)
				n++
			}
			if (v.limit !== undefined) {
				w.field(4)
				w.uint(v.limit)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $under: (string | Uint8Array)[] | undefined
			let $after: string | Uint8Array | undefined
			let $limit: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: (string | Uint8Array)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(key.read(r))
						}
						r.leave()
						$under = items0
						break
					}
					case 3:
						$after = key.read(r)
						break
					case 4:
						$limit = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, under: $under, after: $after, limit: $limit }
		},
	},
)

/**
 * A page of entries, as many as the limit asks and the body holds, and where
 * the next page starts, when there is one.
 */
export const KvPage = message(
	'kv.Page',
	{
		entries: [1, list(KvEntry)],
		next: [2, key],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.entries !== undefined) {
				w.field(1)
				w.array(v.entries.length)
				for (const item0 of v.entries) {
					KvEntry.write(w, item0)
				}
				n++
			}
			if (v.next !== undefined) {
				w.field(2)
				key.write(w, v.next)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $entries: Read<typeof KvEntry.fields>[] | undefined
			let $next: string | Uint8Array | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof KvEntry.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(KvEntry.read(r))
						}
						r.leave()
						$entries = items0
						break
					}
					case 2:
						$next = key.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { entries: $entries, next: $next }
		},
	},
)

/**
 * Opens counters: numbers by key that only add up.
 */
export const KvCountersOpen = message(
	'kv.CountersOpen',
	{
		name: [1, str],
		/** a counter lasts this long from its first add */
		ttl: [2, uint],
		/** kept in memory and written every span; each add written when absent */
		flushEvery: [3, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.ttl !== undefined) {
				w.field(2)
				w.uint(v.ttl)
				n++
			}
			if (v.flushEvery !== undefined) {
				w.field(3)
				w.uint(v.flushEvery)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $ttl: number | undefined
			let $flushEvery: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$ttl = r.uint()
						break
					case 3:
						$flushEvery = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, ttl: $ttl, flushEvery: $flushEvery }
		},
	},
)

/**
 * A counter's value, or how many keys a branch holds.
 */
export const KvCount = message(
	'kv.Count',
	{
		value: [1, int64],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.value !== undefined) {
				w.field(1)
				w.int(v.value)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $value: bigint | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$value = r.int64()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { value: $value }
		},
	},
)

/**
 * Opens a rate limit: rate requests a key every per, burst at once.
 */
export const KvRateLimitOpen = message(
	'kv.RateLimitOpen',
	{
		name: [1, str],
		rate: [2, uint],
		per: [3, uint],
		/** the rate when absent */
		burst: [4, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.rate !== undefined) {
				w.field(2)
				w.uint(v.rate)
				n++
			}
			if (v.per !== undefined) {
				w.field(3)
				w.uint(v.per)
				n++
			}
			if (v.burst !== undefined) {
				w.field(4)
				w.uint(v.burst)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $rate: number | undefined
			let $per: number | undefined
			let $burst: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$rate = r.uint()
						break
					case 3:
						$per = r.uint()
						break
					case 4:
						$burst = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, rate: $rate, per: $per, burst: $burst }
		},
	},
)

/**
 * One window of a quota: a key may use up to limit every per from its first
 * use, or every local day, week or month of a time zone.
 */
export const KvWindow = message(
	'kv.Window',
	{
		/** [a-z][a-z0-9_]{0,31} */
		name: [1, str],
		limit: [2, uint],
		/** 0 beside a calendar */
		per: [3, uint],
		/** day, week or month, in the place of per; with timeZone */
		calendar: [4, str],
		/** an IANA name, Europe/Moscow */
		timeZone: [5, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.limit !== undefined) {
				w.field(2)
				w.uint(v.limit)
				n++
			}
			if (v.per !== undefined) {
				w.field(3)
				w.uint(v.per)
				n++
			}
			if (v.calendar !== undefined) {
				w.field(4)
				w.str(v.calendar)
				n++
			}
			if (v.timeZone !== undefined) {
				w.field(5)
				w.str(v.timeZone)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $limit: number | undefined
			let $per: number | undefined
			let $calendar: string | undefined
			let $timeZone: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$limit = r.uint()
						break
					case 3:
						$per = r.uint()
						break
					case 4:
						$calendar = r.str()
						break
					case 5:
						$timeZone = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, limit: $limit, per: $per, calendar: $calendar, timeZone: $timeZone }
		},
	},
)

export const KvQuotaOpen = message(
	'kv.QuotaOpen',
	{
		name: [1, str],
		/** one to eight */
		windows: [2, list(KvWindow)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.windows !== undefined) {
				w.field(2)
				w.array(v.windows.length)
				for (const item0 of v.windows) {
					KvWindow.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $windows: Read<typeof KvWindow.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2: {
						const items0: Read<typeof KvWindow.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(KvWindow.read(r))
						}
						r.leave()
						$windows = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, windows: $windows }
		},
	},
)

/**
 * One window of a quota as a key stands in it.
 */
export const KvWindowUse = message(
	'kv.WindowUse',
	{
		name: [1, str],
		used: [2, uint],
		limit: [3, uint],
		left: [4, uint],
		/** absent for a span not started */
		resetsAt: [5, int],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.used !== undefined) {
				w.field(2)
				w.uint(v.used)
				n++
			}
			if (v.limit !== undefined) {
				w.field(3)
				w.uint(v.limit)
				n++
			}
			if (v.left !== undefined) {
				w.field(4)
				w.uint(v.left)
				n++
			}
			if (v.resetsAt !== undefined) {
				w.field(5)
				w.int(v.resetsAt)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $used: number | undefined
			let $limit: number | undefined
			let $left: number | undefined
			let $resetsAt: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$used = r.uint()
						break
					case 3:
						$limit = r.uint()
						break
					case 4:
						$left = r.uint()
						break
					case 5:
						$resetsAt = r.int()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, used: $used, limit: $limit, left: $left, resetsAt: $resetsAt }
		},
	},
)

/**
 * What a rate limit or a quota answers a request.
 */
export const KvAllowance = message(
	'kv.Allowance',
	{
		ok: [1, bool],
		/** how many more would pass now */
		left: [2, uint],
		/** when the request would pass; absent when it did */
		retryAt: [3, int],
		/** a quota's, in the order it names them */
		windows: [4, list(KvWindowUse)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.ok !== undefined) {
				w.field(1)
				w.bool(v.ok)
				n++
			}
			if (v.left !== undefined) {
				w.field(2)
				w.uint(v.left)
				n++
			}
			if (v.retryAt !== undefined) {
				w.field(3)
				w.int(v.retryAt)
				n++
			}
			if (v.windows !== undefined) {
				w.field(4)
				w.array(v.windows.length)
				for (const item0 of v.windows) {
					KvWindowUse.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $ok: boolean | undefined
			let $left: number | undefined
			let $retryAt: number | undefined
			let $windows: Read<typeof KvWindowUse.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$ok = r.bool()
						break
					case 2:
						$left = r.uint()
						break
					case 3:
						$retryAt = r.int()
						break
					case 4: {
						const items0: Read<typeof KvWindowUse.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(KvWindowUse.read(r))
						}
						r.leave()
						$windows = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { ok: $ok, left: $left, retryAt: $retryAt, windows: $windows }
		},
	},
)

/**
 * Opens once's answers: a function run once a key, its answer kept. Only a
 * client that reads refresh sends fresh, so an older one is never handed a
 * build in the background.
 */
export const KvOnceOpen = message(
	'kv.OnceOpen',
	{
		name: [1, str],
		/** a day when absent */
		keep: [2, uint],
		/** how long an answer is answered without making a new one, shorter than keep */
		fresh: [3, uint],
		/** the client reads age and stale; an older one sends none and is sent neither */
		aged: [4, bool],
		/** its answers are sealed with the server's encryption key; a read connection opens none */
		encrypted: [5, bool],
		/** a database's handle: the answers live in its file, and join its transactions; kv.db when absent */
		database: [6, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.keep !== undefined) {
				w.field(2)
				w.uint(v.keep)
				n++
			}
			if (v.fresh !== undefined) {
				w.field(3)
				w.uint(v.fresh)
				n++
			}
			if (v.aged !== undefined) {
				w.field(4)
				w.bool(v.aged)
				n++
			}
			if (v.encrypted !== undefined) {
				w.field(5)
				w.bool(v.encrypted)
				n++
			}
			if (v.database !== undefined) {
				w.field(6)
				w.uint(v.database)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $keep: number | undefined
			let $fresh: number | undefined
			let $aged: boolean | undefined
			let $encrypted: boolean | undefined
			let $database: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$keep = r.uint()
						break
					case 3:
						$fresh = r.uint()
						break
					case 4:
						$aged = r.bool()
						break
					case 5:
						$encrypted = r.bool()
						break
					case 6:
						$database = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				keep: $keep,
				fresh: $fresh,
				aged: $aged,
				encrypted: $encrypted,
				database: $database,
			}
		},
	},
)

/**
 * An answer of once: in the server's RESPONSE, found when one was kept, and
 * otherwise the run is the client's; in the client's last DATA, found with the
 * answer to keep, or not found when the function failed. A RESPONSE found
 * with refresh leaves the stream open: the client answers its caller with the
 * kept answer at once, makes the new one in the background, and sends it as
 * its last DATA, or not found when it failed, which keeps the kept one.
 */
export const KvAnswer = message(
	'kv.Answer',
	{
		found: [1, bool],
		value: [2, kvValue],
		/** how old the kept answer is, to a handle opened aged */
		age: [3, uint],
		/** older than the handle's fresh */
		stale: [4, bool],
		/** the client makes the new answer in the background */
		refresh: [5, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.found !== undefined) {
				w.field(1)
				w.bool(v.found)
				n++
			}
			if (v.value !== undefined) {
				w.field(2)
				kvValue.write(w, v.value)
				n++
			}
			if (v.age !== undefined) {
				w.field(3)
				w.uint(v.age)
				n++
			}
			if (v.stale !== undefined) {
				w.field(4)
				w.bool(v.stale)
				n++
			}
			if (v.refresh !== undefined) {
				w.field(5)
				w.bool(v.refresh)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $found: boolean | undefined
			let $value: Raw | undefined
			let $age: number | undefined
			let $stale: boolean | undefined
			let $refresh: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$found = r.bool()
						break
					case 2:
						$value = kvValue.read(r)
						break
					case 3:
						$age = r.uint()
						break
					case 4:
						$stale = r.bool()
						break
					case 5:
						$refresh = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { found: $found, value: $value, age: $age, stale: $stale, refresh: $refresh }
		},
	},
)

/**
 * The end of a run a database's transaction claimed: what it answered, kept in
 * the transaction's commit, or not found when its function failed, which lets
 * the transaction run the key again.
 */
export const KvKept = message(
	'kv.Kept',
	{
		handle: [1, uint],
		under: [2, list(key)],
		key: [3, key],
		found: [4, bool],
		value: [5, kvValue],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.under !== undefined) {
				w.field(2)
				w.array(v.under.length)
				for (const item0 of v.under) {
					key.write(w, item0)
				}
				n++
			}
			if (v.key !== undefined) {
				w.field(3)
				key.write(w, v.key)
				n++
			}
			if (v.found !== undefined) {
				w.field(4)
				w.bool(v.found)
				n++
			}
			if (v.value !== undefined) {
				w.field(5)
				kvValue.write(w, v.value)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $under: (string | Uint8Array)[] | undefined
			let $key: string | Uint8Array | undefined
			let $found: boolean | undefined
			let $value: Raw | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: (string | Uint8Array)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(key.read(r))
						}
						r.leave()
						$under = items0
						break
					}
					case 3:
						$key = key.read(r)
						break
					case 4:
						$found = r.bool()
						break
					case 5:
						$value = kvValue.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, under: $under, key: $key, found: $found, value: $value }
		},
	},
)

/**
 * A read a transaction made, which its commit checks: the key still at the
 * version it was found at, or still absent.
 */
export const KvCheck = message(
	'kv.Check',
	{
		handle: [1, uint],
		under: [2, list(key)],
		key: [3, key],
		/** absent: the read found nothing */
		version: [4, bin],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.under !== undefined) {
				w.field(2)
				w.array(v.under.length)
				for (const item0 of v.under) {
					key.write(w, item0)
				}
				n++
			}
			if (v.key !== undefined) {
				w.field(3)
				key.write(w, v.key)
				n++
			}
			if (v.version !== undefined) {
				w.field(4)
				w.bin(v.version)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $under: (string | Uint8Array)[] | undefined
			let $key: string | Uint8Array | undefined
			let $version: Uint8Array | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: (string | Uint8Array)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(key.read(r))
						}
						r.leave()
						$under = items0
						break
					}
					case 3:
						$key = key.read(r)
						break
					case 4:
						$version = r.bytes()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, under: $under, key: $key, version: $version }
		},
	},
)

/**
 * What one write of a transaction did.
 */
export const KvOutcome = message(
	'kv.Outcome',
	{
		/** a take, a delete or an expire found a live key */
		found: [1, bool],
		/** a set or a create wrote */
		written: [2, bool],
		/** what a take took */
		value: [3, kvValue],
		version: [4, bin],
		expiresAt: [5, int],
		/** a counter's value after its add */
		count: [6, int64],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.found !== undefined) {
				w.field(1)
				w.bool(v.found)
				n++
			}
			if (v.written !== undefined) {
				w.field(2)
				w.bool(v.written)
				n++
			}
			if (v.value !== undefined) {
				w.field(3)
				kvValue.write(w, v.value)
				n++
			}
			if (v.version !== undefined) {
				w.field(4)
				w.bin(v.version)
				n++
			}
			if (v.expiresAt !== undefined) {
				w.field(5)
				w.int(v.expiresAt)
				n++
			}
			if (v.count !== undefined) {
				w.field(6)
				w.int(v.count)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $found: boolean | undefined
			let $written: boolean | undefined
			let $value: Raw | undefined
			let $version: Uint8Array | undefined
			let $expiresAt: number | undefined
			let $count: bigint | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$found = r.bool()
						break
					case 2:
						$written = r.bool()
						break
					case 3:
						$value = kvValue.read(r)
						break
					case 4:
						$version = r.bytes()
						break
					case 5:
						$expiresAt = r.int()
						break
					case 6:
						$count = r.int64()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				found: $found,
				written: $written,
				value: $value,
				version: $version,
				expiresAt: $expiresAt,
				count: $count,
			}
		},
	},
)

export const KvTxResults = message(
	'kv.TxResults',
	{
		outcomes: [1, list(KvOutcome)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.outcomes !== undefined) {
				w.field(1)
				w.array(v.outcomes.length)
				for (const item0 of v.outcomes) {
					KvOutcome.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $outcomes: Read<typeof KvOutcome.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof KvOutcome.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(KvOutcome.read(r))
						}
						r.leave()
						$outcomes = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { outcomes: $outcomes }
		},
	},
)

/**
 * A key of a lock or a semaphore that a holder through a connection asks
 * for, as docs/locks/README.md has it: the lease lasts `ttl` from its grant and
 * from each renewal, so that a holder whose program froze loses it.
 */
export const LocksHold = message(
	'locks.Hold',
	{
		/** lock or semaphore */
		kind: [1, str],
		/** [a-z0-9][a-z0-9_-]{0,63} */
		name: [2, str],
		/** 1 to 1024 bytes */
		key: [3, str],
		/** how many may hold the key at once: 1 for a lock, 1 to 1000 */
		limit: [4, uint],
		/** 1 s to 1 hour */
		ttl: [5, uint],
		/** from the grant, however the lease is renewed */
		maxHold: [6, uint],
		/** 0 takes the key only if it is free */
		wait: [7, uint],
		/** 16 random bytes: asked again, the lease given answers */
		request: [8, bin],
		/** urgent or background; empty is urgent */
		priority: [9, str],
		/** how many places background holds may take, 1 to limit; 0 for every place */
		background: [10, uint],
		/** a breaker's failed holds in a row that put the key down; 0 for none */
		failures: [11, uint],
		/** how long the key is down once they failed, given with failures */
		pause: [12, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.kind !== undefined) {
				w.field(1)
				w.str(v.kind)
				n++
			}
			if (v.name !== undefined) {
				w.field(2)
				w.str(v.name)
				n++
			}
			if (v.key !== undefined) {
				w.field(3)
				w.str(v.key)
				n++
			}
			if (v.limit !== undefined) {
				w.field(4)
				w.uint(v.limit)
				n++
			}
			if (v.ttl !== undefined) {
				w.field(5)
				w.uint(v.ttl)
				n++
			}
			if (v.maxHold !== undefined) {
				w.field(6)
				w.uint(v.maxHold)
				n++
			}
			if (v.wait !== undefined) {
				w.field(7)
				w.uint(v.wait)
				n++
			}
			if (v.request !== undefined) {
				w.field(8)
				w.bin(v.request)
				n++
			}
			if (v.priority !== undefined) {
				w.field(9)
				w.str(v.priority)
				n++
			}
			if (v.background !== undefined) {
				w.field(10)
				w.uint(v.background)
				n++
			}
			if (v.failures !== undefined) {
				w.field(11)
				w.uint(v.failures)
				n++
			}
			if (v.pause !== undefined) {
				w.field(12)
				w.uint(v.pause)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $kind: string | undefined
			let $name: string | undefined
			let $key: string | undefined
			let $limit: number | undefined
			let $ttl: number | undefined
			let $maxHold: number | undefined
			let $wait: number | undefined
			let $request: Uint8Array | undefined
			let $priority: string | undefined
			let $background: number | undefined
			let $failures: number | undefined
			let $pause: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$kind = r.str()
						break
					case 2:
						$name = r.str()
						break
					case 3:
						$key = r.str()
						break
					case 4:
						$limit = r.uint()
						break
					case 5:
						$ttl = r.uint()
						break
					case 6:
						$maxHold = r.uint()
						break
					case 7:
						$wait = r.uint()
						break
					case 8:
						$request = r.bytes()
						break
					case 9:
						$priority = r.str()
						break
					case 10:
						$background = r.uint()
						break
					case 11:
						$failures = r.uint()
						break
					case 12:
						$pause = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				kind: $kind,
				name: $name,
				key: $key,
				limit: $limit,
				ttl: $ttl,
				maxHold: $maxHold,
				wait: $wait,
				request: $request,
				priority: $priority,
				background: $background,
				failures: $failures,
				pause: $pause,
			}
		},
	},
)

/**
 * A lease, or the key held by others when the hold would not wait.
 */
export const LocksHeld = message(
	'locks.Held',
	{
		acquired: [1, bool],
		/** 16 random bytes only its holder learns */
		lease: [2, bin],
		/** a decimal integer of up to 128 bits; empty for a semaphore */
		fence: [3, str],
		/** how long until maxHold revokes the lease, from now */
		revokeIn: [4, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.acquired !== undefined) {
				w.field(1)
				w.bool(v.acquired)
				n++
			}
			if (v.lease !== undefined) {
				w.field(2)
				w.bin(v.lease)
				n++
			}
			if (v.fence !== undefined) {
				w.field(3)
				w.str(v.fence)
				n++
			}
			if (v.revokeIn !== undefined) {
				w.field(4)
				w.uint(v.revokeIn)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $acquired: boolean | undefined
			let $lease: Uint8Array | undefined
			let $fence: string | undefined
			let $revokeIn: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$acquired = r.bool()
						break
					case 2:
						$lease = r.bytes()
						break
					case 3:
						$fence = r.str()
						break
					case 4:
						$revokeIn = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { acquired: $acquired, lease: $lease, fence: $fence, revokeIn: $revokeIn }
		},
	},
)

export const LocksRenew = message(
	'locks.Renew',
	{
		lease: [1, bin],
		/** how long the lease lasts from now */
		ttl: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.lease !== undefined) {
				w.field(1)
				w.bin(v.lease)
				n++
			}
			if (v.ttl !== undefined) {
				w.field(2)
				w.uint(v.ttl)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $lease: Uint8Array | undefined
			let $ttl: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$lease = r.bytes()
						break
					case 2:
						$ttl = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { lease: $lease, ttl: $ttl }
		},
	},
)

export const LocksLease = message(
	'locks.Lease',
	{
		lease: [1, bin],
		/** a release: the hold's work failed, which the key's breaker counts */
		failed: [2, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.lease !== undefined) {
				w.field(1)
				w.bin(v.lease)
				n++
			}
			if (v.failed !== undefined) {
				w.field(2)
				w.bool(v.failed)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $lease: Uint8Array | undefined
			let $failed: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$lease = r.bytes()
						break
					case 2:
						$failed = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { lease: $lease, failed: $failed }
		},
	},
)

/**
 * A key of a lock or a semaphore whose standing is read.
 */
export const LocksStateAsked = message(
	'locks.StateAsked',
	{
		/** lock or semaphore */
		kind: [1, str],
		name: [2, str],
		key: [3, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.kind !== undefined) {
				w.field(1)
				w.str(v.kind)
				n++
			}
			if (v.name !== undefined) {
				w.field(2)
				w.str(v.name)
				n++
			}
			if (v.key !== undefined) {
				w.field(3)
				w.str(v.key)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $kind: string | undefined
			let $name: string | undefined
			let $key: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$kind = r.str()
						break
					case 2:
						$name = r.str()
						break
					case 3:
						$key = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { kind: $kind, name: $name, key: $key }
		},
	},
)

/**
 * How a key stands: whether what it guards is up, as its breaker says, and its line.
 */
export const LocksState = message(
	'locks.State',
	{
		up: [1, bool],
		/** the failure that put the key down */
		downSince: [2, int],
		/** kept until a success after it */
		lastFailure: [3, int],
		waiting: [4, uint],
		holding: [5, uint],
		/** the failed holds in a row the breaker counts now, reset by a success */
		failures: [6, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.up !== undefined) {
				w.field(1)
				w.bool(v.up)
				n++
			}
			if (v.downSince !== undefined) {
				w.field(2)
				w.int(v.downSince)
				n++
			}
			if (v.lastFailure !== undefined) {
				w.field(3)
				w.int(v.lastFailure)
				n++
			}
			if (v.waiting !== undefined) {
				w.field(4)
				w.uint(v.waiting)
				n++
			}
			if (v.holding !== undefined) {
				w.field(5)
				w.uint(v.holding)
				n++
			}
			if (v.failures !== undefined) {
				w.field(6)
				w.uint(v.failures)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $up: boolean | undefined
			let $downSince: number | undefined
			let $lastFailure: number | undefined
			let $waiting: number | undefined
			let $holding: number | undefined
			let $failures: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$up = r.bool()
						break
					case 2:
						$downSince = r.int()
						break
					case 3:
						$lastFailure = r.int()
						break
					case 4:
						$waiting = r.uint()
						break
					case 5:
						$holding = r.uint()
						break
					case 6:
						$failures = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				up: $up,
				downSince: $downSince,
				lastFailure: $lastFailure,
				waiting: $waiting,
				holding: $holding,
				failures: $failures,
			}
		},
	},
)

/**
 * What a label's value must be: one of values, none of them with not, the
 * label absent too, or a value that starts with prefix.
 */
export const MetricsCondition = message(
	'metrics.Condition',
	{
		values: [1, list(str)],
		not: [2, bool],
		prefix: [3, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.values !== undefined) {
				w.field(1)
				w.array(v.values.length)
				for (const item0 of v.values) {
					w.str(item0)
				}
				n++
			}
			if (v.not !== undefined) {
				w.field(2)
				w.bool(v.not)
				n++
			}
			if (v.prefix !== undefined) {
				w.field(3)
				w.str(v.prefix)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $values: string[] | undefined
			let $not: boolean | undefined
			let $prefix: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$values = items0
						break
					}
					case 2:
						$not = r.bool()
						break
					case 3:
						$prefix = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { values: $values, not: $not, prefix: $prefix }
		},
	},
)

/**
 * The series a call finds, and its range: since before now, or from and to.
 */
export const MetricsQuery = message(
	'metrics.Query',
	{
		name: [1, str],
		where: [2, names(MetricsCondition)],
		since: [3, uint],
		from: [4, int],
		/** excluded; now, a sample taken now in the range, unless given */
		to: [5, int],
		/** a page's samples, buckets or groups at most, 100,000 at most: a page, which read, aggregate and compareGroups take */
		limit: [6, uint],
		/** a page's next, with limit */
		after: [7, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.where !== undefined) {
				w.field(2)
				writeNames(w, v.where, MetricsCondition.write)
				n++
			}
			if (v.since !== undefined) {
				w.field(3)
				w.uint(v.since)
				n++
			}
			if (v.from !== undefined) {
				w.field(4)
				w.int(v.from)
				n++
			}
			if (v.to !== undefined) {
				w.field(5)
				w.int(v.to)
				n++
			}
			if (v.limit !== undefined) {
				w.field(6)
				w.uint(v.limit)
				n++
			}
			if (v.after !== undefined) {
				w.field(7)
				w.str(v.after)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $where: Record<string, Read<typeof MetricsCondition.fields>> | undefined
			let $since: number | undefined
			let $from: number | undefined
			let $to: number | undefined
			let $limit: number | undefined
			let $after: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$where = readNames(r, MetricsCondition.read)
						break
					case 3:
						$since = r.uint()
						break
					case 4:
						$from = r.int()
						break
					case 5:
						$to = r.int()
						break
					case 6:
						$limit = r.uint()
						break
					case 7:
						$after = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				where: $where,
				since: $since,
				from: $from,
				to: $to,
				limit: $limit,
				after: $after,
			}
		},
	},
)

/**
 * A series and its samples, or a part of them: a series longer than a body
 * goes on in the next part.
 */
export const MetricsSeries = message(
	'metrics.Series',
	{
		name: [1, str],
		/** gauge, counter or histogram */
		kind: [2, str],
		labels: [3, names(str)],
		/** an int64 a sample */
		times: [4, bin],
		/** a float64 a sample */
		values: [5, bin],
		/** the next part goes on with this series; on a page's last, the next page's first */
		more: [6, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.kind !== undefined) {
				w.field(2)
				w.str(v.kind)
				n++
			}
			if (v.labels !== undefined) {
				w.field(3)
				writeNames(w, v.labels, str.write)
				n++
			}
			if (v.times !== undefined) {
				w.field(4)
				w.bin(v.times)
				n++
			}
			if (v.values !== undefined) {
				w.field(5)
				w.bin(v.values)
				n++
			}
			if (v.more !== undefined) {
				w.field(6)
				w.bool(v.more)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $kind: string | undefined
			let $labels: Record<string, string> | undefined
			let $times: Uint8Array | undefined
			let $values: Uint8Array | undefined
			let $more: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$kind = r.str()
						break
					case 3:
						$labels = readNames(r, str.read)
						break
					case 4:
						$times = r.bytes()
						break
					case 5:
						$values = r.bytes()
						break
					case 6:
						$more = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				kind: $kind,
				labels: $labels,
				times: $times,
				values: $values,
				more: $more,
			}
		},
	},
)

export const MetricsRead = message(
	'metrics.Read',
	{
		series: [1, list(MetricsSeries)],
		/** on the last part of a page that has more, to a request that gave limit */
		next: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.series !== undefined) {
				w.field(1)
				w.array(v.series.length)
				for (const item0 of v.series) {
					MetricsSeries.write(w, item0)
				}
				n++
			}
			if (v.next !== undefined) {
				w.field(2)
				w.str(v.next)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $series: Read<typeof MetricsSeries.fields>[] | undefined
			let $next: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof MetricsSeries.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(MetricsSeries.read(r))
						}
						r.leave()
						$series = items0
						break
					}
					case 2:
						$next = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { series: $series, next: $next }
		},
	},
)

/**
 * A series' newest sample in the range.
 */
export const MetricsNewest = message(
	'metrics.Newest',
	{
		name: [1, str],
		labels: [2, names(str)],
		at: [3, int],
		value: [4, float],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.labels !== undefined) {
				w.field(2)
				writeNames(w, v.labels, str.write)
				n++
			}
			if (v.at !== undefined) {
				w.field(3)
				w.int(v.at)
				n++
			}
			if (v.value !== undefined) {
				w.field(4)
				w.float(v.value)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $labels: Record<string, string> | undefined
			let $at: number | undefined
			let $value: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$labels = readNames(r, str.read)
						break
					case 3:
						$at = r.int()
						break
					case 4:
						$value = r.float()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, labels: $labels, at: $at, value: $value }
		},
	},
)

export const MetricsLatest = message(
	'metrics.Latest',
	{
		series: [1, list(MetricsNewest)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.series !== undefined) {
				w.field(1)
				w.array(v.series.length)
				for (const item0 of v.series) {
					MetricsNewest.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $series: Read<typeof MetricsNewest.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof MetricsNewest.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(MetricsNewest.read(r))
						}
						r.leave()
						$series = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { series: $series }
		},
	},
)

/**
 * An aggregate: read's query, its buckets, its op and its groups. Without
 * by and without, every series of a name is one group; without: [] keeps
 * every series apart.
 */
export const MetricsAggregateAsked = message(
	'metrics.AggregateAsked',
	{
		query: [1, MetricsQuery],
		every: [2, uint],
		/** count, sum, avg, min, max, increase, rate, delta, first, last, or p and a rank; none for a read's plan */
		op: [3, str],
		by: [4, list(str)],
		without: [5, list(str)],
		/** a timer's percentile also gives a point between its bounds */
		estimate: [6, bool],
		/** day, week or month: buckets of a calendar in timeZone, in place of every */
		calendar: [7, str],
		/** an IANA name, UTC among them, which calendar takes */
		timeZone: [8, str],
		/** a NaN sample counts in no bucket, which says how many it passed over: skipped */
		skipNan: [9, bool],
		/** every bucket of the range retention keeps, one without samples with no value; with since or from, and a page's limit counts the empty ones too */
		fill: [10, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.query !== undefined) {
				w.field(1)
				MetricsQuery.write(w, v.query)
				n++
			}
			if (v.every !== undefined) {
				w.field(2)
				w.uint(v.every)
				n++
			}
			if (v.op !== undefined) {
				w.field(3)
				w.str(v.op)
				n++
			}
			if (v.by !== undefined) {
				w.field(4)
				w.array(v.by.length)
				for (const item0 of v.by) {
					w.str(item0)
				}
				n++
			}
			if (v.without !== undefined) {
				w.field(5)
				w.array(v.without.length)
				for (const item0 of v.without) {
					w.str(item0)
				}
				n++
			}
			if (v.estimate !== undefined) {
				w.field(6)
				w.bool(v.estimate)
				n++
			}
			if (v.calendar !== undefined) {
				w.field(7)
				w.str(v.calendar)
				n++
			}
			if (v.timeZone !== undefined) {
				w.field(8)
				w.str(v.timeZone)
				n++
			}
			if (v.skipNan !== undefined) {
				w.field(9)
				w.bool(v.skipNan)
				n++
			}
			if (v.fill !== undefined) {
				w.field(10)
				w.bool(v.fill)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $query: Read<typeof MetricsQuery.fields> | undefined
			let $every: number | undefined
			let $op: string | undefined
			let $by: string[] | undefined
			let $without: string[] | undefined
			let $estimate: boolean | undefined
			let $calendar: string | undefined
			let $timeZone: string | undefined
			let $skipNan: boolean | undefined
			let $fill: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$query = MetricsQuery.read(r)
						break
					case 2:
						$every = r.uint()
						break
					case 3:
						$op = r.str()
						break
					case 4: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$by = items0
						break
					}
					case 5: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$without = items0
						break
					}
					case 6:
						$estimate = r.bool()
						break
					case 7:
						$calendar = r.str()
						break
					case 8:
						$timeZone = r.str()
						break
					case 9:
						$skipNan = r.bool()
						break
					case 10:
						$fill = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				query: $query,
				every: $every,
				op: $op,
				by: $by,
				without: $without,
				estimate: $estimate,
				calendar: $calendar,
				timeZone: $timeZone,
				skipNan: $skipNan,
				fill: $fill,
			}
		},
	},
)

/**
 * A bucket of an aggregate: its value, or a timer's percentile's bounds.
 */
export const MetricsBucket = message(
	'metrics.Bucket',
	{
		/** where it begins */
		at: [1, int],
		/** none for a timer's percentile */
		value: [2, float],
		lower: [3, float],
		/** infinity past the last bound */
		upper: [4, float],
		estimate: [5, float],
		samples: [6, uint],
		resets: [7, uint],
		/** its value comes from less than its span */
		partial: [8, bool],
		/** its first step began before the bucket before it */
		gap: [9, bool],
		/** the NaN samples it passed over, with skipNan */
		skipped: [10, uint],
		/** a calendar's: the local date its span begins on, 2026-11-19 */
		date: [11, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.at !== undefined) {
				w.field(1)
				w.int(v.at)
				n++
			}
			if (v.value !== undefined) {
				w.field(2)
				w.float(v.value)
				n++
			}
			if (v.lower !== undefined) {
				w.field(3)
				w.float(v.lower)
				n++
			}
			if (v.upper !== undefined) {
				w.field(4)
				w.float(v.upper)
				n++
			}
			if (v.estimate !== undefined) {
				w.field(5)
				w.float(v.estimate)
				n++
			}
			if (v.samples !== undefined) {
				w.field(6)
				w.uint(v.samples)
				n++
			}
			if (v.resets !== undefined) {
				w.field(7)
				w.uint(v.resets)
				n++
			}
			if (v.partial !== undefined) {
				w.field(8)
				w.bool(v.partial)
				n++
			}
			if (v.gap !== undefined) {
				w.field(9)
				w.bool(v.gap)
				n++
			}
			if (v.skipped !== undefined) {
				w.field(10)
				w.uint(v.skipped)
				n++
			}
			if (v.date !== undefined) {
				w.field(11)
				w.str(v.date)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $at: number | undefined
			let $value: number | undefined
			let $lower: number | undefined
			let $upper: number | undefined
			let $estimate: number | undefined
			let $samples: number | undefined
			let $resets: number | undefined
			let $partial: boolean | undefined
			let $gap: boolean | undefined
			let $skipped: number | undefined
			let $date: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$at = r.int()
						break
					case 2:
						$value = r.float()
						break
					case 3:
						$lower = r.float()
						break
					case 4:
						$upper = r.float()
						break
					case 5:
						$estimate = r.float()
						break
					case 6:
						$samples = r.uint()
						break
					case 7:
						$resets = r.uint()
						break
					case 8:
						$partial = r.bool()
						break
					case 9:
						$gap = r.bool()
						break
					case 10:
						$skipped = r.uint()
						break
					case 11:
						$date = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				at: $at,
				value: $value,
				lower: $lower,
				upper: $upper,
				estimate: $estimate,
				samples: $samples,
				resets: $resets,
				partial: $partial,
				gap: $gap,
				skipped: $skipped,
				date: $date,
			}
		},
	},
)

/**
 * A group's buckets, or a part of them: a group longer than a body goes on
 * in the next part.
 */
export const MetricsGroup = message(
	'metrics.Group',
	{
		name: [1, str],
		labels: [2, names(str)],
		buckets: [3, list(MetricsBucket)],
		/** the next part goes on with this group; on a page's last, the next page's first */
		more: [4, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.labels !== undefined) {
				w.field(2)
				writeNames(w, v.labels, str.write)
				n++
			}
			if (v.buckets !== undefined) {
				w.field(3)
				w.array(v.buckets.length)
				for (const item0 of v.buckets) {
					MetricsBucket.write(w, item0)
				}
				n++
			}
			if (v.more !== undefined) {
				w.field(4)
				w.bool(v.more)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $labels: Record<string, string> | undefined
			let $buckets: Read<typeof MetricsBucket.fields>[] | undefined
			let $more: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$labels = readNames(r, str.read)
						break
					case 3: {
						const items0: Read<typeof MetricsBucket.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(MetricsBucket.read(r))
						}
						r.leave()
						$buckets = items0
						break
					}
					case 4:
						$more = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, labels: $labels, buckets: $buckets, more: $more }
		},
	},
)

export const MetricsAggregates = message(
	'metrics.Aggregates',
	{
		groups: [1, list(MetricsGroup)],
		/** on the last part of a page that has more, to a request that gave limit */
		next: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.groups !== undefined) {
				w.field(1)
				w.array(v.groups.length)
				for (const item0 of v.groups) {
					MetricsGroup.write(w, item0)
				}
				n++
			}
			if (v.next !== undefined) {
				w.field(2)
				w.str(v.next)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $groups: Read<typeof MetricsGroup.fields>[] | undefined
			let $next: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof MetricsGroup.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(MetricsGroup.read(r))
						}
						r.leave()
						$groups = items0
						break
					}
					case 2:
						$next = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { groups: $groups, next: $next }
		},
	},
)

/**
 * The newest window's aggregate against the median of the windows before it:
 * the same hours of each earlier day with sameHour, every window before
 * otherwise. The query gives its name and where, and no range; compare
 * takes no page, and compareGroups a page of groups with limit and after.
 */
export const MetricsCompareAsked = message(
	'metrics.CompareAsked',
	{
		query: [1, MetricsQuery],
		/** as an aggregate's */
		op: [2, str],
		window: [3, uint],
		/** how far back the windows compared with reach */
		against: [4, uint],
		sameHour: [5, bool],
		/** a timer's percentile compares its estimate */
		estimate: [6, bool],
		skipNan: [7, bool],
		/** compareGroups': the labels a group keeps, as an aggregate's */
		by: [8, list(str)],
		/** compareGroups': the labels a group leaves out */
		without: [9, list(str)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.query !== undefined) {
				w.field(1)
				MetricsQuery.write(w, v.query)
				n++
			}
			if (v.op !== undefined) {
				w.field(2)
				w.str(v.op)
				n++
			}
			if (v.window !== undefined) {
				w.field(3)
				w.uint(v.window)
				n++
			}
			if (v.against !== undefined) {
				w.field(4)
				w.uint(v.against)
				n++
			}
			if (v.sameHour !== undefined) {
				w.field(5)
				w.bool(v.sameHour)
				n++
			}
			if (v.estimate !== undefined) {
				w.field(6)
				w.bool(v.estimate)
				n++
			}
			if (v.skipNan !== undefined) {
				w.field(7)
				w.bool(v.skipNan)
				n++
			}
			if (v.by !== undefined) {
				w.field(8)
				w.array(v.by.length)
				for (const item0 of v.by) {
					w.str(item0)
				}
				n++
			}
			if (v.without !== undefined) {
				w.field(9)
				w.array(v.without.length)
				for (const item0 of v.without) {
					w.str(item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $query: Read<typeof MetricsQuery.fields> | undefined
			let $op: string | undefined
			let $window: number | undefined
			let $against: number | undefined
			let $sameHour: boolean | undefined
			let $estimate: boolean | undefined
			let $skipNan: boolean | undefined
			let $by: string[] | undefined
			let $without: string[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$query = MetricsQuery.read(r)
						break
					case 2:
						$op = r.str()
						break
					case 3:
						$window = r.uint()
						break
					case 4:
						$against = r.uint()
						break
					case 5:
						$sameHour = r.bool()
						break
					case 6:
						$estimate = r.bool()
						break
					case 7:
						$skipNan = r.bool()
						break
					case 8: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$by = items0
						break
					}
					case 9: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$without = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				query: $query,
				op: $op,
				window: $window,
				against: $against,
				sameHour: $sameHour,
				estimate: $estimate,
				skipNan: $skipNan,
				by: $by,
				without: $without,
			}
		},
	},
)

/**
 * What compare found; a value it could not give is none, never zero.
 */
export const MetricsCompared = message(
	'metrics.Compared',
	{
		/** none when the newest window holds no sample */
		value: [1, float],
		/** the median of the windows before that hold samples */
		usual: [2, float],
		/** value / usual; none when either is none or usual is 0 */
		ratio: [3, float],
		/** the newest window's */
		samples: [4, uint],
		/** the windows the usual stands on */
		windows: [5, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.value !== undefined) {
				w.field(1)
				w.float(v.value)
				n++
			}
			if (v.usual !== undefined) {
				w.field(2)
				w.float(v.usual)
				n++
			}
			if (v.ratio !== undefined) {
				w.field(3)
				w.float(v.ratio)
				n++
			}
			if (v.samples !== undefined) {
				w.field(4)
				w.uint(v.samples)
				n++
			}
			if (v.windows !== undefined) {
				w.field(5)
				w.uint(v.windows)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $value: number | undefined
			let $usual: number | undefined
			let $ratio: number | undefined
			let $samples: number | undefined
			let $windows: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$value = r.float()
						break
					case 2:
						$usual = r.float()
						break
					case 3:
						$ratio = r.float()
						break
					case 4:
						$samples = r.uint()
						break
					case 5:
						$windows = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { value: $value, usual: $usual, ratio: $ratio, samples: $samples, windows: $windows }
		},
	},
)

/**
 * What compareGroups found of one group: its name and the labels by kept,
 * and what compare finds of a group.
 */
export const MetricsComparedGroup = message(
	'metrics.ComparedGroup',
	{
		name: [1, str],
		labels: [2, names(str)],
		value: [3, float],
		usual: [4, float],
		ratio: [5, float],
		samples: [6, uint],
		windows: [7, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.labels !== undefined) {
				w.field(2)
				writeNames(w, v.labels, str.write)
				n++
			}
			if (v.value !== undefined) {
				w.field(3)
				w.float(v.value)
				n++
			}
			if (v.usual !== undefined) {
				w.field(4)
				w.float(v.usual)
				n++
			}
			if (v.ratio !== undefined) {
				w.field(5)
				w.float(v.ratio)
				n++
			}
			if (v.samples !== undefined) {
				w.field(6)
				w.uint(v.samples)
				n++
			}
			if (v.windows !== undefined) {
				w.field(7)
				w.uint(v.windows)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $labels: Record<string, string> | undefined
			let $value: number | undefined
			let $usual: number | undefined
			let $ratio: number | undefined
			let $samples: number | undefined
			let $windows: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$labels = readNames(r, str.read)
						break
					case 3:
						$value = r.float()
						break
					case 4:
						$usual = r.float()
						break
					case 5:
						$ratio = r.float()
						break
					case 6:
						$samples = r.uint()
						break
					case 7:
						$windows = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				labels: $labels,
				value: $value,
				usual: $usual,
				ratio: $ratio,
				samples: $samples,
				windows: $windows,
			}
		},
	},
)

/**
 * A page of compareGroups, or a part of it.
 */
export const MetricsComparedGroups = message(
	'metrics.ComparedGroups',
	{
		groups: [1, list(MetricsComparedGroup)],
		/** on the last part of a page that has more, to a request that gave limit */
		next: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.groups !== undefined) {
				w.field(1)
				w.array(v.groups.length)
				for (const item0 of v.groups) {
					MetricsComparedGroup.write(w, item0)
				}
				n++
			}
			if (v.next !== undefined) {
				w.field(2)
				w.str(v.next)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $groups: Read<typeof MetricsComparedGroup.fields>[] | undefined
			let $next: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof MetricsComparedGroup.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(MetricsComparedGroup.read(r))
						}
						r.leave()
						$groups = items0
						break
					}
					case 2:
						$next = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { groups: $groups, next: $next }
		},
	},
)

export const MetricsExceeds = message(
	'metrics.Exceeds',
	{
		/** store memory */
		limit: [1, str],
		wanted: [2, uint],
		bound: [3, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.limit !== undefined) {
				w.field(1)
				w.str(v.limit)
				n++
			}
			if (v.wanted !== undefined) {
				w.field(2)
				w.uint(v.wanted)
				n++
			}
			if (v.bound !== undefined) {
				w.field(3)
				w.uint(v.bound)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $limit: string | undefined
			let $wanted: number | undefined
			let $bound: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$limit = r.str()
						break
					case 2:
						$wanted = r.uint()
						break
					case 3:
						$bound = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { limit: $limit, wanted: $wanted, bound: $bound }
		},
	},
)

/**
 * A series to write, its samples as two columns.
 */
export const MetricsNewSeries = message(
	'metrics.NewSeries',
	{
		name: [1, str],
		/** gauge, counter or histogram */
		kind: [2, str],
		labels: [3, names(str)],
		/** an int64 a sample */
		times: [4, bin],
		/** a float64 a sample */
		values: [5, bin],
		/** how long the name's samples stay: its own, kept in the file */
		keep: [6, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.kind !== undefined) {
				w.field(2)
				w.str(v.kind)
				n++
			}
			if (v.labels !== undefined) {
				w.field(3)
				writeNames(w, v.labels, str.write)
				n++
			}
			if (v.times !== undefined) {
				w.field(4)
				w.bin(v.times)
				n++
			}
			if (v.values !== undefined) {
				w.field(5)
				w.bin(v.values)
				n++
			}
			if (v.keep !== undefined) {
				w.field(6)
				w.uint(v.keep)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $kind: string | undefined
			let $labels: Record<string, string> | undefined
			let $times: Uint8Array | undefined
			let $values: Uint8Array | undefined
			let $keep: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$kind = r.str()
						break
					case 3:
						$labels = readNames(r, str.read)
						break
					case 4:
						$times = r.bytes()
						break
					case 5:
						$values = r.bytes()
						break
					case 6:
						$keep = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				kind: $kind,
				labels: $labels,
				times: $times,
				values: $values,
				keep: $keep,
			}
		},
	},
)

/**
 * Series to write, every one or none.
 */
export const MetricsIngest = message(
	'metrics.Ingest',
	{
		series: [1, list(MetricsNewSeries)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.series !== undefined) {
				w.field(1)
				w.array(v.series.length)
				for (const item0 of v.series) {
					MetricsNewSeries.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $series: Read<typeof MetricsNewSeries.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof MetricsNewSeries.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(MetricsNewSeries.read(r))
						}
						r.leave()
						$series = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { series: $series }
		},
	},
)

/**
 * A gauge's samples of from to to, packed or not, replaced by the series'
 * own: a time given takes its value, a time not there before is added, and a
 * time the series does not give goes.
 */
export const MetricsReplace = message(
	'metrics.Replace',
	{
		series: [1, MetricsNewSeries],
		from: [2, int],
		/** excluded */
		to: [3, int],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.series !== undefined) {
				w.field(1)
				MetricsNewSeries.write(w, v.series)
				n++
			}
			if (v.from !== undefined) {
				w.field(2)
				w.int(v.from)
				n++
			}
			if (v.to !== undefined) {
				w.field(3)
				w.int(v.to)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $series: Read<typeof MetricsNewSeries.fields> | undefined
			let $from: number | undefined
			let $to: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$series = MetricsNewSeries.read(r)
						break
					case 2:
						$from = r.int()
						break
					case 3:
						$to = r.int()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { series: $series, from: $from, to: $to }
		},
	},
)

/**
 * A text an exporter serves, in Prometheus' format or OpenMetrics', whose
 * series the store writes every one or none, each with labels beside its own.
 */
export const MetricsExposition = message(
	'metrics.Exposition',
	{
		/** UTF-8, read a line at a time, so that an error names its line */
		text: [1, bin],
		labels: [2, names(str)],
		/** of a sample the text gives no time; now unless given */
		at: [3, int],
		/** how long each name of the text keeps its samples */
		keep: [4, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.text !== undefined) {
				w.field(1)
				w.bin(v.text)
				n++
			}
			if (v.labels !== undefined) {
				w.field(2)
				writeNames(w, v.labels, str.write)
				n++
			}
			if (v.at !== undefined) {
				w.field(3)
				w.int(v.at)
				n++
			}
			if (v.keep !== undefined) {
				w.field(4)
				w.uint(v.keep)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $text: Uint8Array | undefined
			let $labels: Record<string, string> | undefined
			let $at: number | undefined
			let $keep: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$text = r.bytes()
						break
					case 2:
						$labels = readNames(r, str.read)
						break
					case 3:
						$at = r.int()
						break
					case 4:
						$keep = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { text: $text, labels: $labels, at: $at, keep: $keep }
		},
	},
)

/**
 * A text past what one message holds: what metrics.Exposition carries but
 * the text, whose bytes follow as the client's DATA, a metrics.Piece each.
 */
export const MetricsUpload = message(
	'metrics.Upload',
	{
		/** the text's bytes, 32 MiB at most: pieces that come to more or fewer are refused */
		size: [1, uint],
		labels: [2, names(str)],
		at: [3, int],
		keep: [4, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.size !== undefined) {
				w.field(1)
				w.uint(v.size)
				n++
			}
			if (v.labels !== undefined) {
				w.field(2)
				writeNames(w, v.labels, str.write)
				n++
			}
			if (v.at !== undefined) {
				w.field(3)
				w.int(v.at)
				n++
			}
			if (v.keep !== undefined) {
				w.field(4)
				w.uint(v.keep)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $size: number | undefined
			let $labels: Record<string, string> | undefined
			let $at: number | undefined
			let $keep: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$size = r.uint()
						break
					case 2:
						$labels = readNames(r, str.read)
						break
					case 3:
						$at = r.int()
						break
					case 4:
						$keep = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { size: $size, labels: $labels, at: $at, keep: $keep }
		},
	},
)

/**
 * An ingest past what one message holds: the bytes of its metrics.Ingest,
 * whose pieces follow as the client's DATA, a metrics.Piece each.
 */
export const MetricsIngestUpload = message(
	'metrics.IngestUpload',
	{
		/** the bytes of its metrics.Ingest, 32 MiB at most: pieces that come to more or fewer are refused */
		size: [1, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.size !== undefined) {
				w.field(1)
				w.uint(v.size)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $size: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$size = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { size: $size }
		},
	},
)

/**
 * A piece of an uploaded text, cut anywhere.
 */
export const MetricsPiece = message(
	'metrics.Piece',
	{
		bytes: [1, bin],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.bytes !== undefined) {
				w.field(1)
				w.bin(v.bytes)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $bytes: Uint8Array | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$bytes = r.bytes()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { bytes: $bytes }
		},
	},
)

/**
 * A page of names, of a name's labels or of a label's values.
 */
export const MetricsPageAsked = message(
	'metrics.PageAsked',
	{
		/** the name whose labels, or whose label's values, it lists */
		name: [1, str],
		/** the label whose values it lists */
		label: [2, str],
		prefix: [3, str],
		/** a page's next */
		after: [4, str],
		/** 1000 unless given, 10,000 at most */
		limit: [5, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.label !== undefined) {
				w.field(2)
				w.str(v.label)
				n++
			}
			if (v.prefix !== undefined) {
				w.field(3)
				w.str(v.prefix)
				n++
			}
			if (v.after !== undefined) {
				w.field(4)
				w.str(v.after)
				n++
			}
			if (v.limit !== undefined) {
				w.field(5)
				w.uint(v.limit)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $label: string | undefined
			let $prefix: string | undefined
			let $after: string | undefined
			let $limit: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$label = r.str()
						break
					case 3:
						$prefix = r.str()
						break
					case 4:
						$after = r.str()
						break
					case 5:
						$limit = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, label: $label, prefix: $prefix, after: $after, limit: $limit }
		},
	},
)

/**
 * A name the store holds samples of.
 */
export const MetricsName = message(
	'metrics.Name',
	{
		name: [1, str],
		kind: [2, str],
		seriesCount: [3, uint],
		unit: [4, str],
		help: [5, str],
		keep: [6, uint],
		/** its oldest sample, or where its keep begins while it holds older */
		retainedFrom: [7, int],
		newest: [8, int],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.kind !== undefined) {
				w.field(2)
				w.str(v.kind)
				n++
			}
			if (v.seriesCount !== undefined) {
				w.field(3)
				w.uint(v.seriesCount)
				n++
			}
			if (v.unit !== undefined) {
				w.field(4)
				w.str(v.unit)
				n++
			}
			if (v.help !== undefined) {
				w.field(5)
				w.str(v.help)
				n++
			}
			if (v.keep !== undefined) {
				w.field(6)
				w.uint(v.keep)
				n++
			}
			if (v.retainedFrom !== undefined) {
				w.field(7)
				w.int(v.retainedFrom)
				n++
			}
			if (v.newest !== undefined) {
				w.field(8)
				w.int(v.newest)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $kind: string | undefined
			let $seriesCount: number | undefined
			let $unit: string | undefined
			let $help: string | undefined
			let $keep: number | undefined
			let $retainedFrom: number | undefined
			let $newest: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$kind = r.str()
						break
					case 3:
						$seriesCount = r.uint()
						break
					case 4:
						$unit = r.str()
						break
					case 5:
						$help = r.str()
						break
					case 6:
						$keep = r.uint()
						break
					case 7:
						$retainedFrom = r.int()
						break
					case 8:
						$newest = r.int()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				kind: $kind,
				seriesCount: $seriesCount,
				unit: $unit,
				help: $help,
				keep: $keep,
				retainedFrom: $retainedFrom,
				newest: $newest,
			}
		},
	},
)

export const MetricsNamePage = message(
	'metrics.NamePage',
	{
		names: [1, list(MetricsName)],
		/** the page after it; the last page has none */
		next: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.names !== undefined) {
				w.field(1)
				w.array(v.names.length)
				for (const item0 of v.names) {
					MetricsName.write(w, item0)
				}
				n++
			}
			if (v.next !== undefined) {
				w.field(2)
				w.str(v.next)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $names: Read<typeof MetricsName.fields>[] | undefined
			let $next: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof MetricsName.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(MetricsName.read(r))
						}
						r.leave()
						$names = items0
						break
					}
					case 2:
						$next = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { names: $names, next: $next }
		},
	},
)

/**
 * A page of a name's labels, or of a label's values.
 */
export const MetricsTextPage = message(
	'metrics.TextPage',
	{
		texts: [1, list(str)],
		next: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.texts !== undefined) {
				w.field(1)
				w.array(v.texts.length)
				for (const item0 of v.texts) {
					w.str(item0)
				}
				n++
			}
			if (v.next !== undefined) {
				w.field(2)
				w.str(v.next)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $texts: string[] | undefined
			let $next: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$texts = items0
						break
					}
					case 2:
						$next = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { texts: $texts, next: $next }
		},
	},
)

/**
 * A name's unit and help; empty ones remove them.
 */
export const MetricsDescription = message(
	'metrics.Description',
	{
		name: [1, str],
		unit: [2, str],
		help: [3, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.unit !== undefined) {
				w.field(2)
				w.str(v.unit)
				n++
			}
			if (v.help !== undefined) {
				w.field(3)
				w.str(v.help)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $unit: string | undefined
			let $help: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$unit = r.str()
						break
					case 3:
						$help = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, unit: $unit, help: $help }
		},
	},
)

export const MetricsNameAsked = message(
	'metrics.NameAsked',
	{
		name: [1, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name }
		},
	},
)

/**
 * One series, by exactly its name and labels.
 */
export const MetricsSeriesNamed = message(
	'metrics.SeriesNamed',
	{
		name: [1, str],
		labels: [2, names(str)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.labels !== undefined) {
				w.field(2)
				writeNames(w, v.labels, str.write)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $labels: Record<string, string> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$labels = readNames(r, str.read)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, labels: $labels }
		},
	},
)

export const MetricsDeleted = message(
	'metrics.Deleted',
	{
		found: [1, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.found !== undefined) {
				w.field(1)
				w.bool(v.found)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $found: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$found = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { found: $found }
		},
	},
)

/**
 * A series whose bytes no longer read, and what broke.
 */
export const MetricsDamage = message(
	'metrics.Damage',
	{
		name: [1, str],
		labels: [2, names(str)],
		error: [3, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.labels !== undefined) {
				w.field(2)
				writeNames(w, v.labels, str.write)
				n++
			}
			if (v.error !== undefined) {
				w.field(3)
				w.str(v.error)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $labels: Record<string, string> | undefined
			let $error: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$labels = readNames(r, str.read)
						break
					case 3:
						$error = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, labels: $labels, error: $error }
		},
	},
)

export const MetricsDamages = message(
	'metrics.Damages',
	{
		damages: [1, list(MetricsDamage)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.damages !== undefined) {
				w.field(1)
				w.array(v.damages.length)
				for (const item0 of v.damages) {
					MetricsDamage.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $damages: Read<typeof MetricsDamage.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof MetricsDamage.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(MetricsDamage.read(r))
						}
						r.leave()
						$damages = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { damages: $damages }
		},
	},
)

/**
 * An SDK's instruments' stream: its session, sixteen random bytes drawn when
 * it opened the store, and the last batch the store answered it, 0 for none.
 */
export const MetricsSession = message(
	'metrics.Session',
	{
		id: [1, bin],
		after: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.id !== undefined) {
				w.field(1)
				w.bin(v.id)
				n++
			}
			if (v.after !== undefined) {
				w.field(2)
				w.uint(v.after)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $id: Uint8Array | undefined
			let $after: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$id = r.bytes()
						break
					case 2:
						$after = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { id: $id, after: $after }
		},
	},
)

/**
 * An instrument a batch counts into, by a number the stream gives it.
 */
export const MetricsInstrument = message(
	'metrics.Instrument',
	{
		number: [1, uint],
		name: [2, str],
		/** counter, gauge, timer or histogram */
		form: [3, str],
		unit: [4, str],
		help: [5, str],
		keep: [6, uint],
		/** a timer's or a histogram's upper bounds, ascending */
		bounds: [7, list(float)],
		/** a timer's spread on the store's grid */
		exponential: [8, bool],
		/** the sets of labels it holds at once, 1 to 2000, 2000 unless given */
		maxSeries: [9, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.number !== undefined) {
				w.field(1)
				w.uint(v.number)
				n++
			}
			if (v.name !== undefined) {
				w.field(2)
				w.str(v.name)
				n++
			}
			if (v.form !== undefined) {
				w.field(3)
				w.str(v.form)
				n++
			}
			if (v.unit !== undefined) {
				w.field(4)
				w.str(v.unit)
				n++
			}
			if (v.help !== undefined) {
				w.field(5)
				w.str(v.help)
				n++
			}
			if (v.keep !== undefined) {
				w.field(6)
				w.uint(v.keep)
				n++
			}
			if (v.bounds !== undefined) {
				w.field(7)
				w.array(v.bounds.length)
				for (const item0 of v.bounds) {
					w.float(item0)
				}
				n++
			}
			if (v.exponential !== undefined) {
				w.field(8)
				w.bool(v.exponential)
				n++
			}
			if (v.maxSeries !== undefined) {
				w.field(9)
				w.uint(v.maxSeries)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $number: number | undefined
			let $name: string | undefined
			let $form: string | undefined
			let $unit: string | undefined
			let $help: string | undefined
			let $keep: number | undefined
			let $bounds: number[] | undefined
			let $exponential: boolean | undefined
			let $maxSeries: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$number = r.uint()
						break
					case 2:
						$name = r.str()
						break
					case 3:
						$form = r.str()
						break
					case 4:
						$unit = r.str()
						break
					case 5:
						$help = r.str()
						break
					case 6:
						$keep = r.uint()
						break
					case 7: {
						const items0: number[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.float())
						}
						r.leave()
						$bounds = items0
						break
					}
					case 8:
						$exponential = r.bool()
						break
					case 9:
						$maxSeries = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				number: $number,
				name: $name,
				form: $form,
				unit: $unit,
				help: $help,
				keep: $keep,
				bounds: $bounds,
				exponential: $exponential,
				maxSeries: $maxSeries,
			}
		},
	},
)

/**
 * A set of labels of an instrument, by a number the stream gives it, or its
 * series of __overflow, where a client counts past the sets it holds.
 */
export const MetricsSet = message(
	'metrics.Set',
	{
		number: [1, uint],
		instrument: [2, uint],
		labels: [3, names(str)],
		overflow: [4, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.number !== undefined) {
				w.field(1)
				w.uint(v.number)
				n++
			}
			if (v.instrument !== undefined) {
				w.field(2)
				w.uint(v.instrument)
				n++
			}
			if (v.labels !== undefined) {
				w.field(3)
				writeNames(w, v.labels, str.write)
				n++
			}
			if (v.overflow !== undefined) {
				w.field(4)
				w.bool(v.overflow)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $number: number | undefined
			let $instrument: number | undefined
			let $labels: Record<string, string> | undefined
			let $overflow: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$number = r.uint()
						break
					case 2:
						$instrument = r.uint()
						break
					case 3:
						$labels = readNames(r, str.read)
						break
					case 4:
						$overflow = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { number: $number, instrument: $instrument, labels: $labels, overflow: $overflow }
		},
	},
)

/**
 * What a set of labels changed since the batch before: a counter's sum to
 * add, a gauge's value, or what a timer or a histogram measured.
 */
export const MetricsChange = message(
	'metrics.Change',
	{
		set: [1, uint],
		add: [2, float],
		value: [3, float],
		count: [4, uint],
		sum: [5, float],
		longest: [6, float],
		/** each bound's own count, +Inf last */
		buckets: [7, list(uint)],
		/** each interval of the grid's count, by its label: 3:13, zero */
		bins: [8, names(uint)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.set !== undefined) {
				w.field(1)
				w.uint(v.set)
				n++
			}
			if (v.add !== undefined) {
				w.field(2)
				w.float(v.add)
				n++
			}
			if (v.value !== undefined) {
				w.field(3)
				w.float(v.value)
				n++
			}
			if (v.count !== undefined) {
				w.field(4)
				w.uint(v.count)
				n++
			}
			if (v.sum !== undefined) {
				w.field(5)
				w.float(v.sum)
				n++
			}
			if (v.longest !== undefined) {
				w.field(6)
				w.float(v.longest)
				n++
			}
			if (v.buckets !== undefined) {
				w.field(7)
				w.array(v.buckets.length)
				for (const item0 of v.buckets) {
					w.uint(item0)
				}
				n++
			}
			if (v.bins !== undefined) {
				w.field(8)
				writeNames(w, v.bins, uint.write)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $set: number | undefined
			let $add: number | undefined
			let $value: number | undefined
			let $count: number | undefined
			let $sum: number | undefined
			let $longest: number | undefined
			let $buckets: number[] | undefined
			let $bins: Record<string, number> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$set = r.uint()
						break
					case 2:
						$add = r.float()
						break
					case 3:
						$value = r.float()
						break
					case 4:
						$count = r.uint()
						break
					case 5:
						$sum = r.float()
						break
					case 6:
						$longest = r.float()
						break
					case 7: {
						const items0: number[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.uint())
						}
						r.leave()
						$buckets = items0
						break
					}
					case 8:
						$bins = readNames(r, uint.read)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				set: $set,
				add: $add,
				value: $value,
				count: $count,
				sum: $sum,
				longest: $longest,
				buckets: $buckets,
				bins: $bins,
			}
		},
	},
)

/**
 * A batch of an SDK's changes, numbered from 1 in its session, with the
 * instruments and the sets of labels it names that the stream has not
 * declared yet.
 */
export const MetricsBatch = message(
	'metrics.Batch',
	{
		number: [1, uint],
		instruments: [2, list(MetricsInstrument)],
		sets: [3, list(MetricsSet)],
		changes: [4, list(MetricsChange)],
		/** the store writes its totals before it answers */
		flush: [5, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.number !== undefined) {
				w.field(1)
				w.uint(v.number)
				n++
			}
			if (v.instruments !== undefined) {
				w.field(2)
				w.array(v.instruments.length)
				for (const item0 of v.instruments) {
					MetricsInstrument.write(w, item0)
				}
				n++
			}
			if (v.sets !== undefined) {
				w.field(3)
				w.array(v.sets.length)
				for (const item0 of v.sets) {
					MetricsSet.write(w, item0)
				}
				n++
			}
			if (v.changes !== undefined) {
				w.field(4)
				w.array(v.changes.length)
				for (const item0 of v.changes) {
					MetricsChange.write(w, item0)
				}
				n++
			}
			if (v.flush !== undefined) {
				w.field(5)
				w.bool(v.flush)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $number: number | undefined
			let $instruments: Read<typeof MetricsInstrument.fields>[] | undefined
			let $sets: Read<typeof MetricsSet.fields>[] | undefined
			let $changes: Read<typeof MetricsChange.fields>[] | undefined
			let $flush: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$number = r.uint()
						break
					case 2: {
						const items0: Read<typeof MetricsInstrument.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(MetricsInstrument.read(r))
						}
						r.leave()
						$instruments = items0
						break
					}
					case 3: {
						const items0: Read<typeof MetricsSet.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(MetricsSet.read(r))
						}
						r.leave()
						$sets = items0
						break
					}
					case 4: {
						const items0: Read<typeof MetricsChange.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(MetricsChange.read(r))
						}
						r.leave()
						$changes = items0
						break
					}
					case 5:
						$flush = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				number: $number,
				instruments: $instruments,
				sets: $sets,
				changes: $changes,
				flush: $flush,
			}
		},
	},
)

/**
 * An instrument the store refused, by the stream's number for it.
 */
export const MetricsRefused = message(
	'metrics.Refused',
	{
		instrument: [1, uint],
		error: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.instrument !== undefined) {
				w.field(1)
				w.uint(v.instrument)
				n++
			}
			if (v.error !== undefined) {
				w.field(2)
				w.str(v.error)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $instrument: number | undefined
			let $error: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$instrument = r.uint()
						break
					case 2:
						$error = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { instrument: $instrument, error: $error }
		},
	},
)

/**
 * The store's answer: the last batch of the session it applied, and whether
 * it knew the session; the stream's RESPONSE says it first.
 */
export const MetricsAck = message(
	'metrics.Ack',
	{
		applied: [1, uint],
		known: [2, bool],
		refused: [3, list(MetricsRefused)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.applied !== undefined) {
				w.field(1)
				w.uint(v.applied)
				n++
			}
			if (v.known !== undefined) {
				w.field(2)
				w.bool(v.known)
				n++
			}
			if (v.refused !== undefined) {
				w.field(3)
				w.array(v.refused.length)
				for (const item0 of v.refused) {
					MetricsRefused.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $applied: number | undefined
			let $known: boolean | undefined
			let $refused: Read<typeof MetricsRefused.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$applied = r.uint()
						break
					case 2:
						$known = r.bool()
						break
					case 3: {
						const items0: Read<typeof MetricsRefused.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(MetricsRefused.read(r))
						}
						r.leave()
						$refused = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { applied: $applied, known: $known, refused: $refused }
		},
	},
)

/**
 * Opens a stream of events by name, made with its first event. Opened
 * through a database, the stream is records.db's all the same, and its
 * appends inside the database's transactions and batches are kept in the
 * database's file until they commit, then written to the stream before the
 * transaction or the batch answers.
 */
export const RecordsOpen = message(
	'records.Open',
	{
		/** [a-z0-9][a-z0-9_-]{0,63} */
		stream: [1, str],
		/** how long it keeps its events: its own, kept in the file */
		keep: [2, uint],
		/** a database's handle: its appends join its transactions and batches; none when absent */
		database: [3, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.stream !== undefined) {
				w.field(1)
				w.str(v.stream)
				n++
			}
			if (v.keep !== undefined) {
				w.field(2)
				w.uint(v.keep)
				n++
			}
			if (v.database !== undefined) {
				w.field(3)
				w.uint(v.database)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $stream: string | undefined
			let $keep: number | undefined
			let $database: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$stream = r.str()
						break
					case 2:
						$keep = r.uint()
						break
					case 3:
						$database = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { stream: $stream, keep: $keep, database: $database }
		},
	},
)

/**
 * An event to write.
 */
export const RecordsNewEvent = message(
	'records.NewEvent',
	{
		name: [1, str],
		/** the store's clock's now unless given */
		at: [2, int64],
		/** -4 debug, 0 info, 4 warn, 8 error, between them as slog counts */
		level: [3, int],
		message: [4, str],
		/** an object */
		fields: [5, str],
		/** an object */
		context: [6, str],
		/** 16 bytes */
		traceId: [7, bin],
		/** 8 bytes */
		spanId: [8, bin],
		/** 1 to 128 bytes: an event of an id its stream holds is written as nothing */
		id: [9, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.at !== undefined) {
				w.field(2)
				w.int(v.at)
				n++
			}
			if (v.level !== undefined) {
				w.field(3)
				w.int(v.level)
				n++
			}
			if (v.message !== undefined) {
				w.field(4)
				w.str(v.message)
				n++
			}
			if (v.fields !== undefined) {
				w.field(5)
				w.str(v.fields)
				n++
			}
			if (v.context !== undefined) {
				w.field(6)
				w.str(v.context)
				n++
			}
			if (v.traceId !== undefined) {
				w.field(7)
				w.bin(v.traceId)
				n++
			}
			if (v.spanId !== undefined) {
				w.field(8)
				w.bin(v.spanId)
				n++
			}
			if (v.id !== undefined) {
				w.field(9)
				w.str(v.id)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $at: bigint | undefined
			let $level: number | undefined
			let $message: string | undefined
			let $fields: string | undefined
			let $context: string | undefined
			let $traceId: Uint8Array | undefined
			let $spanId: Uint8Array | undefined
			let $id: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$at = r.int64()
						break
					case 3:
						$level = r.int()
						break
					case 4:
						$message = r.str()
						break
					case 5:
						$fields = r.str()
						break
					case 6:
						$context = r.str()
						break
					case 7:
						$traceId = r.bytes()
						break
					case 8:
						$spanId = r.bytes()
						break
					case 9:
						$id = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				at: $at,
				level: $level,
				message: $message,
				fields: $fields,
				context: $context,
				traceId: $traceId,
				spanId: $spanId,
				id: $id,
			}
		},
	},
)

/**
 * Events to write to a stream, all of them or none.
 */
export const RecordsAppend = message(
	'records.Append',
	{
		handle: [1, uint],
		events: [2, list(RecordsNewEvent)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.events !== undefined) {
				w.field(2)
				w.array(v.events.length)
				for (const item0 of v.events) {
					RecordsNewEvent.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $events: Read<typeof RecordsNewEvent.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: Read<typeof RecordsNewEvent.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsNewEvent.read(r))
						}
						r.leave()
						$events = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, events: $events }
		},
	},
)

/**
 * What an append wrote: none of an event whose id its stream held, or an
 * earlier event of the append held.
 */
export const RecordsAppended = message(
	'records.Appended',
	{
		/** the events written as nothing */
		held: [1, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.held !== undefined) {
				w.field(1)
				w.uint(v.held)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $held: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$held = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { held: $held }
		},
	},
)

/**
 * An event as a read gives it.
 */
export const RecordsEvent = message(
	'records.Event',
	{
		at: [1, int64],
		stream: [2, str],
		name: [3, str],
		level: [4, int],
		message: [5, str],
		/** an object; none when it has no field */
		fields: [6, str],
		context: [7, str],
		traceId: [8, bin],
		spanId: [9, bin],
		id: [10, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.at !== undefined) {
				w.field(1)
				w.int(v.at)
				n++
			}
			if (v.stream !== undefined) {
				w.field(2)
				w.str(v.stream)
				n++
			}
			if (v.name !== undefined) {
				w.field(3)
				w.str(v.name)
				n++
			}
			if (v.level !== undefined) {
				w.field(4)
				w.int(v.level)
				n++
			}
			if (v.message !== undefined) {
				w.field(5)
				w.str(v.message)
				n++
			}
			if (v.fields !== undefined) {
				w.field(6)
				w.str(v.fields)
				n++
			}
			if (v.context !== undefined) {
				w.field(7)
				w.str(v.context)
				n++
			}
			if (v.traceId !== undefined) {
				w.field(8)
				w.bin(v.traceId)
				n++
			}
			if (v.spanId !== undefined) {
				w.field(9)
				w.bin(v.spanId)
				n++
			}
			if (v.id !== undefined) {
				w.field(10)
				w.str(v.id)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $at: bigint | undefined
			let $stream: string | undefined
			let $name: string | undefined
			let $level: number | undefined
			let $message: string | undefined
			let $fields: string | undefined
			let $context: string | undefined
			let $traceId: Uint8Array | undefined
			let $spanId: Uint8Array | undefined
			let $id: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$at = r.int64()
						break
					case 2:
						$stream = r.str()
						break
					case 3:
						$name = r.str()
						break
					case 4:
						$level = r.int()
						break
					case 5:
						$message = r.str()
						break
					case 6:
						$fields = r.str()
						break
					case 7:
						$context = r.str()
						break
					case 8:
						$traceId = r.bytes()
						break
					case 9:
						$spanId = r.bytes()
						break
					case 10:
						$id = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				at: $at,
				stream: $stream,
				name: $name,
				level: $level,
				message: $message,
				fields: $fields,
				context: $context,
				traceId: $traceId,
				spanId: $spanId,
				id: $id,
			}
		},
	},
)

/**
 * What a key's value must be: one of values, each the JSON it is written
 * as; none of them with not, the key absent too; or a text that starts with
 * prefix. A statement of the query's, by its place, stands for the values
 * its one column gives, read once as the read starts.
 */
export const RecordsCondition = message(
	'records.Condition',
	{
		values: [1, list(str)],
		not: [2, bool],
		prefix: [3, str],
		/** in place of values: its place among the query's statements */
		statement: [4, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.values !== undefined) {
				w.field(1)
				w.array(v.values.length)
				for (const item0 of v.values) {
					w.str(item0)
				}
				n++
			}
			if (v.not !== undefined) {
				w.field(2)
				w.bool(v.not)
				n++
			}
			if (v.prefix !== undefined) {
				w.field(3)
				w.str(v.prefix)
				n++
			}
			if (v.statement !== undefined) {
				w.field(4)
				w.uint(v.statement)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $values: string[] | undefined
			let $not: boolean | undefined
			let $prefix: string | undefined
			let $statement: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$values = items0
						break
					}
					case 2:
						$not = r.bool()
						break
					case 3:
						$prefix = r.str()
						break
					case 4:
						$statement = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { values: $values, not: $not, prefix: $prefix, statement: $statement }
		},
	},
)

/**
 * A statement of a database this connection opened, whose one column gives
 * the values a condition keeps to, as sql.Statement's text and values.
 */
export const RecordsStatement = message(
	'records.Statement',
	{
		/** a database's handle */
		database: [1, uint],
		text: [2, str],
		values: [3, list(sqlValue)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.database !== undefined) {
				w.field(1)
				w.uint(v.database)
				n++
			}
			if (v.text !== undefined) {
				w.field(2)
				w.str(v.text)
				n++
			}
			if (v.values !== undefined) {
				w.field(3)
				w.array(v.values.length)
				for (const item0 of v.values) {
					sqlValue.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $database: number | undefined
			let $text: string | undefined
			let $values: (SqlValue | boolean)[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$database = r.uint()
						break
					case 2:
						$text = r.str()
						break
					case 3: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$values = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { database: $database, text: $text, values: $values }
		},
	},
)

/**
 * What a read finds: each condition given holds. A key of where is found
 * by its value itself, as a client older than conditions meant it; a key of
 * conditions by its condition, and a key is in one of them at most.
 */
export const RecordsQuery = message(
	'records.Query',
	{
		/** the stream opened as it; every stream without one */
		handle: [1, uint],
		/** the span before now; or from and to */
		since: [2, uint],
		from: [3, int64],
		to: [4, int64],
		streams: [5, list(str)],
		names: [6, list(str)],
		minLevel: [7, int],
		traceId: [8, bin],
		/** each key with this value itself, in fields or in context */
		where: [9, names(str)],
		search: [10, str],
		newest: [11, bool],
		/** a page's events, top's values, fieldNames' keys */
		limit: [12, uint],
		/** a page's next */
		after: [13, str],
		conditions: [14, names(RecordsCondition)],
		/** what a condition's statement names, by its place */
		statements: [15, list(RecordsStatement)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.since !== undefined) {
				w.field(2)
				w.uint(v.since)
				n++
			}
			if (v.from !== undefined) {
				w.field(3)
				w.int(v.from)
				n++
			}
			if (v.to !== undefined) {
				w.field(4)
				w.int(v.to)
				n++
			}
			if (v.streams !== undefined) {
				w.field(5)
				w.array(v.streams.length)
				for (const item0 of v.streams) {
					w.str(item0)
				}
				n++
			}
			if (v.names !== undefined) {
				w.field(6)
				w.array(v.names.length)
				for (const item0 of v.names) {
					w.str(item0)
				}
				n++
			}
			if (v.minLevel !== undefined) {
				w.field(7)
				w.int(v.minLevel)
				n++
			}
			if (v.traceId !== undefined) {
				w.field(8)
				w.bin(v.traceId)
				n++
			}
			if (v.where !== undefined) {
				w.field(9)
				writeNames(w, v.where, str.write)
				n++
			}
			if (v.search !== undefined) {
				w.field(10)
				w.str(v.search)
				n++
			}
			if (v.newest !== undefined) {
				w.field(11)
				w.bool(v.newest)
				n++
			}
			if (v.limit !== undefined) {
				w.field(12)
				w.uint(v.limit)
				n++
			}
			if (v.after !== undefined) {
				w.field(13)
				w.str(v.after)
				n++
			}
			if (v.conditions !== undefined) {
				w.field(14)
				writeNames(w, v.conditions, RecordsCondition.write)
				n++
			}
			if (v.statements !== undefined) {
				w.field(15)
				w.array(v.statements.length)
				for (const item0 of v.statements) {
					RecordsStatement.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $since: number | undefined
			let $from: bigint | undefined
			let $to: bigint | undefined
			let $streams: string[] | undefined
			let $names: string[] | undefined
			let $minLevel: number | undefined
			let $traceId: Uint8Array | undefined
			let $where: Record<string, string> | undefined
			let $search: string | undefined
			let $newest: boolean | undefined
			let $limit: number | undefined
			let $after: string | undefined
			let $conditions: Record<string, Read<typeof RecordsCondition.fields>> | undefined
			let $statements: Read<typeof RecordsStatement.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$since = r.uint()
						break
					case 3:
						$from = r.int64()
						break
					case 4:
						$to = r.int64()
						break
					case 5: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$streams = items0
						break
					}
					case 6: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$names = items0
						break
					}
					case 7:
						$minLevel = r.int()
						break
					case 8:
						$traceId = r.bytes()
						break
					case 9:
						$where = readNames(r, str.read)
						break
					case 10:
						$search = r.str()
						break
					case 11:
						$newest = r.bool()
						break
					case 12:
						$limit = r.uint()
						break
					case 13:
						$after = r.str()
						break
					case 14:
						$conditions = readNames(r, RecordsCondition.read)
						break
					case 15: {
						const items0: Read<typeof RecordsStatement.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsStatement.read(r))
						}
						r.leave()
						$statements = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				handle: $handle,
				since: $since,
				from: $from,
				to: $to,
				streams: $streams,
				names: $names,
				minLevel: $minLevel,
				traceId: $traceId,
				where: $where,
				search: $search,
				newest: $newest,
				limit: $limit,
				after: $after,
				conditions: $conditions,
				statements: $statements,
			}
		},
	},
)

export const RecordsPage = message(
	'records.Page',
	{
		events: [1, list(RecordsEvent)],
		/** the page after it; the last page has none */
		next: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.events !== undefined) {
				w.field(1)
				w.array(v.events.length)
				for (const item0 of v.events) {
					RecordsEvent.write(w, item0)
				}
				n++
			}
			if (v.next !== undefined) {
				w.field(2)
				w.str(v.next)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $events: Read<typeof RecordsEvent.fields>[] | undefined
			let $next: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof RecordsEvent.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsEvent.read(r))
						}
						r.leave()
						$events = items0
						break
					}
					case 2:
						$next = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { events: $events, next: $next }
		},
	},
)

/**
 * The events a count found, or a delete deleted: a delete takes a query
 * with a where and no search, newest, limit or after.
 */
export const RecordsCount = message(
	'records.Count',
	{
		count: [1, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.count !== undefined) {
				w.field(1)
				w.uint(v.count)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $count: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$count = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { count: $count }
		},
	},
)

/**
 * A key's most frequent values among what a query finds.
 */
export const RecordsTopAsked = message(
	'records.TopAsked',
	{
		query: [1, RecordsQuery],
		/** a field's or a context's, or stream, name, level or message */
		key: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.query !== undefined) {
				w.field(1)
				RecordsQuery.write(w, v.query)
				n++
			}
			if (v.key !== undefined) {
				w.field(2)
				w.str(v.key)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $query: Read<typeof RecordsQuery.fields> | undefined
			let $key: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$query = RecordsQuery.read(r)
						break
					case 2:
						$key = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { query: $query, key: $key }
		},
	},
)

export const RecordsTop = message(
	'records.Top',
	{
		value: [1, str],
		count: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.value !== undefined) {
				w.field(1)
				w.str(v.value)
				n++
			}
			if (v.count !== undefined) {
				w.field(2)
				w.uint(v.count)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $value: string | undefined
			let $count: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$value = r.str()
						break
					case 2:
						$count = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { value: $value, count: $count }
		},
	},
)

export const RecordsTops = message(
	'records.Tops',
	{
		values: [1, list(RecordsTop)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.values !== undefined) {
				w.field(1)
				w.array(v.values.length)
				for (const item0 of v.values) {
					RecordsTop.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $values: Read<typeof RecordsTop.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof RecordsTop.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsTop.read(r))
						}
						r.leave()
						$values = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { values: $values }
		},
	},
)

/**
 * The events whose value at key is a number, the largest first, as many as
 * the query's limit: ten unless it says, 1000 at most.
 */
export const RecordsLargestAsked = message(
	'records.LargestAsked',
	{
		query: [1, RecordsQuery],
		/** a field's, else a context's */
		key: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.query !== undefined) {
				w.field(1)
				RecordsQuery.write(w, v.query)
				n++
			}
			if (v.key !== undefined) {
				w.field(2)
				w.str(v.key)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $query: Read<typeof RecordsQuery.fields> | undefined
			let $key: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$query = RecordsQuery.read(r)
						break
					case 2:
						$key = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { query: $query, key: $key }
		},
	},
)

export const RecordsEvents = message(
	'records.Events',
	{
		events: [1, list(RecordsEvent)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.events !== undefined) {
				w.field(1)
				w.array(v.events.length)
				for (const item0 of v.events) {
					RecordsEvent.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $events: Read<typeof RecordsEvent.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof RecordsEvent.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsEvent.read(r))
						}
						r.leave()
						$events = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { events: $events }
		},
	},
)

/**
 * The percentiles asked of a field, each above 0 and at most 100.
 */
export const RecordsPercents = message(
	'records.Percents',
	{
		percents: [1, list(float)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.percents !== undefined) {
				w.field(1)
				w.array(v.percents.length)
				for (const item0 of v.percents) {
					w.float(item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $percents: number[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: number[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.float())
						}
						r.leave()
						$percents = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { percents: $percents }
		},
	},
)

/**
 * A percentile of a field's numbers in a row: the number at its nearest rank
 * among them, a JSON number, an integer's exact.
 */
export const RecordsPercentile = message(
	'records.Percentile',
	{
		percent: [1, float],
		value: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.percent !== undefined) {
				w.field(1)
				w.float(v.percent)
				n++
			}
			if (v.value !== undefined) {
				w.field(2)
				w.str(v.value)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $percent: number | undefined
			let $value: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$percent = r.float()
						break
					case 2:
						$value = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { percent: $percent, value: $value }
		},
	},
)

/**
 * A field's percentiles in a row, in the order they were asked.
 */
export const RecordsPercentiles = message(
	'records.Percentiles',
	{
		percentiles: [1, list(RecordsPercentile)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.percentiles !== undefined) {
				w.field(1)
				w.array(v.percentiles.length)
				for (const item0 of v.percentiles) {
					RecordsPercentile.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $percentiles: Read<typeof RecordsPercentile.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof RecordsPercentile.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsPercentile.read(r))
						}
						r.leave()
						$percentiles = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { percentiles: $percentiles }
		},
	},
)

/**
 * A field's numbers in a row: a sum, a min and a max are JSON numbers, an
 * integer's exact.
 */
export const RecordsStats = message(
	'records.Stats',
	{
		samples: [1, uint],
		sum: [2, str],
		min: [3, str],
		max: [4, str],
		avg: [5, float],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.samples !== undefined) {
				w.field(1)
				w.uint(v.samples)
				n++
			}
			if (v.sum !== undefined) {
				w.field(2)
				w.str(v.sum)
				n++
			}
			if (v.min !== undefined) {
				w.field(3)
				w.str(v.min)
				n++
			}
			if (v.max !== undefined) {
				w.field(4)
				w.str(v.max)
				n++
			}
			if (v.avg !== undefined) {
				w.field(5)
				w.float(v.avg)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $samples: number | undefined
			let $sum: string | undefined
			let $min: string | undefined
			let $max: string | undefined
			let $avg: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$samples = r.uint()
						break
					case 2:
						$sum = r.str()
						break
					case 3:
						$min = r.str()
						break
					case 4:
						$max = r.str()
						break
					case 5:
						$avg = r.float()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { samples: $samples, sum: $sum, min: $min, max: $max, avg: $avg }
		},
	},
)

export const RecordsRow = message(
	'records.Row',
	{
		/** where the row's span begins, counted from 1970 */
		at: [1, int64],
		count: [2, uint],
		by: [3, names(str)],
		stats: [4, names(RecordsStats)],
		distinct: [5, names(uint)],
		/** a calendar's row: the local date its span begins on, 2026-11-19 */
		date: [6, str],
		percentiles: [7, names(RecordsPercentiles)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.at !== undefined) {
				w.field(1)
				w.int(v.at)
				n++
			}
			if (v.count !== undefined) {
				w.field(2)
				w.uint(v.count)
				n++
			}
			if (v.by !== undefined) {
				w.field(3)
				writeNames(w, v.by, str.write)
				n++
			}
			if (v.stats !== undefined) {
				w.field(4)
				writeNames(w, v.stats, RecordsStats.write)
				n++
			}
			if (v.distinct !== undefined) {
				w.field(5)
				writeNames(w, v.distinct, uint.write)
				n++
			}
			if (v.date !== undefined) {
				w.field(6)
				w.str(v.date)
				n++
			}
			if (v.percentiles !== undefined) {
				w.field(7)
				writeNames(w, v.percentiles, RecordsPercentiles.write)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $at: bigint | undefined
			let $count: number | undefined
			let $by: Record<string, string> | undefined
			let $stats: Record<string, Read<typeof RecordsStats.fields>> | undefined
			let $distinct: Record<string, number> | undefined
			let $date: string | undefined
			let $percentiles: Record<string, Read<typeof RecordsPercentiles.fields>> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$at = r.int64()
						break
					case 2:
						$count = r.uint()
						break
					case 3:
						$by = readNames(r, str.read)
						break
					case 4:
						$stats = readNames(r, RecordsStats.read)
						break
					case 5:
						$distinct = readNames(r, uint.read)
						break
					case 6:
						$date = r.str()
						break
					case 7:
						$percentiles = readNames(r, RecordsPercentiles.read)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				at: $at,
				count: $count,
				by: $by,
				stats: $stats,
				distinct: $distinct,
				date: $date,
				percentiles: $percentiles,
			}
		},
	},
)

export const RecordsRows = message(
	'records.Rows',
	{
		rows: [1, list(RecordsRow)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.rows !== undefined) {
				w.field(1)
				w.array(v.rows.length)
				for (const item0 of v.rows) {
					RecordsRow.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $rows: Read<typeof RecordsRow.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof RecordsRow.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsRow.read(r))
						}
						r.leave()
						$rows = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { rows: $rows }
		},
	},
)

/**
 * The events a query finds cut into sessions: those of one value of each key
 * of by, each within gap of the one before. The query takes no newest, limit
 * or after; the answer is whole, held of the store's memory.
 */
export const RecordsSessionsAsked = message(
	'records.SessionsAsked',
	{
		query: [1, RecordsQuery],
		/** fields', contexts', or stream, name or level */
		by: [2, list(str)],
		/** a pause past it begins the next session */
		gap: [3, uint],
		/** a session ends this long after its first event, pause or none */
		max: [4, uint],
		/** each value's first sessions alone, its later events passed over */
		firstSessions: [5, uint],
		/** the first events each session keeps, 1000 at most */
		maxEvents: [6, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.query !== undefined) {
				w.field(1)
				RecordsQuery.write(w, v.query)
				n++
			}
			if (v.by !== undefined) {
				w.field(2)
				w.array(v.by.length)
				for (const item0 of v.by) {
					w.str(item0)
				}
				n++
			}
			if (v.gap !== undefined) {
				w.field(3)
				w.uint(v.gap)
				n++
			}
			if (v.max !== undefined) {
				w.field(4)
				w.uint(v.max)
				n++
			}
			if (v.firstSessions !== undefined) {
				w.field(5)
				w.uint(v.firstSessions)
				n++
			}
			if (v.maxEvents !== undefined) {
				w.field(6)
				w.uint(v.maxEvents)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $query: Read<typeof RecordsQuery.fields> | undefined
			let $by: string[] | undefined
			let $gap: number | undefined
			let $max: number | undefined
			let $firstSessions: number | undefined
			let $maxEvents: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$query = RecordsQuery.read(r)
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$by = items0
						break
					}
					case 3:
						$gap = r.uint()
						break
					case 4:
						$max = r.uint()
						break
					case 5:
						$firstSessions = r.uint()
						break
					case 6:
						$maxEvents = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				query: $query,
				by: $by,
				gap: $gap,
				max: $max,
				firstSessions: $firstSessions,
				maxEvents: $maxEvents,
			}
		},
	},
)

export const RecordsSession = message(
	'records.Session',
	{
		by: [1, names(str)],
		/** its first event's time */
		from: [2, int64],
		/** its last event's */
		to: [3, int64],
		/** every event of it, however few it keeps */
		count: [4, uint],
		events: [5, list(RecordsEvent)],
		/** its first event within gap of the range's start, or its last of its end */
		partial: [6, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.by !== undefined) {
				w.field(1)
				writeNames(w, v.by, str.write)
				n++
			}
			if (v.from !== undefined) {
				w.field(2)
				w.int(v.from)
				n++
			}
			if (v.to !== undefined) {
				w.field(3)
				w.int(v.to)
				n++
			}
			if (v.count !== undefined) {
				w.field(4)
				w.uint(v.count)
				n++
			}
			if (v.events !== undefined) {
				w.field(5)
				w.array(v.events.length)
				for (const item0 of v.events) {
					RecordsEvent.write(w, item0)
				}
				n++
			}
			if (v.partial !== undefined) {
				w.field(6)
				w.bool(v.partial)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $by: Record<string, string> | undefined
			let $from: bigint | undefined
			let $to: bigint | undefined
			let $count: number | undefined
			let $events: Read<typeof RecordsEvent.fields>[] | undefined
			let $partial: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$by = readNames(r, str.read)
						break
					case 2:
						$from = r.int64()
						break
					case 3:
						$to = r.int64()
						break
					case 4:
						$count = r.uint()
						break
					case 5: {
						const items0: Read<typeof RecordsEvent.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsEvent.read(r))
						}
						r.leave()
						$events = items0
						break
					}
					case 6:
						$partial = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { by: $by, from: $from, to: $to, count: $count, events: $events, partial: $partial }
		},
	},
)

export const RecordsSessions = message(
	'records.Sessions',
	{
		sessions: [1, list(RecordsSession)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.sessions !== undefined) {
				w.field(1)
				w.array(v.sessions.length)
				for (const item0 of v.sessions) {
					RecordsSession.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $sessions: Read<typeof RecordsSession.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof RecordsSession.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsSession.read(r))
						}
						r.leave()
						$sessions = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { sessions: $sessions }
		},
	},
)

export const RecordsStream = message(
	'records.Stream',
	{
		name: [1, str],
		keep: [2, uint],
		/** its oldest event, or where its keep begins while it holds older */
		retainedFrom: [3, int64],
		newest: [4, int64],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.keep !== undefined) {
				w.field(2)
				w.uint(v.keep)
				n++
			}
			if (v.retainedFrom !== undefined) {
				w.field(3)
				w.int(v.retainedFrom)
				n++
			}
			if (v.newest !== undefined) {
				w.field(4)
				w.int(v.newest)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $keep: number | undefined
			let $retainedFrom: bigint | undefined
			let $newest: bigint | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$keep = r.uint()
						break
					case 3:
						$retainedFrom = r.int64()
						break
					case 4:
						$newest = r.int64()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, keep: $keep, retainedFrom: $retainedFrom, newest: $newest }
		},
	},
)

export const RecordsStreams = message(
	'records.Streams',
	{
		streams: [1, list(RecordsStream)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.streams !== undefined) {
				w.field(1)
				w.array(v.streams.length)
				for (const item0 of v.streams) {
					RecordsStream.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $streams: Read<typeof RecordsStream.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof RecordsStream.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsStream.read(r))
						}
						r.leave()
						$streams = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { streams: $streams }
		},
	},
)

/**
 * What the events of a stream carry, counted as they are packed and from
 * what waits, none of it read from a packed event.
 */
export const RecordsFieldsAsked = message(
	'records.FieldsAsked',
	{
		stream: [1, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.stream !== undefined) {
				w.field(1)
				w.str(v.stream)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $stream: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$stream = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { stream: $stream }
		},
	},
)

export const RecordsNameCount = message(
	'records.NameCount',
	{
		name: [1, str],
		count: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.count !== undefined) {
				w.field(2)
				w.uint(v.count)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $count: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$count = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, count: $count }
		},
	},
)

/**
 * A key of a stream's events' fields or contexts.
 */
export const RecordsFieldInfo = message(
	'records.FieldInfo',
	{
		name: [1, str],
		/** float, integer, text, bool, object, list or null, in that order */
		kinds: [2, list(str)],
		/** the events that carry it */
		count: [3, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.kinds !== undefined) {
				w.field(2)
				w.array(v.kinds.length)
				for (const item0 of v.kinds) {
					w.str(item0)
				}
				n++
			}
			if (v.count !== undefined) {
				w.field(3)
				w.uint(v.count)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $kinds: string[] | undefined
			let $count: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$kinds = items0
						break
					}
					case 3:
						$count = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, kinds: $kinds, count: $count }
		},
	},
)

export const RecordsStreamFields = message(
	'records.StreamFields',
	{
		eventNames: [1, list(RecordsNameCount)],
		fields: [2, list(RecordsFieldInfo)],
		context: [3, list(RecordsFieldInfo)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.eventNames !== undefined) {
				w.field(1)
				w.array(v.eventNames.length)
				for (const item0 of v.eventNames) {
					RecordsNameCount.write(w, item0)
				}
				n++
			}
			if (v.fields !== undefined) {
				w.field(2)
				w.array(v.fields.length)
				for (const item0 of v.fields) {
					RecordsFieldInfo.write(w, item0)
				}
				n++
			}
			if (v.context !== undefined) {
				w.field(3)
				w.array(v.context.length)
				for (const item0 of v.context) {
					RecordsFieldInfo.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $eventNames: Read<typeof RecordsNameCount.fields>[] | undefined
			let $fields: Read<typeof RecordsFieldInfo.fields>[] | undefined
			let $context: Read<typeof RecordsFieldInfo.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof RecordsNameCount.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsNameCount.read(r))
						}
						r.leave()
						$eventNames = items0
						break
					}
					case 2: {
						const items0: Read<typeof RecordsFieldInfo.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsFieldInfo.read(r))
						}
						r.leave()
						$fields = items0
						break
					}
					case 3: {
						const items0: Read<typeof RecordsFieldInfo.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsFieldInfo.read(r))
						}
						r.leave()
						$context = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { eventNames: $eventNames, fields: $fields, context: $context }
		},
	},
)

/**
 * The keys the events a query finds hold, sorted.
 */
export const RecordsFieldNamesAsked = message(
	'records.FieldNamesAsked',
	{
		query: [1, RecordsQuery],
		prefix: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.query !== undefined) {
				w.field(1)
				RecordsQuery.write(w, v.query)
				n++
			}
			if (v.prefix !== undefined) {
				w.field(2)
				w.str(v.prefix)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $query: Read<typeof RecordsQuery.fields> | undefined
			let $prefix: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$query = RecordsQuery.read(r)
						break
					case 2:
						$prefix = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { query: $query, prefix: $prefix }
		},
	},
)

export const RecordsNames = message(
	'records.Names',
	{
		names: [1, list(str)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.names !== undefined) {
				w.field(1)
				w.array(v.names.length)
				for (const item0 of v.names) {
					w.str(item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $names: string[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$names = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { names: $names }
		},
	},
)

/**
 * Every packed event once, a batch a call, from a cursor the program keeps.
 */
export const RecordsPollAsked = message(
	'records.PollAsked',
	{
		/** the oldest event kept without one */
		cursor: [1, str],
		/** 1000 unless given */
		limit: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.cursor !== undefined) {
				w.field(1)
				w.str(v.cursor)
				n++
			}
			if (v.limit !== undefined) {
				w.field(2)
				w.uint(v.limit)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $cursor: string | undefined
			let $limit: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$cursor = r.str()
						break
					case 2:
						$limit = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { cursor: $cursor, limit: $limit }
		},
	},
)

export const RecordsBatch = message(
	'records.Batch',
	{
		events: [1, list(RecordsEvent)],
		cursor: [2, str],
		/** the events keep removed before the cursor reached them */
		expired: [3, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.events !== undefined) {
				w.field(1)
				w.array(v.events.length)
				for (const item0 of v.events) {
					RecordsEvent.write(w, item0)
				}
				n++
			}
			if (v.cursor !== undefined) {
				w.field(2)
				w.str(v.cursor)
				n++
			}
			if (v.expired !== undefined) {
				w.field(3)
				w.uint(v.expired)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $events: Read<typeof RecordsEvent.fields>[] | undefined
			let $cursor: string | undefined
			let $expired: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof RecordsEvent.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsEvent.read(r))
						}
						r.leave()
						$events = items0
						break
					}
					case 2:
						$cursor = r.str()
						break
					case 3:
						$expired = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { events: $events, cursor: $cursor, expired: $expired }
		},
	},
)

/**
 * A tail's batch: the events appended since the last that its query finds,
 * and how many left the store's hold before the tail read them.
 */
export const RecordsTailBatch = message(
	'records.TailBatch',
	{
		events: [1, list(RecordsEvent)],
		missed: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.events !== undefined) {
				w.field(1)
				w.array(v.events.length)
				for (const item0 of v.events) {
					RecordsEvent.write(w, item0)
				}
				n++
			}
			if (v.missed !== undefined) {
				w.field(2)
				w.uint(v.missed)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $events: Read<typeof RecordsEvent.fields>[] | undefined
			let $missed: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof RecordsEvent.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsEvent.read(r))
						}
						r.leave()
						$events = items0
						break
					}
					case 2:
						$missed = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { events: $events, missed: $missed }
		},
	},
)

/**
 * A piece of another program's output, cut anywhere.
 */
export const RecordsPiece = message(
	'records.Piece',
	{
		bytes: [1, bin],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.bytes !== undefined) {
				w.field(1)
				w.bin(v.bytes)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $bytes: Uint8Array | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$bytes = r.bytes()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { bytes: $bytes }
		},
	},
)

/**
 * What a writer of lines dropped: lines past its buffer, longer than an
 * event holds, or refused by the file.
 */
export const RecordsDropped = message(
	'records.Dropped',
	{
		dropped: [1, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.dropped !== undefined) {
				w.field(1)
				w.uint(v.dropped)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $dropped: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$dropped = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { dropped: $dropped }
		},
	},
)

/**
 * A head row or a segment that no longer reads, as damaged lists it and drop
 * takes it: a head row holds events not packed yet, a segment packed ones.
 */
export const RecordsDamage = message(
	'records.Damage',
	{
		/** head row or segment */
		part: [1, str],
		id: [2, uint],
		stream: [3, str],
		/** its events' oldest time */
		first: [4, int64],
		last: [5, int64],
		/** what broke */
		error: [6, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.part !== undefined) {
				w.field(1)
				w.str(v.part)
				n++
			}
			if (v.id !== undefined) {
				w.field(2)
				w.uint(v.id)
				n++
			}
			if (v.stream !== undefined) {
				w.field(3)
				w.str(v.stream)
				n++
			}
			if (v.first !== undefined) {
				w.field(4)
				w.int(v.first)
				n++
			}
			if (v.last !== undefined) {
				w.field(5)
				w.int(v.last)
				n++
			}
			if (v.error !== undefined) {
				w.field(6)
				w.str(v.error)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $part: string | undefined
			let $id: number | undefined
			let $stream: string | undefined
			let $first: bigint | undefined
			let $last: bigint | undefined
			let $error: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$part = r.str()
						break
					case 2:
						$id = r.uint()
						break
					case 3:
						$stream = r.str()
						break
					case 4:
						$first = r.int64()
						break
					case 5:
						$last = r.int64()
						break
					case 6:
						$error = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { part: $part, id: $id, stream: $stream, first: $first, last: $last, error: $error }
		},
	},
)

export const RecordsDamages = message(
	'records.Damages',
	{
		damages: [1, list(RecordsDamage)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.damages !== undefined) {
				w.field(1)
				w.array(v.damages.length)
				for (const item0 of v.damages) {
					RecordsDamage.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $damages: Read<typeof RecordsDamage.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof RecordsDamage.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(RecordsDamage.read(r))
						}
						r.leave()
						$damages = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { damages: $damages }
		},
	},
)

/**
 * A field a search reads, by its path into the document, and what a word
 * found there weighs.
 */
export const SearchField = message(
	'search.Field',
	{
		path: [1, str],
		/** above 0, at most 1000 */
		weight: [2, float],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.path !== undefined) {
				w.field(1)
				w.str(v.path)
				n++
			}
			if (v.weight !== undefined) {
				w.field(2)
				w.float(v.weight)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $path: string | undefined
			let $weight: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$path = r.str()
						break
					case 2:
						$weight = r.float()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { path: $path, weight: $weight }
		},
	},
)

/**
 * A document set by its id, replacing it whole.
 */
export const SearchSet = message(
	'search.Set',
	{
		handle: [1, uint],
		/** 1 to 1024 bytes */
		id: [2, str],
		/** 1 MiB at most */
		value: [3, str],
		/** four bytes a dimension, little-endian floats */
		vector: [4, bin],
		/** the document has no vector, on an index with vectors */
		noVector: [5, bool],
		/** each alias, one word, with the path of the field whose text it stands for */
		aliases: [6, names(str)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.id !== undefined) {
				w.field(2)
				w.str(v.id)
				n++
			}
			if (v.value !== undefined) {
				w.field(3)
				w.str(v.value)
				n++
			}
			if (v.vector !== undefined) {
				w.field(4)
				w.bin(v.vector)
				n++
			}
			if (v.noVector !== undefined) {
				w.field(5)
				w.bool(v.noVector)
				n++
			}
			if (v.aliases !== undefined) {
				w.field(6)
				writeNames(w, v.aliases, str.write)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $id: string | undefined
			let $value: string | undefined
			let $vector: Uint8Array | undefined
			let $noVector: boolean | undefined
			let $aliases: Record<string, string> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$id = r.str()
						break
					case 3:
						$value = r.str()
						break
					case 4:
						$vector = r.bytes()
						break
					case 5:
						$noVector = r.bool()
						break
					case 6:
						$aliases = readNames(r, str.read)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				handle: $handle,
				id: $id,
				value: $value,
				vector: $vector,
				noVector: $noVector,
				aliases: $aliases,
			}
		},
	},
)

export const SearchDocument = message(
	'search.Document',
	{
		id: [1, str],
		value: [2, str],
		vector: [3, bin],
		noVector: [4, bool],
		aliases: [5, names(str)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.id !== undefined) {
				w.field(1)
				w.str(v.id)
				n++
			}
			if (v.value !== undefined) {
				w.field(2)
				w.str(v.value)
				n++
			}
			if (v.vector !== undefined) {
				w.field(3)
				w.bin(v.vector)
				n++
			}
			if (v.noVector !== undefined) {
				w.field(4)
				w.bool(v.noVector)
				n++
			}
			if (v.aliases !== undefined) {
				w.field(5)
				writeNames(w, v.aliases, str.write)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $id: string | undefined
			let $value: string | undefined
			let $vector: Uint8Array | undefined
			let $noVector: boolean | undefined
			let $aliases: Record<string, string> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$id = r.str()
						break
					case 2:
						$value = r.str()
						break
					case 3:
						$vector = r.bytes()
						break
					case 4:
						$noVector = r.bool()
						break
					case 5:
						$aliases = readNames(r, str.read)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { id: $id, value: $value, vector: $vector, noVector: $noVector, aliases: $aliases }
		},
	},
)

export const SearchKey = message(
	'search.Key',
	{
		handle: [1, uint],
		id: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.id !== undefined) {
				w.field(2)
				w.str(v.id)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $id: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$id = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, id: $id }
		},
	},
)

export const SearchDeleted = message(
	'search.Deleted',
	{
		deleted: [1, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.deleted !== undefined) {
				w.field(1)
				w.bool(v.deleted)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $deleted: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$deleted = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { deleted: $deleted }
		},
	},
)

export const SearchGot = message(
	'search.Got',
	{
		found: [1, bool],
		value: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.found !== undefined) {
				w.field(1)
				w.bool(v.found)
				n++
			}
			if (v.value !== undefined) {
				w.field(2)
				w.str(v.value)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $found: boolean | undefined
			let $value: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$found = r.bool()
						break
					case 2:
						$value = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { found: $found, value: $value }
		},
	},
)

/**
 * The snippet a search cuts of each hit: of which field, a path as the
 * index's fields name it, how many characters on each side of the field's
 * first match, and what its marks count, as a query's matches do.
 */
export const SearchCut = message(
	'search.Cut',
	{
		field: [1, str],
		/** 1 to 1000; 80 when absent */
		around: [2, uint],
		/** utf8, utf16 or chars */
		unit: [3, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.field !== undefined) {
				w.field(1)
				w.str(v.field)
				n++
			}
			if (v.around !== undefined) {
				w.field(2)
				w.uint(v.around)
				n++
			}
			if (v.unit !== undefined) {
				w.field(3)
				w.str(v.unit)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $field: string | undefined
			let $around: number | undefined
			let $unit: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$field = r.str()
						break
					case 2:
						$around = r.uint()
						break
					case 3:
						$unit = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { field: $field, around: $around, unit: $unit }
		},
	},
)

/**
 * A statement of a table's index's database whose rows give one column, as
 * sql.Statement's text and values: a where keeps to the values it gives.
 */
export const SearchStatement = message(
	'search.Statement',
	{
		text: [1, str],
		values: [2, list(sqlValue)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.text !== undefined) {
				w.field(1)
				w.str(v.text)
				n++
			}
			if (v.values !== undefined) {
				w.field(2)
				w.array(v.values.length)
				for (const item0 of v.values) {
					sqlValue.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $text: string | undefined
			let $values: (SqlValue | boolean)[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$text = r.str()
						break
					case 2: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$values = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { text: $text, values: $values }
		},
	},
)

export const SearchMark = message(
	'search.Mark',
	{
		start: [1, uint],
		end: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.start !== undefined) {
				w.field(1)
				w.uint(v.start)
				n++
			}
			if (v.end !== undefined) {
				w.field(2)
				w.uint(v.end)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $start: number | undefined
			let $end: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$start = r.uint()
						break
					case 2:
						$end = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { start: $start, end: $end }
		},
	},
)

/**
 * Where a search's word matched a hit: a range of a field's text, or of a
 * string of a field that holds a list, counted in the unit the query asked:
 * bytes of UTF-8, units of UTF-16 or code points. The whole word for a word
 * found as written, by its stem, in another form or once corrected; the
 * letters typed for a word a prefix began.
 */
export const SearchMatch = message(
	'search.Match',
	{
		/** the field's path or the table's column; empty for a document that is its own text */
		field: [1, str],
		/** the string's place in a field that holds a list */
		item: [2, uint],
		start: [3, uint],
		end: [4, uint],
		/** the query's word, as its text wrote it */
		word: [5, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.field !== undefined) {
				w.field(1)
				w.str(v.field)
				n++
			}
			if (v.item !== undefined) {
				w.field(2)
				w.uint(v.item)
				n++
			}
			if (v.start !== undefined) {
				w.field(3)
				w.uint(v.start)
				n++
			}
			if (v.end !== undefined) {
				w.field(4)
				w.uint(v.end)
				n++
			}
			if (v.word !== undefined) {
				w.field(5)
				w.str(v.word)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $field: string | undefined
			let $item: number | undefined
			let $start: number | undefined
			let $end: number | undefined
			let $word: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$field = r.str()
						break
					case 2:
						$item = r.uint()
						break
					case 3:
						$start = r.uint()
						break
					case 4:
						$end = r.uint()
						break
					case 5:
						$word = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { field: $field, item: $item, start: $start, end: $end, word: $word }
		},
	},
)

/**
 * How many documents a search finds, under its where and whatever its offset
 * and limit: exactly up to 10,000, and past it 10,000 and atLeast.
 */
export const SearchTotal = message(
	'search.Total',
	{
		count: [1, uint],
		atLeast: [2, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.count !== undefined) {
				w.field(1)
				w.uint(v.count)
				n++
			}
			if (v.atLeast !== undefined) {
				w.field(2)
				w.bool(v.atLeast)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $count: number | undefined
			let $atLeast: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$count = r.uint()
						break
					case 2:
						$atLeast = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { count: $count, atLeast: $atLeast }
		},
	},
)

/**
 * Where an index stands: ready, rebuilding and how far, or failed and why.
 */
export const SearchStatus = message(
	'search.Status',
	{
		/** ready, rebuilding or failed */
		state: [1, str],
		/** the share a rebuild has read */
		done: [2, float],
		/** why a rebuild failed */
		error: [3, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.state !== undefined) {
				w.field(1)
				w.str(v.state)
				n++
			}
			if (v.done !== undefined) {
				w.field(2)
				w.float(v.done)
				n++
			}
			if (v.error !== undefined) {
				w.field(3)
				w.str(v.error)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $state: string | undefined
			let $done: number | undefined
			let $error: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$state = r.str()
						break
					case 2:
						$done = r.float()
						break
					case 3:
						$error = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { state: $state, done: $done, error: $error }
		},
	},
)

export const SearchName = message(
	'search.Name',
	{
		name: [1, str],
		/** a database's handle, for a table's index */
		database: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.database !== undefined) {
				w.field(2)
				w.uint(v.database)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $database: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$database = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, database: $database }
		},
	},
)

export const SearchDropped = message(
	'search.Dropped',
	{
		dropped: [1, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.dropped !== undefined) {
				w.field(1)
				w.bool(v.dropped)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $dropped: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$dropped = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { dropped: $dropped }
		},
	},
)

/**
 * An index as the store's search.db holds it.
 */
export const SearchIndex = message(
	'search.Index',
	{
		name: [1, str],
		documents: [2, uint],
		vectors: [3, uint],
		/** when a program last opened it */
		opened: [4, int],
		state: [5, str],
		done: [6, float],
		error: [7, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.documents !== undefined) {
				w.field(2)
				w.uint(v.documents)
				n++
			}
			if (v.vectors !== undefined) {
				w.field(3)
				w.uint(v.vectors)
				n++
			}
			if (v.opened !== undefined) {
				w.field(4)
				w.int(v.opened)
				n++
			}
			if (v.state !== undefined) {
				w.field(5)
				w.str(v.state)
				n++
			}
			if (v.done !== undefined) {
				w.field(6)
				w.float(v.done)
				n++
			}
			if (v.error !== undefined) {
				w.field(7)
				w.str(v.error)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $documents: number | undefined
			let $vectors: number | undefined
			let $opened: number | undefined
			let $state: string | undefined
			let $done: number | undefined
			let $error: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$documents = r.uint()
						break
					case 3:
						$vectors = r.uint()
						break
					case 4:
						$opened = r.int()
						break
					case 5:
						$state = r.str()
						break
					case 6:
						$done = r.float()
						break
					case 7:
						$error = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				documents: $documents,
				vectors: $vectors,
				opened: $opened,
				state: $state,
				done: $done,
				error: $error,
			}
		},
	},
)

export const SearchListed = message(
	'search.Listed',
	{
		indexes: [1, list(SearchIndex)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.indexes !== undefined) {
				w.field(1)
				w.array(v.indexes.length)
				for (const item0 of v.indexes) {
					SearchIndex.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $indexes: Read<typeof SearchIndex.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof SearchIndex.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SearchIndex.read(r))
						}
						r.leave()
						$indexes = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { indexes: $indexes }
		},
	},
)

/**
 * A hit of merged, by its group's place and its own place in that group's hits.
 */
export const SearchMerged = message(
	'search.Merged',
	{
		group: [1, uint],
		hit: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.group !== undefined) {
				w.field(1)
				w.uint(v.group)
				n++
			}
			if (v.hit !== undefined) {
				w.field(2)
				w.uint(v.hit)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $group: number | undefined
			let $hit: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$group = r.uint()
						break
					case 2:
						$hit = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { group: $group, hit: $hit }
		},
	},
)

/**
 * A private server's clock: a time to set it to, a span to move it forward by,
 * or neither to read it. The answer is the time it reads once moved.
 */
export const ServerClock = message(
	'server.Clock',
	{
		at: [1, int],
		advance: [2, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.at !== undefined) {
				w.field(1)
				w.int(v.at)
				n++
			}
			if (v.advance !== undefined) {
				w.field(2)
				w.uint(v.advance)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $at: number | undefined
			let $advance: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$at = r.int()
						break
					case 2:
						$advance = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { at: $at, advance: $advance }
		},
	},
)

/**
 * A migration as its file has it: the name that numbers it, and its SQL.
 */
export const SqlMigration = message(
	'sql.Migration',
	{
		/** 0001_notes.sql */
		name: [1, str],
		sql: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.sql !== undefined) {
				w.field(2)
				w.str(v.sql)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $sql: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$sql = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, sql: $sql }
		},
	},
)

/**
 * Opens a database. Migrations, when given, are applied and checked; without
 * them the file opens as it is. One that backups leave out lies in local/
 * rather than sql/, and a name whose file lies in the other folder is invalid.
 */
export const SqlOpen = message(
	'sql.Open',
	{
		/** [a-z0-9][a-z0-9_-]{0,63} */
		name: [1, str],
		migrations: [2, list(SqlMigration)],
		/** full or os: how far its commits go before they return; the store's own when absent */
		durability: [3, str],
		/** false: no backup takes it, nor any node; true when absent */
		backup: [4, bool],
		/** a fork a client made, opened again after its connection was lost: one that is gone is not_found rather than made */
		fork: [5, bool],
		/** a copy of the file is kept from before migrations that shipped are applied, and of those the newest so many; none when absent */
		migrationCopies: [6, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.migrations !== undefined) {
				w.field(2)
				w.array(v.migrations.length)
				for (const item0 of v.migrations) {
					SqlMigration.write(w, item0)
				}
				n++
			}
			if (v.durability !== undefined) {
				w.field(3)
				w.str(v.durability)
				n++
			}
			if (v.backup !== undefined) {
				w.field(4)
				w.bool(v.backup)
				n++
			}
			if (v.fork !== undefined) {
				w.field(5)
				w.bool(v.fork)
				n++
			}
			if (v.migrationCopies !== undefined) {
				w.field(6)
				w.uint(v.migrationCopies)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $migrations: Read<typeof SqlMigration.fields>[] | undefined
			let $durability: string | undefined
			let $backup: boolean | undefined
			let $fork: boolean | undefined
			let $migrationCopies: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2: {
						const items0: Read<typeof SqlMigration.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SqlMigration.read(r))
						}
						r.leave()
						$migrations = items0
						break
					}
					case 3:
						$durability = r.str()
						break
					case 4:
						$backup = r.bool()
						break
					case 5:
						$fork = r.bool()
						break
					case 6:
						$migrationCopies = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				migrations: $migrations,
				durability: $durability,
				backup: $backup,
				fork: $fork,
				migrationCopies: $migrationCopies,
			}
		},
	},
)

/**
 * A statement's text and the values of its ?s, in order. In a batch it may
 * be a call of another engine instead, with its request in body and no
 * text, which commits with the batch's rows: jobs.add on a queue kept in the
 * database's file, or records.append on a stream opened through the
 * database, whose events reach the stream before the batch answers.
 */
export const SqlText = message(
	'sql.Text',
	{
		text: [1, str],
		values: [2, list(sqlValue)],
		/** in a batch, jobs.add or records.append: the call in body */
		method: [3, uint],
		body: [4, bin],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.text !== undefined) {
				w.field(1)
				w.str(v.text)
				n++
			}
			if (v.values !== undefined) {
				w.field(2)
				w.array(v.values.length)
				for (const item0 of v.values) {
					sqlValue.write(w, item0)
				}
				n++
			}
			if (v.method !== undefined) {
				w.field(3)
				w.uint(v.method)
				n++
			}
			if (v.body !== undefined) {
				w.field(4)
				w.bin(v.body)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $text: string | undefined
			let $values: (SqlValue | boolean)[] | undefined
			let $method: number | undefined
			let $body: Uint8Array | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$text = r.str()
						break
					case 2: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$values = items0
						break
					}
					case 3:
						$method = r.uint()
						break
					case 4:
						$body = r.bytes()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { text: $text, values: $values, method: $method, body: $body }
		},
	},
)

/**
 * What a write of a table's handle keeps of the rows it changes: each as it
 * was, in a table of the program's own beside it, with the store's time in
 * changed_at, in the write's own savepoint. The history has every column of
 * the table, changed_at, and the table's primary key with version last, or
 * the write is invalid. A statement that begins with delete takes the rows'
 * history with them.
 */
export const SqlHistory = message(
	'sql.History',
	{
		/** the table the statement writes */
		table: [1, str],
		history: [2, str],
		/** the table's version column */
		version: [3, str],
		/** the newest past versions of a row kept; every one when absent */
		keep: [4, uint],
		/** an update this close to the row's newest past version keeps none of its own; each keeps one when absent */
		merge: [5, uint],
		/** merges only while this column stays as it was */
		by: [6, str],
		/** s or ms: what changed_at counts in; ms when absent */
		unit: [7, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.table !== undefined) {
				w.field(1)
				w.str(v.table)
				n++
			}
			if (v.history !== undefined) {
				w.field(2)
				w.str(v.history)
				n++
			}
			if (v.version !== undefined) {
				w.field(3)
				w.str(v.version)
				n++
			}
			if (v.keep !== undefined) {
				w.field(4)
				w.uint(v.keep)
				n++
			}
			if (v.merge !== undefined) {
				w.field(5)
				w.uint(v.merge)
				n++
			}
			if (v.by !== undefined) {
				w.field(6)
				w.str(v.by)
				n++
			}
			if (v.unit !== undefined) {
				w.field(7)
				w.str(v.unit)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $table: string | undefined
			let $history: string | undefined
			let $version: string | undefined
			let $keep: number | undefined
			let $merge: number | undefined
			let $by: string | undefined
			let $unit: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$table = r.str()
						break
					case 2:
						$history = r.str()
						break
					case 3:
						$version = r.str()
						break
					case 4:
						$keep = r.uint()
						break
					case 5:
						$merge = r.uint()
						break
					case 6:
						$by = r.str()
						break
					case 7:
						$unit = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				table: $table,
				history: $history,
				version: $version,
				keep: $keep,
				merge: $merge,
				by: $by,
				unit: $unit,
			}
		},
	},
)

/**
 * A statement on a database: a write, or a read answered by its columns.
 */
export const SqlStatement = message(
	'sql.Statement',
	{
		handle: [1, uint],
		text: [2, str],
		values: [3, list(sqlValue)],
		/** s or ms: the store's time in this unit is the first ?'s value, before values: a table's delete marks with it */
		now: [4, str],
		/** a write of a table's handle that keeps the rows it changes */
		history: [5, SqlHistory],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.text !== undefined) {
				w.field(2)
				w.str(v.text)
				n++
			}
			if (v.values !== undefined) {
				w.field(3)
				w.array(v.values.length)
				for (const item0 of v.values) {
					sqlValue.write(w, item0)
				}
				n++
			}
			if (v.now !== undefined) {
				w.field(4)
				w.str(v.now)
				n++
			}
			if (v.history !== undefined) {
				w.field(5)
				SqlHistory.write(w, v.history)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $text: string | undefined
			let $values: (SqlValue | boolean)[] | undefined
			let $now: string | undefined
			let $history: Read<typeof SqlHistory.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$text = r.str()
						break
					case 3: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$values = items0
						break
					}
					case 4:
						$now = r.str()
						break
					case 5:
						$history = SqlHistory.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, text: $text, values: $values, now: $now, history: $history }
		},
	},
)

/**
 * Opens a reader of several databases, each named in a statement by its name
 * as SQL's schema: a handle that sql.query, sql.columns and sql.describe take
 * as they take a database's, and every other call refuses. Ten at most.
 */
export const SqlReader = message(
	'sql.Reader',
	{
		/** their handles, in the order a table named without one is looked for */
		databases: [1, list(uint)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.databases !== undefined) {
				w.field(1)
				w.array(v.databases.length)
				for (const item0 of v.databases) {
					w.uint(item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $databases: number[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: number[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.uint())
						}
						r.leave()
						$databases = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { databases: $databases }
		},
	},
)

/**
 * A column a statement's rows are ordered by, named as its rows name it.
 */
export const SqlOrder = message(
	'sql.Order',
	{
		column: [1, str],
		descending: [2, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.column !== undefined) {
				w.field(1)
				w.str(v.column)
				n++
			}
			if (v.descending !== undefined) {
				w.field(2)
				w.bool(v.descending)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $column: string | undefined
			let $descending: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$column = r.str()
						break
					case 2:
						$descending = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { column: $column, descending: $descending }
		},
	},
)

/**
 * What a statement gives back: its rows, one row or none, one value, or each
 * row as the reader reads it. A write with returning runs on the writer, its
 * rows given once it is durable. Each reads one snapshot of five seconds at
 * most; with order, the columns its text orders its rows by, a unique one
 * last, it reads on past that after the last row it sent, and without it
 * fails limit there.
 */
export const SqlQuery = message(
	'sql.Query',
	{
		handle: [1, uint],
		text: [2, str],
		values: [3, list(sqlValue)],
		/** all, one, scalar or each */
		want: [4, str],
		order: [5, list(SqlOrder)],
		/** an upsert's, with want all or one */
		history: [6, SqlHistory],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.text !== undefined) {
				w.field(2)
				w.str(v.text)
				n++
			}
			if (v.values !== undefined) {
				w.field(3)
				w.array(v.values.length)
				for (const item0 of v.values) {
					sqlValue.write(w, item0)
				}
				n++
			}
			if (v.want !== undefined) {
				w.field(4)
				w.str(v.want)
				n++
			}
			if (v.order !== undefined) {
				w.field(5)
				w.array(v.order.length)
				for (const item0 of v.order) {
					SqlOrder.write(w, item0)
				}
				n++
			}
			if (v.history !== undefined) {
				w.field(6)
				SqlHistory.write(w, v.history)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $text: string | undefined
			let $values: (SqlValue | boolean)[] | undefined
			let $want: string | undefined
			let $order: Read<typeof SqlOrder.fields>[] | undefined
			let $history: Read<typeof SqlHistory.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$text = r.str()
						break
					case 3: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$values = items0
						break
					}
					case 4:
						$want = r.str()
						break
					case 5: {
						const items0: Read<typeof SqlOrder.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SqlOrder.read(r))
						}
						r.leave()
						$order = items0
						break
					}
					case 6:
						$history = SqlHistory.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				handle: $handle,
				text: $text,
				values: $values,
				want: $want,
				order: $order,
				history: $history,
			}
		},
	},
)

/**
 * Rows a statement gave, a part of them a message: the first part names the
 * columns, and every row holds a value a column, in their order.
 */
export const SqlRows = message(
	'sql.Rows',
	{
		columns: [1, list(str)],
		rows: [2, list(list(sqlValue))],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.columns !== undefined) {
				w.field(1)
				w.array(v.columns.length)
				for (const item0 of v.columns) {
					w.str(item0)
				}
				n++
			}
			if (v.rows !== undefined) {
				w.field(2)
				w.array(v.rows.length)
				for (const item0 of v.rows) {
					w.array(item0.length)
					for (const item1 of item0) {
						sqlValue.write(w, item1)
					}
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $columns: string[] | undefined
			let $rows: (SqlValue | boolean)[][] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$columns = items0
						break
					}
					case 2: {
						const items0: (SqlValue | boolean)[][] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							const items1: (SqlValue | boolean)[] = []
							for (let i1 = r.array(); i1 > 0; i1--) {
								items1.push(sqlValue.read(r))
							}
							r.leave()
							items0.push(items1)
						}
						r.leave()
						$rows = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { columns: $columns, rows: $rows }
		},
	},
)

/**
 * A column of a statement's rows, a part of it a message, as one of three. A
 * column of INTEGERs alone goes as integers and one of REALs alone as reals,
 * 8 bytes a row, little end first; where a row holds NULL its bit of nulls is
 * set, and its value is 0 among integers and a NaN among reals, which SQLite
 * keeps none of. Any other column goes as values: text, blobs, and INTEGERs
 * beside REALs, neither read as the other.
 */
export const SqlColumn = message(
	'sql.Column',
	{
		name: [1, str],
		/** an int64 a row */
		integers: [2, bin],
		/** a float64 a row */
		reals: [3, bin],
		/** a bit a row, a byte's lowest first, set where the row holds NULL; absent when none does */
		nulls: [4, bin],
		values: [5, list(sqlValue)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.integers !== undefined) {
				w.field(2)
				w.bin(v.integers)
				n++
			}
			if (v.reals !== undefined) {
				w.field(3)
				w.bin(v.reals)
				n++
			}
			if (v.nulls !== undefined) {
				w.field(4)
				w.bin(v.nulls)
				n++
			}
			if (v.values !== undefined) {
				w.field(5)
				w.array(v.values.length)
				for (const item0 of v.values) {
					sqlValue.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $integers: Uint8Array | undefined
			let $reals: Uint8Array | undefined
			let $nulls: Uint8Array | undefined
			let $values: (SqlValue | boolean)[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$integers = r.bytes()
						break
					case 3:
						$reals = r.bytes()
						break
					case 4:
						$nulls = r.bytes()
						break
					case 5: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$values = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { name: $name, integers: $integers, reals: $reals, nulls: $nulls, values: $values }
		},
	},
)

/**
 * Rows a statement gave, by their columns, a part of them a message: every
 * part holds every column, in the statement's order and as the same one of
 * three, for the same rows.
 */
export const SqlColumns = message(
	'sql.Columns',
	{
		/** the rows of this part */
		rows: [1, uint],
		/** the rows of every part */
		total: [2, uint],
		columns: [3, list(SqlColumn)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.rows !== undefined) {
				w.field(1)
				w.uint(v.rows)
				n++
			}
			if (v.total !== undefined) {
				w.field(2)
				w.uint(v.total)
				n++
			}
			if (v.columns !== undefined) {
				w.field(3)
				w.array(v.columns.length)
				for (const item0 of v.columns) {
					SqlColumn.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $rows: number | undefined
			let $total: number | undefined
			let $columns: Read<typeof SqlColumn.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$rows = r.uint()
						break
					case 2:
						$total = r.uint()
						break
					case 3: {
						const items0: Read<typeof SqlColumn.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SqlColumn.read(r))
						}
						r.leave()
						$columns = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { rows: $rows, total: $total, columns: $columns }
		},
	},
)

/**
 * What a write changed: the rows, and SQLite's rowid of the row it inserted,
 * 0 when it inserted none.
 */
export const SqlDone = message(
	'sql.Done',
	{
		changes: [1, uint],
		lastInsertRowid: [2, int64],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.changes !== undefined) {
				w.field(1)
				w.uint(v.changes)
				n++
			}
			if (v.lastInsertRowid !== undefined) {
				w.field(2)
				w.int(v.lastInsertRowid)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $changes: number | undefined
			let $lastInsertRowid: bigint | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$changes = r.uint()
						break
					case 2:
						$lastInsertRowid = r.int64()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { changes: $changes, lastInsertRowid: $lastInsertRowid }
		},
	},
)

/**
 * Writes known before they run, written as one in a shared commit: its
 * statements, the adds of a queue kept in the database's file, and the
 * appends of a stream opened through the database.
 */
export const SqlBatch = message(
	'sql.Batch',
	{
		handle: [1, uint],
		statements: [2, list(SqlText)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.statements !== undefined) {
				w.field(2)
				w.array(v.statements.length)
				for (const item0 of v.statements) {
					SqlText.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $statements: Read<typeof SqlText.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: Read<typeof SqlText.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SqlText.read(r))
						}
						r.leave()
						$statements = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, statements: $statements }
		},
	},
)

/**
 * What each write of a batch did, in their order: a job's add changed one
 * job, or none when its id was taken, and a stream's append the events its
 * stream holds no id of.
 */
export const SqlBatched = message(
	'sql.Batched',
	{
		done: [1, list(SqlDone)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.done !== undefined) {
				w.field(1)
				w.array(v.done.length)
				for (const item0 of v.done) {
					SqlDone.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $done: Read<typeof SqlDone.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof SqlDone.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SqlDone.read(r))
						}
						r.leave()
						$done = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { done: $done }
		},
	},
)

/**
 * Opens a transaction: it holds the database's writer until the client's last
 * DATA, five seconds at most.
 */
export const SqlTxOpen = message(
	'sql.TxOpen',
	{
		handle: [1, uint],
		/** never commits, whatever its last DATA says: sql.preview tells what its calls changed */
		preview: [2, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.preview !== undefined) {
				w.field(2)
				w.bool(v.preview)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $preview: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$preview = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, preview: $preview }
		},
	},
)

/**
 * A transaction's call, or its end: the last DATA commits, or not. A call is
 * a statement, or a call of kv or jobs on a bucket or a queue kept in the
 * database's file: a method of theirs with its request, kv.set or jobs.add,
 * which runs in the transaction; or records.append on a stream opened
 * through the database, whose events reach the stream once the transaction
 * commits, before its last DATA answers.
 */
export const SqlTxCall = message(
	'sql.TxCall',
	{
		text: [1, str],
		values: [2, list(sqlValue)],
		/** all, one, scalar or exec; call for a method; nothing in the last */
		want: [3, str],
		/** in the last: true commits, false rolls back */
		commit: [4, bool],
		/** with want call: the method, its request in body */
		method: [5, uint],
		body: [6, bin],
		/** with want all: the rows may come in several answers, each within the client's credit */
		parts: [7, bool],
		/** s or ms: the store's time in this unit is the first ?'s value, before values, as a statement's */
		now: [8, str],
		/** as a statement's */
		history: [9, SqlHistory],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.text !== undefined) {
				w.field(1)
				w.str(v.text)
				n++
			}
			if (v.values !== undefined) {
				w.field(2)
				w.array(v.values.length)
				for (const item0 of v.values) {
					sqlValue.write(w, item0)
				}
				n++
			}
			if (v.want !== undefined) {
				w.field(3)
				w.str(v.want)
				n++
			}
			if (v.commit !== undefined) {
				w.field(4)
				w.bool(v.commit)
				n++
			}
			if (v.method !== undefined) {
				w.field(5)
				w.uint(v.method)
				n++
			}
			if (v.body !== undefined) {
				w.field(6)
				w.bin(v.body)
				n++
			}
			if (v.parts !== undefined) {
				w.field(7)
				w.bool(v.parts)
				n++
			}
			if (v.now !== undefined) {
				w.field(8)
				w.str(v.now)
				n++
			}
			if (v.history !== undefined) {
				w.field(9)
				SqlHistory.write(w, v.history)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $text: string | undefined
			let $values: (SqlValue | boolean)[] | undefined
			let $want: string | undefined
			let $commit: boolean | undefined
			let $method: number | undefined
			let $body: Uint8Array | undefined
			let $parts: boolean | undefined
			let $now: string | undefined
			let $history: Read<typeof SqlHistory.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$text = r.str()
						break
					case 2: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$values = items0
						break
					}
					case 3:
						$want = r.str()
						break
					case 4:
						$commit = r.bool()
						break
					case 5:
						$method = r.uint()
						break
					case 6:
						$body = r.bytes()
						break
					case 7:
						$parts = r.bool()
						break
					case 8:
						$now = r.str()
						break
					case 9:
						$history = SqlHistory.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				text: $text,
				values: $values,
				want: $want,
				commit: $commit,
				method: $method,
				body: $body,
				parts: $parts,
				now: $now,
				history: $history,
			}
		},
	},
)

/**
 * A call's answer: its rows, what it changed, a method's answer, or why it
 * failed, which leaves the transaction as it was before the call. A call
 * that asked for parts may have its rows in several answers, every one but
 * the last saying more; one that did not is refused rows past one answer.
 */
export const SqlTxAnswer = message(
	'sql.TxAnswer',
	{
		rows: [1, SqlRows],
		done: [2, SqlDone],
		failure: [3, Failure],
		/** what a method answered, as its own answer */
		body: [4, bin],
		/** more of the same call's rows, or of a mirror's difference, follow in the next answer */
		more: [5, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.rows !== undefined) {
				w.field(1)
				SqlRows.write(w, v.rows)
				n++
			}
			if (v.done !== undefined) {
				w.field(2)
				SqlDone.write(w, v.done)
				n++
			}
			if (v.failure !== undefined) {
				w.field(3)
				Failure.write(w, v.failure)
				n++
			}
			if (v.body !== undefined) {
				w.field(4)
				w.bin(v.body)
				n++
			}
			if (v.more !== undefined) {
				w.field(5)
				w.bool(v.more)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $rows: Read<typeof SqlRows.fields> | undefined
			let $done: Read<typeof SqlDone.fields> | undefined
			let $failure: Read<typeof Failure.fields> | undefined
			let $body: Uint8Array | undefined
			let $more: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$rows = SqlRows.read(r)
						break
					case 2:
						$done = SqlDone.read(r)
						break
					case 3:
						$failure = Failure.read(r)
						break
					case 4:
						$body = r.bytes()
						break
					case 5:
						$more = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { rows: $rows, done: $done, failure: $failure, body: $body, more: $more }
		},
	},
)

/**
 * A column a statement answers, without its rows: its name, the type its table
 * declares for it where it is a table's own column, as SQLite keeps it, which
 * table and column that is, and whether a row may hold null there.
 */
export const SqlDescribedColumn = message(
	'sql.DescribedColumn',
	{
		name: [1, str],
		/** absent for an expression */
		declared: [2, str],
		/** false: no row holds null there; absent where the statement does not tell, and from a server older than the field */
		nullable: [3, bool],
		/** the table whose own column it is, through any view or subquery; absent for an expression */
		table: [4, str],
		/** the column of that table, whatever the statement calls it */
		column: [5, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.declared !== undefined) {
				w.field(2)
				w.str(v.declared)
				n++
			}
			if (v.nullable !== undefined) {
				w.field(3)
				w.bool(v.nullable)
				n++
			}
			if (v.table !== undefined) {
				w.field(4)
				w.str(v.table)
				n++
			}
			if (v.column !== undefined) {
				w.field(5)
				w.str(v.column)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $declared: string | undefined
			let $nullable: boolean | undefined
			let $table: string | undefined
			let $column: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$declared = r.str()
						break
					case 3:
						$nullable = r.bool()
						break
					case 4:
						$table = r.str()
						break
					case 5:
						$column = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				declared: $declared,
				nullable: $nullable,
				table: $table,
				column: $column,
			}
		},
	},
)

/**
 * A statement's columns in its order, whether or not it answers a row: it is
 * compiled on a reader and nothing of it runs. One that writes is invalid.
 */
export const SqlDescribed = message(
	'sql.Described',
	{
		columns: [1, list(SqlDescribedColumn)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.columns !== undefined) {
				w.field(1)
				w.array(v.columns.length)
				for (const item0 of v.columns) {
					SqlDescribedColumn.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $columns: Read<typeof SqlDescribedColumn.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof SqlDescribedColumn.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SqlDescribedColumn.read(r))
						}
						r.leave()
						$columns = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { columns: $columns }
		},
	},
)

/**
 * A table that mirrors another system, given the source's list: replace
 * makes the scope, the rows whose columns hold its values, what the list
 * lists, and upsert writes what the list adds and changes. The table's key,
 * the columns that name a row at the source, is covered by a unique index or
 * its primary key. A row the same as held is not written. Inside a
 * transaction, as a call of sql.TxCall, it is the transaction's own, and its
 * handle is not read.
 */
export const SqlMirror = message(
	'sql.Mirror',
	{
		handle: [1, uint],
		table: [2, str],
		key: [3, list(str)],
		/** the column that marks what the source dropped with the store's time, rather than a delete */
		gone: [4, str],
		/** the columns whose change makes a row changed: every column of the rows but the key's when absent */
		changeOn: [5, list(str)],
		/** replace or upsert */
		mode: [6, str],
		/** replace: the columns of its scope */
		scope: [7, list(str)],
		/** and their values, in their order */
		scopeValues: [8, list(sqlValue)],
		/** the list, one message at most */
		rows: [9, SqlRows],
		/** replace: writes nothing, and answers suspect, when fewer than this fraction of the live rows would stay live */
		minKept: [10, float],
		/** s or ms: the unit gone marks the store's time in; ms when absent */
		goneUnit: [11, str],
		/** replace: the tag of the one difference it may write; another is a conflict, and nothing written */
		ifSame: [12, str],
		/** upsert: the keys of rows to mark gone in the same write, each its values in the key's order */
		goneKeys: [13, list(list(sqlValue))],
		/** inside a transaction: the number of the parts sent before it, whose rows and keys come before its own */
		parts: [14, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.table !== undefined) {
				w.field(2)
				w.str(v.table)
				n++
			}
			if (v.key !== undefined) {
				w.field(3)
				w.array(v.key.length)
				for (const item0 of v.key) {
					w.str(item0)
				}
				n++
			}
			if (v.gone !== undefined) {
				w.field(4)
				w.str(v.gone)
				n++
			}
			if (v.changeOn !== undefined) {
				w.field(5)
				w.array(v.changeOn.length)
				for (const item0 of v.changeOn) {
					w.str(item0)
				}
				n++
			}
			if (v.mode !== undefined) {
				w.field(6)
				w.str(v.mode)
				n++
			}
			if (v.scope !== undefined) {
				w.field(7)
				w.array(v.scope.length)
				for (const item0 of v.scope) {
					w.str(item0)
				}
				n++
			}
			if (v.scopeValues !== undefined) {
				w.field(8)
				w.array(v.scopeValues.length)
				for (const item0 of v.scopeValues) {
					sqlValue.write(w, item0)
				}
				n++
			}
			if (v.rows !== undefined) {
				w.field(9)
				SqlRows.write(w, v.rows)
				n++
			}
			if (v.minKept !== undefined) {
				w.field(10)
				w.float(v.minKept)
				n++
			}
			if (v.goneUnit !== undefined) {
				w.field(11)
				w.str(v.goneUnit)
				n++
			}
			if (v.ifSame !== undefined) {
				w.field(12)
				w.str(v.ifSame)
				n++
			}
			if (v.goneKeys !== undefined) {
				w.field(13)
				w.array(v.goneKeys.length)
				for (const item0 of v.goneKeys) {
					w.array(item0.length)
					for (const item1 of item0) {
						sqlValue.write(w, item1)
					}
				}
				n++
			}
			if (v.parts !== undefined) {
				w.field(14)
				w.uint(v.parts)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $table: string | undefined
			let $key: string[] | undefined
			let $gone: string | undefined
			let $changeOn: string[] | undefined
			let $mode: string | undefined
			let $scope: string[] | undefined
			let $scopeValues: (SqlValue | boolean)[] | undefined
			let $rows: Read<typeof SqlRows.fields> | undefined
			let $minKept: number | undefined
			let $goneUnit: string | undefined
			let $ifSame: string | undefined
			let $goneKeys: (SqlValue | boolean)[][] | undefined
			let $parts: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$table = r.str()
						break
					case 3: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$key = items0
						break
					}
					case 4:
						$gone = r.str()
						break
					case 5: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$changeOn = items0
						break
					}
					case 6:
						$mode = r.str()
						break
					case 7: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$scope = items0
						break
					}
					case 8: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$scopeValues = items0
						break
					}
					case 9:
						$rows = SqlRows.read(r)
						break
					case 10:
						$minKept = r.float()
						break
					case 11:
						$goneUnit = r.str()
						break
					case 12:
						$ifSame = r.str()
						break
					case 13: {
						const items0: (SqlValue | boolean)[][] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							const items1: (SqlValue | boolean)[] = []
							for (let i1 = r.array(); i1 > 0; i1--) {
								items1.push(sqlValue.read(r))
							}
							r.leave()
							items0.push(items1)
						}
						r.leave()
						$goneKeys = items0
						break
					}
					case 14:
						$parts = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				handle: $handle,
				table: $table,
				key: $key,
				gone: $gone,
				changeOn: $changeOn,
				mode: $mode,
				scope: $scope,
				scopeValues: $scopeValues,
				rows: $rows,
				minKept: $minKept,
				goneUnit: $goneUnit,
				ifSame: $ifSame,
				goneKeys: $goneKeys,
				parts: $parts,
			}
		},
	},
)

/**
 * What a mirror's call changed, each row by columns: the list's, or the
 * table's when the list names none. A changed row is before as it was held
 * and after as the list gave it, in the same order; suspect wrote nothing.
 * The last of added, as many as returned has, were held marked gone, as
 * returned has them, in the same order. The tag digests the difference, the
 * same for the same one in every language; in parts, the last has it.
 */
export const SqlDiff = message(
	'sql.Diff',
	{
		columns: [1, list(str)],
		added: [2, list(list(sqlValue))],
		before: [3, list(list(sqlValue))],
		after: [4, list(list(sqlValue))],
		gone: [5, list(list(sqlValue))],
		same: [6, uint],
		suspect: [7, bool],
		returned: [8, list(list(sqlValue))],
		tag: [9, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.columns !== undefined) {
				w.field(1)
				w.array(v.columns.length)
				for (const item0 of v.columns) {
					w.str(item0)
				}
				n++
			}
			if (v.added !== undefined) {
				w.field(2)
				w.array(v.added.length)
				for (const item0 of v.added) {
					w.array(item0.length)
					for (const item1 of item0) {
						sqlValue.write(w, item1)
					}
				}
				n++
			}
			if (v.before !== undefined) {
				w.field(3)
				w.array(v.before.length)
				for (const item0 of v.before) {
					w.array(item0.length)
					for (const item1 of item0) {
						sqlValue.write(w, item1)
					}
				}
				n++
			}
			if (v.after !== undefined) {
				w.field(4)
				w.array(v.after.length)
				for (const item0 of v.after) {
					w.array(item0.length)
					for (const item1 of item0) {
						sqlValue.write(w, item1)
					}
				}
				n++
			}
			if (v.gone !== undefined) {
				w.field(5)
				w.array(v.gone.length)
				for (const item0 of v.gone) {
					w.array(item0.length)
					for (const item1 of item0) {
						sqlValue.write(w, item1)
					}
				}
				n++
			}
			if (v.same !== undefined) {
				w.field(6)
				w.uint(v.same)
				n++
			}
			if (v.suspect !== undefined) {
				w.field(7)
				w.bool(v.suspect)
				n++
			}
			if (v.returned !== undefined) {
				w.field(8)
				w.array(v.returned.length)
				for (const item0 of v.returned) {
					w.array(item0.length)
					for (const item1 of item0) {
						sqlValue.write(w, item1)
					}
				}
				n++
			}
			if (v.tag !== undefined) {
				w.field(9)
				w.str(v.tag)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $columns: string[] | undefined
			let $added: (SqlValue | boolean)[][] | undefined
			let $before: (SqlValue | boolean)[][] | undefined
			let $after: (SqlValue | boolean)[][] | undefined
			let $gone: (SqlValue | boolean)[][] | undefined
			let $same: number | undefined
			let $suspect: boolean | undefined
			let $returned: (SqlValue | boolean)[][] | undefined
			let $tag: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$columns = items0
						break
					}
					case 2: {
						const items0: (SqlValue | boolean)[][] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							const items1: (SqlValue | boolean)[] = []
							for (let i1 = r.array(); i1 > 0; i1--) {
								items1.push(sqlValue.read(r))
							}
							r.leave()
							items0.push(items1)
						}
						r.leave()
						$added = items0
						break
					}
					case 3: {
						const items0: (SqlValue | boolean)[][] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							const items1: (SqlValue | boolean)[] = []
							for (let i1 = r.array(); i1 > 0; i1--) {
								items1.push(sqlValue.read(r))
							}
							r.leave()
							items0.push(items1)
						}
						r.leave()
						$before = items0
						break
					}
					case 4: {
						const items0: (SqlValue | boolean)[][] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							const items1: (SqlValue | boolean)[] = []
							for (let i1 = r.array(); i1 > 0; i1--) {
								items1.push(sqlValue.read(r))
							}
							r.leave()
							items0.push(items1)
						}
						r.leave()
						$after = items0
						break
					}
					case 5: {
						const items0: (SqlValue | boolean)[][] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							const items1: (SqlValue | boolean)[] = []
							for (let i1 = r.array(); i1 > 0; i1--) {
								items1.push(sqlValue.read(r))
							}
							r.leave()
							items0.push(items1)
						}
						r.leave()
						$gone = items0
						break
					}
					case 6:
						$same = r.uint()
						break
					case 7:
						$suspect = r.bool()
						break
					case 8: {
						const items0: (SqlValue | boolean)[][] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							const items1: (SqlValue | boolean)[] = []
							for (let i1 = r.array(); i1 > 0; i1--) {
								items1.push(sqlValue.read(r))
							}
							r.leave()
							items0.push(items1)
						}
						r.leave()
						$returned = items0
						break
					}
					case 9:
						$tag = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				columns: $columns,
				added: $added,
				before: $before,
				after: $after,
				gone: $gone,
				same: $same,
				suspect: $suspect,
				returned: $returned,
				tag: $tag,
			}
		},
	},
)

/**
 * Begins a mirror's replace whose list comes in parts: the mirror and its
 * scope as sql.Mirror names them. Each add gives a part, which waits on the
 * database's writer outside the file; the commit makes the scope what every
 * part listed in one write, so that only what no part named is gone, and
 * answers its difference in parts, each within the client's credit. A run
 * is its connection's: one dropped, never committed, whose connection ended,
 * or that no call reached for five minutes writes nothing. A connection
 * holds 64 runs at once.
 */
export const SqlBegin = message(
	'sql.Begin',
	{
		handle: [1, uint],
		table: [2, str],
		key: [3, list(str)],
		/** as sql.Mirror's */
		gone: [4, str],
		/** s or ms; ms when absent */
		goneUnit: [5, str],
		changeOn: [6, list(str)],
		/** the columns of its scope */
		scope: [7, list(str)],
		/** and their values, in their order */
		scopeValues: [8, list(sqlValue)],
		/** the commit writes nothing, and answers suspect, when fewer than this fraction would stay live */
		minKept: [9, float],
		/** as sql.Mirror's: the commit is a conflict when its difference is another */
		ifSame: [10, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.table !== undefined) {
				w.field(2)
				w.str(v.table)
				n++
			}
			if (v.key !== undefined) {
				w.field(3)
				w.array(v.key.length)
				for (const item0 of v.key) {
					w.str(item0)
				}
				n++
			}
			if (v.gone !== undefined) {
				w.field(4)
				w.str(v.gone)
				n++
			}
			if (v.goneUnit !== undefined) {
				w.field(5)
				w.str(v.goneUnit)
				n++
			}
			if (v.changeOn !== undefined) {
				w.field(6)
				w.array(v.changeOn.length)
				for (const item0 of v.changeOn) {
					w.str(item0)
				}
				n++
			}
			if (v.scope !== undefined) {
				w.field(7)
				w.array(v.scope.length)
				for (const item0 of v.scope) {
					w.str(item0)
				}
				n++
			}
			if (v.scopeValues !== undefined) {
				w.field(8)
				w.array(v.scopeValues.length)
				for (const item0 of v.scopeValues) {
					sqlValue.write(w, item0)
				}
				n++
			}
			if (v.minKept !== undefined) {
				w.field(9)
				w.float(v.minKept)
				n++
			}
			if (v.ifSame !== undefined) {
				w.field(10)
				w.str(v.ifSame)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $table: string | undefined
			let $key: string[] | undefined
			let $gone: string | undefined
			let $goneUnit: string | undefined
			let $changeOn: string[] | undefined
			let $scope: string[] | undefined
			let $scopeValues: (SqlValue | boolean)[] | undefined
			let $minKept: number | undefined
			let $ifSame: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$table = r.str()
						break
					case 3: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$key = items0
						break
					}
					case 4:
						$gone = r.str()
						break
					case 5:
						$goneUnit = r.str()
						break
					case 6: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$changeOn = items0
						break
					}
					case 7: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$scope = items0
						break
					}
					case 8: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$scopeValues = items0
						break
					}
					case 9:
						$minKept = r.float()
						break
					case 10:
						$ifSame = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				handle: $handle,
				table: $table,
				key: $key,
				gone: $gone,
				goneUnit: $goneUnit,
				changeOn: $changeOn,
				scope: $scope,
				scopeValues: $scopeValues,
				minKept: $minKept,
				ifSame: $ifSame,
			}
		},
	},
)

/**
 * A part of a run's list, one message at most: rows of the first part's
 * columns, inside the scope, each key once in the whole run.
 */
export const SqlAdd = message(
	'sql.Add',
	{
		/** the handle its begin answered */
		run: [1, uint],
		rows: [2, SqlRows],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.run !== undefined) {
				w.field(1)
				w.uint(v.run)
				n++
			}
			if (v.rows !== undefined) {
				w.field(2)
				SqlRows.write(w, v.rows)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $run: number | undefined
			let $rows: Read<typeof SqlRows.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$run = r.uint()
						break
					case 2:
						$rows = SqlRows.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { run: $run, rows: $rows }
		},
	},
)

/**
 * A run, by the handle its begin answered.
 */
export const SqlRun = message(
	'sql.Run',
	{
		run: [1, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.run !== undefined) {
				w.field(1)
				w.uint(v.run)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $run: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$run = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { run: $run }
		},
	},
)

/**
 * A live query: a query whose answer is asked about later. A tag is a digest
 * of an answer's columns, rows and order, as text, the same for the same
 * answer on every platform and in every process.
 */
export const SqlLive = message(
	'sql.Live',
	{
		handle: [1, uint],
		text: [2, str],
		values: [3, list(sqlValue)],
		/** with sql.live.current: the tag asked about */
		tag: [4, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.text !== undefined) {
				w.field(2)
				w.str(v.text)
				n++
			}
			if (v.values !== undefined) {
				w.field(3)
				w.array(v.values.length)
				for (const item0 of v.values) {
					sqlValue.write(w, item0)
				}
				n++
			}
			if (v.tag !== undefined) {
				w.field(4)
				w.str(v.tag)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $text: string | undefined
			let $values: (SqlValue | boolean)[] | undefined
			let $tag: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$text = r.str()
						break
					case 3: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$values = items0
						break
					}
					case 4:
						$tag = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, text: $text, values: $values, tag: $tag }
		},
	},
)

/**
 * A part of a live query's answer, and, in the last, its tag.
 */
export const SqlSeen = message(
	'sql.Seen',
	{
		rows: [1, SqlRows],
		tag: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.rows !== undefined) {
				w.field(1)
				SqlRows.write(w, v.rows)
				n++
			}
			if (v.tag !== undefined) {
				w.field(2)
				w.str(v.tag)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $rows: Read<typeof SqlRows.fields> | undefined
			let $tag: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$rows = SqlRows.read(r)
						break
					case 2:
						$tag = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { rows: $rows, tag: $tag }
		},
	},
)

/**
 * Whether a live query's answer is the one of the tag asked about.
 */
export const SqlCurrent = message(
	'sql.Current',
	{
		same: [1, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.same !== undefined) {
				w.field(1)
				w.bool(v.same)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $same: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$same = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { same: $same }
		},
	},
)

/**
 * A live query's changes, its rows told apart by the columns key names, or by
 * the primary key of table. With since, the tag of the answer the client
 * holds, nothing comes first while that is the answer still.
 */
export const SqlChanges = message(
	'sql.Changes',
	{
		handle: [1, uint],
		text: [2, str],
		values: [3, list(sqlValue)],
		key: [4, list(str)],
		/** without key: the table whose primary key it is */
		table: [5, str],
		since: [6, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.text !== undefined) {
				w.field(2)
				w.str(v.text)
				n++
			}
			if (v.values !== undefined) {
				w.field(3)
				w.array(v.values.length)
				for (const item0 of v.values) {
					sqlValue.write(w, item0)
				}
				n++
			}
			if (v.key !== undefined) {
				w.field(4)
				w.array(v.key.length)
				for (const item0 of v.key) {
					w.str(item0)
				}
				n++
			}
			if (v.table !== undefined) {
				w.field(5)
				w.str(v.table)
				n++
			}
			if (v.since !== undefined) {
				w.field(6)
				w.str(v.since)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $text: string | undefined
			let $values: (SqlValue | boolean)[] | undefined
			let $key: string[] | undefined
			let $table: string | undefined
			let $since: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$text = r.str()
						break
					case 3: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$values = items0
						break
					}
					case 4: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$key = items0
						break
					}
					case 5:
						$table = r.str()
						break
					case 6:
						$since = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				handle: $handle,
				text: $text,
				values: $values,
				key: $key,
				table: $table,
				since: $since,
			}
		},
	},
)

/**
 * What moved of an answer since the change before: the rows added and
 * changed as they are now, and the keys of those gone, each key's values in
 * the key's order. With reset, added is the whole answer, and what the client
 * held is to be forgotten. A change past one message goes in parts, each but
 * the last with more; only the first names the columns, and only the last
 * has the tag.
 */
export const SqlChange = message(
	'sql.Change',
	{
		columns: [1, list(str)],
		added: [2, list(list(sqlValue))],
		changed: [3, list(list(sqlValue))],
		gone: [4, list(list(sqlValue))],
		reset: [5, bool],
		tag: [6, str],
		more: [7, bool],
		/** in the first part: the columns whose values gone holds */
		key: [8, list(str)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.columns !== undefined) {
				w.field(1)
				w.array(v.columns.length)
				for (const item0 of v.columns) {
					w.str(item0)
				}
				n++
			}
			if (v.added !== undefined) {
				w.field(2)
				w.array(v.added.length)
				for (const item0 of v.added) {
					w.array(item0.length)
					for (const item1 of item0) {
						sqlValue.write(w, item1)
					}
				}
				n++
			}
			if (v.changed !== undefined) {
				w.field(3)
				w.array(v.changed.length)
				for (const item0 of v.changed) {
					w.array(item0.length)
					for (const item1 of item0) {
						sqlValue.write(w, item1)
					}
				}
				n++
			}
			if (v.gone !== undefined) {
				w.field(4)
				w.array(v.gone.length)
				for (const item0 of v.gone) {
					w.array(item0.length)
					for (const item1 of item0) {
						sqlValue.write(w, item1)
					}
				}
				n++
			}
			if (v.reset !== undefined) {
				w.field(5)
				w.bool(v.reset)
				n++
			}
			if (v.tag !== undefined) {
				w.field(6)
				w.str(v.tag)
				n++
			}
			if (v.more !== undefined) {
				w.field(7)
				w.bool(v.more)
				n++
			}
			if (v.key !== undefined) {
				w.field(8)
				w.array(v.key.length)
				for (const item0 of v.key) {
					w.str(item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $columns: string[] | undefined
			let $added: (SqlValue | boolean)[][] | undefined
			let $changed: (SqlValue | boolean)[][] | undefined
			let $gone: (SqlValue | boolean)[][] | undefined
			let $reset: boolean | undefined
			let $tag: string | undefined
			let $more: boolean | undefined
			let $key: string[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$columns = items0
						break
					}
					case 2: {
						const items0: (SqlValue | boolean)[][] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							const items1: (SqlValue | boolean)[] = []
							for (let i1 = r.array(); i1 > 0; i1--) {
								items1.push(sqlValue.read(r))
							}
							r.leave()
							items0.push(items1)
						}
						r.leave()
						$added = items0
						break
					}
					case 3: {
						const items0: (SqlValue | boolean)[][] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							const items1: (SqlValue | boolean)[] = []
							for (let i1 = r.array(); i1 > 0; i1--) {
								items1.push(sqlValue.read(r))
							}
							r.leave()
							items0.push(items1)
						}
						r.leave()
						$changed = items0
						break
					}
					case 4: {
						const items0: (SqlValue | boolean)[][] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							const items1: (SqlValue | boolean)[] = []
							for (let i1 = r.array(); i1 > 0; i1--) {
								items1.push(sqlValue.read(r))
							}
							r.leave()
							items0.push(items1)
						}
						r.leave()
						$gone = items0
						break
					}
					case 5:
						$reset = r.bool()
						break
					case 6:
						$tag = r.str()
						break
					case 7:
						$more = r.bool()
						break
					case 8: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$key = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				columns: $columns,
				added: $added,
				changed: $changed,
				gone: $gone,
				reset: $reset,
				tag: $tag,
				more: $more,
				key: $key,
			}
		},
	},
)

/**
 * What a transaction expects of a live query: that its answer, read inside
 * the transaction, is the one of this tag still.
 */
export const SqlExpect = message(
	'sql.Expect',
	{
		text: [1, str],
		values: [2, list(sqlValue)],
		tag: [3, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.text !== undefined) {
				w.field(1)
				w.str(v.text)
				n++
			}
			if (v.values !== undefined) {
				w.field(2)
				w.array(v.values.length)
				for (const item0 of v.values) {
					sqlValue.write(w, item0)
				}
				n++
			}
			if (v.tag !== undefined) {
				w.field(3)
				w.str(v.tag)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $text: string | undefined
			let $values: (SqlValue | boolean)[] | undefined
			let $tag: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$text = r.str()
						break
					case 2: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$values = items0
						break
					}
					case 3:
						$tag = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { text: $text, values: $values, tag: $tag }
		},
	},
)

/**
 * Opens a log of the database's, made the first time: entries appended under a
 * key, each key numbering its own from 1. A connection that only reads makes
 * none, and is refused one the file does not hold.
 */
export const SqlLogOpen = message(
	'sql.LogOpen',
	{
		handle: [1, uint],
		/** [a-z0-9][a-z0-9_-]{0,63} */
		log: [2, str],
		/** how long the log keeps an entry, its own, kept in the file; absent changes nothing */
		keep: [3, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.log !== undefined) {
				w.field(2)
				w.str(v.log)
				n++
			}
			if (v.keep !== undefined) {
				w.field(3)
				w.uint(v.keep)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $log: string | undefined
			let $keep: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$log = r.str()
						break
					case 3:
						$keep = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, log: $log, keep: $keep }
		},
	},
)

/**
 * Appends a value under a key. Inside a transaction, as a call of sql.TxCall,
 * it commits with the rows.
 */
export const SqlLogAppend = message(
	'sql.LogAppend',
	{
		/** the handle its open answered */
		log: [1, uint],
		key: [2, str],
		/** its JSON as str, or bytes as bin; always there, no bytes being a value too */
		value: [3, sqlValue],
		/** only while the key's newest entry has this number, 0 for none: a conflict otherwise */
		ifSeq: [4, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.log !== undefined) {
				w.field(1)
				w.uint(v.log)
				n++
			}
			if (v.key !== undefined) {
				w.field(2)
				w.str(v.key)
				n++
			}
			if (v.value !== undefined) {
				w.field(3)
				sqlValue.write(w, v.value)
				n++
			}
			if (v.ifSeq !== undefined) {
				w.field(4)
				w.uint(v.ifSeq)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $log: number | undefined
			let $key: string | undefined
			let $value: SqlValue | boolean | undefined
			let $ifSeq: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$log = r.uint()
						break
					case 2:
						$key = r.str()
						break
					case 3:
						$value = sqlValue.read(r)
						break
					case 4:
						$ifSeq = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { log: $log, key: $key, value: $value, ifSeq: $ifSeq }
		},
	},
)

export const SqlLogAppended = message(
	'sql.LogAppended',
	{
		/** the entry's number, the next of its key */
		seq: [1, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.seq !== undefined) {
				w.field(1)
				w.uint(v.seq)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $seq: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$seq = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { seq: $seq }
		},
	},
)

/**
 * The entries of a key after a number, 0 for the first.
 */
export const SqlLogRead = message(
	'sql.LogRead',
	{
		log: [1, uint],
		key: [2, str],
		after: [3, uint],
		/** sql.log.list: the entries at most, 1000 or past the first a megabyte whatever it says */
		limit: [4, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.log !== undefined) {
				w.field(1)
				w.uint(v.log)
				n++
			}
			if (v.key !== undefined) {
				w.field(2)
				w.str(v.key)
				n++
			}
			if (v.after !== undefined) {
				w.field(3)
				w.uint(v.after)
				n++
			}
			if (v.limit !== undefined) {
				w.field(4)
				w.uint(v.limit)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $log: number | undefined
			let $key: string | undefined
			let $after: number | undefined
			let $limit: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$log = r.uint()
						break
					case 2:
						$key = r.str()
						break
					case 3:
						$after = r.uint()
						break
					case 4:
						$limit = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { log: $log, key: $key, after: $after, limit: $limit }
		},
	},
)

export const SqlLogEntry = message(
	'sql.LogEntry',
	{
		seq: [1, uint],
		at: [2, int],
		value: [3, sqlValue],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.seq !== undefined) {
				w.field(1)
				w.uint(v.seq)
				n++
			}
			if (v.at !== undefined) {
				w.field(2)
				w.int(v.at)
				n++
			}
			if (v.value !== undefined) {
				w.field(3)
				sqlValue.write(w, v.value)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $seq: number | undefined
			let $at: number | undefined
			let $value: SqlValue | boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$seq = r.uint()
						break
					case 2:
						$at = r.int()
						break
					case 3:
						$value = sqlValue.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { seq: $seq, at: $at, value: $value }
		},
	},
)

/**
 * What stands for the entries a log has no more: those after seq follow.
 */
export const SqlLogReset = message(
	'sql.LogReset',
	{
		seq: [1, uint],
		/** what they were compacted to; absent where they were dropped, or none were there */
		state: [2, bin],
		/** the state is bytes; its JSON as UTF-8 when not */
		bytes: [3, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.seq !== undefined) {
				w.field(1)
				w.uint(v.seq)
				n++
			}
			if (v.state !== undefined) {
				w.field(2)
				w.bin(v.state)
				n++
			}
			if (v.bytes !== undefined) {
				w.field(3)
				w.bool(v.bytes)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $seq: number | undefined
			let $state: Uint8Array | undefined
			let $bytes: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$seq = r.uint()
						break
					case 2:
						$state = r.bytes()
						break
					case 3:
						$bytes = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { seq: $seq, state: $state, bytes: $bytes }
		},
	},
)

/**
 * Entries of a key in their order. A reset comes before them, where what was
 * asked for is not all there. A tail gives a state past one message in parts,
 * each but the last with more, the last with the entries.
 */
export const SqlLogPage = message(
	'sql.LogPage',
	{
		entries: [1, list(SqlLogEntry)],
		/** sql.log.list: the next page's after; absent once this holds the newest */
		next: [2, uint],
		/** the number of the key's newest entry; 0 before the first */
		newest: [3, uint],
		reset: [4, SqlLogReset],
		more: [5, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.entries !== undefined) {
				w.field(1)
				w.array(v.entries.length)
				for (const item0 of v.entries) {
					SqlLogEntry.write(w, item0)
				}
				n++
			}
			if (v.next !== undefined) {
				w.field(2)
				w.uint(v.next)
				n++
			}
			if (v.newest !== undefined) {
				w.field(3)
				w.uint(v.newest)
				n++
			}
			if (v.reset !== undefined) {
				w.field(4)
				SqlLogReset.write(w, v.reset)
				n++
			}
			if (v.more !== undefined) {
				w.field(5)
				w.bool(v.more)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $entries: Read<typeof SqlLogEntry.fields>[] | undefined
			let $next: number | undefined
			let $newest: number | undefined
			let $reset: Read<typeof SqlLogReset.fields> | undefined
			let $more: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof SqlLogEntry.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SqlLogEntry.read(r))
						}
						r.leave()
						$entries = items0
						break
					}
					case 2:
						$next = r.uint()
						break
					case 3:
						$newest = r.uint()
						break
					case 4:
						$reset = SqlLogReset.read(r)
						break
					case 5:
						$more = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { entries: $entries, next: $next, newest: $newest, reset: $reset, more: $more }
		},
	},
)

/**
 * Puts a state in the place of the entries it was made of: a conflict when
 * the key was compacted since they were read.
 */
export const SqlLogCompact = message(
	'sql.LogCompact',
	{
		log: [1, uint],
		key: [2, str],
		/** the seq of the reset the entries were read with, 0 without one */
		began: [3, uint],
		/** the last entry the state holds */
		through: [4, uint],
		/** as an entry's value */
		state: [5, sqlValue],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.log !== undefined) {
				w.field(1)
				w.uint(v.log)
				n++
			}
			if (v.key !== undefined) {
				w.field(2)
				w.str(v.key)
				n++
			}
			if (v.began !== undefined) {
				w.field(3)
				w.uint(v.began)
				n++
			}
			if (v.through !== undefined) {
				w.field(4)
				w.uint(v.through)
				n++
			}
			if (v.state !== undefined) {
				w.field(5)
				sqlValue.write(w, v.state)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $log: number | undefined
			let $key: string | undefined
			let $began: number | undefined
			let $through: number | undefined
			let $state: SqlValue | boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$log = r.uint()
						break
					case 2:
						$key = r.str()
						break
					case 3:
						$began = r.uint()
						break
					case 4:
						$through = r.uint()
						break
					case 5:
						$state = sqlValue.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { log: $log, key: $key, began: $began, through: $through, state: $state }
		},
	},
)

/**
 * Deletes every entry of a key and its state in one commit. Inside a
 * transaction, as a call of sql.TxCall, it commits with the rows.
 */
export const SqlLogDelete = message(
	'sql.LogDelete',
	{
		log: [1, uint],
		key: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.log !== undefined) {
				w.field(1)
				w.uint(v.log)
				n++
			}
			if (v.key !== undefined) {
				w.field(2)
				w.str(v.key)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $log: number | undefined
			let $key: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$log = r.uint()
						break
					case 2:
						$key = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { log: $log, key: $key }
		},
	},
)

export const SqlLogDrop = message(
	'sql.LogDrop',
	{
		handle: [1, uint],
		log: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.log !== undefined) {
				w.field(2)
				w.str(v.log)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $log: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$log = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, log: $log }
		},
	},
)

export const SqlDropped = message(
	'sql.Dropped',
	{
		/** whether there was one */
		dropped: [1, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.dropped !== undefined) {
				w.field(1)
				w.bool(v.dropped)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $dropped: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$dropped = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { dropped: $dropped }
		},
	},
)

/**
 * Follows a table, and reads its changes: a log its own triggers write.
 */
export const SqlTableFollow = message(
	'sql.TableFollow',
	{
		handle: [1, uint],
		table: [2, str],
		/** as a log's */
		keep: [3, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.table !== undefined) {
				w.field(2)
				w.str(v.table)
				n++
			}
			if (v.keep !== undefined) {
				w.field(3)
				w.uint(v.keep)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $table: string | undefined
			let $keep: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$table = r.str()
						break
					case 3:
						$keep = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, table: $table, keep: $keep }
		},
	},
)

export const SqlTableRead = message(
	'sql.TableRead',
	{
		/** the handle its follow answered */
		changes: [1, uint],
		after: [2, uint],
		/** as sql.LogRead's */
		limit: [3, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.changes !== undefined) {
				w.field(1)
				w.uint(v.changes)
				n++
			}
			if (v.after !== undefined) {
				w.field(2)
				w.uint(v.after)
				n++
			}
			if (v.limit !== undefined) {
				w.field(3)
				w.uint(v.limit)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $changes: number | undefined
			let $after: number | undefined
			let $limit: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$changes = r.uint()
						break
					case 2:
						$after = r.uint()
						break
					case 3:
						$limit = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { changes: $changes, after: $after, limit: $limit }
		},
	},
)

export const SqlTableChange = message(
	'sql.TableChange',
	{
		seq: [1, uint],
		/** insert, update or delete */
		op: [2, str],
		/** the row's primary key's values, in the key's order */
		key: [3, list(sqlValue)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.seq !== undefined) {
				w.field(1)
				w.uint(v.seq)
				n++
			}
			if (v.op !== undefined) {
				w.field(2)
				w.str(v.op)
				n++
			}
			if (v.key !== undefined) {
				w.field(3)
				w.array(v.key.length)
				for (const item0 of v.key) {
					sqlValue.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $seq: number | undefined
			let $op: string | undefined
			let $key: (SqlValue | boolean)[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$seq = r.uint()
						break
					case 2:
						$op = r.str()
						break
					case 3: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$key = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { seq: $seq, op: $op, key: $key }
		},
	},
)

/**
 * A table's changes in their order. With reset, those asked for are not all
 * there, and these come after the number it gives.
 */
export const SqlTableChanges = message(
	'sql.TableChanges',
	{
		changes: [1, list(SqlTableChange)],
		next: [2, uint],
		newest: [3, uint],
		reset: [4, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.changes !== undefined) {
				w.field(1)
				w.array(v.changes.length)
				for (const item0 of v.changes) {
					SqlTableChange.write(w, item0)
				}
				n++
			}
			if (v.next !== undefined) {
				w.field(2)
				w.uint(v.next)
				n++
			}
			if (v.newest !== undefined) {
				w.field(3)
				w.uint(v.newest)
				n++
			}
			if (v.reset !== undefined) {
				w.field(4)
				w.uint(v.reset)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $changes: Read<typeof SqlTableChange.fields>[] | undefined
			let $next: number | undefined
			let $newest: number | undefined
			let $reset: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof SqlTableChange.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SqlTableChange.read(r))
						}
						r.leave()
						$changes = items0
						break
					}
					case 2:
						$next = r.uint()
						break
					case 3:
						$newest = r.uint()
						break
					case 4:
						$reset = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { changes: $changes, next: $next, newest: $newest, reset: $reset }
		},
	},
)

export const SqlTableUnfollow = message(
	'sql.TableUnfollow',
	{
		handle: [1, uint],
		table: [2, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.table !== undefined) {
				w.field(2)
				w.str(v.table)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $table: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$table = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, table: $table }
		},
	},
)

/**
 * Has everything the transaction changes from here on be taken back for as
 * long as keep says. A call of sql.TxCall alone; asked twice in a
 * transaction, it answers the same id, kept for the longer of the two.
 */
export const SqlUndoable = message(
	'sql.Undoable',
	{
		keep: [1, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.keep !== undefined) {
				w.field(1)
				w.uint(v.keep)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $keep: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$keep = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { keep: $keep }
		},
	},
)

export const SqlUndoId = message(
	'sql.UndoId',
	{
		/** what sql.undo takes */
		undo: [1, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.undo !== undefined) {
				w.field(1)
				w.str(v.undo)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $undo: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$undo = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { undo: $undo }
		},
	},
)

/**
 * Takes back what a transaction changed, in a transaction of its own: a
 * column goes back if it still holds what the transaction left there, a row it
 * inserted goes if nobody touched it, and one it deleted comes back. An id
 * whose time ran out is not_found.
 */
export const SqlUndo = message(
	'sql.Undo',
	{
		handle: [1, uint],
		undo: [2, str],
		/** all of it or none: a conflict when anything was changed since */
		ifUnchanged: [3, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.undo !== undefined) {
				w.field(2)
				w.str(v.undo)
				n++
			}
			if (v.ifUnchanged !== undefined) {
				w.field(3)
				w.bool(v.ifUnchanged)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $undo: string | undefined
			let $ifUnchanged: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$undo = r.str()
						break
					case 3:
						$ifUnchanged = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, undo: $undo, ifUnchanged: $ifUnchanged }
		},
	},
)

/**
 * A row that stayed, in whole or in the columns somebody changed since.
 */
export const SqlSkipped = message(
	'sql.Skipped',
	{
		table: [1, str],
		/** its primary key's values in the key's order, or its rowid */
		key: [2, list(sqlValue)],
		/** none when the row as a whole cannot go back */
		columns: [3, list(str)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.table !== undefined) {
				w.field(1)
				w.str(v.table)
				n++
			}
			if (v.key !== undefined) {
				w.field(2)
				w.array(v.key.length)
				for (const item0 of v.key) {
					sqlValue.write(w, item0)
				}
				n++
			}
			if (v.columns !== undefined) {
				w.field(3)
				w.array(v.columns.length)
				for (const item0 of v.columns) {
					w.str(item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $table: string | undefined
			let $key: (SqlValue | boolean)[] | undefined
			let $columns: string[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$table = r.str()
						break
					case 2: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$key = items0
						break
					}
					case 3: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$columns = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { table: $table, key: $key, columns: $columns }
		},
	},
)

/**
 * What an undo took back: nothing, and no redo, at the second of one id.
 */
export const SqlUndone = message(
	'sql.Undone',
	{
		/** the rows that went back */
		undone: [1, uint],
		skipped: [2, list(SqlSkipped)],
		/** takes this undo back; absent when it changed nothing */
		redo: [3, str],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.undone !== undefined) {
				w.field(1)
				w.uint(v.undone)
				n++
			}
			if (v.skipped !== undefined) {
				w.field(2)
				w.array(v.skipped.length)
				for (const item0 of v.skipped) {
					SqlSkipped.write(w, item0)
				}
				n++
			}
			if (v.redo !== undefined) {
				w.field(3)
				w.str(v.redo)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $undone: number | undefined
			let $skipped: Read<typeof SqlSkipped.fields>[] | undefined
			let $redo: string | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$undone = r.uint()
						break
					case 2: {
						const items0: Read<typeof SqlSkipped.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SqlSkipped.read(r))
						}
						r.leave()
						$skipped = items0
						break
					}
					case 3:
						$redo = r.str()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { undone: $undone, skipped: $skipped, redo: $redo }
		},
	},
)

/**
 * What a transaction did to a row: insert, update or delete in op, with the
 * columns an update changed, or the whole row. A row that ended as it began
 * is not among them.
 */
export const SqlRowChange = message(
	'sql.RowChange',
	{
		table: [1, str],
		key: [2, list(sqlValue)],
		/** insert, update or delete */
		op: [3, str],
		columns: [4, list(str)],
		/** absent for an insert */
		before: [5, list(sqlValue)],
		/** absent for a delete */
		after: [6, list(sqlValue)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.table !== undefined) {
				w.field(1)
				w.str(v.table)
				n++
			}
			if (v.key !== undefined) {
				w.field(2)
				w.array(v.key.length)
				for (const item0 of v.key) {
					sqlValue.write(w, item0)
				}
				n++
			}
			if (v.op !== undefined) {
				w.field(3)
				w.str(v.op)
				n++
			}
			if (v.columns !== undefined) {
				w.field(4)
				w.array(v.columns.length)
				for (const item0 of v.columns) {
					w.str(item0)
				}
				n++
			}
			if (v.before !== undefined) {
				w.field(5)
				w.array(v.before.length)
				for (const item0 of v.before) {
					sqlValue.write(w, item0)
				}
				n++
			}
			if (v.after !== undefined) {
				w.field(6)
				w.array(v.after.length)
				for (const item0 of v.after) {
					sqlValue.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $table: string | undefined
			let $key: (SqlValue | boolean)[] | undefined
			let $op: string | undefined
			let $columns: string[] | undefined
			let $before: (SqlValue | boolean)[] | undefined
			let $after: (SqlValue | boolean)[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$table = r.str()
						break
					case 2: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$key = items0
						break
					}
					case 3:
						$op = r.str()
						break
					case 4: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$columns = items0
						break
					}
					case 5: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$before = items0
						break
					}
					case 6: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$after = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				table: $table,
				key: $key,
				op: $op,
				columns: $columns,
				before: $before,
				after: $after,
			}
		},
	},
)

export const SqlRowChanges = message(
	'sql.RowChanges',
	{
		changes: [1, list(SqlRowChange)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.changes !== undefined) {
				w.field(1)
				w.array(v.changes.length)
				for (const item0 of v.changes) {
					SqlRowChange.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $changes: Read<typeof SqlRowChange.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof SqlRowChange.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SqlRowChange.read(r))
						}
						r.leave()
						$changes = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { changes: $changes }
		},
	},
)

export const SqlTracked = message(
	'sql.Tracked',
	{
		table: [1, str],
		/** its version column */
		version: [2, str],
		history: [3, SqlHistory],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.table !== undefined) {
				w.field(1)
				w.str(v.table)
				n++
			}
			if (v.version !== undefined) {
				w.field(2)
				w.str(v.version)
				n++
			}
			if (v.history !== undefined) {
				w.field(3)
				SqlHistory.write(w, v.history)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $table: string | undefined
			let $version: string | undefined
			let $history: Read<typeof SqlHistory.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$table = r.str()
						break
					case 2:
						$version = r.str()
						break
					case 3:
						$history = SqlHistory.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { table: $table, version: $version, history: $history }
		},
	},
)

/**
 * A part of the list of a mirror's call inside a transaction, which one
 * message does not carry: its rows, of the first part's columns, and its keys
 * to mark gone. The sql.mirror or sql.mirror.diff that names parts by the
 * same number takes them, and ends them; a part that fails ends them too.
 */
export const SqlMirrorPart = message(
	'sql.MirrorPart',
	{
		/** a number of the client's own, one a call */
		parts: [1, uint],
		rows: [2, SqlRows],
		goneKeys: [3, list(list(sqlValue))],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.parts !== undefined) {
				w.field(1)
				w.uint(v.parts)
				n++
			}
			if (v.rows !== undefined) {
				w.field(2)
				SqlRows.write(w, v.rows)
				n++
			}
			if (v.goneKeys !== undefined) {
				w.field(3)
				w.array(v.goneKeys.length)
				for (const item0 of v.goneKeys) {
					w.array(item0.length)
					for (const item1 of item0) {
						sqlValue.write(w, item1)
					}
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $parts: number | undefined
			let $rows: Read<typeof SqlRows.fields> | undefined
			let $goneKeys: (SqlValue | boolean)[][] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$parts = r.uint()
						break
					case 2:
						$rows = SqlRows.read(r)
						break
					case 3: {
						const items0: (SqlValue | boolean)[][] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							const items1: (SqlValue | boolean)[] = []
							for (let i1 = r.array(); i1 > 0; i1--) {
								items1.push(sqlValue.read(r))
							}
							r.leave()
							items0.push(items1)
						}
						r.leave()
						$goneKeys = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { parts: $parts, rows: $rows, goneKeys: $goneKeys }
		},
	},
)

/**
 * Copies a database whole, as it stands at one moment, under a name the store
 * does not hold, conflict otherwise, and opens the copy. It lies in local/,
 * in no backup and no node's to copy, unless backup says; its queues' workers
 * take no job unless runJobs does.
 */
export const SqlFork = message(
	'sql.Fork',
	{
		handle: [1, uint],
		name: [2, str],
		/** the store removes it once it is this old; kept until dropped when absent */
		ttl: [3, uint],
		backup: [4, bool],
		runJobs: [5, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.name !== undefined) {
				w.field(2)
				w.str(v.name)
				n++
			}
			if (v.ttl !== undefined) {
				w.field(3)
				w.uint(v.ttl)
				n++
			}
			if (v.backup !== undefined) {
				w.field(4)
				w.bool(v.backup)
				n++
			}
			if (v.runJobs !== undefined) {
				w.field(5)
				w.bool(v.runJobs)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $name: string | undefined
			let $ttl: number | undefined
			let $backup: boolean | undefined
			let $runJobs: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$name = r.str()
						break
					case 3:
						$ttl = r.uint()
						break
					case 4:
						$backup = r.bool()
						break
					case 5:
						$runJobs = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, name: $name, ttl: $ttl, backup: $backup, runJobs: $runJobs }
		},
	},
)

/**
 * A fork, by its handle: any other database is invalid, and stays.
 */
export const SqlDropFork = message(
	'sql.DropFork',
	{
		handle: [1, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle }
		},
	},
)

/**
 * Opens a set of files by name, made the first time.
 */
export const BlobsOpen = message(
	'blobs.Open',
	{
		/** [a-z0-9][a-z0-9_-]{0,63} */
		name: [1, str],
		/** the term of every file written without its own */
		ttl: [2, uint],
		/** the largest file a write may leave */
		maxFileSize: [3, uint],
		/** a database's handle: the files live in its file, and put, head, delete, copy, rename, list and clear join its transactions; blobs.db when absent */
		database: [4, uint],
		/** the term of every file written without its own, from its last get or head; never beside ttl */
		idle: [5, uint],
		/** the set's ceiling, kept in the set: an open with another is a conflict */
		maxSize: [6, uint],
		/** evict or refuse, what a write past the ceiling does; kept with it */
		whenFull: [7, str],
		/** the most a write through this handle may grow a folder directly in the set to, its files and its reservations together */
		maxFolderSize: [8, uint],
		/** keeps the files' bytes in a bucket; a connection that came with a token names none, and reaches the one its server was given for the set */
		s3: [9, BlobsS3],
		/** how many getOrCreates of the set run their function at once for this handle, every client's counted */
		builds: [10, BlobsBuilds],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.ttl !== undefined) {
				w.field(2)
				w.uint(v.ttl)
				n++
			}
			if (v.maxFileSize !== undefined) {
				w.field(3)
				w.uint(v.maxFileSize)
				n++
			}
			if (v.database !== undefined) {
				w.field(4)
				w.uint(v.database)
				n++
			}
			if (v.idle !== undefined) {
				w.field(5)
				w.uint(v.idle)
				n++
			}
			if (v.maxSize !== undefined) {
				w.field(6)
				w.uint(v.maxSize)
				n++
			}
			if (v.whenFull !== undefined) {
				w.field(7)
				w.str(v.whenFull)
				n++
			}
			if (v.maxFolderSize !== undefined) {
				w.field(8)
				w.uint(v.maxFolderSize)
				n++
			}
			if (v.s3 !== undefined) {
				w.field(9)
				BlobsS3.write(w, v.s3)
				n++
			}
			if (v.builds !== undefined) {
				w.field(10)
				BlobsBuilds.write(w, v.builds)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $ttl: number | undefined
			let $maxFileSize: number | undefined
			let $database: number | undefined
			let $idle: number | undefined
			let $maxSize: number | undefined
			let $whenFull: string | undefined
			let $maxFolderSize: number | undefined
			let $s3: Read<typeof BlobsS3.fields> | undefined
			let $builds: Read<typeof BlobsBuilds.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2:
						$ttl = r.uint()
						break
					case 3:
						$maxFileSize = r.uint()
						break
					case 4:
						$database = r.uint()
						break
					case 5:
						$idle = r.uint()
						break
					case 6:
						$maxSize = r.uint()
						break
					case 7:
						$whenFull = r.str()
						break
					case 8:
						$maxFolderSize = r.uint()
						break
					case 9:
						$s3 = BlobsS3.read(r)
						break
					case 10:
						$builds = BlobsBuilds.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				ttl: $ttl,
				maxFileSize: $maxFileSize,
				database: $database,
				idle: $idle,
				maxSize: $maxSize,
				whenFull: $whenFull,
				maxFolderSize: $maxFolderSize,
				s3: $s3,
				builds: $builds,
			}
		},
	},
)

/**
 * A getOrCreate's answer. As the server's RESPONSE·END: the file at the path,
 * its bytes when they fit one message, as a get's. As the RESPONSE alone:
 * the run is the client's, which writes its function's result with a put or
 * an upload whose fill names this stream, then sends a blobs.Filled as its
 * last DATA, with the failure when the function or the write failed, which
 * every call that waited for the run then gets. The server's DATA·END,
 * empty, follows.
 */
export const BlobsFilled = message(
	'blobs.Filled',
	{
		info: [1, BlobsInfo],
		bytes: [2, bin],
		failure: [3, Failure],
		/** the file was made from another input, and a new one is to be made */
		stale: [4, bool],
		/** the client makes the new one in the background */
		refresh: [5, bool],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.info !== undefined) {
				w.field(1)
				BlobsInfo.write(w, v.info)
				n++
			}
			if (v.bytes !== undefined) {
				w.field(2)
				w.bin(v.bytes)
				n++
			}
			if (v.failure !== undefined) {
				w.field(3)
				Failure.write(w, v.failure)
				n++
			}
			if (v.stale !== undefined) {
				w.field(4)
				w.bool(v.stale)
				n++
			}
			if (v.refresh !== undefined) {
				w.field(5)
				w.bool(v.refresh)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $info: Read<typeof BlobsInfo.fields> | undefined
			let $bytes: Uint8Array | undefined
			let $failure: Read<typeof Failure.fields> | undefined
			let $stale: boolean | undefined
			let $refresh: boolean | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$info = BlobsInfo.read(r)
						break
					case 2:
						$bytes = r.bytes()
						break
					case 3:
						$failure = Failure.read(r)
						break
					case 4:
						$stale = r.bool()
						break
					case 5:
						$refresh = r.bool()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { info: $info, bytes: $bytes, failure: $failure, stale: $stale, refresh: $refresh }
		},
	},
)

/**
 * What a subscription receives at once: how many it missed since its last
 * batch, then messages in the order they were released.
 */
export const ChannelsBatch = message(
	'channels.Batch',
	{
		/** lost because it fell behind its branch's log */
		missed: [1, uint],
		messages: [2, list(ChannelsMessage)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.missed !== undefined) {
				w.field(1)
				w.uint(v.missed)
				n++
			}
			if (v.messages !== undefined) {
				w.field(2)
				w.array(v.messages.length)
				for (const item0 of v.messages) {
					ChannelsMessage.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $missed: number | undefined
			let $messages: Read<typeof ChannelsMessage.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$missed = r.uint()
						break
					case 2: {
						const items0: Read<typeof ChannelsMessage.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(ChannelsMessage.read(r))
						}
						r.leave()
						$messages = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { missed: $missed, messages: $messages }
		},
	},
)

/**
 * A value a setting was given, and where it came from.
 */
export const ConfigGiven = message(
	'config.Given',
	{
		/** as JSON, a span spelled, a secret as *** */
		value: [1, str],
		from: [2, ConfigOrigin],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.value !== undefined) {
				w.field(1)
				w.str(v.value)
				n++
			}
			if (v.from !== undefined) {
				w.field(2)
				ConfigOrigin.write(w, v.from)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $value: string | undefined
			let $from: Read<typeof ConfigOrigin.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$value = r.str()
						break
					case 2:
						$from = ConfigOrigin.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { value: $value, from: $from }
		},
	},
)

/**
 * A call on one key of a handle's branch.
 */
export const KvCall = message(
	'kv.Call',
	{
		handle: [1, uint],
		/** the branch's owners, outermost first; the bucket's root when empty */
		under: [2, list(key)],
		key: [3, key],
		/** what a set or a create writes */
		value: [4, kvValue],
		/** the expiry a write gives, or how long a pause lasts, from now */
		ttl: [5, uint],
		/** the expiry a write gives, or when a pause ends, as a time; a pause takes one of the two */
		expiresAt: [6, int],
		/** the version the key must still be at */
		ifVersion: [7, bin],
		/** what a counter adds; the requests or uses a limit is asked for, the uses a charge counts, 1 when absent */
		n: [8, int64],
		/** the JSON a once's answer is made from: one made from another is a conflict, kept or still being made */
		input: [9, bin],
		/** the windows a refund's uses were counted in, as an allow or a charge answered them, their names and resets alone; every window there is now when empty */
		windows: [10, list(KvWindowUse)],
		/** how long an allow of a rate limit waits for its turn in the key's line; not at all when absent */
		wait: [11, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.under !== undefined) {
				w.field(2)
				w.array(v.under.length)
				for (const item0 of v.under) {
					key.write(w, item0)
				}
				n++
			}
			if (v.key !== undefined) {
				w.field(3)
				key.write(w, v.key)
				n++
			}
			if (v.value !== undefined) {
				w.field(4)
				kvValue.write(w, v.value)
				n++
			}
			if (v.ttl !== undefined) {
				w.field(5)
				w.uint(v.ttl)
				n++
			}
			if (v.expiresAt !== undefined) {
				w.field(6)
				w.int(v.expiresAt)
				n++
			}
			if (v.ifVersion !== undefined) {
				w.field(7)
				w.bin(v.ifVersion)
				n++
			}
			if (v.n !== undefined) {
				w.field(8)
				w.int(v.n)
				n++
			}
			if (v.input !== undefined) {
				w.field(9)
				w.bin(v.input)
				n++
			}
			if (v.windows !== undefined) {
				w.field(10)
				w.array(v.windows.length)
				for (const item0 of v.windows) {
					KvWindowUse.write(w, item0)
				}
				n++
			}
			if (v.wait !== undefined) {
				w.field(11)
				w.uint(v.wait)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $under: (string | Uint8Array)[] | undefined
			let $key: string | Uint8Array | undefined
			let $value: Raw | undefined
			let $ttl: number | undefined
			let $expiresAt: number | undefined
			let $ifVersion: Uint8Array | undefined
			let $n: bigint | undefined
			let $input: Uint8Array | undefined
			let $windows: Read<typeof KvWindowUse.fields>[] | undefined
			let $wait: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: (string | Uint8Array)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(key.read(r))
						}
						r.leave()
						$under = items0
						break
					}
					case 3:
						$key = key.read(r)
						break
					case 4:
						$value = kvValue.read(r)
						break
					case 5:
						$ttl = r.uint()
						break
					case 6:
						$expiresAt = r.int()
						break
					case 7:
						$ifVersion = r.bytes()
						break
					case 8:
						$n = r.int64()
						break
					case 9:
						$input = r.bytes()
						break
					case 10: {
						const items0: Read<typeof KvWindowUse.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(KvWindowUse.read(r))
						}
						r.leave()
						$windows = items0
						break
					}
					case 11:
						$wait = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				handle: $handle,
				under: $under,
				key: $key,
				value: $value,
				ttl: $ttl,
				expiresAt: $expiresAt,
				ifVersion: $ifVersion,
				n: $n,
				input: $input,
				windows: $windows,
				wait: $wait,
			}
		},
	},
)

/**
 * One write of a transaction: the method it is, and its call.
 */
export const KvOp = message(
	'kv.Op',
	{
		/** kv.set, kv.create, kv.take, kv.delete, kv.expire, kv.clear or kv.counters.add */
		method: [1, uint],
		call: [2, KvCall],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.method !== undefined) {
				w.field(1)
				w.uint(v.method)
				n++
			}
			if (v.call !== undefined) {
				w.field(2)
				KvCall.write(w, v.call)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $method: number | undefined
			let $call: Read<typeof KvCall.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$method = r.uint()
						break
					case 2:
						$call = KvCall.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { method: $method, call: $call }
		},
	},
)

/**
 * A transaction across the wire: its reads' checks, then its writes, all
 * applied or none. A failed check or write names its place in what.
 */
export const KvTx = message(
	'kv.Tx',
	{
		checks: [1, list(KvCheck)],
		writes: [2, list(KvOp)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.checks !== undefined) {
				w.field(1)
				w.array(v.checks.length)
				for (const item0 of v.checks) {
					KvCheck.write(w, item0)
				}
				n++
			}
			if (v.writes !== undefined) {
				w.field(2)
				w.array(v.writes.length)
				for (const item0 of v.writes) {
					KvOp.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $checks: Read<typeof KvCheck.fields>[] | undefined
			let $writes: Read<typeof KvOp.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof KvCheck.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(KvCheck.read(r))
						}
						r.leave()
						$checks = items0
						break
					}
					case 2: {
						const items0: Read<typeof KvOp.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(KvOp.read(r))
						}
						r.leave()
						$writes = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { checks: $checks, writes: $writes }
		},
	},
)

/**
 * What a call would read, and the store's memory where its answer is more than that holds.
 */
export const MetricsPlan = message(
	'metrics.Plan',
	{
		series: [1, uint],
		bytes: [2, uint],
		decoded: [3, uint],
		exceeds: [4, MetricsExceeds],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.series !== undefined) {
				w.field(1)
				w.uint(v.series)
				n++
			}
			if (v.bytes !== undefined) {
				w.field(2)
				w.uint(v.bytes)
				n++
			}
			if (v.decoded !== undefined) {
				w.field(3)
				w.uint(v.decoded)
				n++
			}
			if (v.exceeds !== undefined) {
				w.field(4)
				MetricsExceeds.write(w, v.exceeds)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $series: number | undefined
			let $bytes: number | undefined
			let $decoded: number | undefined
			let $exceeds: Read<typeof MetricsExceeds.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$series = r.uint()
						break
					case 2:
						$bytes = r.uint()
						break
					case 3:
						$decoded = r.uint()
						break
					case 4:
						$exceeds = MetricsExceeds.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { series: $series, bytes: $bytes, decoded: $decoded, exceeds: $exceeds }
		},
	},
)

/**
 * A row for each span of every and each value of the keys of by.
 */
export const RecordsAggregateAsked = message(
	'records.AggregateAsked',
	{
		query: [1, RecordsQuery],
		every: [2, uint],
		by: [3, list(str)],
		stats: [4, list(str)],
		distinct: [5, list(str)],
		/** day, week or month: rows of a calendar in timeZone, in place of every */
		calendar: [6, str],
		/** an IANA name, UTC among them, which calendar takes */
		timeZone: [7, str],
		/** a row for every span of the range the stream keeps, an empty one counting 0 */
		fill: [8, bool],
		/** the percentiles of each field's numbers */
		percentiles: [9, names(RecordsPercents)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.query !== undefined) {
				w.field(1)
				RecordsQuery.write(w, v.query)
				n++
			}
			if (v.every !== undefined) {
				w.field(2)
				w.uint(v.every)
				n++
			}
			if (v.by !== undefined) {
				w.field(3)
				w.array(v.by.length)
				for (const item0 of v.by) {
					w.str(item0)
				}
				n++
			}
			if (v.stats !== undefined) {
				w.field(4)
				w.array(v.stats.length)
				for (const item0 of v.stats) {
					w.str(item0)
				}
				n++
			}
			if (v.distinct !== undefined) {
				w.field(5)
				w.array(v.distinct.length)
				for (const item0 of v.distinct) {
					w.str(item0)
				}
				n++
			}
			if (v.calendar !== undefined) {
				w.field(6)
				w.str(v.calendar)
				n++
			}
			if (v.timeZone !== undefined) {
				w.field(7)
				w.str(v.timeZone)
				n++
			}
			if (v.fill !== undefined) {
				w.field(8)
				w.bool(v.fill)
				n++
			}
			if (v.percentiles !== undefined) {
				w.field(9)
				writeNames(w, v.percentiles, RecordsPercents.write)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $query: Read<typeof RecordsQuery.fields> | undefined
			let $every: number | undefined
			let $by: string[] | undefined
			let $stats: string[] | undefined
			let $distinct: string[] | undefined
			let $calendar: string | undefined
			let $timeZone: string | undefined
			let $fill: boolean | undefined
			let $percentiles: Record<string, Read<typeof RecordsPercents.fields>> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$query = RecordsQuery.read(r)
						break
					case 2:
						$every = r.uint()
						break
					case 3: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$by = items0
						break
					}
					case 4: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$stats = items0
						break
					}
					case 5: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$distinct = items0
						break
					}
					case 6:
						$calendar = r.str()
						break
					case 7:
						$timeZone = r.str()
						break
					case 8:
						$fill = r.bool()
						break
					case 9:
						$percentiles = readNames(r, RecordsPercents.read)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				query: $query,
				every: $every,
				by: $by,
				stats: $stats,
				distinct: $distinct,
				calendar: $calendar,
				timeZone: $timeZone,
				fill: $fill,
				percentiles: $percentiles,
			}
		},
	},
)

/**
 * Opens an index, made the first time; one that holds other settings is
 * changed to these, as docs/search/tables-many-and-rebuilds.md has it. A read
 * connection opens an index only as it is. With a database, the index
 * follows a table of it: its fields and filters are columns.
 */
export const SearchOpen = message(
	'search.Open',
	{
		/** [a-z0-9][a-z0-9_-]{0,63} */
		name: [1, str],
		/** in order; none for a document that is its own text */
		fields: [2, list(SearchField)],
		/** the fields a search may filter by */
		filters: [3, list(str)],
		/** on when absent */
		typoTolerance: [4, bool],
		/** the vectors' dimensions; none for an index without vectors */
		dimensions: [5, uint],
		/** above 0 and below 1; exact when absent */
		recall: [6, float],
		/** 0.5 when absent */
		vectorWeight: [7, float],
		rerank: [8, bool],
		/** a change that needs reading again waits for reindex */
		manual: [9, bool],
		/** reads the index again beside itself */
		reindex: [10, bool],
		/** a database's handle: the index follows a table in its file */
		database: [11, uint],
		/** the table a database's index follows */
		table: [12, str],
		/** the table's column of unique values; its primary key when absent */
		key: [13, str],
		/** the column of each row's vector, a blob of little-endian floats */
		vectorColumn: [14, str],
		/** the keyboard layouts its readers type with: ru and en, or none */
		layouts: [15, list(str)],
		/** a key of several columns, in place of key: their values unique together */
		keys: [16, list(str)],
		/** each short form, one word, with the phrase of 1 to 8 words it stands for */
		synonyms: [17, names(str)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.name !== undefined) {
				w.field(1)
				w.str(v.name)
				n++
			}
			if (v.fields !== undefined) {
				w.field(2)
				w.array(v.fields.length)
				for (const item0 of v.fields) {
					SearchField.write(w, item0)
				}
				n++
			}
			if (v.filters !== undefined) {
				w.field(3)
				w.array(v.filters.length)
				for (const item0 of v.filters) {
					w.str(item0)
				}
				n++
			}
			if (v.typoTolerance !== undefined) {
				w.field(4)
				w.bool(v.typoTolerance)
				n++
			}
			if (v.dimensions !== undefined) {
				w.field(5)
				w.uint(v.dimensions)
				n++
			}
			if (v.recall !== undefined) {
				w.field(6)
				w.float(v.recall)
				n++
			}
			if (v.vectorWeight !== undefined) {
				w.field(7)
				w.float(v.vectorWeight)
				n++
			}
			if (v.rerank !== undefined) {
				w.field(8)
				w.bool(v.rerank)
				n++
			}
			if (v.manual !== undefined) {
				w.field(9)
				w.bool(v.manual)
				n++
			}
			if (v.reindex !== undefined) {
				w.field(10)
				w.bool(v.reindex)
				n++
			}
			if (v.database !== undefined) {
				w.field(11)
				w.uint(v.database)
				n++
			}
			if (v.table !== undefined) {
				w.field(12)
				w.str(v.table)
				n++
			}
			if (v.key !== undefined) {
				w.field(13)
				w.str(v.key)
				n++
			}
			if (v.vectorColumn !== undefined) {
				w.field(14)
				w.str(v.vectorColumn)
				n++
			}
			if (v.layouts !== undefined) {
				w.field(15)
				w.array(v.layouts.length)
				for (const item0 of v.layouts) {
					w.str(item0)
				}
				n++
			}
			if (v.keys !== undefined) {
				w.field(16)
				w.array(v.keys.length)
				for (const item0 of v.keys) {
					w.str(item0)
				}
				n++
			}
			if (v.synonyms !== undefined) {
				w.field(17)
				writeNames(w, v.synonyms, str.write)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $name: string | undefined
			let $fields: Read<typeof SearchField.fields>[] | undefined
			let $filters: string[] | undefined
			let $typoTolerance: boolean | undefined
			let $dimensions: number | undefined
			let $recall: number | undefined
			let $vectorWeight: number | undefined
			let $rerank: boolean | undefined
			let $manual: boolean | undefined
			let $reindex: boolean | undefined
			let $database: number | undefined
			let $table: string | undefined
			let $key: string | undefined
			let $vectorColumn: string | undefined
			let $layouts: string[] | undefined
			let $keys: string[] | undefined
			let $synonyms: Record<string, string> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$name = r.str()
						break
					case 2: {
						const items0: Read<typeof SearchField.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SearchField.read(r))
						}
						r.leave()
						$fields = items0
						break
					}
					case 3: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$filters = items0
						break
					}
					case 4:
						$typoTolerance = r.bool()
						break
					case 5:
						$dimensions = r.uint()
						break
					case 6:
						$recall = r.float()
						break
					case 7:
						$vectorWeight = r.float()
						break
					case 8:
						$rerank = r.bool()
						break
					case 9:
						$manual = r.bool()
						break
					case 10:
						$reindex = r.bool()
						break
					case 11:
						$database = r.uint()
						break
					case 12:
						$table = r.str()
						break
					case 13:
						$key = r.str()
						break
					case 14:
						$vectorColumn = r.str()
						break
					case 15: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$layouts = items0
						break
					}
					case 16: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$keys = items0
						break
					}
					case 17:
						$synonyms = readNames(r, str.read)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				name: $name,
				fields: $fields,
				filters: $filters,
				typoTolerance: $typoTolerance,
				dimensions: $dimensions,
				recall: $recall,
				vectorWeight: $vectorWeight,
				rerank: $rerank,
				manual: $manual,
				reindex: $reindex,
				database: $database,
				table: $table,
				key: $key,
				vectorColumn: $vectorColumn,
				layouts: $layouts,
				keys: $keys,
				synonyms: $synonyms,
			}
		},
	},
)

/**
 * Documents set in one commit, all of them or none: 1,000 at most, and no more
 * than one request body holds, 2 MiB from every SDK.
 */
export const SearchSetMany = message(
	'search.SetMany',
	{
		handle: [1, uint],
		documents: [2, list(SearchDocument)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.documents !== undefined) {
				w.field(2)
				w.array(v.documents.length)
				for (const item0 of v.documents) {
					SearchDocument.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $documents: Read<typeof SearchDocument.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: Read<typeof SearchDocument.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SearchDocument.read(r))
						}
						r.leave()
						$documents = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, documents: $documents }
		},
	},
)

/**
 * A search: by `text`'s words, `vector`, or both, kept to what `where` passes.
 */
export const SearchQuery = message(
	'search.Query',
	{
		handle: [1, uint],
		text: [2, str],
		vector: [3, bin],
		/** this search's, in place of the index's */
		vectorWeight: [4, float],
		rerank: [5, bool],
		/** the conditions, as docs/wire.md's "search's where" writes them */
		where: [6, str],
		offset: [7, uint],
		/** 10 when absent; offset and limit together 1000 at most */
		limit: [8, uint],
		/** the last word read as the start of a word too, as a search box types */
		prefix: [9, bool],
		/** every word read so, a document holding a word for each first; in place of prefix */
		prefixEvery: [10, bool],
		/** utf8, utf16 or chars: each hit says where it matched, counted in that unit */
		matches: [11, str],
		/** the least cosine a document's vector has for the vector to find it */
		minSimilarity: [12, float],
		/** what where's {"statement": n} names, by its place */
		statements: [13, list(SearchStatement)],
		/** counts what it finds as well, exactly up to 10,000; invalid beside a vector */
		total: [14, bool],
		/** each hit's snippet of a field, around its first match there */
		snippet: [15, SearchCut],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.text !== undefined) {
				w.field(2)
				w.str(v.text)
				n++
			}
			if (v.vector !== undefined) {
				w.field(3)
				w.bin(v.vector)
				n++
			}
			if (v.vectorWeight !== undefined) {
				w.field(4)
				w.float(v.vectorWeight)
				n++
			}
			if (v.rerank !== undefined) {
				w.field(5)
				w.bool(v.rerank)
				n++
			}
			if (v.where !== undefined) {
				w.field(6)
				w.str(v.where)
				n++
			}
			if (v.offset !== undefined) {
				w.field(7)
				w.uint(v.offset)
				n++
			}
			if (v.limit !== undefined) {
				w.field(8)
				w.uint(v.limit)
				n++
			}
			if (v.prefix !== undefined) {
				w.field(9)
				w.bool(v.prefix)
				n++
			}
			if (v.prefixEvery !== undefined) {
				w.field(10)
				w.bool(v.prefixEvery)
				n++
			}
			if (v.matches !== undefined) {
				w.field(11)
				w.str(v.matches)
				n++
			}
			if (v.minSimilarity !== undefined) {
				w.field(12)
				w.float(v.minSimilarity)
				n++
			}
			if (v.statements !== undefined) {
				w.field(13)
				w.array(v.statements.length)
				for (const item0 of v.statements) {
					SearchStatement.write(w, item0)
				}
				n++
			}
			if (v.total !== undefined) {
				w.field(14)
				w.bool(v.total)
				n++
			}
			if (v.snippet !== undefined) {
				w.field(15)
				SearchCut.write(w, v.snippet)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $text: string | undefined
			let $vector: Uint8Array | undefined
			let $vectorWeight: number | undefined
			let $rerank: boolean | undefined
			let $where: string | undefined
			let $offset: number | undefined
			let $limit: number | undefined
			let $prefix: boolean | undefined
			let $prefixEvery: boolean | undefined
			let $matches: string | undefined
			let $minSimilarity: number | undefined
			let $statements: Read<typeof SearchStatement.fields>[] | undefined
			let $total: boolean | undefined
			let $snippet: Read<typeof SearchCut.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$text = r.str()
						break
					case 3:
						$vector = r.bytes()
						break
					case 4:
						$vectorWeight = r.float()
						break
					case 5:
						$rerank = r.bool()
						break
					case 6:
						$where = r.str()
						break
					case 7:
						$offset = r.uint()
						break
					case 8:
						$limit = r.uint()
						break
					case 9:
						$prefix = r.bool()
						break
					case 10:
						$prefixEvery = r.bool()
						break
					case 11:
						$matches = r.str()
						break
					case 12:
						$minSimilarity = r.float()
						break
					case 13: {
						const items0: Read<typeof SearchStatement.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SearchStatement.read(r))
						}
						r.leave()
						$statements = items0
						break
					}
					case 14:
						$total = r.bool()
						break
					case 15:
						$snippet = SearchCut.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				handle: $handle,
				text: $text,
				vector: $vector,
				vectorWeight: $vectorWeight,
				rerank: $rerank,
				where: $where,
				offset: $offset,
				limit: $limit,
				prefix: $prefix,
				prefixEvery: $prefixEvery,
				matches: $matches,
				minSimilarity: $minSimilarity,
				statements: $statements,
				total: $total,
				snippet: $snippet,
			}
		},
	},
)

/**
 * The piece of a field around a hit's first match there, the field's own
 * text with … where it was cut; its start, without marks, where the hit
 * matched elsewhere or by its vector alone.
 */
export const SearchSnippet = message(
	'search.Snippet',
	{
		text: [1, str],
		/** every match inside text, in its order, counted in the cut's unit */
		marks: [2, list(SearchMark)],
		/** the string's place in a field that holds a list */
		item: [3, uint],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.text !== undefined) {
				w.field(1)
				w.str(v.text)
				n++
			}
			if (v.marks !== undefined) {
				w.field(2)
				w.array(v.marks.length)
				for (const item0 of v.marks) {
					SearchMark.write(w, item0)
				}
				n++
			}
			if (v.item !== undefined) {
				w.field(3)
				w.uint(v.item)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $text: string | undefined
			let $marks: Read<typeof SearchMark.fields>[] | undefined
			let $item: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$text = r.str()
						break
					case 2: {
						const items0: Read<typeof SearchMark.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SearchMark.read(r))
						}
						r.leave()
						$marks = items0
						break
					}
					case 3:
						$item = r.uint()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { text: $text, marks: $marks, item: $item }
		},
	},
)

/**
 * One index a ManyQuery asks, and its search as a query of it alone says it:
 * its where, offset, limit, prefix, matches and snippet; its own text,
 * vector or total are invalid.
 */
export const SearchAmong = message(
	'search.Among',
	{
		/** offset and limit together 1000 at most, limit 10 when absent */
		query: [1, SearchQuery],
		/** what its hits weigh in merged, above 0; 1 when absent */
		boost: [2, float],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.query !== undefined) {
				w.field(1)
				SearchQuery.write(w, v.query)
				n++
			}
			if (v.boost !== undefined) {
				w.field(2)
				w.float(v.boost)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $query: Read<typeof SearchQuery.fields> | undefined
			let $boost: number | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$query = SearchQuery.read(r)
						break
					case 2:
						$boost = r.float()
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { query: $query, boost: $boost }
		},
	},
)

/**
 * What the client's handles declare of their tables, so that a write of
 * anybody's keeps their histories and an undo raises their versions: until
 * the store closes, the last said of a table standing.
 */
export const SqlTrack = message(
	'sql.Track',
	{
		handle: [1, uint],
		tables: [2, list(SqlTracked)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.tables !== undefined) {
				w.field(2)
				w.array(v.tables.length)
				for (const item0 of v.tables) {
					SqlTracked.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $tables: Read<typeof SqlTracked.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2: {
						const items0: Read<typeof SqlTracked.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SqlTracked.read(r))
						}
						r.leave()
						$tables = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { handle: $handle, tables: $tables }
		},
	},
)

/**
 * A setting's line of explain.
 */
export const ConfigLine = message(
	'config.Line',
	{
		path: [1, str],
		/** as JSON, a span spelled, a secret as *** */
		value: [2, str],
		from: [3, str],
		/** the values it went over, newest first */
		over: [4, list(str)],
		/** every value it was given, newest first: its own, then the ones it went over */
		given: [5, list(ConfigGiven)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.path !== undefined) {
				w.field(1)
				w.str(v.path)
				n++
			}
			if (v.value !== undefined) {
				w.field(2)
				w.str(v.value)
				n++
			}
			if (v.from !== undefined) {
				w.field(3)
				w.str(v.from)
				n++
			}
			if (v.over !== undefined) {
				w.field(4)
				w.array(v.over.length)
				for (const item0 of v.over) {
					w.str(item0)
				}
				n++
			}
			if (v.given !== undefined) {
				w.field(5)
				w.array(v.given.length)
				for (const item0 of v.given) {
					ConfigGiven.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $path: string | undefined
			let $value: string | undefined
			let $from: string | undefined
			let $over: string[] | undefined
			let $given: Read<typeof ConfigGiven.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$path = r.str()
						break
					case 2:
						$value = r.str()
						break
					case 3:
						$from = r.str()
						break
					case 4: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$over = items0
						break
					}
					case 5: {
						const items0: Read<typeof ConfigGiven.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(ConfigGiven.read(r))
						}
						r.leave()
						$given = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { path: $path, value: $value, from: $from, over: $over, given: $given }
		},
	},
)

/**
 * A hit: a document and its value, or a table's row, a value a column of
 * the answer's columns, as sql.Rows holds one, where the search's words
 * matched it when the query asked, and what each half of the search gave it.
 */
export const SearchHit = message(
	'search.Hit',
	{
		id: [1, str],
		/** null for a table's row */
		value: [2, str],
		score: [3, float],
		row: [4, list(sqlValue)],
		matches: [5, list(SearchMatch)],
		/** its words' score, where they found it among their best */
		textScore: [6, float],
		/** its vector's cosine with the search's, where both have one */
		similarity: [7, float],
		/** when the query asked for one and the hit holds the field */
		snippet: [8, SearchSnippet],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.id !== undefined) {
				w.field(1)
				w.str(v.id)
				n++
			}
			if (v.value !== undefined) {
				w.field(2)
				w.str(v.value)
				n++
			}
			if (v.score !== undefined) {
				w.field(3)
				w.float(v.score)
				n++
			}
			if (v.row !== undefined) {
				w.field(4)
				w.array(v.row.length)
				for (const item0 of v.row) {
					sqlValue.write(w, item0)
				}
				n++
			}
			if (v.matches !== undefined) {
				w.field(5)
				w.array(v.matches.length)
				for (const item0 of v.matches) {
					SearchMatch.write(w, item0)
				}
				n++
			}
			if (v.textScore !== undefined) {
				w.field(6)
				w.float(v.textScore)
				n++
			}
			if (v.similarity !== undefined) {
				w.field(7)
				w.float(v.similarity)
				n++
			}
			if (v.snippet !== undefined) {
				w.field(8)
				SearchSnippet.write(w, v.snippet)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $id: string | undefined
			let $value: string | undefined
			let $score: number | undefined
			let $row: (SqlValue | boolean)[] | undefined
			let $matches: Read<typeof SearchMatch.fields>[] | undefined
			let $textScore: number | undefined
			let $similarity: number | undefined
			let $snippet: Read<typeof SearchSnippet.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$id = r.str()
						break
					case 2:
						$value = r.str()
						break
					case 3:
						$score = r.float()
						break
					case 4: {
						const items0: (SqlValue | boolean)[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(sqlValue.read(r))
						}
						r.leave()
						$row = items0
						break
					}
					case 5: {
						const items0: Read<typeof SearchMatch.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SearchMatch.read(r))
						}
						r.leave()
						$matches = items0
						break
					}
					case 6:
						$textScore = r.float()
						break
					case 7:
						$similarity = r.float()
						break
					case 8:
						$snippet = SearchSnippet.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				id: $id,
				value: $value,
				score: $score,
				row: $row,
				matches: $matches,
				textScore: $textScore,
				similarity: $similarity,
				snippet: $snippet,
			}
		},
	},
)

export const SearchFound = message(
	'search.Found',
	{
		hits: [1, list(SearchHit)],
		/** the text the search read in fact, when a word was misspelt */
		corrected: [2, str],
		/** the columns of a table's index's rows */
		columns: [3, list(str)],
		/** how many it finds, when the query asked */
		total: [4, SearchTotal],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.hits !== undefined) {
				w.field(1)
				w.array(v.hits.length)
				for (const item0 of v.hits) {
					SearchHit.write(w, item0)
				}
				n++
			}
			if (v.corrected !== undefined) {
				w.field(2)
				w.str(v.corrected)
				n++
			}
			if (v.columns !== undefined) {
				w.field(3)
				w.array(v.columns.length)
				for (const item0 of v.columns) {
					w.str(item0)
				}
				n++
			}
			if (v.total !== undefined) {
				w.field(4)
				SearchTotal.write(w, v.total)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $hits: Read<typeof SearchHit.fields>[] | undefined
			let $corrected: string | undefined
			let $columns: string[] | undefined
			let $total: Read<typeof SearchTotal.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof SearchHit.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SearchHit.read(r))
						}
						r.leave()
						$hits = items0
						break
					}
					case 2:
						$corrected = r.str()
						break
					case 3: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$columns = items0
						break
					}
					case 4:
						$total = SearchTotal.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return { hits: $hits, corrected: $corrected, columns: $columns, total: $total }
		},
	},
)

/**
 * One question asked of several indexes in one call, as a "find anything"
 * box asks it: the store's indexes of documents searched in one snapshot of
 * search.db, a table's index in a snapshot of its database's file.
 */
export const SearchManyQuery = message(
	'search.ManyQuery',
	{
		/** every index's, as a query's text */
		text: [1, str],
		/** 1 to 32, in order; the same index twice with another where */
		among: [2, list(SearchAmong)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.text !== undefined) {
				w.field(1)
				w.str(v.text)
				n++
			}
			if (v.among !== undefined) {
				w.field(2)
				w.array(v.among.length)
				for (const item0 of v.among) {
					SearchAmong.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $text: string | undefined
			let $among: Read<typeof SearchAmong.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$text = r.str()
						break
					case 2: {
						const items0: Read<typeof SearchAmong.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SearchAmong.read(r))
						}
						r.leave()
						$among = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { text: $text, among: $among }
		},
	},
)

/**
 * An index's hits, the best by its own scores first, or why its search failed.
 */
export const SearchGroup = message(
	'search.Group',
	{
		/** the index's name */
		index: [1, str],
		/** none where it failed */
		hits: [2, list(SearchHit)],
		/** as search.Found's */
		corrected: [3, str],
		/** the columns of a table's index's rows */
		columns: [4, list(str)],
		/** the index has hits past the group's offset and limit */
		more: [5, bool],
		/** why its search failed */
		failure: [6, Failure],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.index !== undefined) {
				w.field(1)
				w.str(v.index)
				n++
			}
			if (v.hits !== undefined) {
				w.field(2)
				w.array(v.hits.length)
				for (const item0 of v.hits) {
					SearchHit.write(w, item0)
				}
				n++
			}
			if (v.corrected !== undefined) {
				w.field(3)
				w.str(v.corrected)
				n++
			}
			if (v.columns !== undefined) {
				w.field(4)
				w.array(v.columns.length)
				for (const item0 of v.columns) {
					w.str(item0)
				}
				n++
			}
			if (v.more !== undefined) {
				w.field(5)
				w.bool(v.more)
				n++
			}
			if (v.failure !== undefined) {
				w.field(6)
				Failure.write(w, v.failure)
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $index: string | undefined
			let $hits: Read<typeof SearchHit.fields>[] | undefined
			let $corrected: string | undefined
			let $columns: string[] | undefined
			let $more: boolean | undefined
			let $failure: Read<typeof Failure.fields> | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$index = r.str()
						break
					case 2: {
						const items0: Read<typeof SearchHit.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SearchHit.read(r))
						}
						r.leave()
						$hits = items0
						break
					}
					case 3:
						$corrected = r.str()
						break
					case 4: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$columns = items0
						break
					}
					case 5:
						$more = r.bool()
						break
					case 6:
						$failure = Failure.read(r)
						break
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				index: $index,
				hits: $hits,
				corrected: $corrected,
				columns: $columns,
				more: $more,
				failure: $failure,
			}
		},
	},
)

/**
 * A config's value at a version of its changes, and where each setting's
 * value came from.
 */
export const ConfigValue = message(
	'config.Value',
	{
		handle: [1, uint],
		version: [2, int],
		/** the settings, each span its milliseconds, each secret its text */
		value: [3, str],
		lines: [4, list(ConfigLine)],
		/** what was read and not used, each with why */
		notes: [5, list(str)],
		/** the notes among them of variables that name no setting, which the SDK that */
		unknown: [6, list(str)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.handle !== undefined) {
				w.field(1)
				w.uint(v.handle)
				n++
			}
			if (v.version !== undefined) {
				w.field(2)
				w.int(v.version)
				n++
			}
			if (v.value !== undefined) {
				w.field(3)
				w.str(v.value)
				n++
			}
			if (v.lines !== undefined) {
				w.field(4)
				w.array(v.lines.length)
				for (const item0 of v.lines) {
					ConfigLine.write(w, item0)
				}
				n++
			}
			if (v.notes !== undefined) {
				w.field(5)
				w.array(v.notes.length)
				for (const item0 of v.notes) {
					w.str(item0)
				}
				n++
			}
			if (v.unknown !== undefined) {
				w.field(6)
				w.array(v.unknown.length)
				for (const item0 of v.unknown) {
					w.str(item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $handle: number | undefined
			let $version: number | undefined
			let $value: string | undefined
			let $lines: Read<typeof ConfigLine.fields>[] | undefined
			let $notes: string[] | undefined
			let $unknown: string[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1:
						$handle = r.uint()
						break
					case 2:
						$version = r.int()
						break
					case 3:
						$value = r.str()
						break
					case 4: {
						const items0: Read<typeof ConfigLine.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(ConfigLine.read(r))
						}
						r.leave()
						$lines = items0
						break
					}
					case 5: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$notes = items0
						break
					}
					case 6: {
						const items0: string[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(r.str())
						}
						r.leave()
						$unknown = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return {
				handle: $handle,
				version: $version,
				value: $value,
				lines: $lines,
				notes: $notes,
				unknown: $unknown,
			}
		},
	},
)

/**
 * Each index's group in the order asked, and every group's hits in one
 * order, by reciprocal rank fusion: the hit at rank r of its index, from 1
 * and counting its group's offset, weighs boost / (60 + r); equal weights by
 * the group asked first, then rank.
 */
export const SearchManyFound = message(
	'search.ManyFound',
	{
		groups: [1, list(SearchGroup)],
		merged: [2, list(SearchMerged)],
	},
	{
		write(w, v) {
			const head = w.openMap()
			let n = 0
			if (v.groups !== undefined) {
				w.field(1)
				w.array(v.groups.length)
				for (const item0 of v.groups) {
					SearchGroup.write(w, item0)
				}
				n++
			}
			if (v.merged !== undefined) {
				w.field(2)
				w.array(v.merged.length)
				for (const item0 of v.merged) {
					SearchMerged.write(w, item0)
				}
				n++
			}
			w.closeMap(head, n)
		},
		read(r) {
			let $groups: Read<typeof SearchGroup.fields>[] | undefined
			let $merged: Read<typeof SearchMerged.fields>[] | undefined
			for (let n = r.message(); n > 0; n--) {
				switch (r.field()) {
					case 1: {
						const items0: Read<typeof SearchGroup.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SearchGroup.read(r))
						}
						r.leave()
						$groups = items0
						break
					}
					case 2: {
						const items0: Read<typeof SearchMerged.fields>[] = []
						for (let i0 = r.array(); i0 > 0; i0--) {
							items0.push(SearchMerged.read(r))
						}
						r.leave()
						$merged = items0
						break
					}
					default:
						r.skip()
				}
			}
			r.leave()
			return { groups: $groups, merged: $merged }
		},
	},
)

/** How a method's stream goes: one answer, parts, a run handed over, or messages both ways. */
export type Shape = 'call' | 'download' | 'handover' | 'exchange'

/**
 * Every method as the schema declares it: the message that asks it, the one
 * the server sends back, its stream's shape, and whether it may change what a
 * client wrote.
 */
export const declared = {
	'backup.write': [BackupWrite, BackupPiece, 'download', true],
	'blobs.open': [BlobsOpen, Handle, 'call', false],
	'blobs.put': [BlobsWrite, BlobsWritten, 'call', true],
	'blobs.upload': [BlobsWrite, BlobsWritten, 'exchange', true],
	'blobs.get': [BlobsAt, BlobsGot, 'call', false],
	'blobs.head': [BlobsAt, BlobsHead, 'call', false],
	'blobs.delete': [BlobsDelete, Empty, 'call', true],
	'blobs.copy': [BlobsMove, BlobsInfo, 'call', true],
	'blobs.rename': [BlobsMove, BlobsInfo, 'call', true],
	'blobs.expire': [BlobsExpire, BlobsFound, 'call', true],
	'blobs.list': [BlobsList, BlobsPage, 'call', false],
	'blobs.usage': [BlobsFolder, BlobsUsage, 'call', false],
	'blobs.clear': [BlobsFolder, Empty, 'call', true],
	'blobs.read': [BlobsRead, BlobsPiece, 'download', false],
	'blobs.directory': [BlobsDirectory, Handle, 'call', false],
	'blobs.scan': [BlobsFolder, BlobsScanned, 'call', true],
	'blobs.changes': [BlobsSince, BlobsChanges, 'call', false],
	'blobs.forget': [BlobsFolder, Empty, 'call', true],
	'blobs.getOrCreate': [BlobsClaim, BlobsFilled, 'handover', true],
	'blobs.setMaxSize': [BlobsSetMaxSize, Empty, 'call', true],
	'blobs.trim': [BlobsTrim, BlobsTrimmed, 'call', true],
	'blobs.reserve': [BlobsReserve, BlobsSlot, 'call', true],
	'blobs.slot': [BlobsAt, BlobsSlotFound, 'call', false],
	'blobs.commit': [BlobsSlotAt, BlobsInfo, 'call', true],
	'blobs.cancel': [BlobsSlotAt, Empty, 'call', true],
	'blobs.link': [BlobsLink, BlobsLinked, 'call', false],
	'blobs.slotLink': [BlobsSlotAt, BlobsLinked, 'call', true],
	'blobs.check': [BlobsSlotAt, BlobsFound, 'call', true],
	'channels.publish': [ChannelsPublish, Empty, 'call', true],
	'channels.subscribe': [ChannelsSubscribe, ChannelsBatch, 'download', false],
	'channels.subscribers': [ChannelsBranch, ChannelsCount, 'call', false],
	'config.open': [ConfigOpen, ConfigValue, 'call', false],
	'config.follow': [Handle, ConfigValue, 'download', false],
	'config.update': [ConfigUpdate, ConfigValue, 'call', true],
	'config.reset': [ConfigReset, ConfigValue, 'call', true],
	'config.load': [ConfigOpen, ConfigValue, 'call', false],
	'jobs.queue.open': [JobsQueueOpen, Handle, 'call', false],
	'jobs.schedule.open': [JobsScheduleOpen, Handle, 'call', true],
	'jobs.add': [JobsCall, JobsChanged, 'call', true],
	'jobs.set': [JobsCall, Empty, 'call', true],
	'jobs.update': [JobsCall, JobsChanged, 'call', true],
	'jobs.cancel': [JobsId, JobsChanged, 'call', true],
	'jobs.get': [JobsId, JobsJob, 'call', false],
	'jobs.list': [JobsList, JobsPage, 'call', false],
	'jobs.work': [JobsWork, JobsHeld, 'exchange', true],
	'jobs.step': [JobsStep, JobsKept, 'call', true],
	'jobs.keep': [JobsStep, Empty, 'call', true],
	'jobs.watch': [JobsId, JobsJob, 'download', false],
	'jobs.tx': [JobsTx, JobsTxResults, 'call', true],
	'jobs.counts': [Handle, JobsCounts, 'call', false],
	'jobs.upsert': [JobsCall, JobsChanged, 'call', true],
	'jobs.runNow': [Handle, Empty, 'call', true],
	'jobs.gather': [JobsGather, JobsGathered, 'call', true],
	'jobs.alert.open': [JobsAlertOpen, Handle, 'call', true],
	'jobs.alert.get': [Handle, JobsAlert, 'call', false],
	'jobs.await': [JobsAwait, JobsAwaited, 'call', false],
	'jobs.answer': [JobsAnswerTo, JobsChanged, 'call', true],
	'jobs.settle': [JobsSettle, JobsChanged, 'call', true],
	'jobs.runs': [JobsRuns, JobsRunsPage, 'call', false],
	'kv.bucket.open': [KvBucketOpen, Handle, 'call', false],
	'kv.get': [KvCall, KvEntry, 'call', false],
	'kv.has': [KvCall, KvFound, 'call', false],
	'kv.set': [KvCall, KvWritten, 'call', true],
	'kv.create': [KvCall, KvWritten, 'call', true],
	'kv.take': [KvCall, KvEntry, 'call', true],
	'kv.delete': [KvCall, KvFound, 'call', true],
	'kv.expire': [KvCall, KvFound, 'call', true],
	'kv.clear': [KvBranch, Empty, 'call', true],
	'kv.list': [KvList, KvPage, 'call', false],
	'kv.reseal': [KvBranch, KvResealed, 'call', true],
	'kv.count': [KvBranch, KvCount, 'call', false],
	'kv.counters.open': [KvCountersOpen, Handle, 'call', false],
	'kv.counters.add': [KvCall, KvCount, 'call', true],
	'kv.counters.get': [KvCall, KvCount, 'call', false],
	'kv.counters.delete': [KvCall, KvFound, 'call', true],
	'kv.counters.clear': [KvBranch, Empty, 'call', true],
	'kv.rateLimit.open': [KvRateLimitOpen, Handle, 'call', false],
	'kv.quota.open': [KvQuotaOpen, Handle, 'call', false],
	'kv.allow': [KvCall, KvAllowance, 'call', true],
	'kv.peek': [KvCall, KvAllowance, 'call', false],
	'kv.reset': [KvCall, Empty, 'call', true],
	'kv.refund': [KvCall, Empty, 'call', true],
	'kv.pause': [KvCall, Empty, 'call', true],
	'kv.charge': [KvCall, KvAllowance, 'call', true],
	'kv.once.open': [KvOnceOpen, Handle, 'call', false],
	'kv.once.run': [KvCall, KvAnswer, 'handover', true],
	'kv.once.get': [KvCall, KvAnswer, 'call', false],
	'kv.once.delete': [KvCall, KvFound, 'call', true],
	'kv.once.claim': [KvCall, KvAnswer, 'call', true],
	'kv.once.keep': [KvKept, Empty, 'call', true],
	'kv.tx': [KvTx, KvTxResults, 'call', true],
	'locks.hold': [LocksHold, LocksHeld, 'call', true],
	'locks.renew': [LocksRenew, Empty, 'call', true],
	'locks.release': [LocksLease, Empty, 'call', true],
	'locks.state': [LocksStateAsked, LocksState, 'call', false],
	'metrics.read': [MetricsQuery, MetricsRead, 'download', false],
	'metrics.latest': [MetricsQuery, MetricsLatest, 'download', false],
	'metrics.aggregate': [MetricsAggregateAsked, MetricsAggregates, 'download', false],
	'metrics.explain': [MetricsAggregateAsked, MetricsPlan, 'call', false],
	'metrics.names': [MetricsPageAsked, MetricsNamePage, 'call', false],
	'metrics.labelNames': [MetricsPageAsked, MetricsTextPage, 'call', false],
	'metrics.labelValues': [MetricsPageAsked, MetricsTextPage, 'call', false],
	'metrics.description': [MetricsNameAsked, MetricsDescription, 'call', false],
	'metrics.damaged': [Empty, MetricsDamages, 'call', false],
	'metrics.ingest': [MetricsIngest, Empty, 'call', true],
	'metrics.describe': [MetricsDescription, Empty, 'call', true],
	'metrics.delete': [MetricsSeriesNamed, MetricsDeleted, 'call', true],
	'metrics.flush': [Empty, Empty, 'call', true],
	'metrics.instruments': [MetricsSession, MetricsAck, 'exchange', true],
	'metrics.ingestPrometheus': [MetricsExposition, Empty, 'call', true],
	'metrics.uploadPrometheus': [MetricsUpload, Empty, 'exchange', true],
	'metrics.replace': [MetricsReplace, Empty, 'call', true],
	'metrics.upload': [MetricsIngestUpload, Empty, 'exchange', true],
	'metrics.compare': [MetricsCompareAsked, MetricsCompared, 'call', false],
	'metrics.compareGroups': [MetricsCompareAsked, MetricsComparedGroups, 'download', false],
	'records.open': [RecordsOpen, Handle, 'call', false],
	'records.append': [RecordsAppend, RecordsAppended, 'call', true],
	'records.list': [RecordsQuery, RecordsPage, 'call', false],
	'records.count': [RecordsQuery, RecordsCount, 'call', false],
	'records.top': [RecordsTopAsked, RecordsTops, 'call', false],
	'records.aggregate': [RecordsAggregateAsked, RecordsRows, 'call', false],
	'records.streams': [Empty, RecordsStreams, 'call', false],
	'records.fieldNames': [RecordsFieldNamesAsked, RecordsNames, 'call', false],
	'records.poll': [RecordsPollAsked, RecordsBatch, 'call', false],
	'records.tail': [RecordsQuery, RecordsTailBatch, 'download', false],
	'records.lines': [Handle, RecordsDropped, 'exchange', true],
	'records.damaged': [Empty, RecordsDamages, 'call', false],
	'records.drop': [RecordsDamage, Empty, 'call', true],
	'records.fields': [RecordsFieldsAsked, RecordsStreamFields, 'call', false],
	'records.largest': [RecordsLargestAsked, RecordsEvents, 'call', false],
	'records.delete': [RecordsQuery, RecordsCount, 'call', true],
	'records.sessions': [RecordsSessionsAsked, RecordsSessions, 'call', false],
	'search.open': [SearchOpen, Handle, 'call', false],
	'search.set': [SearchSet, Empty, 'call', true],
	'search.setMany': [SearchSetMany, Empty, 'call', true],
	'search.delete': [SearchKey, SearchDeleted, 'call', true],
	'search.get': [SearchKey, SearchGot, 'call', false],
	'search.search': [SearchQuery, SearchFound, 'call', false],
	'search.status': [Handle, SearchStatus, 'call', false],
	'search.dropIndex': [SearchName, SearchDropped, 'call', true],
	'search.list': [Empty, SearchListed, 'call', false],
	'search.searchMany': [SearchManyQuery, SearchManyFound, 'call', false],
	'server.stop': [Empty, Empty, 'call', true],
	'server.clock': [ServerClock, ServerClock, 'call', true],
	'sql.open': [SqlOpen, Handle, 'call', false],
	'sql.query': [SqlQuery, SqlRows, 'download', false],
	'sql.exec': [SqlStatement, SqlDone, 'call', true],
	'sql.batch': [SqlBatch, SqlBatched, 'call', true],
	'sql.tx': [SqlTxOpen, SqlTxAnswer, 'exchange', true],
	'sql.columns': [SqlStatement, SqlColumns, 'download', false],
	'sql.describe': [SqlStatement, SqlDescribed, 'call', false],
	'sql.mirror': [SqlMirror, SqlDiff, 'call', true],
	'sql.begin': [SqlBegin, Handle, 'call', true],
	'sql.add': [SqlAdd, Empty, 'call', true],
	'sql.commit': [SqlRun, SqlDiff, 'download', true],
	'sql.drop': [SqlRun, Empty, 'call', true],
	'sql.reader': [SqlReader, Handle, 'call', false],
	'sql.live.read': [SqlLive, SqlSeen, 'download', false],
	'sql.live.current': [SqlLive, SqlCurrent, 'call', false],
	'sql.live.changes': [SqlChanges, SqlChange, 'download', false],
	'sql.live.expect': [SqlExpect, Empty, 'call', false],
	'sql.log.open': [SqlLogOpen, Handle, 'call', false],
	'sql.log.append': [SqlLogAppend, SqlLogAppended, 'call', true],
	'sql.log.list': [SqlLogRead, SqlLogPage, 'call', false],
	'sql.log.tail': [SqlLogRead, SqlLogPage, 'download', false],
	'sql.log.compact': [SqlLogCompact, Empty, 'call', true],
	'sql.log.drop': [SqlLogDrop, SqlDropped, 'call', true],
	'sql.table.follow': [SqlTableFollow, Handle, 'call', false],
	'sql.table.changes': [SqlTableRead, SqlTableChanges, 'call', false],
	'sql.table.tail': [SqlTableRead, SqlTableChanges, 'download', false],
	'sql.table.unfollow': [SqlTableUnfollow, SqlDropped, 'call', true],
	'sql.log.delete': [SqlLogDelete, SqlDropped, 'call', true],
	'sql.undoable': [SqlUndoable, SqlUndoId, 'call', true],
	'sql.undo': [SqlUndo, SqlUndone, 'call', true],
	'sql.preview': [Empty, SqlRowChanges, 'call', true],
	'sql.track': [SqlTrack, Empty, 'call', false],
	'sql.mirror.diff': [SqlMirror, SqlDiff, 'download', false],
	'sql.mirror.part': [SqlMirrorPart, Empty, 'call', true],
	'sql.fork': [SqlFork, Handle, 'call', true],
	'sql.fork.drop': [SqlDropFork, Empty, 'call', true],
} as const
