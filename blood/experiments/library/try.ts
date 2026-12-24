// Calls the port's kv from Bun: bun try.ts <library> <directory>
import { dlopen, FFIType, ptr } from "bun:ffi";
import { strict as assert } from "node:assert";

const [library, directory] = process.argv.slice(2) as [string, string];
const { ptr: pointer, u64, i64 } = FFIType;
const bytes = [pointer, u64] as const;
const { symbols: c } = dlopen(library, {
  ts_kv_open: { args: [...bytes, pointer], returns: i64 },
  ts_kv_set: { args: [u64, ...bytes, ...bytes], returns: i64 },
  ts_kv_get: { args: [u64, ...bytes, ...bytes], returns: i64 },
  ts_kv_close: { args: [u64], returns: i64 },
});
const encoder = new TextEncoder();

function open(dir: string): { status: number; handle: bigint } {
  const name = encoder.encode(dir);
  const handle = new BigUint64Array(1);
  const status = Number(c.ts_kv_open(ptr(name), name.length, ptr(handle)));
  return { status, handle: handle[0]! };
}
function set(handle: bigint, key: string, value: Uint8Array): number {
  const name = encoder.encode(key);
  return Number(c.ts_kv_set(handle, ptr(name), name.length, ptr(value), value.length));
}
const into = new Uint8Array(1 << 20);
const place = ptr(into);
function get(handle: bigint, key: string): Uint8Array | number {
  const name = encoder.encode(key);
  const length = Number(c.ts_kv_get(handle, ptr(name), name.length, place, into.length));
  return length < 0 ? length : into.slice(0, length);
}
function timed(what: string, times: number, work: (n: number) => void) {
  const began = Bun.nanoseconds();
  for (let n = 0; n < times; n++) work(n);
  const each = (Bun.nanoseconds() - began) / times / 1000;
  console.log(`${what}: ${each.toFixed(1)} us each`);
}

/// Workers that all use one open store, by its number.
async function severalThreads(handle: bigint) {
  const began = Bun.nanoseconds();
  const workers = Array.from({ length: 4 }, (_, who) => new Worker(new URL("try_worker.ts", import.meta.url).href, {
    workerData: undefined, env: { ...process.env, TS_LIBRARY: library, TS_HANDLE: String(handle), TS_WHO: String(who) },
  } as WorkerOptions));
  const answers = await Promise.all(workers.map((worker) => new Promise((done, failed) => {
    worker.onmessage = (event) => done(event.data);
    worker.onerror = (event) => failed(new Error(event.message));
  })));
  assert.deepEqual(answers, ["ok", "ok", "ok", "ok"]);
  const seconds = (Bun.nanoseconds() - began) / 1e9;
  console.log(`4 threads: 80000 reads and 4000 writes in ${seconds.toFixed(2)} s, their start included`);
  for (let who = 0; who < 4; who++) assert.equal((get(handle, `thread-${who}-999`) as Uint8Array).length, 3);
}

const first = open(directory);
assert.equal(first.status, 0, "opens");
assert.equal(open(directory).status, -1, "a store that is open is refused");
const value = encoder.encode("значение ".repeat(6));
timed("set", 5000, (n) => assert.equal(set(first.handle, `user-${n}`, value), 0));
timed("get", 50000, (n) => assert.equal((get(first.handle, `user-${n % 5000}`) as Uint8Array).length, value.length));
assert.deepEqual(get(first.handle, "user-7"), value);
assert.equal(get(first.handle, "nobody"), -4, "a key nobody wrote");
const big = new Uint8Array(1_000_000).fill(7);
assert.equal(set(first.handle, "big", big), 0);
assert.deepEqual(get(first.handle, "big"), big);
assert.equal(set(first.handle, "too big", new Uint8Array(2_000_000)), -1, "past a value's limit");
await severalThreads(first.handle);
assert.equal(Number(c.ts_kv_close(first.handle)), 0);
assert.equal(get(first.handle, "user-7"), -2, "a closed handle");
const again = open(directory);
assert.deepEqual(get(again.handle, "user-7"), value, "kept after a reopen");
assert.equal(Number(c.ts_kv_close(again.handle)), 0);
console.log(`ok on ${process.platform} ${process.arch}, Bun ${Bun.version}`);
