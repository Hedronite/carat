```c sumsq.h
/* sumsq.h: sum of squares, computed in parallel. */
#ifndef SUMSQ_H
#define SUMSQ_H

#include "carat.h"

/* Returns the exact sum of xs[i] * xs[i] for i in [0, n).
 * Requires: every xs[i] < 65536 and n <= 1 << 20 (the sum is below 2^52). */
uint64_t sumsq_parallel(const uint32_t *xs, size_t n) CARAT_CONCURRENCY("parallel") CARAT_USES("");

#endif /* SUMSQ_H */
```

```c sumsq.c
#include "sumsq.h"

#include "carat_task.h"

#define SUMSQ_CHUNKS 8u

typedef struct {
  const uint32_t *xs;
  size_t n;
  uint64_t partial[SUMSQ_CHUNKS];
} sumsq_job;

/* Chunk k covers [lo, hi). The first (n % CHUNKS) chunks each take one extra
 * element, so the partition is exact and no large product is formed. Each
 * chunk writes only its own slot of job->partial. */
static void sumsq_chunk(size_t k, void *ctx) {
  sumsq_job *job = ctx;
  const size_t chunks = SUMSQ_CHUNKS;
  const size_t base = job->n / chunks;
  const size_t extra = job->n % chunks;
  const size_t lo = k * base + (k < extra ? k : extra);
  const size_t hi = lo + base + (k < extra ? (size_t)1 : (size_t)0);

  uint64_t acc = 0;
  for (size_t i = lo; i < hi; i++) {
    uint64_t x = job->xs[i];
    acc += x * x;
  }
  job->partial[k] = acc;
}

uint64_t sumsq_parallel(const uint32_t *xs, size_t n) {
  sumsq_job job = {.xs = xs, .n = n, .partial = {0}};

  /* carat_par_for calls the job once per index in [0, count), so the count
   * is the number of chunks, not the number of elements. */
  carat_par_for(SUMSQ_CHUNKS, sumsq_chunk, &job);

  uint64_t total = 0;
  for (size_t k = 0; k < SUMSQ_CHUNKS; k++) {
    total += job.partial[k];
  }
  return total;
}
```
