---
name: docs
description: Use when a feature, a fix or a renamed call has to be told in docs/, when writing or changing any page there, the README, the packages' pages, the landing page or a release's page, and when the docs' size check fails. It keeps the docs small and in plain B1 English - what to write, where it goes, what to take out for it - and says how the site reads a page.
---

# Writing the docs

The docs once had 156,000 words on 159 pages. Each feature added a page and
nobody took one away, until nobody read them. They were written again in
37,000 words on 46 pages, for a developer who reads English at level B1 and
reads each sentence once. Your change keeps them so.

## Before you write: does it need words at all?

Take the first line that is enough:

| The reader needs                                 | Then                                                                |
|--------------------------------------------------|---------------------------------------------------------------------|
| what an option is called, its type, its default  | nothing here: the doc comment, which `bun run reference` prints     |
| what went wrong and what to write instead        | nothing here: the error's `fix`, in `protocol/errors.catalogue`     |
| to know that the feature exists                  | a row of a table, or one sentence, on the page of its engine        |
| to use it, and its surprise could cost them      | a section: the shortest code, and what happens in a crash or a race |
| a task nobody would look for on an existing page | a page, and another page or section goes or merges for it           |

Most changes are one of the first three. Then look at the page you change and
take something out: a case that is rare now, an example the new one covers, a
sentence that says what the code shows. A page that only grows is how it
began.

**One fact stands in one place.** Grep `docs/` for it before you write it,
and link to it where it is.

**Then look for what your change made false.** Grep the other pages for the
call, its option and the bound: a sentence that was true last week is the
worst kind of wrong, and no check finds it.

## The language

- Sentences of 8 to 15 words, never over 20. One idea in each.
- The 2,000 most common words, and the words a developer knows: key, job,
  transaction, timeout. A term of ours (lease, fence, epoch, digest) gets half
  a sentence the first time a page uses it.
- "You", and the present tense: "If the job fails, it runs again."
- Join thoughts with "because", "so", "but", "for example". Six short facts in
  a row with no thread are a telegram, and harder than one thought told in
  three sentences.
- No idiom, no metaphor, no semicolon, no second thought in brackets, no
  "simply", "just", "easily", "powerful", "note that".
- No contract's id and no internal number: they mean nothing to this reader.
  `operate/limits-and-promises.md` alone names them.

| Hard                                                           | Plain                                                                    |
|----------------------------------------------------------------|--------------------------------------------------------------------------|
| A lease is its attempt; settling one that ended is a conflict. | If another worker took the job, the old worker's answer changes nothing. |
| Returning commits.                                             | When your function returns, everything it wrote is saved.                |
| Expired is absent to every operation.                          | After a key expires, every call acts as if it was never there.           |

AGENTS.md, the code's comments and the contracts are written in another
voice, for the people who change TinyStore. Do not carry it over.

## The page

1. The title is the word a reader would search for.
2. The first two sentences say what problem this solves, in the reader's
   words, and make sense alone. Search results and `llms.txt` show them.
3. The shortest code that solves it, in the first screen, in all four
   languages.
4. Then the questions in the order of how many readers bring them. What one
   in a hundred meets goes last, under `## Good to know`, or nowhere.
5. A warning stands where the mistake is made and says what to do. Only for
   lost data, money, security or a wrong answer.
6. A small table of limits and defaults, and two to four links.

Headings are short and name the task: `## Commit the answer with your rows`.
A list holds things of one kind, six at most. A page makes sense for a person
or an agent that sees no other page.

## Code

- Every block shows TypeScript, Python, Go and Rust, one after another: the
  site makes tabs of them. If one is missing, say why in a sentence.
- The same names everywhere: `store`, `db`. Real-looking values, never `foo`.
- The result goes in a comment beside the call: `// undefined: a second click
  finds nothing`.
- Every call is checked against the reference when the site is built. Run a
  new example once: what was never run is wrong more often than not.

## Who writes it

Recommended, and not required: let a model of the Gemini family write the
prose of a new page or a long section. Gemini Helium wrote these docs: of the
models tried here its English is the plainest. Claude and GPT know the code
better and write denser, so they do the other half.

1. Whoever built the feature writes down the facts and the code: what it
   does, its bounds, what a crash, a race and a copy node do to it.
2. Gemini gets those facts, this skill, the page as it is, and a page that
   reads well as the measure, `kv/README.md`. It may merge and move text; it
   may not write a call or add a fact.
3. Somebody else compares each sentence with the code. In the rewrite this
   found forty wrong sentences on 21 pages, each of them good English.

Without Gemini, write it yourself by the rules above, and read it once more a
day later or in a fresh context. A row or a sentence needs none of this.

## Is it true?

Check a claim against the code, its test and CONTRACTS.md, never against
memory or another page. Shortening turns facts around. After you cut a
sentence, compare it with the old one once more, above all where it says who
waits for whom, what a crash keeps, what a copy node answers, and where it
says "never", "only" or "every".

## The size check

`web/src/lib/content/size.test.ts` counts the pages, the words of each and of
all, and the long sentences, and fails above its bounds. When it fails, take
words out. A bound is raised only by the owner, in a commit that says why.

## Where things are

| For                                                                 | Read                                                     |
|---------------------------------------------------------------------|----------------------------------------------------------|
| scenes, diagrams, charts, callouts, fences, the landing and READMEs | [references/site.md](references/site.md)                 |
| a release's page                                                    | [references/release-page.md](references/release-page.md) |
| the sidebar and every page's address                                | `docs/README.md`                                         |
| a call in any language                                              | `docs/reference/`, then the code and its tests           |
| what an agent is told of each package                               | the packages' skills, which change with a call too       |

## Before you commit

```sh
cd web && bun run check && bun test && bun run build
```

Read your page once as somebody who came from a search and has never seen
TinyStore. Where you would stop, they will.
