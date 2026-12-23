# compress

Ready to use. Same bytes as the Rust's
`compress/`.

| You need                         | Call                                                                 |
|----------------------------------|----------------------------------------------------------------------|
| varints                          | `put_count`, `put_int`, `put_text`, read with `compress.Reader`      |
| a row read safely                | `Reader.of(row)`, `count(most)`, `take(n)`, `text(most)`, `finish()` |
| several slices of a row at once  | `reader.part(n)`, then `part.of(row)`                                |
| numbers of one width             | `pack`, `unpack`, `packed_len`                                       |
| bits                             | `BitWriter`, `BitReader`                                             |
| rice codes                       | `RiceCost.of(values).cheapest()`, `write_rice`, `read_rice`          |
| a zstd frame                     | `Zstd.new()`, keep it, `squeeze` and `expand(frame, most)`           |
| CRC-32                           | `std.hash.crc32(bytes)`, and `std.hash.crc32_from(before, more)`     |
| zstd from many threads           | `ZstdPool.new()`, `take`, `give_back`, `clear`, `close`              |

## Decided

- CRC-32 is `std`'s own: the same polynomial as zlib, and it uses the CPU's
  instructions. A test here holds it to zlib's value.
- zstd is `std.compress.zstd`. It has one level. We cut off the checksum it puts
  behind every frame, because our rows have their own.
- `Reader.take` lends a slice that blocks the reader while you hold it. That is
  a rule of the language: a slice returned from a method borrows the whole
  struct. Hence `part`.
- The bit reader keeps a position instead of a buffer of bits: one load, one
  shift, no refill. Blood has no `u128`, and this did not need one.
- `ZstdPool` keeps up to eight idle `Zstd`, since a new one allocates its tables
  again. Forgetting to give one back costs only that. Records has a pool of its
  own that looks the same, `records/zstds.blood`: one of the two can go.
