// Makes the store the MCP probe reads: a database "app" with one table.
import { open } from 'file:///D:/dev/projects/tinystore/sdk/js/src/index.ts'

const store = await open('E:/tinystore-build/mcp-probe/store', { private: true })
const db = await store.database('app')
await db.exec('create table if not exists t(x)')
await store.close()
console.log('made')
