```c sumsq.h
/* sumsq.h: sum of squares, computed in parallel (datum). */
#ifndef SUMSQ_H
#define SUMSQ_H

#include "carat.h"

/* Returns the exact sum of xs[i] * xs[i] for i in [0, n).
 * Preconditions: every xs[i] < 65536 and n <= 1 << 20, so each square is
 * < 2^32 and the sum is < 2^52 (no overflow).
 * The work is split into 8 fixed chunks over carat_par_for; each chunk writes
 * only its own partial, and the partials are added in index order, so the
 * result does not depend on scheduling. xs may be nullptr when n == 0. */
uint64_t sumsq_parallel(const uint32_t *xs, size_t n) CARAT_CONCURRENCY("parallel") CARAT_USES("")
    CARAT_COST("copy=0,sync=0");

/* ---- Laws ---- */

/* Each in-range square fits in 32 bits, so 2^20 of them fit in 52 bits. */
static inline bool law_sumsq_square_fits(uint32_t x) CARAT_LAW("proposed") {
  if (x >= UINT32_C(65536)) return true;
  return (uint64_t)x * (uint64_t)x <= (uint64_t)UINT32_MAX;
}

/* The empty sum is zero. */
static inline bool law_sumsq_empty(void) CARAT_LAW("proposed") {
  return sumsq_parallel(nullptr, 0) == 0;
}

/* One element: its square. */
static inline bool law_sumsq_single(uint32_t x) CARAT_LAW("proposed") {
  if (x >= UINT32_C(65536)) return true;
  return sumsq_parallel(&x, 1) == (uint64_t)x * (uint64_t)x;
}

/* Two elements: the sum of both squares. */
static inline bool law_sumsq_pair(uint32_t a, uint32_t b) CARAT_LAW("proposed") {
  if (a >= UINT32_C(65536) || b >= UINT32_C(65536)) return true;
  uint32_t xs[2] = {a, b};
  return sumsq_parallel(xs, 2) == (uint64_t)a * (uint64_t)a + (uint64_t)b * (uint64_t)b;
}

/* Nine elements span every chunk, one of them twice. */
static inline bool law_sumsq_nine(uint32_t a, uint32_t b) CARAT_LAW("proposed") {
  if (a >= UINT32_C(65536) || b >= UINT32_C(65536)) return true;
  uint32_t xs[9] = {a, b, a, b, a, b, a, b, a};
  uint64_t aa = (uint64_t)a * (uint64_t)a;
  uint64_t bb = (uint64_t)b * (uint64_t)b;
  return sumsq_parallel(xs, 9) == 5u * aa + 4u * bb;
}

#endif /* SUMSQ_H */
```
```c sumsq.c
/* sumsq.c: sum of squares, computed in parallel (habit). */
#include "sumsq.h"

#include "carat_task.h"

/* An enum constant, not constexpr: the prover's C front end parses enums. */
enum { sumsq_chunks_ = 8 };

typedef struct {
  const uint32_t *xs;
  size_t n;
  uint64_t partial[sumsq_chunks_];
} sumsq_job_;

/* Chunk i covers [lo, hi): the first (n % 8) chunks take one extra element.
 * With i < 8 and base = n / 8, i * base <= n, so nothing overflows. */
static void sumsq_chunk_(size_t i, void *ctx) {
  sumsq_job_ *j = ctx;
  size_t chunks = (size_t)sumsq_chunks_;
  size_t base = j->n / chunks;
  size_t rem = j->n % chunks;
  size_t lo = i * base + (i < rem ? i : rem);
  size_t hi = lo + base + (i < rem ? (size_t)1 : (size_t)0);

  uint64_t s = 0;
  for (size_t k = lo; k < hi; k++) {
    uint64_t x = j->xs[k];
    s += x * x;
  }
  j->partial[i] = s;
}

uint64_t sumsq_parallel(const uint32_t *xs, size_t n) {
  sumsq_job_ j = {.xs = xs, .n = n, .partial = {0}};
  size_t chunks = (size_t)sumsq_chunks_;
  carat_par_for(chunks, sumsq_chunk_, &j);

  uint64_t total = 0;
  for (size_t i = 0; i < chunks; i++) {
    total += j.partial[i];
  }
  return total;
}
```
