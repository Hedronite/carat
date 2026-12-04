---
title: "Carat"
subtitle: "Datum Habitus as a dialect of C23: conventions, an inspector, and a gate"
name: Carat
type: foundry-doc
status: active
version: 0.2.0
supersedes: "Calx counter-brief (CASE.md, 2026-11-30); Calx was the codename"
domain: foundry
created: "2026-12-01"
updated: "2026-12-03"
architecture: "§17 implemented on main (919a5b3): A1/A2/A3.1/A3.2/A4 landed (Clang 23 C++ extractor, Rust carat v0.2.0 judge, Lean 4 v4.36.0 meta-proofs, Zig Linux/WASI parity)"
owner: "Evan Pincham"
author: "Claude Code (Opus 5.5, Halo copilot, castle), at Evan's direction"
reviewers: ["Gemini (cross-review, by Evan's arrangement)"]
acceptance: human
repository: "https://github.com/VirtualMachinist/carat"
companions:
  - "[[foundry/Carat/C-POIRE-v0.3.0]]"
  - "[[foundry/Carat/C-TOPS-v0.2.0]]"
cross_refs:
  - "[[foundry/hedron-lang/hedron-sketch-v0.0.8]]"
  - "[[foundry/datum-habitus/datum-habitus-v3.0.0]]"
  - "[[foundry/datum-habitus/POIRE-TOPS]]"
tags: [carat, c, c23, dialect, datum-habitus, inspector, cbmc, c-poire, c-tops]
---

> **Note (2026-12-03):** Dialect specification mirrors `foundry/Carat/Carat-v0.0.1.md`; §0, §17, and §18 below are updated to reflect the post-A4 implementation on `main` (`919a5b3`, `judge/` `carat` v0.2.0). `[[wikilinks]]` point at Atrium vault notes.

# Carat (v0.2.0 implementation / 0.0.1 dialect spec)

Carat is C23 with one header of annotations, a strict build, a set of conventions, and an inspector that measures every module's code against the promises in its header. A Carat file is still C: under any compiler other than clang the annotations vanish and the file compiles unchanged. What Carat adds is a reader for promises C already has a place for.

Three parts make one tree:

1. **Carat**, the dialect, Clang 23 C++ extractor, and native Rust judge (`include/carat.h`, `extractor/`, `judge/`). This document.
2. **C-POIRE 0.3**, the condition catalog: every way C goes wrong that Carat names, each bound to the detector that finds it.
3. **C-TOPS 0.2**, the gate: 13 active layers (plus disabled Tier 2 `fuzz`) and thirty-nine laws that turn the catalog into a pass or a refusal.

*Carat* comes from the Greek *keration*, the carob seed merchants weighed gems against: a standard measure everyone already carried. A language of declared measures can weigh with seeds that already exist. The caret (`^`) under an offending token is the second reading.

---

## 0. Status, in one table

Carat runs on `main` (`919a5b3`) with the §17 five-language architecture implemented (A1, A2, A3.1, A3.2, and A4 merged). §16 lists open post-A4 items alongside the M0–M4 Nix-ification and Pyra co-evolution track.

| Area | State on `main` (`919a5b3`, v0.2.0) |
|---|---|
| Dialect header, capabilities, structured tasks | Built. 117 + 22 + 51 non-blank lines of header, 102 of trusted runtime |
| C++ Clang 23 extractor (`extractor/`) | Built (A1). Single-pass AST + `PPCallbacks` + LLVM IR plugin emitting `carat.facts/1` |
| Native Rust judge (`judge/`, `carat` v0.2.0) | Built (A4). 38 rule codes, `6.5 ms` median `check`; `tools/carat.ts` deleted (`d54017c`) |
| Prover: laws, invariants, totality, via CBMC | Built. `./build/carat prove` (`cbmc --json-ui`), grades and ledger |
| Law mutation (spec gaps) | Built. `./build/carat spec` (G5 cold `spec`: 151.7 s; two-speed differential fuzzing planned) |
| Lean 4 meta-proofs (`proofs/`) | Built (A3.1/A3.2). 4 theorems on `lean4:v4.36.0` (0 `sorry`, 0 axioms) + `NOT-MODELED.md` |
| Datum hashing, lock and diff | Built. Hashed, **not signed** (§10.6) |
| C-TOPS gate (`tools/ctops.ts`) | Built. 13 active layers green outside Nix sandbox (incl. `lean` + Zig Linux/WASI parity); `fuzz` disabled |
| Memory safety | Partial by design. §12 says exactly which parts |
| Portability & Nix packaging | Zig `aarch64-linux-musl` + `wasm32-wasi` parity built (A2); host extractor/paths still macOS Homebrew LLVM 23 until M0 Nix-ification |

---

## 1. The four rules

Carat inherits two rules from the Hedron sketch and adds two of its own.

**The Datum Rule.** Promises live in the header. A module is `name.h`, its **datum**, and `name.c`, its **habit**. The datum holds types, signatures, measures, laws, invariants and evidence floors. The habit holds bodies. A caller is checked against the callee's datum alone; it never reads the callee's habit.

**The Modus Rule.** Every power has a declared measure, and the inspector reports declared against measured for each one. Allocation, copying, dispatch, synchronisation, traps, authority, concurrency and stack all have a ceiling in the datum and a measured value from the code. A measure absent from the datum takes a stated default.

**The Subset Rule.** Inside a habit's function bodies, only constructs Carat models are allowed. Anything else is refused by default. An escape hatch the checker does not know is a feature request, never a silent hole.

**The Evidence Rule.** A promise is graded by what checked it: `refuted`, `assumed`, `checked` or `proven`. A datum may set a floor per kind of promise, and the build fails below it. A proof goes stale the moment the datum or the habit it was made against changes. A set of promises is itself tested: the code is mutated, and a mutant that changes behaviour while every promise still holds shows a promise nobody wrote.

---

## 2. Modules

### 2.1 Files and names

- A module `name` is `name.h` and `name.c`. Example modules live in `examples/`; the dialect and its runtime live in `include/` and `src/`.
- Every public identifier starts with `name_`. Enum constants are `NAME_…`. The runtime's prefix is `carat_`.
- Every function the datum does not declare is `static`. A public function without the prefix is `CARAT-NAME-001`.
- `main` lives in `examples/main.c`. It is the only grant point (§5).

### 2.2 Datums

A datum starts with an include guard and includes `carat.h`. Three header rules hold for every datum outside `include/`:

| Rule | Code | Why |
|---|---|---|
| An include guard (or `#pragma once`) | `CARAT-HDR-001` | A second inclusion must not redefine the surface |
| No `#if`, `#ifdef`, `#elif` apart from the guard | `CARAT-HDR-003` | A datum must mean one thing under every flag; its hash is its identity |
| A function-like macro expands only to a call (optionally cast) or a compound literal | `CARAT-HDR-004` | Sugar over the datum is fine; control flow, statements, assignment, `#` and `##` belong in the habit |

The `HDR-004` rule keeps `STR8("lit")`, which needs `sizeof` on a literal and cannot be a function, and `ARENA_PUSH_ARRAY(a, T, n)`, which carries a type and C has no generics. It refuses `#define BUMP(x) ((x)++)`, `#define NAME(x) lookup(#x)` and `#define SUM(a, b) ((a) + (b))`, the last because a `static inline` function says the same thing with types.

**Known exception.** `include/carat_task.h` varies its struct layout under `CARAT_PURE` (the wasm build has no pthreads). The runtime headers are exempt from the header rules, and this is the one place where a datum's layout depends on a flag. §16 carries it.

### 2.3 Privacy

A struct field whose name starts with `_` is private to the module that owns the type. Ownership is by prefix: `ratelimit_bucket` belongs to `ratelimit`. Any other module reading or writing such a field is `CARAT-PRIV-001`. Building another module's private value by initialiser, casting to or from a pointer to it, erasing a pointer to it into `void *` (or recovering it from one), and overlaying it in a union are `PRIV-002` to `PRIV-005`. A habit that declares its own prototype of another module's function is `CARAT-LINK-002`, because C links by name and a second prototype forges the call.

### 2.4 Generators

A datum may declare one generator:

```c
static inline void arena_generate(arena *a, uint8_t *storage, size_t cap, size_t size,
                                  size_t align) CARAT_GENERATOR {
  arena_init(a, storage, cap);
  (void)arena_alloc(a, size, align);
}
```

A generator builds a value of the module's type through its public API, from arbitrary inputs. The prover uses it to produce states (§10.2), so proofs range over states a program can reach and never over garbage that merely satisfies an invariant. **A type that owns heap memory needs a generator.** Without one, law mutation cannot build two independent copies of a state and reports the module's verdicts as undecided (§11).

---

## 3. The dialect header

Every macro in `carat.h` is a clang `annotate` attribute or a static assertion. The checker reads attributes from clang's IR (`@llvm.global.annotations`) and from its AST.

### 3.1 Measures

| Annotation | Grammar of the argument | Meaning | Default when absent |
|---|---|---|---|
| `CARAT_COST(spec)` | `kind=n{,kind=n}`, kind in `copy alloc rc guard dispatch sync` | Ceiling on each cost reachable from the function | unbounded |
| `CARAT_USES(caps)` | `cap{,cap}`, cap in `out clock fs net env proc entropy` | Capabilities the function may reach | none (`uses []`) |
| `CARAT_CONCURRENCY(tier)` | one of `sequential parallel tasks shared atomic` | Concurrency ceiling, ordered as written | `tasks`; `sequential` for observers |
| `CARAT_TOTAL` | none | The function never traps on any input | may trap |
| `CARAT_STACK_BOUNDED` | none | No recursion and no indirect call is reachable | none |

### 3.2 Promises

| Annotation | Where | Meaning |
|---|---|---|
| `CARAT_OBSERVER` | a public function | Reads state, changes nothing; law mutation compares states through observers (§11) |
| `CARAT_LAW("accepted" \| "proposed")` | `static inline bool law_*(…)` in the datum | A predicate that must hold for every input the prover can build |
| `CARAT_INVARIANT` | `static inline bool name_invariant(const T *)` | Established by every constructor, preserved by every mutator |
| `CARAT_GENERATOR` | `static inline void name_generate(T *out, …)` | Builds a reachable state through the public API |
| `CARAT_EVIDENCE_FLOOR(spec)` | once per datum | `kind=grade{,kind=grade}`, kind in `law invariant total`, grade in `assumed checked proven` |

### 3.3 Boundaries and labels

| Annotation | Meaning |
|---|---|
| `CARAT_CAPABILITY(name)` | A trusted function that performs an effect named `name`; `grant` marks a constructor of a capability |
| `CARAT_LIB(tier)` | A trusted runtime function; the checker judges callers by its datum and never reads its body |
| `CARAT_PARSER` | The one exit from the Untrusted label; must also be `CARAT_TOTAL` |
| `carat_untrusted_bytes` | Bytes from outside the program; fields readable only inside a parser |

### 3.4 Time and arithmetic

`carat_instant` is `{ uint64_t sec; uint32_t nsec; }`, the shape of `struct timespec`. A single `uint64_t` of nanoseconds needs a 64-bit division for whole seconds, and that one division took CBMC, Bitwuzla and Z3 past ten minutes on one law; the two-field shape proves the same law in 0.24 s (§14, E2). `carat_since` saturates at zero, `carat_add_secs` and `carat_add_ns` are checked.

Wrapping and saturation are spelled: `carat_wrap_add_u64`, `carat_wrap_mul_u64`, `carat_sat_add_u32`, `carat_sat_mul_u32`, `carat_min_u32`. Every other integer operation traps (§7).

---

## 4. The cost model

### 4.1 What is counted

The inspector compiles each habit to LLVM IR at `-O0` with the trap flags on, then walks the call graph.

| Kind | Counted from | Note |
|---|---|---|
| `alloc` | calls to `malloc calloc realloc reallocf aligned_alloc posix_memalign strdup strndup` | Starting a thread allocates its stack, so `carat_scope_spawn` and `carat_par_for` are not `alloc=0` |
| `copy` | `llvm.memcpy` and `llvm.memmove` with a length that is not a constant | Fixed-size copies are free |
| `dispatch` | indirect calls | Also makes the stack unbounded |
| `sync` | atomic instructions, fences, mutex and condition-variable calls | Fork-join counts none (Hedron §8.1) |
| `guard` | trap sites (`llvm.ubsantrap`, `llvm.trap`) and calls to `abort`, `exit`, `__assert_*` | A `CARAT_TOTAL` function's guards are proven unreachable, so its datum reports `guard=0` |
| `rc` | never | C has no hidden reference counting; kept for parity with Hedron's cost kinds |

### 4.2 Modularity

A call to a function in another module, or to a boundary (`CARAT_LIB`, `CARAT_CAPABILITY`), is charged with the callee's **datum**, never its measured body. A callee with no ceiling for a kind charges `unbounded` for that kind. Capability functions charge zero. This is the Datum Rule applied to costs: changing a habit can never break a caller.

A function named as a value (a callback handed to `carat_par_for`, a stored pointer) counts as called. Forgery round 2 found that callbacks escaped their caller's measure; the rule closes it.

### 4.3 The libc types table

Every libc function a habit may call has an entry: its cost, its sink if it reaches the OS, its tier, or a ban. A call to a function with no entry and no Carat datum is `CARAT-FFI-001`, and every cost of the caller becomes unbounded. macOS rewrites `memset` to `__memset_chk` and friends, so the table carries the fortified names too.

### 4.4 The report

`carat bounds <fn>` prints declared against measured on every axis, then a derivation listing that traces each counted cost to a call site:

```text
$ bun tools/carat.ts bounds ratelimit_take
axis          declared                           measured
authority     uses []                            uses []
cost          alloc 0, copy 0, dispatch 0, sync 0 copy 0, alloc 0, rc 0, guard 8, dispatch 0, sync 0
concurrency   sequential                         sequential
traps         total                              8 guard site(s); total is graded by prove
stack         bounded                            bounded
evidence      law=proven,invariant=proven,total=proven 13/13 claims proven in ratelimit
```

A measured value above its ceiling is `CARAT-COST-001`, with a patch that says which ceiling to raise and that raising it is a weakening. A ceiling above the measured value is a note (`CARAT-SLACK-001`), with the tighter value.

---

## 5. Authority

Carat has no ambient authority. libc functions that reach the OS (file, console, network, environment, process, clock, entropy) are sinks; a sink reachable from a module is `CARAT-AUTH-001`.

Effects go through capabilities, which are values passed as parameters:

```c
carat_instant carat_clock_now(carat_cap_clock c) CARAT_CAPABILITY("clock");
void carat_out_write(carat_cap_out o, const char *s, size_t n) CARAT_CAPABILITY("out");
void carat_out_u64(carat_cap_out o, const char *label, uint64_t v) CARAT_CAPABILITY("out");
```

A public function's reachable capabilities must fit its `CARAT_USES` ceiling (`CARAT-AUTH-002`). Only `main` may call `carat_grant_clock()` or `carat_grant_out()` (`CARAT-AUTH-003`). A capability is a struct with a private field, so forging one by initialiser, cast, `void *` or union is caught by the privacy rules, and any construct outside the subset is refused (§9).

---

## 6. Concurrency

Tiers are ordered `sequential < parallel < tasks < shared < atomic`. The inspector measures the highest tier reachable and compares it to the ceiling (`CARAT-CONC-001`).

| Tier | Reached by |
|---|---|
| `parallel` | `carat_par_for(n, fn, ctx)`: fork-join over disjoint indices; each `i` writes only its own slot |
| `tasks` | `carat_scope_open/spawn/close`: no child outlives its scope; a limit makes `spawn` wait when full |
| `shared` | mutex and condition-variable calls |
| `atomic` | atomic instructions and fences |

A raw thread (`pthread_create`, `thrd_create`, `fork`) is `CARAT-CONC-002`: a thread with no owner and no end. `volatile` on a variable is `CARAT-CONC-003`, because `volatile` neither orders nor makes atomic. A tier ceiling says which primitives are reachable. It does not prove the program free of data races; ThreadSanitizer in the gate tests for them (§12).

---

## 7. Traps and totality

The build is part of the dialect. Every Carat build passes:

```text
-std=c23 -Wall -Wextra -Wpedantic -Werror -Wshadow -Wconversion -Wdouble-promotion -Wformat=2
-Wundef -Wstrict-prototypes -Wmissing-prototypes -Wswitch-enum -Wvla
-fsanitize=signed-integer-overflow,unsigned-integer-overflow,shift,integer-divide-by-zero,bounds,
           implicit-integer-truncation,pointer-overflow -fsanitize-trap=all
```

Signed and unsigned overflow, bad shifts, division by zero, implicit narrowing, out-of-bounds indexing into a fixed array and pointer overflow all trap. Each trap site is a `guard`. A function marked `CARAT_TOTAL` promises none of its guards is reachable; `carat prove` grades the promise (§10). A parser must be total (`CARAT-PARSE-001`). `CARAT_STACK_BOUNDED` forbids reachable recursion and indirect calls (`CARAT-STACK-001`). Stack allocation of run-time size (a VLA, `alloca`) is `CARAT-BAN-002`.

---

## 8. Labels

`carat_untrusted_bytes` marks bytes that came from outside. Its fields `_bytes` and `_len` may be read only inside a function declared `CARAT_PARSER CARAT_TOTAL` (`CARAT-LABEL-001`). A parser returns a closed error enum and writes the plain value through an out-pointer. Carat has one label. Hedron's generic labels (`Untrusted<T>`, `Secret<T>`) need a type system C lacks; §15 counts the cost.

---

## 9. The subset

The Subset Rule replaced a denylist in 0.0.1. Before it, anti-forgery was a list of forms to reject, and two attack rounds got 0 of 6, then 0 of 3, past the list before each patch. A list of forms to accept ends that treadmill.

### 9.1 What a function body may contain

Inside the body of any function in a project file outside `include/`, every AST node kind must be on the allowlist (`CARAT-ALLOW-001`):

- **Statements:** compound, declaration, `if`, `for`, `while`, `do`, `switch`, `case`, `default`, `break`, `continue`, `return`, `goto`, labels, the empty statement, attributed statements (`[[fallthrough]]`).
- **Declarations:** variables, parameters, local records, fields, enums, typedefs, `static_assert`.
- **Expressions:** names, integer, character, floating and string literals, `true`/`false`, `nullptr`, parentheses, unary and binary operators, compound assignment, `?:`, calls, member access, subscripts, casts (subject to §9.2), compound literals, initialiser lists, `sizeof`/`alignof`, `offsetof`, `__func__`, C11 atomics.

Refused by default, each with a reason:

| Construct | Why it is outside |
|---|---|
| inline `asm` | Opaque to every reader: cost, authority, privacy |
| statement expressions `({ … })` | A GNU block inside an expression; hides control flow |
| `_Generic` | Type-directed selection the checker does not model |
| computed `goto *p`, `&&label` | Control flow by address |
| `__builtin_bit_cast`, `va_arg`, blocks, vector extensions, GNU `?:` | Reinterpretation and extensions with no Carat meaning |

### 9.2 Casts

Every cast, implicit or written, must be of an allowed kind (`CARAT-ALLOW-002`).

| Cast | Implicit | Written |
|---|---|---|
| integer to integer, float conversions, to `bool`, `(void)x`, adding `const` | allowed | allowed |
| array or function to pointer, `nullptr` to pointer | allowed | allowed |
| `void *` to `T *` or `T *` to `void *` | allowed (C converts silently) | allowed |
| `T *` to a byte pointer (`uint8_t *`, `char *`, `unsigned char *`) | refused | allowed: a byte view for `memcpy` or hashing |
| `T *` to an unrelated `U *` | refused | refused, and `CARAT-ALIAS-001` |
| pointer to integer, integer to pointer | refused | refused: carry an index or an offset instead |

The `void *` door stays open because `malloc` returns one and the runtime's job pointers are one. The privacy rules (§2.3) close it for private types: a `void *` that becomes a pointer to another module's private type is `CARAT-PRIV-004`.

### 9.3 Exemptions

Functions marked `CARAT_LIB` or `CARAT_CAPABILITY` are boundaries: reviewed by hand, judged by their datums, exempt from the subset. Dialect headers in `include/` are exempt. A foreign C library wrapped for Carat goes behind such a boundary.

### 9.4 What the subset does not close

The allowlist bounds the forms. It does not prove that the allowed forms cannot forge. A sequence of allowed operations might still build a private value: for example, a byte view written through `memcpy` into a struct that holds a capability. The privacy rules catch the direct paths, `memcpy` into a foreign private type included (`PRIV-004` fires on the implicit `void *` conversion). Whether the remaining set closes is the question §16's blind forgery rounds exist to answer; §17.5 adds a proof over a model.

---

## 10. Promises and evidence

### 10.1 Claims

`carat prove` finds three kinds of claim in each datum:

- **law**: every `static inline bool law_*(…) CARAT_LAW(…)`. The prover generates its arguments and asserts its result.
- **invariant**: two claims per `CARAT_INVARIANT`. *Establish*: every constructor (`*_new`, `*_init`) leaves a fresh value satisfying it. *Preserve*: every other public function taking a mutable pointer to the type keeps it.
- **total**: every public function marked `CARAT_TOTAL`. The prover calls it and checks that no guard fires.

### 10.2 Drivers

For each claim the prover writes a C driver for CBMC 6.11. Arguments come from their types:

| Parameter | Generated as |
|---|---|
| the module's own type | the module's generator, from arbitrary inputs; without a generator, an arbitrary value with the invariant assumed |
| `(uint8_t *p, size_t n)` | real memory of `n` bytes, `n` arbitrary up to 1 TiB |
| a slice type (`str8`) or `carat_untrusted_bytes` | the same, wrapped |
| `carat_instant` | arbitrary, with `nsec < 10⁹` assumed |
| `T name[N]` | an arbitrary array |
| anything else | an arbitrary value |

CBMC runs with bounds, pointer, signed and unsigned overflow, shift, division and conversion checks, `--unwind 300 --unwinding-assertions`, 16 object bits, C23. Objects are capped at 1 TiB because 16 object bits cannot address offsets in larger ones.

**The vacuity probe.** Every driver ends with `__CPROVER_assert(0, "carat_reach")`, which must fail. If it passes, the driver's end is unreachable: its assumptions contradict each other and every other property held vacuously. The claim then grades `assumed`, never `proven`. A driver with nothing to check (an invariant with no constructor) also grades `assumed`.

### 10.3 Grades

| Grade | Meaning |
|---|---|
| `proven` | CBMC found no counterexample with every loop fully unwound, and the probe was reached |
| `checked` | The full proof failed only on unwinding, or ran past 300 s; a rerun with every length at most 64 (loops unrolled at most 70 times), or failing that at most 16 (loops at most 20), found no counterexample. The ledger's route names the bound |
| `assumed` | Not checked: no ledger entry, a stale entry, a vacuous driver, a tool error, or a timeout at every bound |
| `refuted` | A counterexample exists; the ledger records the failing property |

Order: `refuted < assumed < checked < proven`. "Proven" means "CBMC 6.11 found no counterexample". CBMC emits no certificate, so the grade rests on CBMC, its SAT solver and its C front end (§13).

### 10.4 The ledger and staleness

`evidence/ledger.json` records each claim's grade, route, time, failures, and two hashes:

- **datum hash**: each top-level item of the header is taken from clang's *text* AST dump (the JSON dump drops `annotate` strings, which would let a raised ceiling pass unnoticed), with addresses, source locations and use markers stripped, then hashed. Layout and comments never change it; a changed ceiling, law or type does.
- **habit hash**: the habit's preprocessed tokens, whitespace collapsed. Reformatting never stales a proof; a changed token, macro or included header does.

A ledger entry whose hashes differ from the current files grades `assumed`.

### 10.5 Floors

`CARAT_EVIDENCE_FLOOR("law=proven,invariant=proven,total=proven")` in a datum makes the build fail (`CARAT-EVID-001`) when any claim of that kind grades below its floor, stale proofs included. The patch names the command that re-proves the module.

### 10.6 Datum lock and diff

`carat datum lock` writes `datum.lock`: the per-item hashes of every datum. `carat datum diff` lists items added, removed or changed since. A changed item is a change to a promise and needs a human's acceptance.

**Correction.** The 2026-11-30 brief said the lock was "signed with `ssh-keygen -Y`". No code signs it. In 0.0.1 the lock is hashed, not signed. Signing with a fleet key is §16 work.

---

## 11. Law mutation

A proof shows a promise holds. It cannot show the promise says enough. The gate-teeth experiment made the point: an arena that refused 3-byte blocks passed every layer, because no law said a block that fits must be granted. Law mutation finds such missing promises by machine.

### 11.1 The question

For each mutant of a habit (one operator changed, from the mutation layer's set), `carat spec` asks two questions in order:

1. **Does a claim notice?** Every law, invariant claim, and `total` claim of a function that can reach the mutated line is re-run against the mutant. Any failure (a law false, an invariant broken, a guard now reachable, a loop that no longer ends) means a claim caught it. Verdict: `caught`.
2. **If none does, does behaviour change?** For each public function that can reach the mutated line, CBMC runs the original and the mutant side by side on the same inputs and asserts the results are equal. A counterexample means the mutant changes behaviour while every promise still holds. Verdict: `gap`, a promise nobody wrote. No counterexample: `equivalent`.

### 11.2 Two worlds

The two runs must not share memory, or one run's writes become the other's input. Every input is therefore built twice from the same arbitrary values:

- buffers are fixed arrays of `SPEC_BOUND` (8) bytes, copied byte for byte into the second world, with the length handed to the function arbitrary up to 8;
- the module's own state is built twice by its generator, whose buffers are themselves duplicated;
- out-parameters are separate copies;
- read-only slices are shared.

Fixed-size buffers keep CBMC's `memcpy` and `memcmp` concrete; with symbolic lengths CBMC unrolls them to the 300-iteration limit and the check times out. For the same reason every check runs twice at most: first with loops unrolled 12 times (enough for any loop driven by a length up to 8), and again at 300 only when the short run failed on nothing but its unwinding assertions. A property that fails in the short run is a real execution, because paths past the bound are cut, not continued.

### 11.3 What "equal" means

Equality is what the datum can see:

- the return value: scalars by value, slices by length and content, pointers by null-ness and offset within their object, structs field by field (never padding bytes);
- the state: through the module's **observers** (`CARAT_OBSERVER` functions taking `const T *`), so a private field no observer reveals (a buffer's capacity) never counts as a difference; without observers, field by field;
- every mutable buffer and out-parameter, byte for byte.

### 11.4 Reach

The mutated line's function is found from clang's AST. A public function is checked only if it reaches that function through calls **or through a function named as a value**. The first 0.0.1 run ignored callbacks and reported eight mutants in `histo`'s `count_chunk` as `equivalent` because "no public function reaches it"; `histo_bytes` reaches it through `carat_par_for`. Fixed the same day, the same bug class forgery round 2 found in the cost model.

### 11.5 Undecided

A verdict is `unknown` when CBMC times out (60 s per check), when a function calls code with no body available, when a heap-owning type has no generator, or when a `(T *, size_t)` parameter pair has an element type other than a slice. An `unknown` never passes as `equivalent` and never fails the gate. The report counts it.

### 11.6 What it checks for the mutation layer

A mutation acknowledgement whose reason says "equivalent" is a claim CBMC can test. The spec layer fails the gate if it finds a witness that such an acknowledged mutant is not equivalent, and it counts the acknowledgements it confirms.

### 11.7 Bounds and cost

`equivalent` means equal for lengths up to 8 and arrays of up to 3 slices. `gap` is always a concrete counterexample. Verdicts are cached in `evidence/spec.json` against a hash of the checker, every datum, and the module's habit, so an unchanged module is not re-checked. A cold run over the example modules (85 mutants in modules with claims) takes about 12 minutes with 8 parallel workers on castle. A warm run reuses every verdict: the spec layer then takes 41 ms and the whole gate 45 s.

---

## 12. Memory safety: enforced, encouraged, not covered

Carat does not make C memory-safe. It narrows the ways memory goes wrong and puts a reader on each.

1. **Enforced by the build.** Integer overflow, wrap, shift and narrowing trap. Indexing a fixed array out of bounds traps. Pointer arithmetic that overflows traps.
2. **Enforced by proof**, for every `CARAT_TOTAL` function: no out-of-bounds access, no invalid pointer, no overflow, over every state the module's generator can reach.
3. **Enforced by the gate.** The clang static analyzer (leaks, double free, use after free and null dereference within one file) must report zero. Every test and every mutant runs under AddressSanitizer and UBSan.
4. **Enforced by the subset.** No pointer-to-integer casts, no reinterpretation of one struct as another, no inline assembly.
5. **Encouraged by convention.** Memory lives in owners (an arena, a `bytebuf`). Views are `str8` slices passed by value. Allocation sizes go through `ckd_add` and `ckd_mul`. Cleanup has a single exit. These are the shapes the prover and the analyzer handle well.
6. **Not covered.** Use after free across files and through stored pointers. A `str8` view into a `bytebuf` goes stale when the buffer grows, and nothing in Carat 0.0.1 stops a caller from keeping it. Closing this needs either ownership typing, which is borrow checking under another name, or generational handles with a run-time check on each use. §16 designs the second.

---

## 13. The trusted base

Carat trusts:

- **its own runtime:** `src/carat_cap.c` and `src/carat_task.c`, 102 non-blank lines, plus the libc types table in the checker;
- **clang 21** for the build, the IR, the AST and the sanitizers;
- **CBMC 6.11** and its SAT solver for every `proven`, `checked` and `gap`;
- **libc and pthreads** under the runtime;
- **Bun 1.4** running the inspector and the gate.

Hedron plans a small kernel with certificate replay. Carat has no certificates. Replacing CBMC's solver with one that emits checkable proofs (cvc5 to Alethe, checked by Carcara) would certify the solver's answer. It would not certify CBMC's translation of C into a formula, which stays trusted; §16 says so.

Under the architecture of §17 the base changes shape: the C++ extractor and clang take over reading C, the Rust judge's rules gain Lean models with stated omissions, and Bun drops out of the trusted base, since orchestration decides nothing about soundness.

---

## 14. Evidence to date

Every number comes from a command in the repository.

### 14.1 From the brief (2026-11-30)

| # | Experiment | Result |
|---|---|---|
| E1 | `carat bounds` on the Hedron §17.1 rate limiter | Declared against measured on six axes, with a derivation |
| E2 | Planted bugs against the prover | 9 of 10 killed; the survivor showed a missing law. One law went from over ten minutes to 0.24 s by changing time's representation |
| E3 | The Datum Rule on `make` | A habit edit recompiles one module; a weakened law or raised ceiling shows in `datum diff` |
| E4 | Negative fixtures | Each false promise caught by its intended rule |
| E5 | Cold start, 5 trials of 6 tasks | 29/30 first-pass green, 30/30 green, 9/9 claim-bearing modules proven after one prove-repair round |
| E6 | Latency | 14 ms types per habit; 73 ms `carat check` per module; 434 ms whole project |
| E7 | Modi | Native service; pure `histo_bytes` in wasm32 with zero imports, bit-identical to native; web parser in 1.6 KB of wasm |
| E8 | Forgery rounds | Round 1: 0/6 caught before the patch, 6/6 after. Round 2: 0/3, then 3/3 |

### 14.2 Added in 0.0.1 (2026-12-01)

| # | Experiment | Result |
|---|---|---|
| E9 | Subset fixtures (`neg/subset.c`) | Inline asm, a statement expression, `_Generic`, computed goto, pointer-to-integer and integer-to-pointer: each refused by `ALLOW-001` or `ALLOW-002`. Three datum macros refused by `HDR-004`. Four controls (a byte view, a compound-literal macro, a `?:` macro, a plain function) pass clean |
| E10 | Law mutation, first run | 85 mutants in modules with claims: 36 caught by a claim, **15 gaps in five functions**, 25 undecided, 9 called equivalent. Eight of the nine were wrong: the callback bug of §11.4 |
| E11 | Law mutation, after four laws and a generator were added | 53 caught, 3 equivalent, **0 gaps**, 29 undecided (16 in `histo`, 11 in `bytebuf`, 2 in `ratelimit`, all timeouts). Three hand-written "equivalent" mutation acknowledgements confirmed by CBMC, none contradicted |
| E12 | Gate-teeth (four planted bugs, from 0.1 of C-TOPS) | All four caught and blamed on their own laws: a leak (C-07), `strcpy` (C-09), the arena's 3-byte refusal (evidence, after a law was added), a parser off-by-one (tests, evidence, C-18) |
| E13 | Cold start, rerun on the 0.0.1 reference (15.1 KB with headers): Haiku, Sonnet and Opus 5.5, six tasks each | **18/18 first-pass green**, 18/18 green, median one attempt. Agents attached claims to 13 of 18 modules (9 of 18 in the brief's trial 2); Sonnet and Opus wrote laws for `sumsq` and `fanout` that the task did not ask for. 3/13 proved at first green, 11/13 after up to two prove-repair rounds. Opus's `sumsq` and `fanout` laws did not prove. Four of the proof runs behind those numbers ran from 20 minutes to over an hour under checker code that predated the prove timeout, and I stopped them by hand |
| E14 | The whole gate | **PASS.** 13 layers; 39 laws: 35 allow, 4 not evaluated (the guidance-only conditions). 9 test binaries; lowest coverage 88.6%; worst CRAP 8 of 8 (`port_parse`); 139 mutants: 116 killed, 16 survived and acknowledged, 7 not viable; analyzer 0 findings; parity and TSan clean; 33 claims: 28 proven, 5 checked; spec as E11. 755 s cold, 45 s warm |

E10 found what E12 needed a human for. Fifteen mutants changed behaviour while every claim held, in five functions: `str8_eq` and `str8_has_prefix` had no law at all; `arena_alloc`'s alignment arithmetic and its exact-fit boundary were unpinned; nothing said what `bytebuf_append` appends. Writing the four missing laws also surfaced a fact the code never stated: `arena_alloc` aligns the *offset*, not the address, so the storage handed to `arena_init` must itself be aligned. The law and the datum's comment now say so.

---

## 15. What Carat cannot do, and why

| Limit | Cause | Carried by |
|---|---|---|
| Use after free across files | C pointers carry no lifetime | §12.6, §16 handles |
| Race freedom by construction | Shared memory is the default in C | TSan tests for races; nothing proves their absence |
| Generic labels (`Secret<T>`) | No parametric types | One label only |
| Closures, sum types, `?` | Not in C | Function pointer plus `void *` job; the subset and privacy rules guard the `void *` |
| Soundness by construction | Every guarantee is "for code the checker accepts" | The subset makes the accepted set explicit; blind rounds test it |
| Certificates | CBMC emits none | §16 |

---

## 16. Roadmap

Ordered by what each item settles. The architecture of §17 comes first, because every later item builds on its facts; its milestones are proposed in §17.7 and not yet sanctioned.

0. **The architecture of §17:** the facts schema and C++ extractor, Zig builds, Lean models, then the Rust judge.
1. **Blind forgery rounds against the subset**, run against the extractor-based checker. Agents that see only the reference attack the capabilities and private types, five rounds. Bar: root causes reach zero. If they do not, the case for a new language (Hedron) wins on soundness.
2. **Generational handles at the datum boundary.** An owner hands out `{ uint32_t index; uint32_t gen; }` handles instead of raw pointers; every use checks the generation. A rule then forbids a public datum function from returning a raw pointer into an owner except as a view type documented as invalidated by mutation. Measures: run-time cost per access, and the Juliet use-after-free cases.
3. **`-fbounds-safety`.** Apple clang 21 accepts `-fbounds-safety` and `__counted_by` (checked on castle). Annotate `str8` and the byte-pair parameters and measure what it catches beyond the trap flags.
4. ~~libclang through Bun FFI.~~ Superseded by the C++ extractor (§17.2): libclang's C API exposes annotations but not cast kinds, which the subset needs.
5. **A wasm parity leg.** Folded into §17.4: Zig builds the whole test suite for wasm32 with WASI, not only the pure modules.
6. **A fuzz layer.** libFuzzer on every `CARAT_PARSER`.
7. **Law mutation, wider.** Model `(T *, n)` pairs of any element type; deep-compare owners without observers; cut the timeout count.
8. **Signing.** `datum.lock` signed with a fleet key (`ssh-keygen -Y sign`), so accepting a weakened promise has an author.
9. **Certificates.** cvc5 with Alethe proofs checked by Carcara for the solver step, reported as its own grade above `proven`.
10. **Portability.** Linux through Zig's cross-compilation (§17.4), then GCC for the build (annotations vanish there; the inspector still needs clang).
11. **The runtime header's flag.** Give `carat_task.h` one layout under every flag, or split the pure runtime into its own datum, so the one exception in §2.2 goes away.

The six settling experiments from the brief remain open: scale (port a 2 to 5 KLOC C library), blind forgery, cold start across model families with agents choosing their own measures, paper parity against Hedron, memory, and certificates.

---

## 17. Architecture

Decided 2026-12-01 and **implemented on `main` (`919a5b3`, A1–A4 merged)**: the Clang 23 C++ extractor (`extractor/carat_extract.cpp`), native Rust judge (`judge/`, `carat` v0.2.0), Lean 4 meta-proofs (`proofs/`), Zig Linux/WASI parity legs, and Bun C-TOPS orchestrator (`tools/ctops.ts`) are all live, and `tools/carat.ts` has been deleted.

### 17.1 One job per language

| Language | Job | Owns | Never does |
|---|---|---|---|
| **C++** | Read C | the extractor: a clang plugin and an LLVM pass that write `carat.facts/1` | judge anything |
| **Rust** | Judge | the rules over facts, proof and equivalence driver generation, the `carat` binary | parse C, run tools |
| **TypeScript (Bun)** | Run things | the C-TOPS gate, mutation scheduling, CBMC runs, the ledger and caches, reports, the cold-start suite | read C, decide a rule |
| **Zig** | Build for other targets | `zig cc` builds for Linux and for wasm32 with WASI, as parity runs | analysis |
| **Lean 4** | Prove the rules sound | small models of the rules and theorems over them, each with a list of what it leaves out | prove properties of C programs |

The seams are files with schemas: facts (C++ to Rust or TypeScript), diagnostics and drivers (Rust to TypeScript), the ledger and report (TypeScript to people and agents). A seam can be read by either side, so the judge can move from TypeScript to Rust without the extractor or the gate noticing.

```text
        clang + plugin + LLVM pass (C++)
  .c/.h ───────────────────────────────▶ carat.facts/1 (JSON, one per module)
                                               │
                                               ▼
                                judge (TypeScript today, Rust later)
                                     │                    │
                  carat.diagnostic/1 ◀┘                    └▶ proof and equivalence drivers (C)
                                     │                    │
                                     ▼                    ▼
                         C-TOPS gate (Bun) ◀──── CBMC verdicts, ledger, spec cache
                                     │
                    zig cc parity builds (Linux, wasm32-wasi)

                Lean models ── prove ──▶ the rules the judge applies
```

### 17.2 C++: the extractor

A clang plugin walks the semantic AST of each translation unit and an LLVM pass walks its IR, in the same compile, and together they write one facts file per module. Clang's C++ API is the only interface that exposes everything the rules need. The C API (libclang) exposes annotations and operator kinds but not cast kinds, so Zig and Rust cannot do this job through it.

The extractor builds against Homebrew LLVM 23, which ships the headers and libraries Apple clang lacks. The analysis pin therefore moves from Apple clang 21 to Homebrew LLVM 23. Apple clang remains a supported build compiler, checked by the parity layer.

### 17.3 The facts schema

`carat.facts/1` is the boundary every other part depends on, so it is specified before any extractor code is written. One document per module:

| Field | Holds | Replaces |
|---|---|---|
| `toolchain` | clang and LLVM versions, flags | nothing (new) |
| `functions[]` | name, linkage, annotations, parameter and return types, calls, functions named as values, indirect calls, atomics, trap sites, variable-length copies, inline asm, run-time stack allocations | regexes over textual IR; header regexes for parameters and return types |
| `bodies[]` | per function: every node kind and cast kind (with source and target types) that occurs, with locations | the JSON-AST walk of the subset and privacy rules |
| `records[]` | name, owner module, fields with types and privacy, size, alignment, padding | header regexes for struct fields |
| `datum` | the header's items in canonical form, with annotation strings | the text-AST dump behind the datum hash |
| `macros[]` | function-like macros in the datum, with bodies | the text rules' line scan |
| `claims[]` | laws, invariants, generators, evidence floors | header regexes in the prover |

The oracle for the move is the current checker. The facts-based judge must produce the same diagnostics on every fixture in `neg/` and on the project, and the gate must give the same verdicts, before the old reading code is deleted.

CBMC's results move to its own JSON output (`--json-ui`) in the same step.

### 17.4 Zig: builds for other targets

`zig cc` is a self-contained C compiler with C library headers for many targets. Carat uses it for two parity runs: the test suite built for Linux, and the test suite built for wasm32 with WASI and run in a WebAssembly runtime. The second replaces the narrower "pure modules only" leg. Zig bundles its own clang, so its builds are parity checks against the analysis compiler, never the source of analysis.

### 17.5 Lean 4: the rules, proved sound in models

Following safe-c, which proves its 46 rules sound in small Lean 4 models and publishes what each model leaves out, Carat proves four theorems:

1. **The Datum Rule composes.** If every module's habit meets its datum, the whole program meets every datum. This is what makes judging a caller by the callee's datum alone safe.
2. **Measures are upper bounds.** Costs, capabilities and tiers, merged over the call graph with datums at module boundaries, never undercount, functions named as values included.
3. **The subset cannot forge.** In a model of the allowed node and cast kinds, no expression produces a value of another module's private type except through that module's functions.
4. **Law mutation is honest.** A `gap` implies a difference a caller can observe through the datum; an `equivalent` holds within its stated bounds.

What Lean does not cover: whether clang and the extractor report a program faithfully. That stays tested (the fixtures and blind rounds), the same split Rust has with RustBelt.

### 17.6 What does not change

The dialect header, the rule codes, `carat.diagnostic/1`, the ledger format, the spec cache, the C-TOPS layers and laws, and every promise in §1 to §12. The architecture changes how Carat reads and judges C, never what it requires of C.

### 17.7 Milestones

A1, A2, A3.1, A3.2, and A4 are **DONE** on `main` (`919a5b3`); B1/B2 remain open alongside the Nix-ification & Pyra co-evolution track (M0–M4).

| # | Milestone | Status | Done when |
|---|---|---|---|
| A1 | Facts | **DONE** | `carat.facts/1` JSON Schema; Clang 23 C++ extractor; facts-only judge; `cbmc --json-ui` |
| A2 | Builds | **DONE** | Test suite passes under `zig cc` for Linux (`aarch64-linux-musl` container) and `wasm32-wasi` (`wasmtime`) |
| A3 | Proofs | **DONE** | All 4 theorems (`DatumComposition`, `MeasureUpperBounds`, `SubsetNonForgery`, `LawMutationHonesty`) check in Lean 4 (`v4.36.0`) with `NOT-MODELED.md` and `lean` gate layer |
| A4 | Judge | **DONE** | Rust `carat` v0.2.0 binary (`judge/`) reproduces A1 diagnostics/drivers (`6.5 ms` median); `tools/carat.ts` deleted (`d54017c`) |
| B1 | Forgery | Open | Five blind attack rounds against the extractor + Rust judge; no new root cause in the last two |
| B2 | Scale | Open | A 2 to 5 KLOC C library ported; annotations under 10% of lines, under one false positive per KLOC, `total` proven on every parser |

## 18. Command reference

```sh
./build/carat check [files...] [--json]   # every rule; carat.diagnostic/1 lines with --json
./build/carat bounds <fn> [files...]       # declared against measured, with derivation
./build/carat prove [modules...] [--stale] # CBMC; writes evidence/ledger.json
./build/carat spec <batch.json>            # law mutation; one verdict per line
./build/carat datum items|hash|lock|diff [headers...]
bun tools/ctops.ts gate [--max-tier N] [--json] [--fail-fast]
bun tools/ctops.ts baseline                # c-tops-baseline.json for ratchet mode
make | make extractor | make wasm | make gate | make check | make prove
bun test                                   # fixtures: false promises, forgeries, C-POIRE, subset, facts oracle
bun cold/run.ts [model ...]                # the cold-start suite
```

A diagnostic in JSON form:

```json
{"schema":"carat.diagnostic/1","code":"CARAT-ALLOW-002","severity":"error","module":"subset",
 "fn":"subset_ptr_to_int","message":"a PointerToIntegral cast from 'const int *' to 'uintptr_t' in subset_ptr_to_int is outside the Carat subset",
 "patch":"keep pointers as pointers; carry an index or a size_t offset instead"}
```

Every error carries a patch. Notes (`SLACK-*`, `I-001`, `I-002`, `O-001`) never fail `check`; the C-TOPS laws layer decides what they cost.

---

## 19. Rule codes

| Code | Fires when | C-TOPS law |
|---|---|---|
| `CARAT-NAME-001` | a public function lacks the module prefix | C-21 |
| `CARAT-COST-001` | a measured cost exceeds its ceiling | C-17, C-50 |
| `CARAT-SLACK-001/002/003` | a ceiling (cost, uses, tier) is looser than measured (note) | C-90 |
| `CARAT-AUTH-001` | a sink reaches the OS outside a capability | C-13 |
| `CARAT-AUTH-002` | reachable capabilities exceed `CARAT_USES` | C-13 |
| `CARAT-AUTH-003` | a grant outside `main` | C-13 |
| `CARAT-CONC-001` | the measured tier exceeds the ceiling | C-17 |
| `CARAT-CONC-002` | a raw thread | C-15 |
| `CARAT-CONC-003` | `volatile` used as synchronisation | C-11 |
| `CARAT-STACK-001` | recursion or an indirect call under `CARAT_STACK_BOUNDED` | C-17 |
| `CARAT-PARSE-001` | a parser not declared total | C-14 |
| `CARAT-LABEL-001` | an Untrusted field read outside a parser | C-14 |
| `CARAT-BAN-001` | a banned libc function | C-09 |
| `CARAT-BAN-002` | a stack allocation of run-time size | C-10 |
| `CARAT-FFI-001` | a foreign function with no datum | C-19 |
| `CARAT-MEM-001` | `p = realloc(p, n)` | C-05 |
| `CARAT-MEM-002` | an allocation size with an unchecked multiplication | C-08 |
| `CARAT-ALIAS-001` | a pointer cast that reads one type as another | C-04 |
| `CARAT-PRIV-001…005` | a private field read elsewhere; a private value forged by initialiser, cast, `void *` or union | C-16, C-30 |
| `CARAT-LINK-002` | a second prototype of another module's function | C-16 |
| `CARAT-ALLOW-001` | a node kind outside the subset | C-16 |
| `CARAT-ALLOW-002` | a cast kind outside the subset | C-16 |
| `CARAT-HDR-001` | a datum without an include guard | C-21 |
| `CARAT-HDR-002` | a feature-test macro after an include | C-22 |
| `CARAT-HDR-003` | conditional compilation in a datum | C-27 |
| `CARAT-HDR-004` | a datum macro that is more than a call or a compound literal | C-20 |
| `CARAT-MACRO-001` | an unhygienic macro | C-20 |
| `CARAT-I-001` | `NULL` where the C23 floor spells `nullptr` (note) | C-23 |
| `CARAT-I-002` | `long` in a datum (note) | C-24 |
| `CARAT-O-001` | `strlen` or `strcat` inside a loop (note) | C-40 |
| `CARAT-EVID-001` | a claim below its evidence floor, stale included | C-18 |
| `CARAT-CC-001` | the module does not compile under the pinned flags | C-91 |

---

## 20. For the reviewer

Gemini reviews this specification and the code; this section says where to push.

**Files.** `include/carat.h` (the dialect), `tools/carat.ts` (the inspector: IR model §4, AST rules and the subset §2.3 and §9, prover §10, law mutation §11), `tools/ctops.ts` (the gate), `examples/` (gated modules), `neg/` (fixtures every rule must catch), `tests/neg.test.ts`, `evidence/` (ledger, spec cache), `c-tops.yaml` and `tops/` (the gate's instance, laws and profiles).

**Attack these, in order of what a break would cost:**

1. **The subset.** Forge a `carat_cap_out` or read a private field of another module using only allowed constructs. A success is a soundness break.
2. **Law mutation's `equivalent`.** Find a mutant the spec layer calls `equivalent` that a caller could tell apart through the datum within the bounds. A success means a hidden spec gap.
3. **The cost model.** Reach an allocation, a sink or a sync operation from a function whose measure does not count it.
4. **The datum hash.** Change what a datum promises without changing its hash, or change its hash without changing what it promises.
5. **The memory story.** Name a memory error the gate passes that §12 does not already list as not covered.
6. **The catalog.** Name a C failure an agent commonly writes that C-POIRE has no condition for.

**Questions I could not settle alone.** Is offset-relative alignment the right contract for an arena, or should `arena_init` refuse unaligned storage? Should `unknown` verdicts above some share of a module fail the spec layer? Is a `void *` job pointer in `carat_task.h` acceptable at a reviewed boundary, or should every job be a typed wrapper?

---

## 21. Decisions and changes in 0.0.1

- **Renamed** from the codename Calx to Carat. Prefix `CARAT_` / `carat_`, rule codes `CARAT-*`. Never shortened to `CRT_`, which belongs to the C runtime.
- **Accepted from the 2026-12-01 Gemini review:** the AST allowlist (§9), law mutation (§11), a narrow datum macro rule (§2.2 `HDR-004`), and a budget for the agent reference (15.1 KB with the three headers, under the proposed 16 KB).
- **Accepted in spirit, not built:** generational handles at the datum boundary (§16.2), the wasm parity leg (now §17.4), two-speed verification. libclang was considered and superseded by the C++ extractor (§17.2). The spec cache gives the second speed for law mutation: unchanged modules cost nothing.
- **Declined as stated:** "cross-file use after free largely evaporates by construction" with slices at the boundary. A slice that crosses a header is itself the use-after-free risk (§12.6). "Cryptographically signed datums": they are hashed (§10.6). Certificates via Carcara certify the solver, not the translation (§13).
- **Corrected** in the brief: the signing claim and the etymology.
- **Architecture decided** (§17): one job per language, with files as the seams. C++ reads C, Rust judges, TypeScript runs things, Zig builds for other targets, Lean proves the rules sound in models.

### Defects found while building 0.0.1

A checker earns trust by being attacked, including by its author. These are the faults this release found in itself.

1. **The brief overclaimed.** It said `datum.lock` was signed with `ssh-keygen -Y`. No code signs it. Corrected in the brief and here (§10.6).
2. **Law mutation ignored callbacks.** Eight mutants in a function reached only through `carat_par_for` were reported `equivalent`. Fixed by counting functions named as values (§11.4).
3. **The first equivalence driver shared memory between the two runs.** A control run (the original against an identical copy) reported false gaps in `arena_init` and `bytebuf_reserve`. Fixed with two worlds (§11.2). The control run is now the first check of any change to `carat spec`.
4. **Timeouts were misreported** as whatever CBMC had last printed. Fixed: a check that hits its limit says so.
5. **`carat prove` had no time limit.** Agent-written laws in the cold-start rerun ran CBMC for over an hour. Fixed with a 300 s limit and the bounded rungs of §10.3; four runs that predated the fix were stopped by hand.
6. **Symbolic lengths made bounded proofs slow.** A law over two appends timed out at lengths up to 64 and up to 16, because CBMC unrolled `memcpy` to 300 iterations whatever the bound. Fixed by unrolling no further than the bound needs.
7. **The rename left a false etymology** in the brief (the limestone pebble belonged to Calx). Corrected.

Filed 2026-12-01, castle. Author: Claude Code (Opus 5.5). For Evan's adjudication and Gemini's review. Read §12 and §15 before §1.
