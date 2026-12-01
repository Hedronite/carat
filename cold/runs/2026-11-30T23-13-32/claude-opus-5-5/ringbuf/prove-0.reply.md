```c ringbuf.h
/* ringbuf.h: the datum. A fixed-capacity FIFO of uint32_t, no heap. */
#ifndef RINGBUF_H
#define RINGBUF_H

#include "calx.h"

#define RINGBUF_CAPACITY 64u

_Static_assert((RINGBUF_CAPACITY & (RINGBUF_CAPACITY - 1u)) == 0u, "ringbuf: capacity must be a power of two");

typedef struct {
  uint32_t _buf[RINGBUF_CAPACITY];
  uint32_t _head; /* index of the oldest value; masked on every use */
  uint32_t _len;  /* number of values held;     <= RINGBUF_CAPACITY */
} ringbuf;

/* Makes r empty. */
void ringbuf_init(ringbuf *r) CALX_TOTAL CALX_COST("alloc=0,copy=0,dispatch=0,sync=0")
    CALX_CONCURRENCY("sequential") CALX_STACK_BOUNDED;

/* Appends v. Returns false, and changes nothing, when full. */
bool ringbuf_push(ringbuf *r, uint32_t v) CALX_TOTAL CALX_COST("alloc=0,copy=0,dispatch=0,sync=0")
    CALX_CONCURRENCY("sequential") CALX_STACK_BOUNDED;

/* Removes the oldest value into *out. Returns false, and changes nothing, when empty. */
bool ringbuf_pop(ringbuf *r, uint32_t *out) CALX_TOTAL CALX_COST("alloc=0,copy=0,dispatch=0,sync=0")
    CALX_CONCURRENCY("sequential") CALX_STACK_BOUNDED;

/* Number of values held. */
size_t ringbuf_len(const ringbuf *r) CALX_OBSERVER CALX_TOTAL CALX_COST("alloc=0,copy=0,dispatch=0,sync=0")
    CALX_CONCURRENCY("sequential") CALX_STACK_BOUNDED;

static inline bool ringbuf_invariant(const ringbuf *x) CALX_INVARIANT {
  return ringbuf_len(x) <= (size_t)RINGBUF_CAPACITY;
}

#endif /* RINGBUF_H */
```
```c ringbuf.c
/* ringbuf.c: the habit. */
#include "ringbuf.h"

#define RINGBUF_MASK_ (RINGBUF_CAPACITY - 1u)

void ringbuf_init(ringbuf *r) {
  r->_head = 0u;
  r->_len = 0u;
}

bool ringbuf_push(ringbuf *r, uint32_t v) {
  if (r->_len >= RINGBUF_CAPACITY) return false;
  /* head < 64 after the mask and _len < 64 here, so the sum is < 128: no overflow. */
  uint32_t head = r->_head & RINGBUF_MASK_;
  uint32_t idx = (head + r->_len) & RINGBUF_MASK_;
  r->_buf[idx] = v;
  r->_len += 1u; /* _len < 64 here: no overflow. */
  return true;
}

bool ringbuf_pop(ringbuf *r, uint32_t *out) {
  if (r->_len == 0u) return false;
  uint32_t head = r->_head & RINGBUF_MASK_;
  *out = r->_buf[head];
  /* head < 64, so head + 1 <= 64: no overflow. */
  r->_head = (head + 1u) & RINGBUF_MASK_;
  r->_len -= 1u; /* _len > 0 here: no underflow. */
  return true;
}

size_t ringbuf_len(const ringbuf *r) {
  return (size_t)r->_len;
}
```
