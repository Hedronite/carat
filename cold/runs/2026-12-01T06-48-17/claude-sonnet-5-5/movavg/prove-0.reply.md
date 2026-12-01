```c movavg.h
#ifndef MOVAVG_H
#define MOVAVG_H

#include "carat.h"

/* Number of most recent samples that take part in the mean. */
enum { MOVAVG_WINDOW = 8 };

typedef struct {
  uint32_t _ring[MOVAVG_WINDOW];
  uint32_t _count; /* samples held, at most MOVAVG_WINDOW */
  uint32_t _next;  /* slot the next sample is written to */
} movavg;

void movavg_init(movavg *m) CARAT_TOTAL CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0")
    CARAT_CONCURRENCY("sequential");

/* Adds sample, then returns floor(mean) of the last min(count, 8) samples. */
uint32_t movavg_add(movavg *m, uint32_t sample) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential");

static inline bool law_movavg_first(uint32_t a) CARAT_LAW("proposed") {
  movavg m;
  movavg_init(&m);
  return movavg_add(&m, a) == a;
}

static inline bool law_movavg_pair(uint32_t a, uint32_t b) CARAT_LAW("proposed") {
  movavg m;
  movavg_init(&m);
  (void)movavg_add(&m, a);
  uint64_t sum = (uint64_t)a + (uint64_t)b;
  return (uint64_t)movavg_add(&m, b) == sum / 2u;
}

/* A full window holds exactly eight samples and evicts the oldest first. */
static inline bool law_movavg_window(uint32_t a, uint32_t b, uint32_t c) CARAT_LAW("proposed") {
  movavg m;
  movavg_init(&m);
  (void)movavg_add(&m, a);
  uint32_t r = movavg_add(&m, b);
  for (uint32_t i = 2u; i < (uint32_t)MOVAVG_WINDOW; i++) {
    r = movavg_add(&m, 0u);
  }
  bool full = (uint64_t)r == ((uint64_t)a + (uint64_t)b) / 8u;
  bool first = (uint64_t)movavg_add(&m, c) == ((uint64_t)b + (uint64_t)c) / 8u;
  bool second = movavg_add(&m, 0u) == c / 8u;
  return full && first && second;
}

#endif /* MOVAVG_H */
```
```c movavg.c
#include "movavg.h"

void movavg_init(movavg *m) {
  for (uint32_t i = 0u; i < (uint32_t)MOVAVG_WINDOW; i++) {
    m->_ring[i] = 0u;
  }
  m->_count = 0u;
  m->_next = 0u;
}

uint32_t movavg_add(movavg *m, uint32_t sample) {
  const uint32_t window = (uint32_t)MOVAVG_WINDOW;

  /* Both bounds are enforced here, so no state can cause a trap. */
  uint32_t slot = m->_next % window;
  uint32_t count = m->_count < window ? m->_count + 1u : window;

  m->_ring[slot] = sample;
  m->_next = (slot + 1u) % window;
  m->_count = count;

  /* Until the window fills, the held samples are slots [0, count).
   * Eight uint32_t values cannot overflow a uint64_t. */
  uint64_t sum = 0u;
  for (uint32_t i = 0u; i < count; i++) {
    sum += m->_ring[i];
  }
  return (uint32_t)((sum / count) & UINT32_MAX);
}
```
