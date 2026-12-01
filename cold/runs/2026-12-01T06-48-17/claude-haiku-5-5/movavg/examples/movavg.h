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

