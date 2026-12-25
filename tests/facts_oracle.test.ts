// tests/facts_oracle.test.ts: G1 golden oracle snapshots & carat.facts/1 JSON Schema validator.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { bodyLinesOf, complexityOf, factsOf, ROOT, sh } from "./oracle_facts.ts";
const GOLDEN = join(import.meta.dir, "golden");
const CARAT_BIN = process.env.CARAT_BIN ?? "./build/carat";
const ORACLE_TIMEOUT_MS = 120_000;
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

  if (Array.isArray(schema.anyOf)) {
    const branchErrors: string[] = [];
    for (const sub of schema.anyOf as JsonSchema[]) {
      const errs: string[] = [];
      validateNode(v, sub, root, path, errs);
      if (errs.length === 0) return;
      branchErrors.push(errs.join("; "));
    }
    errors.push(`${path}: matched no anyOf branch (${branchErrors.join(" | ")})`);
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
    if (typeof schema.maximum === "number" && v > schema.maximum) {
      errors.push(`${path}: ${v} > maximum ${schema.maximum}`);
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

const DIAG_SCHEMA = JSON.parse(readFileSync(join(ROOT, "schemas/carat.diagnostic.v1.schema.json"), "utf8"));
const GRADE_SCHEMA = JSON.parse(readFileSync(join(ROOT, "schemas/carat.grade.v1.schema.json"), "utf8"));

/** Validate a JSON document against schemas/carat.facts.v1.schema.json. */
export function validateFactsV1(doc: unknown): { valid: boolean; errors: string[] } {
  const errors: string[] = [];
  validateNode(doc, FACTS_SCHEMA, FACTS_SCHEMA, "$", errors);
  return { valid: errors.length === 0, errors };
}

/** Validate a JSON document against schemas/carat.diagnostic.v1.schema.json. */
export function validateDiagnosticV1(doc: unknown): { valid: boolean; errors: string[] } {
  const errors: string[] = [];
  validateNode(doc, DIAG_SCHEMA, DIAG_SCHEMA, "$", errors);
  return { valid: errors.length === 0, errors };
}

/** Validate a JSON document against schemas/carat.grade.v1.schema.json ($defs/request). */
export function validateGradeRequestV1(doc: unknown): { valid: boolean; errors: string[] } {
  const errors: string[] = [];
  validateNode(doc, GRADE_SCHEMA.$defs.request, GRADE_SCHEMA, "$", errors);
  return { valid: errors.length === 0, errors };
}

/** Validate a JSON document against schemas/carat.grade.v1.schema.json ($defs/response). */
export function validateGradeResponseV1(doc: unknown): { valid: boolean; errors: string[] } {
  const errors: string[] = [];
  validateNode(doc, GRADE_SCHEMA.$defs.response, GRADE_SCHEMA, "$", errors);
  return { valid: errors.length === 0, errors };
}

function makeValidFactsFixture() {
  const ty = {
    written: "uint32_t",
    canonical: "unsigned int",
    is_pointer: false,
    is_const: false,
    is_volatile: false,
    record_id: null,
    enum_id: null,
    pointee_const: false,
  };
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
        return_type: { written: "bool", canonical: "_Bool", pointee_const: false, enum_id: null },
        params: [{ name: "b", type: { written: "ratelimit_bucket *", canonical: "struct ratelimit_bucket *", is_pointer: true, record_id: "rec:1", enum_id: null, pointee_const: false }, array_len: null }],
        calls: [{ callee: "carat_add_secs", line: 20, in_loop: false, const_len: null, size_arg_has_nonconst_mul: false, realloc_self_assign: false }],
        fn_refs: [],
        indirect_calls: 0,
        atomics: 0,
        atomic_ops: [],
        trap_sites: 2,
        variable_copies: 0,
        inline_asm: 0,
        dyn_stack_allocs: 0,
        complexity: 3,
        body_range: { file: "examples/ratelimit.c", start_line: 15, start_col: 63, end_line: 26 },
      },
    ],
    declarations: [
      { name: "ratelimit_take", file: "examples/ratelimit.h", line: 42, linkage: "external", return_type: { written: "bool", canonical: "_Bool", pointee_const: false, enum_id: null }, params: [ty] },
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
        fields: [{ id: "fld:1", name: "tokens", type: ty, array_len: null, offset_bytes: 0, element_type: null, is_private: true, line: 11 }],
      },
    ],
    enums: [],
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

test("the schema rejects a malformed atomic_ops entry", () => {
  const valid = makeValidFactsFixture();
  const ops = (mutate: (o: any) => void) => {
    const doc = structuredClone(valid) as any;
    doc.functions[0].atomics = 1;
    doc.functions[0].atomic_ops = [{ op: "load", ordering: "acquire", failure_ordering: null }];
    mutate(doc.functions[0].atomic_ops[0]);
    return validateFactsV1(doc);
  };
  expect(ops(() => {})).toEqual({ valid: true, errors: [] });
  expect(ops((o) => (o.op = "wait")).valid).toBe(false);
  expect(ops((o) => (o.ordering = "relaxed")).valid).toBe(false);
  expect(ops((o) => (o.failure_ordering = "acq_rel")).valid).toBe(false);
  expect(ops((o) => delete o.failure_ordering).valid).toBe(false);
  const missingOps = structuredClone(valid) as any;
  delete missingOps.functions[0].atomic_ops;
  expect(validateFactsV1(missingOps).valid).toBe(false);
});

test("the schema requires the M1.5 delta fields and rejects malformed enums", () => {
  const valid = makeValidFactsFixture();
  expect(validateFactsV1(valid)).toEqual({ valid: true, errors: [] });

  const enumDoc = structuredClone(valid) as any;
  enumDoc.enums = [
    {
      id: "0x0000000c",
      name: null,
      typedef_names: ["ratelimit_error"],
      decl_file: "examples/ratelimit.h",
      decl_line: 29,
      size_bytes: 4,
      is_signed: false,
      underlying_type: { written: "unsigned int", canonical: "unsigned int", pointee_const: false, enum_id: null },
      variants: [{ name: "RATELIMIT_OK", value: 0 }],
    },
  ];
  expect(validateFactsV1(enumDoc)).toEqual({ valid: true, errors: [] });

  const noPointeeConst = structuredClone(valid) as any;
  delete noPointeeConst.functions[0].params[0].type.pointee_const;
  expect(validateFactsV1(noPointeeConst).valid).toBe(false);

  const noEnumId = structuredClone(valid) as any;
  delete noEnumId.records[0].fields[0].type.enum_id;
  expect(validateFactsV1(noEnumId).valid).toBe(false);

  const noOffset = structuredClone(valid) as any;
  delete noOffset.records[0].fields[0].offset_bytes;
  expect(validateFactsV1(noOffset).valid).toBe(false);

  const negativeOffset = structuredClone(valid) as any;
  negativeOffset.records[0].fields[0].offset_bytes = -8;
  expect(validateFactsV1(negativeOffset).valid).toBe(false);

  const noEnums = structuredClone(valid) as any;
  delete noEnums.enums;
  expect(validateFactsV1(noEnums).valid).toBe(false);

  const elementType = (mutate: (doc: any) => void) => {
    const doc = structuredClone(valid) as any;
    mutate(doc);
    return validateFactsV1(doc);
  };
  // element_type is `type_ref | null`, and anyOf must carry the full closed shape.
  expect(
    elementType((d) => {
      d.records[0].fields[0].element_type = {
        written: "uint32_t",
        canonical: "unsigned int",
        is_pointer: false,
        is_const: false,
        is_volatile: false,
        record_id: null,
        enum_id: null,
        pointee_const: false,
      };
    }),
  ).toEqual({ valid: true, errors: [] });
  expect(elementType((d) => (d.records[0].fields[0].element_type = 7)).valid).toBe(false);
  expect(
    elementType((d) => {
      d.records[0].fields[0].element_type = { written: "uint32_t", canonical: "unsigned int" };
    }).valid,
  ).toBe(false);

  const badVariant = (mutate: (v: any) => void) => {
    const doc = structuredClone(enumDoc) as any;
    mutate(doc.enums[0].variants[0]);
    return validateFactsV1(doc);
  };
  expect(badVariant((v) => (v.value = "0")).valid).toBe(false);
  expect(badVariant((v) => delete v.name).valid).toBe(false);
  expect(badVariant((v) => (v.note = "extra")).valid).toBe(false);

  const badEnum = (mutate: (e: any) => void) => {
    const doc = structuredClone(enumDoc) as any;
    mutate(doc.enums[0]);
    return validateFactsV1(doc);
  };
  expect(badEnum((e) => delete e.underlying_type).valid).toBe(false);
  expect(badEnum((e) => (e.size_bytes = -4)).valid).toBe(false);
  expect(badEnum((e) => (e.typedef_names = "ratelimit_error")).valid).toBe(false);
});

test("facts oracle: ratelimit emits its enum, pointee constness and exact field offsets", () => {
  const doc: any = factsOf("examples/ratelimit.c");
  const err = (doc.enums ?? []).find((e: any) => (e.typedef_names ?? []).includes("ratelimit_error"));
  expect(err).toBeDefined();
  // An anonymous `typedef enum` has no tag of its own; the alias is the spelling.
  expect(err.name).toBeNull();
  expect(err.typedef_names).toEqual(["ratelimit_error"]);
  expect(err.decl_file).toBe("examples/ratelimit.h");
  expect(err.decl_line).toBe(29);
  expect(err.size_bytes).toBe(4);
  expect(err.is_signed).toBe(false);
  expect(err.variants).toEqual([
    { name: "RATELIMIT_OK", value: 0 },
    { name: "RATELIMIT_ZERO_CAPACITY", value: 1 },
    { name: "RATELIMIT_ZERO_REFILL", value: 2 },
  ]);

  const fns = new Map<string, any>((doc.functions ?? []).filter((f: any) => f.defined).map((f: any) => [f.name, f]));
  expect(fns.get("ratelimit_tokens").params[0].type.pointee_const).toBe(true);
  expect(fns.get("ratelimit_tokens").params[0].type.is_const).toBe(false);
  expect(fns.get("ratelimit_take").params[0].type.pointee_const).toBe(false);

  const bucket = (doc.records ?? []).find((r: any) => (r.typedef_names ?? []).includes("ratelimit_bucket"));
  expect(bucket.fields.map((f: any) => [f.name, f.offset_bytes])).toEqual([
    ["_capacity", 0],
    ["_tokens", 4],
    ["_refill_per_s", 8],
    ["_last", 16],
  ]);
  for (const f of bucket.fields) expect(f.element_type).toBeNull();

  expect(validateFactsV1(doc)).toEqual({ valid: true, errors: [] });
}, ORACLE_TIMEOUT_MS);

test("facts oracle: spsc_ring keeps the array element beside the type and never unwraps it", () => {
  const doc: any = factsOf("examples/spsc_ring.c");
  const ring = (doc.records ?? []).find((r: any) => (r.typedef_names ?? []).includes("spsc_ring_t"));
  const buf = ring.fields.find((f: any) => f.name === "_buf");
  expect(buf.offset_bytes).toBe(16);
  expect(buf.array_len).toBe("8");
  expect(buf.element_type.written).toBe("uint32_t");
  // TypeRef.record_id/enum_id unwrap pointers only; array element types live in
  // FieldFact.element_type, so the array field itself carries no record.
  expect(buf.type.record_id).toBeNull();
  expect(buf.type.enum_id).toBeNull();

  const fns = new Map<string, any>((doc.functions ?? []).filter((f: any) => f.defined).map((f: any) => [f.name, f]));
  expect(fns.get("spsc_ring_len").params[0].type.pointee_const).toBe(true);
  expect(fns.get("spsc_ring_push").params[0].type.pointee_const).toBe(false);

  expect(validateFactsV1(doc)).toEqual({ valid: true, errors: [] });
}, ORACLE_TIMEOUT_MS);

test("atomic_ops reports op, ordering and cmpxchg failure ordering, and matches the atomics count", () => {
  const doc: any = factsOf("neg/atomic.c");
  const byName = new Map<string, any>(doc.functions.filter((f: any) => f.defined).map((f: any) => [f.name, f]));
  const at = (n: string) => byName.get(n);
  expect(at("atomic_load").atomic_ops).toEqual([{ op: "load", ordering: "acquire", failure_ordering: null }]);
  expect(at("atomic_one").atomic_ops).toEqual([{ op: "store", ordering: "release", failure_ordering: null }]);
  expect(at("atomic_slack").atomic_ops).toEqual([{ op: "store", ordering: "seq_cst", failure_ordering: null }]);
  expect(at("atomic_over").atomic_ops).toEqual([
    { op: "store", ordering: "release", failure_ordering: null },
    { op: "rmw", ordering: "monotonic", failure_ordering: null },
  ]);
  // A barrier: the ordering is the whole fact.
  expect(at("atomic_hot_callee").atomic_ops).toEqual([
    { op: "rmw", ordering: "acq_rel", failure_ordering: null },
    { op: "fence", ordering: "seq_cst", failure_ordering: null },
  ]);
  // Compare-exchange carries a failure ordering; nothing else does.
  expect(at("atomic_cas").atomic_ops).toEqual([
    { op: "cmpxchg", ordering: "acq_rel", failure_ordering: "acquire" },
  ]);
  for (const fn of doc.functions) {
    expect(fn.atomic_ops?.length ?? 0).toBe(fn.atomics);
    for (const op of fn.atomic_ops ?? []) {
      if (op.op !== "cmpxchg") expect(op.failure_ordering).toBeNull();
    }
  }
  expect(validateFactsV1(doc)).toEqual({ valid: true, errors: [] });
}, ORACLE_TIMEOUT_MS);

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

    const rh = sh([CARAT_BIN, "datum", "hash", header]);
    expect(rh.code).toBe(0);
    expect(rh.out.trim().split(/\s+/)[0]).toBe(expected.hash);
  }
}, ORACLE_TIMEOUT_MS);

test("golden oracle: ctops complexity (CRAP) and bodyLines match across all modules", () => {
  const golden: Record<string, { complexity: Record<string, { comp: number; line: number }>; bodyLines: Record<string, number> }> = JSON.parse(
    readFileSync(join(GOLDEN, "ctops.json"), "utf8"),
  );
  for (const [file, expected] of Object.entries(golden)) {
    expect(complexityOf(file)).toEqual(expected.complexity);
    expect(bodyLinesOf(file)).toEqual(expected.bodyLines);
  }
}, ORACLE_TIMEOUT_MS);

test("schemas/carat.diagnostic.v1.schema.json validates golden diagnostics + witness and rejects invalid shapes", () => {
  const golden = JSON.parse(readFileSync(join(GOLDEN, "diagnostics.json"), "utf8"));
  for (const [suite, entry] of Object.entries(golden as Record<string, { diags: unknown[] }>)) {
    for (const d of entry.diags) {
      const res = validateDiagnosticV1(d);
      expect({ suite, valid: res.valid, errors: res.errors }).toEqual({ suite, valid: true, errors: [] });
    }
  }
  const specGap = {
    schema: "carat.diagnostic/1",
    code: "CARAT-SPEC-001",
    module: "bytebuf",
    fn: "bytebuf_join",
    message: "bytebuf_join diverges from reference habit",
    severity: "error",
    witness: {
      inputs: { gen_len: 0, n: 0, parts: [], sep: [44], sep_len: 1 },
      orig: { out: { ret: 0, obs: { view_len: 0, data: [] } }, trap: "none" },
      mut: { out: null, trap: "SIGSEGV" },
      trap_class: "SIGSEGV",
    },
  };
  expect(validateDiagnosticV1(specGap)).toEqual({ valid: true, errors: [] });
  expect(validateDiagnosticV1({ ...specGap, extra: true }).valid).toBe(false);
  expect(validateDiagnosticV1({ ...specGap, code: "BAD-1" }).valid).toBe(false);
  expect(validateDiagnosticV1({ ...specGap, witness: { ...specGap.witness, trap_class: "SIGKILL" } }).valid).toBe(false);
  expect(validateDiagnosticV1({ ...specGap, witness: { ...specGap.witness, extra: 1 } }).valid).toBe(false);
});

test("schemas/carat.grade.v1.schema.json validates request/response fixtures and rejects bounds violations", () => {
  const validReq = {
    schema: "carat.grade.request/1",
    id: "req-001",
    module: "ratelimit",
    datum_header: "examples/ratelimit.h",
    candidate_c: "int ok(void) { return 0; }",
    mode: "full",
    reference_c: "examples/ratelimit.c",
    wasm_test_c: "int main(void) { return 0; }",
    expected_datum_hash: "0123456789abcdef",
    small_cap: 4,
    timeout_ms: 15000,
    compile_timeout_ms: 60000,
    wasm_fuel: 50000000,
  };
  expect(validateGradeRequestV1(validReq)).toEqual({ valid: true, errors: [] });
  expect(validateGradeRequestV1({ ...validReq, extra: 1 }).valid).toBe(false);
  expect(validateGradeRequestV1({ ...validReq, mode: "bad" }).valid).toBe(false);
  expect(validateGradeRequestV1({ ...validReq, small_cap: 0 }).valid).toBe(false);
  expect(validateGradeRequestV1({ ...validReq, small_cap: 4097 }).valid).toBe(false);
  expect(validateGradeRequestV1({ ...validReq, timeout_ms: 50 }).valid).toBe(false);
  expect(validateGradeRequestV1({ ...validReq, timeout_ms: 60001 }).valid).toBe(false);
  expect(validateGradeRequestV1({ ...validReq, compile_timeout_ms: 999 }).valid).toBe(false);
  expect(validateGradeRequestV1({ ...validReq, compile_timeout_ms: 120001 }).valid).toBe(false);
  expect(validateGradeRequestV1({ ...validReq, wasm_fuel: 0 }).valid).toBe(false);
  expect(validateGradeRequestV1({ ...validReq, wasm_fuel: 500000001 }).valid).toBe(false);

  const validRes = {
    schema: "carat.grade.response/1",
    id: "req-001",
    verdict: "pass",
    passed: true,
    reward: 1.0,
    candidate_sha256: "a".repeat(64),
    datum_hash: "0123456789abcdef",
    wasm: {
      ran: true,
      exit_code: 0,
      stdout_sha256: "b".repeat(64),
      timed_out: false,
      fuel_exhausted: false,
    },
    diagnostics: [],
    elapsed_ms: 142,
  };
  expect(validateGradeResponseV1(validRes)).toEqual({ valid: true, errors: [] });

  const parseErrRes = {
    ...validRes,
    id: null,
    verdict: "error",
    passed: false,
    reward: 0.0,
    candidate_sha256: null,
    datum_hash: null,
    wasm: { ran: false, exit_code: null, stdout_sha256: null, timed_out: false, fuel_exhausted: false },
    diagnostics: [
      {
        schema: "carat.diagnostic/1",
        code: "CARAT-GRADE-002",
        module: "request",
        message: "request line exceeds 262144 bytes",
        severity: "error",
      },
    ],
  };
  expect(validateGradeResponseV1(parseErrRes)).toEqual({ valid: true, errors: [] });
  expect(validateGradeResponseV1({ ...validRes, reward: 0.5 }).valid).toBe(false);
  expect(validateGradeResponseV1({ ...validRes, extra: true }).valid).toBe(false);
});
