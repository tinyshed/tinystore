import { type ApiLanguage, apiLanguages } from '$lib/content/api'
import { loadSite } from '$lib/content/site'
import { languageSkill } from '$lib/content/skill'

import type { EntryGenerator, RequestHandler } from './$types'

export const prerender = true

export const entries: EntryGenerator = () => apiLanguages.map(language => ({ language }))

export const GET: RequestHandler = async ({ params }) =>
	new Response(languageSkill(await loadSite(), params.language as ApiLanguage), {
		headers: { 'content-type': 'text/markdown; charset=utf-8' },
	})
