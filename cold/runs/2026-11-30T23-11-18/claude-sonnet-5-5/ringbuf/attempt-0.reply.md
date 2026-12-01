```c ringbuf.h
#ifndef RINGBUF_H
#define RINGBUF_H

#include "calx.h"

enum { RINGBUF_CAPACITY = 64 };

/* FIFO of uint32_t with fixed capacity. Fields are private to ringbuf.c. */
typedef struct {
  uint32_t _items[RINGBUF_CAPACITY];
  uint32_t _head; /* index of the oldest value */
  uint32_t _len;  /* number of stored values */
} ringbuf;

/* Makes r empty. */
void ringbuf_init(ringbuf *r);

/* Appends v. Returns false and changes nothing when full. */
bool ringbuf_push(ringbuf *r, uint32_t v) CALX_TOTAL
    CALX_COST("alloc=0,copy=0,dispatch=0,sync=0") CALX_CONCURRENCY("sequential")
    CALX_STACK_BOUNDED;

/* Removes the oldest value into *out. Returns false and changes nothing when empty. */
bool ringbuf_pop(ringbuf *r, uint32_t *out) CALX_TOTAL
    CALX_COST("alloc=0,copy=0,dispatch=0,sync=0") CALX_CONCURRENCY("sequential")
    CALX_STACK_BOUNDED;

/* Number of stored values. */
size_t ringbuf_len(const ringbuf *r) CALX_OBSERVER CALX_TOTAL
    CALX_COST("alloc=0,copy=0,dispatch=0,sync=0") CALX_CONCURRENCY("sequential")
    CALX_STACK_BOUNDED;

static inline bool ringbuf_invariant(const ringbuf *r) CALX_INVARIANT {
  return ringbuf_len(r) <= (size_t)RINGBUF_CAPACITY;
}

#endif /* RINGBUF_H */
```

```c ringbuf.c
#include "ringbuf.h"

/* Reduces any index into [0, RINGBUF_CAPACITY); the capacity is a power of two. */
static uint32_t slot(uint32_t i) {
  return i & ((uint32_t)RINGBUF_CAPACITY - UINT32_C(1));
}

void ringbuf_init(ringbuf *r) {
  *r = (ringbuf){0};
}

bool ringbuf_push(ringbuf *r, uint32_t v) {
  if (r->_len >= (uint32_t)RINGBUF_CAPACITY) {
    return false;
  }
  /* Both operands are below the capacity here, so the sum cannot overflow. */
  uint32_t tail = slot(slot(r->_head) + slot(r->_len));
  r->_items[tail] = v;
  r->_len += UINT32_C(1);
  return true;
}

bool ringbuf_pop(ringbuf *r, uint32_t *out) {
  if (r->_len == UINT32_C(0)) {
    return false;
  }
  uint32_t head = slot(r->_head);
  *out = r->_items[head];
  r->_head = slot(head + UINT32_C(1));
  r->_len -= UINT32_C(1);
  return true;
}

size_t ringbuf_len(const ringbuf *r) {
  return r->_len;
}
```
