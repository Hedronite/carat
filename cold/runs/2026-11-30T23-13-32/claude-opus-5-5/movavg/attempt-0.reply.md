```c
/* movavg.h: moving average over the last 8 samples (datum). */
#ifndef MOVAVG_H
#define MOVAVG_H

#include "calx.h"

#define MOVAVG_WINDOW 8u

typedef struct {
  uint32_t _buf[MOVAVG_WINDOW]; /* unfilled slots hold 0 */
  uint32_t _next;               /* next slot to write, in [0, 8) */
  uint32_t _count;              /* samples seen, saturating at 8 */
} movavg;

void movavg_init(movavg *m) CALX_TOTAL CALX_STACK_BOUNDED
    CALX_COST("alloc=0,copy=0,dispatch=0,sync=0") CALX_CONCURRENCY("sequential");

/* Adds the sample, then returns floor(mean) of the last min(count, 8)
 * samples, including this one. */
uint32_t movavg_add(movavg *m, uint32_t sample) CALX_TOTAL CALX_STACK_BOUNDED
    CALX_COST("alloc=0,copy=0,dispatch=0,sync=0") CALX_CONCURRENCY("sequential");

#endif /* MOVAVG_H */
```

```c
/* movavg.c: moving average over the last 8 samples (habit). */
#include "movavg.h"

void movavg_init(movavg *m) {
  for (uint32_t i = 0; i < MOVAVG_WINDOW; i++) m->_buf[i] = 0u;
  m->_next = 0u;
  m->_count = 0u;
}

uint32_t movavg_add(movavg *m, uint32_t sample) {
  /* Count of samples in the window after this one: always in [1, 8]. */
  uint32_t n = m->_count;
  if (n < MOVAVG_WINDOW) {
    n = n + 1u; /* n < 8: cannot wrap */
  } else {
    n = MOVAVG_WINDOW;
  }
  m->_count = n;

  /* Write into the ring; the mask keeps the index in [0, 8). */
  uint32_t idx = m->_next & (MOVAVG_WINDOW - 1u);
  m->_buf[idx] = sample;
  m->_next = (idx + 1u) & (MOVAVG_WINDOW - 1u); /* idx <= 7: cannot wrap */

  /* Sum every slot; unfilled slots are 0. Eight values of at most
   * UINT32_MAX sum to less than 2^35, so the uint64_t sum cannot wrap. */
  uint64_t sum = 0u;
  for (uint32_t i = 0; i < MOVAVG_WINDOW; i++) sum += (uint64_t)m->_buf[i];

  /* n is in [1, 8]: no division by zero. */
  uint64_t q = sum / (uint64_t)n;

  /* With a well-formed state q <= UINT32_MAX; clamp so the narrowing is
   * total even if the private state was corrupted. */
  if (q > (uint64_t)UINT32_MAX) return UINT32_MAX;
  return (uint32_t)q;
}
```
