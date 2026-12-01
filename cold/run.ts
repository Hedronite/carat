#!/usr/bin/env bun
// cold/run.ts: E5, the cold-start measure (Hedron sketch §15) run on Carat.
//
// Each (model, task) gets the Carat reference, the three Carat headers and a
// task spec; it writes name.h and name.c. Grading, in order:
//   1. strict build (-Werror, guards on) of the module with a hidden test;
//   2. `carat check` with 0 errors;
//   3. the hidden test passes (and stdout matches, where it is fixed).
// On failure the first 40 lines of the failing step go back as a repair
// prompt, up to 3 repairs. Writes cold/results/<stamp>.json.
//
//   bun cold/run.ts [model ...]          default: claude-haiku-5-5 claude-sonnet-5-5

import { existsSync, mkdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const ROOT = resolve(import.meta.dir, "..");
const MAX_REPAIRS = 3;
const WARN = "-Wall -Wextra -Wpedantic -Werror -Wshadow -Wconversion -Wdouble-promotion -Wformat=2 -Wundef -Wstrict-prototypes -Wmissing-prototypes -Wswitch-enum -Wvla".split(" ");
const GUARDS = ["-fsanitize=signed-integer-overflow,unsigned-integer-overflow,shift,integer-divide-by-zero,bounds,implicit-integer-truncation,pointer-overflow", "-fsanitize-trap=all"];

type Task = { name: string; spec: string };
const TASKS: Task[] = [
  { name: "ringbuf", spec: `Module \`ringbuf\`: a FIFO queue of uint32_t with fixed capacity 64 and no heap allocation.
- Type \`ringbuf\` (a struct with private \`_\` fields, usable on the stack).
- \`void ringbuf_init(ringbuf *r);\` makes it empty.
- \`bool ringbuf_push(ringbuf *r, uint32_t v);\` returns false (and changes nothing) when full.
- \`bool ringbuf_pop(ringbuf *r, uint32_t *out);\` removes the oldest value; false when empty.
- \`size_t ringbuf_len(const ringbuf *r);\` an observer.
Measures in the datum: push, pop and len are CARAT_TOTAL, CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0"), CARAT_CONCURRENCY("sequential"), CARAT_STACK_BOUNDED. Add an invariant \`ringbuf_invariant\` (length <= 64).` },
  { name: "hhmm", spec: `Module \`hhmm\`: parse a time of day from untrusted bytes.
- \`typedef enum { HHMM_OK = 0, HHMM_BAD_LENGTH, HHMM_BAD_FORMAT, HHMM_OUT_OF_RANGE } hhmm_error;\`
- \`[[nodiscard]] hhmm_error hhmm_parse(carat_untrusted_bytes raw, uint16_t *minutes);\` declared CARAT_PARSER CARAT_TOTAL CARAT_COST("alloc=0") CARAT_CONCURRENCY("sequential").
Input is exactly "HH:MM" (5 bytes). Length other than 5 -> HHMM_BAD_LENGTH. A non-digit where a digit belongs, or a byte other than ':' at index 2 -> HHMM_BAD_FORMAT. HH > 23 or MM > 59 -> HHMM_OUT_OF_RANGE. On success write HH*60+MM to *minutes.` },
  { name: "sumsq", spec: `Module \`sumsq\`: sum of squares, in parallel.
- \`uint64_t sumsq_parallel(const uint32_t *xs, size_t n);\` declared CARAT_CONCURRENCY("parallel") CARAT_USES("").
Every xs[i] < 65536 and n <= 1<<20. Return the exact sum of xs[i]*xs[i]. Split the work into 8 chunks with carat_par_for; each chunk writes its own partial sum; add the partials in order afterwards. The result must not depend on scheduling.` },
  { name: "greet", spec: `Module \`greet\`: write a greeting through the out capability.
- \`void greet_line(carat_cap_out out, const char *name, size_t len);\` declared CARAT_USES("out") CARAT_CONCURRENCY("sequential").
Writes exactly "hello, " then the first len bytes of name, then "\\n". name may contain more than len bytes; never read past len.` },
  { name: "movavg", spec: `Module \`movavg\`: moving average over the last 8 samples.
- Type \`movavg\` (struct, private \`_\` fields, no heap).
- \`void movavg_init(movavg *m);\`
- \`uint32_t movavg_add(movavg *m, uint32_t sample);\` declared CARAT_TOTAL CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential"). Adds the sample, then returns floor(mean) of the last min(count, 8) samples including this one. Samples span the whole uint32_t range.` },
  { name: "fanout", spec: `Module \`fanout\`: checksum buffers concurrently.
- \`uint64_t fanout_checksum(const uint8_t *const *bufs, const size_t *lens, size_t n);\` declared CARAT_CONCURRENCY("tasks") CARAT_USES("").
n <= 16. Run one task per buffer in a carat_scope with a limit of 3 running at once. Each task computes FNV-1a 64 of its buffer (h = 14695981039346656037; for each byte: h ^= byte; h = h * 1099511628211 wrapping). Return the wrapping sum of the n hashes (0 when n is 0). The result must not depend on scheduling.` },
];

const REF = readFileSync(join(ROOT, "docs/REFERENCE.md"), "utf8");
const HDRS = ["include/carat.h", "include/carat_cap.h", "include/carat_task.h"]
  .map((h) => `--- ${h} ---\n${readFileSync(join(ROOT, h), "utf8")}`).join("\n");

function firstPrompt(t: Task) {
  return `You write C modules in Carat, a dialect of C23. Here is its reference and its headers.\n\n${REF}\n\n${HDRS}\n\n## Task\n${t.spec}\n\nOutput exactly two fenced code blocks and nothing else: first \`\`\`c ${t.name}.h, then \`\`\`c ${t.name}.c.`;
}
function repairPrompt(t: Task, h: string, c: string, feedback: string) {
  return `${firstPrompt(t)}\n\n## Your previous answer\n\`\`\`c ${t.name}.h\n${h}\n\`\`\`\n\`\`\`c ${t.name}.c\n${c}\n\`\`\`\n\n## It failed\n${feedback}\n\nFix it. Output exactly two fenced code blocks and nothing else: first \`\`\`c ${t.name}.h, then \`\`\`c ${t.name}.c.`;
}

async function sh(cmd: string[], cwd: string, input?: string) {
  const p = Bun.spawn(cmd, { cwd, stdin: input ? new Blob([input]) : "ignore", stdout: "pipe", stderr: "pipe" });
  const [out, err] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text()]);
  const code = await p.exited;
  return { code, out, err };
}

function extract(text: string, name: string) {
  const blocks = [...text.matchAll(/```[a-zA-Z]*[ \t]*([\w./-]*)[^\n]*\n([\s\S]*?)```/g)];
  const h = blocks.find((b) => b[1]!.endsWith(`${name}.h`))?.[2] ?? blocks[0]?.[2];
  const c = blocks.find((b) => b[1]!.endsWith(`${name}.c`))?.[2] ?? blocks[1]?.[2];
  return { h: h ?? "", c: c ?? "" };
}

const head = (s: string, n = 40) => s.split("\n").filter(Boolean).slice(0, n).join("\n");

async function grade(dir: string, t: Task) {
  const inc = ["-I", join(ROOT, "include"), "-I", join(dir, "examples")];
  const srcs = [join(dir, `examples/${t.name}.c`), join(ROOT, "src/carat_cap.c"), join(ROOT, "src/carat_task.c")];
  const build = await sh(["clang", "-std=c23", ...WARN, ...GUARDS, "-O1", ...inc, join(ROOT, `cold/tests/${t.name}.c`), ...srcs, "-o", join(dir, "test"), "-lpthread"], dir);
  if (build.code !== 0) return { stage: "build", ok: false, feedback: `Build (clang -std=c23 -Werror ... with traps on):\n${head(build.err)}` };
  const check = await sh(["bun", join(ROOT, "tools/carat.ts"), "check"], dir);
  const errors = check.out.split("\n").filter((l) => l.startsWith("error ") && !l.includes(" carat_"));
  if (errors.length) {
    const lines = check.out.split("\n");
    const fb = lines.filter((l, i) => l.startsWith("error ") || (lines[i - 1]?.startsWith("error ") && l.trim().startsWith("patch:")));
    return { stage: "check", ok: false, feedback: `carat check:\n${head(fb.join("\n"))}` };
  }
  const run = await sh([join(dir, "test")], dir);
  const expected = existsSync(join(ROOT, `cold/tests/${t.name}.expected`)) ? readFileSync(join(ROOT, `cold/tests/${t.name}.expected`), "utf8") : undefined;
  if (run.code !== 0 || (expected !== undefined && run.out !== expected))
    return { stage: "test", ok: false, feedback: `Hidden test failed (exit ${run.code}${run.code === 133 || run.code === 132 ? ": a trap (overflow, bounds or truncation guard)" : ""}).\nstdout:\n${head(run.out, 10)}${expected !== undefined ? `\nexpected stdout:\n${expected}` : ""}` };
  return { stage: "green", ok: true, feedback: "" };
}

async function ask(model: string, prompt: string) {
  const r = await sh(["claude", "-p", "--tools", "", "--strict-mcp-config", "--no-session-persistence", "--model", model], "/tmp", prompt);
  return r.out;
}

async function runOne(model: string, t: Task, stamp: string) {
  const dir = join(ROOT, "cold/runs", stamp, model, t.name);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(join(dir, "examples"), { recursive: true });
  symlinkSync(join(ROOT, "include"), join(dir, "include"));
  mkdirSync(join(dir, "src"));
  for (const f of ["carat_cap.c", "carat_task.c"]) symlinkSync(join(ROOT, "src", f), join(dir, "src", f));
  const attempts: any[] = [];
  let prompt = firstPrompt(t);
  for (let a = 0; a <= MAX_REPAIRS; a++) {
    const t0 = performance.now();
    const reply = await ask(model, prompt);
    const { h, c } = extract(reply, t.name);
    writeFileSync(join(dir, `examples/${t.name}.h`), h);
    writeFileSync(join(dir, `examples/${t.name}.c`), c);
    writeFileSync(join(dir, `attempt-${a}.reply.md`), reply);
    const g = await grade(dir, t);
    attempts.push({ attempt: a, stage: g.stage, ok: g.ok, seconds: Math.round((performance.now() - t0) / 1000), feedback: g.feedback });
    console.log(`${model.padEnd(18)} ${t.name.padEnd(8)} attempt ${a}: ${g.stage}`);
    if (g.ok) break;
    prompt = repairPrompt(t, h, c, g.feedback);
  }
  // After green: does the module prove? If a claim is refuted or assumed, the
  // prover's output goes back (up to 2 rounds); the module must stay green.
  const proveOut = async () => {
    rmSync(join(dir, "evidence"), { recursive: true, force: true });
    return (await sh(["bun", join(ROOT, "tools/carat.ts"), "prove", t.name], dir)).out.trim();
  };
  const allProven = (s: string) => !s || s.split("\n").every((l) => l.startsWith("proven"));
  let prove = attempts.at(-1)?.ok ? await proveOut() : "";
  const proveRounds: any[] = [];
  const claims = !!prove;
  const proven_at_green = attempts.at(-1)?.ok ? (claims ? allProven(prove) : null) : false;
  for (let r = 0; r < 2 && attempts.at(-1)?.ok && !allProven(prove); r++) {
    const h0 = readFileSync(join(dir, `examples/${t.name}.h`), "utf8");
    const c0 = readFileSync(join(dir, `examples/${t.name}.c`), "utf8");
    const fb = `carat prove (CBMC, bit-precise; states are generated from your invariant, so an invariant too weak to be inductive shows up as a refutation):\n${prove.split("\n").filter((l) => !l.startsWith("proven")).map((l) => l.slice(0, 400)).join("\n")}\nStrengthen the invariant or fix the code so every claim proves. Keep the same API.`;
    const reply = await ask(model, repairPrompt(t, h0, c0, fb));
    const { h, c } = extract(reply, t.name);
    writeFileSync(join(dir, `examples/${t.name}.h`), h);
    writeFileSync(join(dir, `examples/${t.name}.c`), c);
    writeFileSync(join(dir, `prove-${r}.reply.md`), reply);
    const g = await grade(dir, t);
    prove = g.ok ? await proveOut() : "";
    proveRounds.push({ round: r, green: g.ok, stage: g.stage, all_proven: g.ok && allProven(prove) });
    console.log(`${model.padEnd(18)} ${t.name.padEnd(8)} prove-repair ${r}: ${g.ok ? (allProven(prove) ? "proven" : "not proven") : g.stage}`);
    if (!g.ok) break;
  }
    const finalGreen = proveRounds.length ? !!proveRounds.at(-1)?.green : !!attempts.at(-1)?.ok;
  return { model, task: t.name, attempts, green: !!attempts.at(-1)?.ok, first_pass: !!attempts[0]?.ok, tries: attempts.length,
    prove, claims, proven_at_green, prove_rounds: proveRounds, proven_final: claims ? finalGreen && allProven(prove) : null, final_green: finalGreen };
}

const models = process.argv.slice(2).length ? process.argv.slice(2) : ["claude-haiku-5-5", "claude-sonnet-5-5"];
const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
const jobs = models.flatMap((m) => TASKS.map((t) => runOne(m, t, stamp)));
const results = await Promise.all(jobs);
mkdirSync(join(ROOT, "cold/results"), { recursive: true });
writeFileSync(join(ROOT, `cold/results/${stamp}.json`), JSON.stringify(results, null, 1));
for (const m of models) {
  const r = results.filter((x) => x.model === m);
  const green = r.filter((x) => x.green);
  const tries = green.map((x) => x.tries).sort((a, b) => a - b);
  console.log(`\n${m}: first-pass ${r.filter((x) => x.first_pass).length}/${r.length}, green ${green.length}/${r.length}, median attempts to green ${tries.length ? tries[Math.floor((tries.length - 1) / 2)] : "-"}, proven at green ${r.filter((x) => x.proven_at_green === true).length}/${r.filter((x) => x.claims).length} (tasks with claims), proven after prove-repair ${r.filter((x) => x.proven_final === true).length}/${r.filter((x) => x.claims).length}`);
  for (const x of r) console.log(`  ${x.task.padEnd(8)} ${x.attempts.map((a: any) => a.stage).join(" > ")}${x.prove_rounds.length ? " | prove: " + x.prove_rounds.map((p: any) => p.all_proven ? "proven" : p.stage === "green" ? "not proven" : p.stage).join(" > ") : ""}`);
}
