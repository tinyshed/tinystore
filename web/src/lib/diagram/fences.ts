import { readdirSync, readFileSync } from 'node:fs'
import { join, relative } from 'node:path'

export interface Fence {
	where: string
	source: string
}

/** Every ```mermaid fence of the markdown under `docs`, with the file and line it is on. */
export function mermaidFences(docs: string): Fence[] {
	const found: Fence[] = []
	const walk = (dir: string) => {
		for (const entry of readdirSync(dir, { withFileTypes: true })) {
			const path = join(dir, entry.name)
			if (entry.isDirectory()) {
				if (entry.name !== 'reference') walk(path)
				continue
			}
			if (entry.name.endsWith('.md')) found.push(...fencesOf(path, docs))
		}
	}
	walk(docs)
	return found
}

/** The ```mermaid fences of one file, named by its path from `root`. */
export function fencesOf(path: string, root: string): Fence[] {
	// a Windows checkout may end the lines with \r\n
	const lines = readFileSync(path, 'utf8').split(/\r?\n/)
	return lines.flatMap((line, index) => {
		if (line !== '```mermaid') return []
		const end = lines.indexOf('```', index + 1)
		return [
			{
				where: `${relative(root, path)}:${index + 1}`,
				source: lines.slice(index + 1, end).join('\n'),
			},
		]
	})
}
