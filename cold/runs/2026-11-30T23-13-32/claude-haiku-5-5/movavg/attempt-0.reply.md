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
  m->_buf[m->_pos] = sample;
  m->_pos = (uint8_t)(((uint32_t)m->_pos + 1u) & 7u);
  if (m->_count < 8u) {
    m->_count = (uint8_t)(m->_count + 1u);
  }

  /* _count is in [1, 8] here, so the divisor is never zero. The sum of
   * eight uint32_t values is below 2^35, so uint64_t cannot overflow. */
  uint64_t sum = 0;
  for (uint8_t i = 0; i < m->_count; i++) {
    sum += m->_buf[i];
  }
  uint64_t n = m->_count;

  /* The mean of uint32_t values fits in uint32_t. */
  return (uint32_t)(sum / n);
}
```
