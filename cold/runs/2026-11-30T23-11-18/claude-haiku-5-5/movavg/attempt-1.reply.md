```c movavg.h
#ifndef MOVAVG_H
#define MOVAVG_H

#include "calx.h"

#define MOVAVG_WINDOW UINT32_C(8)

typedef struct {
  uint32_t _buf[MOVAVG_WINDOW];
  uint64_t _sum;
  uint32_t _count;
  uint32_t _head;
} movavg;

void movavg_init(movavg *m);
uint32_t movavg_add(movavg *m, uint32_t sample) CALX_TOTAL
    CALX_COST("alloc=0,copy=0,dispatch=0,sync=0") CALX_CONCURRENCY("sequential");

#endif

```
```c movavg.c
#include "movavg.h"

void movavg_init(movavg *m) {
  for (uint32_t i = UINT32_C(0); i < MOVAVG_WINDOW; i += UINT32_C(1)) {
    m->_buf[i] = UINT32_C(0);
  }
  m->_sum = UINT64_C(0);
  m->_count = UINT32_C(0);
  m->_head = UINT32_C(0);
}

uint32_t movavg_add(movavg *m, uint32_t sample) {
  uint32_t evicted = 0;

  if (m->_count == MOVAVG_WINDOW) {
    /* Window is full: the slot at _head holds the oldest sample. */
    evicted = m->_buf[m->_head];
  } else {
    m->_count += UINT32_C(1);
  }
  m->_buf[m->_head] = sample;
  m->_head = (m->_head + UINT32_C(1)) % MOVAVG_WINDOW;

  /* No underflow: evicted is already counted in _sum, so _sum + sample >= evicted.
   * No overflow: _sum <= 8 * UINT32_MAX, so _sum + sample fits in uint64. */
  m->_sum = m->_sum + sample - evicted;

  /* _count is in [1, 8] here, so the divisor is never zero. The mean of
   * uint32 samples is at most UINT32_MAX, so the narrowing is exact. */
  return (uint32_t)(m->_sum / m->_count);
}

```
