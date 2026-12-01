```c movavg.h
#ifndef MOVAVG_H
#define MOVAVG_H

#include "calx.h"

typedef struct {
  uint32_t _buf[8];
  uint8_t _pos;
  uint8_t _count;
} movavg;

void movavg_init(movavg *m);
uint32_t movavg_add(movavg *m, uint32_t sample) CALX_TOTAL CALX_COST("alloc=0,copy=0,dispatch=0,sync=0") CALX_CONCURRENCY("sequential");

#endif
```
```c movavg.c
#include "movavg.h"

#include <string.h>

void movavg_init(movavg *m) {
  memset(m, 0, sizeof *m);
}

uint32_t movavg_add(movavg *m, uint32_t sample) {
  /* Mask the stored position so the index is in [0, 8) for any stored byte. */
  uint32_t pos = (uint32_t)m->_pos & 7u;
  m->_buf[pos] = sample;
  m->_pos = (uint8_t)((pos + 1u) & 7u);

  /* Window size n is in [1, 8]: count + 1 while count < 8 (no overflow), else 8. */
  uint32_t n = (m->_count < 8u) ? (uint32_t)m->_count + 1u : 8u;
  m->_count = (uint8_t)n;

  /* Sum of at most eight uint32_t values fits in uint64_t. */
  uint64_t sum = 0;
  for (uint32_t i = 0; i < n; i++) {
    sum += m->_buf[i];
  }

  /* n >= 1, so the divisor is never zero. The mean of uint32_t values fits in uint32_t. */
  return (uint32_t)(sum / (uint64_t)n);
}
```
