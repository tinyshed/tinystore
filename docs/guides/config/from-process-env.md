# From process.env and dotenv

This page moves a program that reads `process.env` or a `.env` file itself to
the Config engine. Your variables keep their names, and each one gets a type,
a default and an error that names it. Most programs need four things: an empty
prefix or `vars`, `.env` files, a `secret`, and `from` in tests.

Before, each value is text, and every reader converts it:

```ts
import 'dotenv/config'

const port = Number(process.env.PORT ?? 8080)
const debug = process.env.DEBUG === 'true'
const cookieName = process.env.AUTH_COOKIE_NAME ?? 'session'
const sql = postgres(process.env.DATABASE_URL!)
```

```python
load_dotenv()

port = int(os.environ.get("PORT", "8080"))
debug = os.environ.get("DEBUG") == "true"
cookie_name = os.environ.get("AUTH_COOKIE_NAME", "session")
pool = await asyncpg.create_pool(os.environ["DATABASE_URL"])
```

```go
_ = godotenv.Load()

port, err := strconv.Atoi(cmp.Or(os.Getenv("PORT"), "8080"))
debug := os.Getenv("DEBUG") == "true"
cookieName := cmp.Or(os.Getenv("AUTH_COOKIE_NAME"), "session")
pool, err := pgxpool.New(ctx, os.Getenv("DATABASE_URL"))
```

```rust
dotenvy::dotenv().ok();

let port: u16 = std::env::var("PORT").map_or(Ok(8080), |text| text.parse())?;
let debug = std::env::var("DEBUG").is_ok_and(|text| text == "true");
let cookie_name = std::env::var("AUTH_COOKIE_NAME").unwrap_or_else(|_| "session".into());
let pool = connect(&std::env::var("DATABASE_URL")?)?;
```

After, one declaration says what the program reads:

```ts
import { env, open, secret } from '@tinyshed/tinystore'

const store = await open('./data')
const settings = {
	port: 8080, // PORT
	debug: false, // DEBUG
	auth: { cookieName: 'session' }, // AUTH_COOKIE_NAME
	databaseUrl: secret(String), // DATABASE_URL, which must be given
}
const config = await store.config('api', [settings, env('', { files: ['.env'] })])

const sql = postgres(config.value.databaseUrl.reveal())
```

```python
@dataclass
class Auth:
    cookie_name: str = "session"  # AUTH_COOKIE_NAME


@dataclass
class Settings:
    port: int = 8080  # PORT
    debug: bool = False  # DEBUG
    auth: Auth = field(default_factory=Auth)
    database_url: Secret = secret()  # DATABASE_URL, which must be given


store = await tinystore.open("data")
config = await store.config("api", [Settings, env("", files=[".env"])])

pool = await asyncpg.create_pool(config.value.database_url.reveal())
```

```go
type Settings struct {
	Port  int  `json:"port"`  // PORT
	Debug bool `json:"debug"` // DEBUG
	Auth  struct {
		CookieName string `json:"cookieName"` // AUTH_COOKIE_NAME
	} `json:"auth"`
	DatabaseURL tinystore.Secret `json:"databaseUrl" config:"required"` // DATABASE_URL
}

defaults := Settings{Port: 8080}
defaults.Auth.CookieName = "session"

store, err := tinystore.Open(ctx, "data")
config, err := tinystore.OpenConfig(ctx, store, "api", defaults,
	tinystore.Env("", tinystore.DotEnv(".env")))

pool, err := pgxpool.New(ctx, config.Get().DatabaseURL.Reveal())
```

```rust
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Auth {
    cookie_name: String, // AUTH_COOKIE_NAME
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    port: u16,   // PORT
    debug: bool, // DEBUG
    auth: Auth,
    database_url: Secret<String>, // DATABASE_URL, which must be given
}

let store = Store::open("data", Options::default())?;
let defaults = Settings { port: 8080, auth: Auth { cookie_name: "session".into() }, ..Settings::default() };
let config = store.config("api", defaults).env(Env::prefix("").files([".env"])).open()?;

let pool = connect(config.get().database_url.reveal())?;
```

If a variable is missing or can't be read, the config doesn't open. One error
lists every problem, so you fix them all at once.

## Keep the names you have

There are two ways to keep a variable's name:

| Your variables                             | Use                                          | The setting `port` reads       |
|--------------------------------------------|----------------------------------------------|--------------------------------|
| most have names already, without a prefix  | an [empty prefix](layers.md#an-empty-prefix) | `PORT`                         |
| only a few do, such as a platform's `PORT` | a prefix, and `vars` for those few           | the variable that `vars` names |

`vars` also works with an empty prefix. Use it when a name doesn't follow the
setting's path, for example when the setting `db.url` reads `DATABASE_URL`:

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

With a prefix, TinyStore reports every variable that has the prefix and names
no setting. With an empty prefix it can report
[only some](layers.md#an-empty-prefix), so prefer a prefix for new variables.

## Replace dotenv

`files: ['.env']` takes the place of the `dotenv` package:

- A variable of the process wins over the file, as with `dotenv`.
- With several files, a later one wins over an earlier one. A file that
  doesn't exist is skipped.
- The file's variables go to the config only, and never into `process.env`. A
  library that reads `process.env` itself doesn't see them, so pass it the
  value from the config, or keep `dotenv` for it.
- `$NAME` inside a value stays as you wrote it. It isn't replaced with another
  variable's value.

<div data-for="bun">

Bun loads `.env` into `process.env` before your program starts. Under Bun you
can leave `files` out, and `explain` then names the variable without the file.

</div>

## Check your booleans

Code such as `process.env.DEBUG === 'true'` reads any other text as `false`. A
config accepts [a few spellings](layers.md#the-environment) of true and false,
and refuses every other text. A deploy that sets `DEBUG=yes` or `DEBUG=on`
worked before, and now it doesn't start:

```text
config api: DEBUG: "yes" is not true or false: invalid
```

Look for such values in your deployments before you switch.

If Docker Compose passes your optional variables as `${PORT:-}`, read an empty
one [as if it weren't there](layers.md#variables-set-to-nothing).

## Give variables in a test

`from` replaces the process's variables, so a test doesn't change
`process.env`:

```ts
const config = await store.config('api', [settings, env('', { from: { DATABASE_URL: 'postgres://localhost/test' } })])
config.value.port // 8080, whatever PORT is on this machine
```

```python
config = await store.config("api", [Settings, env("", from_={"DATABASE_URL": "postgres://localhost/test"})])
config.value.port  # 8080, whatever PORT is on this machine
```

```go
config, err := tinystore.OpenConfig(ctx, store, "api", defaults,
	tinystore.Env("", tinystore.EnvFrom(map[string]string{"DATABASE_URL": "postgres://localhost/test"})))
config.Get().Port // 8080, whatever PORT is on this machine
```

```rust
let test = Env::prefix("").from([("DATABASE_URL", "postgres://localhost/test")]);
let config = store.config("api", defaults).env(test).open()?;
config.get().port // 8080, whatever PORT is on this machine
```

Leave `files` out in a test. `from` doesn't replace the `.env` files, so a
developer's own `.env` would still give the settings that `from` leaves out.

## Reveal a secret once

Declare every password, token and connection string as a `secret`. Call
`reveal()` in one place, where you create the client that needs the text, as
`databaseUrl` does above. Pass the client to the rest of your program, and not
the text. Everywhere else the secret [prints as `***`](secrets.md#secrets), so
you can log the whole config.

## Read settings without a store

The program above opens a store. If yours needs only its settings, use
[`loadConfig`](layers.md#without-a-store), which opens no directory.

## See also

- [Layers and files](layers.md): settings files, the environment and rules.
- [Secrets and required settings](secrets.md): `_FILE` variables, and settings
  with no value.
- [Explain and validate](explain.md): which variable or file gave each value.
