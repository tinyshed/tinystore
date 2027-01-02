# Backup and encryption keys

A backup copies every engine into one checked zip at a single moment while your store stays online. This page covers backups, restores, verification, scheduled backups, and encrypted KV keys.

```ts
const backup = await store.backup('backups/chat-2026-10-19.zip') // { files, bytes, keyLeftOut, excluded }
```

```python
backup = await store.backup("backups/chat-2026-10-19.zip")  # Backup(files, bytes, key_left_out, excluded)
```

```go
backup, err := store.Backup(ctx, "backups/chat-2026-10-19.zip") // tinystore.Backup{Files, Bytes, KeyLeftOut, Excluded}
```

```rust
let backup = store.backup().write("backups/chat-2026-10-19.zip")?;
```

```sh
tinystore backup ./data backups/chat-2026-10-19.zip
tinystore restore backups/chat-2026-10-19.zip ./restored
```

```sh
tinystore verify backups/chat-2026-10-19.zip
```

## Back up on a schedule

Use a Jobs schedule to write a nightly backup while your app runs. `run.at` is the due time, so late runs still keep the right date.

```ts
store.schedule('backup', { cron: '0 3 * * *', timeZone: 'Europe/Berlin' }, async run => {
	const day = run.at.toISOString().slice(0, 10)
	await store.backup(`backups/chat-${day}.zip`)
})
```

```python
async def nightly_backup(run: tinystore.Run) -> None:
    await store.backup(f"backups/chat-{run.at.date()}.zip")


store.schedule("backup", nightly_backup, cron="0 3 * * *", time_zone="Europe/Berlin")
```

```go
nightly, err := jobs.OpenSchedule(store, "backup", jobs.Cron("0 3 * * *", "Europe/Berlin"))
err = nightly.Work(ctx, func(ctx context.Context, run *jobs.Run) error {
	_, err := store.Backup(ctx, fmt.Sprintf("backups/chat-%s.zip", run.At.Format(time.DateOnly)))
	return err
})
```

```rust
let backups = store.clone();
let nightly = store.schedule("backup").cron("0 3 * * *", "Europe/Berlin").work(move |run| -> Result<(), Box<dyn Error>> {
    let day = jiff::Timestamp::try_from(run.at())?.strftime("%Y-%m-%d"); // the jiff crate
    backups.backup().write(format!("backups/chat-{day}.zip"))?;
    Ok(())
})?;
```

The folder for the zip must exist. A backup pauses commits briefly to take a snapshot, a read view frozen at one moment. Then commits resume while it copies each file. The disk must hold the snapshot plus `keep_free` (1 GiB default), or backup fails with `limit`. The zip needs its own room too, which the backup does not check.

- A failed backup leaves no zip or snapshot.
- If the process crashes mid-backup, `.snapshot-…` is removed at next open. The partial `.part` zip stays beside the target name.
- Over the protocol, a client that reads nothing for 60 seconds gets `cancelled`. The server removes the snapshot.

For temporary data you want out of backups, open its database with `backup: false`. Use `backup=False` in Python, `sqldb.Backup(false)` in Go, or `.backup(false)` in Rust. It lives in `local/`, stays out of backups and replication, and appears in `excluded`.

## Verify and restore

`restore` writes only into an empty or missing directory. It checks CRC-32, size, and SHA-256 for every file, and leaves nothing on failure. `verify` runs the same checks without writing to disk.

```rust
tinystore::backup::restore("backups/chat-2026-10-19.zip", "data")?; // before Store::open
```

```ts
await Bun.$`tinystore restore ${zip} ./data`
const store = await open('./data')
```

```python
subprocess.run(["tinystore", "restore", zip_path, "./data"], check=True)
store = await tinystore.open("./data")
```

```go
if err := exec.CommandContext(ctx, "tinystore", "restore", zip, "./data").Run(); err != nil {
	return err
}
store, err := tinystore.Open(ctx, "./data")
```

- Restore writes a `RESTORING` file before its first file and removes it after syncing. If restore crashes, the directory refuses to open until you delete it and restore again.
- On Windows, backups containing reserved device names (`con`, `prn`, `aux`, `nul`, `com0`-`com9`, `lpt0`-`lpt9`) are refused before writing.
- Test restores regularly by restoring to a scratch folder, opening it, and reading a known row.

## Encrypt KV values

Open a bucket (or `once`) with `encrypted` to seal values with XChaCha20-Poly1305. Keys, bucket names, and sizes are never encrypted.

```ts
const passwords = store.bucket<string>('source-passwords', { encrypted: true })

await passwords.set(source.id, 'hunter2') // kv.db holds what only the key opens
await passwords.get(source.id) // 'hunter2'
```

```python
passwords = store.bucket("source-passwords", str, encrypted=True)

await passwords.set(source.id, "hunter2")
await passwords.get(source.id)  # "hunter2"
```

```go
passwords, err := kv.OpenBucket[string](store, "source-passwords", kv.Encrypted())

err = passwords.Set(ctx, source.ID, "hunter2")
password, found, err := passwords.Get(ctx, source.ID)
```

```rust
let passwords = store.bucket::<String>("source-passwords").encrypted().open()?;

passwords.set(&source.id, &"hunter2".to_string())?;
let password = passwords.get(&source.id)?;
```

- A value is bound to its bucket, branch, and key. Copying it elsewhere reads `corrupt`.
- A `read` token cannot open an encrypted bucket. A `data` token reads every value in it.
- By default, TinyStore creates `encryption.key` inside the store directory, so a copied directory opens every value. To keep the key apart, create a key with `openssl rand -hex 32` and pass `encryptionKeyFile`.

> [!CAUTION]
> **Lose the encryption key and values are gone forever**
> TinyStore never replaces a missing key. Keep a separate copy of the key and test restoring with it.

## Include or rotate the encryption key

Backups are plain unencrypted zips. They leave out `encryption.key` unless you pass `includeEncryptionKey` (`--include-encryption-key`). Older keys are never included, so call `reseal` first or keep those keys too. After a restore without the key, put it back before you open an encrypted bucket.

```ts
const plain = await store.backup('backups/nightly.zip') // { files, bytes, keyLeftOut: true }
const full = await store.backup('backups/full.zip', { include: ['app.json'], includeEncryptionKey: true })
```

```python
plain = await store.backup("backups/nightly.zip")  # key_left_out=True
full = await store.backup("backups/full.zip", include=["app.json"], include_encryption_key=True)
```

```go
plain, err := store.Backup(ctx, "backups/nightly.zip") // KeyLeftOut: true
full, err := store.Backup(ctx, "backups/full.zip", tinystore.Include("app.json"), tinystore.IncludeEncryptionKey())
```

```rust
let plain = store.backup().write("backups/nightly.zip")?;
let full = store.backup().include("app.json").include_encryption_key().write("backups/full.zip")?;
```

If a server keeps its key outside the directory with `--encryption-key-file`, `tinystore backup --include-encryption-key` beside it fails with `io`. Use `include` only for your own files inside the directory.

To rotate keys, put the new key in `encryptionKeyFile` and the old key in `olderEncryptionKeys`. Call `reseal` on every encrypted bucket and `once` to re-encrypt old values. Then drop the old key:

```ts
const store = await open('./data', {
	encryptionKeyFile: '/run/secrets/tinystore-2026.key',
	olderEncryptionKeys: ['/run/secrets/tinystore-2025.key'],
})
const moved = await passwords.reseal() // 120: the values the 2025 key sealed, now sealed with the 2026 key
```

```python
store = await tinystore.open(
    "data",
    encryption_key_file="/run/secrets/tinystore-2026.key",
    older_encryption_keys=["/run/secrets/tinystore-2025.key"],
)
moved = await passwords.reseal()  # 120
```

```go
store, err := tinystore.Open(ctx, "data", tinystore.EncryptionKeyFile("/run/secrets/tinystore-2026.key"),
	tinystore.OlderEncryptionKeys("/run/secrets/tinystore-2025.key"))
moved, err := passwords.Reseal(ctx) // 120
```

```rust
let store = Store::open("data", Options {
    encryption_key_file: Some("/run/secrets/tinystore-2026.key".into()),
    older_encryption_keys: vec!["/run/secrets/tinystore-2025.key".into()],
    ..Options::default()
})?;
let moved = passwords.reseal()?; // 120
```

## Limits and defaults

| Setting                    | Value                               |
|----------------------------|-------------------------------------|
| Zip encryption             | none (unencrypted)                  |
| Value cipher               | XChaCha20-Poly1305                  |
| Slow backup reader timeout | 60 s                                |
| Disk headroom for snapshot | snapshot size + `keep_free` (1 GiB) |
| Encryption key in backup   | left out unless requested           |

## See also

- [KV](../kv/README.md): buckets and `once` encryption.
- [Jobs](../jobs/schedules-and-alerts.md): cron schedules and time zones.
- [Running it](running.md): recovery and production checklists.
- [Command line](cli.md): `backup`, `verify`, and `restore`.
