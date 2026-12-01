/* sumsq.h: sum of squares, in parallel. */
#ifndef SUMSQ_H
#define SUMSQ_H

#include "calx.h"

/* Exact sum of xs[i] * xs[i] for i in [0, n).
 * Requires xs[i] < 65536 and n <= 1<<20. The result does not depend on scheduling. */
uint64_t sumsq_parallel(const uint32_t *xs, size_t n) CALX_CONCURRENCY("parallel") CALX_USES("");

#endif /* SUMSQ_H */
