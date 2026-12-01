```c sumsq.h
#ifndef SUMSQ_H
#define SUMSQ_H

#include "calx.h"

/* Exact sum of xs[i]*xs[i] for i in [0, n).
 * Requires: every xs[i] < 65536 and n <= 1<<20, so the result is below 2^52.
 * xs may be null when n is 0. */
uint64_t sumsq_parallel(const uint32_t *xs, size_t n) CALX_CONCURRENCY("parallel") CALX_USES("");

#endif /* SUMSQ_H */
```

```c sumsq.c
#include "sumsq.h"

#include "calx_task.h"

#define CHUNKS ((size_t)8)

typedef struct {
  const uint32_t *xs;
  size_t n;
  uint64_t partial[CHUNKS];
} sum_ctx;

/* Writes only partial[i]. */
static void sum_chunk(size_t i, void *ctx) {
  sum_ctx *c = ctx;
  size_t begin = c->n * i / CHUNKS;
  size_t end = c->n * (i + 1) / CHUNKS;
  uint64_t acc = 0;
  for (size_t k = begin; k < end; k++) {
    uint64_t x = c->xs[k];
    acc += x * x;
  }
  c->partial[i] = acc;
}

uint64_t sumsq_parallel(const uint32_t *xs, size_t n) {
  sum_ctx c = {.xs = xs, .n = n, .partial = {0}};
  calx_par_for(CHUNKS, sum_chunk, &c);
  uint64_t total = 0;
  for (size_t i = 0; i < CHUNKS; i++) {
    total += c.partial[i];
  }
  return total;
}
```
