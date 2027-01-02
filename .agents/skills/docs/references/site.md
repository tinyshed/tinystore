# What the site adds to a page

Read this when a page needs one of these. Most pages need code, a table and
nothing else.

- [A tour in steps](#a-tour-in-steps), [scenes](#scenes), [diagrams](#diagrams), [charts](#charts)
- [Fences and languages](#fences-and-languages), [callouts, tables, links](#callouts-tables-links)
- [Generated pages](#the-api-pages), [the landing page](#the-landing-page), [the packages' pages](#the-packages-pages)

## A tour in steps

A page that walks through one program a piece at a time, as Quickstart
does, wraps those sections in `<div data-steps>`, a blank line, the sections,
a blank line and `</div>`. GitHub shows the sections as they are; the site
numbers their `##` headings and joins them with a line. Its anchors and its
"On this page" stay the same.

## Scenes

A scene is a short animation of a real situation, played beside the code that
handles it: a buyer double-clicks "Pay", a worker crashes mid-email. Write it
as text in a ` ```scene ` fence. GitHub and agents read the text; the site
plays it, marks the code's line each step runs, and turns it on its side on a
phone.

````md
```scene
code ts
  const charges = store.once<Receipt>('charges', { keep: '1d' })
  return charges.run(key, () => stripe.charge(order, key))
end
actor buyer  "Buyer"  at 8,50  icon=user
actor kv     "kv.db"  at 50,50 icon=database
actor stripe "Stripe" at 92,50 icon=credit-card
link buyer kv
link kv stripe
set stripe "charged: 0"

step "The buyer clicks Pay twice." line=2
  send buyer -> kv "run key-7f"
  & send buyer -> kv "run key-7f" ghost
step "Stripe charges the card once." line=2
  send kv -> stripe "charge"
  set stripe "charged: 1"
  send stripe -> buyer "receipt" color=ok
```
````

| Line                                     | What it does                                                                 |
|------------------------------------------|------------------------------------------------------------------------------|
| `code ts` … `end`                        | the program the scene plays, highlighted, its calls linked to the reference  |
| `actor <id> "<label>" at x,y icon=…`     | who is on stage, in percent of the stage; icons are `src/lib/scene/icons.ts` |
| `link a b`, `cut a b`, `unlink a b`      | a cable between two actors, cut, or taken away                               |
| `set a "…"`, `add a "…"`, `strike a "…"` | an actor's line of state: replaced, appended, crossed out                    |
| `mark a home`, `copy`, `down`            | a badge: a home with a halo, a copy, a server cut off                        |
| `step "<caption>" line=3-4`              | a caption, and the code's lines the step runs                                |
| `send a -> b "<label>"`                  | a packet along an arc; `color=ok`, `color=bad`, `lost`, `ghost`              |
| `say a "…"`, `pulse a`, `wait 400`       | a word beside an actor, a ring, a pause                                      |
| `&` before an action                     | runs it with the action before it                                            |

### When a page gets a scene

A scene costs the reader half a minute, so it has to show what code and a
sentence cannot. A section gets one when all three hold:

1. **Something happens over time between two or more parties**: requests at
   once, a worker and a queue, a home and its copies. One call that returns a
   value is a code block with its result in a comment.
2. **The outcome is a guarantee the reader would otherwise have to take on
   trust**: a card charged once, a job that survives a crash, a write lost in
   a failover. If nothing can go wrong, there is nothing to show.
3. **The page shows the code that handles it**, and the scene plays that code
   with `line=` on each step.

Never for options, defaults or limits (a table), for how the parts fit
together at rest (a [diagram](#diagrams)), or to decorate.

### Where it goes

- **Under the heading that names the situation**, `## What a crash does` or
  `## Clicks that arrive twice`, after the code block that introduces the
  call, never before the page's lead and first code.
- **The sentence after it states the rule** the scene showed, in one plain
  sentence, with the contract's id where one exists. The page must say
  everything without the scene: GitHub, an agent and a reader with motion
  turned off read the text.
- **At most one scene a page.**

### How to write one

- **Tell one situation a reader recognises**, three to six steps, each caption
  one or two plain sentences about what happens and why it matters.
- **Show the code that handles it**, with `line=` on each step, so that the
  reader sees which line does what.
- Actors stand in columns, left to right in the order things happen; a phone
  turns each column into a row.
- Everything is checked at build time: an unknown actor, verb, icon or line
  fails the build, naming the scene's line.

## Diagrams

How parts fit together at rest, or the states something moves through, is a
diagram: a ` ```mermaid ` flowchart, which GitHub draws as it is and the site
lays out with ELK when it is built, into an SVG in the scene's visual language
(tiles, cables, the accent for what stands out) and both themes. Never ASCII
boxes and arrows in a `text` fence.

````md
```mermaid
flowchart TB
  sdk[Bun · Node · Python · Go program<br>SDK: one typed API per language]
  subgraph ways [Frames of the wire protocol]
    pipe[the pipe<br>in process]
    server[a server<br>TCP and TLS, tokens]
  end
  core[(engines · store · SQLite)]
  sdk --> pipe & server
  pipe & server -->|frames| core
  rust[Rust program] ==>|direct calls| core
```
````

| Written                          | Draws                                            |
|----------------------------------|--------------------------------------------------|
| `flowchart LR` or `flowchart TB` | the direction; an `LR` one turns `TB` on a phone |
| `id[box]`, `id(state)`           | a box; a state, rounder                          |
| `id([start])`, `id[(file)]`      | where a flow begins; a SQLite file, a cylinder   |
| `a --> b`, `a -->\|label\| b`    | an arrow, and its label                          |
| `a ==> b`, `a --- b`             | an arrow that stands out; a line without a head  |
| `a & b --> c`                    | several boxes at once                            |
| `subgraph id [Title]` … `end`    | a group drawn around its boxes                   |
| `<br>` in a label                | a line break                                     |

- **Only that much of Mermaid is read**, what the docs' diagrams use: any
  other line fails the build, naming the page and the line, rather than
  drawing something other than GitHub. Add a feature to
  `web/src/lib/diagram/parse.ts` only when a diagram needs it.
- **Write it in the order it reads.** Boxes keep the source's order within a
  rank, and a cycle is broken at the arrow that goes back against it, so a
  flow starts where its first line does.
- **Keep it within the column**, 800 units wide: `bun test` lays out every
  diagram of the docs and fails one that is wider, that puts a box or a label
  over another box, runs an arrow through a box, crosses two arrows or breaks
  the source's order. Break a long label with `<br>`, or draw it `TB`.
- **The sentence before or after says what it shows**: an agent and a screen
  reader get its boxes and arrows as text, not its meaning.
- A file tree is a ` ```tree ` fence, drawn with `├──`, `└──` and `│` or
  indented two spaces a level; a name ends at two spaces, and what follows is
  its note. GitHub shows it as text, and the site as folders and files with
  their notes beside them. A byte layout, a terminal's output and an
  annotated log stay `text` fences: they are not diagrams.

## Charts

A number that changed, a release's speed-up, a size before and after, is a
chart: a ` ```mermaid ` `xychart-beta`, which GitHub draws as Mermaid and the
site draws when it is built, in the landing page's cards' colours and both
themes. A pointer over a category, or a tap, shows its values in a card.

````md
```mermaid
xychart-beta
  title "Counting a day of events, ms"
  x-axis [count, top, aggregate]
  y-axis "ms"
  bar "0.13" [670, 812, 790]
  bar "0.14" [0.4, 96, 76]
```
````

| Written                                   | Draws                                                          |
|-------------------------------------------|----------------------------------------------------------------|
| `xychart-beta`, `xychart-beta horizontal` | bars up, or across; bars up turn across on a phone             |
| `title "…"`                               | the title, over the chart                                      |
| `x-axis "title" [a, b, c]`                | the categories, a value of each series a category              |
| `x-axis "title" 1 --> 8`                  | a range, the values spread evenly over it                      |
| `y-axis "title" 0 --> 100`                | the values' title and range; without a range, zero to the most |
| `bar "name" [1, 2, 3]`                    | a series of bars, a category's bars side by side               |
| `line "name" [1, 2, 3]`                   | a series as a line, a dot at each value                        |

- **The last series is the one the chart is about**, the release's own
  numbers: it wears the accent, and those before it greys. Write the old
  first and the new last.
- **A chart of several series names each**, for its legend; four at most.
  GitHub draws several bar series over each other, the site beside each other.
- **A value is shown as it is written**, `0.40` as `0.40`, at its bar's end
  when every bar has room for its value, and in the card under the pointer
  always. A line's dots are labelled only when it is the chart's one series.
- **A number in a chart is a measurement**, and carries its environment in the
  sentence beside it, as the root `AGENTS.md` asks of every figure.
- Every other line of Mermaid's chart fails the build, naming the page and the
  line; `web/src/lib/chart/parse.ts` reads it, and `chart.test.ts` draws every
  chart of the docs at both widths.

## Fences and languages

Code blocks written one after another, with nothing between them, become one
block with a tab for each language. The site remembers the reader's choice on
every page.

````md
```ts
const ai = store.quota('ai', { daily: '100/1d', weekly: '300/7d' })
```

```python
ai = store.quota("ai", daily="100/1d", weekly="300/7d")
```

```go
ai, err := kv.OpenQuota(store, "ai", kv.Window("daily", 100, 24*time.Hour), kv.Window("weekly", 300, 7*24*time.Hour))
```

```rust
let ai = store.quota("ai").window("daily", 100, Duration::from_hours(24)).open()?;
```
````

- `ts` is the tab for Bun and Node, `python` for Python, `go` for Go and
  `rust` for Rust. The switch always shows them in the order Bun, Python, Go,
  Rust.
- **Every call in a block is checked against the API reference.** The site
  follows each chain from `store`, from a variable an earlier block of the
  same language assigned, from a Rust type's `Type::new` or a Go package's
  `kv.OpenQuota`, and links each call it resolves to its reference page,
  where a click opens its signature. A call on a type the reference knows
  that it does not list fails the build, so an example cannot use an API that
  is gone. A call on a variable whose type the page never shows is left plain:
  open a handle in the page's first block so that its calls are checked.
- `title="…"` gives a block a file name, and several titled blocks of one
  language become files of one block. Leave the title off a single snippet.
  Two untitled blocks of the same language stay two separate blocks.
- A shell command joins a language's tab with `for`: ` ```sh for=bun `.
  A block whose every fence says `for` and that misses a language is shown
  only to readers of the languages it names, as ` ```toml for=rust ` with
  `.cargo/config.toml` is to Rust's; a block of plain ` ```rust ` is shown
  to everyone.
- `mark=3`, or `mark=2-4,7`, marks the lines the text after the block talks
  about, and the site dims the others until the reader points at the block.
  Each language's fence has its own line numbers, so each says its own.
- Lines that a logger prints on a terminal go in a ` ```log ` fence. The site
  colours them as the console does: the time and `key=` dim, the level in its
  colour, the stream cyan. GitHub shows the fence as plain text.
- **Every block shows all four languages.** If one is missing, the page says
  why, for example because only Go declares a schema from structs. A reader
  who chose Python and only finds Go has learned nothing.
- **Use the same names for handles on every page**: `store` for the store and
  `db` for an SQL database, in every language. Everything else opens from
  them, as each engine's guide shows.
- **In Go, check the errors that the page is about**, and leave the others as
  plain `err` assignments, like the package READMEs do. A short tour may start
  its Go block with `// errors left out`.
- **In the text, describe the idea instead of one language's spelling**, because
  `with` and `labels` are the same idea. Where the page introduces an option,
  give its spellings once, in one inline code in the switch's order:
  `` `defaultTtl / default_ttl / DefaultTTL / default_ttl` ``. The site shows
  the spelling of the reader's language and the others on a hover; GitHub
  and the markdown copy show all four.
- **Text about one language goes in a block for it**: `<div data-for="rust">`,
  a blank line, the paragraphs and their code, a blank line and `</div>`, or
  `<span data-for="go">` inside a sentence; `data-for="go rust"` names
  several. The site shows it only to a reader who picked one of them, Bun
  until one is, under the language's name; GitHub and the markdown copy show
  it to everyone, so it still starts "In Rust, …". Keep a sentence that every
  reader needs outside it.
- **Write durations the way each language does**: `15*time.Minute` in Go,
  `Duration::from_mins(15)` in Rust, `'15m'` in Bun and Python. A bare number
  means milliseconds in Bun and seconds in Python.
- **Run the code if you can.** A complete program on a page, like the one in
  Quickstart, should be one you have run in all four languages.

## Callouts, tables, links

- A callout is a GitHub alert whose first line is bold. The bold line is the
  callout's label:

  ```md
  > [!NOTE]
  > **Counters**
  > `increase` is for counters.
  ```

  The kinds are GitHub's: NOTE, TIP, IMPORTANT, WARNING and CAUTION.
- A contract's id in the prose, `(contract STORE-05)`, is drawn as a link to
  `CONTRACTS.md` whose click or tap opens the promise in a card: write the
  id, and the site does the rest. An id in code, a link or a heading stays
  text.
- Align every table, its cells padded so that the pipes line up: `just
  tables` does it, and the site's tests fail on a table that is not aligned.
- A table with an empty header row, `| | |`, is drawn as rows without a
  header. Text in backticks is drawn in a monospace font.
- Write links relative to the file, as on GitHub. A link to a page stays on
  the site. A link to any other file of the repository opens on GitHub, at the
  commit the site was built from, and an image is served by the site. A link
  to a file or a heading that doesn't exist fails the build.
- `<!-- … -->` is a note for whoever edits the file. GitHub and the site don't
  show it, and the markdown copy leaves it out.

## The API pages

`docs/reference/api.md` and `docs/reference/<language>/<engine>.md` are
generated from the source by `bun run reference` in `web/`, and the tests fail
when they are stale. Never edit them: an API page says what the doc comments
say, so fix a comment in the code and run it again. A new engine, or a new
module of one, is added to `web/src/lib/content/api.ts` and to `sources` in
`reference.ts`. `web/AGENTS.md` says how each language is read.

## The landing page

`web/landing.md` contains all the words of the landing page:

- the `#` heading is the headline, and the paragraph after it is the pitch;
- its code blocks are the sample, one per language;
- the table under `## Engines` is the list of engines;
- the section after it is the numbers: its heading, a legend table and a
  caveat paragraph.

The design lives in `web/src/routes/+page.svelte`. The benchmark cards are
read from the SVGs in the README, so their numbers are never typed twice. Link
each engine's row to its overview page once that page exists, and to its
package README until then.

The README shows the same headline, pitch, sample and engines. After you
change them in `web/landing.md`, run `bun run readme` in `web/` to write them
into the README. The site's tests fail until the two match, and also when a
link in the README leads nowhere.

## The packages' pages

npm shows `sdk/js/README.md` and PyPI shows `sdk/python/README.md`. Each is a
short page for someone who found the package there: the headline, a paragraph
on how the SDK reaches a store, the sample in its own language, the engines,
how to connect, the command line, and links to the guides. Keep every call and
option in the API reference, `docs/reference/`, not on the package page.

- `bun run readme` in `web/` writes the headline, the sample and the engines from
  `web/landing.md`, in the package's language only.
- Every link is absolute, to `https://github.com/tinyshed/tinystore/blob/main/…`,
  because npm and PyPI can't follow a relative link. The site's tests fail on a
  relative link and on a link to a file that doesn't exist.
- Use plain markdown. npm drops centring HTML, and neither registry shows
  GitHub's `> [!NOTE]` callouts.
