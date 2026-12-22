# Layers and files

A config is read from layers in the order you write them: the declaration
first, with every setting and its default, then objects in code, files and
the environment. For each setting the last layer that gives it wins, as in
`{ ...a, ...b }`.

```ts
const config = await store.config('app', [
	{ port: 8080, origins: ['localhost'], limits: { rps: live(100) }, region: required(String) },
	process.env.NODE_ENV === 'production' && { limits: { rps: 1000 } },
	file('app.toml'),
	file('app.local.toml', { optional: true }),
	env('APP', { vars: { port: 'PORT' } }),
])
```

```python
@dataclass
class Limits:
    rps: int = live(100)


@dataclass(kw_only=True)
class Settings:
    port: int = 8080
    origins: list[str] = field(default_factory=lambda: ["localhost"])
    limits: Limits = field(default_factory=Limits)
    region: str  # no default: required


config = await store.config("app", [
    Settings,
    {"limits": {"rps": 1000}} if production else None,
    file("app.toml"),
    file("app.local.toml", optional=True),
    env("APP", vars={"port": "PORT"}),
])
```

```go
config, err := tinystore.OpenConfig(ctx, store, "app",
	Settings{Port: 8080, Origins: []string{"localhost"}, Limits: Limits{RPS: 100}},
	tinystore.File("app.toml"),
	tinystore.File("app.local.toml", tinystore.Optional()),
	tinystore.Env("APP", tinystore.Var("port", "PORT")))
```

```rust
let config = store
    .config("app", Settings::default())
    .file("app.toml")
    .file(File::optional("app.local.toml"))
    .env(Env::prefix("APP").var("port", "PORT"))
    .open()?;
```

Here `limits.rps` is 100, 1000 in production, then what `app.toml`,
`app.local.toml` and `APP_LIMITS_RPS` say, in that order. A config opens with
every layer read, or fails with one error that lists every problem.

## The declaration

The first layer declares every setting: its name, its type and its default.
A setting's type is its default's: a number, text, a boolean, a list, or a
group of settings, to any depth.

| Language   | The declaration is                                                               |
|------------|----------------------------------------------------------------------------------|
| TypeScript | an object; `live`, `secret`, `required` and the rules mark its settings          |
| Python     | a dataclass; a field without a default is required                               |
| Go         | a struct value with `json` tags, `config:"required,live,min=1"` marks            |
| Rust       | a `serde` value that is `Clone`, `Live<T>`, `Secret<T>` and `Required<T>` fields |

A setting may also have [no value](secrets.md#settings-with-no-value) until
a layer gives it, such as a password that a database doesn't need.

An object after the declaration declares again settings the declaration
has; a key it does not have is `invalid`. `false`, `null` and `undefined` in
the list are skipped, so a layer can depend on a condition.

The config's name, `'app'`, is its identity in the store: programs that share
a store and a name share their [live changes](live.md).

## Files

`file(path)` reads TOML, YAML or JSON by the extension:

| Extension         | Read as                                                                     |
|-------------------|-----------------------------------------------------------------------------|
| `.toml`           | TOML                                                                        |
| `.yaml`, `.yml`   | YAML 1.2                                                                    |
| `.json`, `.jsonc` | JSON with `//` and `/* */` comments and trailing commas, as `tsconfig.json` |

```toml title="app.toml"
port = 9000

[limits]
rps = 1000
```

- A relative path is the working directory's.
- A file that does not exist is `invalid`, naming its path, unless it is
  `optional`: then `explain` says it was absent.
- A key the declaration does not have is `invalid`, with the nearest name:
  `app.toml: prot: no such setting; did you mean port?`. A typo never silently
  does nothing.
- A file is read when the config opens.

## Keep secrets out of a committed file

A settings file that is committed beside the code must not hold a password,
or the password leaks with the next push. Mark such a file so that it refuses
secrets. Each secret then comes from the environment:

```ts
const config = await store.config('dashbin', [decl, file('dashbin.toml', { secrets: false }), env('DASHBIN')])
```

```python
config = await store.config("dashbin", [Settings, file("dashbin.toml", secrets=False), env("DASHBIN")])
```

```go
config, err := tinystore.OpenConfig(ctx, store, "dashbin", defaults,
	tinystore.File("dashbin.toml", tinystore.NoSecrets()), tinystore.Env("DASHBIN"))
```

```rust
let config = store
    .config("dashbin", Settings::default())
    .file(File::from("dashbin.toml").secrets(false))
    .env(Env::prefix("DASHBIN"))
    .open()?;
```

If `dashbin.toml` gives `db.password`, which is a secret, the config doesn't
open. The error names the variable that gives the secret instead, and never
the secret's value:

```text
config dashbin: dashbin.toml: db.password: a secret is not read from dashbin.toml; set DASHBIN_DB_PASSWORD or DASHBIN_DB_PASSWORD_FILE: invalid
```

- The mark is `secrets: false / secrets=False / NoSecrets() / .secrets(false)`.
  A file without it may hold secrets, as before.
- The file's other settings are read as usual. A secret is refused wherever
  it stands: in a group, in an [entry](#entries) or in a group that a
  setting [chooses](runtime.md).
- If a required secret is missing, the error names its variable and its
  `_FILE`, and never the file: `db.password is required: set
  DASHBIN_DB_PASSWORD or DASHBIN_DB_PASSWORD_FILE`.
- The mark is on the file, not on a setting. Your program knows which file is
  committed, so one mark keeps every secret out of it, including the secrets
  of a plugin's settings that the program loads as it runs.

## The environment

`env('APP')` reads `APP_` and each setting's path in upper snake case:

| Setting      | Variable          |
|--------------|-------------------|
| `port`       | `APP_PORT`        |
| `limits.rps` | `APP_LIMITS_RPS`  |
| `db.maxIdle` | `APP_DB_MAX_IDLE` |

A variable is text, and the config reads it as its setting's type:

| Type     | Texts it reads                                                                      |
|----------|-------------------------------------------------------------------------------------|
| text     | any text, as it is                                                                  |
| number   | a decimal, such as `8080` or `0.5`                                                  |
| boolean  | `true`, `TRUE`, `True`, `t`, `T`, `1`, and `false`, `FALSE`, `False`, `f`, `F`, `0` |
| duration | `30s` or `1h30m`                                                                    |
| list     | `a,b,c`, or JSON                                                                    |
| map      | JSON                                                                                |

A text that its type can't read keeps the config from opening. For example,
`yes` and `on` are not booleans: `APP_DEBUG: "yes" is not true or false`.

- `vars` gives a setting a variable of its own in place of the prefixed one,
  such as the `PORT` and `DATABASE_URL` platforms set.
- A variable with the prefix that names no setting is said once at open, with
  the nearest name, and [`explain`](explain.md#what-was-read-and-not-used)
  lists it. Bun, Node, Python and Go print it on stderr, and Rust logs a
  warning through `tracing`.
- `files: ['.env']` reads `.env` files for the variables the process lacks;
  one that does not exist is skipped.
- `from: { APP_PORT: '9000' }` reads these variables in place of the
  process's, for tests.

```ts
const config = await store.config('app', [decl, env('APP', { from: { APP_REGION: 'eu', APP_PORT: '9000' } })])
```

```python
config = await store.config("app", [Settings, env("APP", from_={"APP_REGION": "eu", "APP_PORT": "9000"})])
```

```go
config, err := tinystore.OpenConfig(ctx, store, "app", defaults,
	tinystore.Env("APP", tinystore.EnvFrom(map[string]string{"APP_REGION": "eu", "APP_PORT": "9000"})))
```

```rust
let config = store.config("app", Settings::default()).env(Env::prefix("APP").from([("APP_REGION", "eu")])).open()?;
```

### An empty prefix

If your variables already have names without a prefix, such as `PORT` and
`AUTH_COOKIE_NAME`, give an empty prefix. Each setting's variable is then its
path alone:

```ts
const config = await store.config('api', [{ port: 8080, auth: { cookieName: 'session' } }, env('')]) // PORT, AUTH_COOKIE_NAME
```

```python
config = await store.config("api", [Settings, env("")])  # port is PORT, auth.cookie_name is AUTH_COOKIE_NAME
```

```go
config, err := tinystore.OpenConfig(ctx, store, "api", defaults, tinystore.Env("")) // port is PORT, auth.cookieName is AUTH_COOKIE_NAME
```

```rust
let config = store.config("api", Settings::default()).env(Env::prefix("")).open()?; // auth.cookie_name is AUTH_COOKIE_NAME
```

- Most variables of the process belong to other programs, so a config with an
  empty prefix doesn't report every variable that names no setting. It reports
  two kinds, at open and in `explain`. One is a name that differs by one
  letter, or by two swapped letters, from the variable of a setting that
  nothing gives. The other is a variable for a field of an [entry](#entries)
  that no layer made:

  ```text
  PROT: a variable that names no setting; did you mean PORT?
  CLIENTS_SHOP_TOKEN: a variable that names no setting: no layer made the entry SHOP; give it in a file, or in CLIENTS as JSON
  ```

- A setting named `path`, `home` or `user` reads `PATH`, `HOME` or `USER`,
  which the system sets. Give such a setting another variable with `vars`.

[From process.env and dotenv](from-process-env.md) moves a whole program this
way.

### Variables set to nothing

Docker Compose passes a variable that nobody set as an empty text:
`PORT: ${PORT:-}` gives the container `PORT=`. A number or a boolean can't
read it, so the config doesn't open, and a text setting becomes `""`. Read
such a variable as if it weren't there:

```ts
const config = await store.config('api', [decl, env('', { empty: 'unset' })]) // PORT= leaves port at 8080
```

```python
config = await store.config("api", [Settings, env("", empty="unset")])  # PORT= leaves port at 8080
```

```go
config, err := tinystore.OpenConfig(ctx, store, "api", defaults,
	tinystore.Env("", tinystore.EmptyUnset())) // PORT= leaves port at 8080
```

```rust
let config = store.config("api", defaults).env(Env::prefix("").empty(Empty::Unset)).open()?; // PORT= leaves port at 8080
```

- It holds for `NAME_FILE` variables and for `.env` files too. An empty
  variable of the process doesn't hide the same name in a `.env` file.
- [`explain`](explain.md#what-was-read-and-not-used) notes each setting it
  skipped: `PORT: set to nothing, read as absent`.

### Refuse a misspelt variable

A variable that names no setting is reported, and the program starts on the
default. To keep the program from starting instead, refuse it:

```ts
const config = await store.config('app', [decl, env('APP', { unknown: 'refuse' })])
```

```python
config = await store.config("app", [Settings, env("APP", unknown="refuse")])
```

```go
config, err := tinystore.OpenConfig(ctx, store, "app", defaults, tinystore.Env("APP", tinystore.RefuseUnknown()))
```

```rust
let config = store.config("app", defaults).env(Env::prefix("APP").unknown(Unknown::Refuse)).open()?;
```

```text
config app: APP_PROT: a variable with the prefix that names no setting; did you mean APP_PORT?: invalid
```

It refuses what would be reported otherwise. With an empty prefix, those are
[only some](#an-empty-prefix) of the misspelt names.

## Rules

A rule says more about one value than its type, and every layer and change
is checked against it:

```ts
port: int(8080, { min: 1, max: 65535 }),
level: oneOf('info', ['debug', 'warn', 'error']), // read as 'info' | 'debug' | 'warn' | 'error'
timeout: duration('30s'),
hosts: list(String, { default: ['localhost'], min: 1, max: 20 }),
workers: required(int({ min: 1 })),
```

```python
port: Annotated[int, Range(1, 65535)] = 8080
level: Literal["info", "debug", "warn", "error"] = "info"
timeout: timedelta = timedelta(seconds=30)
hosts: Annotated[list[str], Items(1, 20)] = field(default_factory=lambda: ["localhost"])
workers: Annotated[int, Range(min=1)]
```

```go
Port    int           `json:"port" config:"min=1,max=65535"`
Level   string        `json:"level" config:"oneof=info debug warn error"`
Timeout time.Duration `json:"timeout"`
Hosts   []string      `json:"hosts" config:"items=1-20"`
Workers int           `json:"workers" config:"required,min=1"`
```

```rust
port: u16,
level: Level, // an enum: Info, Debug, Warn, Error
timeout: Duration,
hosts: Vec<String>,
workers: Required<NonZeroU32>,
```

```text
config app: APP_LEVEL: "verbose" is not one of info, debug, warn, error
config app: app.toml: port: 70000 is above 65535
```

A duration is written `'1h30m'`, `'250ms'`, of `w`, `d`, `h`, `m`, `s` and
`ms`. Python, Go and Rust give it as their own duration type. TypeScript gives
it as its text, and the package's `ms` reads it with the parser the store
uses, so `'60d'` means the same to the program and to the store:

```ts
import { ms, spelled } from '@tinyshed/tinystore'

ms('60d') // 5184000000, as the store reads a duration() setting's text
spelled(5_400_000) // '1h30m'
```

`ms` throws `InvalidError` for text it cannot read, a negative number or one
that is not finite.

A list is one setting: a later layer gives it whole, never merged by
index. What relates two settings, `min` below `max`, is
[`validate`](explain.md)'s.

## Entries

Use entries for a map of named groups of settings, such as the databases a
program reads, each under a name the operator picks. Each field of an entry
is a setting of its own. A file gives an entry field by field, a variable
gives one field of one entry, and every field keeps its default, its rules
and its marks in every entry.

```ts
const site = { plugin: 'postgres', settings: { host: 'localhost', port: 5432, password: secret(String) } }
const config = await store.config('dashbin', [{ instance: entries(site) }, file('dashbin.toml'), env('DASHBIN')])
const password = config.value.instance.aimee?.settings.password.reveal()
```

```python
@dataclass
class Postgres:
    host: str = "localhost"
    port: int = 5432
    password: Secret = secret()


@dataclass
class Site:
    plugin: str = "postgres"
    settings: Postgres = field(default_factory=Postgres)


@dataclass
class Dashbin:
    instance: Entries[Site] = entries()


config = await store.config("dashbin", [Dashbin, file("dashbin.toml"), env("DASHBIN")])
password = config.value.instance["aimee"].settings.password.reveal()
```

```go
type Postgres struct {
	Host     string           `json:"host"`
	Port     int              `json:"port"`
	Password tinystore.Secret `json:"password" config:"required"`
}

type Site struct {
	Plugin   string   `json:"plugin"`
	Settings Postgres `json:"settings"`
}

type Dashbin struct {
	Instance tinystore.Entries[Site] `json:"instance"`
}

config, err := tinystore.OpenConfig(ctx, store, "dashbin", Dashbin{},
	tinystore.File("dashbin.toml"), tinystore.Env("DASHBIN"))
password := config.Get().Instance["aimee"].Settings.Password.Reveal()
```

```rust
#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct Dashbin {
    instance: Entries<Site>, // Site and its Postgres are serde structs with a Default, the password a Secret<String>
}

let config = store.config("dashbin", Dashbin::default()).file("dashbin.toml").env("DASHBIN").open()?;
let password = config.get().instance["aimee"].settings.password.reveal();
```

```toml title="dashbin.toml"
[instance.aimee.settings]
host = "127.0.0.1"
port = 15432
```

```sh
DASHBIN_INSTANCE_AIMEE_SETTINGS_PASSWORD_FILE=/run/secrets/aimee
```

- A field's variable is the map's variable, then the entry's key, then the
  field's path, in upper snake case: `instance.site-3.settings.password` is
  `DASHBIN_INSTANCE_SITE_3_SETTINGS_PASSWORD`, and `_FILE` reads it from a
  file.
- A variable gives a field of an entry that an earlier layer made. A
  variable for an entry that no layer made is reported once at open and in
  `explain`, like any variable that names no setting.
- Two keys that would share a variable, `site-3` and `site_3`, are
  `invalid` once the environment is read. A key holds no dot.
- A later layer merges into an entry field by field, and so does the map's
  own variable given as JSON, `DASHBIN_INSTANCE='{"aimee": …}'`. No layer
  removes an entry.
- A field that no layer gives takes its default, or in Go its zero value.
  A required field or a secret has to be given for every entry. A field of an
  entry is never live.
- `explain` gives each field of each entry its own line:
  `instance.aimee.settings.password  ***  DASHBIN_INSTANCE_AIMEE_SETTINGS_PASSWORD_FILE, /run/secrets/aimee`.
- A map of plain values, `{}` in TypeScript, a `dict` in Python, a `map` in
  Go or a `BTreeMap` in Rust, is one setting, and a later layer replaces it
  whole.

When the shape of an entry's settings depends on one of its fields, such as
the plugin it uses, see
[Settings whose shape is known at run time](runtime.md).

## Without a store

A program that only reads its settings at start, such as a worker or an agent
that runs beside someone else's database, can load them without opening a
store. It reads the same layers with the same rules, secrets and errors, and
writes nothing to disk: no directory, no `kv.db`. A full disk or a volume with
the wrong owner can't keep it from starting.

```ts
import { env, int, loadConfig, secret } from '@tinyshed/tinystore'

const { value } = await loadConfig('worker', [{ redis: { url: secret(String) }, concurrency: int(4) }, env('WORKER')])
value.concurrency // 4, or WORKER_CONCURRENCY
```

```python
config = await tinystore.load_config("worker", [Settings, env("WORKER")])
config.value.concurrency  # 4, or WORKER_CONCURRENCY
```

```go
config, err := tinystore.LoadConfig(ctx, "worker", Settings{Concurrency: 4}, tinystore.Env("WORKER"))
config.Get().Concurrency // 4, or WORKER_CONCURRENCY
```

```rust
let agent = tinystore::config::load("agent", Agent::default())
    .file(File::optional("agent.toml"))
    .env(Env::prefix("AGENT"))
    .open()?;
let hub = agent.get().hub.clone();
```

- A loaded config has no live settings, because only a store keeps a change.
  A `live` setting is refused when it loads, and the error names it.
- `explain` says where each value came from, as it does for a config opened
  from a store.
- In Bun, Node, Python and Go the core reads the layers inside your process,
  as it does for an `embedded` store, so the same library must be installed.

If your Rust program only loads its settings, turn off the default features and
ask for `config-load` alone. The program then links no store and no SQLite,
and it builds without a C compiler, so a static Linux binary needs no
`musl-gcc`:

```toml
[dependencies]
tinystore = { version = "0.14", default-features = false, features = ["config-load"] }
```

`config-load` has everything that `load` reads: files, the environment,
`_FILE` variables, secrets, required settings, entries, rules and `explain`.
The `config` feature, which is on by default, adds `store.config` and live
settings to it.

## Limits and defaults

| What              | Limit                      |
|-------------------|----------------------------|
| a config's name   | `[a-z0-9][a-z0-9_-]{0,63}` |
| a setting's path  | 256 bytes                  |
| a setting's value | 16 KiB of JSON             |
| a file            | 1 MiB                      |

## See also

- [Config](README.md): the engine's overview.
- [From process.env and dotenv](from-process-env.md): moving a program that
  reads its variables itself.
- [Settings whose shape is known at run time](runtime.md): a group a setting
  chooses, and declarations as data.
- [Secrets and required settings](secrets.md).
- [Settings](../../handbook/chat/settings.md) in the Handbook.
