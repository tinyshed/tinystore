def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            raise SystemExit(f"{p}: expected one of {old[:70]!r}: {s.count(old)}")
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='\n').write(s)
edit('src/channels.ts', [
("""import { ConnectionLostError, type Stream } from './session.ts'""", """import { ConnectionLostError, Stream } from './session.ts'"""),
("""			const made = await subscribed(this.#link, this.#asked).catch((err: unknown) => err)
			if (!(made instanceof Object && 'next' in made)) {
				return told.ended(made, this.#stopped)
			}
			this.#stream = made as Stream""", """			const made = await subscribed(this.#link, this.#asked).catch((err: unknown) => err)
			if (!(made instanceof Stream)) {
				return told.ended(made, this.#stopped)
			}
			this.#stream = made"""),
])
edit('src/tx.ts', [
("""import type { Link } from './connection.ts'""", """import { type Channel, channelParts, type TxChannel, txChannel } from './channels.ts'
import type { Link } from './connection.ts'"""),
("""	with<T>(queue: Queue<T>): StoreTxQueue<T>
	with(
		handle: Bucket<unknown> | Counters | Queue<unknown>,
	): TxBucket<unknown> | TxCounters | StoreTxQueue<unknown> {
		const queue = queueParts(handle)""", """	with<T>(queue: Queue<T>): StoreTxQueue<T>
	with<T>(channel: Channel<T>): TxChannel<T>
	with(
		handle: Bucket<unknown> | Counters | Queue<unknown> | Channel<unknown>,
	): TxBucket<unknown> | TxCounters | StoreTxQueue<unknown> | TxChannel<unknown> {
		const channel = channelParts(handle)
		if (channel !== undefined) {
			// a store's transaction commits in one kv.tx, which carries no message:
			// its messages leave once its commit answered
			return txChannel(channel.name, channel.branch, async body => {
				this.#published.push(body)
			})
		}
		const queue = queueParts(handle)"""),
("""	async commit(): Promise<void> {
		this.#done = true
		if (this.#jobs.length > 0) {""", """	/** Commits the writes, then hands over the messages published inside. */
	async commit(): Promise<void> {
		this.#done = true
		await this.#commitWrites()
		for (const body of this.#published) {
			await this.#link.run('write', connection => connection.session.call(methods['channels.publish'], body))
		}
	}

	async #commitWrites(): Promise<void> {
		if (this.#jobs.length > 0) {"""),
])
print('ok')
