```c sumsq.h
#ifndef SUMSQ_H
#define SUMSQ_H

#include "carat.h"

/* Exact sum of xs[i] * xs[i] over i in [0, n).
 * Requires: every xs[i] < 65536, n <= 1 << 20, and xs holds n elements
 * (xs may be null when n == 0). The result is then below 2^52. */
uint64_t sumsq_parallel(const uint32_t *xs, size_t n) CARAT_CONCURRENCY("parallel") CARAT_USES("");

/* Nine elements give uneven chunks; distinct values expose a skipped or
 * repeated index. */
static inline bool law_sumsq_uneven_split(uint32_t a, uint32_t b) CARAT_LAW("proposed") {
  const uint32_t x = a & UINT32_C(0xFFFF);
  const uint32_t y = b & UINT32_C(0xFFFF);
  const uint32_t xs[9] = {x, 2, 3, 4, 5, 6, 7, 8, y};
  const uint64_t want = (uint64_t)x * (uint64_t)x + UINT64_C(203) + (uint64_t)y * (uint64_t)y;
  return sumsq_parallel(xs, 9) == want;
}

static inline bool law_sumsq_empty(void) CARAT_LAW("proposed") {
  return sumsq_parallel(nullptr, 0) == 0;
}

#endif /* SUMSQ_H */
```

```c sumsq.c
#include "sumsq.h"

#include "carat_task.h"

enum { SUMSQ_CHUNKS = 8 };

typedef struct {
  const uint32_t *xs;
  size_t n;
  uint64_t partial[SUMSQ_CHUNKS];
} sum_job;

/* Chunk i covers n / 8 elements; the first n % 8 chunks take one extra. */
static void sum_chunk(size_t i, void *ctx) {
  sum_job *job = (sum_job *)ctx;
  const size_t base = job->n / SUMSQ_CHUNKS;
  const size_t extra = job->n % SUMSQ_CHUNKS;
  const size_t begin = i * base + (i < extra ? i : extra);
  const size_t end = begin + base + (i < extra ? (size_t)1 : (size_t)0);

  uint64_t sum = 0;
  for (size_t k = begin; k < end; k++) {
    const uint64_t x = job->xs[k];
    sum += x * x;
  }
  job->partial[i] = sum;
}

uint64_t sumsq_parallel(const uint32_t *xs, size_t n) {
  sum_job job = {.xs = xs, .n = n, .partial = {0}};
  carat_par_for(SUMSQ_CHUNKS, sum_chunk, &job);

  uint64_t total = 0;
  for (size_t i = 0; i < SUMSQ_CHUNKS; i++) {
    total += job.partial[i];
  }
  return total;
}
```
