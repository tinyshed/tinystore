// One thread of try.ts: reads what the main thread wrote, writes its own keys.
import { dlopen, FFIType, ptr } from "bun:ffi";

const { ptr: pointer, u64, i64 } = FFIType;
const bytes = [pointer, u64] as const;
const { symbols: c } = dlopen(process.env.TS_LIBRARY!, {
  ts_kv_set: { args: [u64, ...bytes, ...bytes], returns: i64 },
  ts_kv_get: { args: [u64, ...bytes, ...bytes], returns: i64 },
});
const [handle, who] = [BigInt(process.env.TS_HANDLE!), process.env.TS_WHO];
const encoder = new TextEncoder();
const into = new Uint8Array(4096);
let answer = "ok";
for (let n = 0; n < 20000 && answer === "ok"; n++) {
  const key = encoder.encode(`user-${n % 5000}`);
  if (Number(c.ts_kv_get(handle, ptr(key), key.length, ptr(into), into.length)) <= 0) answer = `get ${n} failed`;
  if (n % 20 === 0) {
    const own = encoder.encode(`thread-${who}-${n / 20}`);
    if (Number(c.ts_kv_set(handle, ptr(own), own.length, ptr(new Uint8Array(3)), 3)) !== 0) answer = `set ${n} failed`;
  }
}
postMessage(answer);
