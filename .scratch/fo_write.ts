import { open } from '../sdk/js/src/index.ts'
const store = await open(process.argv[2])
const sessions = store.bucket<string>('sessions')
await sessions.set(process.argv[3], process.argv[4])
console.log('set', process.argv[3], '=', await sessions.get(process.argv[3]))
await store.close()
