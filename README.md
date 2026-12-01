<p align="center">
  <a href="https://github.com/VirtualMachinist/carat">
    <img src="assets/carat-brand.jpg" alt="Carat" width="440">
  </a>
</p>

<h1 align="center">Carat</h1>

<p align="center">
  <strong>Weighed against a standard.</strong><br>
  A dialect of C23 whose headers carry promises, and the tools that hold the code to them.
</p>

<p align="center">
  <a href="#status"><img src="https://img.shields.io/badge/Status-prototype%200.0.1-C9A46A?style=flat&colorA=0B0B0B" alt="Status: prototype 0.0.1"></a>
  <a href="docs/CARAT.md"><img src="https://img.shields.io/badge/C-C23-C9A46A?style=flat&colorA=0B0B0B&logo=c&logoColor=C9A46A" alt="C23"></a>
  <a href="#the-gate"><img src="https://img.shields.io/badge/C--TOPS%200.2-pass-3D46C2?style=flat&colorA=0B0B0B" alt="C-TOPS 0.2: pass"></a>
  <a href="https://github.com/diffblue/cbmc"><img src="https://img.shields.io/badge/CBMC-6.11-C9A46A?style=flat&colorA=0B0B0B" alt="CBMC 6.11"></a>
  <a href="https://bun.sh"><img src="https://img.shields.io/badge/Bun-1.4-C9A46A?style=flat&colorA=0B0B0B&logo=bun&logoColor=C9A46A" alt="Bun 1.4"></a>
  <a href="https://hedronite.com"><img src="https://img.shields.io/badge/org-hedronite.com-C9A46A?style=flat&colorA=0B0B0B" alt="hedronite.com"></a>
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#what-you-get">What you get</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#agent-use">Agent use</a> ·
  <a href="#the-gate">The gate</a> ·
  <a href="#evidence">Evidence</a> ·
  <a href="#limits">Limits</a> ·
  <a href="docs/CARAT.md">Specification</a>
</p>

<p align="center">
  Built by <a href="https://github.com/VirtualMachinist">VirtualMachinist</a> for <a href="https://hedronite.com">Hedronite</a>.
</p>

---

> **Status:** Prototype, `0.0.1`. Everything below runs and passes its own gate on macOS with Apple clang 21. Linux and GCC are untested. Memory safety is partial by design, and the [limits](#limits) say exactly where. Under active cross-review.

Carat is C23 with one header of annotations, a strict build, a set of conventions, and an inspector that measures every module's code against the promises in its header. A Carat file is still C: under any other compiler the annotations vanish and the file builds unchanged.

A module is two files. The header is the **datum**: types, signatures, cost ceilings, authority, concurrency, laws and invariants. The `.c` file is the **habit**: the bodies. Callers are checked against the datum alone. The inspector reports what each function declares against what its code does, CBMC proves the laws, and a gate of thirteen layers refuses any change that breaks a promise or leaves one unwritten.

*Carat* comes from the Greek *keration*, the carob seed merchants weighed gems against. The caret under an offending token is the second reading.

## A first look

A datum states its promises next to its signatures:

```c
/* ratelimit.h: DATUM */

/* modifies { tokens, last } */
bool ratelimit_take(ratelimit_bucket *b, carat_instant now) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0")
        CARAT_CONCURRENCY("sequential") CARAT_STACK_BOUNDED;

static inline bool law_refusal_means_empty(ratelimit_bucket b, carat_instant now)
    CARAT_LAW("proposed") {
  return ratelimit_take(&b, now) || ratelimit_tokens(&b) == 0;
}
```

The inspector measures the habit against it:

```text
$ carat bounds ratelimit_take
axis          declared                           measured
authority     uses []                            uses []
cost          alloc 0, copy 0, dispatch 0, sync 0 copy 0, alloc 0, rc 0, guard 8, dispatch 0, sync 0
concurrency   sequential                         sequential
traps         total                              8 guard site(s); total is graded by prove
stack         bounded                            bounded
evidence      law=proven,invariant=proven,total=proven 13/13 claims proven in ratelimit
```

Break a promise and the diagnostic names the rule, the reason, and the fix:

```text
error CARAT-ALLOW-002 subset::subset_ptr_to_int: a PointerToIntegral cast from 'const int *'
      to 'uintptr_t' in subset_ptr_to_int is outside the Carat subset
      patch: keep pointers as pointers; carry an index or a size_t offset instead
```

| | |
|---|---|
| Language | C23, compiled by clang with traps on every integer operation |
| Dialect | [`include/carat.h`](include/carat.h): 117 lines of attributes and static assertions |
| Inspector | `carat check`, `bounds`, `prove`, `spec`, `datum` ([`tools/carat.ts`](tools/carat.ts)) |
| Gate | C-TOPS 0.2: 13 layers, 39 laws ([`tools/ctops.ts`](tools/ctops.ts)) |
| Conditions | C-POIRE 0.3: 37 named ways C goes wrong, each bound to a detector |
| Prover | CBMC 6.11, bit-precise |
| Version | **0.0.1** |
| Platform | macOS, Apple clang 21 |

## Quick start

You need macOS with Apple clang 21 (Xcode command line tools), [Bun](https://bun.sh) 1.4, and from Homebrew: CBMC, lld (for the wasm builds) and clang-format.

```sh
brew install cbmc lld clang-format
git clone https://github.com/VirtualMachinist/carat && cd carat
```

Build, check and prove:

```sh
make && ./build/service                  # the example service, native, tasks tier
bun tools/carat.ts check                 # every rule over every module
bun tools/carat.ts bounds ratelimit_take # declared against measured
bun tools/carat.ts prove ratelimit       # CBMC: laws, invariants, totality
bun test                                 # fixtures every rule must catch
make gate                                # the whole C-TOPS gate
```

The first `make gate` on a fresh clone runs law mutation from scratch and takes about 12 minutes. Later runs reuse every unchanged verdict and take under a minute.

`carat check --json` and `ctops gate --json` emit machine-readable output; each diagnostic is one line of `carat.diagnostic/1`.

## What you get

| | Plain C | Carat |
|---|---|---|
| Integer overflow, bad shifts, narrowing | Undefined behaviour the optimizer may exploit | A trap, every build. Wrapping is spelled `carat_wrap_add_u64` |
| What a function costs | Read the code | `CARAT_COST` ceilings in the header, measured from the IR, with a derivation per call site |
| I/O, clock, environment | Callable from anywhere | Only through capabilities passed as parameters; only `main` grants them |
| Threads | `pthread_create` anywhere | Fork-join `carat_par_for` and scoped `carat_scope`; a raw thread is an error |
| Private fields | A naming convention | `_field` belongs to its module; reads, forging initialisers, casts, `void *` and unions are errors |
| Escape hatches | Inline asm, `_Generic`, pointer-integer casts | Refused inside function bodies unless the construct is on the allowlist |
| Untrusted input | A `char *` like any other | `carat_untrusted_bytes`, readable only inside a total parser |
| Laws | Comments | Predicates in the header, proved by CBMC, graded, and kept fresh by hash |
| A law that says too little | Unnoticed | Law mutation finds behaviour no law pins, with a counterexample |

## How it works

Four rules organise the dialect.

1. **The Datum Rule.** Promises live in the header. Callers are judged by it and never read the callee's body, so changing a habit can never break a caller.
2. **The Modus Rule.** Every power has a declared ceiling and a measured value: allocation, copying, dispatch, synchronisation, traps, authority, concurrency, stack.
3. **The Subset Rule.** Inside function bodies only constructs the inspector models are allowed. An unknown construct is refused, never trusted.
4. **The Evidence Rule.** Every promise carries a grade (`refuted`, `assumed`, `checked`, `proven`). A datum can set a floor, a proof goes stale when either file changes, and the set of promises is itself tested by mutation.

The inspector reads three views of each module:

| View | From | Used for |
|---|---|---|
| LLVM IR | `clang -O0 -emit-llvm` with the trap flags | the call graph, costs, tiers, sinks, annotations |
| JSON AST | `clang -ast-dump=json` | privacy, forgery, the subset, C-POIRE rules |
| Text AST | `clang -ast-dump` | datum hashes, because the JSON dump drops `annotate` strings |

`carat prove` writes a C driver per claim. States come from the module's own generator, so proofs range over values a program can reach. Every driver ends in an assertion that must fail: if it passes, the assumptions contradicted each other and the claim is graded `assumed`, never `proven`.

`carat spec` mutates each habit one operator at a time. CBMC first asks whether any claim notices the mutant. If none does, it runs the original and the mutant side by side on the same inputs, comparing what the datum can observe. A difference with every claim intact is a **spec gap**: a promise nobody wrote down. On its first run it found fifteen, in five functions of this repository's own examples.

<a id="agent-use"></a>

## Agent use

Carat was built to be written by agents and checked by machines.

- **One reference.** [`docs/REFERENCE.md`](docs/REFERENCE.md) plus the three dialect headers come to 15.1 KB. It is the whole contract an agent needs.
- **Diagnostics that repair.** Every error names its rule and carries a `patch`. With `--json`, each line is a `carat.diagnostic/1` object a harness can feed straight back.
- **Weakening is visible.** Raising a ceiling or loosening a law changes the datum's hash and shows in `carat datum diff`, so an agent cannot quietly buy a green build.
- **Measured cold start.** Given only the reference and a task, Haiku, Sonnet and Opus 5.5 wrote 18 of 18 modules that built, checked and passed hidden tests on the first attempt. They attached laws to 13 of them, some unasked, and 11 of the 13 proved after repair rounds driven by CBMC's counterexamples.

Run the suite yourself with `bun cold/run.ts claude-haiku-5-5` (needs the `claude` CLI). There is no bundled skill yet; the reference and the JSON diagnostics are the interface.

<a id="the-gate"></a>

## The gate

`make gate` runs C-TOPS 0.2. A layer that did not run is never reported as a pass, and an empty result is a failure.

| # | Layer | Passes when |
|---|---|---|
| 1 | hygiene | the toolchain matches its pin; every file is in `clang-format` layout |
| 2 | build | every module builds at `-O2` with the pinned warnings, `-Werror` and every trap |
| 3 | tests | every module's test passes under ASan and UBSan, no recovery |
| 4 | coverage | every module meets its class's line floor |
| 5 | crap | no function above its class's change-risk cap; `if (…) goto cleanup;` costs nothing |
| 6 | mutation | no unexplained surviving mutant; every mutant runs under ASan |
| 7 | memory | the clang static analyzer reports nothing |
| 8 | parity | the same results at `-O0`, `-O2` and `-O3` |
| 9 | thread | ThreadSanitizer is clean where the class requires it |
| 10 | evidence | no claim refuted |
| 11 | spec | no spec gap; every "equivalent" mutation acknowledgement survives CBMC |
| 12 | fuzz | tier 2, not mapped yet |
| ★ | laws | each of 39 laws reads its own evidence; none refuses |

Each law guards one condition from [C-POIRE](poire/C-POIRE.md) and names its reader. Four conditions are guidance only and are always reported as not evaluated.

<a id="evidence"></a>

## Evidence

Every number comes from a command in this repository.

| Experiment | Result |
|---|---|
| The gate on this repository | **Pass.** 13 layers, 39 laws; 33 claims: 28 proven, 5 checked; 139 mutants: 116 killed, the rest acknowledged or not viable. 755 s cold, 45 s warm |
| Law mutation, first run | 15 spec gaps in five functions, each with a counterexample. Four laws written; gaps fell to 0 |
| Subset fixtures | Inline asm, statement expressions, `_Generic`, computed goto and pointer-integer casts each refused; byte views and sugar macros pass |
| Forgery rounds | Two rounds against the earlier denylist got 6 of 6, then 3 of 3, past it before each patch. The allowlist replaced it |
| Cold start | 18/18 first-pass green across three model sizes, median one attempt |
| Proof speed | One law went from over ten minutes to 0.24 s by changing time to seconds plus nanoseconds |
| Modi | One source builds native, and wasm32 with zero imports; the pure build is bit-identical to native |

The account, with every defect found along the way, is in [§14 of the specification](docs/CARAT.md).

<a id="limits"></a>

## Limits

- **Use after free across files is not covered.** A `str8` view into a `bytebuf` goes stale when the buffer grows, and nothing stops a caller keeping it. Generational handles are designed, not built.
- **Race freedom is tested, not proven.** Tiers say which primitives are reachable; ThreadSanitizer looks for races.
- **Soundness is by allowlist.** Every guarantee holds for code the inspector accepts. Blind forgery rounds against the allowlist are the next experiment.
- **Proofs carry no certificates.** "Proven" means CBMC 6.11 found no counterexample.
- **Law mutation is bounded.** "Equivalent" means equal for lengths up to 8. In this repository 29 of 85 mutants are undecided, mostly timeouts in `histo` and `bytebuf_join`; undecided is reported as undecided.
- **One label.** `carat_untrusted_bytes` exists; generic labels need a type system C lacks.
- **macOS and Apple clang 21 only**, for now.

<a id="status"></a>

## Status

`0.0.1` is a working prototype and a specification under review. The roadmap, in the order each item settles something:

1. Blind forgery rounds against the subset
2. Generational handles at the datum boundary
3. `-fbounds-safety` with `__counted_by` (available in Apple clang 21)
4. libclang through Bun FFI in place of AST dumps
5. A wasm parity build and a fuzz layer
6. Signed datum locks, then certified proofs

## Documentation

| Document | What it is |
|---|---|
| [docs/CARAT.md](docs/CARAT.md) | The 0.0.1 specification: rules, dialect, cost model, prover, law mutation, rule codes, roadmap |
| [poire/C-POIRE.md](poire/C-POIRE.md) | C-POIRE 0.3: the condition catalog and its cures, as gated code |
| [tops/C-TOPS.md](tops/C-TOPS.md) | C-TOPS 0.2: the gate protocol |
| [docs/REFERENCE.md](docs/REFERENCE.md) | The agent-facing reference |
| [CASE.md](CASE.md) | The original counter-brief to the Hedron language sketch, filed under the codename Calx |

## Repository layout

```text
include/      the dialect (carat.h), capabilities, structured tasks
src/          the trusted runtime: 102 lines
examples/     gated modules: ratelimit, port, str8, arena, bytebuf, histo, gate, main
tools/        carat.ts (the inspector), ctops.ts (the gate)
tests/        a test per module, and the fixture suite (neg.test.ts)
neg/          false promises, forgeries and subset escapes every rule must catch
tops/         laws.yaml, class profiles, the C-TOPS protocol
poire/        the C-POIRE catalog
evidence/     the proof ledger and the law-mutation cache
cold/         the cold-start suite and its results
experiments/  datum, mutant, latency and gate-teeth experiments
web/          the web and pure modi (wasm32)
```

## Contributing

A change is done when `make gate` passes. Run `bun test` for the fixtures and `bun tools/carat.ts check` for the rules while you work. A new rule needs a fixture in `neg/` that it catches and a control that it lets through. A new law goes in the datum, beside the function it pins.

Reviews that break something are the most useful kind. §20 of the [specification](docs/CARAT.md) lists what to attack first.
