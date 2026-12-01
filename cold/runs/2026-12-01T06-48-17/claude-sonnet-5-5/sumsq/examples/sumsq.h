#ifndef SUMSQ_H
#define SUMSQ_H

#include "carat.h"

/* Exact sum of xs[i] * xs[i] over i in [0, n).
 * Requires: every xs[i] < 65536, n <= 1 << 20, and xs holds n elements
 * (xs may be null when n == 0). The result is then below 2^52.
 *
 * VERIFICATION GAP: the result for n > 0 is NOT proven. carat prove has no
 * body for carat_par_for, so any claim that reaches it is refuted. The former
 * law_sumsq_uneven_split was removed for that reason. This leaves the chunk
 * bounds, partial sums and final addition without a law, and the mutation
 * gate may report them as a spec gap. Check them at run time in
 * tests/sumsq_test.c (for example n = 1, 7, 8, 9 and 1 << 20 with maximal
 * elements), or restore the law once the prover can model carat_par_for. */
uint64_t sumsq_parallel(const uint32_t *xs, size_t n) CARAT_CONCURRENCY("parallel") CARAT_USES("");

/* Covers only the empty input, which returns before any parallel work. */
static inline bool law_sumsq_empty(void) CARAT_LAW("proposed") {
  return sumsq_parallel(nullptr, 0) == 0;
}

#endif /* SUMSQ_H */
