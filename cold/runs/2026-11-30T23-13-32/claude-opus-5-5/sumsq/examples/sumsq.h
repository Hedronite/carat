#ifndef SUMSQ_H
#define SUMSQ_H

#include "calx.h"

/* Exact sum of xs[i]*xs[i] for i in [0, n).
 * Requires: every xs[i] < 65536 and n <= 1<<20, so each square is < 2^32
 * and the sum is < 2^52: no step can overflow a uint64_t.
 * Work is split into SUMSQ_CHUNKS chunks over calx_par_for; each chunk writes
 * only its own partial, and the partials are added in index order, so the
 * result is independent of scheduling. */
#define SUMSQ_CHUNKS 8u

uint64_t sumsq_parallel(const uint32_t *xs, size_t n) CALX_CONCURRENCY("parallel") CALX_USES("");

#endif /* SUMSQ_H */
