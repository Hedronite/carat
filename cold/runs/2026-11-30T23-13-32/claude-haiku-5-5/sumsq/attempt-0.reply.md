```c sumsq.h
#ifndef SUMSQ_H
#define SUMSQ_H

#include <stddef.h>
#include <stdint.h>

#include "calx.h"

/* Sum of xs[i] * xs[i] for i in [0, n). Requires every xs[i] < 65536 and n <= 1 << 20. */
uint64_t sumsq_parallel(const uint32_t *xs, size_t n) CALX_CONCURRENCY("parallel") CALX_USES("");

#endif /* SUMSQ_H */
```

```c sumsq.c
#include "sumsq.h"

#include "calx_task.h"

/* Fixed number of chunks; each chunk owns exactly one partial-sum slot. */
#define SUMSQ_CHUNKS 8

typedef struct {
  const uint32_t *xs;
  size_t n;
  uint64_t *partial; /* SUMSQ_CHUNKS slots, one per chunk */
} sumsq_ctx;

/* Chunk i covers [i*n/8, (i+1)*n/8). With n <= 2^20 the products below stay far
 * inside size_t, and each term is < 2^32, so the partial sums cannot overflow
 * uint64_t (the total is below 2^52). */
static void sumsq_chunk(size_t i, void *ctx) {
  sumsq_ctx *c = ctx;
  size_t lo = (i * c->n) / SUMSQ_CHUNKS;
  size_t hi = ((i + 1u) * c->n) / SUMSQ_CHUNKS;
  uint64_t acc = 0;
  for (size_t j = lo; j < hi; j++) {
    uint64_t x = c->xs[j];
    acc += x * x;
  }
  c->partial[i] = acc;
}

uint64_t sumsq_parallel(const uint32_t *xs, size_t n) {
  uint64_t partial[SUMSQ_CHUNKS] = {0};
  sumsq_ctx ctx = {.xs = xs, .n = n, .partial = partial};

  calx_par_for(SUMSQ_CHUNKS, sumsq_chunk, &ctx);

  /* Combine in index order, so the result never depends on scheduling. */
  uint64_t total = 0;
  for (size_t i = 0; i < SUMSQ_CHUNKS; i++) {
    total += partial[i];
  }
  return total;
}
```
