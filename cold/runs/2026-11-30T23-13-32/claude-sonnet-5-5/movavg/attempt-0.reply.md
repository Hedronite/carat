```c movavg.h
#ifndef MOVAVG_H
#define MOVAVG_H

#include "calx.h"

enum { MOVAVG_WINDOW = 8 };

typedef struct {
  uint32_t _ring[MOVAVG_WINDOW];
  uint32_t _count; /* samples held, at most MOVAVG_WINDOW */
  uint32_t _next;  /* slot for the next sample */
} movavg;

void movavg_init(movavg *m);

/* Adds sample, then returns floor(mean) of the last min(count, 8) samples. */
uint32_t movavg_add(movavg *m, uint32_t sample) CALX_TOTAL
    CALX_COST("alloc=0,copy=0,dispatch=0,sync=0") CALX_CONCURRENCY("sequential");

#endif /* MOVAVG_H */
```

```c movavg.c
#include "movavg.h"

void movavg_init(movavg *m) { *m = (movavg){0}; }

uint32_t movavg_add(movavg *m, uint32_t sample) {
  const uint32_t window = (uint32_t)MOVAVG_WINDOW;
  const uint32_t last = window - 1u;

  /* Masking and clamping keep this total for any struct contents. */
  const uint32_t slot = m->_next & last;
  const uint32_t count = calx_min_u32(m->_count, last) + 1u;

  m->_ring[slot] = sample;
  m->_next = (slot + 1u) & last;
  m->_count = count;

  /* Until the ring is full, the held samples are slots 0 .. count-1.
   * At most 8 values of at most UINT32_MAX each fit in uint64_t. */
  uint64_t sum = 0u;
  for (uint32_t i = 0u; i < count; i++) {
    sum += (uint64_t)m->_ring[i];
  }

  return (uint32_t)((sum / (uint64_t)count) & UINT64_C(0xFFFFFFFF));
}
```
