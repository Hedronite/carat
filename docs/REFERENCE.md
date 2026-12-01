# Carat reference (for agents)

Carat is C23 plus one header of annotations, a strict build and a checker (`carat check`). A file that obeys it is still C.

## Modules
- A module is `name.h` (the **datum**: types, signatures, measures, laws) and `name.c` (the **habit**: bodies).
- Every public identifier starts with `name_` (types, functions, enum constants in UPPER: `NAME_...`). Every function not in the header is `static`.
- `name.h` starts with an include guard and `#include "carat.h"`.
- Struct fields that start with `_` are private: only `name.c` may read or write them. Other modules call observers.

## Measures (annotations after the declarator, in the header)
| Write | Means | Default when absent |
|---|---|---|
| `CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0")` | ceilings on heap allocations, variable-length memcpy, indirect calls, sync ops reachable from the function | unbounded |
| `CARAT_USES("out,clock")` | capabilities the function may reach | none: `uses []` |
| `CARAT_CONCURRENCY("sequential")` | ceiling: `sequential < parallel < tasks < shared < atomic` | `tasks` |
| `CARAT_TOTAL` | never traps (proved by `carat prove`) | may trap |
| `CARAT_STACK_BOUNDED` | no recursion, no indirect calls reachable | - |
| `CARAT_PARSER` | the one exit from `carat_untrusted_bytes`; must also be `CARAT_TOTAL` | - |

Example: `bool q_push(q *s, uint32_t v) CARAT_TOTAL CARAT_COST("alloc=0") CARAT_CONCURRENCY("sequential");`

## Arithmetic (the build traps)
- `+ - * << /` on any integer type **trap** on overflow, underflow, wrap, divide by zero, and implicit narrowing. Check before you subtract; bound before you multiply.
- Wrapping or saturation is spelled: `carat_wrap_add_u64(a,b)`, `carat_wrap_mul_u64(a,b)`, `carat_sat_add_u32`, `carat_sat_mul_u32`, `carat_min_u32`.
- Truncation is spelled with a mask and a cast: `(uint8_t)(x & 0xFFu)`. `-Wconversion -Werror` is on: every narrowing needs an explicit cast.
- No VLAs. No recursion where `CARAT_STACK_BOUNDED` is declared.

## Authority: no ambient authority
- Never call libc I/O, clock, env, process, network or random functions (`printf`, `puts`, `fopen`, `write`, `time`, `getenv`, `rand`, ...). Allowed libc: `memcpy memmove memset memcmp memchr strlen strnlen strcmp strncmp snprintf qsort bsearch malloc calloc realloc free`.
- Effects go through capabilities from `carat_cap.h`, passed as parameters:
  - `void carat_out_write(carat_cap_out o, const char *s, size_t n);` (uses `out`)
  - `void carat_out_u64(carat_cap_out o, const char *label, uint64_t v);` (uses `out`)
  - `carat_instant carat_clock_now(carat_cap_clock c);` (uses `clock`)
- Only `main` may call `carat_grant_out()` / `carat_grant_clock()`.

## Untrusted input
- `typedef struct { const uint8_t *_bytes; size_t _len; } carat_untrusted_bytes;` Build one with `carat_untrusted(p, n)`.
- Its fields `_bytes`, `_len` may be read **only inside a function declared `CARAT_PARSER CARAT_TOTAL`**. The parser returns a closed error enum and writes the plain value through an out-pointer.

## Concurrency (`carat_task.h`): no raw threads
- `void carat_par_for(size_t n, carat_index_fn fn, void *ctx);` with `typedef void (*carat_index_fn)(size_t i, void *ctx);`: fork-join; tier `parallel`. Each `i` writes only its own slot; combine slots afterwards in order.
- `carat_scope s; carat_scope_open(&s, limit); if (!carat_scope_spawn(&s, fn, job)) fn(job); carat_scope_close(&s);` with `typedef void (*carat_job_fn)(void *job);`: tier `tasks`. At most `CARAT_SCOPE_MAX` (64) children; `limit` bounds how many run at once. Jobs must stay alive until `carat_scope_close`.
- `pthread_*`, `thrd_*`, `fork` are errors.

## Laws (optional, in the datum)
```c
static inline bool name_invariant(const name_t *x) CARAT_INVARIANT { return /* over observers */; }
static inline bool law_name_something(uint32_t a) CARAT_LAW("proposed") { return /* predicate */; }
```

## The subset (inside function bodies)
- Refused: inline `asm`, statement expressions `({ … })`, `_Generic`, computed `goto *p` and `&&label`, `__builtin_bit_cast`, `va_arg`, blocks, GNU `?:`.
- Casts allowed: integer and floating conversions, `(void)x`, adding `const`, `T *` to a byte pointer (`uint8_t *`, `char *`, `void *`), `void *` to `T *`. Refused: pointer to integer, integer to pointer, `T *` to an unrelated `U *`.
- `CARAT_LIB` functions (the reviewed runtime) are exempt.

## Errors
Fallible functions return a closed enum (`NAME_OK = 0, NAME_...`) marked `[[nodiscard]]`, and write results through out-pointers. No `errno`, no `-1`.

## C-POIRE conventions (checked by `carat check` and the C-TOPS gate)
- **Memory lives in owners.** Use an arena (`arena.h`) for one-lifetime data and a `bytebuf` for growable bytes; pass views as `str8` by value. Free on one path: initialise every handle to an empty value, `goto cleanup` on each failure, move ownership to the out-parameter only after every step succeeded.
- **Sizes:** `ckd_add` / `ckd_mul` (`<stdckdint.h>`) before every allocation size; never `malloc(n * sizeof *p)`.
- **realloc:** `void *tmp = realloc(p, n); if (!tmp) return error; p = tmp;` never `p = realloc(p, n)`.
- **Banned:** `gets strcpy strcat sprintf vsprintf strncpy atoi atol atoll alloca`, VLAs, `volatile` for threads, pointer casts that read one type as another (use `memcpy`).
- **Macros:** prefer `static inline`. A statement macro is `do { … } while (0)`; an expression macro is parenthesized whole; every parameter appears as `(x)`. **In a datum** a macro may only expand to a call (optionally cast) or a compound literal: no statements, control flow, assignment, `#` or `##`.
- **Headers:** an include guard; no `#if` in a datum; feature-test macros above the first `#include`.
- **C23 floor:** `nullptr`, `constexpr`, `static_assert`, `[[nodiscard]]`; fixed-width types in datums, never `long`.
- **Tests:** `tests/<module>_test.c`, a `main` using `CHECK` from `tests/check.h`. Every module has one; the gate runs it under ASan and UBSan, at three optimisation levels, and against mutants.
- **Generators:** a datum may declare `static inline void <mod>_generate(<type> *out, …) CARAT_GENERATOR` that builds a value through the public API. The prover then ranges over reachable states only. A `(uint8_t *p, size_t n)` parameter pair is given real memory of `n` bytes. A type that owns heap memory needs a generator, or its laws cannot be checked against mutants.
- **Laws pin behavior:** the gate mutates your habit and asks CBMC whether any law, invariant or `CARAT_TOTAL` notices. A mutant that changes what a public function returns, or what its observers report, while every claim still holds is a **spec gap**: add the law it shows is missing.
- **The gate:** `bun tools/ctops.ts gate` (or `make gate`) must pass before a change is done.
