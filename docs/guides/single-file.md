# Single-file builds

`bun build --compile` and Node's single executable applications turn a program
into one file that runs without `node_modules`. TinyStore's server and core
are native files, so they don't go into that file. Copy the ones you need next
to your program, and `open` finds them there.

```ts title="main.ts"
import { open } from '@tinyshed/tinystore'

await using store = await open('./data', { embedded: true })
await store.bucket<string>('notes').set('a', 'kept')
```

```sh for=bun
bun build --compile main.ts --outfile dist/app
cp node_modules/@tinyshed/tinystore-linux-x64/lib/libtinystore_ffi.so dist/
./dist/app
```

This page is for Bun and Node only. A Rust program has the core compiled in,
Python gets it in the wheel, and a Go program downloads it when it first opens
a store.

## Which file to copy

The files are in the package for your platform, which is installed together
with `@tinyshed/tinystore`. Its name is
`@tinyshed/tinystore-<platform>-<arch>`, for example
`@tinyshed/tinystore-win32-x64` or `@tinyshed/tinystore-darwin-arm64`.

| How you open the store                         | Runtime | File in the package                                                                                  |
|------------------------------------------------|---------|------------------------------------------------------------------------------------------------------|
| `open(dir)`, or `open(dir, { private: true })` | both    | `bin/tinystore`, on Windows `bin/tinystore.exe`                                                      |
| `open(dir, { embedded: true })`                | Bun     | `lib/libtinystore_ffi.so`, on macOS `lib/libtinystore_ffi.dylib`, on Windows `lib/tinystore_ffi.dll` |
| `open(dir, { embedded: true })`                | Node    | `lib/tinystore.node`                                                                                 |
| `connect(url)`                                 | both    | none                                                                                                 |

Keep the file's name, and put it in the same folder as your program. Copy it
again when you update `@tinyshed/tinystore`, so that both have the same
version.

> [!IMPORTANT]
> **Linux has two packages**
> `tinystore-linux-x64` is for distributions with glibc, such as Debian and
> Ubuntu, and `tinystore-linux-x64-musl` is for Alpine. Bun may install both.
> Write the full name in the copy command, because a pattern such as
> `tinystore-linux-*` can copy the wrong one.

## Build a Docker image

The first stage compiles the program. The second contains only the program and
the core's library.

```dockerfile title="Dockerfile"
FROM oven/bun:1.5 AS build
WORKDIR /app
COPY package.json bun.lock ./
RUN bun install --frozen-lockfile
COPY . .
RUN bun build --compile main.ts --outfile dist/app
RUN cp node_modules/@tinyshed/tinystore-linux-x64/lib/libtinystore_ffi.so dist/

FROM debian:13-slim
WORKDIR /app
COPY --from=build /app/dist ./
VOLUME /app/data
CMD ["./app"]
```

On an ARM machine, the package is `tinystore-linux-arm64`. If the program opens
the store without `embedded`, copy `bin/tinystore` instead of the library.

## Build with Node

Node builds a single executable from one script, so bundle your program first.
Bundle it to CommonJS. An ES module bundle doesn't start, because Node loads
all its imports first, and one of them is `bun:ffi`, which only Bun has.
CommonJS has no top-level `await`, so open the store inside a function.

With esbuild, leave `bun:ffi` out of the bundle and define `import.meta.url`,
which is empty in CommonJS:

```sh for=bun
npx esbuild main.ts --bundle --platform=node --format=cjs --outfile=app.cjs \
  --external:bun:ffi --define:import.meta.url=__url \
  "--banner:js=const __url = require('node:url').pathToFileURL(process.execPath).href"
mkdir -p dist
echo '{ "main": "app.cjs", "output": "dist/app" }' > sea.json
node --build-sea sea.json
cp node_modules/@tinyshed/tinystore-linux-x64/lib/tinystore.node dist/
```

`node --build-sea` needs Node 25.5 or later. For an older version, follow
[Node's own steps](https://nodejs.org/api/single-executable-applications.html).

## Where `open` looks

`open` uses the first of these that is set or found:

1. The path you pass: `binary` for the server, `library` for the core.
2. The environment variable: `TINYSTORE_BIN` for the server, and for the core
   `TINYSTORE_LIBRARY` in Bun or `TINYSTORE_ADDON` in Node.
3. The platform's package in `node_modules`.
4. The folder of the program, if the program is a single-file build.
5. `PATH`, for the server only.

A program that you run with `bun main.ts` or `node main.js` skips step 4. Its
executable is `bun` or `node` itself, and the files next to it belong to other
programs.

If `open` finds nothing, it fails with a `ClosedError` for the server and an
`InvalidError` for the core. In a single-file build, the error says which file
is missing, which package contains it and which folder to copy it to.

## See also

- [Connecting](connecting.md): the sidecar, `private`, `embedded` and
  `connect` compared.
- [Your first store](../handbook/start/first-store.md): installing the package.
