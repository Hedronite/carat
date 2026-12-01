```c ringbuf.h
#ifndef RINGBUF_H
#define RINGBUF_H

#include "carat.h"

enum { RINGBUF_CAPACITY = 64 };

/* FIFO queue of uint32_t with inline storage; usable on the stack. */
typedef struct {
  uint32_t _slots[RINGBUF_CAPACITY];
  uint32_t _head; /* index of the oldest value */
  uint32_t _len;  /* number of stored values */
} ringbuf;

/* Makes the queue empty. */
void ringbuf_init(ringbuf *r) CARAT_TOTAL CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0")
    CARAT_CONCURRENCY("sequential") CARAT_STACK_BOUNDED;

/* Appends v. Returns false, changing nothing, when full. */
bool ringbuf_push(ringbuf *r, uint32_t v) CARAT_TOTAL CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0")
    CARAT_CONCURRENCY("sequential") CARAT_STACK_BOUNDED;

/* Removes the oldest value into *out. Returns false, leaving *out alone, when empty. */
bool ringbuf_pop(ringbuf *r, uint32_t *out) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential")
        CARAT_STACK_BOUNDED;

/* Number of stored values. */
size_t ringbuf_len(const ringbuf *r) CARAT_OBSERVER CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential")
        CARAT_STACK_BOUNDED;

static inline bool ringbuf_invariant(const ringbuf *r) CARAT_INVARIANT {
  return ringbuf_len(r) <= RINGBUF_CAPACITY;
}

/* Rotates the head by skew slots, then stores seed ^ i for each i below fill. */
static inline void ringbuf_generate(ringbuf *out, uint8_t skew, uint8_t fill,
                                    uint32_t seed) CARAT_GENERATOR {
  uint32_t turns = skew % 64u;
  uint32_t count = fill % 65u;
  uint32_t scratch = 0;
  ringbuf_init(out);
  for (uint32_t i = 0; i < turns; i++) {
    (void)ringbuf_push(out, seed);
    (void)ringbuf_pop(out, &scratch);
  }
  for (uint32_t i = 0; i < count; i++) {
    (void)ringbuf_push(out, seed ^ i);
  }
}

static inline bool law_ringbuf_init_empties(uint8_t skew, uint8_t fill, uint32_t seed)
    CARAT_LAW("proposed") {
  ringbuf r;
  uint32_t out = seed;
  ringbuf_generate(&r, skew, fill, seed);
  ringbuf_init(&r);
  return ringbuf_len(&r) == 0u && !ringbuf_pop(&r, &out) && out == seed &&
         ringbuf_len(&r) == 0u;
}

/* Push succeeds exactly when not full, and values leave in arrival order. */
static inline bool law_ringbuf_fifo(uint8_t skew, uint8_t fill, uint32_t seed, uint32_t v)
    CARAT_LAW("proposed") {
  ringbuf r;
  uint32_t count = fill % 65u;
  uint32_t out = 0;
  ringbuf_generate(&r, skew, fill, seed);
  if (ringbuf_len(&r) != count) return false;

  bool pushed = ringbuf_push(&r, v);
  if (pushed != (count < RINGBUF_CAPACITY)) return false;
  size_t left = ringbuf_len(&r);
  if (left != (pushed ? count + 1u : count)) return false;

  for (uint32_t i = 0; i < count; i++) {
    if (!ringbuf_pop(&r, &out) || out != (seed ^ i)) return false;
    left = ringbuf_len(&r);
    if (left != (pushed ? count - i : count - i - 1u)) return false;
  }
  if (pushed && (!ringbuf_pop(&r, &out) || out != v)) return false;

  out = v;
  return !ringbuf_pop(&r, &out) && out == v && ringbuf_len(&r) == 0u;
}

#endif /* RINGBUF_H */
```

```c ringbuf.c
#include "ringbuf.h"

void ringbuf_init(ringbuf *r) {
  for (uint32_t i = 0; i < RINGBUF_CAPACITY; i++) {
    r->_slots[i] = 0u;
  }
  r->_head = 0u;
  r->_len = 0u;
}

bool ringbuf_push(ringbuf *r, uint32_t v) {
  if (r->_len >= RINGBUF_CAPACITY) return false;
  /* Both terms are below the capacity, so the sum cannot overflow. */
  uint32_t tail = (r->_head % RINGBUF_CAPACITY + r->_len) % RINGBUF_CAPACITY;
  r->_slots[tail] = v;
  r->_len += 1u;
  return true;
}

bool ringbuf_pop(ringbuf *r, uint32_t *out) {
  if (r->_len == 0u) return false;
  uint32_t head = r->_head % RINGBUF_CAPACITY;
  *out = r->_slots[head];
  r->_head = (head + 1u) % RINGBUF_CAPACITY;
  r->_len -= 1u;
  return true;
}

size_t ringbuf_len(const ringbuf *r) { return r->_len; }
```
