<p align="center">
  <a href="https://github.com/Hedronite/carat">
    <img src="assets/carat-brand.jpg" alt="Carat" width="440">
  </a>
</p>

<h1 align="center">Carat</h1>

<p align="center">
  <strong>Machine-checked contracts, capability isolation, and formal verification for C23.</strong>
</p>

<p align="center">
  <a href="#current-state"><img src="https://img.shields.io/badge/Status-v0.2.0%20post--A4-C9A46A?style=flat&colorA=0B0B0B" alt="Status: v0.2.0 post-A4"></a>
  <a href="docs/CARAT.md"><img src="https://img.shields.io/badge/C-C23-C9A46A?style=flat&colorA=0B0B0B&logo=c&logoColor=C9A46A" alt="C23"></a>
  <a href="#the-c-tops-gate"><img src="https://img.shields.io/badge/C--TOPS%200.2-pass-3D46C2?style=flat&colorA=0B0B0B" alt="C-TOPS 0.2: pass"></a>
  <a href="https://github.com/diffblue/cbmc"><img src="https://img.shields.io/badge/CBMC-6.11%20%2B%20CaDiCaL-C9A46A?style=flat&colorA=0B0B0B" alt="CBMC 6.11 + CaDiCaL"></a>
  <a href="proofs/"><img src="https://img.shields.io/badge/Lean%204-v4.36.0-C9A46A?style=flat&colorA=0B0B0B" alt="Lean 4 v4.36.0"></a>
  <a href="https://hedronite.com"><img src="https://img.shields.io/badge/org-hedronite.com-C9A46A?style=flat&colorA=0B0B0B" alt="hedronite.com"></a>
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#how-carat-works">How it works</a> ·
  <a href="#current-state">Current state</a> ·
  <a href="#the-c-tops-gate">The gate</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#future-vision">Future vision</a> ·
  <a href="docs/CARAT.md">Specification</a>
</p>

<p align="center">
  Built by <a href="https://github.com/VirtualMachinist">VirtualMachinist</a> for <a href="https://hedronite.com">Hedronite</a>.
</p>

---

Carat is a strict dialect of C23 with a single annotation header, a compiler-backed static inspector, a bit-precise CBMC prover, and a 13-layer verification gate.

It stays plain C23: under any compiler other than Clang, the annotations compile out to nothing and your code builds unchanged. Under Carat, your `.h` files become executable specifications. Every module declares its resource ceilings, OS capabilities, concurrency tier, totality claims, invariants, and behavioral laws in the header, and the toolchain refuses any build where the `.c` implementation violates—or under-specifies—what the header promises.

*Carat* is named after the *keration* (carob seed), the standard weight jewelers measured stones against, with a nod to the caret (`^`) pointing at an offending token.

## Why C23?

Most systems projects already depend on C at the bottom of the stack, and C has three properties that make static auditing surprisingly clean:

1. **No hidden costs.** Every heap allocation, variable-length copy, indirect call, lock, and syscall is explicit in LLVM IR.
2. **Built-in interface separation.** C has split headers (`.h`) from implementations (`.c`) for fifty years. Carat turns the header into the **datum** (the hashed contract callers depend on) and the `.c` file into the **habit** (the implementation checked against it).
3. **Mature verification and target tooling.** Clang, CBMC, ASan/UBSan/TSan, libFuzzer, and WebAssembly toolchains already work on C out of the box.

Carat does not try to turn C into Rust with macros. It narrows C to a verifiable subset, eliminates ambient authority and silent integer UB, proves behavioral contracts with a SAT solver, and uses mutation testing on the *laws themselves* to catch missing specifications.

## What Carat code looks like

Promises live right beside the function signatures in the module's header (`examples/ratelimit.h`):

```c
/* ratelimit.h — datum */

bool ratelimit_take(ratelimit_bucket *b, carat_instant now) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0")
        CARAT_CONCURRENCY("sequential") CARAT_STACK_BOUNDED;

static inline bool law_refusal_means_empty(ratelimit_bucket b, carat_instant now)
    CARAT_LAW("proposed") {
  return ratelimit_take(&b, now) || ratelimit_tokens(&b) == 0;
}
```

The inspector measures the `.c` implementation against the header and traces every counted cost back to its call site:

```text
$ ./build/carat bounds ratelimit_take
axis          declared                           measured
authority     uses []                            uses []
cost          alloc 0, copy 0, dispatch 0, sync 0 copy 0, alloc 0, rc 0, guard 8, dispatch 0, sync 0
concurrency   sequential                         sequential
traps         total                              8 guard site(s); total is graded by prove
stack         bounded                            bounded
evidence      law=proven,invariant=proven,total=proven 13/13 claims proven in ratelimit
```

When code breaks a contract or uses an unmodeled C construct, `carat check` emits a diagnostic (prose or `carat.diagnostic/1` JSON) naming the rule and the exact fix:

```text
error CARAT-ALLOW-002 subset::subset_ptr_to_int: a PointerToIntegral cast from 'const int *'
      to 'uintptr_t' in subset_ptr_to_int is outside the Carat subset
      patch: keep pointers as pointers; carry an index or a size_t offset instead
```

## Quick start

**Current host toolchain:** macOS (Apple Silicon) with Apple Clang 21 (host build pin), Homebrew LLVM/Clang 23 (`llvm@23`, analysis extractor plugin), Rust (`judge/`, `carat` v0.2.0 binary), Lean 4 (`v4.36.0` for `proofs/`), CBMC 6.11 + CaDiCaL, Zig + `wasmtime` + Docker (`CARAT_DOCKER_HOST` for Linux `aarch64-linux-musl` parity), and [Bun](https://bun.sh) 1.4 (for `tools/ctops.ts` gate orchestration and test suites). Native Nix packaging across `aarch64-darwin` and `x86_64-linux` is queued next in **Milestone M0**.

```sh
brew install llvm@23 cbmc lld clang-format zig wasmtime
git clone https://github.com/Hedronite/carat && cd carat

make extractor                                     # build Clang 23 C++ extractor plugin
cargo build --release --manifest-path judge/Cargo.toml
cp judge/target/release/carat build/carat          # native Rust judge (tools/carat.ts retired)

make && ./build/service                            # build and run the example multi-tenant service
./build/carat check                                # run all static rules (~6.5 ms median)
./build/carat bounds ratelimit_take                # compare declared ceilings vs. measured IR costs
./build/carat prove ratelimit                      # run CBMC bit-precise proofs for one module
./build/carat datum diff                           # check whether any header contract changed
bun test                                           # run negative, forgery, subset, cost, oracle, and hash tests
make gate                                          # run the full C-TOPS verification gate (13 active layers)
```

`./build/carat check` runs in **~6.5 ms median** on warm extracted facts. On G5 sign-off (`919a5b3`), a full cold `make gate` ran in **~170 s** (`spec` layer 151.7 s with empty cache; warm runs reuse `evidence/spec.json`).

Both `./build/carat check --json` and `bun tools/ctops.ts gate --json` emit structured JSON for CI and coding agents.

## How Carat works

Four rules anchor the toolchain:

1. **The Datum Rule.** Callers are checked strictly against the callee's header (`.h`), never its `.c` implementation. Changing an implementation never breaks a caller; weakening a header contract changes its canonical AST/macro hash and surfaces in `carat datum diff`.
2. **The Modus Rule.** Every function's powers—heap allocation, variable-length copies, indirect dispatch, synchronization, traps, OS capabilities, concurrency tier, and stack recursion—are measured from Clang IR and checked against declared ceilings.
3. **The Subset Rule.** Inside non-runtime function bodies and file-scope initializers, only AST node kinds and cast kinds on the explicit allowlist are accepted. Inline assembly, `_Generic`, statement expressions, computed `goto`, pointer-integer casts, and unrelated struct pointer casts are refused by default. Private `_`-prefixed struct fields are enforced across `typedef` aliases, wrapper structs, unions, `void *` conversions, static/file-scope storage, and cross-file prototypes.
4. **The Evidence Rule.** Laws, invariants, and `CARAT_TOTAL` claims are graded (`refuted`, `assumed`, `checked`, `proven`) by CBMC 6.11 (with CaDiCaL) and tied to content hashes of both the header and preprocessed `.c` file. Modules declare minimum evidence floors (`CARAT_EVIDENCE_FLOOR`) that fail the build if a proof goes stale or drops below grade.

### Law mutation (testing the specifications)

Passing unit tests and proving laws still leaves a blind spot: *what if your laws are too weak?*

Carat's `spec` layer mutates every viable operator in claim-bearing modules and asks two questions:

1. **Does any claim fail?** If a law, invariant, or `CARAT_TOTAL` check catches the mutant, the verdict is `caught`.
2. **If every claim still holds, can a caller tell the difference?** CBMC runs the original and mutated functions side-by-side in isolated memory ("two worlds") and compares return values, observers, and mutable buffers. A difference means a **spec gap**—observable behavior that no law pins down.

When first turned on, law mutation immediately uncovered 15 spec gaps across five functions in the example suite, and upgrading the solver to CaDiCaL exposed two more in `histo_digest` that MiniSat had previously timed out on.

### Built for coding agents

Carat's agent contract (`docs/REFERENCE.md` plus the three headers in `include/`) fits in **15.1 KB**. Diagnostics emit structured `carat.diagnostic/1` JSON with actionable `patch` fields, and `datum diff` makes silent contract weakening immediately visible. In cold-start benchmarks across Haiku, Sonnet, and Opus 5.5 (18 tasks, zero tools during initial write), models produced 18/18 first-pass green modules and proved 11/13 claim-bearing modules within two CBMC counterexample repair rounds.

## Current state

Everything below is landed and verified on `main` (`919a5b3`, post-A1/A2/A3.1/A3.2/A4):

| Feature | Status | Details |
|---|---|---|
| **Dialect & runtime** | Working | `include/carat.h` (117 LOC), `carat_cap.h` (22 LOC), `carat_task.h` (51 LOC), and 102 LOC of trusted C runtime (`src/carat_cap.c`, `src/carat_task.c`) |
| **Clang 23 C++ extractor** | Working | `extractor/carat_extract.cpp` single-pass AST + `PPCallbacks` + LLVM IR plugin emitting `carat.facts/1` (`schemas/carat.facts.v1.schema.json`) |
| **Native Rust judge** | Working | `judge/` (`carat` v0.2.0, `rayon`-parallelized, `6.5 ms` median `check`, 38 `CARAT-*` rules); `tools/carat.ts` deleted in `d54017c` |
| **Bit-precise prover** | Working | CBMC 6.11 + CaDiCaL (`--json-ui`); **34 claims** in the example suite (**29 proven, 5 checked, 0 assumed, 0 refuted**) with vacuity probes and hash-based staleness tracking |
| **Law mutation (`spec`)** | Working | **85 mutants** in claim-bearing modules: **55 caught, 5 equivalent, 0 gaps, 25 undecided**; **5** hand-written "equivalent" mutation acks confirmed by CBMC |
| **Lean 4 meta-proofs** | Working | `proofs/Proofs/{DatumComposition,MeasureUpperBounds,SubsetNonForgery,LawMutationHonesty}.lean` (`lean4:v4.36.0`, 0 `sorry`, 0 custom axioms) + `proofs/NOT-MODELED.md` |
| **Cross-target parity** | Working | `-O0` (ASan), `-O2`, `-O3`, `zig cc` `aarch64-linux-musl` (Docker `ubuntu:24.04`), `zig cc` `wasm32-wasi` (`wasmtime`), and zero-import `make wasm` pure/web modules |
| **Negative & oracle suite** | Working | `bun test`: **15/15 test suites** covering false promises, C-POIRE rules, subset exclusions, cost traps, datum-hash invariants, `carat.facts/1` schema/golden oracle, and three forgery rounds |

### The C-TOPS gate

`make gate` runs **C-TOPS 0.2** (13 active layers + disabled Tier 2 `fuzz`, 39 laws mapped to C-POIRE 0.3 conditions):

| # | Layer | What it verifies |
|---|---|---|
| 1 | `hygiene` | Toolchain version pins (host + Clang 23 analysis), module manifest, `clang-format` canonical layout |
| 2 | `build` | `-std=c23 -O2 -Werror` with strict warnings and integer/bounds/pointer overflow traps |
| 3 | `tests` | 9 test binaries under ASan (`detect_stack_use_after_return=1`) + UBSan, no recovery |
| 4 | `coverage` | Non-empty `llvm-cov` profiles meeting per-class line floors |
| 5 | `crap` | Change-risk score per function (`if (...) goto cleanup;` discounted to 0) |
| 6 | `mutation` | Operator mutants (per-module `.o` cache, parallelized), run under ASan + UBSan |
| 7 | `memory` | Clang Static Analyzer (`core`, `unix.Malloc`, `deadcode`, `security`): 0 findings |
| 8 | `parity` | Identical exit code & stdout at `-O0` (ASan), `-O2`, `-O3`, `zig cc` `aarch64-linux-musl` (Docker), and `zig cc` `wasm32-wasi` (`wasmtime`) |
| 9 | `thread` | ThreadSanitizer clean on concurrent modules (`gate`, `carat_task`, `carat_cap`) |
| 10 | `evidence` | `./build/carat prove --stale`: 0 refuted claims, all evidence floors met |
| 11 | `spec` | Law mutation via `./build/carat spec`: 0 unacknowledged spec gaps, 0 contradicted equivalent acks |
| 12 | `lean` | `lake -d proofs build` clean (0 `sorry`, 0 custom axioms, `NOT-MODELED.md` present) |
| 13 | `fuzz` | Tier 2 (`libFuzzer` on `CARAT_PARSER` targets — disabled in `c-tops.yaml`) |
| ★ | `laws` | Evaluates all 39 laws against `./build/carat check --json` and layer evidence |

G5 baseline (`919a5b3`): **13 active layers green**, cold `spec` **151.7 s**, full gate **169.9 s** (warm runs reuse `evidence/spec.json`).

### Current limits

Carat narrows how C fails rather than claiming full memory safety:

- **Cross-file lifetimes and aliasing are not checked yet.** A `str8` view into a `bytebuf` goes stale when the buffer grows or is freed (including self-aliasing like `bytebuf_append(&b, bytebuf_view(&b))`), and cross-file leaks/double-frees escape the single-file static analyzer.
- **`CARAT_TOTAL` assumes non-null pointer parameters.** The CBMC harness currently passes `&local` / valid allocations for pointer parameters, so passing `nullptr` is outside the current totality guarantee until nullability annotations land.
- **Dynamic out-of-bounds access in non-total functions** is tested by ASan rather than proven (`-fsanitize=bounds` only guards fixed arrays).
- **Race freedom is tested, not proven.** Concurrency tiers separate `shared` (mutexes) and `atomic` (LLVM atomics), while both currently share one integer `sync` cost counter; TSan tests for actual data races.
- **Law mutation is bounded and still slow on cold sweeps.** Equivalence holds up to length 8 (`SPEC_TIMEOUT_MS = 25_000`), and 25/85 mutants in `bytebuf_join` and `histo_bytes` still time out (`unknown`); two-speed concrete differential fuzzing ahead of CBMC is planned before high-throughput RLVR grading.
- **No cryptographic signatures or proof certificates yet.** `datum.lock` is SHA-256 hashed, not signed; `proven` rests on CBMC 6.11 + CaDiCaL without independent proof replay.
- **Host / repo-local couplings (M0 G0 vs G1–M1):** G0 ([PR #11](https://github.com/Hedronite/carat/pull/11)) parameterizes `extractor/Makefile` (Darwin `.dylib` / Linux `.so`, `LLVM_CONFIG`/`CXX`), `judge/` CLI/env (`CARAT_*`, `--root`, `-I`, `--ledger`, `--lockfile`, `prove --file`), and removes hardcoded analysis paths from `facts.rs` (unwrapped macOS defaults still point at Homebrew LLVM 23). Still open: `judge/src/program.rs` `default_files()` and `c-tops.yaml` Apple/Homebrew hygiene pins (**G1**); `owner_of` first-segment-only stems (**M1**); stale `tools/carat.ts` strings in `CASE.md`, `docs/CARAT.md`, and `experiments/` (not G0-owned).

## Architecture

Carat implements the §17 five-language architecture (`docs/CARAT.md`) with JSON Schema file seams:

```text
         Clang 23 AST plugin + PPCallbacks + LLVM pass (C++)
  .c/.h ───────────────────────────────────────────────────▶ carat.facts/1 (JSON)
                                                                   │
                                                                   ▼
                                                   Judge & driver gen (Rust: ./build/carat)
                                                         │               │
                                    carat.diagnostic/1 ◀─┘               └─▶ CBMC drivers (C)
                                                         │               │
                                                         ▼               ▼
                                             C-TOPS orchestrator (Bun) ◀─── CBMC --json-ui / caches
                                                         │
                                          zig cc parity builds (Linux, wasm32-wasi)

                      Lean 4 meta-proofs ── prove ──▶ rule soundness over realistic C models
```

| Language | Owns | Never does |
|---|---|---|
| **C++** | Single-pass Clang 23 extractor (`extractor/carat_extract.cpp`) emitting `carat.facts/1` | Judge rules or hold policy |
| **Rust** | All semantic rules, datum hashing, CFG checks, driver generation (`judge/`, `carat` v0.2.0 binary) | Parse C or schedule external tools |
| **TypeScript (Bun)** | C-TOPS gate orchestration (`tools/ctops.ts`), caches, worker pools, reports, test suites | Read C/IR/AST or decide a rule |
| **Zig** | `zig cc` cross-target parity builds for Linux (`aarch64-linux-musl`) and `wasm32-wasi` | Static analysis |
| **Lean 4** | Meta-proofs of rule soundness (`proofs/Proofs/*.lean`, 4 theorems + `NOT-MODELED.md`) | Verify individual C programs |

### Milestones

**Completed (on `main` @ `919a5b3`):**
- **A1 (Facts) — DONE:** `carat.facts/1` JSON Schema, Clang 23 C++ extractor, facts-only judge, `cbmc --json-ui`.
- **A2 (Cross-target parity) — DONE:** `zig cc` `aarch64-linux-musl` (Docker) + `wasm32-wasi` (`wasmtime`) parity legs in `tools/ctops.ts`.
- **A3.1 & A3.2 (Lean 4 meta-proofs) — DONE:** All four theorems (`DatumComposition`, `MeasureUpperBounds`, `SubsetNonForgery`, `LawMutationHonesty`) verified with 0 `sorry` / 0 custom axioms + `NOT-MODELED.md` + `lean` gate layer.
- **A4 (Rust judge cutover) — DONE:** Native Rust `carat` v0.2.0 binary (`6.5 ms` median check) replaced and deleted `tools/carat.ts`.

**Next — Nix-ification & Co-Evolution with [Hedronite/pyra](https://github.com/Hedronite/pyra):**
- **M0 (Nix-ify & External CLI):** **G0 done on PR #11** (extractor + judge parameterization, `Cargo.lock`). **G1–G2:** `flake.nix`, `lib.buildDatum`, sandbox C-TOPS/`CARAT_BIN`, `ubuntu-latest` CI; retire remaining `tools/carat.ts` mentions in docs and experiments.
- **M1 (Multi-Segment Ownership & Atomic Cost Split):** Teach `owner_of` longest-matching module stems on module boundaries (`stem` / `stem_`); split integer `atomic=N` cost + memory-order facts from blocking `sync=N` alongside existing `shared` / `atomic` concurrency tiers; prove a generic SPSC ring in `examples/`.
- **M1.5 (`carat-ffi` / Safe Rust Emission):** Emit proof-carrying safe Rust bindings + compile-time `datum.lock` hash assertions directly from `carat.facts/1`.
- **M4 (Two-Speed Law Mutation & RLVR Grader):** Concrete differential fuzz pass ahead of CBMC + daemonized `wasm32`/sandbox grading endpoint emitting `carat.diagnostic/1`.
- **B1 & B2 (Empirical validation):** Five blind forgery rounds against the Rust judge/extractor, and porting a real 2–5 KLOC C library under `< 10%` annotation overhead and `< 1` false positive per KLOC.

## Future vision

Once the facts seam (A1) and Rust judge (A4) are in place, Carat's architecture unlocks a set of capabilities that are hard to get anywhere else in the C ecosystem:

- **Two-speed law mutation ("falsify in 10 ms, certify in seconds").** Insert a fast concrete differential fuzz pass between claims checking and CBMC equivalence, with shrinkable buffer capacities (`-DCARAT_SPEC_SMALL_CAP`) and trap-equivalence checks. Obvious spec gaps fail in milliseconds with concrete witnesses; CBMC runs only on survivors, pushing cold spec runs under a minute and spec coverage past 95%.
- **Zero-cost local view invalidation (`CARAT_VIEW_OF`) + generational handles.** Intraprocedural dataflow over `carat.facts/1` catches stale `str8` views, self-aliasing calls (`bytebuf_append(&b, bytebuf_view(&b))`), and stack-escaping views at compile time with zero runtime overhead; generational handles (`{ index, gen }`) cover cross-file and stored references.
- **Linear must-close typestate (`CARAT_OPENS` / `CARAT_CLOSES`).** Enforce C's single-exit `goto cleanup` discipline mechanically so every `carat_scope_open`, `bytebuf`, or lock is guaranteed closed or moved on every return path.
- **Deterministic Simulation Testing (`CARAT_SIM` modus).** Because Carat already bans ambient authority, swapping `carat_cap.c` and `carat_task.c` for a seed-driven simulation runtime gives every Carat service reproducible virtual time, deterministic task scheduling, forced partial I/O, and deterministic OOM injection (`BYTEBUF_NO_MEMORY` coverage) for free.
- **Generalized sealed labels (`CARAT_SEALED` / `CARAT_EXITS`) and static stack byte budgets (`CARAT_STACK_MAX`).** Extend the transitive privacy engine to arbitrary taint labels (`secret`, `pii`) without C generics, and sum LLVM frame sizes across acyclic call graphs to prove hard byte-level stack ceilings.
- **Proof-carrying C ABI (`carat-ffi`).** Bundle `{ name.h, carat.facts/1, signed datum.lock, evidence/ledger.json }` so Rust and Hedron callers can verify at compile time that an `extern "C"` dependency is hash-pinned, `CARAT_TOTAL`, `alloc=0`, and capability-clean—plus optional cvc5/Alethe/Carcara proof certificates and verified guard elision for proven hot paths.

## Documentation

| Document | Contents |
|---|---|
| [`docs/CARAT.md`](docs/CARAT.md) | Full v0.0.1 specification: rules, dialect, cost model, prover, law mutation, §17 architecture, rule codes |
| [`poire/C-POIRE.md`](poire/C-POIRE.md) | C-POIRE 0.3 condition catalog and gated C23 cures |
| [`tops/C-TOPS.md`](tops/C-TOPS.md) | C-TOPS 0.2 gate protocol, layer dependencies, CRAP, mutation, and law mutation |
| [`docs/REFERENCE.md`](docs/REFERENCE.md) | Compact agent-facing dialect reference (15.1 KB with headers) |
| [`CASE.md`](CASE.md) | Original counter-brief and cross-examination (historical; superseded by `docs/CARAT.md`) |

## Repository layout

```text
include/      dialect header (carat.h), capabilities (carat_cap.h), structured tasks (carat_task.h)
src/          trusted C runtime (102 non-blank lines)
extractor/    Clang 23 C++ AST/PPCallbacks/LLVM IR extractor plugin (carat.facts/1)
judge/        native Rust `carat` v0.2.0 judge & CBMC driver generator
proofs/       Lean 4 (v4.36.0) meta-proofs (4 theorems) + NOT-MODELED.md
schemas/      carat.facts/1 JSON Schema
examples/     gated modules: ratelimit, port, str8, arena, bytebuf, histo, gate, main
tools/        ctops.ts (C-TOPS gate runner)
tests/        unit tests per module, neg.test.ts, facts_oracle.test.ts, golden snapshots
neg/          negative fixtures: false promises, C-POIRE traps, subset escapes, forgery rounds 1–3, cost attacks
tops/         laws.yaml, class profiles, C-TOPS protocol mirror
poire/        C-POIRE catalog mirror
evidence/     proof ledger (ledger.json) and law-mutation verdict cache (spec.json)
cold/         cold-start agent benchmark suite and results
experiments/  datum, mutant, latency, and gate-teeth experiments
web/          wasm32 pure and web handler targets
```

## Contributing

A change is ready when `bun test` and `make gate` pass. Every new inspector rule should land with both a negative fixture in `neg/` that triggers it and a control case that passes clean. New behavioral laws belong in the module's header next to the function they constrain.

Security and soundness reviews are especially welcome—see §20 of [`docs/CARAT.md`](docs/CARAT.md) for the highest-value attack surfaces.
