---
title: "C-POIRE"
subtitle: "Healthy C23, written by agents, held by Carat and C-TOPS"
type: foundry-doc
status: draft-for-review
version: 0.3.0
supersedes: "0.2.0 (repo, 2026-11-30); 0.1 (the Google doc 'C-POIRE: Autonomous Agents and the Craft of C')"
domain: foundry
created: "2026-11-30"
updated: "2026-12-01"
owner: "Evan Pincham"
author: "Claude Code (Opus 5.5, Halo copilot, castle)"
acceptance: human
frame: "[[foundry/datum-habitus/POIRE-TOPS]] 0.1.1"
dialect: "[[foundry/Carat/Carat-v0.0.1]]"
kit: "[[foundry/Carat/C-TOPS-v0.2.0]]"
repository: "https://github.com/VirtualMachinist/carat (poire/C-POIRE.md mirrors this note)"
cross_refs:
  - "[[foundry/datum-habitus/Go-POIRE-v0.2.0]]"
  - "[[foundry/datum-habitus/Rust-POIRE-v0.2.0]]"
tags: [poire, poire-tops, c, c23, carat, c-tops]
---

> **Mirror.** Copied from the Atrium vault note `foundry/Carat/C-POIRE-v0.3.0.md`, which is the source of truth (2026-12-01). Edit the vault first, then copy here. `[[wikilinks]]` point at vault notes.

# C-POIRE 0.3

C is the language where a passing test proves least. The optimizer assumes undefined behavior never happens, so code that works at `-O0` can be deleted at `-O2`. C-POIRE names what healthy C23 looks like and the conditions that make it sick, most of all in code an agent wrote. Carat is where the cures live as conventions. C-TOPS is where each condition meets its detector.

The document follows the POIRE-TOPS frame: five pillars, each failing by deficiency or by excess; one condition record per sickness; every cure an excerpt from code that passes the gate. Version 0.1 described the conditions. Version 0.2 bound each one to a reader. Version 0.3 closes the escape hatches by allowlist and adds the condition no test can see: a promise that was never written.

## 1. The five pillars in C

Precedence is the frame's: **R, then I, then E, then O, then P.**

| Pillar | The question in C | Deficiency | Excess |
|---|---|---|---|
| **R** Refined | Can the program reach undefined behavior, a forbidden state, or a state its promises do not describe? | Unchecked arithmetic, pointers formed out of bounds, punned types, `p = realloc(p, n)`, ambient I/O, laws that say too little | Annotation sprawl: a ceiling on every helper, a law per getter |
| **I** Idiomatic | Does it read as C23 at the declared floor? | `NULL`, `#define` constants, K&R habits, unhygienic macros, unguarded headers | C23 features no compiler on the target supports |
| **E** Elegant | Is anything left that could be removed? | Exposed struct guts, branch forests, global helpers | Functions split to please a metric (the scar) |
| **O** Optimal | Is the resource shape right? | Quadratic `strlen` loops, padding bloat, unbounded growth | Hand-packed layouts no measurement asked for |
| **P** Performant | Is the declared hot path fast, by measurement? | Per-object `malloc` in a hot loop, alias-blocked loops | `restrict`, SIMD and arenas off the hot path |

## 2. The condition catalog

Thirty-seven conditions, each with its law in `tops/laws.yaml` and the reader that judges the law. Two more laws (C-90, C-91) guard the checker itself. A condition whose reader is `judgment` is guidance: no report counts it as checked.

### R: Refined

| id | Condition | Signs | Law | Reader |
|---|---|---|---|---|
| CC-01 | Silent integer UB | `x + 100 < x`, `1 << 31`, an unchecked `-` on unsigned | C-01 | UBSan in the tests; traps in every build |
| CC-02 | Null dereference | a dereference before the check, a check the optimizer deleted | C-02 | clang static analyzer (`core.NullDereference`) |
| CC-03 | Uninitialized read | a struct read before every field is set | C-03 | `-Wuninitialized` under `-Werror` |
| CC-04 | Type punning through pointers | `(struct hdr *)buf`, `*(uint32_t *)&f` | C-04 | `CARAT-ALIAS-001` |
| CC-05 | The realloc clobber | `p = realloc(p, n)` | C-05 | `CARAT-MEM-001` |
| CC-06 | Use after free; stale interior pointer | an index or pointer kept across a `realloc` | C-06 | ASan in the tests and in every mutant |
| CC-07 | Leak or double free on an error path | an early `return` that skips a `free` | C-07 | clang static analyzer (`unix.Malloc`) |
| CC-08 | Size arithmetic that wraps | `malloc(count * sizeof *p)` | C-08 | `CARAT-MEM-002`, plus the traps |
| CC-09 | Banned legacy functions | `gets strcpy strcat sprintf vsprintf strncpy atoi alloca` | C-09 | `CARAT-BAN-001` (fortified variants included) |
| CC-10 | Stack allocation of run-time size | a VLA, `alloca` | C-10 | `-Wvla`, `CARAT-BAN-002` |
| CC-11 | `volatile` as synchronization | `volatile bool done` shared by threads | C-11 | `CARAT-CONC-003` |
| CC-12 | Data race | two threads, one location, no order | C-12 | TSan (thread layer) |
| CC-13 | Ambient authority | `printf`, `fopen`, `time`, `getenv` in a module | C-13 | `CARAT-AUTH-001/002/003` |
| CC-14 | Untrusted input used before parsing | a read of request bytes outside a parser | C-14 | `CARAT-LABEL-001`, `CARAT-PARSE-001` |
| CC-15 | A thread with no owner | a bare `pthread_create` | C-15 | `CARAT-CONC-002` |
| CC-16 | Laundering and escape hatches (PX-01) | a cast, `void*`, union or second prototype that forges a private value; inline asm, `_Generic`, statement expressions, pointer-integer casts | C-16 | `CARAT-ALLOW-001/002`, `CARAT-PRIV-001…005`, `CARAT-LINK-002` |
| CC-17 | A declared measure broken | `alloc=0` on a path that allocates | C-17 | `CARAT-COST-001`, `CARAT-CONC-001`, `CARAT-STACK-001` |
| CC-18 | An evidence floor unmet | a law below its floor, or stale | C-18 | `CARAT-EVID-001` |
| CC-19 | A foreign function with no datum | a libc call outside the types table | C-19 | `CARAT-FFI-001` |
| CC-28 | A refuted promise | a law, invariant or `total` with a counterexample | C-28 | CBMC (evidence layer) |
| CC-29 | **A missing promise** | a mutant that changes what a public function returns or leaves behind while every law, invariant and totality claim still holds | C-29 | CBMC (spec layer), soft |

### I: Idiomatic

| id | Condition | Signs | Law | Reader |
|---|---|---|---|---|
| CC-20 | Unhygienic or heavy macro | `#define SCALE(x) x * 4`; a statement macro without `do { } while (0)`; a datum macro with control flow, assignment or `##` | C-20 | `CARAT-MACRO-001`, `CARAT-HDR-004` |
| CC-21 | Header pollution | no include guard; a helper with external linkage | C-21 | `CARAT-HDR-001`, `CARAT-NAME-001`, `-Wmissing-prototypes` |
| CC-22 | A feature-test macro after an include | `#define _POSIX_C_SOURCE` below `#include <stdio.h>` | C-22 | `CARAT-HDR-002` |
| CC-23 | Stale floor (PX-04) | `NULL`, `#define` constants, `_Static_assert` | C-23 | `CARAT-I-001` (soft) |
| CC-24 | An LP64 assumption | `long` in a datum | C-24 | `CARAT-I-002` (soft) |
| CC-25 | Lax flags | a build without the pinned warnings and traps | C-25 | the build layer compiles with the pins itself |
| CC-26 | A non-exhaustive switch | `default:` hiding a new enum case | C-26 | `-Wswitch-enum` |
| CC-27 | A datum that changes under flags | `#if` in a header | C-27 | `CARAT-HDR-003` |

### E, O, P

| id | Condition | Law | Reader |
|---|---|---|---|
| CC-30 | Exposed struct guts | C-30 | `CARAT-PRIV-001` |
| CC-31 | Change risk: complexity without coverage | C-31 | CRAP per function, `if (…) goto cleanup;` weighs 0 |
| CC-32 | Ceremony and scars (PX-05, PX-06) | C-32 | judgment |
| CC-40 | Quadratic rescans (PX-07) | C-40 | `CARAT-O-001` (soft) |
| CC-41 | Padding bloat in datum structs | C-41 | judgment |
| CC-42 | Unbounded growth (PX-08) | C-42 | judgment |
| CC-50 | A hot path that allocates | C-50 | `CARAT-COST-001` on the declared ceiling |
| CC-51 | Speculative performance (PX-09) | C-51 | judgment |

Four conditions are guidance only: CC-32, CC-41, CC-42 and CC-51. Every C-TOPS report lists them as `not-evaluated`.

## 3. Condition record: CC-29, a missing promise

The frame asks for a full record on a new condition. This is the one 0.3 adds.

**Diagnosis.** Every test passes and every law proves, and the code is still wrong in a way no promise mentions. The 2026-11-30 gate-teeth run planted an arena that refused 3-byte blocks. It passed tests, coverage, CRAP, mutation, the analyzer and every proof, because no law said a block that fits must be granted.

**Prognosis.** The condition grows wherever laws are written to be provable rather than to pin behavior. Agents are prone to it: a law that restates a precondition proves quickly and promises little.

**Signs.** A public function with only `CARAT_TOTAL` and no law. A law of the form "if it succeeds, something weak holds". A mutation survivor acknowledged as "equivalent" by a human.

**Detector.** The C-TOPS spec layer. For each mutant, CBMC first re-runs the module's claims against it. If none fails, CBMC runs the original and the mutant side by side on the same generated inputs and compares what the datum can observe: return values, observers, buffers. A difference is a counterexample and the condition is present.

**Cure.** Write the law the counterexample shows is missing. On its first run the detector found fifteen such mutants in five functions of the example modules. The arena's law now reads:

```c
/* An allocation succeeds exactly when align is a power of two and the block,
 * placed at the first offset at or after the used mark that is a multiple of
 * align, fits. Alignment is relative to the storage: storage passed to
 * arena_init must itself be aligned to the largest align a caller asks for. */
static inline bool law_arena_alloc_exact(arena a, size_t size, size_t align) CARAT_LAW("proposed") {
  size_t used = arena_used(&a), cap = arena_cap(&a), start = 0;
  bool fits = align != 0 && (align & (align - 1)) == 0 && !ckd_add(&start, used, align - 1);
  if (fits) {
    start &= ~(align - 1);
    fits = start <= cap && size <= cap - start;
  }
  void *p = arena_alloc(&a, size, align);
  return fits ? p != nullptr && arena_used(&a) == start + size
              : p == nullptr && arena_used(&a) == used;
}
```

Writing it surfaced a fact the code never said: `arena_alloc` aligns the offset, not the address. The comment now says so.

**Guard against the excess.** A law that restates the habit line for line pins behavior and adds nothing a reader can check by eye. Prefer a law in terms of observers and inputs, stated as the caller would state the contract.

**Severity.** Soft. A gap may be acknowledged in `c-tops.yaml` with a reason and an expiry, like a mutation survivor.

## 4. Cures, as gated code

Each excerpt is taken from `examples/`, which passes C-TOPS on every change: tests under ASan and UBSan, mutation, the static analyzer, CBMC proofs, and law mutation.

**CC-08 and CC-04: checked sizes, no punning.** The arena takes caller storage, checks alignment, adds with `ckd_add`, and never forms a pointer outside the block. CBMC proves `arena_alloc` total over every state `arena_generate` can reach, which includes that its `memset` stays inside the storage.

```c
void *arena_alloc(arena *a, size_t size, size_t align) {
  if (align == 0 || (align & (align - 1)) != 0) return nullptr;
  size_t aligned = 0;
  if (ckd_add(&aligned, a->_offset, align - 1)) return nullptr;
  aligned &= ~(align - 1);
  if (aligned > a->_cap || size > a->_cap - aligned) return nullptr;
  uint8_t *p = a->_base + aligned;
  a->_offset = aligned + size;
  return memset(p, 0, size);
}
```

**CC-05: realloc through a temporary.** On failure the buffer is unchanged and nothing leaks.

```c
  void *tmp = realloc(b->_data, cap); /* never p = realloc(p, n): C-POIRE CC-05 */
  if (!tmp) return BYTEBUF_NO_MEMORY;
  b->_data = tmp;
  b->_cap = cap;
```

**CC-07: single-exit cleanup.** Every path frees the scratch buffer; ownership moves to `*out` only after every step succeeded. The CRAP rule gives each `if (…) goto cleanup;` a weight of zero, so the cure is never charged as complexity.

```c
bytebuf_error bytebuf_join(bytebuf *out, const str8 *parts, size_t n, str8 sep) {
  bytebuf_error e = BYTEBUF_OK;
  bytebuf scratch = {0};
  for (size_t i = 0; i < n; i++) {
    if (i > 0 && (e = bytebuf_append(&scratch, sep)) != BYTEBUF_OK) goto cleanup;
    if ((e = bytebuf_append(&scratch, parts[i])) != BYTEBUF_OK) goto cleanup;
  }
  bytebuf_free(out);
  *out = scratch;
  scratch = (bytebuf){0};
cleanup:
  bytebuf_free(&scratch);
  return e;
}
```

**CC-16: a byte view, not a reinterpretation.** The subset allows a written cast from `T *` to a byte pointer, for hashing or `memcpy`. It refuses a cast between unrelated struct pointers and every pointer-integer cast.

```c
const uint8_t *bytes = (const uint8_t *)&header;  /* allowed: a byte view */
uint32_t magic;
memcpy(&magic, bytes, sizeof magic);               /* the cure for CC-04 */
```

**CC-20: a datum macro is sugar.** `STR8` must be a macro (it takes `sizeof` of a literal) and expands to a compound literal; `ARENA_PUSH_ARRAY` carries a type and expands to a cast call. Anything heavier is a `static inline` function.

```c
#define STR8(lit) ((str8){.data = (const uint8_t *)(lit), .len = sizeof(lit) - 1})
#define ARENA_PUSH_ARRAY(a, T, n) ((T *)arena_alloc_array((a), (size_t)(n), sizeof(T), alignof(T)))
```

## 5. Memory safety: what is enforced and what is encouraged

C-POIRE does not make C memory-safe. It narrows the ways memory goes wrong and puts a reader on each.

1. **Enforced by the build:** integer overflow, wrap, shift and truncation trap; indexing a fixed array out of bounds traps.
2. **Enforced by proof**, for every function marked `CARAT_TOTAL`: no out-of-bounds access, no invalid pointer, no overflow, over every state the module's generator can reach.
3. **Enforced by the gate:** the static analyzer (leaks, double free, use after free, null dereference within a file) must report zero; every test and every mutant runs under ASan and UBSan.
4. **Enforced by the subset:** no pointer-to-integer or integer-to-pointer casts, no reinterpretation of one struct as another, no inline assembly.
5. **Encouraged by convention:** memory lives in owners (an arena, a `bytebuf`), views are `str8` slices passed by value, allocation goes through `ckd_*` arithmetic, cleanup is single-exit, and every owner of heap memory has a generator. These shapes are what the proofs, the analyzer and law mutation handle well; a raw pointer graph is what none of them handles.
6. **Not covered:** use after free across files and through stored pointers. A `str8` view into a `bytebuf` is stale once the buffer grows. Closing it needs ownership typing or generational handles ([[foundry/Carat/Carat-v0.0.1]] §16).

## 6. What changed from 0.2

- **CC-16 closes by allowlist.** Inside a habit's function bodies only modelled node kinds and cast kinds are accepted (`CARAT-ALLOW-001/002`). The denylist rules stay as the specific diagnosis for private types.
- **CC-20 covers datum macros.** A macro in a header may only expand to a call or a compound literal (`CARAT-HDR-004`).
- **CC-29 is new**, with its record in §3 and a detector no earlier POIRE had: law mutation.
- **The examples gained four laws** that CC-29's detector showed were missing (`str8_eq`, `str8_has_prefix`, `arena_alloc`, `bytebuf_append`) and a generator for `bytebuf`.
- **Renamed.** The dialect's codename Calx is now Carat; every rule code is `CARAT-*`.

Filed 2026-12-01 with C-TOPS 0.2.0 and Carat 0.0.1. Examine the condition before the cure.
