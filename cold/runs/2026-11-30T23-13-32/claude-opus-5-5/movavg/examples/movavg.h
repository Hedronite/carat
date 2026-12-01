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
