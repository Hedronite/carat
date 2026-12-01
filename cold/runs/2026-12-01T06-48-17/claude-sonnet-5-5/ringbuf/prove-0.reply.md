```c ringbuf.h
#ifndef RINGBUF_H
#define RINGBUF_H

#include "carat.h"

enum { RINGBUF_CAPACITY = 64 };

/* FIFO queue of uint32_t with inline storage; usable on the stack. */
typedef struct {
  uint32_t _slots[RINGBUF_CAPACITY];
  uint32_t _head; /* index of the oldest value, read modulo the capacity */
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

/* Every head is usable, so the length bound is the whole invariant. */
static inline bool ringbuf_invariant(const ringbuf *r) CARAT_INVARIANT {
  return ringbuf_len(r) <= RINGBUF_CAPACITY;
}

/* The laws are loop-free: each ranges over any state satisfying the invariant. */

static inline bool law_ringbuf_init_empties(const ringbuf *r, uint32_t seed)
    CARAT_LAW("proposed") {
  ringbuf s = *r;
  uint32_t out = seed;
  ringbuf_init(&s);
  if (ringbuf_len(&s) != 0u) return false;
  return !ringbuf_pop(&s, &out) && out == seed && ringbuf_len(&s) == 0u;
}

static inline bool law_ringbuf_push_len(const ringbuf *r, uint32_t v) CARAT_LAW("proposed") {
  ringbuf s = *r;
  size_t n = ringbuf_len(&s);
  if (n > RINGBUF_CAPACITY) return true;
  bool ok = ringbuf_push(&s, v);
  if (ok != (n < RINGBUF_CAPACITY)) return false;
  return ringbuf_len(&s) == (ok ? n + 1u : n);
}

static inline bool law_ringbuf_pop_len(const ringbuf *r, uint32_t seed) CARAT_LAW("proposed") {
  ringbuf s = *r;
  size_t n = ringbuf_len(&s);
  if (n > RINGBUF_CAPACITY) return true;
  uint32_t out = seed;
  bool ok = ringbuf_pop(&s, &out);
  if (ok != (n > 0u)) return false;
  if (!ok) return out == seed && ringbuf_len(&s) == 0u;
  return ringbuf_len(&s) == n - 1u;
}

/* Values pushed into an empty queue leave in arrival order. */
static inline bool law_ringbuf_order_from_empty(const ringbuf *r, uint32_t a, uint32_t b,
                                                uint32_t c) CARAT_LAW("proposed") {
  ringbuf s = *r;
  if (ringbuf_len(&s) != 0u) return true;
  uint32_t x = 0u;
  uint32_t y = 0u;
  uint32_t z = 0u;
  if (!ringbuf_push(&s, a) || !ringbuf_push(&s, b) || !ringbuf_push(&s, c)) return false;
  if (!ringbuf_pop(&s, &x) || !ringbuf_pop(&s, &y) || !ringbuf_pop(&s, &z)) return false;
  return x == a && y == b && z == c && ringbuf_len(&s) == 0u;
}

/* A push, accepted or refused, leaves the two oldest values alone. */
static inline bool law_ringbuf_push_keeps_front(const ringbuf *r, uint32_t v)
    CARAT_LAW("proposed") {
  ringbuf s = *r;
  ringbuf t = *r;
  size_t n = ringbuf_len(r);
  if (n == 0u || n > RINGBUF_CAPACITY) return true;
  uint32_t x = 0u;
  uint32_t y = 0u;
  (void)ringbuf_push(&t, v);
  if (!ringbuf_pop(&s, &x) || !ringbuf_pop(&t, &y) || x != y) return false;
  if (n == 1u) return true;
  return ringbuf_pop(&s, &x) && ringbuf_pop(&t, &y) && x == y;
}

/* A value pushed behind one older value comes out right after it. */
static inline bool law_ringbuf_push_behind_one(const ringbuf *r, uint32_t v)
    CARAT_LAW("proposed") {
  ringbuf s = *r;
  if (ringbuf_len(&s) != 1u) return true;
  uint32_t x = 0u;
  uint32_t y = 0u;
  if (!ringbuf_push(&s, v)) return false;
  if (!ringbuf_pop(&s, &x) || !ringbuf_pop(&s, &y)) return false;
  return y == v && ringbuf_len(&s) == 0u;
}

#endif /* RINGBUF_H */
```
```c ringbuf.c
#include "ringbuf.h"

static_assert(RINGBUF_CAPACITY == 64, "capacity is fixed by the datum");

void ringbuf_init(ringbuf *r) { *r = (ringbuf){0}; }

bool ringbuf_push(ringbuf *r, uint32_t v) {
  if (r->_len >= RINGBUF_CAPACITY) return false;
  /* Both terms are below the capacity, so the sum cannot overflow. */
  uint32_t tail = ((r->_head % RINGBUF_CAPACITY) + r->_len) % RINGBUF_CAPACITY;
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
