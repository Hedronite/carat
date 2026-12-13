// tests/emit_rust.test.ts: G1 integration teeth for `carat emit-rust`.
//
// Runs the real CLI over examples/spsc_ring.c and examples/ratelimit.c, checks
// byte determinism, compiles the emitted Rust inside a submodule with `rustc`
// (editions 2021 and 2024), and proves the compile-time datum gate plus the
// stale-facts / drifted-lockfile / stale-ledger refusals.
import { afterAll, expect, test } from "bun:test";
import {
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = join(import.meta.dir, "..");
const CARAT_BIN = process.env.CARAT_BIN ?? join(ROOT, "build/carat");
const RUSTC = process.env.RUSTC ?? "rustc";
const LOCKFILE = join(ROOT, "datum.lock");
const LEDGER = join(ROOT, "evidence/ledger.json");
const TIMEOUT = 240_000;

const TMP = mkdtempSync(join(tmpdir(), "carat-emit-rust-"));
const BUILD = join(TMP, "build");

function run(args: string[], env: Record<string, string> = {}) {
  const p = Bun.spawnSync({
    cmd: [CARAT_BIN, ...args],
    cwd: ROOT,
    env: { ...process.env, NIX_HARDENING_ENABLE: "", NIX_CFLAGS_COMPILE: "", NIX_LDFLAGS: "", ...env },
  });
  return {
    code: p.exitCode ?? 1,
    out: p.stdout.toString(),
    err: p.stderr.toString(),
  };
}

function emit(input: string, extra: string[] = []): string {
  const out = join(TMP, `${input.replace(/[/.]/g, "_")}.rs`);
  const r = run([
    "emit-rust",
    "--lockfile",
    LOCKFILE,
    "--ledger",
    LEDGER,
    "--out",
    out,
    "--build-dir",
    BUILD,
    ...extra,
    input,
  ]);
  if (r.code !== 0) throw new Error(`emit-rust ${input} failed: ${r.err || r.out}`);
  return readFileSync(out, "utf8");
}

// Emit once; every test reads the same strings.
const SPSC = emit("examples/spsc_ring.c");
const RATE = emit("examples/ratelimit.c");

function factsPath(input: string): string {
  const slug = input.replace(/[/.]/g, "_");
  return join(BUILD, "facts", `${slug}.facts.json`);
}

function rustcCompile(source: string, edition: string, crateType = "lib") {
  const stem = join(TMP, `harness-${edition}-${Math.random().toString(16).slice(2)}`);
  const file = `${stem}.rs`;
  writeFileSync(file, source);
  return Bun.spawnSync({
    cmd: [RUSTC, "--edition", edition, "--crate-type", crateType, "-o", `${stem}.out`, file],
    cwd: TMP,
    env: { ...process.env },
  });
}

function moduleHarness(name: string, file: string, hash: string): string {
  return [
    `pub mod ${name} {`,
    `    include!("${file}");`,
    `}`,
    `const _: () = ${name}::assert_datum_hash("${hash}");`,
    "",
  ].join("\n");
}

test("spsc_ring emits the G1 surface", () => {
  expect(SPSC).toContain('pub const MODULE: &str = "spsc_ring";');
  expect(SPSC).toContain('pub const DATUM_HEADER: &str = "examples/spsc_ring.h";');
  expect(SPSC).toContain('pub const DATUM_HASH: &str = "c56c58b69c49224e";');
  expect(SPSC).toContain("pub const fn assert_datum_hash(expected: &str)");
  expect(SPSC).toContain("pub const SPSC_RING_CAP: u32 = 8;");
  expect(SPSC).not.toContain("SPSC_RING_MASK");
  expect(SPSC).toContain("#[repr(C, align(8))]");
  expect(SPSC).toContain("    _head: u64,");
  expect(SPSC).toContain("    _buf: [u32; 8],");
  expect(SPSC).toContain("pub const fn zeroed() -> Self");
  expect(SPSC).toContain("assert!(core::mem::size_of::<spsc_ring_t>() == 48);");
  expect(SPSC).toContain("assert!(core::mem::offset_of!(spsc_ring_t, _buf) == 16);");
  expect(SPSC).toContain("pub fn spsc_ring_push(r: *mut spsc_ring_t, v: u32) -> bool;");
  expect(SPSC).toContain("pub fn spsc_ring_len(r: &spsc_ring_t) -> u32");
  expect(SPSC).toContain("pub fn spsc_ring_push(r: &mut spsc_ring_t, v: u32) -> bool");
  expect(SPSC).not.toContain("#![");
  expect(SPSC.endsWith("\n")).toBe(true);
});

test("ratelimit emits carat_instant and a transparent enum", () => {
  expect(RATE).toContain('pub const DATUM_HASH: &str = "d3c936da6f18c384";');
  expect(RATE).toContain("pub struct carat_instant {");
  expect(RATE).not.toContain("pub struct carat_duration");
  expect(RATE).not.toContain("pub type carat_duration");
  expect(RATE).toContain("pub struct ratelimit_bucket {");
  expect(RATE).toContain("    _last: carat_instant,");
  expect(RATE).toContain("#[repr(transparent)]");
  expect(RATE).toContain("pub struct ratelimit_error(pub u32);");
  expect(RATE).toContain("pub const RATELIMIT_ZERO_REFILL: Self = Self(2);");
  expect(RATE).toContain(
    "pub fn ratelimit_new(out: &mut ratelimit_bucket, capacity: u32, refill_per_s: u32, now: carat_instant) -> ratelimit_error",
  );
});

test("output is deterministic across runs", () => {
  const again = emit("examples/spsc_ring.c");
  const ratelimitAgain = emit("examples/ratelimit.c");
  expect(again).toBe(SPSC);
  expect(ratelimitAgain).toBe(RATE);
});

test("emitted Rust leaks no host-dependent strings", () => {
  for (const text of [SPSC, RATE]) {
    expect(text).not.toContain("unsigned long");
    expect(text).not.toContain("/nix/store");
    expect(text).not.toContain("/tmp/");
    expect(text).not.toContain("canonical");
    expect(text).not.toContain(tmpdir());
  }
});

test(
  "emitted Rust compiles inside a submodule (edition 2021 and 2024)",
  () => {
    const spscFile = join(TMP, "examples_spsc_ring_c.rs");
    const rateFile = join(TMP, "examples_ratelimit_c.rs");
    const source = [
      moduleHarness("spsc_ring", spscFile, "c56c58b69c49224e"),
      moduleHarness("ratelimit", rateFile, "d3c936da6f18c384"),
    ].join("\n");
    for (const edition of ["2021", "2024"]) {
      const r = rustcCompile(source, edition);
      expect(r.exitCode).toBe(0);
      expect(r.stderr.toString()).not.toContain("error");
    }
  },
  TIMEOUT,
);

test(
  "a mutated assert_datum_hash fails compilation",
  () => {
    const spscFile = join(TMP, "examples_spsc_ring_c.rs");
    const bad = [
      `pub mod spsc_ring {`,
      `    include!("${spscFile}");`,
      `}`,
      `const _: () = spsc_ring::assert_datum_hash("0000000000000000");`,
      "",
    ].join("\n");
    const r = rustcCompile(bad, "2021");
    expect(r.exitCode).not.toBe(0);
  },
  TIMEOUT,
);

test("stale facts missing pointee_const are refused", () => {
  const source = factsPath("examples/spsc_ring.c");
  const doc = JSON.parse(readFileSync(source, "utf8"));
  const fn = doc.functions.find((f: any) => f.name === "spsc_ring_push");
  delete fn.params[0].type.pointee_const;
  const stale = join(TMP, "stale-pointee.facts.json");
  writeFileSync(stale, JSON.stringify(doc));
  const r = run(["emit-rust", "--facts", stale, "--lockfile", LOCKFILE]);
  expect(r.code).toBe(1);
  expect(r.err).toContain("stale facts missing M1.5 fields");
});

test("stale facts missing offset_bytes are refused", () => {
  const source = factsPath("examples/spsc_ring.c");
  const doc = JSON.parse(readFileSync(source, "utf8"));
  const rec = doc.records.find((r: any) => r.decl_file === "examples/spsc_ring.h");
  delete rec.fields[0].offset_bytes;
  const stale = join(TMP, "stale-offset.facts.json");
  writeFileSync(stale, JSON.stringify(doc));
  const r = run(["emit-rust", "--facts", stale, "--lockfile", LOCKFILE]);
  expect(r.code).toBe(1);
  expect(r.err).toContain("stale facts missing M1.5 fields");
});

test("a drifted lockfile is refused", () => {
  const lock = JSON.parse(readFileSync(LOCKFILE, "utf8"));
  lock["examples/spsc_ring.h"]["FunctionDecl:spsc_ring_len"] = "0000000000000000";
  const drifted = join(TMP, "drifted.lock");
  writeFileSync(drifted, JSON.stringify(lock));
  const out = join(TMP, "drifted.rs");
  const r = run([
    "emit-rust",
    "--lockfile",
    drifted,
    "--out",
    out,
    "--build-dir",
    BUILD,
    "examples/spsc_ring.c",
  ]);
  expect(r.code).toBe(1);
  expect(r.err).toContain("changed for examples/spsc_ring.h");
  expect(existsSync(out)).toBe(false);
});

test("a lockfile with no entry for the datum header is refused even when empty", () => {
  const empty = join(TMP, "empty-items.lock");
  writeFileSync(empty, JSON.stringify({ "examples/spsc_ring.h": {} }));
  const r = run([
    "emit-rust",
    "--lockfile",
    empty,
    "--build-dir",
    BUILD,
    "examples/spsc_ring.c",
  ]);
  expect(r.code).toBe(1);
  expect(r.err).toContain("is new for examples/spsc_ring.h");
});

test("a stale or refuted ledger is refused", () => {
  const ledger = JSON.parse(readFileSync(LEDGER, "utf8"));
  const claim = ledger.find((e: any) => e.module === "spsc_ring" && e.claim === "spsc_ring_push");
  claim.grade = "refuted";
  const stale = join(TMP, "stale-ledger.json");
  writeFileSync(stale, JSON.stringify(ledger));
  const r = run([
    "emit-rust",
    "--lockfile",
    LOCKFILE,
    "--ledger",
    stale,
    "--build-dir",
    BUILD,
    "examples/spsc_ring.c",
  ]);
  expect(r.code).toBe(1);
  expect(r.err).toContain("not proven");
});

afterAll(() => {
  rmSync(TMP, { recursive: true, force: true });
});
