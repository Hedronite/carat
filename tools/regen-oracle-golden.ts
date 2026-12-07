#!/usr/bin/env bun
/** Regenerate tests/golden/* (or CARAT_GOLDEN_DIR) from the current CARAT_BIN + CARAT_CC. */
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const ROOT = join(import.meta.dir, "..");
const outDir = process.env.CARAT_GOLDEN_DIR ?? join(ROOT, "tests/golden");
mkdirSync(outDir, { recursive: true });

const CARAT_BIN = process.env.CARAT_BIN ?? `${ROOT}/build/carat`;
const CLANG_BIN = process.env.CARAT_CC ?? "clang";

function sh(cmd: string[]): { code: number; out: string } {
  const p = Bun.spawnSync({ cmd, cwd: ROOT, stdout: "pipe", stderr: "pipe", env: process.env as Record<string, string> });
  const out = new TextDecoder().decode(p.stdout) + new TextDecoder().decode(p.stderr);
  return { code: p.exitCode ?? 1, out };
}

const DIAG_SUITES: Record<string, string[]> = {
  project: [],
  neg: ["neg/neg.c", "src/carat_cap.c", "src/carat_task.c", "examples/ratelimit.c"],
  forge: ["neg/forge.c", "src/carat_cap.c", "src/carat_task.c"],
  forge2: ["neg/forge2.c", "neg/forge2b.c", "src/carat_cap.c", "src/carat_task.c"],
  poire: ["neg/poire.c", "neg/noguard.c", "src/carat_cap.c", "src/carat_task.c"],
  subset: ["neg/subset.c", "src/carat_cap.c", "src/carat_task.c"],
  forge3: ["neg/forge3.c", "neg/forge3b.c", "src/carat_cap.c", "src/carat_task.c", "examples/ratelimit.c"],
  cost: ["neg/cost.c", "src/carat_cap.c"],
};

const diagnostics: Record<string, unknown> = {};
for (const [suite, args] of Object.entries(DIAG_SUITES)) {
  const r = sh([CARAT_BIN, "check", "--json", ...args]);
  const diags = r.out
    .trim()
    .split("\n")
    .filter(Boolean)
    .map((l) => JSON.parse(l));
  diagnostics[suite] = { exitCode: r.code, diags };
}
writeFileSync(join(outDir, "diagnostics.json"), JSON.stringify(diagnostics, null, 2) + "\n");

const boundsGolden = JSON.parse(await Bun.file(join(ROOT, "tests/golden/bounds.json")).text()) as Record<string, string>;
const boundsEntries: Record<string, string> = {};
for (const fn of Object.keys(boundsGolden)) {
  const r = sh([CARAT_BIN, "bounds", fn]);
  if (r.code !== 0) throw new Error(`bounds ${fn}: ${r.out}`);
  boundsEntries[fn] = r.out;
}
writeFileSync(join(outDir, "bounds.json"), JSON.stringify(boundsEntries, null, 2) + "\n");

function complexityOf(file: string) {
  const ast = JSON.parse(sh([CLANG_BIN, "-std=c23", "-Iinclude", "-Iexamples", "-Itests", "-fsyntax-only", "-Xclang", "-ast-dump=json", file]).out);
  const out: Record<string, { comp: number; line: number }> = {};
  let last = file;
  let line = 0;
  const touch = (loc: any) => {
    if (!loc || typeof loc !== "object") return;
    for (const k of ["spellingLoc", "expansionLoc"]) touch(loc[k]);
    if (typeof loc.file === "string") last = loc.file;
    if (typeof loc.line === "number") line = loc.line;
  };
  const isGotoGuard = (n: any) =>
    n.kind === "IfStmt" &&
    !n.hasElse &&
    (() => {
      const then = n.inner?.[n.inner.length - 1];
      return then?.kind === "GotoStmt" || (then?.kind === "CompoundStmt" && then.inner?.length === 1 && then.inner[0].kind === "GotoStmt");
    })();
  const count = (n: any): number => {
    if (!n || typeof n !== "object") return 0;
    let c = 0;
    if (["IfStmt", "ForStmt", "WhileStmt", "DoStmt", "CaseStmt", "ConditionalOperator"].includes(n.kind) && !isGotoGuard(n)) c++;
    if (n.kind === "BinaryOperator" && (n.opcode === "&&" || n.opcode === "||")) c++;
    return c + (n.inner ?? []).reduce((s: number, ch: any) => s + count(ch), 0);
  };
  const walk = (n: any) => {
    if (!n || typeof n !== "object") return;
    touch(n.loc);
    touch(n.range?.begin);
    if (n.kind === "FunctionDecl" && n.inner?.some((c: any) => c.kind === "CompoundStmt") && last === file) {
      out[n.name] = { comp: 1 + count(n.inner.find((c: any) => c.kind === "CompoundStmt")), line };
      touch(n.range?.end);
      return;
    }
    for (const c of n.inner ?? []) walk(c);
  };
  walk(ast);
  return out;
}

function bodyLinesOf(file: string) {
  const ast = JSON.parse(sh([CLANG_BIN, "-std=c23", "-Iinclude", "-Iexamples", "-Itests", "-fsyntax-only", "-Xclang", "-ast-dump=json", file]).out);
  const lines: Record<string, number> = {};
  let last = file;
  let line = 0;
  let col = 0;
  const pos = (loc: any) => {
    if (!loc || typeof loc !== "object") return line;
    if (loc.expansionLoc) return pos(loc.expansionLoc);
    if (typeof loc.file === "string") last = loc.file;
    if (typeof loc.line === "number") line = loc.line;
    if (typeof loc.col === "number") col = loc.col;
    return line;
  };
  const walk = (n: any) => {
    if (!n || typeof n !== "object") return;
    pos(n.loc);
    pos(n.range?.begin);
    const body = n.kind === "FunctionDecl" ? n.inner?.find((c: any) => c.kind === "CompoundStmt") : undefined;
    if (body && last === file) {
      const a = pos(body.range.begin);
      const ac = col;
      const b = pos(body.range.end);
      for (let i = a; i <= b; i++) lines[String(i)] = i === a ? ac : 0;
    }
    for (const c of n.inner ?? []) walk(c);
  };
  walk(ast);
  return lines;
}

const ctopsFiles = JSON.parse(
  await Bun.file(join(ROOT, "tests/golden/ctops.json")).text(),
) as Record<string, { complexity: Record<string, { comp: number; line: number }>; bodyLines: Record<string, number> }>;
const ctops: typeof ctopsFiles = {};
for (const file of Object.keys(ctopsFiles)) {
  ctops[file] = { complexity: complexityOf(file), bodyLines: bodyLinesOf(file) };
}
writeFileSync(join(outDir, "ctops.json"), JSON.stringify(ctops, null, 2) + "\n");

const datumHeaders = JSON.parse(await Bun.file(join(ROOT, "tests/golden/datum.json")).text()) as Record<
  string,
  { hash: string; items: { hash: string; file: string; key: string }[] }
>;
const datum: typeof datumHeaders = {};
for (const header of Object.keys(datumHeaders)) {
  const rh = sh([CARAT_BIN, "datum", "hash", header]);
  if (rh.code !== 0) throw new Error(rh.out);
  const hash = rh.out.trim().split(/\s+/)[0]!;
  const ri = sh([CARAT_BIN, "datum", "items", header]);
  if (ri.code !== 0) throw new Error(ri.out);
  const items = ri.out
    .trim()
    .split("\n")
    .filter(Boolean)
    .map((l) => {
      const [h, file, key] = l.split(/\s+/);
      return { hash: h!, file: file!, key: key! };
    });
  datum[header] = { hash, items };
}
writeFileSync(join(outDir, "datum.json"), JSON.stringify(datum, null, 2) + "\n");

console.log(`wrote oracle goldens under ${outDir}`);