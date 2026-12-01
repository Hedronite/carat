/* carat.h: the Carat dialect, as one header.
 *
 * Carat 0.0.1: Datum Habitus as a dialect and a set of conventions for C23,
 * not a new language. Specification: docs/CARAT.md.
 *
 *   datum  = a module's header (name.h): its declared surface, hashed and locked.
 *   habit  = a module's implementation (name.c): grown from the datum.
 *   modus  = every power has a declared measure, checked by `carat`.
 *
 * Every macro here is an attribute or a static assertion. Under any compiler
 * other than clang the annotations vanish and the file is plain C23; the
 * checker (tools/carat.ts) reads them from clang's IR and AST.
 */
#ifndef CARAT_H
#define CARAT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#if defined(__clang__)
#define CARAT_A_(s) __attribute__((annotate(s)))
#else
#define CARAT_A_(s)
#endif

/* ---- Measures (the Modus Rule): ceilings for powers, floors for guarantees ---- */

/* Cost ceiling, e.g. CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0"). Default: unbounded. */
#define CARAT_COST(spec) CARAT_A_("carat:cost:" spec)
/* Authority ceiling, e.g. CARAT_USES("clock,out"). Default: none. */
#define CARAT_USES(caps) CARAT_A_("carat:uses:" caps)
/* Concurrency ceiling: sequential < parallel < tasks < shared < atomic. Default: tasks. */
#define CARAT_CONCURRENCY(tier) CARAT_A_("carat:concurrency:" tier)
/* Trap ceiling: the function never traps. Graded by `carat prove`. */
#define CARAT_TOTAL CARAT_A_("carat:total")
/* Every call cycle is absent (or carries a measure). */
#define CARAT_STACK_BOUNDED CARAT_A_("carat:stack:bounded")

/* ---- Promises ---- */

#define CARAT_OBSERVER CARAT_A_("carat:observer")
/* Laws and invariants are pure predicates in the datum. Status: accepted | proposed. */
#define CARAT_LAW(status) CARAT_A_("carat:law:" status)
#define CARAT_INVARIANT CARAT_A_("carat:invariant")
/* Builds an arbitrary reachable value through the module's public API, from
 * nondeterministic inputs. The prover uses it instead of assuming the
 * invariant, so proofs range over states the program can actually reach. */
#define CARAT_GENERATOR CARAT_A_("carat:generator")
/* Evidence floor for the module, e.g. CARAT_EVIDENCE_FLOOR("law=proven,invariant=proven"). */
#define CARAT_EVIDENCE_FLOOR(spec) _Static_assert(1, "carat:floor:" spec)

/* ---- Boundaries (trusted, declared, never traversed by the checker) ---- */

#define CARAT_CAPABILITY(name) CARAT_A_("carat:capability:" name)
#define CARAT_LIB(tier) CARAT_A_("carat:lib:" tier)

/* The one exit from the Untrusted label. A parser must also be CARAT_TOTAL. */
#define CARAT_PARSER CARAT_A_("carat:parser")

/* ---- Labels ---- */

/* Bytes that arrived from outside the program. Its fields are readable only
 * inside a CARAT_PARSER function (rule CARAT-LABEL-001). */
typedef struct {
  const uint8_t *_bytes;
  size_t _len;
} carat_untrusted_bytes;

static inline carat_untrusted_bytes carat_untrusted(const uint8_t *p, size_t n) {
  return (carat_untrusted_bytes){._bytes = p, ._len = n};
}

/* ---- Time (Hedron §9.2) ----
 * Seconds plus nanoseconds, the shape of struct timespec. A single uint64 of
 * nanoseconds needs a 64-bit division for whole seconds, and bit-precise
 * provers spend minutes on that division (CASE.md, E2); this shape needs none. */

typedef struct {
  uint64_t sec;
  uint32_t nsec; /* < CARAT_NS_PER_SEC */
} carat_instant;
typedef carat_instant carat_duration;
#define CARAT_NS_PER_SEC UINT32_C(1000000000)

static inline bool carat_instant_valid(carat_instant t) { return t.nsec < CARAT_NS_PER_SEC; }

/* Instant - Instant saturates at zero; it never traps. */
static inline carat_duration carat_since(carat_instant now, carat_instant then) {
  if (now.sec < then.sec || (now.sec == then.sec && now.nsec <= then.nsec))
    return (carat_duration){0, 0};
  if (now.nsec >= then.nsec) return (carat_duration){now.sec - then.sec, now.nsec - then.nsec};
  return (carat_duration){now.sec - then.sec - 1, now.nsec + (CARAT_NS_PER_SEC - then.nsec)};
}

/* Instant + whole seconds: checked (a guard). */
static inline carat_instant carat_add_secs(carat_instant t, uint64_t s) {
  t.sec += s;
  return t;
}

/* Instant + nanoseconds (< 1 s): checked (a guard); traps if ns >= CARAT_NS_PER_SEC. */
static inline carat_instant carat_add_ns(carat_instant t, uint32_t ns) {
  if (ns >= CARAT_NS_PER_SEC) __builtin_trap();
  uint32_t n = t.nsec + ns;
  if (n >= CARAT_NS_PER_SEC) {
    t.sec += 1;
    n -= CARAT_NS_PER_SEC;
  }
  t.nsec = n;
  return t;
}

/* ---- Arithmetic. Plain + - * on unsigned types TRAP in a Carat build
 * (-fsanitize=unsigned-integer-overflow,... -fsanitize-trap=all), and every
 * trap site counts as a guard. Wrapping and saturation are spelled out. ---- */

static inline uint32_t carat_sat_add_u32(uint32_t a, uint32_t b) {
  uint32_t r;
  return __builtin_add_overflow(a, b, &r) ? UINT32_MAX : r;
}
static inline uint32_t carat_sat_mul_u32(uint32_t a, uint32_t b) {
  uint32_t r;
  return __builtin_mul_overflow(a, b, &r) ? UINT32_MAX : r;
}
/* Wrapping is never implicit: it is spelled (Hedron's `+%`, `*%`). */
static inline uint64_t carat_wrap_add_u64(uint64_t a, uint64_t b) {
  uint64_t r;
  (void)__builtin_add_overflow(a, b, &r);
  return r;
}
static inline uint64_t carat_wrap_mul_u64(uint64_t a, uint64_t b) {
  uint64_t r;
  (void)__builtin_mul_overflow(a, b, &r);
  return r;
}
static inline uint32_t carat_min_u32(uint32_t a, uint32_t b) { return a < b ? a : b; }

#endif /* CARAT_H */
