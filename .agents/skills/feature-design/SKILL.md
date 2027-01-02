---
name: feature-design
description: Use before building any new feature of TinyStore, or when an issue, an idea or the owner asks for a new call, option, handle or engine, asks to merge, shrink or break calls, or says "should we add" - to decide, before any code, whether the store needs it at all, whether a call that exists can answer it, whether breaking the API buys something better, or whether a new call is worth its place. Use it also when several issues are open at once, since they often share one root.
---

# Deciding what a feature should be

An issue names a call because that is what its author could think of. Built
as asked, each leaves one call more and the next one harder to find. Sixteen
issues once asked for sixteen features, and under them lay one fact: the
store had seen what happened and answered only "ok". Four foundations in the
core served them all, and once the repeats they brought were folded, Bun's
surface was six calls larger than before.

This skill ends in a decision on one page, before any code. Names, wire, SDKs
and docs are the `api-change` skill's, which begins where this ends.

## 1. Find what is missing, not what was asked

- Write the **scene**: the lines a program has to write today, from the issue
  or a guide, and what goes wrong in them: a race, a loss, a wait, a rule
  repeated by hand. No scene, no feature: say so and stop.
- Read the other open issues (`gh issue list --state open`). Ask of each pair whether the same missing fact
  causes both. What the store knows and does not say is the usual one.
- Look at what is there, in `docs/reference/` and the engine's guide: does a
  call do this already, under a word the author did not find? Then the fix is
  a page, an error's `fix` or an example.

## 2. Take the first step that solves the scene

| Step | The change                                            | Take it when                                                                            |
|------|-------------------------------------------------------|-----------------------------------------------------------------------------------------|
| 1    | none: a guide, an example, an error that says the way | the calls exist and compose, and what they cost is right                                |
| 2    | a call answers more, or takes one more option         | the store knows it at that moment; the call still does the same thing                   |
| 3    | a call changes or gives way: a break                  | its shape is why the scene is bad, and keeping it would leave two ways to say one thing |
| 4    | a new call on a handle that exists                    | it is another verb with another promise or another cost                                 |
| 5    | a new handle or engine                                | it has a life of its own: a name, an opening, things it keeps                           |

Say why each step above the chosen one fails. Step 3 stands before step 4 on
purpose: until `1.0` a name may break, and a new call beside a wrong one is
the dearer choice, since a program then has to learn both.

A break must buy something a reader of the code sees: a scene that is
shorter, or a mistake that no longer compiles or passes in silence. Tidiness
is not it. Say what each program on the last release must edit, and whether
its compiler finds the places. The files a release wrote and the protocol's
messages never break: the `format-change` and `wire-change` skills.

## 3. Put it on what the core has

The Shape table of AGENTS.md says what stands under the engines: the facts of
a statement (`sql/facts/`), the changed cells of a transaction
(`sql/changes/`), the keys a table's writes touched (`touched.rs`), a
function run once and its outcome kept (`outcomes/`), long work in pieces
(`walk/`). A feature stands on one of them, or brings a foundation that two
features need. A second copy of one is a defect, even when it is less code.

## 4. Try to break the idea on paper

- **Write the call site in all four languages.** Go's methods take no type
  parameter and its errors are values; Rust has builders, blocking and
  awaited; Python has keywords and `with`. An abstraction that only
  TypeScript can say does not count.
- **Keep the cost visible.** What holds the writer, waits for the disk or
  loads everything may not hide behind the name of a call that does not.
- **Keep what the types refuse today.** `query(kind, options)` with a string
  for what was a method makes the count smaller and the API worse.
- **Merging two calls:** compare what each promises, what it costs and what
  it refuses. Alike in shape is a shared base, declared once; alike in
  promise is one call. Most pairs are only the first.
- **Take it to a thousand** keys, tabs, rows or callers, and say which bound of
  `limits.rs` or of a connection it meets first. A stream for each watched key
  reads well in an example and stops every other call of its connection at
  1,024; that changes the design, so find it now.
- **Count it:** `just surface` holds the number of public names to a budget.
  Say which call goes, or why this one is worth raising it. When the wish is
  a smaller API, count first where the names are: two merges that were asked
  for would have saved six calls, and one internal class left public had nine.
- Read [references/verdicts.md](references/verdicts.md): what was proposed
  before and what it broke on. An idea from that list needs new evidence, not
  a new argument.

## 5. Let evidence settle the names and the disputes

- Write the prediction first: what share of readers will understand the call,
  and what result would prove you wrong.
- A new name for a call that exists is read **blind beside the old one** by
  ten newcomers, and replaces it only when clearly more understand it. Three
  reviewers of three model families agreed on two renames, and the readings
  refuted both: agreement is not evidence.
- A helper agent started in this checkout has AGENTS.md before it, so it is no
  newcomer to a word written there: leave such words out of the reading, or
  give the line to a model outside the checkout.
- A design that is contested, or wide enough to touch several engines, goes
  to a consilium (the `consilium` skill), if the owner wants one.

## The decision, one page

Give the owner this, in their language, the recommendation first:

1. **The scene** today, and what goes wrong in it.
2. **The decision**: which step, and why the steps before it fail.
3. **The call site** after it, what it answers, what it costs and what it
   refuses: in four languages where a call is new or changes, in one where the
   calls exist.
4. **What breaks**, who must edit what, and what goes away.
5. **The foundation** it stands on, and the other issues it answers too.
6. **The budget**: names before and after.
7. **What was not chosen**, a line each, and what would change your mind.

"We should not build this" is a whole answer, with the lines a program writes
instead. Nothing is built before the owner's yes, and a contested idea that
fell joins `references/verdicts.md` in the same commit as what was built.
