```c sumsq.h
/* sumsq.h: sum of squares, in parallel. */
#ifndef SUMSQ_H
#define SUMSQ_H

#include "calx.h"

/* Exact sum of xs[i] * xs[i] for i in [0, n).
 * Requires xs[i] < 65536 and n <= 1<<20. The result does not depend on scheduling. */
uint64_t sumsq_parallel(const uint32_t *xs, size_t n) CALX_CONCURRENCY("parallel") CALX_USES("");

#endif /* SUMSQ_H */
```

```c sumsq.c
/* sumsq.c: sum of squares, in parallel (see sumsq.h). */
#include "sumsq.h"
#include "calx_task.h"

#define SUMSQ_CHUNKS 8u

typedef struct {
  const uint32_t *xs;
  size_t n;
  uint64_t partial[SUMSQ_CHUNKS];
} sumsq_ctx;

/* Chunk i covers [n*i/8, n*(i+1)/8). Writes only partial[i]. */
static void sumsq_chunk(size_t i, void *ctx_) {
  sumsq_ctx *c = (sumsq_ctx *)ctx_;
  size_t lo = c->n * i / SUMSQ_CHUNKS;
  size_t hi = c->n * (i + 1) / SUMSQ_CHUNKS;
  uint64_t acc = 0;
  for (size_t k = lo; k < hi; k++) {
    uint64_t x = c->xs[k];
    acc += x * x;
  }
  c->partial[i] = acc;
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
