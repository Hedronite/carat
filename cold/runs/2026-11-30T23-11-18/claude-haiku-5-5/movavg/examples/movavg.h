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

