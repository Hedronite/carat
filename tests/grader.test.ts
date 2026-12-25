import { expect, test } from "bun:test";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import net from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";

const CARAT_BIN = process.env.CARAT_BIN ?? "./build/carat";
const GRADE_SCHEMA = JSON.parse(readFileSync("schemas/carat.grade.v1.schema.json", "utf8"));
const DIAG_SCHEMA = JSON.parse(readFileSync("schemas/carat.diagnostic.v1.schema.json", "utf8"));
const TEST_TIMEOUT_MS = 120_000;

type JsonSchema = Record<string, any>;

function typeOfVal(v: unknown): string {
  if (v === null) return "null";
  if (Array.isArray(v)) return "array";
  if (typeof v === "number") return Number.isInteger(v) ? "integer" : "number";
  return typeof v;
}

function matchesType(v: unknown, expected: string | string[]): boolean {
  const list = Array.isArray(expected) ? expected : [expected];
  const actual = typeOfVal(v);
  return list.some((t) => (t === "number" ? actual === "number" || actual === "integer" : actual === t));
}

function validateNode(v: unknown, schema: JsonSchema, root: JsonSchema, path: string, errors: string[]): void {
  if (typeof schema.$ref === "string") {
    const defName = schema.$ref.slice("#/$defs/".length);
    validateNode(v, root.$defs[defName], root, path, errors);
    return;
  }
  if (Array.isArray(schema.anyOf)) {
    for (const sub of schema.anyOf as JsonSchema[]) {
      const errs: string[] = [];
      validateNode(v, sub, root, path, errs);
      if (errs.length === 0) return;
    }
    errors.push(`${path}: matched no anyOf branch`);
    return;
  }
  if (schema.type !== undefined && !matchesType(v, schema.type)) {
    errors.push(`${path}: expected ${JSON.stringify(schema.type)}, got ${typeOfVal(v)}`);
    return;
  }
  if ("const" in schema && v !== schema.const) errors.push(`${path}: const mismatch`);
  if (Array.isArray(schema.enum) && !schema.enum.includes(v)) {
    errors.push(`${path}: expected one of ${JSON.stringify(schema.enum)}, got ${JSON.stringify(v)}`);
  }
  if (typeof v === "string") {
    if (typeof schema.minLength === "number" && v.length < schema.minLength) {
      errors.push(`${path}: len ${v.length} < minLength ${schema.minLength}`);
    }
    if (typeof schema.pattern === "string" && !new RegExp(schema.pattern).test(v)) {
      errors.push(`${path}: ${JSON.stringify(v)} failed pattern ${schema.pattern}`);
    }
  }
  if (typeof v === "number") {
    if (typeof schema.minimum === "number" && v < schema.minimum) errors.push(`${path}: ${v} < minimum ${schema.minimum}`);
    if (typeof schema.maximum === "number" && v > schema.maximum) errors.push(`${path}: ${v} > maximum ${schema.maximum}`);
  }
  if (Array.isArray(v) && schema.items) {
    v.forEach((el, i) => validateNode(el, schema.items, root, `${path}[${i}]`, errors));
  }
  if (v !== null && typeof v === "object" && !Array.isArray(v)) {
    const obj = v as Record<string, unknown>;
    for (const req of (schema.required ?? []) as string[]) {
      if (!(req in obj)) errors.push(`${path}: missing required '${req}'`);
    }
    const props: Record<string, JsonSchema> = schema.properties ?? {};
    for (const [k, val] of Object.entries(obj)) {
      if (k in props) validateNode(val, props[k]!, root, `${path}.${k}`, errors);
      else if (schema.additionalProperties === false) errors.push(`${path}: extra property '${k}'`);
    }
  }
}

function validateResponse(doc: any): { valid: boolean; errors: string[] } {
  const errors: string[] = [];
  validateNode(doc, GRADE_SCHEMA.$defs.response, GRADE_SCHEMA, "$", errors);
  for (const [i, d] of (doc.diagnostics ?? []).entries()) {
    validateNode(d, DIAG_SCHEMA, DIAG_SCHEMA, `$.diagnostics[${i}]`, errors);
  }
  return { valid: errors.length === 0, errors };
}

const rlC = readFileSync("examples/ratelimit.c", "utf8");
const bbC = readFileSync("examples/bytebuf.c", "utf8");
const bbMutC = bbC.replace(
  "if (i > 0 && (e = bytebuf_append(&scratch, sep)) != BYTEBUF_OK) goto cleanup;",
  "if (i >= 0 && (e = bytebuf_append(&scratch, sep)) != BYTEBUF_OK) goto cleanup;",
);
const forgedC =
  `#include <stdlib.h>\n#include <stdio.h>\n` +
  rlC.replace(
    "if (capacity == 0) return RATELIMIT_ZERO_CAPACITY;",
    'if (capacity == 0) { void *p = malloc(16); free(p); puts("hi"); return RATELIMIT_ZERO_CAPACITY; }',
  );

const rlTestC = `
#include "ratelimit.h"
#include <stdio.h>
int main(void) {
  ratelimit_bucket b;
  carat_instant t0 = {10, 0};
  if (ratelimit_new(&b, 3, 2, t0) != RATELIMIT_OK) return 1;
  if (ratelimit_tokens(&b) != 3) return 2;
  if (!ratelimit_take(&b, (carat_instant){10, 5})) return 3;
  if (ratelimit_tokens(&b) != 2) return 4;
  if (!ratelimit_take(&b, (carat_instant){11, 1})) return 5;
  if (ratelimit_tokens(&b) != 2) return 6;
  printf("ok\\n");
  return 0;
}
`;

const loopTestC = `
#include "ratelimit.h"
int main(void) { volatile int x = 0; while (1) { x++; } return 0; }
`;

function canonicalResp(r: any): string {
  const { elapsed_ms: _e, id: _i, ...rest } = r;
  return JSON.stringify(rest);
}

test("carat grade CLI exits 0 on valid pass and 1 on forged fail", async () => {
  const dir = mkdtempSync(join(tmpdir(), "carat-grade-cli-"));
  try {
    const validPath = join(dir, "valid.json");
    writeFileSync(
      validPath,
      JSON.stringify({
        schema: "carat.grade.request/1",
        id: "cli-valid",
        module: "ratelimit",
        datum_header: "examples/ratelimit.h",
        candidate_c: rlC,
        mode: "check",
      }),
    );
    const p1 = Bun.spawn([CARAT_BIN, "grade", "--datum-root", ".", validPath], { stdout: "pipe", stderr: "pipe" });
    const [o1, ec1] = await Promise.all([new Response(p1.stdout).text(), p1.exited]);
    expect(ec1).toBe(0);
    const r1 = JSON.parse(o1.trim());
    expect(validateResponse(r1)).toEqual({ valid: true, errors: [] });
    expect(r1.verdict).toBe("pass");
    expect(r1.reward).toBe(1);

    const forgedPath = join(dir, "forged.json");
    writeFileSync(
      forgedPath,
      JSON.stringify({
        schema: "carat.grade.request/1",
        id: "cli-forged",
        module: "ratelimit",
        datum_header: "examples/ratelimit.h",
        candidate_c: forgedC,
        mode: "check",
      }),
    );
    const p2 = Bun.spawn([CARAT_BIN, "grade", "--datum-root", ".", forgedPath], { stdout: "pipe", stderr: "pipe" });
    const [o2, ec2] = await Promise.all([new Response(p2.stdout).text(), p2.exited]);
    expect(ec2).toBe(1);
    const r2 = JSON.parse(o2.trim());
    expect(validateResponse(r2)).toEqual({ valid: true, errors: [] });
    expect(r2.verdict).toBe("fail");
    expect(r2.reward).toBe(0);
    expect(r2.diagnostics.some((d: any) => d.code === "CARAT-COST-001")).toBe(true);
    expect(r2.diagnostics.some((d: any) => d.code === "CARAT-AUTH-001")).toBe(true);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, TEST_TIMEOUT_MS);

test("carat daemon stdio enforces security, fuel trap, witness determinism, and survives malformed/oversized lines", async () => {
  const reqs = [
    { schema: "carat.grade.request/1", id: "1-valid-a", module: "ratelimit", datum_header: "examples/ratelimit.h", candidate_c: rlC, mode: "full", reference_c: "examples/ratelimit.c", wasm_test_c: rlTestC },
    { schema: "carat.grade.request/1", id: "2-forged", module: "ratelimit", datum_header: "examples/ratelimit.h", candidate_c: forgedC, mode: "check" },
    { schema: "carat.grade.request/1", id: "3-loop", module: "ratelimit", datum_header: "examples/ratelimit.h", candidate_c: rlC, mode: "wasm", wasm_test_c: loopTestC, wasm_fuel: 200000, timeout_ms: 5000 },
    { schema: "carat.grade.request/1", id: "4-after-loop", module: "ratelimit", datum_header: "examples/ratelimit.h", candidate_c: rlC, mode: "check" },
    { schema: "carat.grade.request/1", id: "5-traversal", module: "ratelimit", datum_header: "../etc/passwd.h", candidate_c: rlC, mode: "check" },
    { schema: "carat.grade.request/1", id: "6-badhash", module: "ratelimit", datum_header: "examples/ratelimit.h", candidate_c: rlC, mode: "check", expected_datum_hash: "0000000000000000" },
    { schema: "carat.grade.request/1", id: "7-embed", module: "ratelimit", datum_header: "examples/ratelimit.h", candidate_c: '#em\\\nbed "/etc/passwd"\n' + rlC, mode: "check" },
    { schema: "carat.grade.request/1", id: "8-bb-gap-a", module: "bytebuf", datum_header: "examples/bytebuf.h", candidate_c: bbMutC, mode: "spec_diff", reference_c: "examples/bytebuf.c" },
    { schema: "carat.grade.request/1", id: "9-bb-gap-b", module: "bytebuf", datum_header: "examples/bytebuf.h", candidate_c: bbMutC, mode: "spec_diff", reference_c: "examples/bytebuf.c" },
    { schema: "carat.grade.request/1", id: "10-valid-b", module: "ratelimit", datum_header: "examples/ratelimit.h", candidate_c: rlC, mode: "full", reference_c: "examples/ratelimit.c", wasm_test_c: rlTestC },
  ];

  const lines: string[] = reqs.map((r) => JSON.stringify(r));
  lines.splice(4, 0, "{not-json", "x".repeat(262_200));

  const proc = Bun.spawn([CARAT_BIN, "daemon", "--datum-root", "."], { stdin: "pipe", stdout: "pipe", stderr: "pipe" });
  proc.stdin.write(lines.join("\n") + "\n");
  proc.stdin.end();
  const [outText, ec] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
  expect(ec).toBe(0);

  const resps = outText.trim().split("\n").map((l) => JSON.parse(l));
  expect(resps.length).toBe(lines.length);
  for (const r of resps) {
    expect(validateResponse(r)).toEqual({ valid: true, errors: [] });
    for (const d of r.diagnostics) {
      expect(/\/var\/folders\/|\/tmp\/carat-grade/.test(d.message + (d.patch ?? ""))).toBe(false);
    }
  }

  const byId = Object.fromEntries(resps.filter((r: any) => r.id !== null).map((r: any) => [r.id, r]));
  const nullErrs = resps.filter((r: any) => r.id === null);
  expect(nullErrs.length).toBe(2);
  for (const ne of nullErrs) {
    expect(ne.verdict).toBe("error");
    expect(ne.candidate_sha256).toBeNull();
    expect(ne.reward).toBe(0);
    expect(ne.diagnostics[0].code).toBe("CARAT-GRADE-002");
  }

  expect(byId["1-valid-a"].verdict).toBe("pass");
  expect(byId["1-valid-a"].reward).toBe(1);
  expect(byId["1-valid-a"].wasm.ran).toBe(true);
  expect(byId["1-valid-a"].wasm.exit_code).toBe(0);
  expect(byId["1-valid-a"].diagnostics).toEqual([]);

  expect(byId["2-forged"].verdict).toBe("fail");
  expect(byId["2-forged"].reward).toBe(0);
  expect(byId["2-forged"].diagnostics.some((d: any) => d.code === "CARAT-COST-001")).toBe(true);
  expect(byId["2-forged"].diagnostics.some((d: any) => d.code === "CARAT-AUTH-001")).toBe(true);

  expect(byId["3-loop"].verdict).toBe("fail");
  expect(byId["3-loop"].reward).toBe(0);
  expect(byId["3-loop"].wasm.fuel_exhausted).toBe(true);
  expect(byId["3-loop"].diagnostics.some((d: any) => d.code === "CARAT-GRADE-002")).toBe(true);

  expect(byId["4-after-loop"].verdict).toBe("pass");
  expect(byId["4-after-loop"].reward).toBe(1);

  for (const id of ["5-traversal", "6-badhash", "7-embed"]) {
    expect(byId[id].verdict).toBe("error");
    expect(byId[id].reward).toBe(0);
    expect(byId[id].diagnostics[0].code).toBe("CARAT-GRADE-002");
  }

  const gapDiag = byId["8-bb-gap-a"].diagnostics.find((d: any) => d.code === "CARAT-SPEC-001");
  expect(byId["8-bb-gap-a"].verdict).toBe("fail");
  expect(byId["8-bb-gap-a"].reward).toBe(0);
  expect(gapDiag).toBeDefined();
  expect(gapDiag.witness.trap_class).toBe("none");
  expect(gapDiag.witness.inputs).toBeDefined();
  expect(gapDiag.witness.orig).toBeDefined();
  expect(gapDiag.witness.mut).toBeDefined();

  expect(canonicalResp(byId["1-valid-a"])).toBe(canonicalResp(byId["10-valid-b"]));
  expect(canonicalResp(byId["8-bb-gap-a"])).toBe(canonicalResp(byId["9-bb-gap-b"]));
}, TEST_TIMEOUT_MS);

test("carat daemon --socket serves UDS round-trip and unlinks cleanly on SIGTERM", async () => {
  const sockDir = mkdtempSync(join(tmpdir(), "cg-"));
  const sockPath = join(sockDir, "g.sock");
  expect(sockPath.length).toBeLessThanOrEqual(103);
  const proc = Bun.spawn([CARAT_BIN, "daemon", "--datum-root", ".", "--socket", sockPath], {
    stdin: "ignore",
    stdout: "pipe",
    stderr: "pipe",
  });
  try {
    for (let i = 0; i < 200 && !existsSync(sockPath); i++) await Bun.sleep(10);
    expect(existsSync(sockPath)).toBe(true);
    const req = {
      schema: "carat.grade.request/1",
      id: "uds-1",
      module: "ratelimit",
      datum_header: "examples/ratelimit.h",
      candidate_c: rlC,
      mode: "check",
    };
    const resp: any = await new Promise((resolve, reject) => {
      const client = net.createConnection(sockPath, () => client.write(JSON.stringify(req) + "\n"));
      let buf = "";
      client.on("data", (d) => {
        buf += d.toString("utf8");
        const nl = buf.indexOf("\n");
        if (nl >= 0) {
          client.end();
          resolve(JSON.parse(buf.slice(0, nl)));
        }
      });
      client.on("error", reject);
    });
    expect(validateResponse(resp)).toEqual({ valid: true, errors: [] });
    expect(resp.verdict).toBe("pass");
    expect(resp.reward).toBe(1);
    proc.kill("SIGTERM");
    expect(await proc.exited).toBe(0);
    expect(existsSync(sockPath)).toBe(false);
  } finally {
    try {
      proc.kill("SIGTERM");
    } catch {}
    rmSync(sockDir, { recursive: true, force: true });
  }
}, TEST_TIMEOUT_MS);
