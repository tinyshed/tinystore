import { describe, expect, test } from 'bun:test'
import { createHash } from 'node:crypto'

import { apiLanguages } from './api'
import { llmsIndex } from './llms'
import { loadSite } from './site'
import { languageSkill, skillIndex, skillMarkdown, skillName } from './skill'

// the docs are read once, and a cold read outlasts a test's five seconds
const reading = 60_000

describe('the skill', () => {
	test(
		'sends an agent to the skill of its language, as agentskills.io reads a skill',
		async () => {
			const site = await loadSite()
			const skill = skillMarkdown(site)
			const front = skill.split('---\n')[1] ?? ''
			const description = JSON.parse(/^description: (.*)$/m.exec(front)?.[1] ?? '""') as string

			expect(skillName).toMatch(/^[a-z0-9]+(-[a-z0-9]+)*$/)
			expect(front).toStartWith(`name: ${skillName}\n`)
			expect(description).toStartWith(site.summary)
			expect(description.length).toBeLessThanOrEqual(1024)
			for (const language of apiLanguages) {
				expect(skill).toContain(`: ${site.origin}/skill-${language}.md\n`)
				expect(llmsIndex(site)).toContain(`${site.origin}/skill-${language}.md`)
			}
			expect(skill).toContain(`(${site.origin}/llms.txt)`)
		},
		reading,
	)

	test(
		"is each package's own file, its links to pages of this site and to the newest release's",
		async () => {
			const site = await loadSite()
			const addresses = new Set(site.pages.map(page => page.url))
			const releases = site.pages.filter(page => page.kind === 'release')
			const newest = releases.find(page => !page.file.endsWith('/README.md'))
			for (const language of apiLanguages) {
				const skill = languageSkill(site, language)
				expect(skill).toStartWith('---\nname: tinystore\ndescription: Use when ')
				expect(skill).toContain(`<${site.origin}${newest?.url}.md>`)
				for (const link of skill.matchAll(/<(https?:[^>]+)>/g)) {
					const address = (link[1] ?? '').replace(site.origin, '').replace(/\.md$/, '')
					expect(addresses, `${language}: ${link[1]}`).toContain(address)
				}
			}
		},
		reading,
	)

	test(
		'is listed by the discovery index with the SHA-256 of its bytes',
		async () => {
			const site = await loadSite()
			const digest = createHash('sha256').update(skillMarkdown(site)).digest('hex')

			expect(JSON.parse(skillIndex(site))).toEqual({
				$schema: 'https://schemas.agentskills.io/discovery/0.2.0/schema.json',
				skills: [
					{
						name: skillName,
						type: 'skill-md',
						description: expect.stringContaining(site.summary),
						url: `${site.origin}/.well-known/agent-skills/${skillName}/SKILL.md`,
						digest: `sha256:${digest}`,
					},
				],
			})
		},
		reading,
	)
})
