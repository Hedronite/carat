```c movavg.h
/* movavg.h: moving average over the last 8 samples. */
#ifndef MOVAVG_H
#define MOVAVG_H

#include "carat.h"

typedef struct {
  uint32_t _buf[8];
  uint64_t _sum;
  uint32_t _head;
  uint32_t _count;
} movavg;

void movavg_init(movavg *m);
uint32_t movavg_add(movavg *m, uint32_t sample) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential");

#endif /* MOVAVG_H */

```
```c movavg.c
/* movavg.c: moving average over the last 8 samples. */
#include "movavg.h"

void movavg_init(movavg *m) {
  *m = (movavg){0};
}

uint32_t movavg_add(movavg *m, uint32_t sample) {
  /* Slot to overwrite; the mask proves the index is below 8. */
  uint32_t slot = m->_head & 7u;
  uint64_t evicted = m->_buf[slot];

  /* _sum holds every slot, so it is at least evicted; the guard is for the prover. */
  uint64_t kept = m->_sum >= evicted ? m->_sum - evicted : 0u;

  m->_buf[slot] = sample;
  /* Saturate instead of trapping. Reachable states keep _sum below 2^35
   * (eight 32-bit samples), so this branch only matters for a corrupted _sum. */
  m->_sum = kept > UINT64_MAX - sample ? UINT64_MAX : kept + sample;
  m->_head = (slot + 1u) & 7u;

  if (m->_count < 8u) {
    m->_count++;
  }

  uint64_t n = m->_count;
  if (n == 0u) {
    return 0u; /* unreachable: count is at least 1 after the increment */
  }

  /* Clamp so the narrowing cast is exact for every state, not only reachable ones. */
  uint64_t mean = m->_sum / n;
  return mean > UINT32_MAX ? UINT32_MAX : (uint32_t)mean;
}

```
