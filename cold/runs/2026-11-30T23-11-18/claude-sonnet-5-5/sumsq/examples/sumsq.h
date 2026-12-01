#ifndef SUMSQ_H
#define SUMSQ_H

#include "calx.h"

/* Exact sum of xs[i]*xs[i] for i in [0, n).
 * Requires: every xs[i] < 65536 and n <= 1<<20, so the result is below 2^52.
 * xs may be null when n is 0. */
uint64_t sumsq_parallel(const uint32_t *xs, size_t n) CALX_CONCURRENCY("parallel") CALX_USES("");

#endif /* SUMSQ_H */
