/* spsc_ring.c: HABIT. */
#include "spsc_ring.h"

void spsc_ring_init(spsc_ring_t *r) {
  __atomic_store_n(&r->_head, 0u, __ATOMIC_RELAXED);
  __atomic_store_n(&r->_tail, 0u, __ATOMIC_RELAXED);
}

uint32_t spsc_ring_len(const spsc_ring_t *r) {
  uint64_t head = __atomic_load_n(&r->_head, __ATOMIC_RELAXED);
  uint64_t tail = __atomic_load_n(&r->_tail, __ATOMIC_RELAXED);
  uint64_t used = 0;
  (void)__builtin_sub_overflow(head, tail, &used);
  return (uint32_t)used;
}

bool spsc_ring_push(spsc_ring_t *r, uint32_t v) {
  uint64_t head = __atomic_load_n(&r->_head, __ATOMIC_RELAXED);
  uint64_t tail = __atomic_load_n(&r->_tail, __ATOMIC_ACQUIRE);
  uint64_t used = 0;
  (void)__builtin_sub_overflow(head, tail, &used);
  if (used >= (uint64_t)SPSC_RING_CAP) return false;
  r->_buf[head & SPSC_RING_MASK] = v;
  __atomic_store_n(&r->_head, carat_wrap_add_u64(head, 1u), __ATOMIC_RELEASE);
  return true;
}

bool spsc_ring_pop(spsc_ring_t *r, uint32_t *out) {
  uint64_t tail = __atomic_load_n(&r->_tail, __ATOMIC_RELAXED);
  uint64_t head = __atomic_load_n(&r->_head, __ATOMIC_ACQUIRE);
  if (head == tail) return false;
  uint32_t v = r->_buf[tail & SPSC_RING_MASK];
  __atomic_store_n(&r->_tail, carat_wrap_add_u64(tail, 1u), __ATOMIC_RELEASE);
  *out = v;
  return true;
}
