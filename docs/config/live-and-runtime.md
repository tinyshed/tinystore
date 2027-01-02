# Live and runtime settings

Mark a setting `live` when admins must change it without restarting the program. Use a chosen group or JSON declaration when one setting picks which other fields exist. For example, a plugin name can choose Postgres or Stripe options.

```ts
const config = await store.config('app', [{ port: 8080, limits: { rps: live(100), burst: live(50) } }])

await config.update({ limits: { rps: 200 } }) // kept; every handle and process sees it
await config.reset('limits.rps') // the layers give it again
await config.reset() // every change of the config
```

```python
@dataclass
class Limits:
    rps: int = live(100)
    burst: int = live(50)


await config.update({"limits": {"rps": 200}})
await config.reset("limits.rps")
await config.reset()
```

```go
type Limits struct {
	RPS   int `json:"rps" config:"live"`
	Burst int `json:"burst" config:"live"`
}

err = config.Update(ctx, func(s *Settings) { s.Limits.RPS = 200 })
err = config.Reset(ctx, "limits.rps")
err = config.ResetAll(ctx)
```

```rust
#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct Limits {
    rps: Live<u32>,
    burst: Live<u32>,
}

config.update(|s| *s.limits.rps = 200)?;
config.reset("limits.rps")?;
config.reset_all()?;
```

## Change live settings

Only settings marked `live` can change. Changing any other setting fails with `invalid`.

A live change is saved in `kv.db` and overrides every layer, including files and environment variables. It survives restarts until you call `reset`. Every process sharing the store sees the change before `update` returns.

- `update` saves only the settings it names, so concurrent changes to different settings both stay.
- Concurrent updates retry for 30 seconds and at least 8 tries before failing with `conflict`. So `validate`, and your function in Go and Rust, can run more than once.
- Pass `ifVersion` to reject an update when another change arrived first.

```ts
const shown = config.version
// … the admin edits the form …
await config.update({ limits: { rps: 300 } }, { ifVersion: shown }) // ConflictError if someone changed it meanwhile
```

```python
shown = config.version
await config.update({"limits": {"rps": 300}}, if_version=shown)
```

```go
shown := config.Version()
err = config.Update(ctx, func(s *Settings) { s.Limits.RPS = 300 }, tinystore.IfVersion(shown))
```

```rust
let shown = config.get().version();
config.if_version(shown).update(|s| *s.limits.rps = 300)?;
```

## Handle incompatible or shared changes

After a new deploy tightens a rule, an older live value saved in `kv.db` may no longer fit. By default, open ignores that saved change, logs one warning, and lists it in `explain`. Call `reset` on its path to delete it.

Pass `strict: true` to make open fail instead when an incompatible saved change exists.

When several processes share a config through a server, a change is checked against every open declaration. If any open process refuses it, nothing is saved.

## Watch for updates

Read `config.value` or `config.get()` directly on every request because it reads memory. Keep a watch only when another object stores a copy, such as a rate limiter.

```ts
const stop = config.watch((next, previous) => limiter.setRate(next.limits.rps))
stop()
```

```python
async for settings in config.watch():  # the settings now, then after every change
    limiter.set_rate(settings.limits.rps)
```

```go
for s := range config.Watch(ctx) { // until ctx ends
	limiter.SetRate(s.Limits.RPS)
}
```

```rust
let watching = config.watch(move |next, _previous| limiter.set_rate(*next.limits.rps)); // stops when dropped
```

- The first call sends the current value with no `previous`.
- A slow watcher skips ahead to the newest value.
- After a dropped connection, the SDK reads the config again and notifies watchers if it changed.
- All handles and watchers in one process share one stream.
- In Rust, the callback runs on the thread that made the change and must not block.

A copied reference such as `const { rps } = config.value.limits` stays stale after an update. Read from `config.value` or `config.get()` each time.

## Choose a group at run time

Use `chosenBy` when one text setting picks which group of settings applies, such as a plugin's options. In Python write `chosen_by`, and in Go or Rust JSON declarations write `"chosenBy"`.

```ts
const postgres = {
	host: 'localhost',
	port: int(5432, { min: 1, max: 65535 }),
	database: required(String),
	password: secret(String),
}
const stripe = { key: secret(String) }
const config = await store.config('dashbin', [
	{ instance: entries({ plugin: required(String), settings: chosenBy('plugin', { postgres, stripe }) }) },
	file('dashbin.toml', { secrets: false }),
	env('DASHBIN'),
])
const settings = config.value.instance.aimee?.settings // postgres's settings
```

```python
@dataclass(kw_only=True)
class Postgres:
    host: str = "localhost"
    port: Annotated[int, Range(1, 65535)] = 5432
    database: str
    password: Secret = secret()


@dataclass
class Stripe:
    key: Secret = secret()


@dataclass(kw_only=True)
class Instance:
    plugin: str
    settings: Postgres | Stripe = chosen_by("plugin", {"postgres": Postgres, "stripe": Stripe})


@dataclass
class Dashbin:
    instance: Entries[Instance] = entries()


config = await store.config("dashbin", [Dashbin, file("dashbin.toml", secrets=False), env("DASHBIN")])
settings = config.value.instance["aimee"].settings  # a Postgres
```

```go
declaration := json.RawMessage(`{
	"instance": { "entries": {
		"plugin": { "kind": "text", "required": true },
		"settings": { "chosenBy": "plugin", "groups": {
			"postgres": {
				"host": { "kind": "text", "default": "localhost" },
				"port": { "kind": "integer", "default": 5432, "min": 1, "max": 65535 },
				"database": { "kind": "text", "required": true },
				"password": { "kind": "text", "secret": true, "required": true }
			},
			"stripe": { "key": { "kind": "text", "secret": true, "required": true } }
		} }
	} }
}`)
config, err := tinystore.OpenConfigJSON(ctx, store, "dashbin", declaration,
	tinystore.File("dashbin.toml", tinystore.NoSecrets()), tinystore.Env("DASHBIN"))
settings := config.Get()["instance"].(map[string]any)["aimee"].(map[string]any)["settings"]
```

```rust
let postgres = json!({
    "host": { "kind": "text", "default": "localhost" },
    "port": { "kind": "integer", "default": 5432, "min": 1, "max": 65535 },
    "database": { "kind": "text", "required": true },
    "password": { "kind": "text", "secret": true, "required": true },
});
let stripe = json!({ "key": { "kind": "text", "secret": true, "required": true } });
let declaration = Declaration::from_json(json!({
    "instance": { "entries": {
        "plugin": { "kind": "text", "required": true },
        "settings": { "chosenBy": "plugin", "groups": { "postgres": postgres, "stripe": stripe } },
    } },
}))?;
let config = store.config("dashbin", declaration).file(File::from("dashbin.toml").secrets(false)).env("DASHBIN").open()?;
let settings = &config.get()["instance"]["aimee"]["settings"]; // a serde_json::Value
```

Neither the selector setting nor the chosen group's fields can be `live`. If a later layer selects a different group, values given for the earlier group are dropped and noted in `explain`.

A chosen group cannot sit inside a list item or inside another chosen group.

## Declare settings as JSON data

In Go and Rust, pass a JSON declaration with `OpenConfigJSON` or `Declaration::from_json`.

| JSON key                                                  | Declares                                                            |
|-----------------------------------------------------------|---------------------------------------------------------------------|
| `"kind"`                                                  | `text`, `integer`, `number`, `boolean`, `duration`, `object`, `any` |
| `"kind": { "list": { "kind": "text" } }`                  | a list with typed items or `{ "group": … }`                         |
| `"default"` / `"default": null`                           | a default value, or an optional setting with no value               |
| `"required": true` / `"secret": true`                     | required setting, or secret text printed as `***`                   |
| `"min"`, `"max"`, `"oneOf"`                               | number, duration, or list-length bounds and allowed texts           |
| `{ "group": … }`, `{ "entries": … }`, `{ "chosenBy": … }` | nested group, entry map, or runtime chosen group                    |

> [!WARNING]
> **Secrets in Rust runtime JSON declarations**
> In Rust, the value returned for a JSON declaration exposes secrets as plain text. Pass the value only to what needs it and never print the whole object.

## Limits and defaults

| What               | Limit          |
|--------------------|----------------|
| Kept setting value | 16 KiB of JSON |
| All kept changes   | 256 KiB        |
| Concurrent retries | 30 s, min 8    |

## See also

- [Config](README.md): layers, files, secrets, rules, and `explain`.
- [Rust with async](../start/rust-async.md): awaited updates and watch streams.
- [API reference](../reference/api.md): every Config call in each language.
