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
