/* spsc_ring.h: DATUM. A single-producer/single-consumer ring, lock-free.
 *
 * Eight slots is a power of two, so the index mask is a constant and the
 * capacity test is one comparison. Both cursors are free-running counters:
 * occupancy is their difference modulo 2^64, which is why a ring that has
 * wrapped a thousand times behaves exactly like a fresh one.
 *
 * The cursors are plain integers driven by the compiler's atomic builtins,
 * which is what <stdatomic.h> lowers to. The judge reads the atomic
 * instructions and their orderings out of the IR either way, and CBMC can
 * model a builtin but not a library intrinsic. */
#ifndef SPSC_RING_H
#define SPSC_RING_H

#include "carat.h"

#define SPSC_RING_CAP 8u
#define SPSC_RING_MASK (SPSC_RING_CAP - 1u)

CARAT_EVIDENCE_FLOOR("law=proven,invariant=proven,total=proven");

/* `_head` is written only by the producer, `_tail` only by the consumer. The
 * payload itself needs no atomic: the release store of `_head` publishes it. */
typedef struct {
  uint64_t _head;
  uint64_t _tail;
  uint32_t _buf[SPSC_RING_CAP];
} spsc_ring_t;

void spsc_ring_init(spsc_ring_t *r) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0,atomic=2")
        CARAT_CONCURRENCY("atomic") CARAT_STACK_BOUNDED;

uint32_t spsc_ring_len(const spsc_ring_t *r) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0,atomic=2") CARAT_CONCURRENCY("atomic");

bool spsc_ring_push(spsc_ring_t *r, uint32_t v) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0,atomic=3")
        CARAT_CONCURRENCY("atomic") CARAT_STACK_BOUNDED;

bool spsc_ring_pop(spsc_ring_t *r, uint32_t *out) CARAT_TOTAL
    CARAT_COST("alloc=0,copy=0,dispatch=0,sync=0,atomic=3")
        CARAT_CONCURRENCY("atomic") CARAT_STACK_BOUNDED;

/* Occupancy is the distance between the cursors, and it never exceeds the
 * capacity: a full ring refuses the push that would overflow it. */
static inline bool spsc_ring_invariant(const spsc_ring_t *r) CARAT_INVARIANT {
  uint64_t head = __atomic_load_n(&r->_head, __ATOMIC_RELAXED);
  uint64_t tail = __atomic_load_n(&r->_tail, __ATOMIC_RELAXED);
  uint64_t used = 0;
  (void)__builtin_sub_overflow(head, tail, &used);
  return used <= (uint64_t)SPSC_RING_CAP;
}

/* Law: a ring that was empty returns the value it just took, unchanged. */
static inline bool law_push_then_pop_is_fifo(spsc_ring_t *r, uint32_t v) CARAT_LAW("proposed") {
  uint32_t back = 0;
  if (spsc_ring_len(r) != 0) return true;
  if (!spsc_ring_push(r, v)) return false;
  return spsc_ring_pop(r, &back) && back == v;
}

/* Law: a push into a full ring refuses and leaves the occupancy alone. */
static inline bool law_full_push_refuses(spsc_ring_t *r, uint32_t v) CARAT_LAW("proposed") {
  uint32_t before = spsc_ring_len(r);
  if (before < SPSC_RING_CAP) return true;
  return !spsc_ring_push(r, v) && spsc_ring_len(r) == before;
}

/* Law: a pop from an empty ring refuses and leaves the occupancy alone. */
static inline bool law_empty_pop_refuses(spsc_ring_t *r) CARAT_LAW("proposed") {
  uint32_t out = 0;
  if (spsc_ring_len(r) != 0) return true;
  return !spsc_ring_pop(r, &out) && spsc_ring_len(r) == 0;
}

/* Law: a push and a pop of the same slot leave the occupancy where they found it. */
static inline bool law_push_pop_restores_len(spsc_ring_t *r, uint32_t v) CARAT_LAW("proposed") {
  uint32_t before = spsc_ring_len(r);
  uint32_t back = 0;
  if (before >= SPSC_RING_CAP) return true;
  if (!spsc_ring_push(r, v)) return false;
  if (!spsc_ring_pop(r, &back)) return false;
  return spsc_ring_len(r) == before;
}

#endif
