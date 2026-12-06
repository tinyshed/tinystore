import { readFileSync } from 'node:fs'
import { parseDiagram } from '../web/src/lib/diagram/parse'
import { layOut } from '../web/src/lib/diagram/render'
const md = readFileSync(process.argv[2]!, 'utf8')
const src = md.split('```mermaid\n')[1]!.split('```')[0]!
const d = parseDiagram(src)
const l = await layOut(d)
const walk = (n: any): any[] => (n.children ?? []).flatMap((c: any) => [[c.id, Math.round(c.x), Math.round(c.y), Math.round(c.width), Math.round(c.height)], ...walk(c)])
console.log(Math.round(l.width ?? 0), JSON.stringify(walk(l)))
