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
