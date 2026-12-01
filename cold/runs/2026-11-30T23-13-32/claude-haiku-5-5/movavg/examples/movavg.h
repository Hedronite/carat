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
