```c
#ifndef MOVAVG_H
#define MOVAVG_H

#include "carat.h"

/* Moving average over the last MOVAVG_WINDOW samples. No heap. */
enum { MOVAVG_WINDOW = 8 };

typedef struct {
  uint32_t _buf[MOVAVG_WINDOW]; /* slots not yet written hold 0 */
  uint32_t _pos;                /* next slot to write, < MOVAVG_WINDOW */
  uint32_t _count;              /* samples held, <= MOVAVG_WINDOW */
} movavg;

void movavg_init(movavg *m) CARAT_TOTAL CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0")
    CARAT_CONCURRENCY("sequential");

/* Adds the sample, then returns floor(mean) of the last min(count, 8)
 * samples including this one. */
uint32_t movavg_add(movavg *m, uint32_t sample) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential");

/* Number of samples in the window: min(samples added, 8). */
uint32_t movavg_count(const movavg *m) CARAT_OBSERVER CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential");

/* ---- Generator ---- */

static inline void movavg_generate(movavg *out, uint32_t a, uint32_t b, uint8_t n) CARAT_GENERATOR {
  movavg_init(out);
  for (uint32_t i = 0; i < (uint32_t)(n & 15u); i++) (void)movavg_add(out, (i & 1u) ? a : b);
}

/* ---- Invariant ---- */

static inline bool movavg_invariant(const movavg *x) CARAT_INVARIANT {
  return movavg_count(x) <= (uint32_t)MOVAVG_WINDOW;
}

/* ---- Laws ---- */

/* A fresh average returns its first sample. */
static inline bool law_movavg_first_is_sample(uint32_t x) CARAT_LAW("proposed") {
  movavg m;
  movavg_init(&m);
  return movavg_add(&m, x) == x;
}

/* Two samples average to floor((a + b) / 2), without overflow. */
static inline bool law_movavg_two_samples(uint32_t a, uint32_t b) CARAT_LAW("proposed") {
  movavg m;
  movavg_init(&m);
  (void)movavg_add(&m, a);
  return movavg_add(&m, b) == (uint32_t)(((uint64_t)a + (uint64_t)b) >> 1);
}

/* Three samples average to floor((a + b + c) / 3). */
static inline bool law_movavg_three_samples(uint32_t a, uint32_t b, uint32_t c) CARAT_LAW("proposed") {
  movavg m;
  movavg_init(&m);
  (void)movavg_add(&m, a);
  (void)movavg_add(&m, b);
  uint64_t s = (uint64_t)a + (uint64_t)b + (uint64_t)c;
  return movavg_add(&m, c) == (uint32_t)(s / 3u);
}

/* A constant stream averages to that constant at every count. */
static inline bool law_movavg_constant(uint32_t x, uint8_t k) CARAT_LAW("proposed") {
  movavg m;
  movavg_init(&m);
  for (uint32_t i = 0; i < (uint32_t)(k & 15u); i++)
    if (movavg_add(&m, x) != x) return false;
  return true;
}

/* The window holds exactly 8 samples: the ninth evicts the first. */
static inline bool law_movavg_window(uint32_t a, uint32_t b) CARAT_LAW("proposed") {
  movavg m;
  movavg_init(&m);
  (void)movavg_add(&m, a);
  uint32_t r = 0;
  for (uint32_t i = 0; i < 7u; i++) r = movavg_add(&m, b);
  uint64_t s = (uint64_t)a + 7u * (uint64_t)b;
  bool full = r == (uint32_t)(s >> 3);
  return full && movavg_add(&m, b) == b;
}

/* Each add grows the count by one, up to the window. */
static inline bool law_movavg_count_steps(const movavg *m, uint32_t x) CARAT_LAW("proposed") {
  movavg c = *m;
  uint32_t before = movavg_count(&c);
  (void)movavg_add(&c, x);
  return movavg_count(&c) == carat_min_u32(carat_sat_add_u32(before, 1u), (uint32_t)MOVAVG_WINDOW);
}

/* A fresh average is empty. */
static inline bool law_movavg_init_empty(void) CARAT_LAW("proposed") {
  movavg m;
  movavg_init(&m);
  return movavg_count(&m) == 0u;
}

#endif /* MOVAVG_H */
```

```c
#include "movavg.h"

#include <string.h>

static_assert(MOVAVG_WINDOW == 8, "index masking assumes a window of 8");

void movavg_init(movavg *m) {
  memset(m->_buf, 0, sizeof m->_buf);
  m->_pos = 0;
  m->_count = 0;
}

uint32_t movavg_add(movavg *m, uint32_t sample) {
  uint32_t pos = m->_pos & 7u;
  m->_buf[pos] = sample;
  m->_pos = (pos + 1u) & 7u;

  if (m->_count < (uint32_t)MOVAVG_WINDOW)
    m->_count += 1u;
  else
    m->_count = (uint32_t)MOVAVG_WINDOW;

  /* Unwritten slots hold 0, so summing all 8 is exact during warm-up.
   * 8 * UINT32_MAX < 2^35: the sum cannot overflow uint64_t. */
  uint64_t sum = 0;
  for (uint32_t i = 0; i < (uint32_t)MOVAVG_WINDOW; i++) sum += (uint64_t)m->_buf[i];

  uint64_t q = sum / (uint64_t)m->_count; /* _count >= 1 here */
  if (q > (uint64_t)UINT32_MAX) q = (uint64_t)UINT32_MAX;
  return (uint32_t)q;
}

uint32_t movavg_count(const movavg *m) {
  return carat_min_u32(m->_count, (uint32_t)MOVAVG_WINDOW);
}
```
