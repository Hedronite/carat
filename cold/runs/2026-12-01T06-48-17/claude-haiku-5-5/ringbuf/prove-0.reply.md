```c ringbuf.h
/* ringbuf.h: a FIFO of uint32_t with fixed capacity and no heap allocation. */
#ifndef RINGBUF_H
#define RINGBUF_H

#include "carat.h"

enum { RINGBUF_CAPACITY = 64 };

typedef struct ringbuf {
  uint32_t _slots[RINGBUF_CAPACITY];
  uint8_t _head; /* index of the oldest value; kept < RINGBUF_CAPACITY by every writer */
  uint32_t _len; /* number of stored values, <= RINGBUF_CAPACITY */
} ringbuf;

/* Makes the queue empty. */
void ringbuf_init(ringbuf *r);

/* Appends v. Returns false, and changes nothing, when the queue is full. */
bool ringbuf_push(ringbuf *r, uint32_t v) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential")
        CARAT_STACK_BOUNDED;

/* Removes the oldest value into *out. Returns false when the queue is empty. */
bool ringbuf_pop(ringbuf *r, uint32_t *out) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential")
        CARAT_STACK_BOUNDED;

/* Number of stored values. */
size_t ringbuf_len(const ringbuf *r) CARAT_OBSERVER CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0") CARAT_CONCURRENCY("sequential")
        CARAT_STACK_BOUNDED;

static inline bool ringbuf_invariant(const ringbuf *x) CARAT_INVARIANT {
  return ringbuf_len(x) <= (size_t)RINGBUF_CAPACITY;
}

#endif /* RINGBUF_H */
```
```c ringbuf.c
#include "ringbuf.h"

void ringbuf_init(ringbuf *r) {
  r->_head = (uint8_t)0u;
  r->_len = 0u;
}

bool ringbuf_push(ringbuf *r, uint32_t v) {
  if (r->_len >= (uint32_t)RINGBUF_CAPACITY) {
    return false;
  }
  uint32_t tail = ((uint32_t)r->_head + r->_len) % (uint32_t)RINGBUF_CAPACITY;
  r->_slots[tail] = v;
  r->_len += 1u;
  return true;
}

bool ringbuf_pop(ringbuf *r, uint32_t *out) {
  if (out == nullptr || r->_len == 0u) {
    return false;
  }
  *out = r->_slots[r->_head % (uint32_t)RINGBUF_CAPACITY];
  r->_head = (uint8_t)(((uint32_t)r->_head + 1u) % (uint32_t)RINGBUF_CAPACITY);
  r->_len -= 1u;
  return true;
}

size_t ringbuf_len(const ringbuf *r) {
  return (size_t)r->_len;
}
```
