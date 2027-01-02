# A release's page

A version gets its page before its release is dispatched, written from what
`bun tools/release.ts --version vX.Y.Z --notes-only --out dist` lists, in the
commit that adds its item to the Releases part of `docs/README.md`, under the
index and above the version before. The release's notes on GitHub link to the
page when the commit it is built from carries `docs/releases/vX.Y.Z.md`.

- **`# TinyStore X.Y.Z`**, then a lead that says when it came out and what it
  brings, in a few plain sentences.
- **A list of what it brings**, grouped by engine: `- **Metrics**`, and under
  it an item each, `- [Title](#section): what it does`. The site draws a row
  per engine, its name on the left and each item a line, a link to its
  section.
- **A `WARNING` callout** when a change can break a build, and what to change
  as a ` ```diff ` fence, whose rows the site tints and whose bar it leaves out.
- **A section for each item**, its shortest code in four languages and a
  link to the guide that has the details.
- **`## Changed names`**, the old call above the new one in each language;
  then `## Fixes`, `## Faster` and `## Install`, plain lists and the
  install line of each language.

A link of the newest release's page to a guide's heading,
`aggregates.md#days-in-a-time-zone`, says the release brought that section
whole: the heading gets a badge, "New in X.Y.Z", back to the release's
section. Link a heading only for a section that is new; for the details of
something new inside an older section, link the page.

Only the newest release's calls are checked against the reference: an older
page shows the API of its own version, and its calls are linked where they
still exist.

## How it is written

The reader has five minutes and two questions: what can I do now, and what
breaks when I update? Everything else is in the guides.

- 1,500 words at most, whatever the release holds. A release of twenty
  features shows the five that most programs will use, each with its code.
  The others get one line each under `## Smaller changes`, with a link.
- What breaks comes before what is new: each old line beside its new one.
- A section starts with what you can do, in one sentence, then the code. Not
  "used to ... now" at the start of every section.

Recommended, as for every page (the docs skill, "Who writes it"): Gemini
Helium writes the prose. It gets a draft with each fact and the code, made by
whoever knows the release, from the commits since the last tag, the changed
names (`just gone X.Y.Z`) and the measurements with their environment. Then
somebody else compares every sentence, code block and link with the draft.
The owner reads it before the release is dispatched.
