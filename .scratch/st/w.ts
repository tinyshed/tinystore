import { open } from '../../sdk/js/src/index.ts'
const home = await open(`${import.meta.dir}/home`)
for (let i = 0; i < 30; i++) await home.bucket<string>('sessions').set(`k${i}`, 'v')
const copy = await open(`${import.meta.dir}/copy`)
console.log(await copy.bucket<string>('sessions').get('k29'))
await home.close(); await copy.close()
