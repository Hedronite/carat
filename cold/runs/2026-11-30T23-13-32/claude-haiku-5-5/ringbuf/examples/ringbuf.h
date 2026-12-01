/* ringbuf.h: a FIFO of uint32_t with fixed capacity and no heap allocation. */
#ifndef RINGBUF_H
#define RINGBUF_H

#include "calx.h"

#define RINGBUF_CAPACITY 64u

typedef struct {
  uint32_t _buf[RINGBUF_CAPACITY];
  uint32_t _head; /* index of the oldest element; every use masks it, so any stored value is safe */
  uint32_t _len;  /* number of elements, <= RINGBUF_CAPACITY */
} ringbuf;

void ringbuf_init(ringbuf *r);

/* Returns false, and changes nothing, when full. */
[[nodiscard]] bool ringbuf_push(ringbuf *r, uint32_t v)
    CALX_TOTAL CALX_COST("alloc=0,copy=0,dispatch=0,sync=0")
    CALX_CONCURRENCY("sequential") CALX_STACK_BOUNDED;

/* Removes the oldest value into *out. Returns false, and leaves *out
 * untouched, when empty. */
[[nodiscard]] bool ringbuf_pop(ringbuf *r, uint32_t *out)
    CALX_TOTAL CALX_COST("alloc=0,copy=0,dispatch=0,sync=0")
    CALX_CONCURRENCY("sequential") CALX_STACK_BOUNDED;

size_t ringbuf_len(const ringbuf *r) CALX_OBSERVER CALX_TOTAL
    CALX_COST("alloc=0,copy=0,dispatch=0,sync=0")
    CALX_CONCURRENCY("sequential") CALX_STACK_BOUNDED;

static inline bool ringbuf_invariant(const ringbuf *r) CALX_INVARIANT {
  return ringbuf_len(r) <= RINGBUF_CAPACITY;
}

#endif /* RINGBUF_H */
