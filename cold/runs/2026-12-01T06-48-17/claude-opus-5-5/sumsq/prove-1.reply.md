```c sumsq.h
/* sumsq.h: sum of squares, computed in parallel (datum). */
#ifndef SUMSQ_H
#define SUMSQ_H

#include "carat.h"

/* Returns the exact sum of xs[i] * xs[i] for i in [0, n).
 * Preconditions: every xs[i] < 65536 and n <= 1 << 20, so each square is
 * < 2^32 and the sum is < 2^52 (no overflow).
 * The work is split into 8 fixed chunks over carat_par_for; chunk i computes
 * exactly sumsq_chunk(xs, n, i) into its own slot, and the partials are added
 * in index order, so the result does not depend on scheduling.
 * xs may be nullptr when n == 0. */
uint64_t sumsq_parallel(const uint32_t *xs, size_t n) CARAT_CONCURRENCY("parallel") CARAT_USES("")
    CARAT_COST("copy=0,sync=0");

/* The work of one chunk: the sum of xs[k] * xs[k] over chunk i of 8.
 * Chunks are contiguous and cover [0, n) in order; the first (n % 8) chunks
 * hold one extra element. Returns 0 for i >= 8. Same preconditions as
 * sumsq_parallel. Sequential and dispatch-free: this is what each parallel
 * index runs, so the laws pin the parallel result through it. */
uint64_t sumsq_chunk(const uint32_t *xs, size_t n, size_t i) CARAT_CONCURRENCY("sequential")
    CARAT_USES("") CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_STACK_BOUNDED;

/* ---- Laws ---- */

/* Each in-range square fits in 32 bits, so 2^20 of them fit in 52 bits. */
static inline bool law_sumsq_square_fits(uint32_t x) CARAT_LAW("proposed") {
  if (x >= UINT32_C(65536)) return true;
  return (uint64_t)x * (uint64_t)x <= (uint64_t)UINT32_MAX;
}

/* There are exactly 8 chunks: any index past them holds nothing. */
static inline bool law_sumsq_chunk_past_end(uint32_t a, uint32_t b, size_t i) CARAT_LAW("proposed") {
  if (a >= UINT32_C(65536) || b >= UINT32_C(65536)) return true;
  if (i < 8u) return true;
  uint32_t xs[9] = {a, b, a, b, a, b, a, b, a};
  return sumsq_chunk(xs, 9, i) == 0;
}

/* The empty input: every chunk is empty. */
static inline bool law_sumsq_chunk_empty(size_t i) CARAT_LAW("proposed") {
  return sumsq_chunk(nullptr, 0, i) == 0;
}

/* One element: chunk 0 holds its square, every other chunk is empty. */
static inline bool law_sumsq_chunk_single(uint32_t x, size_t i) CARAT_LAW("proposed") {
  if (x >= UINT32_C(65536) || i >= 8u) return true;
  uint64_t want = i == 0 ? (uint64_t)x * (uint64_t)x : 0u;
  return sumsq_chunk(&x, 1, i) == want;
}

/* Two elements: chunk 0 holds a, chunk 1 holds b, the rest are empty. */
static inline bool law_sumsq_chunk_pair(uint32_t a, uint32_t b, size_t i) CARAT_LAW("proposed") {
  if (a >= UINT32_C(65536) || b >= UINT32_C(65536) || i >= 8u) return true;
  uint32_t xs[2] = {a, b};
  uint64_t want = 0;
  if (i == 0) want = (uint64_t)a * (uint64_t)a;
  if (i == 1) want = (uint64_t)b * (uint64_t)b;
  return sumsq_chunk(xs, 2, i) == want;
}

/* Nine elements: chunk 0 takes the extra element (a, b); chunk i >= 1 takes
 * the single element at index i + 1. */
static inline bool law_sumsq_chunk_nine(uint32_t a, uint32_t b, size_t i) CARAT_LAW("proposed") {
  if (a >= UINT32_C(65536) || b >= UINT32_C(65536) || i >= 8u) return true;
  uint32_t xs[9] = {a, b, a, b, a, b, a, b, a};
  uint64_t aa = (uint64_t)a * (uint64_t)a;
  uint64_t bb = (uint64_t)b * (uint64_t)b;
  uint64_t want = i == 0 ? aa + bb : (((i + 1u) & 1u) == 0u ? aa : bb);
  return sumsq_chunk(xs, 9, i) == want;
}

/* The chunks partition the input: their sum is the whole sum of squares. */
static inline bool law_sumsq_chunks_partition(uint32_t a, uint32_t b) CARAT_LAW("proposed") {
  if (a >= UINT32_C(65536) || b >= UINT32_C(65536)) return true;
  uint32_t xs[9] = {a, b, a, b, a, b, a, b, a};
  uint64_t aa = (uint64_t)a * (uint64_t)a;
  uint64_t bb = (uint64_t)b * (uint64_t)b;
  uint64_t total = 0;
  for (size_t i = 0; i < 8u; i++) total += sumsq_chunk(xs, 9, i);
  return total == 5u * aa + 4u * bb;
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
 * With i < 8 and base = n / 8, i * base <= n, so nothing overflows and
 * hi <= n. */
uint64_t sumsq_chunk(const uint32_t *xs, size_t n, size_t i) {
  size_t chunks = (size_t)sumsq_chunks_;
  if (i >= chunks) return 0;
  size_t base = n / chunks;
  size_t rem = n % chunks;
  size_t lo = i * base + (i < rem ? i : rem);
  size_t hi = lo + base + (i < rem ? (size_t)1 : (size_t)0);

  uint64_t s = 0;
  for (size_t k = lo; k < hi; k++) {
    uint64_t x = xs[k];
    s += x * x;
  }
  return s;
}

/* Index i writes only its own slot. */
static void sumsq_index_(size_t i, void *ctx) {
  sumsq_job_ *j = ctx;
  if (i >= (size_t)sumsq_chunks_) return;
  j->partial[i] = sumsq_chunk(j->xs, j->n, i);
}

uint64_t sumsq_parallel(const uint32_t *xs, size_t n) {
  sumsq_job_ j = {.xs = xs, .n = n, .partial = {0}};
  size_t chunks = (size_t)sumsq_chunks_;
  carat_par_for(chunks, sumsq_index_, &j);

  uint64_t total = 0;
  for (size_t i = 0; i < chunks; i++) {
    total += j.partial[i];
  }
  return total;
}
```
