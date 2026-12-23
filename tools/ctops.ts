#!/usr/bin/env bun
// ctops: the C-TOPS gate (Testing and Optimization Protocol Suite for C).
//
//   bun tools/ctops.ts gate [--max-tier N] [--json] [--fail-fast]
//   bun tools/ctops.ts baseline          write c-tops-baseline.json (ratchet)
//
// Layer order follows Go-TOPS §3.1; the laws layer runs last. A layer that was
// not evaluated is never reported as a pass. Spec: tops/C-TOPS.md.

import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";

const ROOT = resolve(import.meta.dir, "..");
process.chdir(ROOT);
const OUT = "build/ctops";
// macOS paths are case-insensitive: strip the root without regard to case.
const rel = (f: string) => (f.toLowerCase().startsWith(`${ROOT.toLowerCase()}/`) ? f.slice(ROOT.length + 1) : f);
const STD = "-std=c23";
const INC = ["-Iinclude", "-Iexamples", "-Itests"];
const WARN = "-Wall -Wextra -Wpedantic -Werror -Wshadow -Wconversion -Wdouble-promotion -Wformat=2 -Wundef -Wstrict-prototypes -Wmissing-prototypes -Wswitch-enum -Wvla".split(" ");
const GUARDS = ["-fsanitize=signed-integer-overflow,unsigned-integer-overflow,shift,integer-divide-by-zero,bounds,implicit-integer-truncation,pointer-overflow", "-fsanitize-trap=all"];
const TEST_WARN = ["-Wall", "-Wextra", "-Werror"];
const IS_DARWIN = process.platform === "darwin";
const caratBin = () => process.env.CARAT_BIN ?? "./build/carat";
const defaultExtractorPlugin = () =>
  process.env.CARAT_EXTRACTOR_PLUGIN ?? (IS_DARWIN ? "extractor/carat_extract.dylib" : "extractor/carat_extract.so");
const skipDockerParity = () => process.env.CARAT_SKIP_DOCKER_PARITY === "1";
const skipLean = () => process.env.CARAT_SKIP_LEAN === "1";

function effectiveToolchain() {
  return {
    cc: process.env.CARAT_CC ?? cfg.toolchain?.cc ?? "clang",
    pin: process.env.CARAT_CC_PIN ?? cfg.toolchain?.pin ?? "",
    analysis_cc: process.env.CARAT_ANALYSIS_CC ?? cfg.toolchain?.analysis_cc,
    analysis_pin: process.env.CARAT_ANALYSIS_PIN ?? cfg.toolchain?.analysis_pin,
  };
}

const gateCc = () => effectiveToolchain().cc;
const extraCflags = () => (process.env.CARAT_EXTRA_CFLAGS ?? "").split(/\s+/).filter(Boolean);

function resolveLLVMTool(envVar: string, names: string[], xcrunName: string): string[] | null {
  const fromEnv = process.env[envVar];
  if (fromEnv) return [fromEnv];
  for (const n of names) if (which(n)) return [n];
  if (IS_DARWIN && which("xcrun")) return ["xcrun", xcrunName];
  return null;
}

type Outcome = "pass" | "fail" | "skip" | "not-run" | "not-reached" | "vacuous" | "tool-missing";
type Verdict = "allow" | "ack" | "held" | "refuse" | "not-evaluated";
type Layer = { id: string; tier: number; outcome: Outcome; detail: string; metrics?: any; ms?: number };
type Law = { id: string; condition: string; title: string; reader: string; ref: string[]; severity: "hard" | "soft" | "advice" };

const cfg: any = Bun.YAML.parse(readFileSync("c-tops.yaml", "utf8"));
const LAWS: Law[] = (Bun.YAML.parse(readFileSync("tops/laws.yaml", "utf8")) as any).laws;
const profiles: Record<string, any> = {};
for (const f of readdirSync("tops/profiles")) {
  const p: any = Bun.YAML.parse(readFileSync(join("tops/profiles", f), "utf8"));
  profiles[p.class] = p;
}
const modules: { file: string; class: string; name: string }[] = cfg.modules.map((m: any) => ({ ...m, name: basename(m.file, ".c") }));
const prodFiles = modules.map((m) => m.file);
const testOf = (m: { name: string }) => `tests/${m.name}_test.c`;
const required = (layer: string) => modules.some((m) => profiles[m.class]?.required?.includes(layer));

const args = process.argv.slice(2);
const cmd = args[0] ?? "gate";
const maxTier = Number(args[args.indexOf("--max-tier") + 1] ?? 1) || (args.includes("--max-tier") ? 0 : 1);
const json = args.includes("--json");
const failFast = args.includes("--fail-fast");

// ---------------------------------------------------------------- shell
function sh(cmdline: string[], opts: { env?: Record<string, string>; timeout?: number } = {}) {
  const p = Bun.spawnSync(cmdline, {
    stdout: "pipe",
    stderr: "pipe",
    env: { ...process.env, ...opts.env },
    timeout: opts.timeout,
    killSignal: "SIGKILL",
  });
  return { code: p.exitCode ?? (p.signalCode ? 128 : 1), out: p.stdout.toString(), err: p.stderr.toString(), killed: !!p.signalCode };
}
async function shAsync(cmdline: string[], timeout = 20000) {
  const p = Bun.spawn(cmdline, { stdout: "pipe", stderr: "pipe", timeout, killSignal: "SIGKILL" });
  const killTimer = setTimeout(() => {
    try {
      p.kill(9);
    } catch {}
  }, timeout);
  try {
    const [out, err] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text()]);
    const exited = await p.exited;
    const code = p.signalCode ? 128 : (exited ?? 1);
    return { code, out, err };
  } finally {
    clearTimeout(killTimer);
  }
}
const which = (t: string) => sh(["sh", "-c", `command -v ${t}`]).code === 0;
const head = (s: string, n = 12) => s.split("\n").filter(Boolean).slice(0, n).join("\n");

// ---------------------------------------------------------------- state shared across layers
const layers: Layer[] = [];
const S: {
  bins: Record<string, string>; testOut: Record<string, { code: number; out: string }>; profdata?: string;
  lineHits?: Map<string, Map<number, number>>; funcCov?: Map<string, number>; lawsDiags?: any[];
  buildErr: string; testErr: string; threadErr: string; memFindings: { checker: string; text: string }[];
  mutants: any[];
} = { bins: {}, testOut: {}, buildErr: "", testErr: "", threadErr: "", memFindings: [], mutants: [] };
const outcomeOf = (id: string) => layers.find((l) => l.id === id)?.outcome;

function expired(d?: string) { return !!d && new Date(d) < new Date(); }

async function layer(id: string, tier: number, needs: string[], body: () => Promise<Omit<Layer, "id" | "tier">> | Omit<Layer, "id" | "tier">) {
  const t0 = performance.now();
  const off = cfg.layers?.[id];
  let res: Omit<Layer, "id" | "tier">;
  if (tier > maxTier) res = { outcome: "skip", detail: `tier ${tier} is above --max-tier ${maxTier}` };
  else if (off && off.enabled === false && off.reason && !expired(off.expires)) res = { outcome: "skip", detail: `disabled: ${off.reason} (until ${off.expires})` };
  else if (!required(id) && id !== "laws" && id !== "lean") res = { outcome: "skip", detail: "no module's class requires it" };
  else if (failFast && layers.some((l) => l.outcome === "fail")) res = { outcome: "not-reached", detail: "--fail-fast after an earlier failure" };
  else if (needs.some((n) => outcomeOf(n) !== "pass")) res = { outcome: "not-reached", detail: `needs ${needs.join(", ")} to pass` };
  else res = await body();
  const l: Layer = { id, tier, ...res, ms: Math.round(performance.now() - t0) };
  layers.push(l);
  if (!json) console.log(`${l.outcome.padEnd(12)} ${id.padEnd(9)} ${String(l.ms).padStart(6)} ms  ${l.detail.split("\n")[0]}`);
}

// ---------------------------------------------------------------- 1. hygiene
async function hygiene() {
  const { cc, pin, analysis_cc, analysis_pin } = effectiveToolchain();
  const v = sh([cc, "--version"]).out.split("\n")[0] ?? "";
  if (!v.includes(pin)) return { outcome: "fail" as Outcome, detail: `toolchain: '${v}' is not the pinned '${pin}'` };
  if (analysis_cc && analysis_pin) {
    const av = sh([analysis_cc, "--version"]).out.split("\n")[0] ?? "";
    if (!av.includes(analysis_pin)) return { outcome: "fail" as Outcome, detail: `analysis toolchain: '${av}' is not the pinned '${analysis_pin}'` };
  }
  for (const f of prodFiles) if (!existsSync(f)) return { outcome: "fail" as Outcome, detail: `c-tops.yaml names ${f}, which does not exist` };
  if (!which("clang-format")) return { outcome: "tool-missing" as Outcome, detail: "clang-format not found (brew install clang-format)" };
  const files = ["examples", "src", "include", "tests"].flatMap((d) => readdirSync(d).filter((f) => /\.[ch]$/.test(f)).map((f) => join(d, f)));
  const r = sh(["clang-format", "--dry-run", "--Werror", ...files]);
  if (r.code !== 0) {
    const bad = [...new Set([...r.err.matchAll(/^([^:\s]+\.[ch]):\d+/gm)].map((m) => m[1]))];
    return { outcome: "fail" as Outcome, detail: `not in canonical format: ${bad.join(", ")} (run clang-format -i)` };
  }
  return { outcome: "pass" as Outcome, detail: `${v}; ${files.length} files in canonical format` };
}

// ---------------------------------------------------------------- 2. build (C-25: the pinned flags are the build)
async function build() {
  mkdirSync(`${OUT}/obj`, { recursive: true });
  const failures: string[] = [];
  for (const f of [...prodFiles, "examples/main.c"]) {
    const r = sh([gateCc(), STD, ...WARN, ...GUARDS, ...extraCflags(), ...INC, "-O2", "-fno-strict-aliasing", "-c", f, "-o", `${OUT}/obj/${basename(f, ".c")}.o`]);
    if (r.code !== 0) { failures.push(`${f}:\n${head(r.err, 6)}`); S.buildErr += r.err; }
  }
  return failures.length ? { outcome: "fail" as Outcome, detail: `${failures.length} file(s) do not build with the pinned flags\n${failures.join("\n")}` }
    : { outcome: "pass" as Outcome, detail: `${prodFiles.length + 1} files build at -O2 with -Werror and every integer guard` };
}

// ---------------------------------------------------------------- 3. tests: one run feeds coverage, CRAP and mutation
function buildTest(m: { name: string }, flags: string[], out: string, moduleOverride?: [string, string]) {
  const srcs = prodFiles.map((f) => (moduleOverride && f === moduleOverride[0] ? moduleOverride[1] : f));
  return sh([gateCc(), STD, ...TEST_WARN, ...extraCflags(), ...INC, ...flags, testOf(m), ...srcs, "-o", out, "-lpthread"]);
}
async function tests() {
  rmSync(`${OUT}/prof`, { recursive: true, force: true });
  mkdirSync(`${OUT}/prof`, { recursive: true });
  mkdirSync(`${OUT}/bin`, { recursive: true });
  const missing = modules.filter((m) => !existsSync(testOf(m))).map((m) => m.file);
  const results: string[] = [];
  let ran = 0;
  for (const m of modules) {
    if (!existsSync(testOf(m))) continue;
    const bin = `${OUT}/bin/${m.name}.cov`;
    const b = buildTest(m, ["-O0", "-g", "-fprofile-instr-generate", "-fcoverage-mapping", "-fsanitize=address,undefined", "-fno-sanitize-recover=all"], bin);
    if (b.code !== 0) { results.push(`${m.name}: test does not build\n${head(b.err, 5)}`); continue; }
    S.bins[m.name] = bin;
    const r = sh([bin], { env: { LLVM_PROFILE_FILE: `${OUT}/prof/${m.name}.profraw`, ASAN_OPTIONS: "detect_stack_use_after_return=1" }, timeout: 120000 });
    ran++;
    S.testOut[m.name] = { code: r.code, out: r.out };
    S.testErr += r.err;
    if (r.code !== 0) results.push(`${m.name}: exit ${r.code}\n${head(r.err + r.out, 8)}`);
  }
  if (ran === 0) return { outcome: "fail" as Outcome, detail: "no test ran (an empty test run is a failure)" };
  if (missing.length) results.push(`no test for: ${missing.join(", ")}`);
  return results.length ? { outcome: "fail" as Outcome, detail: results.join("\n") }
    : { outcome: "pass" as Outcome, detail: `${ran} test binaries passed under ASan + UBSan (no recovery)`, metrics: { ran } };
}

// ---------------------------------------------------------------- 4. coverage
async function coverage() {
  const raws = readdirSync(`${OUT}/prof`).filter((f) => f.endsWith(".profraw")).map((f) => `${OUT}/prof/${f}`);
  if (!raws.length) return { outcome: "fail" as Outcome, detail: "no coverage profile (an empty profile is a failure)" };
  S.profdata = `${OUT}/merged.profdata`;
  const profdata = resolveLLVMTool("LLVM_PROFDATA", ["llvm-profdata"], "llvm-profdata");
  if (!profdata) return { outcome: "tool-missing" as Outcome, detail: "llvm-profdata not found (set LLVM_PROFDATA or install llvm on PATH)" };
  const mg = sh([...profdata, "merge", "-sparse", ...raws, "-o", S.profdata]);
  if (mg.code !== 0) return { outcome: "tool-missing" as Outcome, detail: `llvm-profdata: ${head(mg.err, 3)}` };
  const bins = Object.values(S.bins);
  const objs = bins.flatMap((b, i) => (i === 0 ? [b] : ["-object", b]));
  const llvmCov = resolveLLVMTool("LLVM_COV", ["llvm-cov"], "llvm-cov");
  if (!llvmCov) return { outcome: "tool-missing" as Outcome, detail: "llvm-cov not found (set LLVM_COV or install llvm on PATH)" };
  const lcov = sh([...llvmCov, "export", "-format=lcov", `-instr-profile=${S.profdata}`, ...objs]).out;
  S.lineHits = new Map();
  let cur = "";
  for (const line of lcov.split("\n")) {
    if (line.startsWith("SF:")) { cur = rel(line.slice(3)); if (!S.lineHits.has(cur)) S.lineHits.set(cur, new Map()); }
    else if (line.startsWith("DA:")) {
      const [ln, n] = line.slice(3).split(",").map(Number);
      const mp = S.lineHits.get(cur)!;
      mp.set(ln!, Math.max(mp.get(ln!) ?? 0, n!));
    }
  }
  const exp = JSON.parse(sh([...llvmCov, "export", "-format=text", "-skip-expansions", `-instr-profile=${S.profdata}`, ...objs]).out);
  // function coverage = union of covered code regions across every test binary
  const regions = new Map<string, Map<string, boolean>>();
  for (const d of exp.data) for (const fn of d.functions) {
    const file = rel(fn.filenames[0] as string);
    const name = (fn.name as string).includes(":") ? fn.name.split(":").pop() : fn.name;
    const k = `${file}::${name}`;
    const mp = regions.get(k) ?? new Map<string, boolean>();
    for (const r of fn.regions) if (r[7] === 0 && r[5] === 0) { const rk = r.slice(0, 4).join(","); mp.set(rk, (mp.get(rk) ?? false) || r[4] > 0); }
    regions.set(k, mp);
  }
  S.funcCov = new Map([...regions].map(([k, mp]) => [k, mp.size ? [...mp.values()].filter(Boolean).length / mp.size : 1]));
  const rows: string[] = [];
  const per: Record<string, number> = {};
  for (const m of modules) {
    const hits = S.lineHits.get(m.file);
    if (!hits || hits.size === 0) { rows.push(`${m.file}: no coverage data`); per[m.file] = 0; continue; }
    const pct = (100 * [...hits.values()].filter((n) => n > 0).length) / hits.size;
    per[m.file] = Number(pct.toFixed(1));
    const floor = profiles[m.class].coverage.line_min_pct;
    if (pct < floor) rows.push(`${m.file}: ${pct.toFixed(1)}% lines < ${floor}% (${m.class})`);
  }
  return rows.length ? { outcome: "fail" as Outcome, detail: rows.join("\n"), metrics: per }
    : { outcome: "pass" as Outcome, detail: `every module at or above its class floor (lowest ${Math.min(...Object.values(per)).toFixed(1)}%)`, metrics: per };
}

// ---------------------------------------------------------------- 5. CRAP (from carat.facts/1)
function factsOf(file: string) {
  const out = `build/facts/${file.replace(/[/.]/g, "_")}.facts.json`;
  if (!existsSync(out)) {
    mkdirSync("build/facts", { recursive: true });
    const cc = process.env.CARAT_ANALYSIS_CC ?? cfg.toolchain?.analysis_cc ?? "/opt/homebrew/opt/llvm@23/bin/clang";
    const plugin = defaultExtractorPlugin();
    sh([cc, STD, ...INC, "-O0", ...GUARDS, `-fplugin=${plugin}`, `-fpass-plugin=${plugin}`, "-S", "-emit-llvm", "-o", "/dev/null", file], { env: { CARAT_FACTS_OUT: out } });
  }
  return JSON.parse(readFileSync(out, "utf8"));
}
function complexity(file: string): Map<string, { comp: number; line: number }> {
  const doc = factsOf(file);
  const out = new Map<string, { comp: number; line: number }>();
  for (const fn of doc.functions ?? []) {
    if (fn.defined && fn.file === file && fn.body_range)
      out.set(fn.name, { comp: fn.complexity, line: fn.body_range.start_line });
  }
  return out;
}
async function crap() {
  const over: string[] = [];
  const all: any[] = [];
  for (const m of modules) {
    const cap = profiles[m.class].crap.cap;
    for (const [fn, { comp, line }] of complexity(m.file)) {
      const cov = S.funcCov?.get(`${m.file}::${fn}`) ?? 0;
      const score = comp * comp * (1 - cov) ** 3 + comp;
      all.push({ file: m.file, fn, line, comp, cov: Number(cov.toFixed(3)), crap: Number(score.toFixed(2)), cap });
      if (score > cap) over.push(`${m.file}:${line} ${fn}: CRAP ${score.toFixed(1)} > ${cap} (comp ${comp}, cov ${(cov * 100).toFixed(0)}%)`);
    }
  }
  if (!all.length) return { outcome: "fail" as Outcome, detail: "no function scored (an empty CRAP report is a failure)" };
  const worst = all.reduce((a, b) => (b.crap > a.crap ? b : a));
  return over.length ? { outcome: "fail" as Outcome, detail: over.join("\n"), metrics: { functions: all } }
    : { outcome: "pass" as Outcome, detail: `${all.length} functions under their caps; worst ${worst.fn} at ${worst.crap} (cap ${worst.cap})`, metrics: { functions: all } };
}

// ---------------------------------------------------------------- 6. mutation (Go-TOPS §6.4 mutator set)
type Mutant = { file: string; line: number; col: number; mutator: string; from: string; to: string };
function bodyLines(file: string): Map<number, number> {
  const doc = factsOf(file);
  const lines = new Map<number, number>(); /* line -> first mutable column */
  for (const fn of doc.functions ?? []) {
    if (fn.defined && fn.file === file && fn.body_range) {
      const { start_line: a, start_col: ac, end_line: b } = fn.body_range;
      for (let i = a; i <= b; i++) lines.set(i, i === a ? ac : 0);
    }
  }
  return lines;
}
function mutantsOf(file: string, scope: Map<number, number>): Mutant[] {
  const src = readFileSync(file, "utf8").split("\n");
  const out: Mutant[] = [];
  const binary = (s: string, i: number, len: number) => {
    const prev = s.slice(0, i).trimEnd().at(-1) ?? "";
    const next = s.slice(i + len).trimStart()[0] ?? "";
    return /[\w)\]]/.test(prev) && /[\w(\-+!~'"]/.test(next);
  };
  for (const [ln, fromCol] of scope) {
    const raw = src[ln - 1];
    if (raw === undefined || /^\s*#/.test(raw)) continue;
    // blank out comments, strings and chars so their bytes are never mutated
    const s = raw.replace(/\/\*.*?\*\//g, (m) => " ".repeat(m.length)).replace(/\/\/.*$/, (m) => " ".repeat(m.length))
      .replace(/"(\\.|[^"\\])*"/g, (m) => " ".repeat(m.length)).replace(/'(\\.|[^'\\])*'/g, (m) => " ".repeat(m.length));
    const add = (i: number, from: string, to: string, mutator: string) => out.push({ file, line: ln, col: i, mutator, from, to });
    for (let i = fromCol; i < s.length; i++) {
      const two = s.slice(i, i + 2), one = s[i]!, prevc = s[i - 1] ?? "", next2 = s[i + 2] ?? "";
      if (two === "&&" || two === "||") { add(i, two, two === "&&" ? "||" : "&&", "INVERT_LOGICAL"); i++; continue; }
      if (two === "++" || two === "--") { add(i, two, two === "++" ? "--" : "++", "INCREMENT_DECREMENT"); i++; continue; }
      if (two === "==" || two === "!=") { add(i, two, two === "==" ? "!=" : "==", "CONDITIONALS_NEGATION"); i++; continue; }
      if ((two === "<=" || two === ">=") && next2 !== "=" && prevc !== "<" && prevc !== ">") {
        add(i, two, two[0]!, "CONDITIONALS_BOUNDARY"); add(i, two, two === "<=" ? ">" : "<", "CONDITIONALS_NEGATION"); i++; continue;
      }
      if (two === "->" || two === "<<" || two === ">>" || /^[+\-*/%&|^]=$/.test(two)) { i++; continue; }
      if ((one === "<" || one === ">") && binary(s, i, 1)) {
        add(i, one, `${one}=`, "CONDITIONALS_BOUNDARY"); add(i, one, one === "<" ? ">=" : "<=", "CONDITIONALS_NEGATION"); continue;
      }
      if ("+-*/%".includes(one) && binary(s, i, 1)) {
        const to = { "+": "-", "-": "+", "*": "/", "/": "*", "%": "*" }[one]!;
        add(i, one, to, "ARITHMETIC_BASE");
      }
    }
  }
  return out;
}
async function mutation() {
  const all = cfg.mutation?.scope === "all";
  const gitBase = !all && sh(["git", "rev-parse", "--verify", "HEAD"]).code === 0;
  const scopeNote = all ? "scope: all (every line in a function body)" : gitBase ? "lines changed against HEAD" : "no merge base (no commits): every line in a function body";
  const acks: any[] = cfg.mutation?.acks ?? [];
  const results: any[] = [];
  const pool: (() => Promise<void>)[] = [];
  // Pre-compile unmutated module and test objects once so each mutant compiles
  // only its own mutated file instead of every module in the repository.
  const objDir = `${OUT}/mut/obj`;
  rmSync(objDir, { recursive: true, force: true });
  mkdirSync(objDir, { recursive: true });
  const mutFlags = ["-O0", "-w", "-fsanitize=address,undefined", "-fno-sanitize-recover=all"];
  const modObj = new Map<string, string>();
  const testObj = new Map<string, string>();
  for (const f of prodFiles) {
    const o = `${objDir}/${basename(f, ".c")}.o`;
    const b = sh([gateCc(), STD, ...INC, ...extraCflags(), ...mutFlags, "-c", f, "-o", o]);
    if (b.code !== 0) return { outcome: "fail" as Outcome, detail: `${f}: object build failed for mutation` };
    modObj.set(f, o);
  }
  for (const m of modules) {
    if (!existsSync(testOf(m))) continue;
    const o = `${objDir}/${m.name}_test.o`;
    const b = sh([gateCc(), STD, ...TEST_WARN, ...INC, ...extraCflags(), "-O0", "-fsanitize=address,undefined", "-fno-sanitize-recover=all", "-c", testOf(m), "-o", o]);
    if (b.code !== 0) return { outcome: "fail" as Outcome, detail: `${m.name}: test object build failed for mutation` };
    testObj.set(m.name, o);
  }
  for (const m of modules) {
    if (!existsSync(testOf(m))) continue;
    let scope = bodyLines(m.file);
    if (gitBase) {
      const diff = sh(["git", "diff", "-U0", "HEAD", "--", m.file]).out;
      const changed = new Set<number>();
      for (const h of diff.matchAll(/^@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@/gm))
        for (let i = 0; i < Number(h[2] ?? 1); i++) changed.add(Number(h[1]) + i);
      scope = new Map([...scope].filter(([l]) => changed.has(l)));
    }
    const hits = S.lineHits?.get(m.file) ?? new Map();
    const base = `${OUT}/mut/${m.name}`;
    rmSync(base, { recursive: true, force: true });
    mkdirSync(base, { recursive: true });
    // the unmutated binary must pass before (and after) the mutants
    const allObjs = prodFiles.map((f) => modObj.get(f)!);
    const ub = sh([gateCc(), ...mutFlags, testObj.get(m.name)!, ...allObjs, "-o", `${base}/unmutated`, "-lpthread"]);
    if (ub.code !== 0 || sh([`${base}/unmutated`], { timeout: 60000 }).code !== 0)
      return { outcome: "fail" as Outcome, detail: `${m.name}: the unmutated test does not pass under the guards` };
    const otherObjs = prodFiles.filter((f) => f !== m.file).map((f) => modObj.get(f)!);
    const src = readFileSync(m.file, "utf8").split("\n");
    mutantsOf(m.file, scope).forEach((mu, k) => {
      if (!(hits.get(mu.line) > 0)) { results.push({ ...mu, status: "not-covered" }); return; }
      pool.push(async () => {
        const lines = [...src];
        const l = lines[mu.line - 1]!;
        lines[mu.line - 1] = l.slice(0, mu.col) + mu.to + l.slice(mu.col + mu.from.length);
        const dir = `${base}/m${k}`;
        mkdirSync(dir, { recursive: true });
        const mf = `${dir}/${basename(m.file)}`;
        writeFileSync(mf, lines.join("\n"));
        const b = await shAsync([gateCc(), STD, ...INC, ...extraCflags(), ...mutFlags, mf, testObj.get(m.name)!, ...otherObjs, "-o", `${dir}/t`, "-lpthread"]);
        if (b.code !== 0) { results.push({ ...mu, status: "not-viable" }); return; }
        const r = await shAsync([`${dir}/t`], 2500);
        results.push({ ...mu, status: r.code === 0 ? "survived" : "killed" });
        rmSync(dir, { recursive: true, force: true });
      });
    });
  }
  const workers = 12;
  let next = 0;
  await Promise.all(Array.from({ length: workers }, async () => { while (next < pool.length) await pool[next++]!(); }));
  for (const m of modules) if (existsSync(`${OUT}/mut/${m.name}/unmutated`) && sh([`${OUT}/mut/${m.name}/unmutated`], { timeout: 60000 }).code !== 0)
    return { outcome: "fail" as Outcome, detail: `${m.name}: the unmutated test fails after the mutants ran` };
  S.mutants = results;
  if (!results.length) return { outcome: "vacuous" as Outcome, detail: `no mutant in scope (${scopeNote})` };
  const isAcked = (r: any) => acks.some((a) => a.file === r.file && a.line === r.line && a.mutator === r.mutator && !expired(a.expires));
  const survivors = results.filter((r) => (r.status === "survived" || r.status === "not-covered") && !isAcked(r));
  const count = (s: string) => results.filter((r) => r.status === s).length;
  const summary = `${results.length} mutants (${scopeNote}): ${count("killed")} killed, ${count("survived")} survived, ${count("not-covered")} not covered, ${count("not-viable")} not viable, ${results.filter(isAcked).length} acknowledged`;
  const max = Math.min(...modules.map((m) => profiles[m.class].mutation.unexplained_survivors_max));
  const list = survivors.sort((a, b) => a.file.localeCompare(b.file) || a.line - b.line).map((r) => `${r.file}:${r.line} ${r.mutator} '${r.from}'→'${r.to}' (${r.status})`);
  return survivors.length > max ? { outcome: "fail" as Outcome, detail: `${summary}\nunexplained:\n${list.join("\n")}`, metrics: { results } }
    : { outcome: "pass" as Outcome, detail: summary, metrics: { results } };
}

// ---------------------------------------------------------------- 6b. spec (law mutation)
// Every viable mutant, killed or not, meets the laws: CBMC checks whether a
// law, invariant or totality claim fails on it, and if none does, whether a
// public function now behaves differently (original and mutant side by side).
// A difference with every claim holding is a spec gap: a promise nobody wrote.
async function spec() {
  // G0: the opt-in SMALL_CAP knob (CARAT_SPEC_SMALL_CAP=N or --small-cap N).
  const smallCap = process.env.CARAT_SPEC_SMALL_CAP;
  const knob = smallCap ? `-DCARAT_SPEC_SMALL_CAP=${smallCap}` : "";
  const acks: any[] = cfg.spec?.acks ?? [];
  const isAcked = (r: any) => acks.some((a) => a.file === r.file && a.line === r.line && a.mutator === r.mutator && !expired(a.expires));
  const base = `${OUT}/spec`;
  rmSync(base, { recursive: true, force: true });
  rmSync("build/spec", { recursive: true, force: true });
  const viable = S.mutants.filter((r) => r.status !== "not-viable");
  // Verdicts are cached against everything they depend on: the checker, the
  // module's habit, and only the headers it transitively includes (Datum Rule).
  const cachePath = "evidence/spec.json";
  const cache: Record<string, { key: string; verdicts: any[] }> = existsSync(cachePath) ? JSON.parse(readFileSync(cachePath, "utf8")) : {};
  const depsOf = (file: string, seen = new Set<string>()): string[] => {
    if (seen.has(file) || !existsSync(file)) return [];
    seen.add(file);
    const src = readFileSync(file, "utf8");
    for (const m of src.matchAll(/^\s*#\s*include\s+"([^"]+)"/gm)) {
      for (const d of ["include", "examples"]) {
        const p = join(d, m[1]!);
        if (existsSync(p)) {
          depsOf(p, seen);
          if (d === "include" && p.endsWith(".h")) {
            const rtC = join("src", basename(p, ".h") + ".c");
            if (existsSync(rtC)) depsOf(rtC, seen);
          }
        }
      }
    }
    return [...seen].sort();
  };
  const keyOf = (file: string) => {
    const h = createHash("sha256").update(readFileSync(caratBin()));
    // G0: the knob is part of the cache key, so a Stage-2+ verdict can never
    // collide with a legacy (knobless) entry for the same module.
    if (knob) h.update(knob);
    for (const dep of depsOf(file)) h.update(dep).update("\0").update(readFileSync(dep, "utf8")).update("\0");
    return h.digest("hex").slice(0, 16);
  };
  const idOf = (r: any) => `${r.line}:${r.col}:${r.mutator}:${r.to}`;
  const reused: any[] = [];
  const jobs: any[] = [];
  viable.forEach((mu, k) => {
    const hit = cache[mu.file]?.key === keyOf(mu.file) ? cache[mu.file]!.verdicts.find((v) => idOf(v) === idOf(mu)) : undefined;
    if (hit) { reused.push({ ...mu, ...hit, cached: true }); return; }
    const mod = basename(mu.file, ".c");
    const lines = readFileSync(mu.file, "utf8").split("\n");
    const l = lines[mu.line - 1]!;
    lines[mu.line - 1] = l.slice(0, mu.col) + mu.to + l.slice(mu.col + mu.from.length);
    const dir = `${base}/m${k}`;
    mkdirSync(dir, { recursive: true });
    writeFileSync(`${dir}/${basename(mu.file)}`, lines.join("\n"));
    jobs.push({ module: mod, file: `${dir}/${basename(mu.file)}`, line: mu.line, k });
  });
  if (!jobs.length && !reused.length) return { outcome: "vacuous" as Outcome, detail: "no viable mutant to check against the laws" };
  let fresh: any[] = [];
  if (jobs.length) {
    writeFileSync(`${base}/batch.json`, JSON.stringify(jobs));
    const specArgs = [caratBin(), "spec", `${base}/batch.json`];
    if (smallCap) specArgs.push("--small-cap", smallCap);
    const r = await shAsync(specArgs, 3_600_000);
    const parsed = r.out.split("\n").filter((x) => x.startsWith("{")).map((x) => JSON.parse(x));
    fresh = parsed.map((v: any) => { const mu = viable[jobs.find((j) => j.file === v.file)!.k]; return { ...mu, ...v, file: mu.file }; });
  }
  if (fresh.length !== jobs.length) return { outcome: "fail" as Outcome, detail: `${jobs.length - fresh.length} mutant(s) got no verdict from carat spec` };
  const verdicts = [...reused, ...fresh];
  for (const file of new Set(verdicts.map((v) => v.file)))
    cache[file] = { key: keyOf(file), verdicts: verdicts.filter((v) => v.file === file).map(({ cached, status, ...v }) => v) };
  writeFileSync(cachePath, JSON.stringify(cache, null, 1) + "\n");
  const count = (x: string) => verdicts.filter((v) => v.verdict === x).length;
  const gaps = verdicts.filter((v) => v.verdict === "gap" && !isAcked(v));
  // a mutation acknowledgement that says "equivalent" is a claim CBMC can check
  const mAcks: any[] = cfg.mutation?.acks ?? [];
  const contradicted = mAcks.filter((a) => /^equivalent/.test(a.reason)).filter((a) => verdicts.some((v) => v.file === a.file && v.line === a.line && v.mutator === a.mutator && v.verdict === "gap"));
  const confirmed = mAcks.filter((a) => /^equivalent/.test(a.reason) && verdicts.some((v) => v.file === a.file && v.line === a.line && v.mutator === a.mutator) && verdicts.filter((v) => v.file === a.file && v.line === a.line && v.mutator === a.mutator).every((v) => v.verdict === "equivalent")).length;
  const withClaims = verdicts.filter((v) => v.verdict !== "no-claims");
  const summary = `${withClaims.length} mutants in modules with claims: ${count("caught")} caught by a claim, ${count("equivalent")} equivalent (lengths <= 8), ${count("gap")} spec gaps (${verdicts.filter((v) => v.verdict === "gap" && isAcked(v)).length} acknowledged), ${count("unknown")} undecided; ${confirmed} mutation acks confirmed equivalent by CBMC; ${reused.length} verdicts reused from ${cachePath}`;
  const fmt = (v: any) => `${v.file}:${v.line} ${v.mutator} \x27${v.from}\x27→\x27${v.to}\x27 in ${v.mutated}: ${v.fn} differs while every claim holds`;
  const bad = [...gaps.map(fmt), ...contradicted.map((a) => `${a.file}:${a.line} ${a.mutator}: acknowledged as equivalent, but CBMC found a witness that it is not`)];
  return bad.length ? { outcome: "fail" as Outcome, detail: `${summary}\n${bad.join("\n")}`, metrics: { verdicts } }
    : { outcome: "pass" as Outcome, detail: summary, metrics: { verdicts } };
}

// ---------------------------------------------------------------- 7. class layers
async function memory() {
  const found: string[] = [];
  for (const f of prodFiles) {
    const r = sh([gateCc(), "-Qunused-arguments", "--analyze", STD, ...extraCflags(), ...INC, "-Xanalyzer", "-analyzer-output=text", f, "-o", "/dev/null"]);
    for (const w of r.err.split("\n").filter((l) => /warning:/.test(l) && !/argument unused during compilation/.test(l) && !/'linker' input unused/.test(l))) {
      found.push(w.trim());
      S.memFindings.push({ checker: w.match(/\[([\w.]+)\]\s*$/)?.[1] ?? "unknown", text: w.trim() });
    }
  }
  return found.length ? { outcome: "fail" as Outcome, detail: `${found.length} static-analyzer finding(s)\n${found.slice(0, 12).join("\n")}` }
    : { outcome: "pass" as Outcome, detail: `clang static analyzer (core, unix.Malloc, deadcode, security): 0 findings in ${prodFiles.length} modules` };
}
async function parity() {
  const diffs: string[] = [];
  for (const opt of ["-O2", "-O3"]) {
    const objDir = `${OUT}/parity/${opt.slice(1)}`;
    mkdirSync(objDir, { recursive: true });
    const objs: string[] = [];
    let ok = true;
    for (const f of prodFiles) {
      const o = `${objDir}/${basename(f, ".c")}.o`;
      const b = sh([gateCc(), STD, ...TEST_WARN, ...extraCflags(), ...INC, opt, ...GUARDS, "-c", f, "-o", o]);
      if (b.code !== 0) { diffs.push(`${f} ${opt}: does not build\n${head(b.err, 4)}`); ok = false; break; }
      objs.push(o);
    }
    if (!ok) continue;
    for (const m of modules) {
      if (!S.testOut[m.name]) continue;
      const bin = `${OUT}/bin/${m.name}${opt}`;
      const b = sh([gateCc(), STD, ...TEST_WARN, ...extraCflags(), ...INC, opt, ...GUARDS, testOf(m), ...objs, "-o", bin, "-lpthread"]);
      if (b.code !== 0) { diffs.push(`${m.name} ${opt}: does not build\n${head(b.err, 4)}`); continue; }
      const r = sh([bin], { timeout: 120000 });
      const ref = S.testOut[m.name]!;
      if (r.code !== ref.code || r.out !== ref.out) diffs.push(`${m.name} ${opt}: exit ${r.code} vs ${ref.code}; stdout ${r.out === ref.out ? "same" : "differs"}`);
    }
  }

  let linuxRan = 0;
  let wasiRan = 0;
  if (which("zig")) {
    if (!skipDockerParity()) {
      // Zig cc Linux (aarch64-linux-musl) parity leg
      const linuxDir = `${OUT}/parity/linux`;
      mkdirSync(linuxDir, { recursive: true });
      const linuxObjs: string[] = [];
      let linuxOk = true;
      for (const f of prodFiles) {
        const o = `${linuxDir}/${basename(f, ".c")}.o`;
        const b = sh(["zig", "cc", "-target", "aarch64-linux-musl", STD, "-D_POSIX_C_SOURCE=200809L", ...TEST_WARN, ...INC, "-O2", "-c", f, "-o", o]);
        if (b.code !== 0) { diffs.push(`${f} zig-linux: does not build\n${head(b.err, 4)}`); linuxOk = false; break; }
        linuxObjs.push(o);
      }
      const linuxBins: string[] = [];
      if (linuxOk) {
        for (const m of modules) {
          if (!S.testOut[m.name]) continue;
          const bin = `${linuxDir}/${m.name}`;
          const b = sh(["zig", "cc", "-target", "aarch64-linux-musl", STD, "-D_POSIX_C_SOURCE=200809L", ...TEST_WARN, ...INC, "-O2", "-static", testOf(m), ...linuxObjs, "-o", bin, "-lpthread"]);
          if (b.code !== 0) { diffs.push(`${m.name} zig-linux: does not link\n${head(b.err, 4)}`); linuxOk = false; break; }
          linuxBins.push(m.name);
        }
      }
      if (linuxOk && linuxBins.length) {
        const remoteHost = process.env.CARAT_DOCKER_HOST;
        const localDocker = which("docker") && sh(["docker", "info", "--format", "{{.ServerVersion}}"]).code === 0;
        if (localDocker || remoteHost) {
          const script = linuxBins.map((n) => `echo "__CARAT_TEST__:${n}__"; /carat-bin/${n}; echo "__CARAT_EXIT__:${n}:$?__"`).join("; ");
          let r: { code: number; out: string; err: string };
          if (localDocker) {
            r = sh(["docker", "run", "--rm", "-v", `${resolve(linuxDir)}:/carat-bin:ro`, "ubuntu:24.04", "/bin/sh", "-c", script], { timeout: 120000 });
          } else {
            const tar = Bun.spawnSync(["tar", "cf", "-", "-C", linuxDir, ...linuxBins], { stdout: "pipe", stderr: "pipe" });
            const sshCmd = `rm -rf /tmp/carat-linux-parity && mkdir -p /tmp/carat-linux-parity && tar xf - -C /tmp/carat-linux-parity && docker run --rm -v /tmp/carat-linux-parity:/carat-bin:ro ubuntu:24.04 /bin/sh -c '${script}'`;
            const sr = Bun.spawnSync(["ssh", remoteHost!, sshCmd], { stdin: tar.stdout, stdout: "pipe", stderr: "pipe", timeout: 120000 });
            r = { code: sr.exitCode ?? 1, out: sr.stdout.toString(), err: sr.stderr.toString() };
          }
          if (r.code !== 0) {
            diffs.push(`zig-linux container run failed:\n${head(r.err || r.out, 6)}`);
          } else {
            for (const n of linuxBins) {
              const m = r.out.match(new RegExp(`__CARAT_TEST__:${n}__\\n([\\s\\S]*?)__CARAT_EXIT__:${n}:(\\d+)__`));
              if (!m) { diffs.push(`${n} zig-linux: missing output marker`); continue; }
              const ref = S.testOut[n]!;
              const code = Number(m[2]);
              if (code !== ref.code || m[1] !== ref.out) diffs.push(`${n} zig-linux: exit ${code} vs ${ref.code}; stdout ${m[1] === ref.out ? "same" : "differs"}`);
              else linuxRan++;
            }
          }
        } else {
          diffs.push(`zig-linux: no running docker daemon (start Docker or set CARAT_DOCKER_HOST)`);
        }
      }
    }

    // Zig cc wasm32-wasi parity leg (single-threaded modules without POSIX pipe/pthread)
    const wasiSkip = new Set(["carat_cap", "carat_task", "gate", "histo"]);
    const wasiDir = `${OUT}/parity/wasi`;
    mkdirSync(wasiDir, { recursive: true });
    const wasiProd = prodFiles.filter((f) => !wasiSkip.has(basename(f, ".c")));
    const wasiObjs: string[] = [];
    let wasiOk = true;
    for (const f of wasiProd) {
      const o = `${wasiDir}/${basename(f, ".c")}.o`;
      const b = sh(["zig", "cc", "-target", "wasm32-wasi", STD, "-D_POSIX_C_SOURCE=200809L", ...TEST_WARN, ...INC, "-O2", "-c", f, "-o", o]);
      if (b.code !== 0) { diffs.push(`${f} zig-wasi: does not build\n${head(b.err, 4)}`); wasiOk = false; break; }
      wasiObjs.push(o);
    }
    if (wasiOk) {
      if (!which("wasmtime")) {
        diffs.push(`zig-wasi: wasmtime not found in PATH`);
      } else {
        for (const m of modules) {
          if (!S.testOut[m.name] || wasiSkip.has(m.name)) continue;
          const wasm = `${wasiDir}/${m.name}.wasm`;
          const b = sh(["zig", "cc", "-target", "wasm32-wasi", STD, "-D_POSIX_C_SOURCE=200809L", ...TEST_WARN, ...INC, "-O2", testOf(m), ...wasiObjs, "-o", wasm]);
          if (b.code !== 0) { diffs.push(`${m.name} zig-wasi: does not link\n${head(b.err, 4)}`); continue; }
          const r = sh(["wasmtime", wasm], { timeout: 120000 });
          const ref = S.testOut[m.name]!;
          if (r.code !== ref.code || r.out !== ref.out) diffs.push(`${m.name} zig-wasi: exit ${r.code} vs ${ref.code}; stdout ${r.out === ref.out ? "same" : "differs"}`);
          else wasiRan++;
        }
      }
    }
  } else {
    diffs.push(`zig not found in PATH (required for A2 Linux + wasm32-wasi parity)`);
  }

  const linuxNote = skipDockerParity() ? "zig-linux (skipped)" : `zig-linux (${linuxRan})`;
  return diffs.length ? { outcome: "fail" as Outcome, detail: diffs.join("\n") }
    : { outcome: "pass" as Outcome, detail: `every test matches at -O0 (ASan), -O2, -O3, ${linuxNote}, and zig-wasi (${wasiRan})` };
}
async function thread() {
  const ms = modules.filter((m) => profiles[m.class].required.includes("thread") && existsSync(testOf(m)));
  const bad: string[] = [];
  for (const m of ms) {
    const bin = `${OUT}/bin/${m.name}.tsan`;
    const b = buildTest(m, ["-O1", "-g", "-fsanitize=thread"], bin);
    if (b.code !== 0) { bad.push(`${m.name}: does not build under TSan`); continue; }
    const r = sh([bin], { timeout: 120000, env: { TSAN_OPTIONS: "halt_on_error=1" } });
    if (r.code !== 0 || /ThreadSanitizer/.test(r.err)) { bad.push(`${m.name}: ${head(r.err, 6)}`); S.threadErr += r.err; }
  }
  return bad.length ? { outcome: "fail" as Outcome, detail: bad.join("\n") }
    : { outcome: "pass" as Outcome, detail: `ThreadSanitizer clean on ${ms.map((m) => m.name).join(", ")}` };
}
async function evidence() {
  const r = sh([caratBin(), "prove", "--stale"], { timeout: 1800000 });
  const ledger: any[] = existsSync("evidence/ledger.json") ? JSON.parse(readFileSync("evidence/ledger.json", "utf8")) : [];
  if (!ledger.length) return { outcome: "fail" as Outcome, detail: "no evidence ledger (an empty ledger is a failure)" };
  const by = (g: string) => ledger.filter((x) => x.grade === g).length;
  const refuted = ledger.filter((x) => x.grade === "refuted");
  const reproved = r.out.split("\n").filter(Boolean).length;
  const detail = `${ledger.length} claims: ${by("proven")} proven, ${by("checked")} checked, ${by("assumed")} assumed, ${refuted.length} refuted (${reproved} re-proved this run)`;
  return refuted.length ? { outcome: "fail" as Outcome, detail: `${detail}\n${refuted.map((x) => `${x.module}.${x.claim}: ${x.failures?.[0] ?? ""}`).join("\n")}` }
    : { outcome: "pass" as Outcome, detail, metrics: { ledger } };
}

// ---------------------------------------------------------------- ★ lean (proofs/)
async function lean() {
  if (skipLean()) return { outcome: "skip" as Outcome, detail: "CARAT_SKIP_LEAN=1" };
  if (!existsSync("proofs/lakefile.toml")) return { outcome: "skip" as Outcome, detail: "no proofs/lakefile.toml" };
  if (!existsSync("proofs/NOT-MODELED.md")) return { outcome: "fail" as Outcome, detail: "proofs/NOT-MODELED.md missing" };
  const leanFiles: string[] = [];
  const walk = (dir: string) => {
    for (const ent of readdirSync(dir, { withFileTypes: true })) {
      if (ent.name === ".lake") continue;
      const p = join(dir, ent.name);
      if (ent.isDirectory()) walk(p);
      else if (ent.name.endsWith(".lean")) leanFiles.push(p);
    }
  };
  walk("proofs");
  for (const f of leanFiles) {
    const stripped = readFileSync(f, "utf8").replace(/\/-[\s\S]*?-\//g, "").replace(/--.*$/gm, "");
    if (/\bsorry\b/.test(stripped)) return { outcome: "fail" as Outcome, detail: `${f}: contains sorry` };
    if (/^\s*axiom\b/m.test(stripped)) return { outcome: "fail" as Outcome, detail: `${f}: contains custom axiom` };
  }
  const elanBin = `${process.env.HOME ?? ""}/.elan/bin`;
  const pathEnv = `${elanBin}:${process.env.PATH ?? ""}`;
  const r = Bun.spawnSync(["lake", "-d", "proofs", "build"], {
    env: { ...process.env, PATH: pathEnv }, stdout: "pipe", stderr: "pipe",
  });
  const out = r.stdout.toString() + r.stderr.toString();
  if (r.exitCode !== 0) return { outcome: "fail" as Outcome, detail: `lake build failed:\n${out.trim()}` };
  if (/declaration uses 'sorry'/i.test(out)) return { outcome: "fail" as Outcome, detail: `lean reported sorry:\n${out.trim()}` };
  return { outcome: "pass" as Outcome, detail: `${leanFiles.length} Lean file(s) built cleanly (0 sorry, 0 custom axioms)` };
}

// ---------------------------------------------------------------- ★ laws (last)
// Each law reads its own evidence, so a failure is blamed on the law it breaks.
const SAN: Record<string, (s: typeof S) => boolean> = {
  asan: (s) => /AddressSanitizer/.test(s.testErr), ubsan: (s) => /runtime error:/.test(s.testErr),
  tsan: (s) => /ThreadSanitizer/.test(s.threadErr + s.testErr),
};
function readerVerdict(law: Law): { verdict: Verdict; reason?: string; count: number; via: string } {
  const via = { compiler: "build", analyzer: "memory", sanitizer: law.ref.includes("tsan") ? "thread" : "tests", cbmc: law.ref[0] === "spec" ? "spec" : "evidence", tops: law.ref[0] ?? "build" }[law.reader as "compiler"] ?? "laws";
  const o = outcomeOf(via);
  if (o !== "pass" && o !== "fail") return { verdict: "not-evaluated", reason: `layer_${o ?? "absent"}`, count: 0, via };
  let hits = 0;
  if (law.reader === "analyzer") hits = S.memFindings.filter((f) => law.ref.some((r) => f.checker.startsWith(r))).length;
  else if (law.reader === "sanitizer") hits = law.ref.filter((r) => SAN[r]?.(S)).length;
  else if (law.reader === "compiler") hits = law.ref.filter((r) => S.buildErr.includes(`${r}]`) || S.buildErr.includes(`${r},`)).length;
  else hits = o === "fail" ? 1 : 0;
  return { verdict: hits ? "refuse" : "allow", count: hits, via };
}
function lawVerdicts(diags: any[]) {
  const acks: any[] = cfg.laws?.acks ?? [];
  const baseline = cfg.enforce === "ratchet" && existsSync(cfg.baseline) ? JSON.parse(readFileSync(cfg.baseline, "utf8")) : { laws: {} };
  return LAWS.map((law) => {
    if (law.reader === "judgment") return { ...law, verdict: "not-evaluated" as Verdict, reason: "no_reader", count: 0 };
    if (law.reader !== "carat") return { ...law, ...readerVerdict(law) };
    const hits = diags.filter((d) => law.ref.includes(d.code));
    if (!hits.length) return { ...law, verdict: "allow" as Verdict, count: 0 };
    if (law.severity === "advice") return { ...law, verdict: "allow" as Verdict, count: hits.length, advice: true };
    const byFile = new Map<string, number>();
    for (const h of hits) byFile.set(h.module, (byFile.get(h.module) ?? 0) + 1);
    const allAcked = law.severity === "soft" && [...byFile.keys()].every((f) => acks.some((a) => a.law === law.id && a.file === f && !expired(a.expires)));
    if (allAcked) return { ...law, verdict: "ack" as Verdict, count: hits.length };
    const held = cfg.enforce === "ratchet" && [...byFile].every(([f, n]) => n <= (baseline.laws[`${law.id}|${f}`] ?? 0));
    return { ...law, verdict: (held ? "held" : "refuse") as Verdict, count: hits.length, instances: hits.slice(0, 5).map((h) => `${h.module}${h.fn ? "::" + h.fn : ""}: ${h.message}`) };
  });
}
async function lawsLayer() {
  const r = sh([caratBin(), "check", "--json"], { timeout: 600000 });
  const diags = r.out.split("\n").filter((l) => l.startsWith("{")).map((l) => JSON.parse(l));
  S.lawsDiags = diags;
  const v = lawVerdicts(diags);
  const refused = v.filter((x) => x.verdict === "refuse");
  const notEval = v.filter((x) => x.verdict === "not-evaluated");
  (layers as any).lawVerdicts = v;
  const detail = `${v.length} laws: ${v.filter((x) => x.verdict === "allow").length} allow, ${v.filter((x) => x.verdict === "ack").length} ack, ${v.filter((x) => x.verdict === "held").length} held, ${refused.length} refuse, ${notEval.length} not-evaluated (${notEval.map((x) => x.id).join(" ")})`;
  return refused.length ? { outcome: "fail" as Outcome, detail: `${detail}\n${refused.map((x: any) => `${x.id} ${x.title}: ${x.instances?.join("; ") ?? `via ${x.via}`}`).join("\n")}` }
    : { outcome: "pass" as Outcome, detail };
}

// ---------------------------------------------------------------- main
if (cmd === "baseline") {
  const r = sh([caratBin(), "check", "--json"]);
  const diags = r.out.split("\n").filter((l) => l.startsWith("{")).map((l) => JSON.parse(l));
  const counts: Record<string, number> = {};
  for (const law of LAWS) for (const d of diags.filter((d) => law.ref.includes(d.code) && law.reader === "carat"))
    counts[`${law.id}|${d.module}`] = (counts[`${law.id}|${d.module}`] ?? 0) + 1;
  writeFileSync(cfg.baseline, JSON.stringify({ laws: counts }, null, 1) + "\n");
  console.log(`wrote ${cfg.baseline}: ${Object.keys(counts).length} held entries`);
  process.exit(0);
}

const t0 = performance.now();
mkdirSync(OUT, { recursive: true });
if (!json) console.log(`C-TOPS ${cfg.protocol.version} gate: enforce=${cfg.enforce}, max tier ${maxTier}\n`);
await Promise.all([
  layer("hygiene", 0, [], hygiene),
  layer("build", 0, [], build),
]);
await Promise.all([
  layer("tests", 1, ["build"], tests),
  layer("memory", 1, ["build"], memory),
  layer("thread", 1, ["build"], thread),
  layer("evidence", 1, ["build"], evidence),
  layer("lean", 1, [], lean),
]);
await layer("coverage", 1, ["tests"], coverage);
await Promise.all([
  layer("crap", 1, ["coverage"], crap),
  layer("mutation", 1, ["coverage"], mutation),
  layer("parity", 1, ["tests"], parity),
]);
await Promise.all([
  layer("spec", 1, ["mutation", "evidence"], spec),
  layer("fuzz", 2, ["build"], () => ({ outcome: "not-run" as Outcome, detail: "no fuzz command mapped" })),
]);
await layer("laws", 0, [], lawsLayer);

const counted = layers.filter((l) => !["skip", "vacuous"].includes(l.outcome));
const ok = counted.every((l) => l.outcome === "pass");
const lv: any[] = (layers as any).lawVerdicts ?? [];
const readers = LAWS.reduce((a: any, l) => ((a[l.reader] = (a[l.reader] ?? 0) + 1), a), {});
const report = {
  schema: "c-tops.report/1", protocol: cfg.protocol, enforce: cfg.enforce, max_tier: maxTier, verdict: ok ? "pass" : "fail",
  seconds: Number(((performance.now() - t0) / 1000).toFixed(1)), layers: layers.map(({ metrics, ...l }) => l),
  laws: lv.map(({ instances, ...l }) => l),
  conditions: { total: LAWS.length, by_reader: readers, guidance_only: LAWS.filter((l) => l.reader === "judgment").map((l) => l.condition) },
  metrics: Object.fromEntries(layers.filter((l) => l.metrics).map((l) => [l.id, l.metrics])),
};
writeFileSync(`${OUT}/report.json`, JSON.stringify(report, null, 1));
if (json) console.log(JSON.stringify(report));
else {
  for (const l of layers.filter((l) => l.outcome === "fail" && l.detail.includes("\n"))) console.log(`\n--- ${l.id}\n${l.detail}`);
  console.log(`\n${ok ? "PASS" : "FAIL"}  ${report.seconds}s  report: ${OUT}/report.json`);
  console.log(`conditions: ${LAWS.length} laws; readers ${Object.entries(readers).map(([k, v]) => `${k} ${v}`).join(", ")}; guidance only: ${report.conditions.guidance_only.join(" ")}`);
}
process.exit(ok ? 0 : 1);
