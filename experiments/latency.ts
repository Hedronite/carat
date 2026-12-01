// E6: feedback latency against the budgets the agent-view review asks for
// (syntax < 100 ms, types < 1 s, costs < 5 s, proofs asynchronous).
const cases: [string, string[]][] = [
  ["syntax+types, one habit (clang -fsyntax-only, strict)", ["clang", "-std=c23", "-Iinclude", "-Iexamples", "-Wall", "-Wextra", "-Werror", "-Wconversion", "-fsyntax-only", "examples/ratelimit.c"]],
  ["syntax+types, a dependent (reads datums only)", ["clang", "-std=c23", "-Iinclude", "-Iexamples", "-Wall", "-Wextra", "-Werror", "-Wconversion", "-fsyntax-only", "examples/gate.c"]],
  ["carat check, one module (costs, authority, tiers, labels)", ["bun", "tools/carat.ts", "check", "examples/ratelimit.c"]],
  ["carat check, whole project (7 modules)", ["bun", "tools/carat.ts", "check"]],
  ["carat datum diff (4 datums)", ["bun", "tools/carat.ts", "datum", "diff"]],
];
const out: any[] = [];
for (const [label, cmd] of cases) {
  for (let i = 0; i < 2; i++) Bun.spawnSync(cmd);
  const ts: number[] = [];
  for (let i = 0; i < 10; i++) { const t0 = performance.now(); Bun.spawnSync(cmd); ts.push(performance.now() - t0); }
  ts.sort((a, b) => a - b);
  const r = { label, median_ms: Math.round(ts[5]!), min_ms: Math.round(ts[0]!), max_ms: Math.round(ts[9]!) };
  out.push(r);
  console.log(`${String(r.median_ms).padStart(5)} ms median  (${r.min_ms}-${r.max_ms})  ${label}`);
}
await Bun.write("experiments/latency.json", JSON.stringify(out, null, 1));
