#!/usr/bin/env bun
// carat: the Carat inspector. Reads clang's IR and AST; measures every habit
// against its datum; proves laws with CBMC; enforces evidence floors.
//
//   bun tools/carat.ts check [files...] [--json]
//   bun tools/carat.ts bounds <function> [files...]
//   bun tools/carat.ts datum items <header>
//   bun tools/carat.ts datum lock [headers...]      write datum.lock
//   bun tools/carat.ts datum diff [headers...]      compare with datum.lock
//   bun tools/carat.ts prove [modules...]           write evidence/ledger.json
//   bun tools/carat.ts spec <batch.json>            law mutation: does a law notice?
//
// Prototype quality: regexes over textual IR, one file per module.

import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";

const INC = ["-Iinclude", "-Iexamples"];
const STD = "-std=c23";
const WARN = [
  "-Wall", "-Wextra", "-Wpedantic", "-Werror", "-Wshadow", "-Wconversion", "-Wdouble-promotion",
  "-Wformat=2", "-Wundef", "-Wstrict-prototypes", "-Wmissing-prototypes", "-Wswitch-enum", "-Wvla",
];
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
function run(cmd: string[], opts: { allowFail?: boolean; timeout?: number } = {}) {
  const p = Bun.spawnSync(cmd, { stdout: "pipe", stderr: "pipe", timeout: opts.timeout });
  const out = p.stdout.toString();
  const err = p.stderr.toString();
  if (p.exitCode !== 0 && !opts.allowFail) {
    throw new Error(`${cmd.join(" ")}\n${err}`);
  }
  return { code: p.exitCode ?? 1, out, err, killed: !!p.signalCode || p.exitCode === null };
}

// ---------------------------------------------------------------- foreign datums
// The "types file" for libc: what each foreign function costs and what
// authority it needs. Anything not listed is CARAT-FFI-001.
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

// ---------------------------------------------------------------- IR model
type Site = { kind: string; fn: string; detail: string };
type Fn = {
  key: string; name: string; module: string; file: string; internal: boolean;
  ann: string[]; calls: string[]; refs: string[]; indirect: number; atomics: number; guards: number;
  bulk: number; asm: number; dynStack: number;
};
type Module = { name: string; file: string; header?: string; fns: Fn[] };

function moduleName(file: string) {
  return basename(file).replace(/\.(c|h)$/, "").replace(/_laws$/, "");
}

function headerFor(file: string): string | undefined {
  const stem = basename(file).replace(/\.c$/, ".h");
  for (const d of ["include", "examples", dirname(file)]) {
    const h = join(d, stem);
    if (existsSync(h)) return h;
  }
  return undefined;
}

function emitIR(file: string) {
  return run(["clang", STD, ...INC, "-O0", ...GUARDS, "-S", "-emit-llvm", "-o", "-", file]).out;
}

function parseIR(file: string, ir: string): Module {
  const mod = moduleName(file);
  const strs = new Map<string, string>();
  for (const m of ir.matchAll(/^(@\.str[\w.]*) = .*?c"(.*?)\\00"/gm)) strs.set(m[1]!, m[2]!);
  const ann = new Map<string, string[]>();
  const g = ir.match(/^@llvm\.global\.annotations = .*$/m)?.[0] ?? "";
  for (const m of g.matchAll(/ptr @([\w.$]+), ptr (@\.str[\w.]*), ptr @\.str[\w.]*, i32 \d+/g)) {
    const list = ann.get(m[1]!) ?? [];
    list.push(strs.get(m[2]!) ?? "");
    ann.set(m[1]!, list);
  }
  // Global initializers (e.g. static function-pointer tables) can hide callbacks/callees.
  const globalRaw = new Map<string, Set<string>>();
  for (const m of ir.matchAll(/^@([\w.$]+)\s*=\s*(.*)$/gm)) {
    const gn = m[1]!, rhs = m[2]!;
    if (gn.startsWith(".str") || gn.startsWith("llvm.")) continue;
    const refs = new Set<string>();
    for (const r of rhs.matchAll(/@([\w.$]+)/g)) if (!r[1]!.startsWith(".str") && !r[1]!.startsWith("llvm.")) refs.add(r[1]!);
    if (refs.size) globalRaw.set(gn, refs);
  }
  const expandGlobal = (gn: string, seen = new Set<string>()): string[] => {
    if (seen.has(gn)) return [];
    seen.add(gn);
    const out: string[] = [];
    for (const t of globalRaw.get(gn) ?? []) {
      if (globalRaw.has(t)) out.push(...expandGlobal(t, seen));
      else out.push(t);
    }
    return out;
  };
  const fns: Fn[] = [];
  const lines = ir.split("\n");
  for (let i = 0; i < lines.length; i++) {
    const d = lines[i]!.match(/^define\s+(.*?)@([\w.$]+)\(/);
    if (!d) continue;
    const internal = /\b(internal|private)\b/.test(d[1]!);
    const name = d[2]!;
    const refSet = new Set<string>();
    const f: Fn = {
      key: internal ? `${mod}::${name}` : name, name, module: mod, file, internal,
      ann: ann.get(name) ?? [], calls: [], refs: [], indirect: 0, atomics: 0, guards: 0, bulk: 0, asm: 0, dynStack: 0,
    };
    for (i++; i < lines.length && lines[i] !== "}"; i++) {
      const l = lines[i]!;
      const c = l.match(/\b(?:call|invoke)\b[^(]*?([@%][\w.$"-]+)\(/);
      // Scan arguments of call/invoke (never the callee itself, which caused double-counting
      // on pointer-returning functions) and all operands of non-call instructions.
      const scanText = c ? l.slice(c.index! + c[0].length) : l;
      for (const r of scanText.matchAll(/@([\w.$]+)/g)) {
        const sym = r[1]!;
        if (sym.startsWith(".str") || sym.startsWith("llvm.")) continue;
        if (globalRaw.has(sym)) for (const t of expandGlobal(sym)) refSet.add(t);
        else refSet.add(sym);
      }
      if (/=\s*alloca\b[^,]*,\s*i\d+\s+%/.test(l)) f.dynStack++;
      if (/\b(atomicrmw|cmpxchg)\b|\bload atomic\b|\bstore atomic\b|^\s*fence\b/.test(l)) f.atomics++;
      if (/\bcall\b.*\basm\b/.test(l)) { f.asm++; continue; }
      if (!c) continue;
      const callee = c[1]!;
      if (callee.startsWith("%")) { f.indirect++; continue; }
      const cn = callee.slice(1);
      if (cn === "llvm.ubsantrap" || cn === "llvm.trap") { f.guards++; continue; }
      if (/^llvm\.(memcpy|memmove)/.test(cn)) {
        if (!/i(?:32|64)\s+\d+,\s*i1\s+(?:false|true)\)/.test(l)) f.bulk++;
        continue;
      }
      if (cn === "memcpy" || cn === "memmove" || cn === "__memcpy_chk" || cn === "__memmove_chk") {
        const argList = l.slice(c.index! + c[0].length).split(")")[0] ?? "";
        const lenArg = argList.split(",")[2] ?? "";
        if (!/^\s*i(?:32|64)\s+(?:noundef\s+)?\d+\s*$/.test(lenArg)) f.bulk++;
      }
      if (cn.startsWith("llvm.")) continue;
      f.calls.push(cn);
    }
    f.refs = [...refSet];
    fns.push(f);
  }
  return { name: mod, file, header: headerFor(file), fns };
}

// ---------------------------------------------------------------- annotations
function annValue(f: Fn, prefix: string): string | undefined {
  const a = f.ann.find((s) => s.startsWith(prefix));
  return a === undefined ? undefined : a.slice(prefix.length);
}
const has = (f: Fn, a: string) => f.ann.includes(a);
const hasBoundaryAnn = (f: Fn) =>
  f.ann.some((a) => a.startsWith("carat:lib:") || a.startsWith("carat:capability:"));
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

// ---------------------------------------------------------------- measurement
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
  // What a caller may assume about f: its datum, never its habit.
  datumOf(f: Fn): Measure {
    const m = this.fresh();
    const dc = declaredCost(f);
    const isCap = f.ann.some((a) => a.startsWith("carat:capability:"));
    for (const k of COST_KINDS) m.cost[k] = dc[k] ?? (isCap || k === "rc" ? 0 : INF);
    // A total function's guards are proven unreachable (graded by prove).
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
      const lib = LIBC[c];
      if (!lib) { m.foreign.push(site("foreign", `${c} has no datum (no entry in the libc types table)`)); for (const k of COST_KINDS) if (k !== "rc") m.cost[k] = INF; continue; }
      if (lib.alloc) { m.cost.alloc += lib.alloc; m.derivation.push(site("alloc", `${c}() in ${f.name}`)); }
      if (lib.sync) { m.cost.sync += lib.sync; m.derivation.push(site("sync", `${c}() in ${f.name}`)); }
      if (lib.dispatch) { m.cost.dispatch += lib.dispatch; m.bounded = false; m.derivation.push(site("dispatch", `${c}() in ${f.name}`)); }
      if (lib.tier && tierIx(lib.tier) > tierIx(m.tier)) m.tier = lib.tier;
      if (lib.sink) m.sinks.push(site(lib.sink, `${c}() in ${f.name}`));
      if (lib.trap) { m.cost.guard += 1; m.derivation.push(site("guard", `${c}() in ${f.name}`)); }
      if (lib.raw_thread) m.raw.push(site("thread", `${c}() in ${f.name}`));
      if (lib.banned) m.banned.push(site("banned", `${c}() in ${f.name}; use ${lib.banned}`));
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
  // naming: public names carry the module prefix
  if (pub && !isMain) {
    const prefix = f.module.startsWith("carat_") ? "carat_" : `${f.module}_`;
    if (!f.name.startsWith(prefix))
      err({ code: "CARAT-NAME-001", module: f.module, fn: f.name, message: `public function '${f.name}' does not start with '${prefix}'`, patch: `rename to ${prefix}${f.name} or make it static` });
  }
  // cost ceilings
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
  // authority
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
  // concurrency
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
// Statement, expression and declaration kinds a habit's function body may
// contain. Left out on purpose: inline asm, computed goto (&&label, goto *p),
// statement expressions, _Generic, __builtin_bit_cast, va_arg, blocks,
// vector extensions, GNU ?: and imaginary literals.
const ALLOW_KINDS = new Set([
  // statements
  "CompoundStmt", "DeclStmt", "IfStmt", "ForStmt", "WhileStmt", "DoStmt", "SwitchStmt", "CaseStmt",
  "DefaultStmt", "BreakStmt", "ContinueStmt", "ReturnStmt", "GotoStmt", "LabelStmt", "NullStmt", "AttributedStmt",
  // declarations inside a body
  "VarDecl", "ParmVarDecl", "FunctionDecl", "RecordDecl", "FieldDecl", "EnumDecl", "EnumConstantDecl",
  "TypedefDecl", "StaticAssertDecl", "IndirectFieldDecl",
  // expressions
  "DeclRefExpr", "IntegerLiteral", "CharacterLiteral", "FloatingLiteral", "StringLiteral", "CXXBoolLiteralExpr",
  "CXXNullPtrLiteralExpr", "ParenExpr", "UnaryOperator", "BinaryOperator", "CompoundAssignOperator",
  "ConditionalOperator", "CallExpr", "MemberExpr", "ArraySubscriptExpr", "ImplicitCastExpr", "CStyleCastExpr",
  "CompoundLiteralExpr", "InitListExpr", "ImplicitValueInitExpr", "UnaryExprOrTypeTraitExpr", "OffsetOfExpr",
  "ConstantExpr", "ExprWithCleanups", "MaterializeTemporaryExpr", "PredefinedExpr", "AtomicExpr", "RecoveryExpr",
  // attributes clang attaches to nodes in a body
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
function castAllowed(n: any): boolean {
  const k: string = n.castKind;
  const to: string = (n.type?.qualType ?? "").trim(), from: string = (n.inner?.[0]?.type?.qualType ?? "").trim();
  if (k === "BitCast") {
    // C converts void* <-> T* silently; anything else pointer-to-pointer must
    // be a byte view (memcpy, hashing), never a reinterpretation of a struct.
    if (n.kind === "ImplicitCastExpr") return VOIDP.test(to) || VOIDP.test(from);
    return BYTEP.test(to) || VOIDP.test(from);
  }
  return n.kind === "ImplicitCastExpr" ? CAST_IMPLICIT.has(k) : CAST_EXPLICIT.has(k);
}

// ---------------------------------------------------------------- AST rules
function astRules(p: Program, file: string) {
  const mod = moduleName(file);
  const j = JSON.parse(run(["clang", STD, ...INC, "-fsyntax-only", "-Xclang", "-ast-dump=json", file]).out);
  let lastFile = file;
  const touch = (loc: any) => {
    if (!loc || typeof loc !== "object") return;
    for (const k of ["spellingLoc", "expansionLoc"]) touch(loc[k]);
    if (typeof loc.file === "string") lastFile = loc.file;
  };
  const projectFile = (f: string) => !f.startsWith("/");
  const isRuntimeFile = (f: string) => f.startsWith("include/") || f.startsWith("src/");
  const ownerOf = (t: string) => (t.startsWith("carat_") ? "carat" : t.split("_")[0]!);
  const moduleOwner = (m: string, f: string) => (isRuntimeFile(f) ? "carat" : m);
  // Pass 1: resolve records, typedefs, field ownership, and transitive private containment.
  type PrivOrigin = { owner: string; origin: string };
  type RecInfo = { id: string; name?: string; anonKey?: string; fields: { id: string; name: string; qt: string; dqt: string }[]; directPriv: boolean };
  const recs = new Map<string, RecInfo>();
  const typedefs: { name: string; recId?: string; qt: string; dqt: string }[] = [];
  const findRecordId = (n: any): string | undefined => {
    if (!n || typeof n !== "object") return undefined;
    for (const k of ["ownedTagDecl", "decl"]) if (n[k]?.kind === "RecordDecl") return n[k].id;
    for (const ch of n.inner ?? []) { const r = findRecordId(ch); if (r) return r; }
    return undefined;
  };
  let scanFile = file, scanLine = 0;
  const scanTouch = (loc: any) => {
    if (!loc || typeof loc !== "object") return;
    for (const k of ["spellingLoc", "expansionLoc"]) scanTouch(loc[k]);
    if (typeof loc.file === "string") scanFile = loc.file;
    if (typeof loc.line === "number") scanLine = loc.line;
  };
  const collect = (n: any) => {
    if (!n || typeof n !== "object") return;
    scanTouch(n.loc); scanTouch(n.range?.begin);
    if (n.kind === "RecordDecl" && n.inner) {
      const fields = (n.inner as any[]).filter((f) => f.kind === "FieldDecl").map((f) => ({
        id: String(f.id ?? ""), name: String(f.name ?? ""), qt: String(f.type?.qualType ?? ""), dqt: String(f.type?.desugaredQualType ?? ""),
      }));
      const anonKey = !n.name && typeof n.loc?.col === "number" ? `at ${scanFile}:${scanLine}:${n.loc.col}` : undefined;
      recs.set(n.id, { id: n.id, name: n.name || undefined, anonKey, fields, directPriv: projectFile(scanFile) && fields.some((f) => f.name.startsWith("_")) });
    }
    if (n.kind === "TypedefDecl" && typeof n.name === "string") {
      const recId = findRecordId(n);
      if (recId && recs.has(recId) && !recs.get(recId)!.name) recs.get(recId)!.name = n.name;
      typedefs.push({ name: n.name, recId, qt: String(n.type?.qualType ?? ""), dqt: String(n.type?.desugaredQualType ?? "") });
    }
    for (const ch of n.inner ?? []) collect(ch);
  };
  collect(j);
  const fieldOwner = new Map<string, { typeName: string; owner: string }>();
  const directPrivate = new Map<string, PrivOrigin>();
  const containsPrivate = new Map<string, PrivOrigin[]>();
  const anonPrivate = new Map<string, PrivOrigin[]>();
  const addPriv = (mp: Map<string, PrivOrigin[]>, k: string, items: PrivOrigin[]): boolean => {
    const cur = mp.get(k) ?? [];
    let changed = false;
    for (const it of items) if (!cur.some((x) => x.owner === it.owner && x.origin === it.origin)) { cur.push(it); changed = true; }
    if (cur.length) mp.set(k, cur);
    return changed;
  };
  const wordsOf = (qt: string) => qt.replace(/[^\w]+/g, " ").split(" ").filter(Boolean);
  for (const r of recs.values()) {
    if (r.name) {
      const own = ownerOf(r.name);
      for (const f of r.fields) if (f.id) fieldOwner.set(f.id, { typeName: r.name, owner: own });
      if (r.directPriv) {
        directPrivate.set(r.name, { owner: own, origin: r.name });
        addPriv(containsPrivate, r.name, [{ owner: own, origin: r.name }]);
      }
    }
  }
  // Fixed-point propagation across typedef aliases and enclosing structs/unions.
  let dirty = true;
  while (dirty) {
    dirty = false;
    for (const td of typedefs) {
      const src = td.recId ? recs.get(td.recId) : undefined;
      if (src?.name && directPrivate.has(src.name) && !directPrivate.has(td.name)) {
        directPrivate.set(td.name, directPrivate.get(src.name)!); dirty = true;
      }
      if (src?.name && containsPrivate.has(src.name))
        if (addPriv(containsPrivate, td.name, containsPrivate.get(src.name)!)) dirty = true;
      if (src?.anonKey && anonPrivate.has(src.anonKey))
        if (addPriv(containsPrivate, td.name, anonPrivate.get(src.anonKey)!)) dirty = true;
      for (const w of [...wordsOf(td.qt), ...wordsOf(td.dqt)]) {
        if (directPrivate.has(w) && !directPrivate.has(td.name)) { directPrivate.set(td.name, directPrivate.get(w)!); dirty = true; }
        if (containsPrivate.has(w) && addPriv(containsPrivate, td.name, containsPrivate.get(w)!)) dirty = true;
      }
    }
    for (const r of recs.values()) {
      const found: PrivOrigin[] = [];
      for (const f of r.fields) {
        for (const w of [...wordsOf(f.qt), ...wordsOf(f.dqt)]) if (containsPrivate.has(w)) found.push(...containsPrivate.get(w)!);
        for (const [ak, ps] of anonPrivate) if (f.qt.includes(ak) || f.dqt.includes(ak)) found.push(...ps);
      }
      if (found.length) {
        if (r.name && addPriv(containsPrivate, r.name, found)) dirty = true;
        if (r.anonKey && addPriv(anonPrivate, r.anonKey, found)) dirty = true;
      }
    }
  }
  const foreignPrivate = (typeObj: any, here: string, hereFile: string, directOnly = false): PrivOrigin | undefined => {
    const qt = typeof typeObj === "string" ? typeObj : String(typeObj?.qualType ?? "");
    const dqt = typeof typeObj === "string" ? "" : String(typeObj?.desugaredQualType ?? "");
    if (!qt && !dqt) return undefined;
    const myOwner = moduleOwner(here, hereFile);
    for (const w of [...wordsOf(qt), ...wordsOf(dqt)]) {
      if (directOnly) {
        const dp = directPrivate.get(w);
        if (dp && dp.owner !== myOwner) return dp;
      } else {
        for (const p0 of containsPrivate.get(w) ?? []) if (p0.owner !== myOwner) return p0;
      }
    }
    if (!directOnly) {
      for (const [ak, ps] of anonPrivate)
        if (qt.includes(ak) || dqt.includes(ak))
          for (const p0 of ps) if (p0.owner !== myOwner) return p0;
    }
    return undefined;
  };
  const isPtr = (qt: string | undefined) => !!qt && (/\*\s*(const\s*|restrict\s*|volatile\s*)*$/.test(qt.trim()) || /\(\s*\*/.test(qt));
  // ---- C-POIRE detectors (CC-04, CC-05, CC-08, CC-11, CC-23, CC-24, CC-30) ----
  let loops = 0;
  const strip = (x: any): any => { while (x && (x.kind === "ImplicitCastExpr" || x.kind === "ParenExpr")) x = x.inner?.[0]; return x; };
  const key = (x: any): string => { x = strip(x); if (!x) return ""; return `${x.kind}:${x.name ?? x.referencedDecl?.name ?? x.opcode ?? x.value ?? ""}(${(x.inner ?? []).map(key).join(",")})`; };
  const calleeName = (call: any): string | undefined => strip(call.inner?.[0])?.referencedDecl?.name;
  const isConst = (x: any): boolean => {
    x = strip(x);
    if (!x) return false;
    if (x.kind === "IntegerLiteral" || x.kind === "UnaryExprOrTypeTraitExpr") return true;
    if (x.kind === "BinaryOperator" || x.kind === "CStyleCastExpr") return (x.inner ?? []).every(isConst);
    return false;
  };
  const hasMul = (x: any): boolean => {
    if (!x || typeof x !== "object" || x.kind === "UnaryExprOrTypeTraitExpr") return false;
    if (x.kind === "BinaryOperator" && x.opcode === "*" && !(x.inner ?? []).every(isConst)) return true;
    return (x.inner ?? []).some(hasMul);
  };
  const BYTEISH = /^(void|char|unsigned char|signed char|uint8_t|int8_t)$/;
  const pointee = (qt: string) => qt.replace(/\s*\*\s*(const\s*)?$/, "").replace(/\b(const|volatile)\b/g, "").replace(/\s+/g, " ").trim();
  const SIZE_ARG: Record<string, number> = { malloc: 1, realloc: 2, reallocf: 2, aligned_alloc: 2 };
  const cpoire = (n: any, fnName: string | undefined, here: string, file: string) => {
    if (n.kind === "BinaryOperator" && n.opcode === "=") {
      let rhs = strip(n.inner?.[1]);
      if (rhs?.kind === "CStyleCastExpr") rhs = strip(rhs.inner?.[0]);
      const cn = rhs?.kind === "CallExpr" ? calleeName(rhs) : undefined;
      if ((cn === "realloc" || cn === "reallocf") && key(rhs.inner?.[1]) === key(n.inner?.[0]))
        err({ code: "CARAT-MEM-001", module: mod, fn: fnName, message: `p = realloc(p, n) in ${fnName}: when realloc fails it returns null and the block leaks`, patch: `void *tmp = realloc(p, n); if (!tmp) return error; p = tmp;` });
    }
    if (n.kind === "CallExpr") {
      const cn = calleeName(n);
      if (cn && SIZE_ARG[cn] !== undefined && hasMul(n.inner?.[SIZE_ARG[cn]!]))
        err({ code: "CARAT-MEM-002", module: mod, fn: fnName, message: `${cn}() in ${fnName} computes its size with an unchecked multiplication`, patch: `size_t bytes; if (ckd_mul(&bytes, count, sizeof *p)) return error; then ${cn}(…bytes)` });
      if ((cn === "strlen" || cn === "strcat") && loops > 0)
        note({ code: "CARAT-O-001", module: mod, fn: fnName, message: `${cn}() inside a loop in ${fnName}: each pass rescans the string (quadratic)`, patch: `compute the length once, or carry a str8` });
    }
    if (n.kind === "CStyleCastExpr") {
      const to = n.type?.qualType ?? "", from = n.inner?.[0]?.type?.qualType ?? "";
      if (isPtr(to) && isPtr(from) && !/\(\*\)/.test(to + from)) {
        const pt = pointee(to), pf = pointee(from);
        if (pt !== pf && !BYTEISH.test(pt) && pf !== "void")
          err({ code: "CARAT-ALIAS-001", module: mod, fn: fnName, message: `a cast in ${fnName} reads a ${pf} through a ${pt} pointer (strict-aliasing UB)`, patch: `memcpy into a ${pt} value instead` });
      }
      if (/^void \*$/.test(to.trim()) && strip(n.inner?.[0])?.kind === "IntegerLiteral" && strip(n.inner?.[0])?.value === "0")
        note({ code: "CARAT-I-001", module: mod, fn: fnName, message: `NULL in ${fnName}: the C23 floor spells it nullptr`, patch: `nullptr` });
    }
    if ((n.kind === "VarDecl" || n.kind === "FieldDecl") && /\bvolatile\b/.test(n.type?.qualType ?? "") && !/sig_atomic_t/.test(n.type?.qualType ?? ""))
      err({ code: "CARAT-CONC-003", module: mod, fn: fnName ?? n.name, message: `'${n.name}' is volatile: volatile is neither atomic nor ordered, so it does not synchronize threads`, patch: `_Atomic, a carat_scope join, or a lock` });
    if (/\.h$/.test(file) && !file.startsWith("include/") && (n.kind === "FieldDecl" || n.kind === "FunctionDecl")) {
      const qt: string = n.type?.qualType ?? "";
      if (/\blong\b/.test(qt) && !/\blong long\b/.test(qt))
        note({ code: "CARAT-I-002", module: mod, fn: n.name, message: `'long' in the datum ${file}: 64 bits on LP64, 32 on Windows (LLP64)`, patch: `int64_t, uint64_t or size_t` });
    }
  };
  const walk = (n: any, fnName: string | undefined, fnFile: string | undefined) => {
    if (!n || typeof n !== "object") return;
    touch(n.loc); touch(n.range?.begin); touch(n.range?.end);
    if (n.kind === "FunctionDecl" && n.inner?.some((c: any) => c.kind === "CompoundStmt")) {
      fnName = n.name; fnFile = lastFile;
    } else if (n.kind === "FunctionDecl" && !n.isImplicit && projectFile(lastFile) && !isRuntimeFile(lastFile) && n.storageClass !== "static"
      && typeof n.name === "string" && n.name !== "main" && ownerOf(n.name) !== moduleOwner(moduleName(lastFile), lastFile)) {
      err({ code: "CARAT-LINK-002", module: mod, fn: n.name, message: `${lastFile} declares its own prototype of ${n.name}; C links by name, so a different signature here forges the call`, patch: `include ${ownerOf(n.name)}'s datum instead` });
    }
    const fileNow = fnFile ?? lastFile;
    const inProject = projectFile(fileNow) && !fileNow.startsWith("include/");
    const here = moduleName(fileNow);
    const scopeName = fnName ?? "(file scope)";
    if (n.kind === "MemberExpr" && typeof n.name === "string" && n.name.startsWith("_") && inProject) {
      const fInfo = n.referencedMemberDecl ? fieldOwner.get(String(n.referencedMemberDecl)) : undefined;
      const baseT: string = fInfo?.typeName ?? (n.inner?.[0]?.type?.qualType ?? "").replace(/\b(const|volatile|restrict|struct)\b|\*/g, "").trim();
      const owner = fInfo?.owner ?? ownerOf(baseT);
      const fobj = fnName ? p.resolve({ module: mod } as Fn, fnName) : undefined;
      if (baseT === "carat_untrusted_bytes") {
        if (!(fobj && has(fobj, "carat:parser")) && !fileNow.endsWith("carat.h"))
          err({ code: "CARAT-LABEL-001", module: mod, fn: fnName, message: `'${n.name}' of an Untrusted value read in ${scopeName}, which is not a parser`, patch: `move the read into a CARAT_PARSER function and pass its result` });
      } else if (owner && moduleOwner(here, fileNow) !== owner) {
        err({ code: "CARAT-PRIV-001", module: mod, fn: fnName, message: `private field '${n.name}' of ${baseT} read in ${scopeName} (module ${here}); it belongs to ${owner}`, patch: `call ${owner}'s observer instead` });
      }
    }
    if (inProject) {
      // F1, F2: building another module's private value by initializer (incl. typedefs, file scope, implicit zero-init).
      if (n.kind === "InitListExpr") {
        const t = foreignPrivate(n.type, here, fileNow, true);
        if (t && !isPtr(n.type?.qualType)) err({ code: "CARAT-PRIV-002", module: mod, fn: fnName, message: `a ${t.origin} is built by an initializer in ${scopeName}; only ${t.owner} may construct it`, patch: `obtain it from ${t.owner}'s constructor or grant` });
      }
      if (n.kind === "ImplicitValueInitExpr") {
        const t = foreignPrivate(n.type, here, fileNow, false);
        if (t && !isPtr(n.type?.qualType)) err({ code: "CARAT-PRIV-002", module: mod, fn: fnName, message: `a ${t.origin} is zero-initialized implicitly in ${scopeName}; only ${t.owner} may construct it`, patch: `obtain it from ${t.owner}'s constructor or grant` });
      }
      if (n.kind === "VarDecl" && (!fnName || n.storageClass === "static")) {
        const t = foreignPrivate(n.type, here, fileNow, false);
        if (t && !isPtr(n.type?.qualType)) err({ code: "CARAT-PRIV-002", module: mod, fn: fnName ?? n.name, message: `static/file-scope variable '${n.name}' constructs ${t.origin} without its constructor; only ${t.owner} may construct it`, patch: `obtain it from ${t.owner}'s constructor or grant at run time` });
      }
      // F4, F5: casts to or from a pointer to another module's private type (transitively through typedefs and wrappers).
      if (/CastExpr$/.test(n.kind) && n.kind !== "ImplicitCastExpr") {
        const to = n.type, from = n.inner?.[0]?.type;
        const t = (isPtr(to?.qualType) && foreignPrivate(to, here, fileNow)) || (isPtr(from?.qualType) && foreignPrivate(from, here, fileNow));
        if (t) err({ code: "CARAT-PRIV-003", module: mod, fn: fnName, message: `a cast in ${scopeName} converts a pointer to ${t.origin}, forging or laundering it`, patch: `no casts through ${t.owner}'s private types` });
      }
      // F3: erasing such a pointer to void* (memset, memcpy, a job pointer).
      if (n.kind === "ImplicitCastExpr" && VOIDP.test((n.type?.qualType ?? "").trim())) {
        const from = n.inner?.[0]?.type;
        const t = isPtr(from?.qualType) && foreignPrivate(from, here, fileNow);
        if (t) err({ code: "CARAT-PRIV-004", module: mod, fn: fnName, message: `a pointer to ${t.origin} is erased to void* in ${scopeName}`, patch: `pass it only to ${t.owner}'s functions` });
      }
      if (n.kind === "ImplicitCastExpr" && VOIDP.test((n.inner?.[0]?.type?.qualType ?? "").trim())) {
        const t = isPtr(n.type?.qualType) && foreignPrivate(n.type, here, fileNow);
        if (t) err({ code: "CARAT-PRIV-004", module: mod, fn: fnName, message: `a void* becomes a pointer to ${t.origin} in ${scopeName} (C converts it silently)`, patch: `obtain a ${t.origin} only from ${t.owner}` });
      }
    }
    // The subset: inside a habit's function bodies (and casts in file-scope initializers),
    // only node and cast kinds Carat models are allowed.
    if (inProject) {
      const fobj = fnName ? p.resolve({ module: mod } as Fn, fnName) : undefined;
      if (!(fobj && boundary(fobj))) {
        if (fnName && n.kind && !/Type$/.test(n.kind) && !ALLOW_KINDS.has(n.kind))
          err({ code: "CARAT-ALLOW-001", module: mod, fn: fnName, message: `${n.kind} in ${fnName} is outside the Carat subset`, patch: `rewrite it with allowed constructs, or move it into a CARAT_LIB function (a reviewed boundary)` });
        else if (n.castKind && !castAllowed(n)) {
          const from = n.inner?.[0]?.type?.qualType ?? "?", to = n.type?.qualType ?? "?";
          err({ code: "CARAT-ALLOW-002", module: mod, fn: fnName, message: `${n.kind === "ImplicitCastExpr" ? "an implicit" : "a"} ${n.castKind} cast from '${from}' to '${to}' in ${scopeName} is outside the Carat subset`, patch: n.castKind === "PointerToIntegral" || n.castKind === "IntegralToPointer" ? `keep pointers as pointers; carry an index or a size_t offset instead` : `memcpy into a value of the target type, or convert through the owning module's API` });
        }
      }
    }
    // F6: a union with a member of another module's private type (body or file scope, transitively).
    if (n.kind === "RecordDecl" && n.tagUsed === "union" && inProject)
      for (const f of n.inner ?? []) {
        const t = f.kind === "FieldDecl" && foreignPrivate(f.type, here, fileNow);
        if (t) err({ code: "CARAT-PRIV-005", module: mod, fn: fnName, message: `a union in ${scopeName} overlays ${t.origin}, which reads its private fields as another type`, patch: `no unions over ${t.owner}'s private types` });
      }
    if (projectFile(fileNow)) cpoire(n, fnName, here, fileNow);
    const isLoop = /^(ForStmt|WhileStmt|DoStmt)$/.test(n.kind);
    if (isLoop) loops++;
    for (const c of n.inner ?? []) walk(c, fnName, fnFile);
    if (isLoop) loops--;
  };
  walk(j, undefined, undefined);
}

// Text rules: what the preprocessor hides from the AST (CC-20, CC-21, CC-22, CC-27).
function textRules(file: string) {
  const mod = moduleName(file);
  const files = [file, headerFor(file)].filter((f): f is string => !!f && !f.startsWith("include/"));
  for (const f of files) {
    const raw = readFileSync(f, "utf8");
    const text = raw.replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, " ")).replace(/\/\/[^\n]*/g, "");
    const lines = text.replace(/\\\n/g, " ").split("\n");
    if (f.endsWith(".h")) {
      const directives = lines.map((l) => l.trim()).filter((l) => l.startsWith("#"));
      const guard = directives[0]?.match(/^#ifndef\s+(\w+)/)?.[1];
      const guarded = (guard && directives[1]?.match(new RegExp(`^#define\\s+${guard}\\b`))) || directives[0] === "#pragma once";
      if (!guarded) err({ code: "CARAT-HDR-001", module: mod, message: `${f} has no include guard`, patch: `#ifndef ${mod.toUpperCase()}_H / #define ${mod.toUpperCase()}_H … #endif` });
      const conds = directives.filter((d) => /^#\s*(if|ifdef|ifndef|elif)\b/.test(d)).length - (guard ? 1 : 0);
      if (conds > 0) err({ code: "CARAT-HDR-003", module: mod, message: `${f} compiles conditionally (${conds} #if): a datum must mean one thing under every flag`, patch: `move the variation into the habit` });
    } else {
      const firstInclude = lines.findIndex((l) => /^\s*#\s*include\b/.test(l));
      const ftm = lines.findIndex((l) => /^\s*#\s*define\s+_(POSIX_C_SOURCE|GNU_SOURCE|XOPEN_SOURCE|DEFAULT_SOURCE|DARWIN_C_SOURCE)\b/.test(l));
      if (ftm >= 0 && firstInclude >= 0 && ftm > firstInclude)
        err({ code: "CARAT-HDR-002", module: mod, message: `${f}:${ftm + 1} defines a feature-test macro after an #include, where it has no effect`, patch: `move it above the first #include` });
    }
    for (const l of lines) {
      const m = l.match(/^\s*#\s*define\s+(\w+)\(([^)]*)\)\s*(.*)$/);
      if (!m) continue;
      const [, name, params, body] = [m[0], m[1]!, m[2]!, m[3]!.trim()];
      // A datum macro is sugar over the datum: it may only expand to a call
      // (optionally cast) or a compound literal. Control flow, statements,
      // assignment and token pasting belong in the habit (CC-27).
      const plain = body.replace(/\.\w+\s*=(?!=)/g, ""); // designators are not assignments
      if (f.endsWith(".h")) {
        const why = /;/.test(body) ? "a statement"
          : /\b(if|else|for|while|do|switch|case|goto|return)\b/.test(body) ? "control flow"
          : /##|(^|[^#])#(?!#)\s*\w/.test(body) ? "token pasting or stringizing"
          : /(^|[^=!<>])=(?!=)|\+\+|--|[-+*/%&|^]=|<<=|>>=/.test(plain) ? "an assignment"
          : !/\w\s*\(|\)\s*\{/.test(body) ? "neither a call nor a compound literal" : undefined;
        if (why) err({ code: "CARAT-HDR-004", module: mod, fn: name, message: `datum macro ${name} expands to ${why}: a datum macro may only expand to a call or a compound literal`, patch: `make it a static inline function in the datum, or move it into the habit` });
      }
      if (/;/.test(body) && !/^do\s*\{[\s\S]*\}\s*while\s*\(\s*0\s*\)$/.test(body))
        err({ code: "CARAT-MACRO-001", module: mod, fn: name, message: `statement macro ${name} is not wrapped in do { … } while (0): an unbraced if detaches its tail`, patch: `#define ${name}(${params}) do { ${body.replace(/;\s*$/, "")}; } while (0)  (or a static inline function)` });
      else if (!/;/.test(body) && body && !(body.startsWith("(") && body.endsWith(")")))
        err({ code: "CARAT-MACRO-001", module: mod, fn: name, message: `expression macro ${name} is not parenthesized as a whole: precedence leaks out`, patch: `#define ${name}(${params}) (${body})  (or a static inline function)` });
      for (const prm of params.split(",").map((s) => s.trim()).filter((s) => s && s !== "...")) {
        for (const occ of body.matchAll(new RegExp(`\\b${prm}\\b`, "g"))) {
          const before = body.slice(0, occ.index).trimEnd(), after = body.slice(occ.index! + prm.length).trimStart();
          const prev = before.at(-1) ?? "", next = after[0] ?? "";
          if (prev === "#" || before.endsWith("##") || after.startsWith("##")) continue;
          if ("(,".includes(prev) && "),".includes(next)) continue;
          if (prev === "(" && next === "*") continue; /* a type in a cast: (T *) */
          err({ code: "CARAT-MACRO-001", module: mod, fn: name, message: `parameter '${prm}' of macro ${name} is used without parentheses`, patch: `write (${prm})` });
          break;
        }
      }
    }
  }
}

function compileStrict(file: string) {
  const r = run(["clang", STD, ...INC, ...WARN, "-fsyntax-only", file], { allowFail: true });
  if (r.code !== 0)
    for (const line of r.err.split("\n").filter((l) => /error:/.test(l)))
      err({ code: "CARAT-CC-001", module: moduleName(file), message: line.trim() });
}

// ---------------------------------------------------------------- datum: items, hash, lock
function headerItems(header: string): Map<string, string> {
  // clang's text AST dump keeps annotate strings (the JSON dump drops them), so
  // ceilings and floors are part of each item's hash. Addresses, source
  // locations, tree-drawing glyphs, and use markers are stripped in header
  // positions only: layout and comments never count, while variable names like
  // `used`/`referenced` and datum macros do.
  const dump = run(["clang", STD, ...INC, "-x", "c", "-fsyntax-only", "-Xclang", "-ast-dump", "-fno-color-diagnostics", header]).out;
  const pathRe = /([\w./-]+\.[ch]):\d+:\d+/g;
  let cur = header;
  const items = new Map<string, string[]>();
  let anon = 0;
  const stripOutsideQuotes = (s: string, fn: (seg: string) => string) =>
    s.replace(/("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*')|([^"']+)/g, (m, q, plain) => (q ? m : fn(plain)));
  const canon = (l: string) => {
    const pm = l.match(/^([|` ]*)-/);
    const depth = pm ? pm[1]!.length : 0;
    let s = pm ? l.slice(pm[0].length) : l;
    // Strip leading AST node header: NodeKind 0xADDR <range> loc... [implicit] [referenced] [used]
    s = s.replace(
      /^(\w+)\s+0x[0-9a-f]+(?:\s+<[^>]*>)*(?:\s+(?:[\w./-]+\.[ch]:\d+:\d+|(?:line|col):\d+(?::\d+)?|<invalid sloc>))*(?:\s+(?:implicit|referenced|used)(?=\s+(?:(?:referenced|used)\s+)*\w+\s+'|\s*$|\s+'))*/,
      "$1",
    );
    s = stripOutsideQuotes(s, (seg) =>
      seg.replace(/\b0x[0-9a-f]+\b/g, "").replace(pathRe, "").replace(/\b(?:line|col):\d+(?::\d+)?/g, ""),
    );
    return `${depth}:${s.replace(/\s+/g, " ").trim()}`;
  };
  // Group top-level declarations with their children, then keep those that
  // begin in the header, or (macro-made static asserts) mention it.
  type Block = { head: string; file: string; lines: string[] };
  const blocks: Block[] = [];
  for (const line of dump.split("\n")) {
    if (/^[|`]-/.test(line)) {
      const begin = line.match(/<([^,>]+)/)?.[1] ?? "";
      const bp = begin.match(/^([\w./-]+\.[ch]):/);
      blocks.push({ head: line, file: bp ? bp[1]! : cur, lines: [] });
    } else if (blocks.length && line.trim()) blocks[blocks.length - 1]!.lines.push(line);
    for (const m of line.matchAll(pathRe)) cur = m[1]!;
  }
  for (const b of blocks) {
    const mine = b.file === header || (/^[|`]-StaticAssertDecl/.test(b.head) && b.lines.some((l) => l.includes(header)));
    if (!mine || /\bimplicit\b/.test(b.head)) continue;
    const kind = b.head.match(/^[|`]-(\w+)/)![1]!;
    const floor = b.lines.join(" ").match(/"(carat:floor:[^"]*)"/)?.[1];
    let key: string;
    if (kind === "StaticAssertDecl") {
      key = floor ? (items.has("StaticAssertDecl:evidence_floor") ? `StaticAssertDecl:evidence_floor#${anon++}` : "StaticAssertDecl:evidence_floor")
        : `StaticAssertDecl:#${anon++}`;
    } else {
      const name = b.head.match(/(?:col:\d+|:\d+:\d+)\s+(?:(?:used|referenced)\s+)*(\w+)\s'/)?.[1]
        ?? b.head.match(/\bstruct\s+(\w+)\s+definition/)?.[1] ?? `#${anon++}`;
      key = `${kind}:${name}`;
    }
    items.set(key, [canon(b.head), ...b.lines.map(canon)]);
  }
  // Hash datum macros too (the preprocessor hides them from the AST).
  const raw = readFileSync(header, "utf8")
    .replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, " "))
    .replace(/\/\/[^\n]*/g, "")
    .replace(/\\\n/g, " ");
  const lines = raw.split("\n").map((l) => l.trim());
  const directives = lines.filter((l) => l.startsWith("#"));
  const guard = directives[0]?.match(/^#\s*ifndef\s+(\w+)/)?.[1];
  for (const d of directives) {
    const dm = d.match(/^#\s*define\s+(\w+)(?:\(([^)]*)\))?(?:\s+(.*))?$/);
    if (!dm) continue;
    const [, mName, mParams, mBody] = [dm[0], dm[1]!, dm[2], (dm[3] ?? "").trim()];
    if (guard && mName === guard && mParams === undefined && !mBody) continue;
    const sig = mParams !== undefined ? `${mName}(${mParams.replace(/\s+/g, "")})` : mName;
    items.set(`Macro:${mName}`, [`#define ${sig} ${mBody.replace(/\s+/g, " ").trim()}`]);
  }
  const out = new Map<string, string>();
  for (const [k, v] of items) out.set(k, createHash("sha256").update(v.join("\n")).digest("hex").slice(0, 16));
  return out;
}

// The habit's hash covers its preprocessed tokens: comments and layout never
// make a proof stale; a changed token, macro or included header does.
function habitHash(file: string) {
  const pp = run(["clang", STD, ...INC, "-E", "-P", file]).out.replace(/\s+/g, " ").trim();
  return createHash("sha256").update(pp).digest("hex").slice(0, 16);
}

function datumHash(header: string) {
  const items = [...headerItems(header).entries()].sort();
  return createHash("sha256").update(JSON.stringify(items)).digest("hex").slice(0, 16);
}

// ---------------------------------------------------------------- evidence floors
const GRADES = ["refuted", "assumed", "checked", "proven"];
function enforceFloors(p: Program) {
  const ledgerPath = "evidence/ledger.json";
  const ledger: any[] = existsSync(ledgerPath) ? JSON.parse(readFileSync(ledgerPath, "utf8")) : [];
  for (const m of p.modules) {
    if (!m.header) continue;
    const text = readFileSync(m.header, "utf8");
    const fl = text.match(/CARAT_EVIDENCE_FLOOR\("([^"]*)"\)/);
    if (!fl) continue;
    const dh = datumHash(m.header);
    const hh = habitHash(m.file);
    const claims = claimsOf(m.header, p);
    for (const kv of fl[1]!.split(",")) {
      const [kind, floor] = kv.split("=").map((s) => s.trim());
      for (const c of claims.filter((c) => c.kind === kind)) {
        const e = ledger.find((x) => x.module === m.name && x.claim === c.name);
        let grade = e?.grade ?? "assumed";
        if (e && (e.datum !== dh || e.habit !== hh)) grade = "assumed";
        if (GRADES.indexOf(grade) < GRADES.indexOf(floor!))
          err({ code: "CARAT-EVID-001", module: m.name, fn: c.name, message: `evidence floor ${kind}: ${floor}, but '${c.name}' grades ${grade}${e && grade === "assumed" ? " (stale: the datum or habit changed since it was proven)" : ""}`, patch: `run: bun tools/carat.ts prove ${m.name}` });
      }
    }
  }
}

// ---------------------------------------------------------------- prove (CBMC)
type Claim = { kind: "law" | "invariant" | "total"; name: string; status?: string };
function claimsOf(header: string, p: Program): Claim[] {
  const text = readFileSync(header, "utf8");
  const out: Claim[] = [];
  for (const m of text.matchAll(/static inline bool (law_\w+)\([^)]*\)\s*CARAT_LAW\("(\w+)"\)/g))
    out.push({ kind: "law", name: m[1]!, status: m[2]! });
  for (const m of text.matchAll(/static inline bool (\w+)\([^)]*\)\s*CARAT_INVARIANT/g)) {
    out.push({ kind: "invariant", name: `${m[1]}:establish` });
    out.push({ kind: "invariant", name: `${m[1]}:preserve` });
  }
  const mod = moduleName(header);
  for (const f of p.fns.values())
    if (f.module === mod && !f.internal && has(f, "carat:total")) out.push({ kind: "total", name: f.name });
  return out;
}

function fnParams(header: string, fname: string): { name: string; type: string }[] {
  const text = readFileSync(header, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const m = text.match(new RegExp(`\\b${fname}\\s*\\(([^)]*)\\)`));
  if (!m) return [];
  return m[1]!.split(",").map((s) => s.trim()).filter((s) => s && s !== "void").map((s) => {
    const arr = s.match(/^(.*?)(\w+)\s*\[(?:static\s+)?(\w+)\]$/);
    if (arr) return { name: arr[2]!, type: `${arr[1]!.trim()}[${arr[3]}]` };
    const mm = s.match(/^(.*?)(\w+)$/)!;
    return { name: mm[2]!, type: mm[1]!.trim() };
  });
}

const owns = (mod: string, T: string) => T === mod || T.startsWith(`${mod}_`);

// Slice-shaped types get real memory of a nondeterministic length.
const SLICES = new Map<string, [string, string]>();
for (const d of ["include", "examples"])
  for (const f of readdirSync(d).filter((x) => x.endsWith(".h")))
    for (const m of readFileSync(join(d, f), "utf8").matchAll(/typedef struct \{\s*const uint8_t \*(\w+);\s*size_t (\w+);\s*\} (\w+);/g))
      SLICES.set(m[3]!, [m[1]!, m[2]!]);

// ---- proof-driver generation ----
// Values of a module's own types come from its CARAT_GENERATOR when the datum
// has one (states reachable through the public API, as Hedron §12.1 asks);
// otherwise they are nondeterministic with the invariant assumed. A
// (byte pointer, size_t) parameter pair is real memory of that size.
type Param = { name: string; type: string };
type Gen = { name: string; params: Param[] };
type Ctx = { mod: string; invName?: string; gen?: Gen; bound?: number; owned: "gen" | "fresh" };
type Arg = { decl: string; use: string; post?: string };
let fresh = 0;
const BYTE_PTR = /^(uint8_t|void|char|unsigned char)\s*\*$/;
// Objects are capped at 1 TiB: CBMC's pointer encoding (16 object bits) cannot
// represent offsets in larger objects. Recorded in every route.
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
  const sl = SLICES.get(base);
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

function driverBody(p: Program, m: Module, c: Claim, ctx: Ctx): string {
  const hdr = m.header!;
  if (c.kind === "law") {
    const ps = genArgs(fnParams(hdr, c.name), ctx);
    return `${ps.map((x) => x.decl).join("\n  ")}\n  __CPROVER_assert(${c.name}(${ps.map((x) => x.use).join(", ")}), "${c.name}");`;
  }
  if (c.kind === "total") {
    const ps = genArgs(fnParams(hdr, c.name), ctx);
    return `${ps.map((x) => x.decl).join("\n  ")}\n  (void)${c.name}(${ps.map((x) => x.use).join(", ")});`;
  }
  // invariant: establishment through constructors (*_new, *_init) on fresh
  // values; preservation through every other public function that takes a
  // mutable pointer to the type, on generated (or invariant-assumed) values.
  const establish = c.name.endsWith(":establish");
  const isCtor = (f: Fn) => /_(new|init)$/.test(f.name);
  const list = [...p.fns.values()].filter((f) => f.module === m.name && !f.internal && (establish ? isCtor(f)
    : !isCtor(f) && fnParams(hdr, f.name).some((t) => t.type.endsWith("*") && !/\bconst\b/.test(t.type) && owns(m.name, t.type.slice(0, -1).trim()))));
  const parts = list.map((f) => {
    const args = genArgs(fnParams(hdr, f.name), { ...ctx, owned: establish ? "fresh" : "gen" });
    const call = `${f.name}(${args.map((a) => a.use).join(", ")})`;
    const posts = args.filter((a) => a.post).map((a) => `${ctx.invName}(&${a.post})`).join(" && ");
    const ret = readFileSync(hdr, "utf8").replace(/\/\*[\s\S]*?\*\//g, "").match(new RegExp(`([\\w\\s*]+?)\\s+\\**${f.name}\\s*\\(`))?.[1]?.trim().split(/\s+/).pop();
    const guardOk = establish && ret !== "void" ? `if (${call} == 0)` : `(void)${call};`;
    return `{ ${args.map((a) => a.decl).join(" ")}\n    ${guardOk} __CPROVER_assert(${posts || "1"}, "${ctx.invName} after ${f.name}"); }`;
  });
  return parts.join("\n  ") || `/* VACUOUS */`;
}

// A proof that runs past PROVE_TIMEOUT is retried with bounded lengths, then
// graded assumed: a slow proof is never reported as proven.
const PROVE_TIMEOUT = 300_000;
function cbmc(hf: string, m: Module, unwind = 300) {
  const t0 = performance.now();
  const r = run(["cbmc", hf, m.file, ...INC, "--function", "carat_harness", "--bounds-check", "--pointer-check",
    "--signed-overflow-check", "--unsigned-overflow-check", "--undefined-shift-check", "--div-by-zero-check",
    "--conversion-check", "--unwind", String(unwind), "--unwinding-assertions", "--no-standard-checks", "--object-bits", "16", "--sat-solver", "cadical", "--c23"], { allowFail: true, timeout: PROVE_TIMEOUT });
  const timedOut = r.killed || performance.now() - t0 >= PROVE_TIMEOUT - 500;
  const allFailed = [...r.out.matchAll(/\[(.*?)\] (.*?): FAILURE/g)].map((x) => `${x[1]}: ${x[2]}`);
  const reached = allFailed.some((x) => x.includes("carat_reach"));
  const failed = allFailed.filter((x) => !x.includes("carat_reach"));
  return { r, secs: (performance.now() - t0) / 1000, reached, failed, timedOut, unwindOnly: !timedOut && failed.length > 0 && failed.every((x) => /unwind/.test(x)) };
}

function prove(p: Program, only: string[], staleOnly = false) {
  mkdirSync("build/prove", { recursive: true });
  mkdirSync("evidence", { recursive: true });
  const ledgerPath = "evidence/ledger.json";
  let ledger: any[] = existsSync(ledgerPath) ? JSON.parse(readFileSync(ledgerPath, "utf8")) : [];
  for (const m of p.modules) {
    if (!m.header || (only.length && !only.includes(m.name))) continue;
    const claims = claimsOf(m.header, p);
    if (!claims.length) continue;
    const text = readFileSync(m.header, "utf8");
    const invName = text.match(/static inline bool (\w+)\([^)]*\)\s*CARAT_INVARIANT/)?.[1];
    const dh = datumHash(m.header);
    const hh = habitHash(m.file);
    const gm = text.replace(/\/\*[\s\S]*?\*\//g, "").match(/static inline void (\w+)\(([^)]*)\)\s*CARAT_GENERATOR/);
    const gen = gm ? { name: gm[1]!, params: fnParams(m.header, gm[1]!) } : undefined;
    for (const c of claims) {
      if (staleOnly) {
        const old = ledger.find((x) => x.module === m.name && x.claim === c.name);
        if (old && old.datum === dh && old.habit === hh) continue;
      }
      const write = (ctx: Ctx, tag: string) => {
        fresh = 0;
        const body = driverBody(p, m, c, ctx);
        // The last statement must FAIL: if it cannot be reached, the assumptions
        // contradict each other and every other property holds vacuously.
        const hf = `build/prove/${m.name}__${c.name.replace(/:/g, "_")}${tag}.c`;
        writeFileSync(hf, `#include <stdint.h>\n#include <stdlib.h>\n#include "${basename(m.header!)}"\nvoid carat_harness(void) {\n  ${body}\n  __CPROVER_assert(0, "carat_reach");\n}\n`);
        return { hf, vacuous: body.includes("/* VACUOUS */") };
      };
      const ctx: Ctx = { mod: m.name, invName, gen, owned: "gen" };
      const d = write(ctx, "");
      let res = cbmc(d.hf, m);
      let grade = res.timedOut ? "assumed" : res.reached && !res.failed.length && !d.vacuous && !/UNKNOWN/.test(res.r.out) ? "proven" : res.failed.length ? "refuted" : "assumed";
      let route = `cbmc 6.11 (bit-precise, cadical, loops fully unwound, objects <= 1 TiB${gen ? `, states from ${gen.name}` : ""})`;
      let secs = res.secs;
      // A loop with no invariant over an unbounded length cannot be fully
      // unwound: bound the lengths and grade the claim checked (Hedron §12.1).
      // Bounded reruns: lengths <= 64 with loops unrolled at most 70 times, then
      // lengths <= 16 with loops at most 20 (enough for every length-driven
      // loop at that bound; a loop that needs more fails its unwinding
      // assertion and the claim stays assumed).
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
      const unreachable = !res.reached && !res.failed.length && /\*\* Results:/.test(res.r.out);
      const entry = { module: m.name, claim: c.name, kind: c.kind, status: c.status, grade, route, seconds: Number(secs.toFixed(2)), datum: dh, habit: hh, failures: failed,
        error: grade === "proven" || grade === "checked" || failed.length ? undefined : res.timedOut ? `timed out after ${PROVE_TIMEOUT / 1000}s, also with lengths <= 64 and <= 16` : d.vacuous ? "no function to check this claim against (vacuous)" : unreachable ? "the driver's end is unreachable: its assumptions contradict (vacuous)" : (res.r.err || res.r.out).split("\n").slice(-5).join(" ") };
      ledger = ledger.filter((x) => !(x.module === m.name && x.claim === c.name));
      ledger.push(entry);
      console.log(`${grade.padEnd(8)} ${m.name}.${c.name}  (${entry.seconds}s)${failed.length ? "  " + failed.join(" | ") : ""}${entry.error ? "  " + entry.error : ""}`);
    }
  }
  writeFileSync(ledgerPath, JSON.stringify(ledger, null, 1) + "\n");
}

// ---------------------------------------------------------------- spec (law mutation)
// A mutant that changes what a public function returns or leaves behind, while
// every law, invariant and totality claim still holds, shows a promise nobody
// wrote down (CC-29). "Changes" is decided by CBMC, not by the tests: the
// original and the mutant run side by side on the same generated inputs, and
// any difference is a counterexample. Lengths are bounded (SPEC_BOUND), so
// "equal" means equal up to that bound; "differs" is always a real witness.
const SPEC_BOUND = 8;
const SPEC_TIMEOUT = 60_000;
const SPEC_ARRAY = 3;
type Field = { type: string; name: string; arr?: string };
const STRUCTS = new Map<string, Field[]>();
for (const d of ["include", "examples"])
  for (const f of readdirSync(d).filter((x) => x.endsWith(".h"))) {
    const t = readFileSync(join(d, f), "utf8").replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
    const addStruct = (name: string, body: string) => {
      const fields: Field[] = [];
      for (const decl of body.split(";").map((s) => s.trim()).filter(Boolean)) {
        const a = decl.match(/^(.*?)(\w+)\s*\[(\w+)\]$/);
        if (a) { fields.push({ type: a[1]!.trim(), name: a[2]!, arr: a[3] }); continue; }
        const s = decl.match(/^(.*?)(\w+)$/);
        if (s) fields.push({ type: s[1]!.trim(), name: s[2]! });
      }
      STRUCTS.set(name, fields);
    };
    for (const m of t.matchAll(/typedef struct(?:\s+\w+)?\s*\{([^{}]*)\}\s*(\w+)\s*;/g)) addStruct(m[2]!, m[1]!);
    for (const m of t.matchAll(/(?<!typedef\s)struct\s+(\w+)\s*\{([^{}]*)\}\s*;/g)) if (!STRUCTS.has(m[1]!)) addStruct(m[1]!, m[2]!);
  }
function retType(header: string, fname: string): string {
  const t = readFileSync(header, "utf8").replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
  const m = t.match(new RegExp(`(?:^|[;}\\n])\\s*(?:\\[\\[\\w+\\]\\]\\s*)?([A-Za-z_][\\w\\s]*?[\\s*]+)${fname}\\s*\\(`));
  return (m?.[1] ?? "void").replace(/\s+/g, " ").replace(/\s*\*\s*/g, " *").trim();
}
// The function whose body holds `line` in `file`.
function fnAtLine(file: string, line: number): string | undefined {
  const j = JSON.parse(run(["clang", STD, ...INC, "-fsyntax-only", "-Xclang", "-ast-dump=json", file]).out);
  let cur = file, ln = 0, found: string | undefined;
  const pos = (loc: any) => {
    if (!loc || typeof loc !== "object") return ln;
    if (loc.expansionLoc) return pos(loc.expansionLoc);
    if (typeof loc.file === "string") cur = loc.file;
    if (typeof loc.line === "number") ln = loc.line;
    return ln;
  };
  for (const n of j.inner ?? []) {
    pos(n.loc);
    const a = pos(n.range?.begin), b = pos(n.range?.end);
    if (n.kind === "FunctionDecl" && cur === file && n.inner?.some((c: any) => c.kind === "CompoundStmt") && a <= line && line <= b) found = n.name;
  }
  return found;
}
// Two passes: loops unrolled SPEC_BOUND + 4 times first (enough for every
// loop driven by a length <= SPEC_BOUND), then 300 only when the short pass
// failed on nothing but its unwinding assertions. A property failure in the
// short pass is a real execution: paths past the bound are cut, not continued.
function cbmcFiles(files: string[], opts: { checks: boolean; defs?: string[] }) {
  const short = cbmcOnce(files, opts, SPEC_BOUND + 4);
  const onlyUnwind = !short.timedOut && short.failed.length > 0 && short.failed.every((x) => /unwind/.test(x));
  return onlyUnwind ? cbmcOnce(files, opts, 300) : short;
}
function cbmcOnce(files: string[], opts: { checks: boolean; defs?: string[] }, unwind: number) {
  const checks = opts.checks ? ["--bounds-check", "--pointer-check", "--signed-overflow-check", "--unsigned-overflow-check", "--undefined-shift-check", "--div-by-zero-check", "--conversion-check"] : [];
  const t0 = performance.now();
  const r = run(["cbmc", ...files, ...INC, ...(opts.defs ?? []), "--function", "carat_harness", ...checks, "--unwind", String(unwind), "--unwinding-assertions", "--no-standard-checks", "--object-bits", "16", "--sat-solver", "cadical", "--c23"], { allowFail: true, timeout: SPEC_TIMEOUT });
  const timedOut = r.killed || performance.now() - t0 >= SPEC_TIMEOUT - 500;
  const allFailed = [...r.out.matchAll(/\[(.*?)\] (.*?): FAILURE/g)].map((x) => `${x[1]}: ${x[2]}`);
  const noBody = [...new Set([...(r.out + r.err).matchAll(/no body for (?:function|callee) '?(\w+)'?/g)].map((x) => x[1]!))];
  return { r, reached: allFailed.some((x) => x.includes("carat_reach")), failed: allFailed.filter((x) => !x.includes("carat_reach")), noBody, timedOut };
}
// Two worlds: every input is built twice from the same nondeterministic
// values, once for the original and once for the mutant, so neither run can
// see the other's writes. Buffers get identical contents in separate memory.
type World = { declA: string[]; declB: string[]; useA: string[]; useB: string[]; post: string[]; unmodelled?: string };
// Fixed-size buffers keep memcpy and memcmp concrete, so CBMC never unrolls
// them to the symbolic limit; the length handed to the function stays
// nondeterministic up to the bound.
const SPEC_PRELUDE = `static int carat_spec_bytes_eq(const uint8_t *a, const uint8_t *b, size_t n) {
  for (size_t i = 0; i < n; i++) { if (a[i] != b[i]) return 0; }
  return 1;
}`;
const PTR_EQ = (a: string, b: string) => `(((${a}) == 0) == ((${b}) == 0) && __CPROVER_POINTER_OFFSET(${a}) == __CPROVER_POINTER_OFFSET(${b}))`;
// Equality as the datum can see it: slices by content, pointers by offset
// within their object, structs field by field (never padding).
function obsEq(type: string, a: string, b: string, depth = 0): string {
  const base = type.replace(/\b(const|volatile)\b/g, "").replace(/\s+/g, " ").trim();
  const sl = SLICES.get(base);
  if (sl) return `(${a}.${sl[1]} == ${b}.${sl[1]} && carat_spec_bytes_eq(${a}.${sl[0]}, ${b}.${sl[0]}, ${a}.${sl[1]}))`;
  if (base.endsWith("*")) return PTR_EQ(a, b);
  const fs = STRUCTS.get(base);
  if (fs && depth < 4)
    return fs.length ? fs.map((f) => (f.arr ? `memcmp(${a}.${f.name}, ${b}.${f.name}, sizeof ${a}.${f.name}) == 0` : obsEq(f.type, `${a}.${f.name}`, `${b}.${f.name}`, depth + 1))).join(" && ") : "1";
  return `${a} == ${b}`;
}
type ObsResult = { declA: string[]; declB: string[]; checks: string[]; unmodelled?: string };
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
      // an array of slices (str8 parts[], n): up to SPEC_ARRAY views, each over its own bytes
      const ET = base.slice(0, -1).trim(), esl = SLICES.get(ET);
      if (!esl) { w.unmodelled = `a (${base}, size_t) pair is not modelled`; return w; }
      const K = SPEC_ARRAY;
      w.declA.push(`uint8_t ${v}_bytes[${K}][${SPEC_BOUND}]; ${ET} ${v}[${K}]; for (size_t k = 0; k < ${K}; k++) { size_t len; __CPROVER_assume(len <= ${SPEC_BOUND}); ${v}[k] = (${ET}){.${esl[0]} = ${v}_bytes[k], .${esl[1]} = len}; } size_t ${v}_n; __CPROVER_assume(${v}_n <= ${K});`);
      w.useA.push(v, `${v}_n`); w.useB.push(v, `${v}_n`); /* read-only views: shared */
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
    if (SLICES.has(base) && base !== "carat_untrusted_bytes") {
      const sl = SLICES.get(base)!;
      w.declA.push(`uint8_t ${v}_p[${SPEC_BOUND}]; size_t ${v}_n; __CPROVER_assume(${v}_n <= ${SPEC_BOUND}); ${base} ${v} = {.${sl[0]} = ${v}_p, .${sl[1]} = ${v}_n};`);
      w.useA.push(v); w.useB.push(v); /* read-only view: shared */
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
        w.post.push(...g.post); // the generator's buffers (an arena's storage) are observable too
      } else {
        // no generator: the copy shares any memory the state points to, so the
        // two runs are not independent. Equivalence is then not decided.
        if ((STRUCTS.get(T) ?? []).some((f) => f.type.trim().endsWith("*"))) { w.unmodelled = `${T} owns memory and its datum has no CARAT_GENERATOR`; return w; }
        w.declA.push(`${T} ${v};${ctx.invName ? ` __CPROVER_assume(${ctx.invName}(&${v}));` : ""}`);
        w.declB.push(`${T} ${v}_b = ${v};`);
      }
      w.useA.push(isPtr ? `&${v}` : v); w.useB.push(isPtr ? `&${v}_b` : `${v}_b`);
      if (isPtr && mutable) {
        const obs = observers(T, v, `${v}_b`);
        if (obs.unmodelled) { w.unmodelled = obs.unmodelled; return w; }
        w.declA.push(...obs.declA); w.declB.push(...obs.declB);
        w.post.push(...(obs.checks.length ? obs.checks : [obsEq(T, v, `${v}_b`)]));
      }
      continue;
    }
    const valid = T === "carat_instant" ? ` __CPROVER_assume(carat_instant_valid(${v}));` : "";
    if (isPtr) {
      w.declA.push(`${T} ${v};${valid}`); w.declB.push(`${T} ${v}_b = ${v};`);
      w.useA.push(`&${v}`); w.useB.push(`&${v}_b`);
      if (mutable) w.post.push(obsEq(T, v, `${v}_b`));
      continue;
    }
    w.declA.push(`${base} ${v};${valid}`);
    w.useA.push(v); w.useB.push(v);
  }
  return w;
}

function specCheck(p: Program, mutant: { module: string; file: string; line: number }) {
  const t0 = performance.now();
  const secs = () => Number(((performance.now() - t0) / 1000).toFixed(2));
  const m = p.modules.find((x) => x.name === mutant.module);
  if (!m?.header || !claimsOf(m.header, p).length) return { ...mutant, verdict: "no-claims", seconds: secs() };
  const hdr = m.header;
  const text = readFileSync(hdr, "utf8");
  const invName = text.match(/static inline bool (\w+)\([^)]*\)\s*CARAT_INVARIANT/)?.[1];
  const gm = text.replace(/\/\*[\s\S]*?\*\//g, "").match(/static inline void (\w+)\(([^)]*)\)\s*CARAT_GENERATOR/);
  const gen = gm ? { name: gm[1]!, params: fnParams(hdr, gm[1]!) } : undefined;
  const usesTasks = /carat_task\.h/.test(readFileSync(m.file, "utf8") + text);
  const extra = usesTasks ? ["src/carat_task.c"] : [];
  const defs = usesTasks ? ["-DCARAT_PURE"] : [];
  const dir = `build/spec/${mutant.module}`;
  mkdirSync(dir, { recursive: true });
  const tag = `${basename(dirname(mutant.file))}_${mutant.line}`;
  // Which public functions can reach the mutated line (the module's call graph).
  const hit = fnAtLine(m.file, mutant.line);
  const fnsHere = m.fns;
  const reaches = (from: Fn, seen = new Set<string>()): boolean => {
    if (from.name === hit) return true;
    if (seen.has(from.name)) return false;
    seen.add(from.name);
    // a function named as a value (a callback for carat_par_for) is reached too
    return [...from.calls, ...from.refs].some((c) => { const g = fnsHere.find((x) => x.name === c); return !!g && reaches(g, seen); });
  };
  const pubAll = fnsHere.filter((f) => !f.internal && new RegExp(`\\b${f.name}\\s*\\(`).test(text));
  const pub = hit ? pubAll.filter((f) => reaches(f)) : pubAll;
  if (hit && !pub.length) return { ...mutant, verdict: "equivalent", why: `no public function reaches ${hit}`, mutated: hit, seconds: secs() };
  // 1. Do the claims notice? Any failure on the mutant (a law, an invariant, a
  //    trap a total function must not reach, a loop that no longer ends) does.
  const ctx: Ctx = { mod: m.name, invName, gen, owned: "gen", bound: SPEC_BOUND };
  const undecided: string[] = [];
  for (const c of claimsOf(hdr, p)) {
    if (c.kind === "total" && !pub.some((f) => f.name === c.name)) continue;
    fresh = 0;
    const body = driverBody(p, m, c, ctx);
    if (body.includes("/* VACUOUS */")) continue;
    const hf = `${dir}/${tag}__${c.name.replace(/:/g, "_")}.c`;
    writeFileSync(hf, `#include <stdint.h>\n#include <stdlib.h>\n#include "${basename(hdr)}"\nvoid carat_harness(void) {\n  ${body}\n  __CPROVER_assert(0, "carat_reach");\n}\n`);
    const res = cbmcFiles([hf, mutant.file, ...extra], { checks: true, defs });
    if (res.failed.length) return { ...mutant, verdict: "caught", by: c.name, witness: res.failed[0], mutated: hit, seconds: secs() };
    if (res.timedOut || !res.reached) undecided.push(c.name);
  }
  // 2. Every claim holds on the mutant. Does a public function that reaches the
  //    mutated line behave differently, as the datum can observe it?
  const names = pubAll.map((f) => f.name);
  const ren = (pre: string) => names.map((n) => `#define ${n} ${pre}_${n}`).join("\n");
  const abs = (f: string) => join(process.cwd(), f);
  writeFileSync(`${dir}/${tag}__orig.c`, `${ren("orig")}\n#include "${abs(m.file)}"\n`);
  writeFileSync(`${dir}/${tag}__mut.c`, `${ren("mut")}\n#include "${abs(mutant.file)}"\n`);
  // Observers of a state type: public functions marked CARAT_OBSERVER whose
  // first parameter is a const pointer to it (including multi-argument observers).
  const observers = (T: string, a: string, b: string): ObsResult => {
    const out: ObsResult = { declA: [], declB: [], checks: [] };
    for (const f of pubAll.filter((x) => has(x, "carat:observer"))) {
      const ps = fnParams(hdr, f.name);
      if (!ps.length || !/\bconst\b/.test(ps[0]!.type) || ps[0]!.type.replace(/\bconst\b|\*/g, "").trim() !== T) continue;
      if (ps.length === 1) {
        out.checks.push(obsEq(retType(hdr, f.name), `orig_${f.name}(&${a})`, `mut_${f.name}(&${b})`));
        continue;
      }
      const ex = twoWorlds(ps.slice(1), { ...ctx, gen: undefined }, () => ({ declA: [], declB: [], checks: [] }));
      if (ex.unmodelled) return { declA: [], declB: [], checks: [], unmodelled: `observer ${f.name}: ${ex.unmodelled}` };
      out.declA.push(...ex.declA); out.declB.push(...ex.declB);
      const argsA = [`&${a}`, ...ex.useA].join(", "), argsB = [`&${b}`, ...ex.useB].join(", ");
      out.checks.push(obsEq(retType(hdr, f.name), `orig_${f.name}(${argsA})`, `mut_${f.name}(${argsB})`), ...ex.post);
    }
    return out;
  };
  pub.sort((a, b) => Number(b.name === hit) - Number(a.name === hit));
  let unknown: string | undefined;
  for (const f of pub) {
    fresh = 0;
    const w = twoWorlds(fnParams(hdr, f.name), ctx, observers);
    if (w.unmodelled) { unknown ??= `${f.name}: ${w.unmodelled}`; continue; }
    const R = retType(hdr, f.name);
    const ret = R === "void" ? `orig_${f.name}(${w.useA.join(", ")});\n  mut_${f.name}(${w.useB.join(", ")});`
      : `${R} r1 = orig_${f.name}(${w.useA.join(", ")});\n  ${R} r2 = mut_${f.name}(${w.useB.join(", ")});`;
    const eq = [...(R === "void" ? [] : [obsEq(R, "r1", "r2")]), ...w.post].join(" && ") || "1";
    const hf = `${dir}/${tag}__eq_${f.name}.c`;
    writeFileSync(hf, `#include <stdint.h>\n#include <stdlib.h>\n#include <string.h>\n${ren("orig")}\n#include "${basename(hdr)}"\n${SPEC_PRELUDE}\n${names.map((n) => `extern __typeof__(orig_${n}) mut_${n};`).join("\n")}\nvoid carat_harness(void) {\n  ${w.declA.join("\n  ")}\n  ${w.declB.join("\n  ")}\n  ${ret}\n  __CPROVER_assert(${eq}, "carat_equiv");\n  __CPROVER_assert(0, "carat_reach");\n}\n`);
    const res = cbmcFiles([hf, `${dir}/${tag}__orig.c`, `${dir}/${tag}__mut.c`, ...extra], { checks: true, defs });
    // a difference (in value or in trap behavior) is a gap only if every claim was decided on the mutant
    const trapDiff = res.failed.some((x) => !x.includes("carat_equiv") && !x.includes("unwind") && x.includes("mut_"));
    if (res.failed.some((x) => x.includes("carat_equiv")) || trapDiff)
      return undecided.length ? { ...mutant, verdict: "unknown", why: `${f.name} differs, but ${undecided.join(", ")} did not finish on the mutant`, mutated: hit, seconds: secs() }
        : { ...mutant, verdict: "gap", fn: f.name, mutated: hit, seconds: secs() };
    if (res.timedOut) unknown ??= `${f.name}: timed out after ${SPEC_TIMEOUT / 1000}s`;
    else if (res.noBody.length) unknown ??= `${f.name}: no body for ${res.noBody.join(", ")}`;
    else if (!res.reached) unknown ??= `${f.name}: ${res.failed[0] ?? (res.r.err || res.r.out).split("\n").filter(Boolean).slice(-2).join(" ")}`;
  }
  return { ...mutant, verdict: unknown ? "unknown" : "equivalent", why: unknown, mutated: hit, seconds: secs() };
}

// ---------------------------------------------------------------- main
function defaultFiles() {
  const out: string[] = [];
  for (const d of ["src", "examples"]) for (const f of readdirSync(d)) if (f.endsWith(".c")) out.push(join(d, f));
  return out.sort();
}

function load(files: string[]) {
  return new Program(files.map((f) => parseIR(f, emitIR(f))));
}

const [cmd, ...rest] = process.argv.slice(2);
const json = rest.includes("--json");
const args = rest.filter((a) => a !== "--json");

if (cmd === "check") {
  const t0 = performance.now();
  const files = args.length ? args : defaultFiles();
  const p = load(files.includes("examples/main.c") || args.length ? files : files);
  for (const f of files) compileStrict(f);
  for (const m of p.modules) for (const f of m.fns) checkFn(p, f);
  for (const f of files) astRules(p, f);
  for (const f of files) textRules(f);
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
  const p = load(files.length ? files : defaultFiles());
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
  const ev = ledger.filter((x) => x.module === f.module);
  row("evidence", (m => m ? m[1]! : "no floor")(f.module && existsSync(headerFor(f.file) ?? "") ? readFileSync(headerFor(f.file)!, "utf8").match(/CARAT_EVIDENCE_FLOOR\("([^"]*)"\)/) : null), ev.length ? `${ev.filter((x) => x.grade === "proven").length}/${ev.length} claims proven in ${f.module}` : "none");
  if (m.derivation.length) {
    console.log(`\nderivation:`);
    for (const s of m.derivation) console.log(`  ${s.kind.padEnd(8)} ${s.detail}`);
  }
} else if (cmd === "spec") {
  // batch: [{ module, file, line }]; one JSON verdict per line on stdout
  const batch: { module: string; file: string; line: number }[] = JSON.parse(readFileSync(args[0]!, "utf8"));
  const p = load(defaultFiles());
  for (const mu of batch) console.log(JSON.stringify(specCheck(p, mu)));
} else if (cmd === "datum") {
  const [sub, ...hs] = args;
  const headers = hs.length ? hs : readdirSync("examples").filter((f) => f.endsWith(".h")).sort().map((f) => join("examples", f));
  if (sub === "items") {
    for (const h of headers) for (const [k, v] of headerItems(h)) console.log(`${v}  ${h}  ${k}`);
  } else if (sub === "hash") {
    for (const h of headers) console.log(`${datumHash(h)}  ${h}`);
  } else if (sub === "lock") {
    const lock: Record<string, Record<string, string>> = {};
    for (const h of headers) lock[h] = Object.fromEntries(headerItems(h));
    writeFileSync("datum.lock", JSON.stringify(lock, null, 1) + "\n");
    console.log(`wrote datum.lock (${headers.length} datums)`);
  } else if (sub === "diff") {
    const lock = JSON.parse(readFileSync("datum.lock", "utf8"));
    let changed = 0;
    for (const h of headers) {
      const now = headerItems(h);
      const was: Record<string, string> = lock[h] ?? {};
      for (const [k, v] of now) if (was[k] !== v) { changed++; console.log(`${was[k] ? "changed" : "added  "}  ${h}  ${k}`); }
      for (const k of Object.keys(was)) if (!now.has(k)) { changed++; console.log(`removed  ${h}  ${k}`); }
    }
    console.log(changed ? `${changed} datum item(s) need a signature` : "no datum change: nothing to sign");
    process.exit(changed ? 1 : 0);
  }
} else if (cmd === "prove") {
  const p = load(defaultFiles());
  prove(p, args.filter((a) => a !== "--stale"), args.includes("--stale"));
} else {
  console.log("usage: carat check|bounds|datum|prove (see header of tools/carat.ts)");
  process.exit(2);
}
