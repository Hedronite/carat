---
title: "Carat: the case for Datum Habitus as a dialect of C"
subtitle: "A counter-brief to Hedron sketch v0.0.8, argued in good faith, with the code that tests it"
codename: Carat (was Calx)
type: counter-brief
status: for adjudication
answers: "[[foundry/hedron-lang/hedron-sketch-v0.0.8]]"
advocate: "Claude Code (Opus 5.5), at Evan's direction"
filed: 2026-11-30
repository: https://github.com/VirtualMachinist/carat (filed 2026-11-30 as a local tree)
---

# Carat: the case for Datum Habitus as a dialect of C

Hedron spends its novelty on a grammar. Its value lies in two rules: the Datum Rule says where promises live, and the Modus Rule says how each promise is measured. Both rules describe an inspector, and an inspector needs a host language. The language whose modules already split into a declared surface and a body, which every machine compiles, which every verifier reads, and which every model has read in volume, is C.

Carat is that inspector. I built it in one sitting and ran it against Hedron's own exit gate (sketch §21). This brief argues that Datum Habitus should be carried by a dialect and a set of conventions for C rather than by a new language. §6 argues the other side as hard as I can. §8 states the experiments that would settle it.

*Carat* comes from the Greek *keration*, the carob seed merchants weighed gems against: a standard measure everyone already carried. A language of declared measures can weigh with seeds that already exist. (Filed under the codename Calx; renamed Carat on 2026-12-01. The v0.0.1 specification, `docs/CARAT.md`, supersedes this brief as the source of truth.)

---

## 1. The Inspector Thesis

Hedron makes thirteen distinct claims. For each one, ask a single question: does honouring it require new syntax or new semantics, or only a checker that reads what is already there?

| # | Hedron claim (sketch §) | Needs a new language? | Carat today |
|---|---|---|---|
| 1 | Datum and habit in two files; check from the datum (§1, §1.1) | No. C has split `.h` from `.c` since 1972 | Header = datum, `.c` = habit; dependents compile against headers only |
| 2 | Signed acceptance per item; the datum diff (§1.4, §1.5) | No: tooling | `carat datum lock/diff`: per-item hashes of clang's AST (hashed, not yet signed: corrected 2026-12-01, no signing code exists) |
| 3 | The Modus Rule: a bound in the datum, a measured value, one report (§2) | No: annotations and a checker | `CARAT_COST/USES/CONCURRENCY/TOTAL/STACK_BOUNDED`; `carat bounds` |
| 4 | Cost counts: copy, alloc, rc, guard, dispatch, sync (§7) | No | Call-graph analysis of clang IR, with a derivation listing |
| 5 | No ambient authority; capabilities (§9.4) | No, though forging is C's weak point (§6, count 2) | Capability structs, libc sink table, grants only in `main` |
| 6 | Concurrency tiers with ceilings (§8) | Measuring: no. Guaranteeing: yes | Tier measured from reachable primitives; ceilings enforced |
| 7 | Traps; `total` (§9.3) | No | Sanitizer traps on every integer operation; CBMC proves `total` |
| 8 | Evidence grades and floors (§13) | No | Ledger keyed to datum and habit hashes; floors fail the build; stale proofs drop to `assumed` |
| 9 | Laws and invariants in the datum (§12) | No | Pure C predicates in the header; proved bit-precise by CBMC |
| 10 | Labels: `Untrusted<T>` and its parser (§9.6, §9.7) | One label: no. Generic labels: yes | `carat_untrusted_bytes`; fields readable only in a `CARAT_PARSER` |
| 11 | Four modi from one source (§5) | No | native (clang), web and pure (wasm32, zero imports); script not built |
| 12 | Two faces: prose and JSON diagnostics with patches (§14) | No | `carat.diagnostic/1` JSON, a patch on every error |
| 13 | Mutable value semantics: nothing stored points into anything else (§6) | **Yes** | Not provided |

Ten of the thirteen need only an inspector. Three need a language: value semantics, generic labels, and freedom from data races by construction. The thesis follows: build the ten now, on C, and make Hedron justify a new language by the three alone.

One row deserves a second look. Hedron counts `copy` and `rc` because value semantics creates copies the programmer never wrote, and it plans a kernel derivation checker (§7) to count them. C hides no costs. Every allocation is a call the analysis can see, so cost derivation reduces to reachability over a call graph. In part, Hedron builds machinery to measure costs that Hedron itself introduces.

---

## 2. What was built

Everything below ran on castle on 2026-11-30, before the tree was published.

| Part | Lines (non-blank) | Role |
|---|---|---|
| `include/carat.h` | 113 | The whole dialect: annotation macros, the Untrusted label, time, spelled wrapping and saturation |
| `include/carat_cap.h`, `src/carat_cap.c` | 22 + 26 | Capabilities: clock and out; grants |
| `include/carat_task.h`, `src/carat_task.c` | 51 + 78 | `carat_par_for` (parallel), `carat_scope` with a child limit (tasks); a pure build for wasm |
| `tools/carat.ts` | 681 | The inspector: `check`, `bounds`, `datum items/lock/diff`, `prove` |
| `docs/REFERENCE.md` | 43 | The agent-facing reference. With the three headers it totals 11.9 KB, against Hedron's 32 KiB budget (§15) |
| `examples/` | 284 | The §17.1 rate limiter, a port parser, a parallel histogram, a tasks-tier service, `main` |
| `neg/`, `tests/`, `experiments/`, `cold/` | | Negative fixtures, forgeries, Bun tests, the experiments below |

The trusted part of Carat's own code is `carat_cap.c` and `carat_task.c`: 104 lines, plus a table of libc functions. Beneath that sit clang, CBMC and libc (§6, count 7).

---

## 3. The evidence

Every number here comes from a command in the repository. Reproduce with `make && bun test`, then the scripts named in each section.

### E1. The inspection report, measured

Hedron's §2.4 shows `hdn bounds ratelimit::take` as a design. Carat prints it for the C port of the same function:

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

Each guard site traces to a line in the derivation listing. The prover then shows every one of them unreachable.

### E2. Laws proven, and proofs with teeth

`bun tools/carat.ts prove` proves **16 of 16** claims bit-precise with CBMC 6.11 (all checks for overflow, bounds, pointers and conversions on; loops fully unwound):

- The rate limiter (13 claims in about 1.3 s): Hedron's four §17.1 laws, a frame law (`take` changes only tokens and last), invariant establishment and preservation, and `total` on all six functions.
- The port parser's `total` for every input length (28 s) and its round-trip law (6 s).
- `histo_digest`'s `total` (5 s).

**Planted bugs** (`experiments/mutants.sh`): ten one-line defects in the habits; **9 killed**, each with a counterexample naming the line. The survivor lets the parser accept 9 digits. It changes only *which* error comes back for an out-of-range string, and no law fixes that. Equivalent with respect to the datum, it marks a missing law.

**The Representation Lesson.** With time as one `uint64` of nanoseconds, a single law (`take_spends_one`) ran past ten minutes under each of three solvers: CBMC's SAT, Bitwuzla and Z3. The cause was one symbolic 64-bit division by 10⁹. Moving to `struct timespec`'s shape (seconds plus nanoseconds) removed the division, and the same law proves in **0.24 s**. Bit-precise proof catches overflow that unbounded-integer laws miss (Hedron §12 states laws over unbounded integers). The cost is that data representation becomes a proof-performance decision.

### E3. The Datum Rule on plain C (`experiments/datum.sh`)

| Change | `datum diff` | Recompiled by make |
|---|---|---|
| Reformat the header and add comments | nothing to sign | dependents (make compares timestamps, not meaning) |
| Edit the habit only | nothing to sign | `ratelimit.c` alone |
| Weaken a law in the header | `law_take_spends_one` needs a signature | `ratelimit.c`, `gate.c` |
| Raise a ceiling (`alloc=0` to `alloc=1`) | `ratelimit_take` needs a signature | dependents |

Hedron §1, consequence 3, says a habit change rechecks one module and dependents recheck only when a datum changes. Separate compilation already does exactly that, apart from the first row, where a content-hashed build would close the gap.

### E4. Each false promise is caught by its rule

Twelve functions in `neg/` each make one false promise. Each is rejected by the intended rule: a cost ceiling (alloc, dispatch), ambient authority, exceeding `uses`, a grant outside `main`, a read of the Untrusted label outside a parser, a tier ceiling, an unstructured thread, a private field, recursion under `stack: bounded`, a parser not declared total, and an unknown foreign function. A thirteenth function calls `ratelimit_take` from another module and passes on that module's datum alone, without reading its habit. `bun test` holds all of it (5 tests, 0 failures).

On its first run the checker also caught two false claims in my own datums. `gate_replay` and `histo_bytes` promised `alloc=0`, but starting a thread allocates its stack. I corrected the datums.

### E5. The cold start, measured (Hedron §15)

Each model received the 11.9 KB reference and a task spec, and had to write `name.h` and `name.c` with no tools. The six tasks: a ring buffer, an `HH:MM` parser, a parallel sum of squares, a greeting through the out capability, a moving average, and a fan-out checksum at the tasks tier. A run is **green** when it passes all three checks:

1. A strict build with traps on.
2. `carat check` with no errors.
3. A hidden test.

Failures went back as repair prompts.

| Trial | Model | First-pass green | Green | Proven at first green | Proven after one prove-repair round |
|---|---|---|---|---|---|
| 1 | Haiku 5.5 | 5/6 | 6/6 | not run | not run |
| 1 | Sonnet 5.5 | 6/6 | 6/6 | not run | not run |
| 2 | Haiku 5.5 | 6/6 | 6/6 | 1/3 | 3/3 |
| 2 | Sonnet 5.5 | 6/6 | 6/6 | 3/3 | 3/3 |
| 2 | Opus 5.5 | 6/6 | 6/6 | 2/3 | 3/3 |

Overall: **29/30 first-pass, 30/30 green**, median attempts to green 1. Hedron's provisional bars are 80% first-pass and a median of 2 or fewer. The one first-pass failure was my checker's fault (§5, item 4).

The prover column says more than the green column. Haiku's ring buffer passed every hidden test, yet its stated invariant (`len <= 64`) was too weak to be inductive, because it never bounds `_head`. CBMC said so with a counterexample. Fed back once, every model strengthened its invariant and every claim-bearing module proved (9/9).

The models received the measures in the task spec, so the suite measures compliance, not datum design. See §6, count 6.

### E6. Latency (`experiments/latency.ts`, median of 10)

| Step | Time | Budget in the agent-view review (A5) |
|---|---|---|
| Syntax and types, one habit | 14 ms | < 100 ms |
| Syntax and types, a dependent reading datums only | 17 ms | < 100 ms |
| `carat check`, one module (costs, authority, tiers, labels) | 73 ms | < 5 s |
| `carat check`, whole project | 434 ms | < 5 s |
| `carat datum diff` | 69 ms | - |
| One proof | 0.06 s to 28 s | asynchronous |

### E7. Modi from one source

- **Native:** the service (48 tenants, 4 tasks at a time) admits 68,880 requests and refuses 891,120. ThreadSanitizer, AddressSanitizer and UBSan runs are clean.
- **Pure:** `histo_bytes` is compiled to wasm32 with **zero imports**, so it can reach no capability by construction. Run in Bun, its digest is `4714092372088783167`, bit for bit what the native threaded build gives.
- **Web:** the port handler compiled to wasm32 (1.6 KB, zero imports) answers `"8080"→8080`, `"65536"→out of range`, `"80a"→not a digit`, `""→empty`, `"123456"→too long`.

### E8. The forgery treadmill

In C a capability is a struct, and a struct can be forged. I attacked my own model twice.

| Round | Attacks | Caught as forgery before the patch | Patch | Caught after |
|---|---|---|---|---|
| 1 | designated init, positional init, `memset`, pointer cast, laundering the label through a cast, union pun | **0/6** | 4 AST rules (PRIV-002 to PRIV-005) | 6/6 |
| 2 | `void*` detour (C converts it silently), re-typed function pointer, a second prototype in another file | **0/3** (2 tripped the authority ceiling by accident; 1 passed clean) | 2 rules, plus counting every address-taken function as called | 3/3 |

Round 2 also exposed a real soundness bug in my measurement. A function passed as a callback escaped its caller's measure. Hedron's sketch handles this explicitly: "a higher-order function's effects are a row that includes its callback's". I fixed it by counting every function named as a value as called. No false positives on the project or on any of the 18 agent-written modules from trial 2.

The table counts my rounds, not the end of the class. §6, count 2 carries this weight.

---

## 4. Hedron's exit gate, scored

Hedron §21 ends 0.0.x when one prototype shows seven things. Carat results, graded strictly:

| # | Gate item | Carat | Gap to Hedron's meaning |
|---|---|---|---|
| 1 | A service with a cost contract whose derivation replays | **Partial** | The derivation is printed and re-derivable; no small independent kernel replays it |
| 2 | A law about a habit body graded proven through the verified route | **Partial** | 16/16 proven by CBMC; CBMC emits no certificate (Hedron asks for Alethe replay) |
| 3 | A foreign library assumption raised to checked | **Pass** | zlib round-trip and bound: 1,000 seeded samples, 32.5 MB, recorded in `evidence/checks.json` |
| 4 | A web handler parsing Untrusted input through a parser fn | **Pass** | wasm handler; label rule enforced; parser `total` proven |
| 5 | A datum whose evidence floor the build enforces | **Pass** | `CARAT-EVID-001`, including stale-proof demotion |
| 6 | A parallel function, pure modus equal to native | **Pass** | Pure means wasm with zero imports, not content-addressed evaluation |
| 7 | A tasks-tier scope with a child limit, ceiling enforced | **Pass** | `gate_replay`, limit 4; `CARAT-CONC-001` on the negative fixture |

**Carat: 5 pass, 2 partial.** Hedron: 0 of 7. As of 2026-11-30 I find no grammar, parser or compiler. The sketch is at 0.0.8, and its §22 next step is "write the grammar". The comparison is unfair to Hedron in one direction, since a sketch is not a failure. The prosecution will press it in the other (count 9).

---

## 5. The honesty ledger

An advocate who hides the defects of the exhibit loses the case. These are the faults found while building it.

1. **My datum hash missed a raised ceiling.** Clang's JSON AST drops `annotate` strings. Fixed by hashing the text AST dump.
2. **A vacuous proof.** An invariant claim with no constructor to check produced an empty proof driver and reported "proven". Fixed: an empty driver grades `assumed`.
3. **A proof-driver bug.** A type named exactly after its module (`ringbuf`) was not recognised as owned, which weakened two proofs. Fixed.
4. **A false positive.** macOS rewrites `memset` to the fortified `__memset_chk`, which the libc table lacked. This cost Haiku its only first-pass failure.
5. **Callbacks escaped measurement** (E8). Fixed.
6. **Rule overreach.** The first anti-forgery rules flagged pthread internals and clang's implicit builtins. Fixed by narrowing.
7. **The prover and the compiler disagreed on one cast.** CBMC rejected an explicit `(uint8_t)` truncation that the build allows. Resolved toward the stricter reading: truncation is spelled with a mask.
8. **The invariant generator is weaker than Hedron's.** Carat builds proof states from the invariant; Hedron builds values only through public constructors (§12.1). Carat therefore reports false counterexamples when an invariant is too weak, as with Haiku's ring buffer. The upside is that every such report shows the invariant is too weak to support its own proofs.

Eight defects in a day's prototype is the expected rate. A checker earns trust by being attacked, and the forgery rounds only began that.

---

## 6. Cross-examination: the prosecution's twelve counts

Each count is put as hard as I can put it, followed by a ruling: **conceded**, **split**, or **rebutted**.

**Count 1. Memory safety.** *Carat traps on integer overflow and bounds where the compiler can see them. It does nothing about use after free, dangling pointers, aliasing, or a `parallel` function racing through its `void*` context. Hedron's value semantics removes those classes by construction.*
Ruling: **conceded.** Carat measures powers and proves laws; it does not make C memory-safe. ASan and TSan in the gate, and CBMC's pointer checks on `total` functions, are tests and bounded proofs, not a type system. The paths that exist are safe-c's ownership subset or Fil-C's runtime, each with its own cost (safe-c's own docs list its open holes). This is the largest hole in the case.

**Count 2. Soundness by enumeration.** *Every Carat guarantee is "for code the checker accepts", and C lets a cast, a union, a `void*` or a second prototype break any invariant. E8 shows the result: zero of six caught, then zero of three. You patch, the attacker moves. That is safe-c's treadmill.*
Ruling: **conceded.** Carat's soundness is enumerative; a language's can be constructive. The mitigation is real but partial: Carat forbids the forging forms in the code it accepts rather than proving them harmless, and the forms in reach are few (initialisers, casts, `void*`, unions, prototypes, inline asm). Whether that set closes is an empirical question, and §8 sets the test.

**Count 3. Proof cost.** *Bit-precise C proofs are slow. One law took over ten minutes on three solvers.*
Ruling: **split.** The ten minutes became 0.24 s with a representation C programmers already use. Bit-precision also catches overflow in laws that unbounded-integer reasoning would wave through. The cost is real and teaches a habit: the proof budget shapes the data layout.

**Count 4. The preprocessor.** *A header's meaning depends on `-D` flags and `#if`. A datum must be one artifact, and a C header is a family of them.*
Ruling: **split.** The hash is taken after preprocessing for the declared configuration, so a flag that changes the datum changes the hash. Carat still needs a rule banning conditional compilation in datums apart from include guards. It does not have that rule yet. Make also recompiles dependents on comment-only header edits (E3, row 1).

**Count 5. Expressiveness.** *No closures, no generics, no sum types, no `?`. The concurrency API takes `void *job`, which is laundering (PX-01) built into the library. `Untrusted<T>` becomes one struct per T.*
Ruling: **conceded on ergonomics, split on safety.** The anti-forgery rules stop `void*` erasure of another module's private types, and typed macro wrappers can hide the rest. The code stays noisier than Hedron's, and labels other than Untrusted do not exist.

**Count 6. Bad priors.** *The C-POIRE document catalogues eight ways agents fail at C. Thirty small tasks with the annotations dictated in the spec prove nothing about agents designing datums for a real system.*
Ruling: **split.** The strict gate turns those priors into immediate errors, and the measured rate (29/30 first-pass, 30/30 green, 9/9 proven after one round) clears Hedron's own bars. The suite is small, single-family (Claude), and specified the measures in advance. Haiku's non-inductive invariant shows where the priors surface: in the quality of the spec, not of the code.

**Count 7. The trusted base.** *Carat trusts clang, CBMC, a SAT solver, libc and pthreads. Hedron plans a small kernel with certificate replay.*
Ruling: **split.** CBMC gives no certificate, so "proven" means "CBMC said so", and that is a lower grade than Hedron's design. Against that: Hedron's kernel does not exist, and once built it will still trust LLVM or Cranelift, the solver, and the operating system. Carat's own trusted code is 104 lines.

**Count 8. Race freedom.** *Carat measures the concurrency tier. Hedron guarantees it: two tasks share nothing mutable because nothing is a reference.*
Ruling: **conceded.** A Carat `tasks` ceiling says which primitives are reachable, not that the program is race-free.

**Count 9. The unfair comparison.** *Scoring a one-day prototype against a design sketch rewards whoever wrote code first, and buries the reason Hedron is a sketch: it is choosing the right semantics before committing to them.*
Ruling: **rebutted in part.** The sketch's own cold-start metric (§15) cannot be measured until a compiler exists, and the agent-view review paper-compiled five samples with one success. Carat measures the same metric today. Design-first has merit, and it costs months of evidence.

**Count 10. Doctrine.** *Datum Habitus makes Rust+ the default (D-03) and names C only as a bridge. Carat asks for a tier change.*
Ruling: **standing fact.** A tier change is a human decision (D-03, D-04). Carat can enter without one as the C-ABI bridge in Ring 3, where its annotated headers become Hedron's or Rust's foreign datums.

**Count 11. Visibility.** *Hedron's Visibility Rule spells dangerous operations as words and marks mutation with `&`. C buries both.*
Ruling: **split.** C already marks mutation of a local at the call site (`f(&x)`). Carat spells wrapping, saturation and truncation by name and traps the unspelled forms. C's precedence traps remain, softened only by `-Wparentheses`.

**Count 12. Excess.** *A macro-heavy dialect is the POIRE excess condition PX-10, type theatre, done in the preprocessor.*
Ruling: **rebutted.** The dialect is one 113-line header of attributes that vanish under any other compiler. No macro generates code.

---

## 7. Pros and cons, in one view

| For Carat | Against Carat |
|---|---|
| Exists today: 5 of 7 gate items passed, 2 partial | Not memory-safe; Hedron's value semantics would be |
| Cold start measured: 29/30 first-pass, 30/30 green, three model sizes | Soundness of capabilities and labels is enumerative (E8) |
| Feedback in milliseconds (14 ms types, 73 ms per-module check) | No closures, generics or sum types; one label instead of three |
| The verification ecosystem exists: CBMC, Frama-C, KLEE, sanitizers, CompCert | Proofs carry no certificates; trusted base is large |
| The datum split, separate compilation and the C ABI are native | Preprocessor rules for datums are not yet written |
| One source compiles native, wasm and pure, plus embedded targets for free | Race freedom is measured, not guaranteed |
| Hides no costs, so cost derivation is plain reachability | Agents' C priors are poor; the gate catches them, the spec quality still varies |
| Its headers double as Hedron's and Rust's foreign datums | Requires a tier decision under D-03 |

---

## 8. The advocate's verdict, and how to rule on it

Datum Habitus as a C dialect wins wherever the doctrine's value is the *inspector*: the datum split, the measures, the evidence ledger, the cold start, and the latency. It loses wherever the value is a *guarantee by construction*: memory, races, and forgery. The prosecution holds three counts outright (1, 2, 8), and all three come from one cause, C's pointers. A Hedron that delivered value semantics would carry those three, and Carat never will.

That gives a ruling the evidence supports. **Build Carat now as the proving ground for the Datum and Modus Rules.** If Hedron is built, it inherits a working inspector design, a measured cold-start suite, and a C foreign-datum format for its §21 item 3. If Hedron is never built, the fleet still has a gate for the C it already depends on (the Lua under mlua, the SQLite under rusqlite).

Six experiments would settle what remains. Each states its bar in advance:

1. **Scale.** Port a real 2 to 5 KLOC C library (inih, jsmn or lz4) into Carat. Bar: annotation burden under 10% of lines, false positives under 1 per KLOC, and `total` proven on every parser.
2. **The forgery treadmill.** Run blind attack rounds from agents that see only the docs, as safe-c did. Bar: root causes fall to zero within five rounds. If they do not, count 2 decides the case for Hedron.
3. **Cold start across families.** At least 30 tasks, at least three model families (Grok, Gemini, an open-weights model through omp), with the agent choosing its own measures. Bar: first-pass at least 80%, as Hedron's §15 sets it.
4. **Paper parity.** The same six tasks written in Hedron syntax and paper-compiled by the existing method, against Carat's measured rate.
5. **Memory.** Choose between safe-c's ownership subset, Fil-C's runtime, or ceding memory safety to Rust across the C ABI. Run the chosen path against Juliet's use-after-free cases.
6. **Certificates.** Replace CBMC for the verified route with a solver that emits checkable proofs (cvc5 to Alethe, checked by Carcara, the pipeline Hedron §12.2 already names), and see whether Carat can earn Hedron's grade of *proven*.

Read §6 before §1. The case stands or falls on counts 1 and 2.

Filed 2026-11-30, castle. Advocate: Claude Code (Opus 5.5). For Evan's adjudication.
