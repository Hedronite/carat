#!/usr/bin/env bun
// carat: the Carat inspector & judge. Reads carat.facts/1 (from the Clang 23 C++
// extractor) and CBMC --json-ui; never parses C source, LLVM IR, or AST dumps.
//
//   bun tools/carat.ts check [files...] [--json]
//   bun tools/carat.ts bounds <function> [files...]
//   bun tools/carat.ts datum items|hash|lock|diff [headers...]
//   bun tools/carat.ts prove [modules...] [--stale]
//   bun tools/carat.ts spec <batch.json>

import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";

const ANALYSIS_CC = "/opt/homebrew/opt/llvm@23/bin/clang";
const EXTRACTOR_DYLIB = "extractor/carat_extract.dylib";
const INC = ["-Iinclude", "-Iexamples"];
const STD = "-std=c23";
const WARN = [
  "-Wall", "-Wextra", "-Wpedantic", "-Werror", "-Wshadow", "-Wconversion", "-Wdouble-promotion",
  "-Wformat=2", "-Wundef", "-Wstrict-prototypes", "-Wmissing-prototypes", "-Wswitch-enum", "-Wvla",
];
const WARN_NO_WERROR = WARN.filter((w) => w !== "-Werror");
const GUARDS = [
  "-fsanitize=signed-integer-overflow,unsigned-integer-overflow,shift,integer-divide-by-zero,bounds,implicit-integer-truncation,pointer-overflow",
  "-fsanitize-trap=all",
];
const TIERS = ["sequential", "parallel", "tasks", "shared", "atomic"] as const;
type Tier = (typeof TIERS)[number];
const tierIx = (t: string) => TIERS.indexOf(t as Tier);
const COST_KINDS = ["copy", "alloc", "rc", "guard", "dispatch", "sync"] as const;
type CostKind = (typeof COST_KINDS)[number];
const INF = Number.POSITIVE_INFINITY;

// ---------------------------------------------------------------- shell
function run(cmd: string[], opts: { allowFail?: boolean; timeout?: number; env?: Record<string, string> } = {}) {
  const p = Bun.spawnSync(cmd, { stdout: "pipe", stderr: "pipe", timeout: opts.timeout, env: opts.env ? { ...process.env, ...opts.env } : process.env });
  const out = p.stdout.toString();
  const err = p.stderr.toString();
  if (p.exitCode !== 0 && !opts.allowFail) {
    throw new Error(`${cmd.join(" ")}\n${err}`);
  }
  return { code: p.exitCode ?? 1, out, err, killed: !!p.signalCode || p.exitCode === null };
}

async function runAsync(cmd: string[], opts: { allowFail?: boolean; timeout?: number; env?: Record<string, string> } = {}) {
  const p = Bun.spawn(cmd, { stdout: "pipe", stderr: "pipe", timeout: opts.timeout, env: opts.env ? { ...process.env, ...opts.env } : process.env });
  const [out, err] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text()]);
  const code = await p.exited;
  if (code !== 0 && !opts.allowFail) throw new Error(`${cmd.join(" ")}\n${err}`);
  return { code, out, err, killed: !!p.signalCode };
}

// ---------------------------------------------------------------- carat.facts/1 types
type TypeRef = { written: string; canonical: string; is_pointer?: boolean; is_const?: boolean; is_volatile?: boolean; record_id?: string | null };
type CallSite = {
  callee: string; line: number; in_loop: boolean; const_len: boolean | null;
  size_arg_has_nonconst_mul: boolean; realloc_self_assign: boolean;
  callback_args?: { fn: string; fn_param_type: TypeRef; ctx_arg_type: TypeRef }[];
};
type CastFact = { expr_kind: "ImplicitCastExpr" | "CStyleCastExpr" | "Other"; cast_kind: string; from: TypeRef; to: TypeRef; line: number; from_is_zero_literal: boolean };
type InitFact = { kind: "InitListExpr" | "ImplicitValueInitExpr"; type: TypeRef; line: number };
type BodyFact = {
  fn: string; file: string;
  node_kinds: { kind: string; line: number }[];
  casts: CastFact[];
  member_accesses: { field: string; record_id: string; record_name: string | null; base_type: TypeRef; line: number }[];
  inits: InitFact[];
  local_vars: { name: string; storage: "auto" | "static" | "extern"; type: TypeRef; has_init: boolean; line: number }[];
  null_macro_uses: { line: number; file: string }[];
};
type RecordFact = {
  id: string; name: string | null; typedef_names?: string[]; tag: "struct" | "union"; is_anonymous: boolean;
  decl_file: string; decl_line?: number; enclosing_fn?: string | null; size_bytes: number; align_bytes: number; padding_bytes: number;
  fields: { id: string; name: string; type: TypeRef; array_len?: string | null; is_private: boolean; line: number }[];
};
type FnFact = {
  name: string; key: string; linkage: "external" | "internal"; defined: boolean; file: string;
  annotations: string[]; return_type: TypeRef;
  params: { name: string; type: TypeRef; array_len?: string | null }[];
  calls: CallSite[]; fn_refs: string[];
  indirect_calls: number; atomics: number; trap_sites: number; variable_copies: number; inline_asm: number; dyn_stack_allocs: number;
  complexity: number; body_range: { file: string; start_line: number; start_col: number; end_line: number } | null;
};
type GlobalFact = { name: string; file: string; line: number; linkage: "external" | "internal"; type: TypeRef; has_init: boolean; fn_refs: string[]; casts: CastFact[]; inits: InitFact[] };
type MacroFact = { name: string; file: string; line: number; is_function_like: boolean; params: string[]; variadic: boolean; body: string };
type FactsDoc = {
  schema: "carat.facts/1"; module: string; file: string; header?: string | null; habit_hash: string;
  toolchain: { clang_version: string; llvm_version: string; std: string; flags: string[] };
  functions: FnFact[];
  declarations: { name: string; file: string; line: number; linkage: "external" | "internal"; return_type: TypeRef; params: TypeRef[] }[];
  bodies: BodyFact[];
  records: RecordFact[];
  globals: GlobalFact[];
  datum: { header: string | null; hash: string | null; items: { key: string; hash: string; canonical: string }[] };
  macros: MacroFact[];
  preprocessor: {
    include_guard: boolean; header_conditionals: number;
    includes: { file: string; line: number; target: string; is_angled: boolean }[];
    feature_test_macros: { name: string; file: string; line: number }[];
  };
  claims: {
    laws: { name: string; status: string; params: TypeRef[] }[];
    invariants: string[];
    generators: { name: string; params: TypeRef[] }[];
    totals: string[];
    evidence_floor: string | null;
  };
  diagnostics: { severity: "error" | "warning" | "note"; message: string; file: string; line: number; flag?: string | null }[];
};

// ---------------------------------------------------------------- foreign datums
const LIBC: Record<string, { alloc?: number; sync?: number; dispatch?: number; tier?: Tier; sink?: string; trap?: boolean; raw_thread?: boolean; banned?: string }> = {
  gets: { banned: "a bounded read through a capability" }, strcpy: { banned: "memcpy with a known length, or str8" },
  __strcpy_chk: { banned: "memcpy with a known length, or str8" }, strcat: { banned: "bytebuf_append" },
  __strcat_chk: { banned: "bytebuf_append" }, sprintf: { banned: "snprintf" }, __sprintf_chk: { banned: "snprintf" },
  vsprintf: { banned: "vsnprintf" }, __vsprintf_chk: { banned: "vsnprintf" }, strncpy: { banned: "memcpy with a known length" },
  __strncpy_chk: { banned: "memcpy with a known length" }, atoi: { banned: "a parser fn returning a closed error" },
  atol: { banned: "a parser fn returning a closed error" }, atoll: { banned: "a parser fn returning a closed error" },
  alloca: { banned: "an arena" }, __builtin_alloca: { banned: "an arena" },
  malloc: { alloc: 1 }, calloc: { alloc: 1 }, realloc: { alloc: 1 }, reallocf: { alloc: 1 },
  aligned_alloc: { alloc: 1 }, posix_memalign: { alloc: 1 }, strdup: { alloc: 1 }, strndup: { alloc: 1 },
  free: {}, memcmp: {}, memchr: {}, strlen: {}, strnlen: {}, strcmp: {}, strncmp: {}, snprintf: {},
  memcpy: {}, memmove: {}, memset: {}, memset_explicit: {}, qsort: { dispatch: 1 }, bsearch: { dispatch: 1 },
  __memcpy_chk: {}, __memmove_chk: {}, __memset_chk: {}, __snprintf_chk: {}, __strlen_chk: {},
  pthread_mutex_lock: { sync: 1, tier: "shared" }, pthread_mutex_unlock: { sync: 1, tier: "shared" },
  pthread_mutex_trylock: { sync: 1, tier: "shared" }, pthread_mutex_init: {}, pthread_mutex_destroy: {},
  pthread_cond_wait: { sync: 1, tier: "shared" }, pthread_cond_signal: { sync: 1, tier: "shared" },
  pthread_cond_broadcast: { sync: 1, tier: "shared" }, pthread_cond_init: {}, pthread_cond_destroy: {},
  pthread_create: { raw_thread: true, tier: "atomic" }, thrd_create: { raw_thread: true, tier: "atomic" },
  pthread_join: { sync: 1 }, fork: { raw_thread: true, sink: "proc" },
  abort: { trap: true }, exit: { trap: true }, _Exit: { trap: true }, __assert_rtn: { trap: true },
  __assert_fail: { trap: true },
  fopen: { sink: "fs" }, fclose: { sink: "fs" }, fread: { sink: "fs" }, fwrite: { sink: "fs" },
  open: { sink: "fs" }, close: { sink: "fs" }, read: { sink: "fs" }, write: { sink: "fs" },
  remove: { sink: "fs" }, unlink: { sink: "fs" }, rename: { sink: "fs" }, opendir: { sink: "fs" },
  printf: { sink: "out" }, fprintf: { sink: "out" }, puts: { sink: "out" }, putchar: { sink: "out" },
  fputs: { sink: "out" }, perror: { sink: "out" },
  socket: { sink: "net" }, connect: { sink: "net" }, bind: { sink: "net" }, listen: { sink: "net" },
  accept: { sink: "net" }, getaddrinfo: { sink: "net" },
  getenv: { sink: "env" }, setenv: { sink: "env" }, system: { sink: "proc" }, popen: { sink: "proc" },
  dlopen: { sink: "proc" }, time: { sink: "clock" }, clock_gettime: { sink: "clock" },
  gettimeofday: { sink: "clock" }, rand: { sink: "entropy" }, random: { sink: "entropy" },
  arc4random: { sink: "entropy" },
};

// ---------------------------------------------------------------- extractor invocation & cache
function factsPathFor(file: string) {
  return `build/facts/${file.replace(/[/.]/g, "_")}.facts.json`;
}

function mtimeMs(p: string): number {
  try { return statSync(p).mtimeMs; } catch { return 0; }
}

function factsFresh(file: string, outPath: string): FactsDoc | undefined {
  if (process.env.CARAT_NO_FACTS_CACHE === "1" || !existsSync(outPath)) return undefined;
  const outM = mtimeMs(outPath);
  const dylibM = mtimeMs(EXTRACTOR_DYLIB);
  if (!outM || !dylibM || outM < dylibM || outM < mtimeMs(file)) return undefined;
  try {
    const doc = JSON.parse(readFileSync(outPath, "utf8")) as FactsDoc;
    if (doc.schema !== "carat.facts/1") return undefined;
    if (doc.header && outM < mtimeMs(doc.header)) return undefined;
    for (const inc of doc.preprocessor.includes) {
      for (const d of ["include", "examples", dirname(file)]) {
        const p = join(d, inc.target);
        if (existsSync(p) && outM < mtimeMs(p)) return undefined;
      }
    }
    return doc;
  } catch {
    return undefined;
  }
}

async function extractOne(file: string, isHeader = false): Promise<FactsDoc> {
  const out = factsPathFor(file);
  if (!isHeader) {
    const cached = factsFresh(file, out);
    if (cached) return cached;
  }
  mkdirSync("build/facts", { recursive: true });
  const cmd = isHeader
    ? [ANALYSIS_CC, STD, ...INC, "-x", "c", "-O0", "-fsyntax-only", "-fplugin=" + EXTRACTOR_DYLIB, "-Xclang", "-add-plugin", "-Xclang", "carat-facts", file]
    : [ANALYSIS_CC, STD, ...INC, "-O0", ...GUARDS, ...WARN_NO_WERROR, "-fplugin=" + EXTRACTOR_DYLIB, "-fpass-plugin=" + EXTRACTOR_DYLIB, "-S", "-emit-llvm", "-o", "/dev/null", file];
  const r = await runAsync(cmd, { allowFail: true, env: { CARAT_FACTS_OUT: out } });
  if (!existsSync(out)) throw new Error(`extractor did not emit ${out} for ${file}:\n${r.err}`);
  return JSON.parse(readFileSync(out, "utf8")) as FactsDoc;
}

async function loadFacts(files: string[]): Promise<FactsDoc[]> {
  return Promise.all(files.map((f) => extractOne(f, f.endsWith(".h"))));
}

// ---------------------------------------------------------------- IR/program model (from facts)
type Site = { kind: string; fn: string; detail: string };
type Fn = {
  key: string; name: string; module: string; file: string; internal: boolean;
  ann: string[]; calls: string[]; refs: string[]; indirect: number; atomics: number; guards: number;
  bulk: number; asm: number; dynStack: number;
};
type Module = { name: string; file: string; header?: string; facts: FactsDoc; fns: Fn[] };

const moduleName = (file: string) => basename(file).replace(/\.(c|h)$/, "").replace(/_laws$/, "");

function factsToModule(doc: FactsDoc): Module {
  const fns: Fn[] = doc.functions
    .filter((f) => f.defined)
    .sort((a, b) => (a.body_range?.start_line ?? 1e9) - (b.body_range?.start_line ?? 1e9))
    .map((f) => ({
      key: f.key,
      name: f.name,
      module: doc.module,
      file: doc.file,
      internal: f.linkage === "internal",
      ann: f.annotations,
      calls: f.calls.map((c) => c.callee),
      refs: f.fn_refs,
      indirect: f.indirect_calls,
      atomics: f.atomics,
      guards: f.trap_sites,
      bulk: f.variable_copies,
      asm: f.inline_asm,
      dynStack: f.dyn_stack_allocs,
    }));
  return { name: doc.module, file: doc.file, header: doc.header ?? undefined, facts: doc, fns };
}

function annValue(f: Fn, prefix: string): string | undefined {
  const a = f.ann.find((s) => s.startsWith(prefix));
  return a === undefined ? undefined : a.slice(prefix.length);
}
const has = (f: Fn, a: string) => f.ann.includes(a);
const hasBoundaryAnn = (f: Fn) => f.ann.some((a) => a.startsWith("carat:lib:") || a.startsWith("carat:capability:"));
const boundary = (f: Fn) => !f.internal && hasBoundaryAnn(f);

function declaredCost(f: Fn): Partial<Record<CostKind, number>> {
  const spec = annValue(f, "carat:cost:");
  const out: Partial<Record<CostKind, number>> = {};
  if (!spec) return out;
  for (const kv of spec.split(",")) {
    const [k, v] = kv.split("=");
    if (k && v !== undefined) out[k.trim() as CostKind] = Number(v);
  }
  return out;
}
function declaredUses(f: Fn): Set<string> {
  const spec = annValue(f, "carat:uses:");
  return new Set((spec ?? "").split(",").map((s) => s.trim()).filter(Boolean));
}

type Measure = {
  cost: Record<CostKind, number>; uses: Set<string>; tier: Tier; bounded: boolean;
  sinks: Site[]; grants: Site[]; raw: Site[]; foreign: Site[]; derivation: Site[]; notes: string[]; banned: Site[];
};

class Program {
  fns = new Map<string, Fn>();
  modules: Module[] = [];
  memo = new Map<string, Measure>();
  constructor(mods: Module[]) {
    this.modules = mods;
    for (const m of mods) for (const f of m.fns) this.fns.set(f.key, f);
  }
  resolve(from: Fn, name: string): Fn | undefined {
    return this.fns.get(`${from.module}::${name}`) ?? this.fns.get(name);
  }
  fresh(): Measure {
    return {
      cost: { copy: 0, alloc: 0, rc: 0, guard: 0, dispatch: 0, sync: 0 }, uses: new Set(),
      tier: "sequential", bounded: true, sinks: [], grants: [], raw: [], foreign: [], derivation: [],
      notes: [], banned: [],
    };
  }
  datumOf(f: Fn): Measure {
    const m = this.fresh();
    const dc = declaredCost(f);
    const isCap = f.ann.some((a) => a.startsWith("carat:capability:"));
    for (const k of COST_KINDS) m.cost[k] = dc[k] ?? (isCap || k === "rc" ? 0 : INF);
    if (has(f, "carat:total") && dc.guard === undefined) m.cost.guard = 0;
    const cap = annValue(f, "carat:capability:");
    if (cap === "grant") m.grants.push({ kind: "grant", fn: f.name, detail: "grant" });
    else if (cap) m.uses.add(cap);
    for (const u of declaredUses(f)) m.uses.add(u);
    const lib = annValue(f, "carat:lib:");
    m.tier = (lib ?? annValue(f, "carat:concurrency:") ?? (isCap ? "sequential" : "tasks")) as Tier;
    m.bounded = has(f, "carat:stack:bounded") || boundary(f);
    for (const k of COST_KINDS)
      if (m.cost[k] > 0) m.derivation.push({ kind: k, fn: f.name, detail: `datum of ${f.name}: ${k}=${m.cost[k] === INF ? "unbounded" : m.cost[k]}` });
    return m;
  }
  merge(into: Measure, m: Measure) {
    for (const k of COST_KINDS) into.cost[k] += m.cost[k];
    for (const u of m.uses) into.uses.add(u);
    if (tierIx(m.tier) > tierIx(into.tier)) into.tier = m.tier;
    into.bounded &&= m.bounded;
    into.sinks.push(...m.sinks); into.grants.push(...m.grants); into.raw.push(...m.raw);
    into.foreign.push(...m.foreign); into.derivation.push(...m.derivation); into.notes.push(...m.notes);
    into.banned.push(...m.banned);
  }
  measure(f: Fn, stack: string[] = []): Measure {
    const hit = this.memo.get(f.key);
    if (hit) return hit;
    const m = this.fresh();
    const site = (kind: string, detail: string) => ({ kind, fn: f.name, detail });
    m.cost.guard += f.guards;
    if (f.guards) m.derivation.push(site("guard", `${f.guards} trap site(s) in ${f.name}`));
    m.cost.dispatch += f.indirect;
    if (f.indirect) m.derivation.push(site("dispatch", `${f.indirect} indirect call(s) in ${f.name}`));
    m.cost.copy += f.bulk;
    if (f.bulk) m.derivation.push(site("copy", `${f.bulk} variable-length memcpy in ${f.name}`));
    if (f.atomics) {
      m.cost.sync += f.atomics; m.tier = "atomic";
      m.derivation.push(site("sync", `${f.atomics} atomic op(s) in ${f.name}`));
    }
    if (f.asm) m.foreign.push(site("asm", `inline asm in ${f.name}`));
    if (f.dynStack) m.banned.push(site("stack", `a stack allocation of run-time size in ${f.name}; use an arena`));
    if (f.indirect) m.bounded = false;
    const refNames = f.refs.filter((r) => { const g = this.resolve(f, r); return g !== undefined || LIBC[r] !== undefined; });
    for (const c of [...f.calls, ...refNames]) {
      const callee = this.resolve(f, c);
      if (callee) {
        if (stack.includes(callee.key) || callee.key === f.key) {
          m.bounded = false;
          m.notes.push(`call cycle through ${callee.name}`);
          continue;
        }
        if (callee.module !== f.module || boundary(callee)) {
          this.merge(m, this.datumOf(callee));
        } else {
          this.merge(m, this.measure(callee, [...stack, f.key]));
        }
        continue;
      }
      if (c.startsWith("__builtin_") && !LIBC[c]) continue;
      const lib = LIBC[c];
      if (!lib) { m.foreign.push(site("foreign", `${c} has no datum (no entry in the libc types table)`)); for (const k of COST_KINDS) if (k !== "rc") m.cost[k] = INF; continue; }
      if (lib.alloc) { m.cost.alloc += lib.alloc; m.derivation.push(site("alloc", `${c}() in ${f.name}`)); }
      if (lib.sync) { m.cost.sync += lib.sync; m.derivation.push(site("sync", `${c}() in ${f.name}`)); }
      if (lib.dispatch) { m.cost.dispatch += lib.dispatch; m.bounded = false; m.derivation.push(site("dispatch", `${c}() in ${f.name}`)); }
      if (lib.tier && tierIx(lib.tier) > tierIx(m.tier)) m.tier = lib.tier;
      if (lib.sink) m.sinks.push(site(lib.sink, `${c}() in ${f.name}`));
      if (lib.trap) { m.cost.guard += 1; m.derivation.push(site("guard", `${c}() in ${f.name}`)); }
      if (lib.raw_thread) m.raw.push(site("thread", `${c}() in ${f.name}`));
      if (lib.banned && !(c === "__builtin_alloca" && f.dynStack > 0)) m.banned.push(site("banned", `${c}() in ${f.name}; use ${lib.banned}`));
    }
    if (stack.length === 0) this.memo.set(f.key, m);
    return m;
  }
}

// ---------------------------------------------------------------- diagnostics
type Diag = { code: string; severity: "error" | "note"; module: string; fn?: string; message: string; patch?: string };
const diags: Diag[] = [];
const err = (d: Omit<Diag, "severity">) => diags.push({ ...d, severity: "error" });
const note = (d: Omit<Diag, "severity">) => diags.push({ ...d, severity: "note" });
const fmtN = (n: number) => (n === INF ? "unbounded" : String(n));

function checkFn(p: Program, f: Fn) {
  if (f.internal && hasBoundaryAnn(f))
    err({ code: "CARAT-ALLOW-001", module: f.module, fn: f.name, message: `static function '${f.name}' cannot declare CARAT_LIB or CARAT_CAPABILITY: boundaries must live in the datum`, patch: `remove the boundary annotation, or declare a reviewed public boundary in the datum` });
  if (boundary(f)) return;
  const m = p.measure(f);
  const isMain = f.name === "main";
  const pub = !f.internal;
  if (pub && !isMain) {
    const prefix = f.module.startsWith("carat_") ? "carat_" : `${f.module}_`;
    if (!f.name.startsWith(prefix))
      err({ code: "CARAT-NAME-001", module: f.module, fn: f.name, message: `public function '${f.name}' does not start with '${prefix}'`, patch: `rename to ${prefix}${f.name} or make it static` });
  }
  const dc = declaredCost(f);
  for (const [k, v] of Object.entries(dc) as [CostKind, number][]) {
    const got = m.cost[k];
    if (got > v) {
      const why = m.derivation.filter((s) => s.kind === k).map((s) => s.detail);
      err({ code: "CARAT-COST-001", module: f.module, fn: f.name, message: `cost ceiling ${k}=${v} exceeded: measured ${fmtN(got)}${why.length ? ` (${why.join("; ")})` : ""}`, patch: got === INF ? `declare a ${k} ceiling in the callee's datum, or raise this one` : `raise to ${k}=${got} (a weakening: needs a signature) or remove the cost` });
    } else if (v > 0 && got < v) {
      note({ code: "CARAT-SLACK-001", module: f.module, fn: f.name, message: `cost ceiling ${k}=${v}, measured ${got}`, patch: `tighten to ${k}=${got}` });
    }
  }
  for (const s of m.sinks)
    err({ code: "CARAT-AUTH-001", module: f.module, fn: f.name, message: `ambient authority: ${s.detail} reaches the OS (${s.kind}) outside a capability`, patch: `take a carat_cap_${s.kind} parameter and call its capability function` });
  if (!isMain) for (const g of m.grants)
    err({ code: "CARAT-AUTH-003", module: f.module, fn: f.name, message: `${g.fn}() creates a capability; only main may grant`, patch: `take the capability as a parameter` });
  if (pub && !isMain) {
    const ceiling = declaredUses(f);
    const extra = [...m.uses].filter((u) => !ceiling.has(u));
    if (extra.length)
      err({ code: "CARAT-AUTH-002", module: f.module, fn: f.name, message: `uses [${[...m.uses].join(", ")}] exceeds the datum's ceiling uses [${[...ceiling].join(", ")}]`, patch: `CARAT_USES("${[...new Set([...ceiling, ...extra])].join(",")}") (a weakening: needs a signature)` });
    const slack = [...ceiling].filter((u) => !m.uses.has(u));
    if (slack.length) note({ code: "CARAT-SLACK-002", module: f.module, fn: f.name, message: `declared uses [${slack.join(", ")}] but never reaches them`, patch: `CARAT_USES("${[...ceiling].filter((u) => m.uses.has(u)).join(",")}")` });
  }
  for (const r of m.raw)
    err({ code: "CARAT-CONC-002", module: f.module, fn: f.name, message: `unstructured concurrency: ${r.detail}; a thread with no owner and no end`, patch: `use carat_scope_spawn inside a carat_scope` });
  if (pub && !isMain) {
    const declared = (annValue(f, "carat:concurrency:") ?? (has(f, "carat:observer") ? "sequential" : undefined)) as Tier | undefined;
    const ceiling = declared ?? "tasks";
    if (tierIx(m.tier) > tierIx(ceiling))
      err({ code: "CARAT-CONC-001", module: f.module, fn: f.name, message: `concurrency ceiling '${ceiling}'${declared ? "" : " (default)"} exceeded: measured '${m.tier}'`, patch: `CARAT_CONCURRENCY("${m.tier}") (a weakening: needs a signature)` });
    else if (tierIx(m.tier) < tierIx(ceiling))
      note({ code: "CARAT-SLACK-003", module: f.module, fn: f.name, message: `concurrency ceiling '${ceiling}'${declared ? "" : " (default)"}, measured '${m.tier}'`, patch: `CARAT_CONCURRENCY("${m.tier}")` });
  }
  if (has(f, "carat:stack:bounded") && !m.bounded)
    err({ code: "CARAT-STACK-001", module: f.module, fn: f.name, message: `stack: bounded, but ${m.notes.join("; ") || "an indirect call or a callee without a bounded stack"} is reachable`, patch: `remove the cycle or the indirect call` });
  if (has(f, "carat:parser") && !has(f, "carat:total"))
    err({ code: "CARAT-PARSE-001", module: f.module, fn: f.name, message: `a parser must be total`, patch: `add CARAT_TOTAL` });
  for (const s of [...new Map(m.banned.map((b) => [b.detail, b])).values()])
    err({ code: s.kind === "stack" ? "CARAT-BAN-002" : "CARAT-BAN-001", module: f.module, fn: f.name, message: `banned: ${s.detail}`, patch: s.detail.split("; use ")[1] ?? "" });
  for (const s of m.foreign)
    err({ code: "CARAT-FFI-001", module: f.module, fn: f.name, message: s.detail, patch: `add the function to the foreign datum table, or wrap it in a capability` });
}

// ---------------------------------------------------------------- the subset (allowlist)
const ALLOW_KINDS = new Set([
  "CompoundStmt", "DeclStmt", "IfStmt", "ForStmt", "WhileStmt", "DoStmt", "SwitchStmt", "CaseStmt",
  "DefaultStmt", "BreakStmt", "ContinueStmt", "ReturnStmt", "GotoStmt", "LabelStmt", "NullStmt", "AttributedStmt",
  "VarDecl", "ParmVarDecl", "FunctionDecl", "RecordDecl", "FieldDecl", "EnumDecl", "EnumConstantDecl",
  "TypedefDecl", "StaticAssertDecl", "IndirectFieldDecl",
  "DeclRefExpr", "IntegerLiteral", "CharacterLiteral", "FloatingLiteral", "StringLiteral", "CXXBoolLiteralExpr",
  "CXXNullPtrLiteralExpr", "ParenExpr", "UnaryOperator", "BinaryOperator", "CompoundAssignOperator",
  "ConditionalOperator", "CallExpr", "MemberExpr", "ArraySubscriptExpr", "ImplicitCastExpr", "CStyleCastExpr",
  "CompoundLiteralExpr", "InitListExpr", "DesignatedInitExpr", "ImplicitValueInitExpr", "UnaryExprOrTypeTraitExpr", "OffsetOfExpr",
  "ConstantExpr", "ExprWithCleanups", "MaterializeTemporaryExpr", "PredefinedExpr", "AtomicExpr", "RecoveryExpr",
  "AnnotateAttr", "WarnUnusedResultAttr", "FallThroughAttr", "UnusedAttr", "MaybeUnusedAttr", "AlignedAttr",
]);
const CAST_IMPLICIT = new Set([
  "LValueToRValue", "IntegralCast", "IntegralToBoolean", "PointerToBoolean", "FloatingToBoolean",
  "ArrayToPointerDecay", "FunctionToPointerDecay", "BuiltinFnToFnPtr", "NoOp", "NullToPointer",
  "IntegralToFloating", "FloatingCast", "FloatingToIntegral", "ToVoid", "AtomicToNonAtomic", "NonAtomicToAtomic",
]);
const CAST_EXPLICIT = new Set([
  "IntegralCast", "NoOp", "ToVoid", "IntegralToFloating", "FloatingCast", "FloatingToIntegral",
  "IntegralToBoolean", "NullToPointer",
]);
const VOIDP = /^(const\s+)?(volatile\s+)?void\s*\*\s*(const\s*|restrict\s*|volatile\s*)*$/;
const BYTEP = /^(const\s+)?(void|char|unsigned char|signed char|uint8_t|int8_t)\s*\*\s*(const\s*|restrict\s*|volatile\s*)*$/;
function castAllowed(c: CastFact): boolean {
  const to = c.to.written.trim(), from = c.from.written.trim();
  if (c.cast_kind === "BitCast") {
    if (c.expr_kind === "ImplicitCastExpr") return VOIDP.test(to) || VOIDP.test(from);
    return BYTEP.test(to) || VOIDP.test(from);
  }
  return c.expr_kind === "ImplicitCastExpr" ? CAST_IMPLICIT.has(c.cast_kind) : CAST_EXPLICIT.has(c.cast_kind);
}

// ---------------------------------------------------------------- facts-based rules
function checkFacts(p: Program, doc: FactsDoc) {
  const mod = doc.module;
  const projectFile = (f: string) => !!f && !f.startsWith("/");
  const isRuntimeFile = (f: string) => f.startsWith("include/") || f.startsWith("src/");
  const ownerOf = (t: string) => (t.startsWith("carat_") ? "carat" : t.split("_")[0]!);
  const moduleOwner = (m: string, f: string) => (isRuntimeFile(f) ? "carat" : m);

  // Strict compilation diagnostics (CARAT-CC-001)
  for (const d of doc.diagnostics) {
    if (d.severity === "error" || d.severity === "warning") {
      const flag = d.flag ? ` [${d.flag}]` : "";
      err({ code: "CARAT-CC-001", module: mod, message: `${d.file}:${d.line}: ${d.severity}: ${d.message}${flag}` });
    }
  }

  // Transitive private type graph from facts.records
  type PrivOrigin = { owner: string; origin: string };
  const directPrivate = new Map<string, PrivOrigin>();
  const containsPrivate = new Map<string, PrivOrigin[]>();
  const recById = new Map<string, RecordFact>();
  const fieldOwner = new Map<string, { typeName: string; owner: string }>();

  const addPriv = (mp: Map<string, PrivOrigin[]>, k: string, items: PrivOrigin[]): boolean => {
    const cur = mp.get(k) ?? [];
    let changed = false;
    for (const it of items) if (!cur.some((x) => x.owner === it.owner && x.origin === it.origin)) { cur.push(it); changed = true; }
    if (cur.length) mp.set(k, cur);
    return changed;
  };
  const wordsOf = (s: string) => s.replace(/[^\w]+/g, " ").split(" ").filter(Boolean);

  for (const r of doc.records) {
    recById.set(r.id, r);
    const names = [r.name, ...(r.typedef_names ?? [])].filter((x): x is string => !!x);
    const declOwner = r.decl_file ? moduleOwner(moduleName(r.decl_file), r.decl_file) : "";
    const primary = names.find((n) => ownerOf(n) === declOwner) ?? names[0];
    if (primary) {
      const own = ownerOf(primary);
      fieldOwner.set(r.id, { typeName: primary, owner: own });
      if (projectFile(r.decl_file) && r.fields.some((f) => f.is_private)) {
        for (const nm of names) {
          directPrivate.set(nm, { owner: own, origin: primary });
          addPriv(containsPrivate, nm, [{ owner: own, origin: primary }]);
        }
        addPriv(containsPrivate, r.id, [{ owner: own, origin: primary }]);
      }
    }
  }
  let dirty = true;
  while (dirty) {
    dirty = false;
    for (const r of doc.records) {
      const found: PrivOrigin[] = [];
      for (const f of r.fields) {
        if (f.type.record_id && containsPrivate.has(f.type.record_id)) found.push(...containsPrivate.get(f.type.record_id)!);
        for (const w of [...wordsOf(f.type.written), ...wordsOf(f.type.canonical)])
          if (containsPrivate.has(w)) found.push(...containsPrivate.get(w)!);
      }
      if (found.length) {
        if (addPriv(containsPrivate, r.id, found)) dirty = true;
        for (const nm of [r.name, ...(r.typedef_names ?? [])].filter((x): x is string => !!x))
          if (addPriv(containsPrivate, nm, found)) dirty = true;
      }
    }
  }

  const foreignPrivate = (t: TypeRef | undefined, here: string, hereFile: string, directOnly = false): PrivOrigin | undefined => {
    if (!t) return undefined;
    const myOwner = moduleOwner(here, hereFile);
    if (!directOnly && t.record_id && containsPrivate.has(t.record_id)) {
      for (const p0 of containsPrivate.get(t.record_id)!) if (p0.owner !== myOwner) return p0;
    }
    for (const w of [...wordsOf(t.written), ...wordsOf(t.canonical)]) {
      if (directOnly) {
        const dp = directPrivate.get(w);
        if (dp && dp.owner !== myOwner) return dp;
      } else {
        for (const p0 of containsPrivate.get(w) ?? []) if (p0.owner !== myOwner) return p0;
      }
    }
    return undefined;
  };
  const isPtr = (t: TypeRef) => !!t.is_pointer || /\*\s*(const\s*|restrict\s*|volatile\s*)*$/.test(t.written.trim()) || /\(\s*\*/.test(t.written);

  // CARAT-LINK-002 (prototypes of another module's functions in .c or .h)
  for (const d of doc.declarations) {
    if (!projectFile(d.file) || isRuntimeFile(d.file) || d.linkage === "internal" || d.name === "main") continue;
    if (ownerOf(d.name) !== moduleOwner(moduleName(d.file), d.file)) {
      err({ code: "CARAT-LINK-002", module: mod, fn: d.name, message: `${d.file} declares its own prototype of ${d.name}; C links by name, so a different signature here forges the call`, patch: `include ${ownerOf(d.name)}'s datum instead` });
    }
    if (d.file.endsWith(".h") && /\blong\b/.test(d.return_type.written) && !/\blong long\b/.test(d.return_type.written))
      note({ code: "CARAT-I-002", module: mod, fn: d.name, message: `'long' in the datum ${d.file}: 64 bits on LP64, 32 on Windows (LLP64)`, patch: `int64_t, uint64_t or size_t` });
    for (const pt of d.params) {
      if (d.file.endsWith(".h") && /\blong\b/.test(pt.written) && !/\blong long\b/.test(pt.written))
        note({ code: "CARAT-I-002", module: mod, fn: d.name, message: `'long' in the datum ${d.file}: 64 bits on LP64, 32 on Windows (LLP64)`, patch: `int64_t, uint64_t or size_t` });
    }
  }

  // Function bodies
  const BYTEISH = /^(void|char|unsigned char|signed char|uint8_t|int8_t)$/;
  const pointee = (qt: string) => qt.replace(/\s*\*\s*(const\s*)?$/, "").replace(/\b(const|volatile)\b/g, "").replace(/\s+/g, " ").trim();
  const fnMap = new Map(doc.functions.map((f) => [f.name, f]));

  for (const b of doc.bodies) {
    if (!projectFile(b.file) || b.file.startsWith("include/")) continue;
    const here = moduleName(b.file);
    const fobj = p.resolve({ module: mod } as Fn, b.fn);
    const isBoundary = !!(fobj && boundary(fobj));
    const fnFact = fnMap.get(b.fn);

    // Subset node kinds
    if (!isBoundary) {
      for (const nk of b.node_kinds) {
        if (nk.kind && !/Type$/.test(nk.kind) && !ALLOW_KINDS.has(nk.kind))
          err({ code: "CARAT-ALLOW-001", module: mod, fn: b.fn, message: `${nk.kind} in ${b.fn} is outside the Carat subset`, patch: `rewrite it with allowed constructs, or move it into a CARAT_LIB function (a reviewed boundary)` });
      }
    }

    // Casts: PRIV-003, PRIV-004, ALLOW-002, ALIAS-001, I-001
    for (const c of b.casts) {
      if (c.expr_kind !== "ImplicitCastExpr") {
        const t = (isPtr(c.to) && foreignPrivate(c.to, here, b.file)) || (isPtr(c.from) && foreignPrivate(c.from, here, b.file));
        if (t) err({ code: "CARAT-PRIV-003", module: mod, fn: b.fn, message: `a cast in ${b.fn} converts a pointer to ${t.origin}, forging or laundering it`, patch: `no casts through ${t.owner}'s private types` });
      }
      if (c.expr_kind === "ImplicitCastExpr" && VOIDP.test(c.to.written.trim())) {
        const t = isPtr(c.from) && foreignPrivate(c.from, here, b.file);
        if (t) err({ code: "CARAT-PRIV-004", module: mod, fn: b.fn, message: `a pointer to ${t.origin} is erased to void* in ${b.fn}`, patch: `pass it only to ${t.owner}'s functions` });
      }
      if (c.expr_kind === "ImplicitCastExpr" && VOIDP.test(c.from.written.trim())) {
        const t = isPtr(c.to) && foreignPrivate(c.to, here, b.file);
        if (t) err({ code: "CARAT-PRIV-004", module: mod, fn: b.fn, message: `a void* becomes a pointer to ${t.origin} in ${b.fn} (C converts it silently)`, patch: `obtain a ${t.origin} only from ${t.owner}` });
      }
      if (!isBoundary && !castAllowed(c)) {
        err({ code: "CARAT-ALLOW-002", module: mod, fn: b.fn, message: `${c.expr_kind === "ImplicitCastExpr" ? "an implicit" : "a"} ${c.cast_kind} cast from '${c.from.written}' to '${c.to.written}' in ${b.fn} is outside the Carat subset`, patch: c.cast_kind === "PointerToIntegral" || c.cast_kind === "IntegralToPointer" ? `keep pointers as pointers; carry an index or a size_t offset instead` : `memcpy into a value of the target type, or convert through the owning module's API` });
      }
      if (c.expr_kind === "CStyleCastExpr") {
        const to = c.to.written, from = c.from.written;
        if (isPtr(c.to) && isPtr(c.from) && !/\(\*/.test(to + from)) {
          const pt = pointee(to), pf = pointee(from);
          if (pt !== pf && !BYTEISH.test(pt) && pf !== "void")
            err({ code: "CARAT-ALIAS-001", module: mod, fn: b.fn, message: `a cast in ${b.fn} reads a ${pf} through a ${pt} pointer (strict-aliasing UB)`, patch: `memcpy into a ${pt} value instead` });
        }
        if (/^void \*$/.test(to.trim()) && c.from_is_zero_literal)
          note({ code: "CARAT-I-001", module: mod, fn: b.fn, message: `NULL in ${b.fn}: the C23 floor spells it nullptr`, patch: `nullptr` });
      }
    }
    for (const _nu of b.null_macro_uses) {
      note({ code: "CARAT-I-001", module: mod, fn: b.fn, message: `NULL in ${b.fn}: the C23 floor spells it nullptr`, patch: `nullptr` });
    }

    // Member accesses: PRIV-001, LABEL-001
    for (const ma of b.member_accesses) {
      const fi = fieldOwner.get(ma.record_id);
      const baseT = fi?.typeName ?? ma.record_name ?? ma.base_type.written.replace(/\b(const|volatile|restrict|struct)\b|\*/g, "").trim();
      const owner = fi?.owner ?? ownerOf(baseT);
      if (baseT === "carat_untrusted_bytes") {
        if (!(fobj && has(fobj, "carat:parser")) && !b.file.endsWith("carat.h"))
          err({ code: "CARAT-LABEL-001", module: mod, fn: b.fn, message: `'${ma.field}' of an Untrusted value read in ${b.fn}, which is not a parser`, patch: `move the read into a CARAT_PARSER function and pass its result` });
      } else if (owner && moduleOwner(here, b.file) !== owner) {
        err({ code: "CARAT-PRIV-001", module: mod, fn: b.fn, message: `private field '${ma.field}' of ${baseT} read in ${b.fn} (module ${here}); it belongs to ${owner}`, patch: `call ${owner}'s observer instead` });
      }
    }

    // Inits & local vars: PRIV-002, CONC-003
    for (const in_ of b.inits) {
      const t = foreignPrivate(in_.type, here, b.file, in_.kind === "InitListExpr");
      if (t && !isPtr(in_.type)) {
        const msg = in_.kind === "ImplicitValueInitExpr"
          ? `a ${t.origin} is zero-initialized implicitly in ${b.fn}; only ${t.owner} may construct it`
          : `a ${t.origin} is built by an initializer in ${b.fn}; only ${t.owner} may construct it`;
        err({ code: "CARAT-PRIV-002", module: mod, fn: b.fn, message: msg, patch: `obtain it from ${t.owner}'s constructor or grant` });
      }
    }
    for (const lv of b.local_vars) {
      if (lv.type.is_volatile && !/sig_atomic_t/.test(lv.type.written))
        err({ code: "CARAT-CONC-003", module: mod, fn: b.fn, message: `'${lv.name}' is volatile: volatile is neither atomic nor ordered, so it does not synchronize threads`, patch: `_Atomic, a carat_scope join, or a lock` });
      if (lv.storage === "static") {
        const t = foreignPrivate(lv.type, here, b.file);
        if (t && !isPtr(lv.type))
          err({ code: "CARAT-PRIV-002", module: mod, fn: b.fn, message: `static/file-scope variable '${lv.name}' constructs ${t.origin} without its constructor; only ${t.owner} may construct it`, patch: `obtain it from ${t.owner}'s constructor or grant at run time` });
      }
    }

    // Call-site C-POIRE checks: MEM-001, MEM-002, O-001
    if (fnFact) {
      for (const cs of fnFact.calls) {
        if (cs.realloc_self_assign)
          err({ code: "CARAT-MEM-001", module: mod, fn: b.fn, message: `p = realloc(p, n) in ${b.fn}: when realloc fails it returns null and the block leaks`, patch: `void *tmp = realloc(p, n); if (!tmp) return error; p = tmp;` });
        if (cs.size_arg_has_nonconst_mul)
          err({ code: "CARAT-MEM-002", module: mod, fn: b.fn, message: `${cs.callee}() in ${b.fn} computes its size with an unchecked multiplication`, patch: `size_t bytes; if (ckd_mul(&bytes, count, sizeof *p)) return error; then ${cs.callee}(…bytes)` });
        if ((cs.callee === "strlen" || cs.callee === "strcat") && cs.in_loop)
          note({ code: "CARAT-O-001", module: mod, fn: b.fn, message: `${cs.callee}() inside a loop in ${b.fn}: each pass rescans the string (quadratic)`, patch: `compute the length once, or carry a str8` });
      }
    }
  }

  // Record-level C-POIRE checks (volatile fields, union overlays, LP64 long in datum)
  for (const r of doc.records) {
    if (!projectFile(r.decl_file) || r.decl_file.startsWith("include/")) continue;
    const here = moduleName(r.decl_file);
    for (const f of r.fields) {
      if (f.type.is_volatile && !/sig_atomic_t/.test(f.type.written))
        err({ code: "CARAT-CONC-003", module: mod, fn: f.name, message: `'${f.name}' is volatile: volatile is neither atomic nor ordered, so it does not synchronize threads`, patch: `_Atomic, a carat_scope join, or a lock` });
      if (r.decl_file.endsWith(".h") && /\blong\b/.test(f.type.written) && !/\blong long\b/.test(f.type.written))
        note({ code: "CARAT-I-002", module: mod, fn: f.name, message: `'long' in the datum ${r.decl_file}: 64 bits on LP64, 32 on Windows (LLP64)`, patch: `int64_t, uint64_t or size_t` });
      if (r.tag === "union") {
        const t = foreignPrivate(f.type, here, r.decl_file);
        const scope = r.enclosing_fn ?? "(file scope)";
        if (t) err({ code: "CARAT-PRIV-005", module: mod, fn: r.enclosing_fn ?? undefined, message: `a union in ${scope} overlays ${t.origin}, which reads its private fields as another type`, patch: `no unions over ${t.owner}'s private types` });
      }
    }
  }

  // File-scope globals (PRIV-002, ALLOW-002, CONC-003)
  for (const g of doc.globals) {
    if (!projectFile(g.file) || g.file.startsWith("include/")) continue;
    const here = moduleName(g.file);
    if (g.type.is_volatile && !/sig_atomic_t/.test(g.type.written))
      err({ code: "CARAT-CONC-003", module: mod, fn: g.name, message: `'${g.name}' is volatile: volatile is neither atomic nor ordered, so it does not synchronize threads`, patch: `_Atomic, a carat_scope join, or a lock` });
    const pt = foreignPrivate(g.type, here, g.file);
    if (pt && !isPtr(g.type))
      err({ code: "CARAT-PRIV-002", module: mod, fn: g.name, message: `static/file-scope variable '${g.name}' constructs ${pt.origin} without its constructor; only ${pt.owner} may construct it`, patch: `obtain it from ${pt.owner}'s constructor or grant at run time` });
    for (const in_ of g.inits) {
      const t = foreignPrivate(in_.type, here, g.file, in_.kind === "InitListExpr");
      if (t && !isPtr(in_.type))
        err({ code: "CARAT-PRIV-002", module: mod, message: `a ${t.origin} is built by an initializer in (file scope); only ${t.owner} may construct it`, patch: `obtain it from ${t.owner}'s constructor or grant` });
    }
    for (const c of g.casts) {
      if (c.expr_kind !== "ImplicitCastExpr") {
        const t = (isPtr(c.to) && foreignPrivate(c.to, here, g.file)) || (isPtr(c.from) && foreignPrivate(c.from, here, g.file));
        if (t) err({ code: "CARAT-PRIV-003", module: mod, message: `a cast in (file scope) converts a pointer to ${t.origin}, forging or laundering it`, patch: `no casts through ${t.owner}'s private types` });
      }
      if (!castAllowed(c))
        err({ code: "CARAT-ALLOW-002", module: mod, message: `${c.expr_kind === "ImplicitCastExpr" ? "an implicit" : "a"} ${c.cast_kind} cast from '${c.from.written}' to '${c.to.written}' in (file scope) is outside the Carat subset`, patch: `memcpy into a value of the target type, or convert through the owning module's API` });
    }
  }

  // Preprocessor & macro rules (CARAT-HDR-001..004, CARAT-MACRO-001)
  const cIncludes = doc.preprocessor.includes.filter((x) => x.file === doc.file);
  const firstIncLine = cIncludes.length ? Math.min(...cIncludes.map((x) => x.line)) : Infinity;
  for (const ftm of doc.preprocessor.feature_test_macros) {
    if (ftm.file === doc.file && ftm.line > firstIncLine)
      err({ code: "CARAT-HDR-002", module: mod, message: `${ftm.file}:${ftm.line} defines a feature-test macro after an #include, where it has no effect`, patch: `move it above the first #include` });
  }
  if (doc.header && !doc.header.startsWith("include/")) {
    if (!doc.preprocessor.include_guard)
      err({ code: "CARAT-HDR-001", module: mod, message: `${doc.header} has no include guard`, patch: `#ifndef ${mod.toUpperCase()}_H / #define ${mod.toUpperCase()}_H … #endif` });
    if (doc.preprocessor.header_conditionals > 0)
      err({ code: "CARAT-HDR-003", module: mod, message: `${doc.header} compiles conditionally (${doc.preprocessor.header_conditionals} #if): a datum must mean one thing under every flag`, patch: `move the variation into the habit` });
  }
  for (const m of doc.macros) {
    if (!m.is_function_like) continue;
    const body = m.body.trim();
    const plain = body.replace(/\.\w+\s*=(?!=)/g, "");
    if (m.file.endsWith(".h") && !m.file.startsWith("include/")) {
      const why = /;/.test(body) ? "a statement"
        : /\b(if|else|for|while|do|switch|case|goto|return)\b/.test(body) ? "control flow"
        : /##|(^|[^#])#(?!#)\s*\w/.test(body) ? "token pasting or stringizing"
        : /(^|[^=!<>])=(?!=)|\+\+|--|[-+*/%&|^]=|<<=|>>=/.test(plain) ? "an assignment"
        : !/\w\s*\(|\)\s*\{/.test(body) ? "neither a call nor a compound literal" : undefined;
      if (why) err({ code: "CARAT-HDR-004", module: mod, fn: m.name, message: `datum macro ${m.name} expands to ${why}: a datum macro may only expand to a call or a compound literal`, patch: `make it a static inline function in the datum, or move it into the habit` });
    }
    if (/;/.test(body) && !/^do\s*\{[\s\S]*\}\s*while\s*\(\s*0\s*\)$/.test(body))
      err({ code: "CARAT-MACRO-001", module: mod, fn: m.name, message: `statement macro ${m.name} is not wrapped in do { … } while (0): an unbraced if detaches its tail`, patch: `#define ${m.name}(${m.params.join(",")}) do { ${body.replace(/;\s*$/, "")}; } while (0)  (or a static inline function)` });
    else if (!/;/.test(body) && body && !(body.startsWith("(") && body.endsWith(")")))
      err({ code: "CARAT-MACRO-001", module: mod, fn: m.name, message: `expression macro ${m.name} is not parenthesized as a whole: precedence leaks out`, patch: `#define ${m.name}(${m.params.join(",")}) (${body})  (or a static inline function)` });
    for (const prm of m.params) {
      for (const occ of body.matchAll(new RegExp(`\\b${prm}\\b`, "g"))) {
        const before = body.slice(0, occ.index).trimEnd(), after = body.slice(occ.index! + prm.length).trimStart();
        const prev = before.at(-1) ?? "", next = after[0] ?? "";
        if (prev === "#" || before.endsWith("##") || after.startsWith("##")) continue;
        if ("(,".includes(prev) && "),".includes(next)) continue;
        if (prev === "(" && next === "*") continue;
        err({ code: "CARAT-MACRO-001", module: mod, fn: m.name, message: `parameter '${prm}' of macro ${m.name} is used without parentheses`, patch: `write (${prm})` });
        break;
      }
    }
  }
}

// ---------------------------------------------------------------- evidence floors
const GRADES = ["refuted", "assumed", "checked", "proven"];
function enforceFloors(p: Program) {
  const ledgerPath = "evidence/ledger.json";
  const ledger: any[] = existsSync(ledgerPath) ? JSON.parse(readFileSync(ledgerPath, "utf8")) : [];
  for (const m of p.modules) {
    if (!m.header || !m.facts.claims.evidence_floor) continue;
    const dh = m.facts.datum.hash;
    const hh = m.facts.habit_hash;
    const claims = claimsOf(m);
    for (const kv of m.facts.claims.evidence_floor.split(",")) {
      const [kind, floor] = kv.split("=").map((s) => s.trim());
      for (const c of claims.filter((x) => x.kind === kind)) {
        const e = ledger.find((x) => x.module === m.name && x.claim === c.name);
        let grade = e?.grade ?? "assumed";
        if (e && (e.datum !== dh || e.habit !== hh)) grade = "assumed";
        if (GRADES.indexOf(grade) < GRADES.indexOf(floor!))
          err({ code: "CARAT-EVID-001", module: m.name, fn: c.name, message: `evidence floor ${kind}: ${floor}, but '${c.name}' grades ${grade}${e && grade === "assumed" ? " (stale: the datum or habit changed since it was proven)" : ""}`, patch: `run: bun tools/carat.ts prove ${m.name}` });
      }
    }
  }
}

// ---------------------------------------------------------------- prove & spec (from facts + cbmc --json-ui)
type Claim = { kind: "law" | "invariant" | "total"; name: string; status?: string };
type Param = { name: string; type: string };
type Gen = { name: string; params: Param[] };
type Ctx = { mod: string; invName?: string; gen?: Gen; bound?: number; owned: "gen" | "fresh"; slices: Map<string, [string, string]>; structs: Map<string, { type: string; name: string; arr?: string }[]> };
type Arg = { decl: string; use: string; post?: string };

function claimsOf(m: Module): Claim[] {
  const out: Claim[] = [];
  for (const l of m.facts.claims.laws) out.push({ kind: "law", name: l.name, status: l.status });
  for (const inv of m.facts.claims.invariants) {
    out.push({ kind: "invariant", name: `${inv}:establish` });
    out.push({ kind: "invariant", name: `${inv}:preserve` });
  }
  for (const t of m.facts.claims.totals) out.push({ kind: "total", name: t });
  return out;
}

function fnParamsFromFacts(facts: FactsDoc, fname: string): Param[] {
  const f = facts.functions.find((x) => x.name === fname);
  if (!f) return [];
  return f.params.map((p) => ({
    name: p.name,
    type: p.array_len ? `${p.type.written.replace(/\*$/, "").trim()}[${p.array_len}]` : p.type.written,
  }));
}

function fnRetFromFacts(facts: FactsDoc, fname: string): string {
  return facts.functions.find((x) => x.name === fname)?.return_type.written ?? "void";
}

function slicesFromFacts(factsList: FactsDoc[]): Map<string, [string, string]> {
  const out = new Map<string, [string, string]>();
  for (const doc of factsList) {
    for (const r of doc.records) {
      if (r.fields.length !== 2) continue;
      const f0 = r.fields[0]!, f1 = r.fields[1]!;
      if (/^const\s+uint8_t\s*\*$/.test(f0.type.written.trim()) && f1.type.written.trim() === "size_t") {
        for (const nm of [r.name, ...(r.typedef_names ?? [])].filter((x): x is string => !!x))
          out.set(nm, [f0.name, f1.name]);
      }
    }
  }
  return out;
}

function structsFromFacts(factsList: FactsDoc[]) {
  const out = new Map<string, { type: string; name: string; arr?: string }[]>();
  for (const doc of factsList) {
    for (const r of doc.records) {
      if (r.tag !== "struct") continue;
      const fs = r.fields.map((f) => ({ type: f.type.written, name: f.name, arr: f.array_len ?? undefined }));
      for (const nm of [r.name, ...(r.typedef_names ?? [])].filter((x): x is string => !!x))
        out.set(nm, fs);
    }
  }
  return out;
}

const owns = (mod: string, T: string) => T === mod || T.startsWith(`${mod}_`);
let fresh = 0;
const BYTE_PTR = /^(uint8_t|void|char|unsigned char)\s*\*$/;
const lenAssume = (n: string, ctx: Ctx) => `__CPROVER_assume(${n} <= ((size_t)1 << 40)${ctx.bound ? ` && ${n} <= ${ctx.bound}` : ""});`;

function genArgs(ps: Param[], ctx: Ctx): Arg[] {
  const out: Arg[] = [];
  for (let i = 0; i < ps.length; i++) {
    const t = ps[i]!, nx = ps[i + 1];
    const base = t.type.replace(/\bconst\b/g, "").replace(/\s+/g, " ").trim();
    if (BYTE_PTR.test(base) && nx && nx.type.replace(/\bconst\b/g, "").trim() === "size_t") {
      const v = `g${fresh++}`;
      out.push({ decl: `size_t ${v}_n; ${lenAssume(`${v}_n`, ctx)} uint8_t *${v}_p = malloc(${v}_n); __CPROVER_assume(${v}_p != 0);`, use: `${v}_p` });
      out.push({ decl: "", use: `${v}_n` });
      i++;
      continue;
    }
    out.push(genArg(ctx, t));
  }
  return out;
}

function genArg(ctx: Ctx, t: Param): Arg {
  const v = `g${fresh++}`;
  const base = t.type.replace(/\bconst\b/g, "").replace(/\s+/g, " ").trim();
  const arr = base.match(/^(.*)\[(\w+)\]$/);
  if (arr) return { decl: `${arr[1]!.trim()} ${v}[${arr[2]}];`, use: v };
  const sl = ctx.slices.get(base);
  if (sl && base !== "carat_untrusted_bytes")
    return { decl: `size_t ${v}_n; ${lenAssume(`${v}_n`, ctx)} uint8_t *${v}_p = malloc(${v}_n); __CPROVER_assume(${v}_p != 0); ${base} ${v} = {.${sl[0]} = ${v}_p, .${sl[1]} = ${v}_n};`, use: v };
  if (base === "carat_untrusted_bytes")
    return { decl: `size_t ${v}_n; ${lenAssume(`${v}_n`, ctx)} uint8_t *${v}_p = malloc(${v}_n); __CPROVER_assume(${v}_p != 0); carat_untrusted_bytes ${v} = carat_untrusted(${v}_p, ${v}_n);`, use: v };
  const isPtr = base.endsWith("*");
  const T = isPtr ? base.slice(0, -1).trim() : base;
  if (owns(ctx.mod, T)) {
    const mutable = isPtr && !/\bconst\b/.test(t.type);
    const use = isPtr ? `&${v}` : v;
    if (ctx.owned === "fresh") return { decl: `${T} ${v};`, use, post: mutable ? v : undefined };
    if (ctx.gen) {
      const ga = genArgs(ctx.gen.params.slice(1), { ...ctx, gen: undefined, owned: "gen" });
      return { decl: `${T} ${v}; ${ga.map((a) => a.decl).join(" ")} ${ctx.gen.name}(&${v}${ga.map((a) => `, ${a.use}`).join("")});`, use, post: mutable ? v : undefined };
    }
    const inv = ctx.invName ? ` __CPROVER_assume(${ctx.invName}(&${v}));` : "";
    return { decl: `${T} ${v};${inv}`, use, post: mutable ? v : undefined };
  }
  if (isPtr) return { decl: `${T} ${v};${T === "carat_instant" ? ` __CPROVER_assume(carat_instant_valid(${v}));` : ""}`, use: `&${v}` };
  const valid = base === "carat_instant" ? ` __CPROVER_assume(carat_instant_valid(${v}));` : "";
  return { decl: `${base} ${v};${valid}`, use: v };
}

function driverBody(m: Module, c: Claim, ctx: Ctx): string {
  if (c.kind === "law") {
    const ps = genArgs(fnParamsFromFacts(m.facts, c.name), ctx);
    return `${ps.map((x) => x.decl).join("\n  ")}\n  __CPROVER_assert(${c.name}(${ps.map((x) => x.use).join(", ")}), "${c.name}");`;
  }
  if (c.kind === "total") {
    const ps = genArgs(fnParamsFromFacts(m.facts, c.name), ctx);
    return `${ps.map((x) => x.decl).join("\n  ")}\n  (void)${c.name}(${ps.map((x) => x.use).join(", ")});`;
  }
  const establish = c.name.endsWith(":establish");
  const isCtor = (f: Fn) => /_(new|init)$/.test(f.name);
  const list = m.fns.filter((f) => !f.internal && (establish ? isCtor(f)
    : !isCtor(f) && fnParamsFromFacts(m.facts, f.name).some((t) => t.type.endsWith("*") && !/\bconst\b/.test(t.type) && owns(m.name, t.type.slice(0, -1).trim()))));
  const parts = list.map((f) => {
    const args = genArgs(fnParamsFromFacts(m.facts, f.name), { ...ctx, owned: establish ? "fresh" : "gen" });
    const call = `${f.name}(${args.map((a) => a.use).join(", ")})`;
    const posts = args.filter((a) => a.post).map((a) => `${ctx.invName}(&${a.post})`).join(" && ");
    const ret = fnRetFromFacts(m.facts, f.name);
    const guardOk = establish && ret !== "void" ? `if (${call} == 0)` : `(void)${call};`;
    return `{ ${args.map((a) => a.decl).join(" ")}\n    ${guardOk} __CPROVER_assert(${posts || "1"}, "${ctx.invName} after ${f.name}"); }`;
  });
  return parts.join("\n  ") || `/* VACUOUS */`;
}

// Parse CBMC --json-ui array output (zero regexes over CBMC text)
function parseCbmcJson(out: string) {
  let items: any[] = [];
  try { items = JSON.parse(out); } catch { return { parsed: false, reached: false, failed: [] as string[], hasUnknown: false, noBody: [] as string[], hasResults: false }; }
  const results = items.filter((x) => Array.isArray(x.result)).flatMap((x) => x.result);
  const failedProps = results.filter((r) => r.status === "FAILURE");
  const reached = failedProps.some((r) => r.description === "carat_reach");
  const failed = failedProps
    .filter((r) => r.description !== "carat_reach")
    .map((r) => `${r.property}: line ${r.sourceLocation?.line ?? "?"} ${r.description}`);
  const hasUnknown = results.some((r) => r.status === "UNKNOWN");
  const noBody: string[] = [];
  for (const x of items) {
    if (typeof x.messageText === "string" && x.messageText.includes("no body for")) {
      const words = x.messageText.trim().split(/\s+/);
      const last = words[words.length - 1]?.replace(/['"]/g, "");
      if (last && !noBody.includes(last)) noBody.push(last);
    }
  }
  return { parsed: true, reached, failed, hasUnknown, noBody, hasResults: results.length > 0 };
}

const PROVE_TIMEOUT = 300_000;
function cbmc(hf: string, m: Module, unwind = 300) {
  const t0 = performance.now();
  const r = run(["cbmc", hf, m.file, ...INC, "--function", "carat_harness", "--bounds-check", "--pointer-check",
    "--signed-overflow-check", "--unsigned-overflow-check", "--undefined-shift-check", "--div-by-zero-check",
    "--conversion-check", "--unwind", String(unwind), "--unwinding-assertions", "--no-standard-checks", "--object-bits", "16", "--sat-solver", "cadical", "--json-ui", "--c23"], { allowFail: true, timeout: PROVE_TIMEOUT });
  const timedOut = r.killed || performance.now() - t0 >= PROVE_TIMEOUT - 500;
  const parsed = parseCbmcJson(r.out);
  return { r, secs: (performance.now() - t0) / 1000, reached: parsed.reached, failed: parsed.failed, hasUnknown: parsed.hasUnknown, hasResults: parsed.hasResults, timedOut, unwindOnly: !timedOut && parsed.failed.length > 0 && parsed.failed.every((x) => x.includes("unwind")) };
}

function prove(p: Program, allFacts: FactsDoc[], only: string[], staleOnly = false) {
  mkdirSync("build/prove", { recursive: true });
  mkdirSync("evidence", { recursive: true });
  const ledgerPath = "evidence/ledger.json";
  let ledger: any[] = existsSync(ledgerPath) ? JSON.parse(readFileSync(ledgerPath, "utf8")) : [];
  const slices = slicesFromFacts(allFacts);
  const structs = structsFromFacts(allFacts);
  for (const m of p.modules) {
    if (!m.header || (only.length && !only.includes(m.name))) continue;
    const claims = claimsOf(m);
    if (!claims.length) continue;
    const invName = m.facts.claims.invariants[0];
    const dh = m.facts.datum.hash;
    const hh = m.facts.habit_hash;
    const g0 = m.facts.claims.generators[0];
    const gen = g0 ? { name: g0.name, params: fnParamsFromFacts(m.facts, g0.name) } : undefined;
    for (const c of claims) {
      if (staleOnly) {
        const old = ledger.find((x) => x.module === m.name && x.claim === c.name);
        if (old && old.datum === dh && old.habit === hh) continue;
      }
      const write = (ctx: Ctx, tag: string) => {
        fresh = 0;
        const body = driverBody(m, c, ctx);
        const hf = `build/prove/${m.name}__${c.name.replace(/:/g, "_")}${tag}.c`;
        writeFileSync(hf, `#include <stdint.h>\n#include <stdlib.h>\n#include "${basename(m.header!)}"\nvoid carat_harness(void) {\n  ${body}\n  __CPROVER_assert(0, "carat_reach");\n}\n`);
        return { hf, vacuous: body.includes("/* VACUOUS */") };
      };
      const ctx: Ctx = { mod: m.name, invName, gen, owned: "gen", slices, structs };
      const d = write(ctx, "");
      let res = cbmc(d.hf, m);
      let grade = res.timedOut ? "assumed" : res.reached && !res.failed.length && !d.vacuous && !res.hasUnknown ? "proven" : res.failed.length ? "refuted" : "assumed";
      let route = `cbmc 6.11 (bit-precise, cadical, loops fully unwound, objects <= 1 TiB${gen ? `, states from ${gen.name}` : ""})`;
      let secs = res.secs;
      for (const bound of [64, 16]) {
        if (!(res.unwindOnly || res.timedOut)) break;
        const why = res.timedOut ? "the larger proof timed out" : "a loop without an invariant";
        const b = write({ ...ctx, bound }, `__bounded${bound}`);
        const rb = cbmc(b.hf, m, bound + (bound === 16 ? 4 : 6));
        secs += rb.secs;
        if (rb.reached && !rb.failed.length && !rb.timedOut) { grade = "checked"; route += `; bounded to lengths <= ${bound}, loops <= ${bound + (bound === 16 ? 4 : 6)} (${why})`; res = rb; break; }
        if (rb.failed.length && !rb.timedOut) { grade = rb.unwindOnly ? grade : "refuted"; res = rb; if (!rb.unwindOnly) break; }
        else { grade = "assumed"; res = rb; }
      }
      const failed = res.failed.slice(0, 4);
      const unreachable = !res.reached && !res.failed.length && res.hasResults;
      const entry = { module: m.name, claim: c.name, kind: c.kind, status: c.status, grade, route, seconds: Number(secs.toFixed(2)), datum: dh, habit: hh, failures: failed,
        error: grade === "proven" || grade === "checked" || failed.length ? undefined : res.timedOut ? `timed out after ${PROVE_TIMEOUT / 1000}s, also with lengths <= 64 and <= 16` : d.vacuous ? "no function to check this claim against (vacuous)" : unreachable ? "the driver's end is unreachable: its assumptions contradict (vacuous)" : res.r.err.split("\n").slice(-5).join(" ") };
      ledger = ledger.filter((x) => !(x.module === m.name && x.claim === c.name));
      ledger.push(entry);
      console.log(`${grade.padEnd(8)} ${m.name}.${c.name}  (${entry.seconds}s)${failed.length ? "  " + failed.join(" | ") : ""}${entry.error ? "  " + entry.error : ""}`);
    }
  }
  writeFileSync(ledgerPath, JSON.stringify(ledger, null, 1) + "\n");
}

// ---------------------------------------------------------------- spec (law mutation)
const SPEC_BOUND = 8;
const SPEC_TIMEOUT = 60_000;
const SPEC_ARRAY = 3;

function cbmcFiles(files: string[], opts: { checks: boolean; defs?: string[] }) {
  const short = cbmcOnce(files, opts, SPEC_BOUND + 4);
  const onlyUnwind = !short.timedOut && short.failed.length > 0 && short.failed.every((x) => x.includes("unwind"));
  return onlyUnwind ? cbmcOnce(files, opts, 300) : short;
}
function cbmcOnce(files: string[], opts: { checks: boolean; defs?: string[] }, unwind: number) {
  const checks = opts.checks ? ["--bounds-check", "--pointer-check", "--signed-overflow-check", "--unsigned-overflow-check", "--undefined-shift-check", "--div-by-zero-check", "--conversion-check"] : [];
  const t0 = performance.now();
  const r = run(["cbmc", ...files, ...INC, ...(opts.defs ?? []), "--function", "carat_harness", ...checks, "--unwind", String(unwind), "--unwinding-assertions", "--no-standard-checks", "--object-bits", "16", "--sat-solver", "cadical", "--json-ui", "--c23"], { allowFail: true, timeout: SPEC_TIMEOUT });
  const timedOut = r.killed || performance.now() - t0 >= SPEC_TIMEOUT - 500;
  const parsed = parseCbmcJson(r.out);
  return { r, reached: parsed.reached, failed: parsed.failed, noBody: parsed.noBody, timedOut };
}

type World = { declA: string[]; declB: string[]; useA: string[]; useB: string[]; post: string[]; unmodelled?: string };
type ObsResult = { declA: string[]; declB: string[]; checks: string[]; unmodelled?: string };
const SPEC_PRELUDE = `static int carat_spec_bytes_eq(const uint8_t *a, const uint8_t *b, size_t n) {
  for (size_t i = 0; i < n; i++) { if (a[i] != b[i]) return 0; }
  return 1;
}`;
const PTR_EQ = (a: string, b: string) => `(((${a}) == 0) == ((${b}) == 0) && __CPROVER_POINTER_OFFSET(${a}) == __CPROVER_POINTER_OFFSET(${b}))`;

function obsEq(type: string, a: string, b: string, ctx: Ctx, depth = 0): string {
  const base = type.replace(/\b(const|volatile)\b/g, "").replace(/\s+/g, " ").trim();
  const sl = ctx.slices.get(base);
  if (sl) return `(${a}.${sl[1]} == ${b}.${sl[1]} && carat_spec_bytes_eq(${a}.${sl[0]}, ${b}.${sl[0]}, ${a}.${sl[1]}))`;
  if (base.endsWith("*")) return PTR_EQ(a, b);
  const fs = ctx.structs.get(base);
  if (fs && depth < 4)
    return fs.length ? fs.map((f) => (f.arr ? `memcmp(${a}.${f.name}, ${b}.${f.name}, sizeof ${a}.${f.name}) == 0` : obsEq(f.type, `${a}.${f.name}`, `${b}.${f.name}`, ctx, depth + 1))).join(" && ") : "1";
  return `${a} == ${b}`;
}

function twoWorlds(ps: Param[], ctx: Ctx, observers: (T: string, a: string, b: string) => ObsResult): World {
  const w: World = { declA: [], declB: [], useA: [], useB: [], post: [] };
  for (let i = 0; i < ps.length; i++) {
    const t = ps[i]!, nx = ps[i + 1];
    const base = t.type.replace(/\bconst\b/g, "").replace(/\s+/g, " ").trim();
    const mutable = !/\bconst\b/.test(t.type);
    const v = `g${fresh++}`;
    if (BYTE_PTR.test(base) && nx && nx.type.replace(/\bconst\b/g, "").trim() === "size_t") {
      w.declA.push(`uint8_t ${v}_p[${SPEC_BOUND}]; size_t ${v}_n; __CPROVER_assume(${v}_n <= ${SPEC_BOUND});`);
      w.declB.push(`uint8_t ${v}_q[${SPEC_BOUND}]; memcpy(${v}_q, ${v}_p, ${SPEC_BOUND});`);
      w.useA.push(`${v}_p`, `${v}_n`); w.useB.push(`${v}_q`, `${v}_n`);
      if (mutable) w.post.push(`memcmp(${v}_p, ${v}_q, ${SPEC_BOUND}) == 0`);
      i++;
      continue;
    }
    if (base.endsWith("*") && nx && nx.type.replace(/\bconst\b/g, "").trim() === "size_t" && !BYTE_PTR.test(base) && !owns(ctx.mod, base.slice(0, -1).trim())) {
      const ET = base.slice(0, -1).trim(), esl = ctx.slices.get(ET);
      if (!esl) { w.unmodelled = `a (${base}, size_t) pair is not modelled`; return w; }
      const K = SPEC_ARRAY;
      w.declA.push(`uint8_t ${v}_bytes[${K}][${SPEC_BOUND}]; ${ET} ${v}[${K}]; for (size_t k = 0; k < ${K}; k++) { size_t len; __CPROVER_assume(len <= ${SPEC_BOUND}); ${v}[k] = (${ET}){.${esl[0]} = ${v}_bytes[k], .${esl[1]} = len}; } size_t ${v}_n; __CPROVER_assume(${v}_n <= ${K});`);
      w.useA.push(v, `${v}_n`); w.useB.push(v, `${v}_n`);
      i++;
      continue;
    }
    const arr = base.match(/^(.*)\[(\w+)\]$/);
    if (arr) {
      w.declA.push(`${arr[1]!.trim()} ${v}[${arr[2]}];`);
      w.declB.push(`${arr[1]!.trim()} ${v}_b[${arr[2]}]; __CPROVER_array_copy(${v}_b, ${v});`);
      w.useA.push(v); w.useB.push(`${v}_b`);
      if (mutable) w.post.push(`__CPROVER_array_equal(${v}, ${v}_b)`);
      continue;
    }
    if (ctx.slices.has(base) && base !== "carat_untrusted_bytes") {
      const sl = ctx.slices.get(base)!;
      w.declA.push(`uint8_t ${v}_p[${SPEC_BOUND}]; size_t ${v}_n; __CPROVER_assume(${v}_n <= ${SPEC_BOUND}); ${base} ${v} = {.${sl[0]} = ${v}_p, .${sl[1]} = ${v}_n};`);
      w.useA.push(v); w.useB.push(v);
      continue;
    }
    if (base === "carat_untrusted_bytes") {
      w.declA.push(`uint8_t ${v}_p[${SPEC_BOUND}]; size_t ${v}_n; __CPROVER_assume(${v}_n <= ${SPEC_BOUND}); carat_untrusted_bytes ${v} = carat_untrusted(${v}_p, ${v}_n);`);
      w.useA.push(v); w.useB.push(v);
      continue;
    }
    const isPtr = base.endsWith("*");
    const T = isPtr ? base.slice(0, -1).trim() : base;
    if (owns(ctx.mod, T)) {
      if (ctx.gen) {
        const g = twoWorlds(ctx.gen.params.slice(1), { ...ctx, gen: undefined }, () => ({ declA: [], declB: [], checks: [] }));
        if (g.unmodelled) { w.unmodelled = g.unmodelled; return w; }
        w.declA.push(`${g.declA.join(" ")} ${T} ${v}; ${ctx.gen.name}(&${v}${g.useA.map((u) => `, ${u}`).join("")});`);
        w.declB.push(`${g.declB.join(" ")} ${T} ${v}_b; ${ctx.gen.name}(&${v}_b${g.useB.map((u) => `, ${u}`).join("")});`);
        w.post.push(...g.post);
      } else {
        if ((ctx.structs.get(T) ?? []).some((f) => f.type.trim().endsWith("*"))) { w.unmodelled = `${T} owns memory and its datum has no CARAT_GENERATOR`; return w; }
        w.declA.push(`${T} ${v};${ctx.invName ? ` __CPROVER_assume(${ctx.invName}(&${v}));` : ""}`);
        w.declB.push(`${T} ${v}_b = ${v};`);
      }
      w.useA.push(isPtr ? `&${v}` : v); w.useB.push(isPtr ? `&${v}_b` : `${v}_b`);
      if (isPtr && mutable) {
        const obs = observers(T, v, `${v}_b`);
        if (obs.unmodelled) { w.unmodelled = obs.unmodelled; return w; }
        w.declA.push(...obs.declA); w.declB.push(...obs.declB);
        w.post.push(...(obs.checks.length ? obs.checks : [obsEq(T, v, `${v}_b`, ctx)]));
      }
      continue;
    }
    const valid = T === "carat_instant" ? ` __CPROVER_assume(carat_instant_valid(${v}));` : "";
    if (isPtr) {
      w.declA.push(`${T} ${v};${valid}`); w.declB.push(`${T} ${v}_b = ${v};`);
      w.useA.push(`&${v}`); w.useB.push(`&${v}_b`);
      if (mutable) w.post.push(obsEq(T, v, `${v}_b`, ctx));
      continue;
    }
    w.declA.push(`${base} ${v};${valid}`);
    w.useA.push(v); w.useB.push(v);
  }
  return w;
}

function specCheck(p: Program, allFacts: FactsDoc[], mutant: { module: string; file: string; line: number }) {
  const t0 = performance.now();
  const secs = () => Number(((performance.now() - t0) / 1000).toFixed(2));
  const m = p.modules.find((x) => x.name === mutant.module);
  if (!m?.header || !claimsOf(m).length) return { ...mutant, verdict: "no-claims", seconds: secs() };
  const hdr = m.header;
  const slices = slicesFromFacts(allFacts);
  const structs = structsFromFacts(allFacts);
  const invName = m.facts.claims.invariants[0];
  const g0 = m.facts.claims.generators[0];
  const gen = g0 ? { name: g0.name, params: fnParamsFromFacts(m.facts, g0.name) } : undefined;
  const usesTasks = m.facts.preprocessor.includes.some((i) => i.target === "carat_task.h");
  const extra = usesTasks ? ["src/carat_task.c"] : [];
  const defs = usesTasks ? ["-DCARAT_PURE"] : [];
  const dir = `build/spec/${mutant.module}`;
  mkdirSync(dir, { recursive: true });
  const tag = `${basename(dirname(mutant.file))}_${mutant.line}`;
  const hit = m.facts.functions.find((fn) => fn.body_range && fn.body_range.file === m.file && fn.body_range.start_line <= mutant.line && mutant.line <= fn.body_range.end_line)?.name;
  const fnsHere = m.fns;
  const reaches = (from: Fn, seen = new Set<string>()): boolean => {
    if (from.name === hit) return true;
    if (seen.has(from.name)) return false;
    seen.add(from.name);
    return [...from.calls, ...from.refs].some((c) => { const g = fnsHere.find((x) => x.name === c); return !!g && reaches(g, seen); });
  };
  const hdrDecls = new Set(m.facts.declarations.filter((d) => d.file === hdr).map((d) => d.name));
  const pubAll = fnsHere.filter((f) => !f.internal && hdrDecls.has(f.name));
  const pub = hit ? pubAll.filter((f) => reaches(f)) : pubAll;
  if (hit && !pub.length) return { ...mutant, verdict: "equivalent", why: `no public function reaches ${hit}`, mutated: hit, seconds: secs() };
  const ctx: Ctx = { mod: m.name, invName, gen, owned: "gen", bound: SPEC_BOUND, slices, structs };
  const undecided: string[] = [];
  for (const c of claimsOf(m)) {
    if (c.kind === "total" && !pub.some((f) => f.name === c.name)) continue;
    fresh = 0;
    const body = driverBody(m, c, ctx);
    if (body.includes("/* VACUOUS */")) continue;
    const hf = `${dir}/${tag}__${c.name.replace(/:/g, "_")}.c`;
    writeFileSync(hf, `#include <stdint.h>\n#include <stdlib.h>\n#include "${basename(hdr)}"\nvoid carat_harness(void) {\n  ${body}\n  __CPROVER_assert(0, "carat_reach");\n}\n`);
    const res = cbmcFiles([hf, mutant.file, ...extra], { checks: true, defs });
    if (res.failed.length) return { ...mutant, verdict: "caught", by: c.name, witness: res.failed[0], mutated: hit, seconds: secs() };
    if (res.timedOut || !res.reached) undecided.push(c.name);
  }
  const names = pubAll.map((f) => f.name);
  const ren = (pre: string) => names.map((n) => `#define ${n} ${pre}_${n}`).join("\n");
  const abs = (f: string) => join(process.cwd(), f);
  writeFileSync(`${dir}/${tag}__orig.c`, `${ren("orig")}\n#include "${abs(m.file)}"\n`);
  writeFileSync(`${dir}/${tag}__mut.c`, `${ren("mut")}\n#include "${abs(mutant.file)}"\n`);
  const observers = (T: string, a: string, b: string): ObsResult => {
    const out: ObsResult = { declA: [], declB: [], checks: [] };
    for (const f of pubAll.filter((x) => has(x, "carat:observer"))) {
      const ps = fnParamsFromFacts(m.facts, f.name);
      if (!ps.length || !/\bconst\b/.test(ps[0]!.type) || ps[0]!.type.replace(/\bconst\b|\*/g, "").trim() !== T) continue;
      const rty = fnRetFromFacts(m.facts, f.name);
      if (ps.length === 1) {
        out.checks.push(obsEq(rty, `orig_${f.name}(&${a})`, `mut_${f.name}(&${b})`, ctx));
        continue;
      }
      const ex = twoWorlds(ps.slice(1), { ...ctx, gen: undefined }, () => ({ declA: [], declB: [], checks: [] }));
      if (ex.unmodelled) return { declA: [], declB: [], checks: [], unmodelled: `observer ${f.name}: ${ex.unmodelled}` };
      out.declA.push(...ex.declA); out.declB.push(...ex.declB);
      const argsA = [`&${a}`, ...ex.useA].join(", "), argsB = [`&${b}`, ...ex.useB].join(", ");
      out.checks.push(obsEq(rty, `orig_${f.name}(${argsA})`, `mut_${f.name}(${argsB})`, ctx), ...ex.post);
    }
    return out;
  };
  pub.sort((a, b) => Number(b.name === hit) - Number(a.name === hit));
  let unknown: string | undefined;
  for (const f of pub) {
    fresh = 0;
    const w = twoWorlds(fnParamsFromFacts(m.facts, f.name), ctx, observers);
    if (w.unmodelled) { unknown ??= `${f.name}: ${w.unmodelled}`; continue; }
    const R = fnRetFromFacts(m.facts, f.name);
    const ret = R === "void" ? `orig_${f.name}(${w.useA.join(", ")});\n  mut_${f.name}(${w.useB.join(", ")});`
      : `${R} r1 = orig_${f.name}(${w.useA.join(", ")});\n  ${R} r2 = mut_${f.name}(${w.useB.join(", ")});`;
    const eq = [...(R === "void" ? [] : [obsEq(R, "r1", "r2", ctx)]), ...w.post].join(" && ") || "1";
    const hf = `${dir}/${tag}__eq_${f.name}.c`;
    writeFileSync(hf, `#include <stdint.h>\n#include <stdlib.h>\n#include <string.h>\n${ren("orig")}\n#include "${basename(hdr)}"\n${SPEC_PRELUDE}\n${names.map((n) => `extern __typeof__(orig_${n}) mut_${n};`).join("\n")}\nvoid carat_harness(void) {\n  ${w.declA.join("\n  ")}\n  ${w.declB.join("\n  ")}\n  ${ret}\n  __CPROVER_assert(${eq}, "carat_equiv");\n  __CPROVER_assert(0, "carat_reach");\n}\n`);
    const res = cbmcFiles([hf, `${dir}/${tag}__orig.c`, `${dir}/${tag}__mut.c`, ...extra], { checks: true, defs });
    const trapDiff = res.failed.some((x) => !x.includes("carat_equiv") && !x.includes("unwind") && x.includes("mut_"));
    if (res.failed.some((x) => x.includes("carat_equiv")) || trapDiff)
      return undecided.length ? { ...mutant, verdict: "unknown", why: `${f.name} differs, but ${undecided.join(", ")} did not finish on the mutant`, mutated: hit, seconds: secs() }
        : { ...mutant, verdict: "gap", fn: f.name, mutated: hit, seconds: secs() };
    if (res.timedOut) unknown ??= `${f.name}: timed out after ${SPEC_TIMEOUT / 1000}s`;
    else if (res.noBody.length) unknown ??= `${f.name}: no body for ${res.noBody.join(", ")}`;
    else if (!res.reached) unknown ??= `${f.name}: ${res.failed[0] ?? res.r.err.split("\n").filter(Boolean).slice(-2).join(" ")}`;
  }
  return { ...mutant, verdict: unknown ? "unknown" : "equivalent", why: unknown, mutated: hit, seconds: secs() };
}

// ---------------------------------------------------------------- main
function defaultFiles() {
  const out: string[] = [];
  for (const d of ["src", "examples"]) for (const f of readdirSync(d)) if (f.endsWith(".c")) out.push(join(d, f));
  return out.sort();
}

const [cmd, ...rest] = process.argv.slice(2);
const json = rest.includes("--json");
const args = rest.filter((a) => a !== "--json");

if (cmd === "check") {
  const t0 = performance.now();
  const files = args.length ? args : defaultFiles();
  const facts = await loadFacts(files);
  const p = new Program(facts.map(factsToModule));
  for (const m of p.modules) for (const f of m.fns) checkFn(p, f);
  for (const doc of facts) checkFacts(p, doc);
  enforceFloors(p);
  const ms = Math.round(performance.now() - t0);
  const seen = new Set<string>();
  for (let i = diags.length - 1; i >= 0; i--) {
    const k = `${diags[i]!.code}|${diags[i]!.module}|${diags[i]!.fn}|${diags[i]!.message}`;
    if (seen.has(k)) diags.splice(i, 1); else seen.add(k);
  }
  const errors = diags.filter((d) => d.severity === "error");
  if (json) for (const d of diags) console.log(JSON.stringify({ schema: "carat.diagnostic/1", ...d }));
  else {
    for (const d of diags) console.log(`${d.severity === "error" ? "error" : "note "} ${d.code} ${d.module}${d.fn ? "::" + d.fn : ""}: ${d.message}${d.patch ? `\n      patch: ${d.patch}` : ""}`);
    console.log(`\n${files.length} module(s), ${errors.length} error(s), ${diags.length - errors.length} note(s), ${ms} ms`);
  }
  process.exit(errors.length ? 1 : 0);
} else if (cmd === "bounds") {
  const [fname, ...files] = args;
  const facts = await loadFacts(files.length ? files : defaultFiles());
  const p = new Program(facts.map(factsToModule));
  const f = [...p.fns.values()].find((x) => x.name === fname);
  if (!f) { console.error(`no function ${fname}`); process.exit(2); }
  const m = p.measure(f);
  const dc = declaredCost(f);
  const row = (a: string, d: string, mm: string) => console.log(`${a.padEnd(13)} ${d.padEnd(34)} ${mm}`);
  console.log(`$ carat bounds ${fname}`);
  row("axis", "declared", "measured");
  const dTier = annValue(f, "carat:concurrency:");
  const ceilingT = dTier ?? "tasks";
  row("authority", `uses [${[...declaredUses(f)].join(", ")}]`, `uses [${[...m.uses].join(", ")}]${m.sinks.length ? `  AMBIENT: ${m.sinks.map((s) => s.detail).join(", ")}` : ""}`);
  row("cost", Object.keys(dc).length ? Object.entries(dc).map(([k, v]) => `${k} ${v}`).join(", ") : "unbounded (default)", COST_KINDS.map((k) => `${k} ${fmtN(m.cost[k])}`).join(", "));
  row("concurrency", `${ceilingT}${dTier ? "" : " (default)"}`, `${m.tier}${tierIx(m.tier) < tierIx(ceilingT) ? `        note: can tighten to ${m.tier}` : ""}`);
  row("traps", has(f, "carat:total") ? "total" : "may trap", `${fmtN(m.cost.guard)} guard site(s); total is graded by prove`);
  row("stack", has(f, "carat:stack:bounded") ? "bounded" : "-", m.bounded ? "bounded" : "unbounded");
  const ledger: any[] = existsSync("evidence/ledger.json") ? JSON.parse(readFileSync("evidence/ledger.json", "utf8")) : [];
  const mod = p.modules.find((x) => x.name === f.module);
  const ev = ledger.filter((x) => x.module === f.module);
  row("evidence", mod?.facts.claims.evidence_floor ?? "no floor", ev.length ? `${ev.filter((x) => x.grade === "proven").length}/${ev.length} claims proven in ${f.module}` : "none");
  if (m.derivation.length) {
    console.log(`\nderivation:`);
    for (const s of m.derivation) console.log(`  ${s.kind.padEnd(8)} ${s.detail}`);
  }
} else if (cmd === "spec") {
  const batch: { module: string; file: string; line: number }[] = JSON.parse(readFileSync(args[0]!, "utf8"));
  const facts = await loadFacts(defaultFiles());
  const p = new Program(facts.map(factsToModule));
  for (const mu of batch) console.log(JSON.stringify(specCheck(p, facts, mu)));
} else if (cmd === "datum") {
  const [sub, ...hs] = args;
  const headers = hs.length ? hs : readdirSync("examples").filter((f) => f.endsWith(".h")).sort().map((f) => join("examples", f));
  const docs = await Promise.all(headers.map((h) => extractOne(h, true)));
  const byHdr = new Map(headers.map((h, i) => [h, docs[i]!]));
  if (sub === "items") {
    for (const h of headers) for (const it of byHdr.get(h)!.datum.items) console.log(`${it.hash}  ${h}  ${it.key}`);
  } else if (sub === "hash") {
    for (const h of headers) console.log(`${byHdr.get(h)!.datum.hash}  ${h}`);
  } else if (sub === "lock") {
    const lock: Record<string, Record<string, string>> = {};
    for (const h of headers) lock[h] = Object.fromEntries(byHdr.get(h)!.datum.items.map((it) => [it.key, it.hash]));
    writeFileSync("datum.lock", JSON.stringify(lock, null, 1) + "\n");
    console.log(`wrote datum.lock (${headers.length} datums)`);
  } else if (sub === "diff") {
    const lock = JSON.parse(readFileSync("datum.lock", "utf8"));
    let changed = 0;
    for (const h of headers) {
      const now = new Map(byHdr.get(h)!.datum.items.map((it) => [it.key, it.hash]));
      const was: Record<string, string> = lock[h] ?? {};
      for (const [k, v] of now) if (was[k] !== v) { changed++; console.log(`${was[k] ? "changed" : "added  "}  ${h}  ${k}`); }
      for (const k of Object.keys(was)) if (!now.has(k)) { changed++; console.log(`removed  ${h}  ${k}`); }
    }
    console.log(changed ? `${changed} datum item(s) need a signature` : "no datum change: nothing to sign");
    process.exit(changed ? 1 : 0);
  }
} else if (cmd === "prove") {
  const facts = await loadFacts(defaultFiles());
  const p = new Program(facts.map(factsToModule));
  prove(p, facts, args.filter((a) => a !== "--stale"), args.includes("--stale"));
} else {
  console.log("usage: carat check|bounds|datum|prove (see header of tools/carat.ts)");
  process.exit(2);
}
