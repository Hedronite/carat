```c ringbuf.h
/* ringbuf.h: the datum. A FIFO of uint32_t, fixed capacity 64, no heap. */
#ifndef RINGBUF_H
#define RINGBUF_H

#include "carat.h"

enum { RINGBUF_CAPACITY = 64 };

typedef struct ringbuf {
  uint32_t _data[RINGBUF_CAPACITY];
  uint32_t _head; /* index of the oldest value, < RINGBUF_CAPACITY */
  uint32_t _len;  /* number of values held, <= RINGBUF_CAPACITY */
} ringbuf;

/* Makes r empty. */
void ringbuf_init(ringbuf *r) CARAT_TOTAL CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0")
    CARAT_CONCURRENCY("sequential") CARAT_STACK_BOUNDED;

/* Appends v. Returns false, and changes nothing, when r is full. */
bool ringbuf_push(ringbuf *r, uint32_t v) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential")
        CARAT_STACK_BOUNDED;

/* Removes the oldest value into *out. Returns false, and changes nothing, when r is empty. */
bool ringbuf_pop(ringbuf *r, uint32_t *out) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential")
        CARAT_STACK_BOUNDED;

/* Number of values held. */
size_t ringbuf_len(const ringbuf *r) CARAT_OBSERVER CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential")
        CARAT_STACK_BOUNDED;

/* ---- Invariant ---- */

static inline bool ringbuf_invariant(const ringbuf *x) CARAT_INVARIANT {
  return ringbuf_len(x) <= (size_t)RINGBUF_CAPACITY;
}

/* ---- Generator: any reachable state, built through the public API.
 * Each byte of p is one step: odd pushes the byte's value, even pops. ---- */

static inline void ringbuf_generate(ringbuf *out, uint8_t *p, size_t n) CARAT_GENERATOR {
  ringbuf_init(out);
  for (size_t i = 0; i < n && i < 160u; i++) {
    if ((p[i] & 1u) != 0u) {
      (void)ringbuf_push(out, (uint32_t)p[i]);
    } else {
      uint32_t scratch = 0;
      (void)ringbuf_pop(out, &scratch);
    }
  }
}

/* ---- Laws ---- */

static inline bool law_ringbuf_init_is_empty(void) CARAT_LAW("proposed") {
  ringbuf r;
  ringbuf_init(&r);
  uint32_t out = 7u;
  bool popped = ringbuf_pop(&r, &out);
  return !popped && out == 7u && ringbuf_len(&r) == 0u;
}

static inline bool law_ringbuf_push_pop_single(uint32_t v) CARAT_LAW("proposed") {
  ringbuf r;
  ringbuf_init(&r);
  uint32_t out = 0;
  if (!ringbuf_push(&r, v)) return false;
  if (ringbuf_len(&r) != 1u) return false;
  if (!ringbuf_pop(&r, &out)) return false;
  return out == v && ringbuf_len(&r) == 0u;
}

static inline bool law_ringbuf_fifo_order(uint32_t a, uint32_t b) CARAT_LAW("proposed") {
  ringbuf r;
  ringbuf_init(&r);
  uint32_t x = 0;
  uint32_t y = 0;
  if (!ringbuf_push(&r, a) || !ringbuf_push(&r, b)) return false;
  if (ringbuf_len(&r) != 2u) return false;
  if (!ringbuf_pop(&r, &x) || !ringbuf_pop(&r, &y)) return false;
  return x == a && y == b && ringbuf_len(&r) == 0u;
}

static inline bool law_ringbuf_full_push_fails(uint32_t v) CARAT_LAW("proposed") {
  ringbuf r;
  ringbuf_init(&r);
  for (uint32_t i = 0; i < (uint32_t)RINGBUF_CAPACITY; i++) {
    if (!ringbuf_push(&r, i)) return false;
    if (ringbuf_len(&r) != (size_t)i + 1u) return false;
  }
  if (ringbuf_push(&r, v)) return false;
  if (ringbuf_len(&r) != (size_t)RINGBUF_CAPACITY) return false;
  uint32_t out = 0;
  if (!ringbuf_pop(&r, &out)) return false;
  return out == 0u && ringbuf_len(&r) == (size_t)RINGBUF_CAPACITY - 1u;
}

static inline bool law_ringbuf_fifo_after_wrap(uint8_t k, uint32_t a, uint32_t b)
    CARAT_LAW("proposed") {
  ringbuf r;
  ringbuf_init(&r);
  uint32_t n = (uint32_t)k & ((uint32_t)RINGBUF_CAPACITY - 1u);
  for (uint32_t i = 0; i < n; i++) {
    if (!ringbuf_push(&r, i)) return false;
  }
  for (uint32_t i = 0; i < n; i++) {
    uint32_t out = 0;
    if (!ringbuf_pop(&r, &out) || out != i) return false;
  }
  if (ringbuf_len(&r) != 0u) return false;
  uint32_t x = 0;
  uint32_t y = 0;
  if (!ringbuf_push(&r, a) || !ringbuf_push(&r, b)) return false;
  if (!ringbuf_pop(&r, &x) || !ringbuf_pop(&r, &y)) return false;
  return x == a && y == b && ringbuf_len(&r) == 0u;
}

#endif /* RINGBUF_H */
```
```c ringbuf.c
/* ringbuf.c: the habit. */
#include "ringbuf.h"

/* RINGBUF_CAPACITY is 64, a power of two: indices wrap by masking. */
static const uint32_t k_cap = (uint32_t)RINGBUF_CAPACITY;
static const uint32_t k_mask = (uint32_t)RINGBUF_CAPACITY - 1u;

void ringbuf_init(ringbuf *r) {
  r->_head = 0u;
  r->_len = 0u;
}

bool ringbuf_push(ringbuf *r, uint32_t v) {
  if (r->_len >= k_cap) return false;
  /* head & k_mask <= 63 and len <= 63 here: the sum cannot overflow. */
  uint32_t tail = ((r->_head & k_mask) + r->_len) & k_mask;
  r->_data[tail] = v;
  r->_len += 1u;
  return true;
}

bool ringbuf_pop(ringbuf *r, uint32_t *out) {
  if (r->_len == 0u) return false;
  uint32_t head = r->_head & k_mask;
  *out = r->_data[head];
  r->_head = (head + 1u) & k_mask;
  r->_len -= 1u;
  return true;
}

size_t ringbuf_len(const ringbuf *r) {
  return (size_t)r->_len;
}
```
