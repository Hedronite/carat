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
