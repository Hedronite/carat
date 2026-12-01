// web/run.ts: host the two wasm modules in Bun (a JS engine, as a browser would).
import { readFileSync } from "node:fs";

async function load(path: string) {
  const mod = await WebAssembly.compile(readFileSync(path));
  const imports = WebAssembly.Module.imports(mod);
  const inst = await WebAssembly.instantiate(mod, {});
  return { exports: inst.exports as any, imports: imports.length };
}

const pure = await load("build/pure.wasm");
const handler = await load("build/handler.wasm");

// Same input as examples/main.c: xorshift64 bytes.
const n = 1 << 20;
const mem = new Uint8Array(pure.exports.memory.buffer, pure.exports.pure_buffer(), n);
let x = 0x9e3779b97f4a7c15n;
const M = (1n << 64n) - 1n;
for (let i = 0; i < n; i++) {
  x ^= (x << 13n) & M;
  x ^= x >> 7n;
  x ^= (x << 17n) & M;
  mem[i] = Number(x & 0xffn);
}
const digest = BigInt.asUintN(64, pure.exports.pure_histo_digest(n));

const enc = new TextEncoder();
const cases = ["8080", "65535", "0", "65536", "80a", "", "123456", "1"];
const results: Record<string, number> = {};
for (const c of cases) {
  const b = enc.encode(c);
  new Uint8Array(handler.exports.memory.buffer, handler.exports.handler_buffer(), b.length).set(b);
  results[JSON.stringify(c)] = handler.exports.handle_set_port(b.length);
}

console.log(JSON.stringify({ pure_imports: pure.imports, pure_histo_digest: digest.toString(),
  handler_imports: handler.imports, handler: results }, null, 1));
