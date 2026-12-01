```c ringbuf.h
#ifndef RINGBUF_H
#define RINGBUF_H

#include "calx.h"

enum { RINGBUF_CAPACITY = 64 };

typedef struct {
  uint32_t _slots[RINGBUF_CAPACITY];
  uint32_t _head; /* index of the oldest value */
  uint32_t _len;  /* number of stored values */
} ringbuf;

/* Makes the queue empty. */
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

/* The capacity is a power of two, so masking reduces an index into range. */
_Static_assert((RINGBUF_CAPACITY & (RINGBUF_CAPACITY - 1)) == 0,
               "ringbuf capacity must be a power of two");

static const uint32_t slot_count = (uint32_t)RINGBUF_CAPACITY;
static const uint32_t slot_mask = (uint32_t)RINGBUF_CAPACITY - 1u;

void ringbuf_init(ringbuf *r) { *r = (ringbuf){0}; }

bool ringbuf_push(ringbuf *r, uint32_t v) {
  uint32_t len = r->_len;
  if (len >= slot_count) return false;
  /* Both addends are below the capacity, so the sum cannot overflow. */
  uint32_t tail = ((r->_head & slot_mask) + len) & slot_mask;
  r->_slots[tail] = v;
  r->_len = len + 1u;
  return true;
}

bool ringbuf_pop(ringbuf *r, uint32_t *out) {
  uint32_t len = r->_len;
  if (len == 0u) return false;
  uint32_t head = r->_head & slot_mask;
  *out = r->_slots[head];
  r->_head = (head + 1u) & slot_mask;
  r->_len = len - 1u;
  return true;
}

size_t ringbuf_len(const ringbuf *r) { return r->_len; }
```
