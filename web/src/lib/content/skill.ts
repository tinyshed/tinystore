import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

import { type ApiLanguage, apiLanguageNames, apiLanguages } from './api'
import { llmsFiles } from './llms'
import { checkout } from './repo'
import type { Site } from './site'

/** The skill's name, and its directory under /.well-known/agent-skills/. */
export const skillName = 'tinystore'

// where the docs are read, as the packages' skills name it
const published = 'https://tinyshed.org/tinystore'

interface Packaged {
	/** the skill the language's package carries, as a path of the repository */
	file: string
	/** where it lies once the package is installed */
	installed: string
}

const packaged: Record<ApiLanguage, Packaged> = {
	bun: {
		file: 'sdk/js/skills/tinystore/SKILL.md',
		installed: 'node_modules/@tinyshed/tinystore/skills/tinystore/SKILL.md',
	},
	python: {
		file: 'sdk/python/src/tinystore/.agents/skills/tinystore/SKILL.md',
		installed: 'site-packages/tinystore/.agents/skills/tinystore/SKILL.md',
	},
	go: {
		file: 'sdk/go/skills/tinystore/SKILL.md',
		installed: 'skills/tinystore/SKILL.md in the directory of the module tinyshed.org/tinystore',
	},
	rust: {
		file: 'crates/tinystore/skills/tinystore/SKILL.md',
		installed: 'skills/tinystore/SKILL.md in the source of the crate tinystore',
	},
}

/**
 * skill-<language>.md: the skill the language's package carries, its links to
 * this site, and the one to the releases to the newest release's page.
 */
export function languageSkill(site: Site, language: ApiLanguage, root = checkout()): string {
	const text = readFileSync(join(root, packaged[language].file), 'utf8').replaceAll('\r\n', '\n')
	const newest = site.pages.find(
		page => page.kind === 'release' && !page.file.endsWith('/README.md'),
	)
	const releases = `${published}/docs/releases>`
	return text
		.replace(releases, newest === undefined ? releases : `${published}${newest.url}.md>`)
		.replaceAll(published, site.origin)
}

/**
 * skill.md, a skill as agentskills.io defines one, for an agent that does not
 * say its language: it names the skill of each, in its package and here.
 */
export function skillMarkdown(site: Site): string {
	return [
		'---',
		`name: ${skillName}`,
		// JSON's string is YAML's double-quoted one, and the summary holds a colon
		`description: ${JSON.stringify(skillDescription(site))}`,
		'---',
		'',
		'# TinyStore',
		'',
		site.summary,
		'',
		"Before you write code with TinyStore, read the skill of the program's language. The installed",
		'package carries the one of its own version, so read that file when it is there. `tinystore',
		"agents` writes its path into the project's AGENTS.md.",
		'',
		...apiLanguages.flatMap(language => [
			`- ${apiLanguageNames[language]}: ${site.origin}/skill-${language}.md`,
			`  (installed: ${packaged[language].installed})`,
		]),
		'',
		'## Read more',
		'',
		...llmsFiles(site),
		'',
	].join('\n')
}

/** /.well-known/agent-skills/index.json, which lists the skill with the SHA-256 of its bytes. */
export function skillIndex(site: Site): string {
	const digest = createHash('sha256').update(skillMarkdown(site)).digest('hex')
	const index = {
		$schema: 'https://schemas.agentskills.io/discovery/0.2.0/schema.json',
		skills: [
			{
				name: skillName,
				type: 'skill-md',
				description: skillDescription(site),
				url: `${site.origin}/.well-known/agent-skills/${skillName}/SKILL.md`,
				digest: `sha256:${digest}`,
			},
		],
	}
	return `${JSON.stringify(index, null, '\t')}\n`
}

function skillDescription(site: Site): string {
	return `${site.summary} Use it to write, read or debug a program that keeps its data in TinyStore, in TypeScript, Python, Go or Rust.`
}
