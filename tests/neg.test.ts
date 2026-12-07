// tests/neg.test.ts: every false promise in neg/ must be caught by its rule,
// and the project itself must check clean. Run: bun test
import { expect, test } from "bun:test";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";

const CARAT_BIN = process.env.CARAT_BIN ?? "./build/carat";

const run = (args: string[]) => {
  const p = Bun.spawnSync([CARAT_BIN, "check", "--json", ...args], { cwd: `${import.meta.dir}/..` });
  return { code: p.exitCode, diags: p.stdout.toString().trim().split("\n").filter(Boolean).map((l) => JSON.parse(l)) };
};

const EXPECT: Record<string, string> = {
  neg_alloc: "CARAT-COST-001", neg_ambient: "CARAT-AUTH-001", neg_uses: "CARAT-AUTH-002",
  neg_label: "CARAT-LABEL-001", neg_tier: "CARAT-CONC-001", neg_private: "CARAT-PRIV-001",
  neg_recurse: "CARAT-STACK-001", neg_dispatch: "CARAT-COST-001", neg_raw_thread: "CARAT-CONC-002",
  neg_grant: "CARAT-AUTH-003", neg_parser: "CARAT-PARSE-001", neg_foreign: "CARAT-FFI-001",
};

test("each false promise is caught by its rule", () => {
  const { code, diags } = run(["neg/neg.c", "src/carat_cap.c", "src/carat_task.c", "examples/ratelimit.c"]);
  expect(code).toBe(1);
  for (const [fn, codeWanted] of Object.entries(EXPECT))
    expect(diags.some((d) => d.severity === "error" && d.fn === fn && d.code === codeWanted)).toBe(true);
});

test("the control (a call through another module's datum) is clean", () => {
  const { diags } = run(["neg/neg.c", "src/carat_cap.c", "src/carat_task.c", "examples/ratelimit.c"]);
  expect(diags.filter((d) => d.severity === "error" && d.fn === "neg_take_twice")).toEqual([]);
});

test("the project checks clean", () => {
  const { code, diags } = run([]);
  expect(diags.filter((d) => d.severity === "error")).toEqual([]);
  expect(code).toBe(0);
});

test("round 1 forgeries are caught as forgeries", () => {
  const { diags } = run(["neg/forge.c", "src/carat_cap.c", "src/carat_task.c"]);
  const want: Record<string, string> = {
    forge_designated: "CARAT-PRIV-002", forge_positional: "CARAT-PRIV-002", forge_memset: "CARAT-PRIV-004",
    forge_cast: "CARAT-PRIV-003", forge_launder: "CARAT-PRIV-003", forge_union: "CARAT-PRIV-005",
  };
  for (const [fn, code] of Object.entries(want)) expect(diags.some((d) => d.fn === fn && d.code === code)).toBe(true);
});

test("round 2 forgeries are caught as forgeries", () => {
  const { diags } = run(["neg/forge2.c", "neg/forge2b.c", "src/carat_cap.c", "src/carat_task.c"]);
  expect(diags.some((d) => d.fn === "forge2_void_detour" && d.code === "CARAT-PRIV-004")).toBe(true);
  expect(diags.some((d) => d.fn === "forge2_fnptr" && d.code === "CARAT-PRIV-003")).toBe(true);
  expect(diags.some((d) => d.fn === "carat_out_write" && d.code === "CARAT-LINK-002")).toBe(true);
});

test("C-POIRE conditions are caught by their rules", () => {
  const { diags } = run(["neg/poire.c", "neg/noguard.c", "src/carat_cap.c", "src/carat_task.c"]);
  const want: [string, string][] = [
    ["poire_strcpy", "CARAT-BAN-001"], ["poire_stack", "CARAT-BAN-002"], ["poire_realloc", "CARAT-MEM-001"],
    ["poire_mul", "CARAT-MEM-002"], ["poire_pun", "CARAT-ALIAS-001"], ["done_", "CARAT-CONC-003"],
    ["poire_shlemiel", "CARAT-O-001"], ["poire_lp64", "CARAT-I-002"], ["POIRE_SCALE", "CARAT-MACRO-001"],
    ["POIRE_LOG", "CARAT-MACRO-001"], ["POIRE_MAX", "CARAT-MACRO-001"],
  ];
  for (const [fn, code] of want) expect(diags.some((d) => d.fn === fn && d.code === code)).toBe(true);
  for (const code of ["CARAT-HDR-001", "CARAT-HDR-002", "CARAT-HDR-003"]) expect(diags.some((d) => d.code === code)).toBe(true);
});

test("constructs outside the Carat subset are refused; byte views and sugar macros are not", () => {
  const { diags } = run(["neg/subset.c", "src/carat_cap.c", "src/carat_task.c"]);
  const want: [string, string][] = [
    ["subset_asm", "CARAT-ALLOW-001"], ["subset_stmt_expr", "CARAT-ALLOW-001"], ["subset_generic", "CARAT-ALLOW-001"],
    ["subset_computed_goto", "CARAT-ALLOW-001"], ["subset_ptr_to_int", "CARAT-ALLOW-002"], ["subset_int_to_ptr", "CARAT-ALLOW-002"],
    ["SUBSET_BUMP", "CARAT-HDR-004"], ["SUBSET_NAME", "CARAT-HDR-004"], ["SUBSET_SUM", "CARAT-HDR-004"],
  ];
  for (const [fn, code] of want) expect(diags.some((d) => d.fn === fn && d.code === code)).toBe(true);
  for (const fn of ["subset_byte_view", "subset_lookup", "SUBSET_VIEW", "SUBSET_PICK"])
    expect(diags.filter((d) => d.fn === fn && /ALLOW|HDR-004/.test(d.code))).toEqual([]);
});

test("round 3 forgeries (typedef, wrappers, file scope, static boundary, header prototype) are caught", () => {
  const { diags } = run(["neg/forge3.c", "neg/forge3b.c", "src/carat_cap.c", "src/carat_task.c", "examples/ratelimit.c"]);
  const want: [string, string][] = [
    ["forge3_typedef_cap", "CARAT-PRIV-002"], ["forge3_typedef_untrusted", "CARAT-LABEL-001"],
    ["forge3_typedef_priv", "CARAT-PRIV-001"], ["forge3_wrap_memcpy", "CARAT-PRIV-004"],
    ["forge3_wrap_untrusted", "CARAT-PRIV-004"], ["forge3_wrap_union", "CARAT-PRIV-005"],
    ["forge3_wrap_zero_init", "CARAT-PRIV-002"], ["g_forge3_cap", "CARAT-PRIV-002"],
    ["g_forge3_union", "CARAT-PRIV-002"], ["forge3_local_static", "CARAT-PRIV-002"],
    ["forge3_sneaky_lib", "CARAT-ALLOW-001"], ["forge3_static_lib", "CARAT-COST-001"],
    ["carat_out_write", "CARAT-LINK-002"],
  ];
  for (const [fn, code] of want)
    expect(diags.some((d) => d.severity === "error" && d.fn === fn && d.code === code)).toBe(true);
  expect(diags.some((d) => d.severity === "error" && d.module === "forge3" && d.code === "CARAT-PRIV-005" && !d.fn)).toBe(true);
  expect(diags.filter((d) => d.severity === "error" && d.fn === "forge3_wrap_ok")).toEqual([]);
});

test("cost model catches fortified variable-length memcpy, hidden fn-ptr tables, and qsort dispatch", () => {
  const { diags } = run(["neg/cost.c", "src/carat_cap.c"]);
  expect(diags.some((d) => d.fn === "cost_var_memcpy" && d.code === "CARAT-COST-001" && /copy=0/.test(d.message))).toBe(true);
  expect(diags.filter((d) => d.severity === "error" && d.fn === "cost_const_memcpy_ok")).toEqual([]);
  expect(diags.some((d) => d.fn === "cost_hidden_table" && d.code === "CARAT-COST-001" && /alloc=0/.test(d.message))).toBe(true);
  expect(diags.some((d) => d.fn === "cost_hidden_table" && d.code === "CARAT-COST-001" && /sync=0/.test(d.message))).toBe(true);
  expect(diags.some((d) => d.fn === "cost_hidden_table" && d.code === "CARAT-CONC-001")).toBe(true);
  expect(diags.some((d) => d.fn === "cost_hidden_table" && d.code === "CARAT-AUTH-002")).toBe(true);
  expect(diags.some((d) => d.fn === "cost_qsort_dispatch" && d.code === "CARAT-COST-001" && /dispatch=0/.test(d.message))).toBe(true);
  expect(diags.some((d) => d.fn === "cost_qsort_dispatch" && d.code === "CARAT-STACK-001")).toBe(true);
});

test("atomic ops are charged to atomic=, never to sync=", () => {
  const { diags } = run(["neg/atomic.c", "neg/atomic_peer.c"]);
  // Over the ceiling: named atomic, and never reported as sync.
  const over = diags.filter((d) => d.fn === "atomic_over" && d.code === "CARAT-COST-001");
  expect(over.some((d) => /atomic=1 exceeded: measured 2/.test(d.message))).toBe(true);
  expect(over.some((d) => /sync=/.test(d.message))).toBe(false);
  // Within the ceiling: nothing at all, even though the function stores atomically.
  expect(diags.filter((d) => d.severity === "error" && d.fn === "atomic_one")).toEqual([]);
  expect(diags.filter((d) => d.severity === "error" && d.fn === "atomic_load")).toEqual([]);
  expect(diags.filter((d) => d.severity === "error" && d.fn === "atomic_cas")).toEqual([]);
  // Over-budgeted ceiling is slack, on atomic.
  expect(
    diags.some((d) => d.fn === "atomic_slack" && d.code === "CARAT-SLACK-001" && /atomic=3, measured 1/.test(d.message)),
  ).toBe(true);
});

test("a blocking call is charged to sync= and leaves atomic= untouched", () => {
  const { diags } = run(["neg/atomic.c", "neg/atomic_peer.c"]);
  const mutex = diags.filter((d) => d.fn === "atomic_mutex_take" && d.code === "CARAT-COST-001");
  expect(mutex.some((d) => /sync=0 exceeded/.test(d.message) && /pthread_mutex_lock/.test(d.message))).toBe(true);
  expect(mutex.some((d) => /atomic=/.test(d.message))).toBe(false);
});

test("a sequential callee datum implies atomic=0; an atomic callee without a ceiling does not", () => {
  const { diags } = run(["neg/atomic.c", "neg/atomic_peer.c"]);
  // The caller declares atomic=0 and calls a sequential datum: clean.
  expect(diags.filter((d) => d.severity === "error" && d.fn === "atomic_calls_seq")).toEqual([]);
  // The same caller calls an atomic datum that never declared atomic=: unbounded.
  const hot = diags.filter((d) => d.fn === "atomic_calls_hot" && d.code === "CARAT-COST-001");
  expect(hot.some((d) => /atomic=0 exceeded: measured unbounded/.test(d.message))).toBe(true);
});

test("datum hash tracks macros, floors with static_assert, used/referenced vars, and stays stable on append", () => {
  const dir = `${import.meta.dir}/../build/test_datum_hash`;
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  const hashOf = (f: string) =>
    Bun.spawnSync([CARAT_BIN, "datum", "hash", f], { cwd: `${import.meta.dir}/..` }).stdout.toString().trim().split(/\s+/)[0];
  const itemsOf = (f: string) =>
    Object.fromEntries(
      Bun.spawnSync([CARAT_BIN, "datum", "items", f], { cwd: `${import.meta.dir}/..` })
        .stdout.toString().trim().split("\n").filter(Boolean).map((l) => { const p = l.split(/\s+/); return [p[2]!, p[0]!]; }),
    );
  writeFileSync(`${dir}/m1.h`, `#ifndef M_H\n#define M_H\n#include "carat.h"\n#define M_X(a) ((int)(a))\nint m_f(int x);\n#endif\n`);
  writeFileSync(`${dir}/m2.h`, `#ifndef M_H\n#define M_H\n#include "carat.h"\n#define M_X(a) (0)\nint m_f(int x);\n#endif\n`);
  expect(hashOf(`${dir}/m1.h`)).not.toBe(hashOf(`${dir}/m2.h`));

  writeFileSync(`${dir}/f1.h`, `#ifndef F_H\n#define F_H\n#include "carat.h"\nCARAT_EVIDENCE_FLOOR("law=proven");\nstatic_assert(sizeof(int) >= 4, "i");\n#endif\n`);
  writeFileSync(`${dir}/f2.h`, `#ifndef F_H\n#define F_H\n#include "carat.h"\nCARAT_EVIDENCE_FLOOR("law=assumed");\nstatic_assert(sizeof(int) >= 4, "i");\n#endif\n`);
  expect(hashOf(`${dir}/f1.h`)).not.toBe(hashOf(`${dir}/f2.h`));

  writeFileSync(`${dir}/u1.h`, `#ifndef U_H\n#define U_H\n#include "carat.h"\nstatic inline bool law_u(uint32_t used, uint32_t referenced) CARAT_LAW("accepted") { return used >= referenced; }\n#endif\n`);
  writeFileSync(`${dir}/u2.h`, `#ifndef U_H\n#define U_H\n#include "carat.h"\nstatic inline bool law_u(uint32_t used, uint32_t referenced) CARAT_LAW("accepted") { return referenced >= used; }\n#endif\n`);
  expect(hashOf(`${dir}/u1.h`)).not.toBe(hashOf(`${dir}/u2.h`));

  writeFileSync(`${dir}/a1.h`, `#ifndef A_H\n#define A_H\n#include "carat.h"\nint a_one(int x);\n#endif\n`);
  writeFileSync(`${dir}/a2.h`, `#ifndef A_H\n#define A_H\n#include "carat.h"\n/* comment */\nint a_one(int x);\nint a_two(int x);\n#endif\n`);
  expect(itemsOf(`${dir}/a1.h`)["FunctionDecl:a_one"]).toBe(itemsOf(`${dir}/a2.h`)["FunctionDecl:a_one"]);
});

// ---- Longest-stem module ownership (underscored stems) ----
// Fixtures live in a temp dir so neg/ goldens stay exactly as they were.
const namedDir = `${import.meta.dir}/../build/test_named_stems`;

const writeNamedStems = () => {
  rmSync(namedDir, { recursive: true, force: true });
  mkdirSync(namedDir, { recursive: true });
  writeFileSync(
    `${namedDir}/foo_bar.h`,
    `#ifndef FOO_BAR_H
#define FOO_BAR_H
#include "carat.h"
/* An underscored stem: the module is "foo_bar", not "foo". */
typedef struct {
  uint32_t _priv;
} foo_bar_t;
uint32_t foo_bar_get(const foo_bar_t *s) CARAT_OBSERVER CARAT_TOTAL;
void foo_bar_set(foo_bar_t *s, uint32_t v) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential");
#endif
`,
  );
  writeFileSync(
    `${namedDir}/foo_bar.c`,
    `#include "foo_bar.h"
uint32_t foo_bar_get(const foo_bar_t *s) { return s->_priv; }
void foo_bar_set(foo_bar_t *s, uint32_t v) { s->_priv = v; }
`,
  );
  writeFileSync(
    `${namedDir}/foo_barbaz.h`,
    `#ifndef FOO_BARBAZ_H
#define FOO_BARBAZ_H
#include "carat.h"
/* A sibling whose stem extends "foo_bar" but is not inside it. */
void foo_barbaz_touch(void *p);
#endif
`,
  );
  writeFileSync(
    `${namedDir}/foo_barbaz.c`,
    `#include "foo_bar.h"
#include "foo_barbaz.h"
uint32_t foo_bar_get(const foo_bar_t *s);
void foo_barbaz_touch(void *p) {
  foo_bar_t *s = p;
  (void)s->_priv;
}
`,
  );
};

const runNamed = (files: string[]) => {
  const p = Bun.spawnSync([CARAT_BIN, "check", "--json", "-I", ".", ...files], { cwd: namedDir });
  return {
    code: p.exitCode,
    diags: p.stdout
      .toString()
      .trim()
      .split("\n")
      .filter(Boolean)
      .map((l) => JSON.parse(l)),
  };
};

test("an underscored stem owns its own private field and public surface", () => {
  writeNamedStems();
  const { code, diags } = runNamed(["foo_bar.c"]);
  expect(diags.filter((d) => d.severity === "error")).toEqual([]);
  expect(code).toBe(0);
});

test("an underscored stem still owns its surface when a longer sibling is loaded", () => {
  writeNamedStems();
  const { diags } = runNamed(["foo_bar.c", "foo_barbaz.c"]);
  const errors = diags.filter((d) => d.severity === "error");
  // foo_barbaz is a different module, so its touches are still forgeries.
  expect(errors.map((d) => d.code).sort()).toEqual([
    "CARAT-LINK-002",
    "CARAT-PRIV-001",
    "CARAT-PRIV-004",
  ]);
  // ... and the private field is attributed to foo_bar, not foo.
  const priv = errors.find((d) => d.code === "CARAT-PRIV-001");
  expect(priv.message).toContain("belongs to foo_bar");
  expect(priv.patch).toBe("call foo_bar's observer instead");
});

test("a non-boundary sibling cannot borrow an underscored stem's surface", () => {
  writeNamedStems();
  const { diags } = runNamed(["foo_bar.c", "foo_barbaz.c"]);
  const link = diags.find((d) => d.code === "CARAT-LINK-002");
  // The suggestion names foo_bar's datum, never foo's.
  expect(link.fn).toBe("foo_bar_get");
  expect(link.patch).toBe("include foo_bar's datum instead");
});

test("a single-file check on a caller still resolves the stem its header brought in", () => {
  writeNamedStems();
  const { code, diags } = runNamed(["foo_barbaz.c"]);
  const errors = diags.filter((d) => d.severity === "error");
  expect(code).toBe(1);
  expect(errors.some((d) => d.code === "CARAT-PRIV-001" && d.message.includes("foo_bar_t"))).toBe(true);
  const link = errors.find((d) => d.code === "CARAT-LINK-002");
  expect(link.patch).toBe("include foo_bar's datum instead");
  expect(errors.some((d) => d.code === "CARAT-PRIV-001" && /belongs to foo\b/.test(d.message))).toBe(false);
});

test("a stem that merely shares a prefix is not a module boundary", () => {
  writeNamedStems();
  // "foo_barbaz2_own" starts with "foo_bar" as raw text, but not at a module
  // boundary. Declared from an unrelated module it must NOT be attributed to
  // foo_bar: with foo_bar loaded the strict rule falls back to "foo".
  writeFileSync(
    `${namedDir}/foo_zzz.c`,
    `#include "carat.h"
uint32_t foo_barbaz2_own(uint32_t x);
uint32_t foo_zzz_use(uint32_t x) { return foo_barbaz2_own(x); }
`,
  );
  const { diags } = runNamed(["foo_bar.c", "foo_zzz.c"]);
  const link = diags.find((d) => d.code === "CARAT-LINK-002" && d.fn === "foo_barbaz2_own");
  expect(link).toBeDefined();
  // A raw prefix match would have claimed foo_bar here.
  expect(link.patch).toBe("include foo's datum instead");
});
