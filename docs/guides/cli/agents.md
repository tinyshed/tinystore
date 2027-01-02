# agents

Each TinyStore package carries a skill: a page of about a thousand words that
tells an AI agent how to write code with the installed version.
`tinystore agents` writes the path of that skill into your project's
`AGENTS.md`, so that an agent finds it.

```sh
tinystore agents              # the current directory's AGENTS.md
tinystore agents ./api        # another project's
tinystore agents --check      # writes nothing, exits 1 when the lines are out of date
```

```text
● AGENTS.md  wrote where the skill is
  TypeScript  node_modules/@tinyshed/tinystore/skills/tinystore/SKILL.md
```

Agents learned an older API, or none, because the names change between minor
releases until `1.0`. The skill comes with the package, so it always describes
the version that you have. It contains one whole program, three rules, a table
of which call does what and the mistakes that agents made when we tried it.

## What it writes

```md title="AGENTS.md"
# Our rules

Use tabs.

<!-- tinystore agents: it writes these lines, and changes nothing outside the two markers -->
## TinyStore

Before you write or change code that uses TinyStore, read the skill of the installed
version. It says which call does what and which mistakes to avoid, and it is newer
than what you remember of the API.

- TypeScript: `node_modules/@tinyshed/tinystore/skills/tinystore/SKILL.md`
<!-- /tinystore agents -->
```

The command changes only what is between the two markers (contract CLI-21). If
the file has no markers, it adds them at the end. If there is no `AGENTS.md`, it
creates one. If one marker is missing or there are two of one kind, the command
changes nothing and exits 1.

No other command writes this file. Installing the package or opening a store
doesn't either. To remove the lines, delete them with their markers.

## Where it looks

The command starts in the project's directory and goes up to the root of its
repository. It writes one line per language that it finds:

| Language   | Where it finds the package                                               | The skill in the package            |
|------------|--------------------------------------------------------------------------|-------------------------------------|
| TypeScript | `node_modules`                                                           | `skills/tinystore/SKILL.md`         |
| Python     | `.venv` or `venv`, then the active environment                           | `.agents/skills/tinystore/SKILL.md` |
| Go         | the version or the `replace` in `go.mod`, then the module cache          | `skills/tinystore/SKILL.md`         |
| Rust       | a path in `Cargo.toml`, or the version in `Cargo.lock`, then cargo's own | `skills/tinystore/SKILL.md`         |

A path inside the repository is written relative to the project, and one in your
home directory starts with `~/`, so you can commit the file. Install the packages
first. If the command finds none, it writes nothing and exits 1.

## After an upgrade

The paths for Go and Rust contain the version, and the path for Python contains
Python's version. Run `tinystore agents` again after you upgrade. In CI, run
`tinystore agents --check` after the install step to catch a forgotten run:

```sh
npx @tinyshed/tinystore agents --check
```

A Python environment has other directories on Windows than on Linux and macOS, so
run the check on the system where you wrote the file.

## See also

- [AI agents](mcp.md): let an agent read a store while your program runs
- [Errors and their fixes](../../reference/errors.md): the `reason` and the `fix`
  that an error carries
