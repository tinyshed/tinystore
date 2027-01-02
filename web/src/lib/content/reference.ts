import { execFileSync } from 'node:child_process'
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join, posix, relative } from 'node:path'
import ts from 'typescript'

import {
	type ApiEngine,
	type ApiLanguage,
	apiEngines,
	apiFile,
	apiIndexFile,
	apiLanguageNames,
	apiLanguages,
} from './api'
import { type Item, withInherited } from './inherited'
import { checkout } from './repo'
import { rustdoc, rustItems, rustSources } from './rustdoc'
import { alignTables } from './tables'

/**
 * The API pages: every public name of an engine in Go, Bun and Python,
 * generated from the source into docs/reference/<language>/<engine>.md, and
 * their index. `bun run reference` writes them and the tests fail when a
 * page is not what the source says, so a page is the code's doc comments and
 * nothing else.
 *
 * Go is read by web/reference/go and Python by web/reference/python.py, each
 * printing inherited.ts's Item as JSON; TypeScript is read here, from the
 * declarations the compiler emits.
 */

/** Where each language keeps an engine. */
interface Sources {
	/** the Go package's directory under sdk/go, '' for the root's tinystore */
	go: string
	/** the files of the Go package that are this engine's, when it shares the package */
	goFiles?: string[]
	/** the engine's other Go packages, whose names the page writes with theirs */
	goAlso?: string[]
	/** sdk/js/src modules, in the order the page lists them */
	bun: string[]
	/** sdk/python/src/tinystore modules */
	python: string[]
}

const sources: Record<string, Sources> = {
	store: {
		go: '',
		goFiles: ['store.go', 'tinystore.go', 'page.go', 'calendar.go'],
		goAlso: ['limits'],
		bun: [
			'store',
			'connection',
			'clock',
			'errors',
			'handles',
			'cancel',
			'time',
			'schema',
			'wire/codec',
		],
		python: ['store', '_page', 'clock', 'errors', 'bounds'],
	},
	sql: {
		go: 'sqldb',
		bun: ['sql', 'query', 'live', 'log', 'undo', 'mirror'],
		python: ['sql', '_handles', 'query', '_live', 'logs', 'undo', 'mirror'],
	},
	kv: {
		go: 'kv',
		bun: ['kv', 'limits', 'once', 'tx'],
		python: ['kv', 'limits', 'once', 'tx'],
	},
	jobs: { go: 'jobs', bun: ['jobs'], python: ['jobs'] },
	blobs: { go: 'blobs', bun: ['blobs', 'directory'], python: ['blobs', 'directory'] },
	search: { go: 'search', bun: ['search'], python: ['search'] },
	channels: { go: 'channels', bun: ['channels'], python: ['channels'] },
	locks: { go: 'locks', bun: ['locks'], python: ['locks'] },
	config: {
		go: '',
		goFiles: [
			'config.go',
			'config_declare.go',
			'config_layers.go',
			'config_json.go',
			'config_load.go',
		],
		bun: ['config'],
		python: ['config'],
	},
	records: {
		go: 'records',
		goAlso: ['console'],
		bun: ['records', 'logger', 'console', 'trace', 'trace-calls'],
		python: ['records', 'logger', 'trace', '_console', '_trace_calls', '_calls'],
	},
	metrics: { go: 'metrics', bun: ['metrics', 'instruments'], python: ['metrics', 'instruments'] },
	backup: { go: '', goFiles: ['backup.go'], bun: ['backup'], python: ['backup'] },
}

const fences: Record<ApiLanguage, string> = { bun: 'ts', python: 'python', go: 'go', rust: 'rust' }

export interface ApiPage {
	file: string
	markdown: string
}

/** Every engine's page in every language, then the index of them all. */
export function apiPages(root = checkout()): ApiPage[] {
	everyGoFileHasAPage(root)
	everyModuleHasAPage(root)
	const bun = bunReader(root)
	const crate = rustdoc(root)
	const pages = apiEngines.flatMap(engine => {
		const source = sourcesOf(engine)
		return apiLanguages.map(language => {
			const items =
				language === 'go'
					? [
							...goItems(root, source.go, source.goFiles),
							...(source.goAlso ?? []).flatMap(pkg => named(goItems(root, pkg), pkg)),
						]
					: language === 'python'
						? pythonItems(root, source.python)
						: language === 'rust'
							? rustItems(crate, engine.slug)
							: bun(source.bun)
			return {
				file: apiFile(language, engine.slug),
				markdown: render(language, engine, source, items),
			}
		})
	})
	return [...pages, { file: apiIndexFile, markdown: indexPage() }]
}

/** Fails on a file of the Go module's root package no page takes: its functions would be in no reference. */
function everyGoFileHasAPage(root: string): void {
	const taken = new Set(Object.values(sources).flatMap(source => source.goFiles ?? []))
	const files = readdirSync(join(root, 'sdk/go')).filter(
		file => file.endsWith('.go') && !file.endsWith('_test.go'),
	)
	const left = files.filter(file => !taken.has(file))
	if (left.length > 0) {
		throw new Error(
			`reference.ts puts sdk/go's ${left.join(', ')} on no page: name it in an engine's goFiles`,
		)
	}
}

/** Python's modules whose names the package calls as it loads and exports none of. */
const unexported = ['_gone']

/** Fails on a module the Bun or the Python package exports names from that no page takes. */
function everyModuleHasAPage(root: string): void {
	const exporters = {
		bun: { entry: 'sdk/js/src/index.ts', from: /^(?:\}|export) .*from '\.\/([\w/-]+)\.ts'$/gm },
		python: { entry: 'sdk/python/src/tinystore/__init__.py', from: /^from \.(\w+) import/gm },
	}
	for (const [language, { entry, from }] of Object.entries(exporters)) {
		const taken = Object.values(sources).flatMap(source => source[language as 'bun' | 'python'])
		const text = readFileSync(join(root, entry), 'utf8')
		const left = [...text.matchAll(from)]
			.map(match => match[1] ?? '')
			.filter(each => !taken.includes(each) && !unexported.includes(each))
		if (left.length > 0) {
			throw new Error(
				`reference.ts puts ${left.join(', ')} of ${entry} on no page: name it in an engine's sources`,
			)
		}
	}
}

function sourcesOf(engine: ApiEngine): Sources {
	const source = sources[engine.slug]
	if (source === undefined) {
		throw new Error(`reference.ts has no sources for the ${engine.slug} engine`)
	}
	return source
}

// --- rendering ---------------------------------------------------------------

function indexPage(): string {
	const header = ['Engine', ...apiLanguages.map(language => apiLanguageNames[language])]
	const rows = apiEngines.map(engine => [
		`[${engine.title}](../${engine.guide})`,
		...apiLanguages.map(language => `[${engine.title} API](${language}/${engine.slug}.md)`),
	])
	const table = [header, header.map(() => '---'), ...rows].map(row => `| ${row.join(' | ')} |`)

	return alignTables(
		[
			'# API reference',
			'',
			'Every public type, function and method of TinyStore in Bun and Node, Python, Go and Rust, ' +
				'generated from the source with its signature and doc comment. Use it to look up an ' +
				'exact name or type. The guides explain how to use each engine.',
			'',
			...table,
			'',
			'## For AI agents',
			'',
			"Each language's whole API is also one plain-text file at the root of the site: " +
				'`llms-bun.txt`, `llms-python.txt`, `llms-go.txt` and `llms-rust.txt`. `llms.txt` lists them, and ' +
				'`llms-full.txt` contains the guides without the API pages.',
			'',
			'<!-- Generated by `bun run reference` in web/. Edit web/src/lib/content/api.ts, not this file. -->',
			'',
		].join('\n'),
	)
}

function render(language: ApiLanguage, engine: ApiEngine, source: Sources, items: Item[]): string {
	const links = apiLanguages
		.filter(other => other !== language)
		.map(other => `[${apiLanguageNames[other]}](../${other}/${engine.slug}.md)`)
	const others = `${links.slice(0, -1).join(', ')} and ${links.at(-1)}`

	const lines = [
		`# ${engine.title} API for ${apiLanguageNames[language]}`,
		'',
		`Every public ${noun(language)} of ${what(engine)} in ${packageOf(language, engine.slug, source, items)}, ` +
			`generated from its source. The [${engine.title} guide](../../${engine.guide}) explains how ` +
			`to use them, and the ${others} pages list the same API.`,
		'',
	]
	for (const item of items) {
		lines.push(...section('##', item, fences[language]))
		for (const member of item.members ?? []) {
			lines.push(...section('###', member, fences[language]))
		}
	}
	lines.push(
		`<!-- Generated by \`bun run reference\` in web/ from ${sourceOf(language, source)}. Edit the doc comments there, not this file. -->`,
		'',
	)
	return lines.join('\n')
}

function section(level: string, item: Item, fence: string): string[] {
	const out = [`${level} ${item.name}`, '', `\`\`\`${fence}`, item.code.trimEnd(), '```', '']
	if (item.doc !== '') {
		out.push(escapeProse(item.doc), '')
	}
	return out
}

function what(engine: ApiEngine): string {
	return engine.slug === 'store' ? 'the store' : `the ${engine.title} engine`
}

function noun(language: ApiLanguage): string {
	if (language === 'rust') {
		return 'type, trait and function'
	}
	return language === 'go' ? 'type, function and constant' : 'class, function and type'
}

/** Where an engine's items are; in Rust its module of the async API only once it lists an item. */
function packageOf(language: ApiLanguage, engine: string, source: Sources, items: Item[]): string {
	if (language === 'go') {
		const paths = [source.go, ...(source.goAlso ?? [])].map(
			pkg => `\`${goModule}${pkg === '' ? '' : `/${pkg}`}\``,
		)
		return paths.join(' and ')
	}
	if (language === 'rust') {
		const awaited = items.some(item => item.name.startsWith('aio::'))
		return (
			rustSources[engine]?.modules
				.filter(module => awaited || !module.startsWith('aio'))
				.map(module => `\`tinystore${module === '' ? '' : `::${module}`}\``)
				.join(' and ') ?? '`tinystore`'
		)
	}
	return language === 'bun' ? '`@tinyshed/tinystore`' : '`tinystore`'
}

function sourceOf(language: ApiLanguage, source: Sources): string {
	if (language === 'go') {
		const dirs = [source.go, ...(source.goAlso ?? [])].map(pkg =>
			pkg === ''
				? (source.goFiles ?? []).map(file => `sdk/go/${file}`).join(', ')
				: `sdk/go/${pkg}/`,
		)
		return dirs.join(' and ')
	}
	if (language === 'bun') {
		return source.bun.map(module => `sdk/js/src/${module}.ts`).join(', ')
	}
	if (language === 'rust') {
		return 'crates/tinystore through rustdoc'
	}
	return source.python.map(module => `sdk/python/src/tinystore/${module}.py`).join(', ')
}

/**
 * A doc comment's `<` written as text, so that the site, which passes HTML
 * through, shows `Setting<string>` instead of opening a tag. Code spans and
 * indented code are left as they are.
 */
export function escapeProse(markdown: string): string {
	let code = false
	let blank = true
	return markdown
		.split('\n')
		.map(line => {
			if (/^```/.test(line)) {
				code = !code
			}
			const indented = /^( {4}|\t)/.test(line) && (blank || code)
			blank = line.trim() === '' || indented
			if (code || indented) {
				return line
			}
			return line
				.split(/(`[^`]*`)/)
				.map(part => (part.startsWith('`') ? part : part.replaceAll('<', '&lt;')))
				.join('')
		})
		.join('\n')
}

// --- Go and Python, by their own programs ------------------------------------

/** A sub-package's items, each named as a program writes it: console.Handler. */
function named(items: Item[], pkg: string): Item[] {
	const prefix = `${pkg.slice(pkg.lastIndexOf('/') + 1)}.`
	return items.map(item => ({
		...item,
		name: prefix + item.name,
		members: item.members?.map(member => ({ ...member, name: prefix + member.name })),
	}))
}

const goModule = 'tinyshed.org/tinystore'

function goItems(root: string, pkg: string, files: string[] = []): Item[] {
	const importPath = `${goModule}${pkg === '' ? '' : `/${pkg}`}`
	const dir = join(root, 'sdk/go', pkg)
	const out = execFileSync('go', ['run', './reference/go', dir, importPath, ...files], {
		cwd: join(root, 'web'),
		env: { ...process.env, GOWORK: 'off' },
		encoding: 'utf8',
	})
	return (JSON.parse(out) as { items: Item[] }).items
}

function pythonItems(root: string, modules: string[]): Item[] {
	const script = join(root, 'web/reference/python.py')
	const out = execFileSync(python(), [script, join(root, 'sdk/python/src/tinystore'), ...modules], {
		encoding: 'utf8',
		env: { ...process.env, PYTHONIOENCODING: 'utf-8', PYTHONUTF8: '1' },
	})
	return (JSON.parse(out) as { items: Item[] }).items
}

// Windows's python3 is a shortcut to the Store unless Python came from there
function python(): string {
	return process.env.PYTHON ?? (process.platform === 'win32' ? 'python' : 'python3')
}

// --- TypeScript, from the declarations the compiler emits --------------------

/**
 * A reader of sdk/js's modules. A name is public when index.ts exports it
 * or Store keeps an instance of it, as store.kv keeps a Kv.
 */
function bunReader(root: string): (modules: string[]) => Item[] {
	const source = join(root, 'sdk/js/src')
	const declarations = emitDeclarations(source)
	const exported = reexported(source, exportedNames(readFileSync(join(source, 'index.ts'), 'utf8')))
	const kept = keptByStore(readFileSync(join(source, 'store.ts'), 'utf8'))
	const classes = classesOf(declarations)

	return modules => {
		const items: Item[] = []
		for (const module of modules) {
			const text = declarations.get(module)
			if (text === undefined) {
				throw new Error(`the compiler emitted no declarations for sdk/js/src/${module}.ts`)
			}
			const isPublic = (name: string, from = module) =>
				exported.has(`./${from}.ts:${name}`) || exported.has(`./${from}.ts:*`) || kept.has(name)
			items.push(...declarationItems(text, isPublic, classes, module))
		}
		return items
	}
}

/** Each module's declarations by its path under src, without .ts: `kv`, `wire/codec`. */
function emitDeclarations(source: string): Map<string, string> {
	const program = ts.createProgram([join(source, 'index.ts')], {
		target: ts.ScriptTarget.ESNext,
		module: ts.ModuleKind.Preserve,
		moduleResolution: ts.ModuleResolutionKind.Bundler,
		allowImportingTsExtensions: true,
		rewriteRelativeImportExtensions: true,
		resolveJsonModule: true,
		strict: true,
		exactOptionalPropertyTypes: true,
		skipLibCheck: true,
		declaration: true,
		// what the package's declarations leave out is no program's to call
		stripInternal: true,
		emitDeclarationOnly: true,
		types: [],
	})
	const out = new Map<string, string>()
	program.emit(undefined, (file, text) => {
		out.set(
			relative(source, file)
				.replace(/\\/g, '/')
				.replace(/\.d\.ts$/, ''),
			text,
		)
	})
	return out
}

/**
 * What index.ts exports, as `./kv.ts:Bucket`: the module and the name it has
 * there, since metrics' Bucket is exported as MetricsBucket beside kv's.
 * `export *` is `./errors.ts:*`.
 */
function exportedNames(index: string): Set<string> {
	const file = ts.createSourceFile('index.ts', index, ts.ScriptTarget.ESNext)
	const names = new Set<string>()
	for (const statement of file.statements) {
		if (!ts.isExportDeclaration(statement) || statement.moduleSpecifier === undefined) {
			continue
		}
		const from = (statement.moduleSpecifier as ts.StringLiteral).text
		const clause = statement.exportClause
		if (clause === undefined) {
			names.add(`${from}:*`)
		} else if (ts.isNamedExports(clause)) {
			for (const element of clause.elements) {
				names.add(`${from}:${(element.propertyName ?? element.name).text}`)
			}
		}
	}
	return names
}

/**
 * What index.ts exports, with what a module exports on behalf of another:
 * metrics.ts exports instruments.ts's Counter, which index.ts takes from
 * metrics.ts, so `./instruments.ts:Counter` is public too.
 */
function reexported(source: string, exported: Set<string>): Set<string> {
	const all = new Set(exported)
	const modules = new Set([...exported].map(name => name.slice(0, name.lastIndexOf(':'))))
	for (const module of modules) {
		const text = readFileSync(join(source, module), 'utf8')
		for (const name of exportedNames(text)) {
			const at = name.lastIndexOf(':')
			const [from, original] = [name.slice(0, at), name.slice(at + 1)]
			if (exported.has(`${module}:${original}`) || exported.has(`${module}:*`)) {
				all.add(`./${posix.join(posix.dirname(module), from)}:${original}`)
			}
		}
	}
	return all
}

/** The classes of Store's own public fields, `readonly kv: Kv`, and of none it keeps to itself, as `#link: Link`. */
function keptByStore(store: string): Set<string> {
	const file = ts.createSourceFile('store.ts', store, ts.ScriptTarget.ESNext)
	const kept = new Set<string>()
	const visit = (node: ts.Node) => {
		if (ts.isClassDeclaration(node) && node.name?.text === 'Store') {
			for (const member of node.members) {
				if (
					ts.isPropertyDeclaration(member) &&
					isPublicMember(member) &&
					member.type !== undefined
				) {
					kept.add(member.type.getText(file))
				}
			}
		}
		ts.forEachChild(node, visit)
	}
	visit(file)
	return kept
}

/** A class as a module declares it. */
interface ClassOf {
	node: ts.ClassDeclaration
	file: ts.SourceFile
	module: string
}

/** Whether a program may name what a module declares. */
type IsPublic = (name: string, module?: string) => boolean

/** Every class of every module, those no page lists among them: a handle has their calls. */
function classesOf(declarations: Map<string, string>): ClassOf[] {
	return [...declarations].flatMap(([module, text]) => {
		const file = ts.createSourceFile('module.d.ts', text, ts.ScriptTarget.ESNext, true)
		return file.statements.filter(ts.isClassDeclaration).map(node => ({ node, file, module }))
	})
}

/** The class another extends: its own module's of that name, or else the package's. */
function baseOf({ node, file, module }: ClassOf, classes: ClassOf[]): ClassOf | undefined {
	const name = extendedBy(node)?.expression.getText(file)
	const found = classes.filter(each => each.node.name?.text === name)
	return found.find(each => each.module === module) ?? found[0]
}

/** `TxQueue<T>` of `class Queue<T> extends TxQueue<T>`. */
function extendedBy(node: ts.ClassDeclaration): ts.ExpressionWithTypeArguments | undefined {
	return node.heritageClauses?.find(clause => clause.token === ts.SyntaxKind.ExtendsKeyword)
		?.types[0]
}

function declarationItems(
	text: string,
	isPublic: IsPublic,
	classes: ClassOf[],
	module: string,
): Item[] {
	const file = ts.createSourceFile('module.d.ts', text, ts.ScriptTarget.ESNext, true)
	const items: Item[] = []
	for (const statement of file.statements) {
		const name = declaredName(statement)
		if (name === undefined || !isPublic(name)) {
			continue
		}
		const last = items.at(-1)
		if (ts.isFunctionDeclaration(statement) && last?.name === name) {
			last.code += `\n${codeOf(statement, file)}`
			last.doc ||= docOf(statement, file)
			continue
		}
		items.push(
			ts.isClassDeclaration(statement)
				? classItem({ node: statement, file, module }, isPublic, classes)
				: { name, code: codeOf(statement, file), doc: docOf(statement, file) },
		)
	}
	return items
}

function declaredName(statement: ts.Statement): string | undefined {
	if (ts.isVariableStatement(statement)) {
		const name = statement.declarationList.declarations[0]?.name
		return name !== undefined && ts.isIdentifier(name) ? name.text : undefined
	}
	if (
		ts.isClassDeclaration(statement) ||
		ts.isInterfaceDeclaration(statement) ||
		ts.isTypeAliasDeclaration(statement) ||
		ts.isFunctionDeclaration(statement) ||
		ts.isEnumDeclaration(statement)
	) {
		return statement.name?.text
	}
	return undefined
}

/** A class with its own calls and those of the classes it extends, whether a page lists them or not. */
function classItem(own: ClassOf, isPublic: IsPublic, classes: ClassOf[]): Item {
	const { node, file } = own
	const name = node.name?.text ?? ''
	const base = baseOf(own, classes)
	const unlisted = base !== undefined && !isPublic(base.node.name?.text ?? '', base.module)
	const fields = [...(unlisted ? fieldsOf(base, own) : []), ...fieldsOf(own)]
	let head = text(file, node.getStart(file), node.members.pos).replace(/^export (declare )?/, '')
	if (unlisted) {
		head = head.replace(` extends ${extendedBy(node)?.getText(file)}`, '')
	}
	const code = fields.length === 0 ? `${head}}` : `${head}\n${fields.join('\n')}\n}`
	return {
		name,
		code: code.replace(/\{\s*\n?\}$/, '{}'),
		doc: docOf(node, file),
		members: callsOf(own, name, classes),
	}
}

/** A class's public fields, as `heir` has them when it extends the class. */
function fieldsOf({ node, file }: ClassOf, heir?: ClassOf): string[] {
	return node.members
		.filter(member => ts.isPropertyDeclaration(member) && isPublicMember(member))
		.map(member => `    ${asHeirs(codeOf(member, file), node, heir)}`)
}

/** A class's public calls under the name `owner`, its bases' first. */
function callsOf(own: ClassOf, owner: string, classes: ClassOf[], heir?: ClassOf): Item[] {
	const { node, file } = own
	const members: Item[] = []
	for (const member of node.members) {
		if (!isPublicMember(member) || !(ts.isMethodDeclaration(member) || ts.isGetAccessor(member))) {
			continue
		}
		const name = `${owner}.${member.name.getText(file)}`
		const code = asHeirs(codeOf(member, file), node, heir)
		const last = members.at(-1)
		if (last?.name === name) {
			last.code += `\n${code}`
			last.doc ||= docOf(member, file)
			continue
		}
		members.push({ name, code, doc: docOf(member, file) })
	}
	const base = baseOf(own, classes)
	return base === undefined ? members : withInherited(members, callsOf(base, owner, classes, own))
}

/** A base's code with the types its heir gives it: of `RateLimit extends Limit<never>`, `Allowance<never>`. */
function asHeirs(code: string, base: ts.ClassDeclaration, heir: ClassOf | undefined): string {
	const given = heir === undefined ? undefined : extendedBy(heir.node)?.typeArguments
	return (base.typeParameters ?? []).reduce((text, parameter, at) => {
		const type = given?.[at]?.getText(heir?.file)
		const name = parameter.name.text
		return type === undefined || type === name
			? text
			: text.replaceAll(new RegExp(`\\b${name}\\b`, 'g'), type)
	}, code)
}

// a constructor takes the connection, so a program never calls one
function isPublicMember(member: ts.ClassElement): boolean {
	if (ts.isConstructorDeclaration(member) || ts.isPrivateIdentifier(member.name ?? member)) {
		return false
	}
	const modifiers = ts.canHaveModifiers(member) ? (ts.getModifiers(member) ?? []) : []
	return !modifiers.some(
		m => m.kind === ts.SyntaxKind.PrivateKeyword || m.kind === ts.SyntaxKind.ProtectedKeyword,
	)
}

/** The declaration as written, its doc comment and `export declare` left out. */
function codeOf(node: ts.Node, file: ts.SourceFile): string {
	return text(file, node.getStart(file), node.end)
		.replace(/^export (declare )?/, '')
		.replace(/;$/gm, '')
}

function text(file: ts.SourceFile, start: number, end: number): string {
	return file.text.slice(start, end).trim()
}

/** A JSDoc comment's text as markdown, its stars and `@` tags' braces gone. */
function docOf(node: ts.Node, file: ts.SourceFile): string {
	const ranges = ts.getLeadingCommentRanges(file.text, node.getFullStart()) ?? []
	const jsdoc = ranges.filter(r => file.text.startsWith('/**', r.pos)).at(-1)
	if (jsdoc === undefined) {
		return ''
	}
	const body = file.text.slice(jsdoc.pos + 3, jsdoc.end - 2)
	const lines = body.split('\n').map(line => line.replace(/^\s*\* ?/, ''))
	return lines
		.join('\n')
		.replace(/\{@link\s+([^}|\s]+)(?:[\s|]+([^}]+))?\}/g, (_, target, label) =>
			label === undefined ? `\`${target}\`` : label,
		)
		.trim()
}

// --- the task -----------------------------------------------------------------

/** Writes every API page from the source, returning the files that changed. */
export function writeApiPages(root = checkout()): string[] {
	const changed: string[] = []
	for (const page of apiPages(root)) {
		const path = join(root, page.file)
		let before = ''
		try {
			before = readFileSync(path, 'utf8')
		} catch {
			// a new page
		}
		if (before !== page.markdown) {
			mkdirSync(dirname(path), { recursive: true })
			writeFileSync(path, page.markdown)
			changed.push(page.file)
		}
	}
	return changed
}

if (import.meta.main) {
	for (const file of writeApiPages()) {
		process.stdout.write(`${file}: written from the source\n`)
	}
}
