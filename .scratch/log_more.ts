import { open } from '../sdk/js/src/index.ts'
const store = await open(process.argv[2])
const log = store.logger('worker', { console: 'off' })
log.info('job done', { id: 7 })
log.info('job done', { id: 7 })
await new Promise(resolve => setTimeout(resolve, 1500))
await store.close()
