// tests/facts_oracle.test.ts: G1 golden oracle snapshots & carat.facts/1 JSON Schema validator.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const ROOT = join(import.meta.dir, "..");
const GOLDEN = join(import.meta.dir, "golden");
const CARAT_BIN = process.env.CARAT_BIN ?? "./build/carat";
const CLANG_BIN = process.env.CARAT_CC ?? "clang";
const FACTS_SCHEMA = JSON.parse(readFileSync(join(ROOT, "schemas/carat.facts.v1.schema.json"), "utf8"));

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
    const prefix = "#/$defs/";
    if (!schema.$ref.startsWith(prefix)) {
      errors.push(`${path}: unsupported $ref ${schema.$ref}`);
      return;
    }
    const defName = schema.$ref.slice(prefix.length);
    const target = root.$defs?.[defName];
    if (!target) {
      errors.push(`${path}: missing $def ${defName}`);
      return;
    }
    validateNode(v, target, root, path, errors);
    return;
  }

  if (schema.type !== undefined && !matchesType(v, schema.type)) {
    errors.push(`${path}: expected type ${JSON.stringify(schema.type)}, got ${typeOfVal(v)}`);
    return;
  }

  if ("const" in schema && v !== schema.const) {
    errors.push(`${path}: expected const ${JSON.stringify(schema.const)}, got ${JSON.stringify(v)}`);
  }

  if (Array.isArray(schema.enum) && !schema.enum.includes(v)) {
    errors.push(`${path}: expected one of ${JSON.stringify(schema.enum)}, got ${JSON.stringify(v)}`);
  }

  if (typeof v === "string") {
    if (typeof schema.minLength === "number" && v.length < schema.minLength) {
      errors.push(`${path}: string length ${v.length} < minLength ${schema.minLength}`);
    }
    if (typeof schema.pattern === "string" && !new RegExp(schema.pattern).test(v)) {
      errors.push(`${path}: string ${JSON.stringify(v)} does not match pattern ${schema.pattern}`);
    }
  }

  if (typeof v === "number") {
    if (typeof schema.minimum === "number" && v < schema.minimum) {
      errors.push(`${path}: ${v} < minimum ${schema.minimum}`);
    }
  }

  if (Array.isArray(v) && schema.items) {
    for (let i = 0; i < v.length; i++) {
      validateNode(v[i], schema.items, root, `${path}[${i}]`, errors);
    }
  }

  if (v !== null && typeof v === "object" && !Array.isArray(v)) {
    const obj = v as Record<string, unknown>;
    if (Array.isArray(schema.required)) {
      for (const req of schema.required) {
        if (!(req in obj)) errors.push(`${path}: missing required property '${req}'`);
      }
    }
    const props: Record<string, JsonSchema> = schema.properties ?? {};
    for (const [k, val] of Object.entries(obj)) {
      if (k in props) {
        validateNode(val, props[k]!, root, `${path}.${k}`, errors);
      } else if (schema.additionalProperties === false) {
        errors.push(`${path}: unexpected additional property '${k}'`);
      } else if (schema.additionalProperties && typeof schema.additionalProperties === "object") {
        validateNode(val, schema.additionalProperties, root, `${path}.${k}`, errors);
      }
    }
  }
}

/** Validate a JSON document against schemas/carat.facts.v1.schema.json. */
export function validateFactsV1(doc: unknown): { valid: boolean; errors: string[] } {
  const errors: string[] = [];
  validateNode(doc, FACTS_SCHEMA, FACTS_SCHEMA, "$", errors);
  return { valid: errors.length === 0, errors };
}

function makeValidFactsFixture() {
  const ty = { written: "uint32_t", canonical: "unsigned int", is_pointer: false, is_const: false, is_volatile: false, record_id: null };
  return {
    schema: "carat.facts/1",
    module: "ratelimit",
    file: "examples/ratelimit.c",
    header: "examples/ratelimit.h",
    habit_hash: "0123456789abcdef",
    toolchain: {
      clang_version: "Homebrew clang version 23.1.6",
      llvm_version: "23.1.6",
      std: "c23",
      flags: ["-std=c23", "-Wall"],
    },
    functions: [
      {
        name: "ratelimit_take",
        key: "FunctionDecl:ratelimit_take",
        linkage: "external",
        defined: true,
        file: "examples/ratelimit.c",
        annotations: ["total"],
        return_type: { written: "bool", canonical: "_Bool" },
        params: [{ name: "b", type: { written: "ratelimit_bucket *", canonical: "struct ratelimit_bucket *", is_pointer: true, record_id: "rec:1" }, array_len: null }],
        calls: [{ callee: "carat_add_secs", line: 20, in_loop: false, const_len: null, size_arg_has_nonconst_mul: false, realloc_self_assign: false }],
        fn_refs: [],
        indirect_calls: 0,
        atomics: 0,
        trap_sites: 2,
        variable_copies: 0,
        inline_asm: 0,
        dyn_stack_allocs: 0,
        complexity: 3,
        body_range: { file: "examples/ratelimit.c", start_line: 15, start_col: 63, end_line: 26 },
      },
    ],
    declarations: [
      { name: "ratelimit_take", file: "examples/ratelimit.h", line: 42, linkage: "external", return_type: { written: "bool", canonical: "_Bool" }, params: [ty] },
    ],
    bodies: [
      {
        fn: "ratelimit_take",
        file: "examples/ratelimit.c",
        node_kinds: [{ kind: "IfStmt", line: 17 }],
        casts: [{ expr_kind: "ImplicitCastExpr", cast_kind: "IntegralCast", from: ty, to: ty, line: 18, from_is_zero_literal: false }],
        member_accesses: [{ field: "tokens", record_id: "rec:1", record_name: "ratelimit_bucket", base_type: ty, line: 19 }],
        inits: [{ kind: "InitListExpr", type: ty, line: 21 }],
        local_vars: [{ name: "n", storage: "auto", type: ty, has_init: true, line: 16 }],
        null_macro_uses: [{ line: 22, file: "examples/ratelimit.c" }],
      },
    ],
    records: [
      {
        id: "rec:1",
        name: "ratelimit_bucket",
        typedef_names: ["ratelimit_bucket"],
        tag: "struct",
        is_anonymous: false,
        decl_file: "examples/ratelimit.h",
        decl_line: 10,
        size_bytes: 24,
        align_bytes: 8,
        padding_bytes: 0,
        fields: [{ id: "fld:1", name: "tokens", type: ty, array_len: null, is_private: true, line: 11 }],
      },
    ],
    globals: [
      { name: "g_init", file: "examples/ratelimit.c", line: 5, linkage: "internal", type: ty, has_init: true, fn_refs: [], casts: [], inits: [] },
    ],
    datum: {
      header: "examples/ratelimit.h",
      hash: "abcdef0123456789",
      items: [{ key: "FunctionDecl:ratelimit_take", hash: "abcdef0123456789", canonical: "bool ratelimit_take(ratelimit_bucket *)" }],
    },
    macros: [{ name: "RL_MIN", file: "examples/ratelimit.h", line: 8, is_function_like: true, params: ["a", "b"], variadic: false, body: "((a)<(b)?(a):(b))" }],
    preprocessor: {
      include_guard: true,
      header_conditionals: 0,
      includes: [{ file: "examples/ratelimit.c", line: 1, target: "ratelimit.h", is_angled: false }],
      feature_test_macros: [],
    },
    claims: {
      laws: [{ name: "law_take_spends_one", status: "accepted", params: [ty] }],
      invariants: ["inv_bucket"],
      generators: [{ name: "gen_bucket", params: [ty] }],
      totals: ["ratelimit_take"],
      evidence_floor: "law=proven",
    },
    diagnostics: [{ severity: "warning", message: "unused", file: "examples/ratelimit.c", line: 9, flag: "-Wunused" }],
  };
}

function sh(cmd: string[]) {
  const r = Bun.spawnSync(cmd, { cwd: ROOT });
  return { code: r.exitCode, out: r.stdout.toString(), err: r.stderr.toString() };
}

test("schema validator accepts valid carat.facts/1 JSON and rejects invalid documents", () => {
  const valid = makeValidFactsFixture();
  expect(validateFactsV1(valid)).toEqual({ valid: true, errors: [] });

  const badSchemaConst = structuredClone(valid);
  (badSchemaConst as any).schema = "carat.facts/2";
  expect(validateFactsV1(badSchemaConst).valid).toBe(false);

  const missingRequired = structuredClone(valid) as any;
  delete missingRequired.globals;
  expect(validateFactsV1(missingRequired).valid).toBe(false);

  const extraProp = structuredClone(valid) as any;
  extraProp.unknown_field = 123;
  expect(validateFactsV1(extraProp).valid).toBe(false);

  const badHabitHash = structuredClone(valid);
  badHabitHash.habit_hash = "NOT_HEX";
  expect(validateFactsV1(badHabitHash).valid).toBe(false);

  const badComplexity = structuredClone(valid);
  badComplexity.functions[0]!.complexity = 0;
  expect(validateFactsV1(badComplexity).valid).toBe(false);

  const badLinkage = structuredClone(valid) as any;
  badLinkage.functions[0].linkage = "static";
  expect(validateFactsV1(badLinkage).valid).toBe(false);

  const missingCanonical = structuredClone(valid) as any;
  delete missingCanonical.functions[0].return_type.canonical;
  expect(validateFactsV1(missingCanonical).valid).toBe(false);

  const badDiagSeverity = structuredClone(valid) as any;
  badDiagSeverity.diagnostics[0].severity = "fatal";
  expect(validateFactsV1(badDiagSeverity).valid).toBe(false);
});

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

const ORACLE_TIMEOUT_MS = 120_000;

test("golden oracle: carat check --json matches across examples/ and neg/", () => {
  const golden = JSON.parse(readFileSync(join(GOLDEN, "diagnostics.json"), "utf8"));
  for (const [suite, args] of Object.entries(DIAG_SUITES)) {
    const r = sh([CARAT_BIN, "check", "--json", ...args]);
    const diags = r.out
      .trim()
      .split("\n")
      .filter(Boolean)
      .map((l) => JSON.parse(l));
    expect({ exitCode: r.code, diags }).toEqual(golden[suite]);
  }
}, ORACLE_TIMEOUT_MS);

test("golden oracle: carat bounds matches across all module functions", () => {
  const golden: Record<string, string> = JSON.parse(readFileSync(join(GOLDEN, "bounds.json"), "utf8"));
  for (const [fn, expected] of Object.entries(golden)) {
    const r = sh([CARAT_BIN, "bounds", fn]);
    expect(r.code).toBe(0);
    expect(r.out).toBe(expected);
  }
}, ORACLE_TIMEOUT_MS);

test("golden oracle: carat datum items and hash match across include/, examples/, neg/", () => {
  const golden: Record<string, { hash: string; items: { hash: string; file: string; key: string }[] }> = JSON.parse(
    readFileSync(join(GOLDEN, "datum.json"), "utf8"),
  );
  for (const [header, expected] of Object.entries(golden)) {
    const rh = sh([CARAT_BIN, "datum", "hash", header]);
    expect(rh.code).toBe(0);
    expect(rh.out.trim().split(/\s+/)[0]).toBe(expected.hash);

    const ri = sh([CARAT_BIN, "datum", "items", header]);
    expect(ri.code).toBe(0);
    const items = ri.out
      .trim()
      .split("\n")
      .filter(Boolean)
      .map((l) => {
        const [hash, file, key] = l.split(/\s+/);
        return { hash, file, key };
      });
    expect(items).toEqual(expected.items);
  }
}, ORACLE_TIMEOUT_MS);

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

test("golden oracle: ctops complexity (CRAP) and bodyLines match across all modules", () => {
  const golden: Record<string, { complexity: Record<string, { comp: number; line: number }>; bodyLines: Record<string, number> }> = JSON.parse(
    readFileSync(join(GOLDEN, "ctops.json"), "utf8"),
  );
  for (const [file, expected] of Object.entries(golden)) {
    expect(complexityOf(file)).toEqual(expected.complexity);
    expect(bodyLinesOf(file)).toEqual(expected.bodyLines);
  }
}, ORACLE_TIMEOUT_MS);
