# Config

Apps read settings from code defaults, config files, and environment variables. The Config engine loads each layer in order into one typed value, so the last layer wins. If a value is wrong or missing, open fails once and lists every problem together.

```ts
const config = await store.config('chat', [
	{ port: 8080, model: { api_key: secret(String), max_tokens: live(1024) } },
	file('chat.toml', { optional: true }),
	env('CHAT', { vars: { port: 'PORT' } }),
])

config.value.model.max_tokens // read on every request
await config.update({ model: { max_tokens: 2048 } }) // every process sees it
console.table(config.explain()) // each setting, its value and where it came from
```

```python
config = await store.config("chat", [
    Settings,
    file("chat.toml", optional=True),
    env("CHAT", vars={"port": "PORT"}),
])

config.value.model.max_tokens
await config.update({"model": {"max_tokens": 2048}})
for line in config.explain():
    print(line)
```

```go
config, err := tinystore.OpenConfig(ctx, store, "chat", defaults,
	tinystore.File("chat.toml", tinystore.Optional()),
	tinystore.Env("CHAT", tinystore.Var("port", "PORT")))

config.Get().Model.MaxTokens
err = config.Update(ctx, func(s *Settings) { s.Model.MaxTokens = 2048 })
for _, line := range config.Explain() {
	fmt.Println(line)
}
```

```rust
let config = store
    .config("chat", Settings::default())
    .file(File::optional("chat.toml"))
    .env(Env::prefix("CHAT").var("port", "PORT"))
    .open()?;

let max_tokens = *config.get().model.max_tokens;
config.update(|s| *s.model.max_tokens = 2048)?;
println!("{}", config.explain());
```

An unknown key in a file stops the program from opening its config. An unknown variable with your prefix is only reported, unless you refuse it. Both messages name the nearest valid name. Secrets print as `***` everywhere and are never saved in the store. Mark a setting `live` to change it while the program runs, as [Live and runtime settings](live-and-runtime.md) shows.

## Layer files and environment

Write layers in priority order. Start with the declaration, which defines every setting's type and default, then add objects in code, files, and the environment.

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

Files read TOML (`.toml`), YAML 1.2 (`.yaml`, `.yml`), or JSON with comments (`.json`, `.jsonc`). Relative paths start at the working directory. A missing file fails with `invalid` unless marked `optional`.

To stop someone from committing passwords into a tracked file, refuse secrets in that file with `secrets: false`. In Python write `secrets=False`, in Go `NoSecrets()`, and in Rust `.secrets(false)`.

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

Use `entries` for a map of named setting groups, such as database connections.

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

An environment variable can set a field only on an entry created by an earlier layer. Entry fields cannot be `live`. Lists and plain maps replace whole in a later layer.

## Keep existing env names

`env('APP')` maps each setting path to upper snake case, such as `APP_LIMITS_RPS`. Pass an empty prefix `env('')` to keep existing names like `PORT`, or use `vars` for exceptions.

```ts
env('', { vars: { db: { url: 'DATABASE_URL' } } })
```

```python
env("", vars={"db.url": "DATABASE_URL"})
```

```go
tinystore.Env("", tinystore.Var("db.url", "DATABASE_URL"))
```

```rust
Env::prefix("").var("db.url", "DATABASE_URL")
```

To replace `dotenv`, pass `files: ['.env']`. Process variables override `.env` files, and missing `.env` files are skipped. Those values go only to the config, not into `process.env`.

- In tests, pass `from` instead of mutating `process.env`. Leave `files` out so a local `.env` is not read.
- Booleans accept only `true`, `t`, `1`, `false`, `f`, and `0` in upper, lower, or title case. Any other value, such as `yes` or `on`, makes open fail.
- Pass `empty: 'unset'` to ignore empty variables like `PORT=`.
- Pass `unknown: 'refuse'` to make open fail on an unknown prefixed variable.
- With an empty prefix, only close typos and missing entry variables are reported.

Use `empty="unset"` and `unknown="refuse"` in Python, `EmptyUnset()` and `RefuseUnknown()` in Go, and `.empty(Empty::Unset)` and `.unknown(Unknown::Refuse)` in Rust.

### Check bounds on one setting

Add rules on a single setting to check every layer and every live change before it applies.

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

## Hide secrets and require values

Use `secret` for passwords, tokens, and connection strings. Use `required` for settings with no default.

```ts
const config = await store.config('app', [
	{
		db: { url: secret(String), pool: 10 }, // a secret a layer must give
		sentry: { dsn: secret('') }, // a secret, empty unless a layer gives it
		region: required(String), // also Number and Boolean
	},
	env('APP', { vars: { db: { url: 'DATABASE_URL' } } }),
])

const pool = postgres(config.value.db.url.reveal()) // the text, where it is needed
console.log(config.value) // { db: { url: '***', pool: 10 }, sentry: { dsn: '***' }, region: 'eu' }
```

```python
@dataclass
class Db:
    url: Secret = secret()  # a layer must give it
    pool: int = 10


@dataclass
class Sentry:
    dsn: Secret = secret("")  # empty unless a layer gives it


@dataclass(kw_only=True)
class Settings:
    db: Db = field(default_factory=Db)
    sentry: Sentry = field(default_factory=Sentry)
    region: str  # no default: required


config = await store.config("app", [Settings, env("APP", vars={"db.url": "DATABASE_URL"})])
pool = await asyncpg.create_pool(config.value.db.url.reveal())
```

```go
type DB struct {
	URL  tinystore.Secret `json:"url" config:"required"`
	Pool int              `json:"pool"`
}

type Settings struct {
	DB     DB     `json:"db"`
	Sentry struct {
		DSN tinystore.Secret `json:"dsn"` // empty unless a layer gives it
	} `json:"sentry"`
	Region string `json:"region" config:"required"`
}

config, err := tinystore.OpenConfig(ctx, store, "app", Settings{DB: DB{Pool: 10}},
	tinystore.Env("APP", tinystore.Var("db.url", "DATABASE_URL")))
pool, err := pgxpool.New(ctx, config.Get().DB.URL.Reveal())
```

```rust
#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct Db {
    url: Secret<String>,
    pool: u32,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct Settings {
    db: Db,
    region: Required<String>,
}

let config = store.config("app", Settings::default()).env(Env::prefix("APP").var("db.url", "DATABASE_URL")).open()?;
let pool = connect(config.get().db.url.reveal())?;
```

Call `reveal()` once where you create the client. Everywhere else a secret prints as `***`, which keeps secrets out of logs. Masking is not access control, because code holding the config object can still call `reveal()`.

A secret cannot be `live` because live changes are saved inside `kv.db`. Append `_FILE` to any variable name to read it from a mounted file. Setting both `NAME` and `NAME_FILE` fails with `invalid`.

An empty string counts as missing for `required`, and Go zero values or Rust `Default` do not satisfy it. Use `optional` when a setting may stay unset. In Python write `| None = None`, in Go a pointer, and in Rust `Option<T>`. In Rust, write `Option<Secret<String>>`, never `Secret<Option<String>>`.

## Load settings without a store

If a program only reads settings at start, load them without opening a directory or writing to disk.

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

A loaded config cannot have `live` settings. In Rust, enabling only the `config-load` feature links no store and no SQLite.

## Explain sources and validate rules

Call `explain` to see each setting's value, the layer that gave it, and every value it overrode. Unset optional settings show `unset`, and unused files or variables appear in `notes`.

```ts
console.table(config.explain())
```

```python
for line in config.explain():  # Line(path, value, from_, over, given)
    print(line)
```

```go
for _, line := range config.Explain() { // tinystore.Line{Path, Value, From, Over, Given}
	fmt.Println(line)
}
```

```rust
println!("{}", config.explain());
```

Each line also provides `given` as structured data, newest first, for building your own views.

Use `validate` when a rule depends on two or more settings, such as checking that `burst` is at least `rps`. It runs at open and before each live change.

```ts
const config = await store.config('app', layers, { validate: Settings }) // a zod or valibot schema, or a function
```

```python
def check(settings: Settings) -> None:
    if settings.limits.burst < settings.limits.rps:
        raise ValueError("limits.burst is below limits.rps")


config = await store.config("app", layers, validate=check)  # or a pydantic model
```

```go
config, err := tinystore.OpenConfig(ctx, store, "app", defaults, tinystore.Validate(func(s Settings) error {
	if s.Limits.Burst < s.Limits.RPS {
		return errors.New("limits.burst is below limits.rps")
	}
	return nil
}))
```

```rust
let config = store
    .config("app", Settings::default())
    .validate(|s| if *s.limits.burst < *s.limits.rps { Err("limits.burst is below limits.rps".into()) } else { Ok(()) })
    .open()?;
```

A change refused by `validate` saves nothing and fails with `invalid`. `validate` runs in the program that makes the change.

## Limits and defaults

| What          | Limit                      |
|---------------|----------------------------|
| Config name   | `[a-z0-9][a-z0-9_-]{0,63}` |
| Setting path  | 256 bytes                  |
| Setting value | 16 KiB of JSON             |
| Config file   | 1 MiB                      |

## See also

- [Live and runtime settings](live-and-runtime.md): change settings while running, watch updates, and build runtime schemas.
- [Limits and promises](../operate/limits-and-promises.md): bounds, error kinds, and guarantees.
- [API reference](../reference/api.md): every Config call in each language.
