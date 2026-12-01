```c sumsq.h
#ifndef SUMSQ_H
#define SUMSQ_H

#include "calx.h"

/* Exact sum of xs[i]*xs[i] for i in [0, n).
 * Requires: every xs[i] < 65536 and n <= 1<<20, so the sum is below 2^52.
 * xs may be NULL when n == 0. */
uint64_t sumsq_parallel(const uint32_t *xs, size_t n) CALX_CONCURRENCY("parallel") CALX_USES("");

#endif /* SUMSQ_H */
```

```c sumsq.c
#include "sumsq.h"

#include "calx_task.h"

enum { SUMSQ_CHUNKS = 8 };

typedef struct {
  const uint32_t *xs;
  size_t n;
  uint64_t partial[SUMSQ_CHUNKS];
} sumsq_ctx;

/* The first n % SUMSQ_CHUNKS chunks take one extra element. */
static size_t sumsq_chunk_start(size_t n, size_t i) {
  size_t base = n / SUMSQ_CHUNKS;
  size_t extra = n % SUMSQ_CHUNKS;
  return i * base + (i < extra ? i : extra);
}

static void sumsq_chunk(size_t i, void *ctx) {
  sumsq_ctx *c = ctx;
  size_t end = sumsq_chunk_start(c->n, i + 1);
  uint64_t sum = 0;
  for (size_t k = sumsq_chunk_start(c->n, i); k < end; k++) {
    uint64_t x = c->xs[k];
    sum += x * x;
  }
  c->partial[i] = sum;
}

uint64_t sumsq_parallel(const uint32_t *xs, size_t n) {
  sumsq_ctx c = {.xs = xs, .n = n, .partial = {0}};
  calx_par_for(SUMSQ_CHUNKS, sumsq_chunk, &c);
  uint64_t total = 0;
  for (size_t i = 0; i < SUMSQ_CHUNKS; i++) {
    total += c.partial[i];
  }
  return total;
}
```
