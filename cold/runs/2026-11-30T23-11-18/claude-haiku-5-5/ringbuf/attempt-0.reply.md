```c ringbuf.h
#ifndef RINGBUF_H
#define RINGBUF_H

#include "calx.h"

/* FIFO of uint32_t with fixed capacity and no heap allocation. */

enum { RINGBUF_CAPACITY = 64 };

typedef struct {
  uint32_t _slot[RINGBUF_CAPACITY];
  size_t _head;
  size_t _len;
} ringbuf;

void ringbuf_init(ringbuf *r);

/* Returns false and changes nothing when full. */
bool ringbuf_push(ringbuf *r, uint32_t v)
    CALX_TOTAL
    CALX_COST("alloc=0,copy=0,dispatch=0,sync=0")
    CALX_CONCURRENCY("sequential")
    CALX_STACK_BOUNDED;

/* Removes the oldest value into *out. Returns false when empty. */
bool ringbuf_pop(ringbuf *r, uint32_t *out)
    CALX_TOTAL
    CALX_COST("alloc=0,copy=0,dispatch=0,sync=0")
    CALX_CONCURRENCY("sequential")
    CALX_STACK_BOUNDED;

size_t ringbuf_len(const ringbuf *r)
    CALX_OBSERVER
    CALX_TOTAL
    CALX_COST("alloc=0,copy=0,dispatch=0,sync=0")
    CALX_CONCURRENCY("sequential")
    CALX_STACK_BOUNDED;

static inline bool ringbuf_invariant(const ringbuf *x) CALX_INVARIANT {
  return ringbuf_len(x) <= RINGBUF_CAPACITY;
}

#endif /* RINGBUF_H */
```

```c ringbuf.c
#include "ringbuf.h"

void ringbuf_init(ringbuf *r) {
  r->_head = 0;
  r->_len = 0;
}

bool ringbuf_push(ringbuf *r, uint32_t v) {
  if (r->_len >= RINGBUF_CAPACITY) {
    return false;
  }
  size_t tail = r->_head + r->_len;
  if (tail >= RINGBUF_CAPACITY) {
    tail -= RINGBUF_CAPACITY;
  }
  r->_slot[tail] = v;
  r->_len += 1;
  return true;
}

bool ringbuf_pop(ringbuf *r, uint32_t *out) {
  if (r->_len == 0) {
    return false;
  }
  *out = r->_slot[r->_head];
  size_t next = r->_head + 1;
  if (next >= RINGBUF_CAPACITY) {
    next = 0;
  }
  r->_head = next;
  r->_len -= 1;
  return true;
}

size_t ringbuf_len(const ringbuf *r) {
  return r->_len;
}
```
