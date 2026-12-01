/* sumsq.h: sum of squares, computed in parallel. */
#ifndef SUMSQ_H
#define SUMSQ_H

#include "carat.h"

/* Returns the exact sum of xs[i] * xs[i] for i in [0, n).
 * Requires: every xs[i] < 65536 and n <= 1 << 20 (the sum is below 2^52). */
uint64_t sumsq_parallel(const uint32_t *xs, size_t n) CARAT_CONCURRENCY("parallel") CARAT_USES("");

#endif /* SUMSQ_H */
