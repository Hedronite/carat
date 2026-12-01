```c movavg.h
#ifndef MOVAVG_H
#define MOVAVG_H

#include "calx.h"

enum { MOVAVG_WINDOW = 8 };

typedef struct {
  uint32_t _samples[MOVAVG_WINDOW];
  uint32_t _count; /* filled slots, at most MOVAVG_WINDOW */
  uint32_t _next;  /* slot that receives the next sample */
} movavg;

void movavg_init(movavg *m);

/* Adds the sample, then returns floor(mean) of the last
 * min(count, MOVAVG_WINDOW) samples, including this one. */
uint32_t movavg_add(movavg *m, uint32_t sample) CALX_TOTAL
    CALX_COST("alloc=0,copy=0,dispatch=0,sync=0") CALX_CONCURRENCY("sequential");

#endif /* MOVAVG_H */
```

```c movavg.c
#include "movavg.h"

_Static_assert(MOVAVG_WINDOW == 8, "the index mask assumes a window of 8");

void movavg_init(movavg *m) { *m = (movavg){0}; }

uint32_t movavg_add(movavg *m, uint32_t sample) {
  /* Masking and clamping keep every operation in range for any state,
   * so totality does not depend on an invariant. */
  uint32_t slot = m->_next & 7u;
  uint32_t n = m->_count < 8u ? m->_count + 1u : 8u;

  m->_samples[slot] = sample;
  m->_next = (slot + 1u) & 7u;
  m->_count = n;

  /* Until the window fills, the live samples are slots [0, n).
   * At most 8 values of 32 bits each cannot overflow 64 bits. */
  uint64_t sum = 0;
  for (uint32_t i = 0; i < n; i++) {
    sum += m->_samples[i];
  }

  /* The mean of n uint32_t values fits in uint32_t. */
  return (uint32_t)((sum / n) & UINT64_C(0xFFFFFFFF));
}
```
